//! What the brand's AI makes of a market, and questions to it. It never
//! places anything: an idea opens the ordinary order ticket, where the member
//! changes it, confirms it, and it is sent once like any other order.

use gtk::prelude::*;
use gtk4 as gtk;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::app;
use super::kit::*;
use super::ticket::{start_from, Idea};
use crate::core::ai::{
    called, made_by, price, step, tally, tested, way, Limits, View, LIMITS, MODES, QUICK,
};
use crate::core::json::{list, num, text as json_text, words};
use crate::core::markets::with_symbol;
use crate::core::money::plain;

struct Ai {
    symbol: RefCell<String>,
    mode: RefCell<String>,
    limits: RefCell<Limits>,
    /// Where its view, every market and the answers go.
    view: gtk::Box,
    scan: gtk::Box,
    answers: gtk::Box,
    /// Counts what was asked, so a late answer never covers a newer one.
    turn: Cell<u32>,
}

pub fn page() -> gtk::Widget {
    let intro = quiet("What the AI makes of a market, how it did on data it had not seen, and answers to your questions. It can be wrong, and it never places a trade.");
    super::kit::page(&[
        &intro,
        &local_router_card(),
        &signed_in("Hub AI models and track record open once you are signed in.", || {
            let d = app_desk();
            loaded(
                "the AI’s markets",
                move || d.0.ask_hub("GET", "/v1/ai/models", None),
                |v: Value, _| desk(&v),
            )
        }),
    ])
}

/// 100% on-device local Edge AI router (runs natively in Rust with zero server AI compute).
fn local_router_card() -> gtk::Widget {
    let sym = gtk::Entry::new();
    sym.set_text("XAUUSD");
    sym.set_width_chars(10);
    let tf_val = Rc::new(RefCell::new("M15".to_string()));
    let tf_ref = tf_val.clone();
    let tf = pick(
        "Timeframe",
        &[("M5", "M5"), ("M15", "M15"), ("H1", "H1"), ("D1", "D1")],
        "M15",
        move |v| {
            tf_ref.replace(v.to_string());
        },
    );
    let ask = gtk::Entry::new();
    ask.set_placeholder_text(Some("Ask about a market, headline, or risk…"));
    ask.set_hexpand(true);
    let out = column(6);
    out.append(&quiet(
        "Runs 100% locally on this PC (Nexus-MoE Router + Nexus v9.2 + 5 Non-Decision AI guards + Margin Shield + TradeLM).",
    ));
    let go = gtk::Button::with_label("Route Local");
    go.add_css_class("suggested-action");
    let (sym_c, tf_c, ask_c, out_c) = (sym.clone(), tf_val.clone(), ask.clone(), out.clone());
    go.connect_clicked(move |b| {
        let s = sym_c.text().to_string();
        let t = tf_c.borrow().clone();
        let q = ask_c.text().to_string();
        let d = app_desk();
        let site_url = d.0.brand.website_url.clone();
        let hub_url = d.0.base.clone();
        let now = app().desk.now();
        let eq = now.as_ref().map(|x| x.state.equity);
        let fm = now.as_ref().map(|x| x.state.margin_free);
        let account = now.as_ref().map(|x| x.state.clone());
        b.set_sensitive(false);
        b.set_label("Routing…");
        let market = s.trim().to_ascii_uppercase();
        super::kit::read_clock();
        let quote_ms = crate::core::local_ai::newest_quote_ms(&market, account.as_deref(), d.0.feed.quote(&market));
        let (b, out_c) = (b.clone(), out_c.clone());
        let on = now.clone();
        work(
            move || Ok::<_, String>(crate::core::local_ai::route_local(&site_url, &hub_url, &s, &t, &q, eq, fm, account.as_deref(), quote_ms, range_of(&d, on.as_ref(), &s).as_ref())),
            move |res| {
                b.set_sensitive(true);
                b.set_label("Route Local");
                clear(&out_c);
                match res {
                    Ok(v) => {
                        let glyph = match v.action.as_str() {
                            "BUY" => "▲ BUY",
                            "SELL" => "▼ SELL",
                            _ => "No buy or sell call",
                        };
                        if v.about_a_trade() {
                            out_c.append(&strong(&format!(
                                "{glyph}{} ({} {} · {})",
                                if v.action == "WAIT" { String::new() } else { format!(" · {:.0}%", v.confidence * 100.0) },
                                v.symbol,
                                v.timeframe,
                                v.expert
                            )));
                            out_c.append(&quiet(&format!(
                                "On-device Local · {} ms · Margin Shield: {} — {}",
                                v.latency_ms, v.margin_status, v.margin_note
                            )));
                            out_c.append(&quiet(&v.guards_line));
                        }
                        out_c.append(&text(&v.answer));
                    }
                    Err(e) => problem(&e),
                }
            },
        );
    });
    let controls = line(&[&sym, &tf, &go]);
    card(&[&strong("On-Device Edge AI (Local)"), &controls, &ask, &out]).upcast()
}

