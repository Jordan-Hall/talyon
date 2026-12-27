//! What the member's channels called, in plain English, what waits for an
//! answer, and which channels trade on the account and how.

use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use libadwaita::prelude::PreferencesGroupExt;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::{app, watch};
use super::kit::*;
use crate::core::json::{
    flag, flag_or, int, list, num, num_opt, rows, seg, text as json_text, words,
};
use crate::core::markets::{friendly, plain as plain_symbol};
use crate::core::money::{self, plain, typed};
use crate::core::signals::{
    self as calls, channel_problem, save_channel, set_mode, use_setup, MODES,
};
use crate::service::desk::{place, Trading};

fn market(symbol: &str) -> String {
    friendly(&plain_symbol(symbol))
}

// ---- the inbox -------------------------------------------------------------------

pub fn page() -> gtk::Widget {
    let body = signed_in(
        "Your channels’ calls show here once you are signed in.",
        || feed(0).upcast(),
    );
    super::kit::page(&[
        &quiet(
            "Every signal from your channels, newest first, with what it means in plain English.",
        ),
        &waiting(false),
        &body,
    ])
}

struct Feed {
    channel: i64,
    rows: glib::WeakRef<gtk::Box>,
    foot: glib::WeakRef<gtk::Box>,
    seen: RefCell<HashSet<i64>>,
    oldest: Cell<i64>,
    busy: Cell<bool>,
}

/// The calls of one channel, or of all with 0.
fn feed(channel: i64) -> gtk::Box {
    let (rows, foot) = (column(10), column(8));
    let host = stack(12, &[&rows, &foot]);
    let f = Rc::new(Feed {
        channel,
        rows: rows.downgrade(),
        foot: foot.downgrade(),
        seen: RefCell::default(),
        oldest: Cell::new(0),
        busy: Cell::new(false),
    });
    older(&f);
    let n = f.clone();
    every(30, &host, move || newer(&n));
    host
}

fn feed_path(f: &Feed, before: i64) -> String {
    let mut p = "/v1/signals?limit=30".to_string();
    if before > 0 {
        p += &format!("&before={before}");
    }
    if f.channel > 0 {
        p += &format!("&channel={}", f.channel);
    }
    p
}

fn older(f: &Rc<Feed>) {
    let Some(foot) = f.foot.upgrade() else { return };
    if f.busy.replace(true) {
        return;
    }
    clear(&foot);
    foot.append(&quiet("Reading signals…"));
    let (d, path, f) = (app_desk(), feed_path(f, f.oldest.get()), f.clone());
    work(
        move || d.0.ask_hub("GET", &path, None),
        move |r| {
            f.busy.set(false);
            let (Some(rows), Some(foot)) = (f.rows.upgrade(), f.foot.upgrade()) else {
                return;
            };
            clear(&foot);
            let g = f.clone();
            let again = move || {
                let g = g.clone();
                glib::idle_add_local_once(move || older(&g));
            };
            match r {
                Ok(v) => {
                    let all = list(&v, "events");
                    for s in &all {
                        let id = int(s, "id");
                        if f.seen.borrow_mut().insert(id) {
                            rows.append(&signal(s, f.channel == 0));
                        }
                        f.oldest.set(if f.oldest.get() == 0 {
                            id
                        } else {
                            f.oldest.get().min(id)
                        });
                    }
                    if f.seen.borrow().is_empty() {
                        foot.append(&card(&[&text(if f.channel > 0 {
                            "No signals from this channel yet. Each call it posts shows here, in plain English, the moment it arrives."
                        } else {
                            "No signals yet. When a channel is open to you, each call it posts shows here."
                        })]));
                    } else if all.len() >= 30 {
                        foot.append(&wrapped(&[&button("Show older signals", again)]));
                    } else {
                        foot.append(&quiet("That is everything."));
                    }
                }
                Err(e) => foot.append(&card(&[
                    &strong("Could not read your signals"),
                    &text(&e),
                    &wrapped(&[&button("Try again", again)]),
                ])),
            }
        },
    );
}