/// A button that asks the hub something and shows what came back.
fn asks(
    label: &str,
    busy: &'static str,
    ask: impl Fn() -> Option<(&'static str, &'static str, Option<Value>)> + 'static,
    show: impl Fn(Value) + 'static,
) -> gtk::Button {
    let b = gtk::Button::with_label(label);
    let (label, show) = (label.to_string(), Rc::new(show));
    b.connect_clicked(move |b| {
        let Some((method, path, body)) = ask() else {
            return;
        };
        b.set_sensitive(false);
        b.set_label(busy);
        let (b, label, show, d) = (b.clone(), label.clone(), show.clone(), app_desk());
        work(
            move || d.0.ask_hub(method, path, body.as_ref()),
            move |r| {
                b.set_sensitive(true);
                b.set_label(&label);
                match r {
                    Ok(v) => show(v),
                    Err(e) => problem(&e),
                }
            },
        );
    });
    b
}

fn bullets(all: &[String]) -> gtk::Box {
    let b = column(4);
    all.iter().for_each(|w| b.append(&text(&format!("• {w}"))));
    b
}

fn desk(v: &Value) -> gtk::Widget {
    let symbols = words(v, "supported_symbols");
    let Some(first) = symbols.iter().find(|s| *s == "GER40").or(symbols.first()) else {
        return card(&[&text(
            "The AI covers no markets at the moment. Look again later.",
        )])
        .upcast();
    };
    let ai = Rc::new(Ai {
        symbol: RefCell::new(first.clone()),
        mode: RefCell::new("auto".into()),
        limits: RefCell::default(),
        view: column(10),
        scan: column(0),
        answers: column(10),
        turn: Cell::new(0),
    });
    ai.view
        .append(&quiet("Choose a market, then ask for its view."));
    let names: Vec<(String, String)> = symbols
        .iter()
        .map(|s| (s.clone(), with_symbol(s)))
        .collect();
    let (x, y) = (ai.clone(), ai.clone());
    let market = pick("Market", &names, first, move |s| {
        x.symbol.replace(s.into());
    });
    let hold = pick("How long to hold", &MODES, "auto", move |m| {
        y.mode.replace(m.into());
    });

    let (x, mine) = (ai.clone(), Rc::new(Cell::new(0)));
    let turn = mine.clone();
    let ask_view = move || {
        x.turn.set(x.turn.get() + 1);
        turn.set(x.turn.get());
        Some((
            "POST",
            "/v1/ai/decide",
            Some(
                json!({ "symbol": x.symbol.borrow().clone(), "mode": x.mode.borrow().clone(), "discipline": x.limits.borrow().body() }),
            ),
        ))
    };
    let x = ai.clone();
    let get = asks("Get its view", "Looking…", ask_view, move |v| {
        if x.turn.get() == mine.get() {
            match View::read(&v["decision"]) {
                Some(d) => x.show(&d),
                None => {
                    clear(&x.view);
                    x.view.append(&text(
                        "The AI gave no view. Try again in a moment, or ask about another market.",
                    ));
                }
            }
        }
    });
    get.add_css_class("suggested-action");
    let x = ai.clone();
    let every_market = asks(
        "Look at every market",
        "Looking at each…",
        || Some(("GET", "/v1/ai/scan", None)),
        move |v| x.show_scan(&v),
    );
    let x = ai.clone();
    let chart = button("Open its chart", move || {
        let s = x.symbol.borrow().clone();
        app().show_market(&s);
    });

    let (question_box, question) = field("Your question", "", "Should I buy GER40 now?", 40);
    question.set_max_length(2000);
    let ask_this = |label: &str, said: Rc<dyn Fn() -> String>, after: Rc<dyn Fn()>| {
        let (x, y) = (ai.clone(), ai.clone());
        asks(
            label,
            "Thinking…",
            move || {
                let words = said().trim().to_string();
                if words.is_empty() {
                    problem("Type a question first.");
                    return None;
                }
                Some((
                    "POST",
                    "/v1/ai/ask",
                    Some(
                        json!({ "question": words, "symbol": x.symbol.borrow().clone(), "mode": x.mode.borrow().clone(), "discipline": x.limits.borrow().body() }),
                    ),
                ))
            },
            move |v| {
                after();
                y.answered(&v["answer"]);
            },
        )
    };
    let quick = column(4);
    for q in QUICK {
        let b = ask_this(q, Rc::new(move || q.into()), Rc::new(|| ()));
        b.set_halign(gtk::Align::Start);
        if let Some(l) = b.child().and_downcast::<gtk::Label>() {
            l.set_wrap(true);
        }
        quick.append(&b);
    }
    let (q, e) = (question.clone(), question.clone());
    let ask = named(
        ask_this(
            "Ask",
            Rc::new(move || q.text().to_string()),
            Rc::new(move || e.set_text("")),
        ),
        "Ask the AI",
    );
    ask.add_css_class("suggested-action");
    let press = ask.clone();
    question.connect_activate(move |_| {
        if press.is_sensitive() {
            press.emit_clicked();
        }
    });
    stack(
        16,
        &[
            &card(&[
                &heading("The AI’s view"),
                &wrapped(&[&market, &hold]),
                &wrapped(&[&get, &every_market, &chart]),
                &ai.view,
            ]),
            &ai.scan,
            &card(&[
                &heading("Ask a question"),
                &question_box,
                &wrapped(&[&ask]),
                &quiet("Or ask one of these"),
                &quick,
                &ai.answers,
            ]),
            &track_record(),
            &limits(&ai),
            &record(v),
        ],
    )
    .upcast()
}

impl Ai {
    fn show(self: &Rc<Self>, d: &View) {
        clear(&self.view);
        self.view.append(&self.built(d));
    }

    fn built(&self, d: &View) -> gtk::Box {
        let (plan, limits) = (&d.raw["exit_plan"], &d.raw["discipline"]);
        let b = stack(
            10,
            &[
                &strong(&format!("{}: {}", with_symbol(&d.symbol), d.call())),
                &text(&json_text(&d.raw, "explanation")),
            ],
        );
        if d.buy.is_some() {
            b.append(&figures(&[
                    ("Chance: buy / sell / flat", d.chances()),
                    ("Entry", price(d.entry)),
                    ("Stop", price(d.stop)),
                    (&format!("Target ({:.2} R)", d.rr), price(d.target)),
                    ("Discipline", format!("{:.0} of 100", num(limits, "score"))),
            ]));
        }
        if plan.is_object() {
            b.append(&stack(
                4,
                &[
                    &strong("Where it would get out"),
                    &text(&step(plan, "Stop", "sl", "", "sl_reason")),
                    &text(&step(plan, "First target", "tp1", "tp1_rr", "tp1_reason")),
                    &text(&step(plan, "Second target", "tp2", "tp2_rr", "tp2_reason")),
                    &text(&format!(
                        "Breakeven: {}",
                        json_text(plan, "breakeven_trigger")
                    )),
                    &text(&format!("Trailing: {}", json_text(plan, "trailing_rule"))),
                ],
            ));
        }
        let rule = json_text(&d.raw, "matched_rule");
        if !rule.is_empty() {
            b.append(&text(&format!("Rule that fits now: {rule}")));
        }
        let blocks = words(limits, "blocks");
        if !blocks.is_empty() {
            b.append(&notice(&[
                &strong("▲ Why it holds back"),
                &bullets(&blocks),
            ]));
        }
        let why: Vec<String> = list(&d.raw, "top_drivers")
            .into_iter()
            .map(|w| {
                let n = num(w, "value");
                let by = plain((n.abs() * 1000.0).round() / 1000.0);
                let sign = if by == "0" {
                    ""
                } else if n > 0.0 {
                    "+"
                } else {
                    "−"
                };
                format!(
                    "{} ({sign}{by}): {}",
                    json_text(w, "feature"),
                    json_text(w, "note")
                )
            })
            .collect();
        if !why.is_empty() {
            b.append(&fold("What moved it most", move || bullets(&why).upcast()));
        }
        if let Some(buy) = d.buy {
            b.append(&self.try_it(d, buy));
        }
        b
    }