/// What arrived since, put on top.
fn newer(f: &Rc<Feed>) {
    if f.busy.replace(true) {
        return;
    }
    let first = f.seen.borrow().is_empty();
    let (d, path, f) = (app_desk(), feed_path(f, 0), f.clone());
    work(
        move || d.0.ask_hub("GET", &path, None),
        move |r| {
            f.busy.set(false);
            // Looked for again in half a minute.
            let (Ok(v), Some(rows)) = (r, f.rows.upgrade()) else {
                return;
            };
            for s in list(&v, "events").into_iter().rev() {
                if f.seen.borrow_mut().insert(int(s, "id")) {
                    rows.prepend(&signal(s, f.channel == 0));
                }
            }
            if first && !f.seen.borrow().is_empty() {
                if let Some(foot) = f.foot.upgrade() {
                    clear(&foot);
                }
            }
        },
    );
}

fn signal(s: &Value, names: bool) -> gtk::Box {
    let from = json_text(s, "channel");
    let title = format!(
        "{}{}",
        calls::kind(s),
        if names && !from.is_empty() {
            format!(" from {from}")
        } else {
            String::new()
        }
    );
    let at = format!(
        "{}{}{}",
        when(int(s, "at_ms") / 1000),
        if flag(s, "edited") { ", edited" } else { "" },
        if flag(s, "voice") { ", voice note" } else { "" }
    );
    let at = quiet(&at);
    at.set_wrap(false);
    let c = card(&[&row(&strong(&title), &[&at])]);
    for l in calls::lines(s) {
        c.append(&text(&l));
    }
    let said = json_text(s, "text");
    if !said.is_empty() {
        let l = text(&said);
        l.set_selectable(true);
        c.append(&stack(2, &[&quiet("The channel’s own words"), &l]));
    }
    let symbol = json_text(&s["call"], "symbol");
    if !symbol.is_empty() {
        let n = format!("Open {} on the chart", market(&symbol));
        c.append(&wrapped(&[&named(
            button("Open its chart", move || app().show_market(&symbol)),
            &n,
        )]));
    }
    c
}

// ---- waiting for an answer -------------------------------------------------------

/// Signals that wait for a yes or no on the account in use.
fn waiting(say_none: bool) -> gtk::Box {
    let host = column(10);
    let shape: Rc<RefCell<String>> = Rc::default();
    let look: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::default();
    let (h, l) = (host.downgrade(), Rc::downgrade(&look));
    let read: Rc<dyn Fn()> = Rc::new(move || {
        let Some(host) = h.upgrade() else { return };
        let Some(on) = app().desk.now() else {
            shape.borrow_mut().clear();
            return clear(&host);
        };
        let (d, o, shape, h, l) = (app_desk(), on.clone(), shape.clone(), h.clone(), l.clone());
        work(
            move || d.0.core(&o, "GET", "/signals", None),
            move |r| {
                // Asked again in a few seconds; the account's own card says when it is not connected.
                let (Ok(v), Some(host)) = (r, h.upgrade()) else {
                    return;
                };
                if !app().desk.still(&on) {
                    return;
                }
                let all = list(&v, "pending");
                let now = format!(
                    "{} {} {:?}",
                    on.account.id,
                    app().desk.now().is_some_and(|t| t.state.armed),
                    all
                );
                if *shape.borrow() == now {
                    return;
                }
                shape.replace(now);
                clear(&host);
                if !all.is_empty() || say_none {
                    host.append(&heading(&format!(
                        "Waiting for your answer on {}",
                        on.account.name
                    )));
                }
                if all.is_empty() && say_none {
                    host.append(&quiet("No signals are waiting."));
                }
                for p in all {
                    let l = l.clone();
                    host.append(&waiting_card(&on, p, move || {
                        if let Some(f) = l.upgrade().and_then(|l| l.borrow().clone()) {
                            f();
                        }
                    }));
                }
            },
        );
    });
    look.replace(Some(read.clone()));
    let r = read.clone();
    every(8, &host, move || r());
    host.connect_destroy(move |_| {
        look.replace(None);
    });
    read();
    host
}