    /// Its levels in the ordinary ticket, for pretend money only.
    fn try_it(&self, d: &View, buy: bool) -> gtk::Widget {
        let desk = &app().desk;
        let Some(a) = desk.active().filter(|a| a.paper()) else {
            return quiet("To try this without real money, switch to a paper account.").upcast();
        };
        if !d.allowed() {
            return quiet("It is held back by the limits below, so it is not offered as a trade.")
                .upcast();
        }
        let Some(market) = desk
            .now()
            .and_then(|t| t.state.broker_symbol(&d.symbol).map(|s| s.to_string()))
        else {
            return quiet(&format!(
                "{} does not offer {} at the moment.",
                a.name, d.symbol
            ))
            .upcast();
        };
        let idea = Idea {
            market,
            buy,
            stop: d.stop,
            target: d.target,
            risk_percent: self.limits.borrow().get("risk_per_trade_pct"),
        };
        stack(4, &[
            &wrapped(&[&button("Open a ticket with these levels", move || start_from(idea.clone()))]),
            &quiet(&format!("For {}. You can change every part of it, and nothing is sent until you send it.", a.name)),
        ])
        .upcast()
    }

    fn show_scan(self: &Rc<Self>, v: &Value) {
        clear(&self.scan);
        let c = card(&[&heading("Every market")]);
        let mut all: Vec<View> = list(v, "decisions")
            .into_iter()
            .filter_map(View::read)
            .collect();
        // What it would do something about comes first.
        all.sort_by_key(|d| d.buy.is_none());
        if all.is_empty() {
            c.append(&text("Nothing came back. Try again in a moment."));
        }
        for d in all {
            let about = if d.buy.is_none() {
                json_text(&d.raw, "explanation")
            } else {
                format!(
                    "Entry {}, stop {}, target {} ({:.2} R)",
                    price(d.entry),
                    price(d.stop),
                    price(d.target),
                    d.rr
                )
            };
            let (title, name) = (
                format!("{}: {}", with_symbol(&d.symbol), d.call()),
                format!("Show the view on {}", d.symbol),
            );
            let x = self.clone();
            c.append(&row(
                &two(&title, &about),
                &[&named(
                    button("Show", move || {
                        x.turn.set(x.turn.get() + 1);
                        x.show(&d);
                        super::settings::show_widget(x.view.upcast_ref());
                    }),
                    &name,
                )],
            ));
        }
        self.scan.append(&c);
    }

    fn answered(self: &Rc<Self>, a: &Value) {
        let c = card(&[
            &quiet(&format!("You: {}", json_text(a, "question"))),
            &text(&json_text(a, "answer")),
        ]);
        let more = words(a, "bullets");
        if !more.is_empty() {
            c.append(&bullets(&more));
        }
        let tip = json_text(a, "discipline_tip");
        if !tip.is_empty() {
            c.append(&quiet(&tip));
        }
        self.answers.prepend(&c);
        while let Some(old) = self
            .answers
            .observe_children()
            .item(12)
            .and_downcast::<gtk::Widget>()
        {
            self.answers.remove(&old);
        }
        if let Some(d) = View::read(&a["decision"]) {
            self.turn.set(self.turn.get() + 1);
            self.show(&d);
        }
    }
}

fn limits(ai: &Rc<Ai>) -> gtk::Expander {
    let ai = ai.clone();
    fold("Limits for the AI’s ideas", move || {
        let says = text("");
        says.add_css_class("problem");
        let all = wrapped(&[]);
        for (key, label, ..) in LIMITS {
            let (b, e) = field(label, &plain(ai.limits.borrow().get(key)), "", 10);
            let (x, s) = (ai.clone(), says.clone());
            e.connect_changed(move |e| {
                s.set_text(
                    &x.limits
                        .borrow_mut()
                        .set(key, &e.text())
                        .err()
                        .map_or(String::new(), |w| format!("▲ {w}")),
                )
            });
            all.append(&b);
        }
        stack(10, &[&quiet("They decide when the AI says wait. They are not your trading rules: those are on the Rules page."), &all, &says]).upcast()
    })
}