fn waiting_card(on: &Trading, p: &Value, done: impl Fn() + 'static) -> gtk::Box {
    let (plan, id, done) = (&p["plan"], json_text(p, "id"), Rc::new(done));
    let what = Some(json_text(p, "summary"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            format!(
                "{} {}",
                if json_text(plan, "side").to_lowercase().starts_with("sell") {
                    "▼ Sell"
                } else {
                    "▲ Buy"
                },
                market(&json_text(plan, "symbol"))
            )
        });
    let risk = num_opt(plan, "risk_cash").map(|r| money::format(r, &on.state.currency, false));
    let answer = {
        let (on, done) = (on.clone(), done.clone());
        move |yes: bool| {
            let (d, on, id, done) = (app_desk(), on.clone(), id.clone(), done.clone());
            run(
                job(move || {
                    let path = format!(
                        "/signals/{}/{}",
                        seg(&id),
                        if yes { "approve" } else { "reject" }
                    );
                    d.0.core(&on, "POST", &path, Some(&json!({})))
                        .map_err(|e| {
                            format!("{} {e}", if yes { "Not placed." } else { "Not declined." })
                        })?;
                    Ok(if yes {
                        "The signal was sent to the account. See Trades for how it filled."
                    } else {
                        "Declined."
                    }
                    .into())
                }),
                move |_| done(),
            );
        }
    };
    let c = card(&[&quiet(&json_text(p, "channel")), &strong(&what)]);
    if let Some(r) = &risk {
        c.append(&quiet(&format!("Risks {r} if the stop is hit.")));
    }
    let off = quiet(if on.account.paper() {
        "○ Trading is paused on this paper account."
    } else {
        "○ Disarmed: nothing can be sent to this account until you arm it."
    });
    let (a, w, at) = (answer.clone(), what.clone(), place(&on.account));
    let go = primary("Place signal…", move || {
        let a = a.clone();
        let risks = risk
            .as_ref()
            .map(|r| format!("\n\nIt risks {r} if the stop is hit."))
            .unwrap_or_default();
        ask(
            "Place this signal?",
            &format!("{w}\n\nIt goes to {at}.{risks}"),
            "Place it",
            false,
            move || a(true),
        );
    });
    let (g, o) = (go.clone(), off.clone());
    watch(&go, move |_, _| {
        let on = app().desk.now();
        let armed = on
            .as_ref()
            .is_some_and(|on| on.state.armed && on.state.transport_up);
        g.set_sensitive(armed && on.is_some_and(|on| !on.account.view_only()));
        o.set_visible(!armed);
    });
    c.append(&off);
    c.append(&wrapped(&[
        &named(go, &format!("Place the signal: {what}")),
        &named(
            button("Decline", move || answer(false)),
            &format!("Decline the signal: {what}"),
        ),
    ]));
    c
}

// ---- channels and their records --------------------------------------------------

const RECORDS: &str = "Records follow each call on live prices. They estimate how the channel did, not how any account did, and can miss a price touched for a few seconds.";

fn read_channels() -> Result<(Value, Value), String> {
    let d = app_desk().0;
    std::thread::scope(|s| {
        let records = s.spawn(|| d.ask_hub("GET", "/v1/channels/records?days=30", None));
        let channels = d.ask_hub("GET", "/v1/channels", None)?;
        let records = records
            .join()
            .unwrap_or_else(|_| Err("The records could not be read.".into()))?;
        Ok((channels, records))
    })
}

fn channel_name(c: &Value) -> String {
    Some(json_text(c, "name"))
        .filter(|n| !n.is_empty())
        .unwrap_or("Channel".into())
}

fn record(records: &Value, id: i64) -> gtk::Widget {
    let Some(r) = list(records, "records")
        .into_iter()
        .find(|r| int(r, "channel_id") == id)
    else {
        return quiet(
            "No record yet. It builds as this channel’s calls reach a target or the stop.",
        )
        .upcast();
    };
    let settled = num(r, "won") + num(r, "lost");
    let n = |k: &str| format!("{:.0}", num(r, k));
    stack(
        6,
        &[
            &figures(&[
                ("Trades called", n("calls")),
                ("Reached a target", n("won")),
                ("Hit the stop", n("lost")),
                (
                    "Win rate",
                    num_opt(r, "win_rate")
                        .filter(|_| settled > 0.0)
                        .map_or("Not enough yet".into(), |w| format!("{:.0}%", w * 100.0)),
                ),
            ]),
            &quiet(&format!(
                "Last {:.0} days.",
                num_opt(records, "days").unwrap_or(30.0)
            )),
        ],
    )
    .upcast()
}

fn mostly(c: &Value) -> Option<gtk::Label> {
    Some(json_text(c, "default_symbol"))
        .filter(|m| !m.is_empty())
        .map(|m| quiet(&format!("Mostly trades {}.", market(&m))))
}

pub fn channels() -> gtk::Widget {
    let body = signed_in("Your channels show here once you are signed in.", || {
        loaded("your channels", read_channels, |(v, records), _| {
            let all = list(&v, "channels");
            if all.is_empty() {
                return card(&[&text("No channel is open to you yet.")]).upcast();
            }
            let cards = columns(&[]);
            for c in all {
                let (id, name) = (int(c, "id"), channel_name(c));
                let one = card(&[&row(
                    &heading(&name),
                    &[&named(
                        go_button("Open", &format!("/channels/{id}")),
                        &format!("Open {name}"),
                    )],
                )]);
                if let Some(m) = mostly(c) {
                    one.append(&m);
                }
                one.append(&record(&records, id));
                cards.append(&one);
            }
            stack(12, &[&cards, &quiet(RECORDS)]).upcast()
        })
    });
    super::kit::page(&[
        &quiet("The signal channels you receive, and how their calls have turned out."),
        &body,
        &wrapped(&[&go_button("Choose how channels trade", "/signals/settings")]),
    ])
}

pub fn channel(id: &str) -> gtk::Widget {
    let id: i64 = id.parse().unwrap_or(0);
    let body = signed_in(
        "Your channels show here once you are signed in.",
        move || {
            loaded("the channel", read_channels, move |(v, records), _| {
                let Some(c) = list(&v, "channels")
                    .into_iter()
                    .find(|c| int(c, "id") == id)
                    .cloned()
                else {
                    return card(&[&text("This channel is not one of yours, or it has closed.")])
                        .upcast();
                };
                let one = card(&[&heading(&channel_name(&c))]);
                if let Some(m) = mostly(&c) {
                    one.append(&m);
                }
                one.append(&record(&records, id));
                one.append(&quiet(RECORDS));
                stack(14, &[&one, &heading("Signals"), &feed(id)]).upcast()
            })
        },
    );
    super::kit::page(&[
        &wrapped(&[&go_button("← All channels", "/signals/performance")]),
        &body,
    ])
}

// ---- how each channel trades -----------------------------------------------------

pub fn settings() -> gtk::Widget {
    let body = with_account("Each account has its own channel settings.", |on| {
        let (d, o, on2) = (app_desk(), on.clone(), on.clone());
        let again: Rc<RefCell<Option<Reload>>> = Rc::default();
        let keep = again.clone();
        let mine = loaded(
            "your channels",
            move || d.0.core(&o, "GET", "/settings", None),
            move |v, reload| {
                keep.replace(Some(reload.clone()));
                let all = list(&v, "signal_channels");
                if all.is_empty() {
                    return card(&[&heading("Channels"), &text("No channel is set up on this account yet. Add one from the brand’s setups below.")]).upcast();
                }
                let while_ = if on2.account.paper() {
                    "while trading is on"
                } else {
                    "while the account is armed"
                };
                let out = stack(12, &[&heading("Channels"), &quiet(&format!("Ask me: each call waits for your yes. Auto: calls are placed by themselves {while_}, within your own rules."))]);
                for c in all {
                    out.append(&one_channel(&on2, c, reload));
                }
                out.upcast()
            },
        );
        let out = stack(14, &[&waiting(true), &mine]);
        if app().desk.signed_in() {
            out.append(&setups(on, again));
        }
        out.append(&on_this_account(on));
        out.upcast()
    });
    super::kit::page(&[
        &super::settings::search(),
        &quiet(
            "Which channels trade on your account, how, and the signals waiting for your answer.",
        ),
        &body,
    ])
}

fn setups(on: &Trading, again: Rc<RefCell<Option<Reload>>>) -> gtk::Box {
    let on = on.clone();
    let list_ = loaded(
        "the brand’s setups",
        || app_desk().0.ask_hub("GET", "/v1/channels", None),
        move |v, _| {
            let out = column(8);
            for c in list(&v, "channels")
                .into_iter()
                .filter(|c| c["setup"].as_object().is_some_and(|s| !s.is_empty()))
            {
                let (name, c, on, again) = (channel_name(c), c.clone(), on.clone(), again.clone());
                let n = name.clone();
                let use_ = button("Use the brand’s setup", move || {
                    let (c, on, again, n2) = (c.clone(), on.clone(), again.clone(), n.clone());
                    ask(
                        &format!("Use the setup for {n}?"),
                        &format!(
                            "Its targets, stops and layers on {} are replaced with the brand’s.",
                            on.account.name
                        ),
                        "Use it",
                        false,
                        move || {
                            let (d, c, on, again, n) =
                                (app_desk(), c.clone(), on.clone(), again.clone(), n2.clone());
                            run(
                                job(move || {
                                    d.0.change_settings(&on, |s| use_setup(s, &c))
                                        .map(|_| format!("{n} now uses the brand’s setup."))
                                }),
                                move |_| {
                                    let r = again.borrow().clone();
                                    if let Some(r) = r {
                                        r();
                                    }
                                },
                            );
                        },
                    );
                });
                out.append(&row(
                    &strong(&name),
                    &[&named(use_, &format!("Use the brand’s setup for {name}"))],
                ));
            }
            if out.first_child().is_none() {
                out.append(&quiet("The brand has no setups to use now."));
            }
            out.upcast()
        },
    );
    card(&[
        &heading("Brand channels and their setups"),
        &quiet("Uses the brand’s current targets, stops and layers for a channel. Whether the channel is off, asks or trades by itself does not change; a new one starts off."),
        &list_,
    ])
}