/// Every call the AI made on the hub and how each turned out. A hub from before it kept
/// them has nothing to show.
fn track_record() -> gtk::Widget {
    let d = app_desk();
    loaded(
        "how the AI’s calls turned out",
        move || match d.0.hub("GET", "/v1/ai/record", None) {
            Err(e) if e.code == 404 => Ok(Value::Null),
            r => r.map_err(|e| d.0.words(&e)),
        },
        |v: Value, _| {
            let total = &v["total"];
            if !total.is_object() {
                return column(0).upcast();
            }
            let c = card(&[
                &heading("How its calls turned out"),
                &strong(&json_text(total, "verdict")),
                &quiet(&format!("The AI is asked about {} markets every {:.0} minutes, and whenever somebody asks it. Every buy or sell it gives is followed on live prices to its target, its stop or its time limit; the same call again while it is open counts once. The spread is counted; commission and overnight fees are not. 1 R is what the call risked.", words(&v, "swept_markets").len(), num(&v, "sweep_minutes"))),
            ]);
            if num(total, "calls") > 0.0 {
                c.append(&figures(&tally(total)));
            }
            let part = |title: String, all: Vec<(String, String)>| {
                if !all.is_empty() {
                    let all = Rc::new(all);
                    c.append(&fold(&title, move || {
                        let all = all.clone();
                        by_page(
                            (0..all.len()).collect(),
                            20,
                            "Show more",
                            move |i: &usize, b| b.append(&two(&all[*i].0, &all[*i].1)),
                        )
                        .upcast()
                    }));
                }
            };
            part(
                "By market".into(),
                list(&v, "groups")
                    .into_iter()
                    .map(|g| {
                        let by = made_by(g);
                        (
                            format!("{}, called by {by}", json_text(g, "symbol")),
                            format!(
                                "{:.0} won, {:.0} lost, total {}. {}",
                                num(g, "won"),
                                num(g, "lost"),
                                tally(g)[3].1,
                                json_text(g, "verdict")
                            ),
                        )
                    })
                    .collect(),
            );
            for (title, key) in [("Open now", "open"), ("Latest to finish", "finished")] {
                let all: Vec<_> = list(&v, key).into_iter().map(called).collect();
                part(format!("{title} ({})", all.len()), all);
            }
            c.upcast()
        },
    )
}

fn record(v: &Value) -> gtk::Box {
    if list(v, "models").is_empty() && list(v, "rules").is_empty() {
        return card(&[
            &heading("Models and rules that may make calls"),
            &text("None of its models or rules has proven that it makes money, so none of them gives buy or sell calls. It still describes markets, levels, risk and size."),
        ]);
    }
    let c = card(&[
        &heading("Models and rules that may make calls"),
        &quiet("Past results do not promise future ones."),
    ]);
    let part = |title: &str, key: &str, show: fn(&Value) -> gtk::Box| {
        let all: Vec<Value> = list(v, key).into_iter().cloned().collect();
        if !all.is_empty() {
            let (title, all) = (format!("{title} ({})", all.len()), Rc::new(all));
            c.append(&fold(&title, move || {
                let all = all.clone();
                by_page(
                    (0..all.len()).collect(),
                    20,
                    "Show more",
                    move |i: &usize, b| b.append(&show(&all[*i])),
                )
                .upcast()
            }));
        }
    };
    part("Models", "models", |m| {
        two(
            &format!("{}, {}", json_text(m, "symbol"), json_text(m, "horizon")),
            &format!(
                "{} {} settings.",
                tested(m),
                crate::core::money::grouped(num(m, "params"), 0)
            ),
        )
    });
    part("Rules it found", "rules", |r| {
        two(
            &format!(
                "{} {}, {}",
                json_text(r, "symbol"),
                way(r),
                json_text(r, "horizon_tag")
            ),
            &format!("{} {}", json_text(r, "rule_text"), tested(r)),
        )
    });
    part("Strategies to learn from", "teachings", |t| {
        let symbol = json_text(t, "symbol");
        let b = stack(
            4,
            &[
                &strong(&format!("{symbol} {}, {}", way(t), json_text(t, "horizon"))),
                &text(&json_text(t, "plain_english")),
                &quiet(&tested(t)),
            ],
        );
        let acts = wrapped(&[]);
        for (key, label, name) in [
            ("pine_script", "Copy its Pine script", "Pine script"),
            ("rust_code", "Copy its Rust code", "Rust code"),
        ] {
            let code = json_text(t, key);
            if !code.is_empty() {
                acts.append(&named(
                    button(label, move || super::settings::copy(&code)),
                    &format!("Copy the {name} for {symbol}"),
                ));
            }
        }
        b.append(&acts);
        b
    });
    c
}

/// The account's own engine's range for a market, or none. Asked from a working thread.
pub(super) fn range_of(d: &super::accounts::Sent, on: Option<&crate::service::desk::Trading>, symbol: &str) -> Option<serde_json::Value> {
    let path = format!("/price-range?symbol={}", crate::core::json::seg(symbol.trim()));
    d.0.core(on?, "GET", &path, None).ok()
}