fn mode_name(m: &str) -> &'static str {
    MODES.iter().find(|k| k.0 == m).map_or("Off", |k| k.1)
}

fn one_channel(on: &Trading, c: &Value, again: &Reload) -> gtk::Box {
    let (id, name) = (int(c, "id"), channel_name(c));
    let mode = Some(json_text(c, "mode"))
        .filter(|m| MODES.iter().any(|k| k.0 == m))
        .unwrap_or("off".into());
    let (o, a, n, m) = (on.clone(), again.clone(), name.clone(), mode.clone());
    let modes = chips(&MODES, &mode, move |to| {
        if to == m {
            return;
        }
        let (to, on, a, n2) = (to.to_string(), o.clone(), a.clone(), n.clone());
        let change = {
            let (to, on) = (to.clone(), on.clone());
            move || {
                let (d, on, to, n, a) = (app_desk(), on.clone(), to.clone(), n2.clone(), a.clone());
                run(
                    job(move || {
                        let mut found = false;
                        // Checked before it is saved: a channel that has gone is said, not passed over.
                        d.0.change_settings(&on, |s| found = set_mode(s, id, &to))?;
                        if found {
                            Ok(format!("{n} is now set to {}.", mode_name(&to)))
                        } else {
                            Err(
                                "This channel is no longer on the account. Nothing was changed."
                                    .into(),
                            )
                        }
                    }),
                    move |_| a(),
                );
            }
        };
        if to == "auto" {
            let while_ = if on.account.paper() {
                "while trading is on"
            } else {
                "while the account is armed"
            };
            ask(
                &format!("Let {n} trade by itself?"),
                &format!("Each of its calls is placed on {}, without asking you, {while_}. Your own rules and limits still apply. You can turn it off here at any time.", place(&on.account)),
                "Turn Auto on",
                false,
                change,
            );
        } else {
            change();
        }
    });
    let (o, c, n) = (on.clone(), c.clone(), name.clone());
    let rules = fold("Trading rules", move || channel_rules(&o, &c, &n));
    rules.update_property(&[gtk::accessible::Property::Label(&format!(
        "Trading rules for {name}"
    ))]);
    card(&[&row(&heading(&name), &[&modes]), &rules])
}

fn channel_rules(on: &Trading, c: &Value, name: &str) -> gtk::Widget {
    let d = Rc::new(RefCell::new(c.clone()));
    // Something typed that is no number is said when it is saved, not passed over.
    let wrong: Rc<RefCell<HashSet<String>>> = Rc::default();
    let number = |label: &str, at: f64, wide: i32, put: Rc<dyn Fn(&mut Value, f64)>| {
        let (b, e) = field(label, &plain(at), "", wide);
        let (d, wrong, l) = (d.clone(), wrong.clone(), label.to_string());
        e.connect_changed(move |e| match typed(&e.text()).filter(|v| *v >= 0.0) {
            Some(v) => {
                wrong.borrow_mut().remove(&l);
                put(&mut d.borrow_mut(), v);
            }
            None => {
                wrong.borrow_mut().insert(l.clone());
            }
        });
        b
    };
    let whole = |v: f64| {
        if v.fract() == 0.0 {
            json!(v as i64)
        } else {
            json!(v)
        }
    };
    let key = |k: &'static str, label: &str| {
        number(label, num(c, k), 10, Rc::new(move |d, v| d[k] = whole(v)))
    };
    let zone = Some(json_text(c, "zone_entry"))
        .filter(|z| !z.is_empty())
        .unwrap_or("middle".into());
    let d2 = d.clone();
    let fields = wrapped(&[
        &pick(
            "Entry inside a zone",
            &[
                ("near_edge", "At the near edge"),
                ("middle", "In the middle"),
                ("far_edge", "At the far edge"),
            ],
            &zone,
            move |v| d2.borrow_mut()["zone_entry"] = json!(v),
        ),
        &key("range_layers", "Orders across a zone"),
        &key("max_layers", "Most layers"),
        &key("ladder_layers", "Ladder layers"),
        &key("layer_gap_pips", "Gap between layers, pips"),
        &key("entry_offset_pips", "Entry offset, pips"),
        &number(
            "Target sent to the broker",
            num(&c["exit"], "broker_target"),
            10,
            Rc::new(|d, v| {
                if !d["exit"].is_object() {
                    d["exit"] = json!({});
                }
                d["exit"]["broker_target"] = json!(v as i64);
            }),
        ),
    ]);
    let weights: Vec<String> = c["layer_weights"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .map(plain)
        .collect();
    let (w, e) = field(
        "Share of each layer, separated by commas",
        &weights.join(", "),
        "Equal",
        24,
    );
    let (d2, bad) = (d.clone(), wrong.clone());
    e.connect_changed(move |e| {
        let all: Vec<Option<f64>> = e
            .text()
            .split(',')
            .filter(|s| !s.trim().is_empty())
            .map(typed)
            .collect();
        if all.iter().any(Option::is_none) {
            bad.borrow_mut().insert("Share of each layer".into());
        } else {
            bad.borrow_mut().remove("Share of each layer");
            d2.borrow_mut()["layer_weights"] =
                json!(all.into_iter().flatten().collect::<Vec<f64>>());
        }
    });
    let follow = Toggle::new(
        "Follow added layers",
        "When the channel adds to a trade, add here too.",
        flag_or(c, "accept_relayers", true),
    );
    let d2 = d.clone();
    follow.changed(move |on| d2.borrow_mut()["accept_relayers"] = json!(on));
    let g = group("", "");
    g.add(&follow.row);
    let d2 = d.clone();
    let steps = redrawn(move |again| {
        let plan: Vec<Value> = d2.borrow()["take_profit_plan"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let out = column(8);
        if plan.is_empty() {
            out.append(&quiet(
                "None: the channel’s own targets are used as they are.",
            ));
        }
        for (i, p) in plan.iter().enumerate() {
            let set = |label: &str, k: &'static str| {
                let (b, e) = field(label, &plain(num(p, k)), "", 8);
                let d = d2.clone();
                // Not a number is nothing: the check before saving says so.
                e.connect_changed(move |e| {
                    let v = typed(&e.text()).unwrap_or(-1.0);
                    d.borrow_mut()["take_profit_plan"][i][k] = if k == "target" {
                        json!(v as i64)
                    } else {
                        json!(v)
                    };
                });
                b
            };
            let d = d2.clone();
            let after = Some(json_text(p, "stop_after"))
                .filter(|s| !s.is_empty())
                .unwrap_or("keep".into());
            let then = pick(
                "Then the stop",
                &[
                    ("keep", "Stays"),
                    ("breakeven", "To breakeven"),
                    ("previous_target", "To the target before"),
                ],
                &after,
                move |v| d.borrow_mut()["take_profit_plan"][i]["stop_after"] = json!(v),
            );
            let (d, a) = (d2.clone(), again.clone());
            let off = named(
                button("Remove", move || {
                    if let Some(p) = d.borrow_mut()["take_profit_plan"].as_array_mut() {
                        p.remove(i);
                    }
                    a.draw();
                }),
                &format!("Remove target step {}", i + 1),
            );
            off.set_valign(gtk::Align::End);
            out.append(&wrapped(&[
                &set("Target number", "target"),
                &set("Close, %", "close_pct"),
                &then,
                &off,
            ]));
        }
        let (d, a, n) = (d2.clone(), again.clone(), plan.len());
        out.append(&wrapped(&[&button("Add a target step", move || {
            let mut v = d.borrow_mut();
            if !v["take_profit_plan"].is_array() {
                v["take_profit_plan"] = json!([]);
            }
            if let Some(p) = v["take_profit_plan"].as_array_mut() {
                p.push(json!({ "target": n + 1, "close_pct": 0, "stop_after": "keep" }));
            }
            a.draw();
        })]));
        out.upcast()
    });
    let (on, n) = (on.clone(), name.to_string());
    let save = work_button(
        "Save",
        move || {
            let e = d.borrow().clone();
            let bad = wrong
                .borrow()
                .iter()
                .next()
                .map(|w| format!("{w} must be a number, 0 or more."));
            if let Some(p) = bad.or_else(|| channel_problem(&e).map(String::from)) {
                tell(&p);
                return None;
            }
            let (desk, on, n) = (app_desk(), on.clone(), n.clone());
            Some(job(move || {
                let mut found = false;
                desk.0
                    .change_settings(&on, |s| found = save_channel(s, &e))?;
                if found {
                    Ok(format!("Saved for {n}."))
                } else {
                    Err("This channel is no longer on the account. Nothing was saved.".into())
                }
            }))
        },
        || {},
    );
    save.add_css_class("suggested-action");
    stack(
        12,
        &[
            &fields,
            &w,
            &g,
            &heading("Target steps"),
            &steps,
            &wrapped(&[&named(save, &format!("Save the trading rules for {name}"))]),
        ],
    )
    .upcast()
}

// ---- what the account's own trades say -------------------------------------------

/// A part that is read only once it is opened.
fn part(
    title: &str,
    on: &Trading,
    what: &'static str,
    paths: &'static [&'static str],
    show: impl Fn(&Trading, Vec<Value>, &Reload) -> gtk::Widget + Clone + 'static,
) -> gtk::Expander {
    let on = on.clone();
    fold(title, move || {
        let (d, o, on, show) = (app_desk(), on.clone(), on.clone(), show.clone());
        loaded(
            what,
            move || {
                paths
                    .iter()
                    .map(|p| d.0.core(&o, "GET", p, None))
                    .collect::<Result<Vec<Value>, String>>()
            },
            move |v, again| show(&on, v, again),
        )
    })
}

fn on_this_account(on: &Trading) -> gtk::Box {
    let results = part(
        "Results by channel, 30 days",
        on,
        "the results",
        &["/performance?days=30"],
        |on, v, _| {
            let (p, cur) = (&v[0], on.state.currency.as_str());
            let out = column(8);
            for s in list(p, "scores") {
                let n = |k: &str| int(s, k);
                let fall = num_opt(s, "cash_drawdown")
                    .map_or("—".into(), |v| money::format(v.abs(), cur, false));
                let average =
                    num_opt(s, "expectancy").map_or("—".into(), |v| money::words(v, cur));
                let missing = if n("incomplete") > 0 {
                    format!(" {} with parts missing.", n("incomplete"))
                } else {
                    String::new()
                };
                out.append(&row(
                &two(
                    &format!("{}, {}", json_text(s, "label"), market(&json_text(s, "symbol"))),
                    &format!("{} closed: {} won, {} lost, {} open. Average {average} a trade. Deepest fall {fall}.{missing}", n("closed"), n("wins"), n("losses"), n("open")),
                ),
                &[&result(num(s, "net"), cur)],
            ));
            }
            if out.first_child().is_none() {
                out.append(&text(
                    "No closed trades from a channel or strategy in the last 30 days.",
                ));
            }
            let note = json_text(p, "coverage");
            if !note.is_empty() {
                out.append(&quiet(&note));
            }
            out.upcast()
        },
    );
    let quality = part(
        "Channel quality check",
        on,
        "the quality check",
        &["/standings"],
        |on, v, again| {
            let out = column(8);
            for c in list(&v[0], "channels") {
                let (id, name) = (int(c, "id"), json_text(c, "name"));
                let about = format!(
                    "Set to {}, working as {}. {}",
                    mode_name(&json_text(c, "configured_mode")),
                    mode_name(&json_text(c, "effective_mode")),
                    json_text(c, "reason")
                );
                let r = row(&two(&name, about.trim()), &[]);
                if flag(c, "hold_suggested") || flag(c, "held") {
                    for (label, hold) in [("Ask before placing", true), ("Keep on Auto", false)] {
                        let (on, a, n) = (on.clone(), again.clone(), name.clone());
                        r.append(&named(
                            work_button(
                                label,
                                move || {
                                    let (d, on, n) = (app_desk(), on.clone(), n.clone());
                                    Some(job(move || {
                                        d.0.core(
                                            &on,
                                            "POST",
                                            "/standings/hold",
                                            Some(&json!({ "channel_id": id, "hold": hold })),
                                        )?;
                                        Ok(if hold {
                                            format!("{n} asks before placing for now.")
                                        } else {
                                            format!("{n} stays on Auto.")
                                        })
                                    }))
                                },
                                move || a(),
                            ),
                            &format!("{label}: {name}"),
                        ));
                    }
                }
                out.append(&r);
            }
            if out.first_child().is_none() {
                out.append(&text("Nothing to check yet."));
            }
            out.upcast()
        },
    );
    let trend = part(
        "Trend across timeframes",
        on,
        "the scanner",
        &["/scanner/matrix"],
        |_, v, _| {
            let (m, cells) = (&v[0], list(&v[0], "cells"));
            if cells.is_empty() {
                return text(
                    "Open charts of your markets first: the scanner reads the candles they load.",
                )
                .upcast();
            }
            let frames = words(m, "timeframes");
            let grid = gtk::Grid::builder()
                .column_spacing(18)
                .row_spacing(8)
                .build();
            for (x, f) in frames.iter().enumerate() {
                grid.attach(&quiet(f), x as i32 + 1, 0, 1, 1);
            }
            for (y, s) in words(m, "symbols").iter().enumerate() {
                grid.attach(&strong(&market(s)), 0, y as i32 + 1, 1, 1);
                for (x, f) in frames.iter().enumerate() {
                    let said = cells
                        .iter()
                        .find(|c| json_text(c, "symbol") == *s && json_text(c, "timeframe") == *f)
                        .map_or("—".into(), |c| {
                            let way = match json_text(c, "bias").as_str() {
                                "bullish" => "▲ up",
                                "bearish" => "▼ down",
                                _ => "– flat",
                            };
                            format!("{way} {}", json_text(c, "score"))
                        });
                    grid.attach(&text(&said), x as i32 + 1, y as i32 + 1, 1, 1);
                }
            }
            grid.upcast()
        },
    );
    let exits = part(
        "Exits, weak hours and broker fills",
        on,
        "the analysis",
        &[
            "/analytics/excursion?days=30",
            "/analytics/heatmap?days=30",
            "/diagnostics/execution-quality",
        ],
        |_, v, _| {
            let ex = &v[0]["excursion"];
            let trades = list(ex, "rows").len();
            let hours: Vec<String> = v[1]["heatmap"]["losing_utc_hours"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
                .map(|h| format!("{h:02}:00"))
                .collect();
            let out = stack(
                10,
                &[
                    &text(&if trades == 0 {
                        "Exits: no closed trades to measure yet.".into()
                    } else {
                        format!("Exits: over {trades} trades you kept {:.0}% of the best price reached. Winners left {:.1} pips on the table on average.", num(ex, "avg_capture_pct"), num(ex, "winners_avg_left_pips"))
                    }),
                    &text(&if hours.is_empty() {
                        "Weak hours: none found.".into()
                    } else {
                        format!("Weak hours, UTC: {}.", hours.join(", "))
                    }),
                ],
            );
            let fills = list(&v[2], "scorecards");
            if fills.is_empty() {
                out.append(&text("Broker fills: no orders measured yet."));
            }
            for f in fills {
                let slip = num(f, "avg_slippage_pips");
                out.append(&two(
                    &market(&json_text(f, "symbol")),
                    &format!(
                        "{} of {} filled, half within {:.0} ms. {}",
                        int(f, "filled_orders"),
                        int(f, "total_orders"),
                        num(f, "median_fill_ms"),
                        if f.get("priced_fills").and_then(|n| n.as_i64()) == Some(0) {
                            "Slippage is not known.".to_string()
                        } else {
                            format!("Average slippage {}{:.2} pips.", if slip < 0.0 { "−" } else { "+" }, slip.abs())
                        }
                    ),
                ));
            }
            out.upcast()
        },
    );
    let history = part(
        "Signal history",
        on,
        "the signal history",
        &["/signals/history"],
        |_, v, _| {
            let all: Vec<Value> = rows(&v[0]).into_iter().take(200).cloned().collect();
            if all.is_empty() {
                return text("No signals have reached this account yet.").upcast();
            }
            by_page(all, 30, "Show older signals", |h, out| {
                let one = |v: &Value, keys: &[&str]| {
                    keys.iter()
                        .map(|k| json_text(v, k))
                        .find(|s| !s.is_empty())
                        .unwrap_or_default()
                };
                let or = |a: String, b: String| if a.is_empty() { b } else { a };
                let from = or(one(&h["message"], &["channel"]), json_text(h, "channel"));
                let said = or(one(&h["message"], &["text"]), one(h, &["text", "summary"]));
                let came = one(&h["result"], &["summary", "reason", "outcome"]);
                out.append(&two(&from, format!("{said}\n{came}").trim()));
            })
            .upcast()
        },
    );
    card(&[
        &heading("On this account"),
        &results,
        &quality,
        &trend,
        &exits,
        &history,
    ])
}
