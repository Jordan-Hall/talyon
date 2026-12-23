//! Prices of the member's own markets, price alerts, and economic releases.

use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use libadwaita::prelude::PreferencesGroupExt;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::app;
use super::chart_page::known_markets;
use super::kit::*;
use crate::core::alerts::{self, Form, DIRECTIONS, KINDS, SIDES, SOUNDS, WINDOWS};
use crate::core::calendar::{self, Release, DAY};
use crate::core::clock;
use crate::core::history::day_number;
use crate::core::json::{capital, flag, int, list, text as json_text};
use crate::core::markets::{
    self, friendly, now_ms, same_market, toggled, with_symbol, with_traded, Quote,
    KINDS as SORTS_OF_MARKET, USUAL,
};
use crate::core::money;
use crate::core::price_axis::{digits_by_size, format_price};

// ---- markets ---------------------------------------------------------------------

struct M {
    kind: RefCell<String>,
    sort: RefCell<String>,
    map: Cell<bool>,
    filter: RefCell<String>,
    adding: Cell<bool>,
    /// The first price seen of each since the page was opened.
    first: RefCell<HashMap<String, f64>>,
}

fn listed() -> Vec<String> {
    let mine = app().state.borrow().markets.clone();
    match app().desk.now() {
        Some(on) => with_traded(&mine, on.state.trades().map(|t| t.symbol.as_str())),
        None => mine,
    }
}

fn traded(symbol: &str) -> usize {
    app().desk.now().map_or(0, |on| {
        on.state
            .trades()
            .filter(|t| same_market(&t.symbol, symbol))
            .count()
    })
}

fn digits(symbol: &str, q: &Quote) -> usize {
    let d = &app().desk;
    d.now()
        .filter(|_| d.shows_broker())
        .and_then(|on| {
            on.state
                .broker_symbol(symbol)
                .and_then(|s| on.state.specs.get(&s).map(|x| x.digits))
        })
        .unwrap_or_else(|| digits_by_size(q.bid))
}

pub fn page() -> gtk::Widget {
    let m = Rc::new(M {
        kind: RefCell::new("All".into()),
        sort: RefCell::new("yours".into()),
        map: Cell::new(false),
        filter: RefCell::default(),
        adding: Cell::new(false),
        first: RefCell::default(),
    });
    let from = quiet("");
    live_words(&from, |l| {
        let d = &app().desk;
        let at = d.active().filter(|a| !a.paper() && d.shows_broker());
        l.set_text(&match at {
            Some(a) => format!("Prices from {}. Markets you trade are added for you.", a.server),
            None => "Live public prices. Your broker’s own may differ a little. Markets you trade are added for you.".into(),
        });
    });
    // The search box stays while the list under it is made again.
    let (b, search) = field("Filter your markets", "", "Such as gold or EUR", 24);
    let turn = Rc::new(Cell::new(0u32));
    let (a, t) = (m.clone(), turn.clone());
    let list = live(
        move || {
            format!(
                "{} {:?} {} {}",
                t.get(),
                listed(),
                app().desk.now().map_or(0, |on| on.state.trades().count()),
                app().desk.shows_broker()
            )
        },
        move || {
            let a = a.clone();
            redrawn(move |again| market_list(&a, again)).upcast()
        },
    );
    let (k, t) = (m.clone(), turn);
    let l = list.downgrade();
    search.connect_changed(move |e| {
        k.filter.replace(e.text().trim().to_string());
        t.set(t.get() + 1);
        // The place looks at what it was made from when it is told of a change.
        if l.upgrade().is_some() {
            app().desk.look_soon();
        }
    });
    super::kit::page(&[&from, &b, &list])
}

fn market_list(m: &Rc<M>, again: &Again) -> gtk::Widget {
    let mut all = listed();
    app().desk.watch(all.clone());
    let set = |f: fn(&M, &str)| {
        let (m, again) = (m.clone(), again.clone());
        move |v: &str| {
            f(&m, v);
            again.draw();
        }
    };
    let (kind, sort) = (m.kind.borrow().clone(), m.sort.borrow().clone());
    let head = stack(
        10,
        &[
            &chips(
                &SORTS_OF_MARKET.map(|k| (k, k)),
                &kind,
                set(|m, v| {
                    m.kind.replace(v.into());
                }),
            ),
            &wrapped(&[
                &pick(
                    "Show as",
                    &[("list", "A list"), ("map", "Moves since you opened this")],
                    if m.map.get() { "map" } else { "list" },
                    set(|m, v| m.map.set(v == "map")),
                ),
                &pick(
                    "Order",
                    &[
                        ("yours", "Your own order"),
                        ("open", "Open trades first"),
                        ("spread", "Tightest spread"),
                        ("az", "A to Z"),
                    ],
                    &sort,
                    set(|m, v| {
                        m.sort.replace(v.into());
                    }),
                ),
            ]),
        ],
    );
    let (m2, a) = (m.clone(), again.clone());
    let add = primary(
        if m.adding.get() {
            "Done adding"
        } else {
            "Add a market"
        },
        move || {
            m2.adding.set(!m2.adding.get());
            a.draw();
        },
    );
    let out = stack(14, &[&head, &wrapped(&[&add])]);
    if m.adding.get() {
        out.append(&adding(again));
    }
    let filter = m.filter.borrow().clone();
    if !filter.is_empty() {
        let found: BTreeSet<String> = markets::find(&all, &filter).into_iter().collect();
        all.retain(|s| found.contains(s));
    }
    all.retain(|s| match kind.as_str() {
        "All" => true,
        "Open" => traded(s) > 0,
        k => markets::kind(s) == k,
    });
    match sort.as_str() {
        "open" => all.sort_by_key(|s| std::cmp::Reverse(traded(s))),
        "az" => all.sort(),
        "spread" => {
            let tight = |s: &String| {
                app()
                    .desk
                    .quote(s)
                    .filter(|q| q.bid > 0.0 && q.ask >= q.bid)
                    .map_or(f64::MAX, |q| (q.ask - q.bid) / q.bid)
            };
            all.sort_by(|a, b| tight(a).total_cmp(&tight(b)));
        }
        _ => {}
    }
    if all.is_empty() {
        out.append(&card(&[&quiet(if kind == "Open" {
            "Nothing open."
        } else {
            "None of your markets match."
        })]));
    } else if m.map.get() {
        let f = wrapped(&[]);
        for s in &all {
            f.append(&tile(m, s));
        }
        out.append(&f);
    } else {
        let c = card(&[]);
        for s in &all {
            c.append(&market_row(s, again));
        }
        out.append(&c);
    }
    out.upcast()
}

/// Words that follow the price of one market.
fn priced(symbol: &str, f: impl Fn(&gtk::Label, &Quote) + 'static) -> gtk::Label {
    let l = strong("—");
    l.set_wrap(false);
    let s = symbol.to_string();
    live_words(&l, move |l| {
        if let Some(q) = app().desk.quote(&s).filter(|q| q.bid > 0.0) {
            f(l, &q);
        }
    });
    l
}

fn tile(m: &Rc<M>, symbol: &str) -> gtk::Button {
    let (s, k) = (symbol.to_string(), m.clone());
    let price = priced(symbol, {
        let s = s.clone();
        move |l, q| l.set_text(&format_price(q.bid, digits(&s, q)))
    });
    let moved = priced(symbol, {
        let s = s.clone();
        move |l, q| {
            let first = *k.first.borrow_mut().entry(s.clone()).or_insert(q.bid);
            let v = (q.bid / first - 1.0) * 100.0;
            l.set_text(&if v.abs() < 0.005 {
                "– 0.00%".into()
            } else {
                format!("{}{:.2}%", if v > 0.0 { "▲ +" } else { "▼ −" }, v.abs())
            });
            paint(l, v);
        }
    });
    let b = gtk::Button::builder()
        .child(&stack(2, &[&strong(&friendly(symbol)), &price, &moved]))
        .width_request(168)
        .build();
    b.connect_clicked(move |_| app().show_market(&s));
    named(b, &format!("{}. Open its chart", friendly(symbol)))
}

fn market_row(symbol: &str, again: &Again) -> gtk::Box {
    let s = symbol.to_string();
    let side = |word: &str, f: fn(&Quote) -> f64| {
        let k = s.clone();
        let p = priced(symbol, move |l, q| {
            l.set_text(&format_price(f(q), digits(&k, q)))
        });
        p.set_xalign(1.0);
        let n = quiet(word);
        n.set_xalign(1.0);
        let b = stack(0, &[&n, &p]);
        b.set_width_request(74);
        b
    };
    let k = s.clone();
    let spread = priced(symbol, move |l, q| {
        l.set_text(&match markets::spread(&k, q, digits(&k, q)).as_str() {
            "—" => String::new(),
            s => format!("spread {s}"),
        })
    });
    spread.set_text("");
    spread.remove_css_class("strong");
    spread.add_css_class("dim-label");
    let k = s.clone();
    let open = quiet("");
    live_words(&open, move |l| {
        let Some(on) = app().desk.now() else {
            return l.set_visible(false);
        };
        let mine: Vec<_> = on
            .state
            .positions
            .iter()
            .filter(|p| same_market(&p.symbol, &k))
            .collect();
        let waits = on
            .state
            .orders
            .iter()
            .filter(|p| same_market(&p.symbol, &k))
            .count();
        let mut said = vec![];
        if !mine.is_empty() {
            said.push(format!(
                "{} open, {}",
                mine.len(),
                money::words(mine.iter().map(|p| p.net).sum(), &on.state.currency)
            ));
        }
        if waits > 0 {
            said.push(format!("{waits} waiting"));
        }
        l.set_text(&said.join(", "));
        l.set_visible(!said.is_empty());
    });
    let name = friendly(symbol);
    let about = if name == symbol {
        String::new()
    } else {
        symbol.to_string()
    };
    let (title, about) = (strong(&name), quiet(&about));
    for l in [&title, &about, &spread] {
        l.set_wrap(false);
        l.set_xalign(0.0);
    }
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    spread.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let chart = gtk::Button::builder()
        .child(&stack(0, &[&title, &line(&[&about, &spread]), &open]))
        .hexpand(true)
        .build();
    chart.add_css_class("flat");
    let k = s.clone();
    chart.connect_clicked(move |_| app().show_market(&k));
    let (k, a, n) = (s.clone(), again.clone(), name.clone());
    let off = named(
        button("×", move || {
            if traded(&k) > 0 {
                return tell(&format!(
                    "{n} has a trade or an order, so it stays on the list until that is closed."
                ));
            }
            toggle(&k);
            a.draw();
        }),
        &format!("Take {name} off your markets"),
    );
    row(
        &named(chart, &format!("{name}. Open its chart")),
        &[&side("▼ Sell", |q| q.bid), &side("▲ Buy", |q| q.ask), &off],
    )
}

fn toggle(symbol: &str) {
    let before = app().state.borrow().markets.clone();
    if before.len() == 1 && before[0] == symbol {
        return tell("Keep at least one market on your list.");
    }
    app().change(|s| s.markets = toggled(&before, symbol));
}

fn adding(again: &Again) -> gtk::Box {
    let (b, e) = field(
        "Search every market",
        "",
        "Such as EURUSD, NAS100 or oil",
        30,
    );
    let results = column(0);
    let mut pool = known_markets();
    for s in USUAL {
        if !pool.iter().any(|p| p == s) {
            pool.push(s.into());
        }
    }
    let (pool, r) = (Rc::new(pool), results.clone());
    fn fill(host: &gtk::Box, pool: &Rc<Vec<String>>, q: &str) {
        clear(host);
        let found = markets::find(pool, q);
        if found.is_empty() {
            return host.append(&quiet(&format!("No market found for “{}”.", q.trim())));
        }
        let mine = app().state.borrow().markets.clone();
        let f = wrapped(&[]);
        for s in found.into_iter().take(40) {
            let on = mine.contains(&s);
            let (h, p, q, k) = (host.downgrade(), pool.clone(), q.to_string(), s.clone());
            let b = button(
                &if on {
                    format!("✓ {}", with_symbol(&s))
                } else {
                    with_symbol(&s)
                },
                move || {
                    toggle(&k);
                    let (h, p, q) = (h.clone(), p.clone(), q.clone());
                    glib::idle_add_local_once(move || {
                        if let Some(h) = h.upgrade() {
                            fill(&h, &p, &q);
                        }
                    });
                },
            );
            b.add_css_class("chip");
            if on {
                b.add_css_class("chosen");
            }
            f.append(&named(
                b,
                &if on {
                    format!("{}, on your list. Take it off", friendly(&s))
                } else {
                    format!("Add {}", friendly(&s))
                },
            ));
        }
        host.append(&f);
    }
    fill(&results, &pool, "");
    e.connect_changed(move |e| fill(&r, &pool, &e.text()));
    let a = again.clone();
    card(&[
        &b,
        &results,
        &quiet("Press one to add it or take it off. They join your list when you press Done."),
        &wrapped(&[&button("Show them in the list", move || a.draw())]),
    ])
}

// ---- price alerts ----------------------------------------------------------------

pub fn alerts_page() -> gtk::Widget {
    let body = signed_in(
        "Alerts are kept with your account, so all your devices share them.",
        || {
            let d = app_desk();
            work(
                move || d.0.refresh_alerts(),
                |r| {
                    if let Err(e) = r {
                        tell(&format!("▲ Could not refresh your alerts. {e}"));
                    }
                },
            );
            let editing: Rc<RefCell<Option<Value>>> = Rc::default();
            let e = editing.clone();
            let host: Rc<RefCell<Option<Again>>> = Rc::default();
            let h = host.clone();
            let made = redrawn(move |again| {
                h.replace(Some(again.clone()));
                let now = e.borrow().clone();
                let (e, a) = (e.clone(), again.clone());
                alert_form(now, move || {
                    e.replace(None);
                    a.draw();
                })
            });
            let list = live(
                || format!("{:?}", app().desk.alerts()),
                move || {
                    let (editing, host) = (editing.clone(), host.clone());
                    alert_list(move |a| {
                        editing.replace(Some(a));
                        if let Some(h) = host.borrow().as_ref() {
                            h.draw();
                        }
                    })
                },
            );
            stack(14, &[&made, &card(&[&heading("Your alerts"), &list])]).upcast()
        },
    );
    super::kit::page(&[&quiet("Tells you when a price is reached. The server watches them, so they work with this computer off and reach your phone too."), &body])
}

fn alert_list(edit: impl Fn(Value) + 'static) -> gtk::Widget {
    let edit = Rc::new(edit);
    let mut all = app().desk.alerts();
    if all.is_empty() {
        return quiet("None yet.").upcast();
    }
    all.sort_by_key(|a| !alerts::live(a));
    let out = column(10);
    for a in all {
        let (id, said) = (json_text(&a, "id"), alerts::words(&a));
        let at = |k: &str| Some(int(&a, k)).filter(|v| *v > 0).map(|v| when(v / 1000));
        let about: Vec<String> = [
            alerts::status(&a),
            if json_text(&a, "repeat") == "every" {
                "Every time".into()
            } else {
                "Once".into()
            },
            at("last_fired_ms")
                .map(|w| format!("Last went off {w}"))
                .unwrap_or_default(),
            at("expires_ms")
                .map(|w| format!("Until {w}"))
                .unwrap_or_default(),
            match json_text(&a, "side").as_str() {
                "" | "mid" => String::new(),
                s => format!("Watches the {s} price"),
            },
            json_text(&a, "note"),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
        let (paused, live) = (
            flag(&a, "paused") || json_text(&a, "status") == "paused",
            alerts::live(&a),
        );
        let turn = if paused {
            "Resume"
        } else if live {
            "Pause"
        } else {
            "Watch again"
        };
        let (e, one) = (edit.clone(), a.clone());
        let (draft, k, to_pause) = (
            alerts::paused(&a, live && !paused),
            id.clone(),
            live && !paused,
        );
        let switch = work_button(
            turn,
            move || {
                let (d, draft, id) = (app_desk(), draft.clone(), k.clone());
                Some(job(move || {
                    d.0.save_alert(Some(&id), &draft).map(|()| {
                        if to_pause {
                            "Paused."
                        } else {
                            "Watching again."
                        }
                        .into()
                    })
                }))
            },
            || {},
        );
        let s = said.clone();
        let gone = button("Remove", move || {
            let id = id.clone();
            ask("Remove this alert?", &s, "Remove it", true, move || {
                let (d, id) = (app_desk(), id.clone());
                run(
                    job(move || d.0.remove_alert(&id).map(|()| "Removed.".into())),
                    |_| {},
                );
            });
        });
        out.append(&row(
            &two(&said, &about.join(". ")),
            &[
                &named(
                    button("Edit", move || e(one.clone())),
                    &format!("Edit: {said}"),
                ),
                &named(switch, &format!("{turn}: {said}")),
                &named(gone, &format!("Remove: {said}")),
            ],
        ));
    }
    out.upcast()
}

fn alert_form(old: Option<Value>, done: impl Fn() + 'static) -> gtk::Widget {
    let done = Rc::new(done);
    let start = old.as_ref().map_or_else(
        || Form::new(&app().state.borrow().panes[0].symbol, None),
        Form::of,
    );
    let id = old.as_ref().map(|a| json_text(a, "id"));
    let f = Rc::new(RefCell::new(start.clone()));
    let set = |g: fn(&mut Form, String)| {
        let f = f.clone();
        move |v: &str| g(&mut f.borrow_mut(), v.into())
    };
    let typed = |label: &str, value: &str, hint: &str, wide: i32, g: fn(&mut Form, String)| {
        let (b, e) = field(label, value, hint, wide);
        let set = set(g);
        e.connect_changed(move |e| set(&e.text()));
        b
    };
    let k = f.clone();
    let asks = redrawn(move |again| {
        let now = k.borrow().clone();
        let pick_to = |label: &str, all: &[(&str, &str)], v: &str, g: fn(&mut Form, String)| {
            let k = k.clone();
            pick(label, all, v, move |v| g(&mut k.borrow_mut(), v.into()))
        };
        let type_to = |label: &str, v: &str, g: fn(&mut Form, String)| {
            let k = k.clone();
            let (b, e) = field(label, v, "", 12);
            e.connect_changed(move |e| g(&mut k.borrow_mut(), e.text().to_string()));
            b
        };
        let (k2, a) = (k.clone(), again.clone());
        // One made elsewhere on order flow is kept as it is: this form has no such kind.
        let mut kinds = KINDS.to_vec();
        if !kinds.iter().any(|x| x.0 == now.kind) {
            kinds.push((&now.kind, "Order flow, set elsewhere"));
        }
        let row = wrapped(&[&pick("When the price", &kinds, &now.kind, move |v| {
            k2.borrow_mut().kind = v.into();
            a.draw();
        })]);
        match now.kind.as_str() {
            "pct_move" => {
                row.append(&type_to("Move, %", &now.percent, |f, v| f.percent = v));
                row.append(&pick_to("Within", &WINDOWS, &now.window, |f, v| {
                    f.window = v
                }));
                row.append(&pick_to(
                    "Direction",
                    &DIRECTIONS,
                    &now.direction,
                    |f, v| f.direction = v,
                ));
            }
            "cross" => {
                row.append(&type_to("Price", &now.level, |f, v| f.level = v));
                row.append(&pick_to(
                    "Direction",
                    &DIRECTIONS,
                    &now.direction,
                    |f, v| f.direction = v,
                ));
            }
            "above" | "below" => row.append(&type_to("Price", &now.level, |f, v| f.level = v)),
            _ => {}
        }
        row.upcast()
    });
    let pause = typed(
        "Pause between, in minutes",
        &start.pause_minutes,
        "",
        8,
        |f, v| f.pause_minutes = v,
    );
    pause.set_visible(start.every);
    let every = Toggle::new(
        "Every time",
        "Off: it goes off once and stops.",
        start.every,
    );
    let (k, p) = (f.clone(), pause.clone());
    every.changed(move |on| {
        k.borrow_mut().every = on;
        p.set_visible(on);
    });
    let g = group("", "");
    g.add(&every.row);
    let until = start
        .expires
        .map(|ms| clock::iso(local(ms / 1000))[..10].to_string())
        .unwrap_or_default();
    let (u, end) = field(
        "Until, as year-month-day. Empty is no end",
        &until,
        "2026-12-31",
        14,
    );
    let more = stack(
        10,
        &[
            &wrapped(&[
                &pick("Price watched", &SIDES, &start.side, set(|f, v| f.side = v)),
                &pick(
                    "Sound on your phone",
                    &SOUNDS,
                    &start.sound,
                    set(|f, v| f.sound = v),
                ),
                &u,
            ]),
            &typed(
                "Also send to this web address",
                &start.webhook,
                "https://",
                36,
                |f, v| f.webhook = v,
            ),
        ],
    );
    let options = gtk::Expander::builder()
        .label("More options")
        .child(&more)
        .build();
    let new = id.is_none();
    let (d, f2) = (done.clone(), f.clone());
    let save = work_then(
        if new { "Set the alert" } else { "Save" },
        move || {
            let day = end.text().trim().to_string();
            let mut form = f2.borrow().clone();
            form.expires = if day.is_empty() {
                None
            } else if day == until {
                form.expires
            } else {
                let Some(n) = day_number(&day) else {
                    tell("Write the last day as year-month-day, such as 2026-12-31.");
                    return None;
                };
                // To the end of that day here.
                let guess = (n + 1) * DAY - 1;
                Some((guess - (local(guess) - guess)) * 1000)
            };
            if let Some(p) = form.problem() {
                tell(p);
                return None;
            }
            let (d, draft, id) = (app_desk(), form.to_draft(), id.clone());
            Some(job(move || {
                d.0.save_alert(id.as_deref(), &draft)
                    .map(|()| {
                        if id.is_none() {
                            "Alert set."
                        } else {
                            "Alert saved."
                        }
                        .into()
                    })
                    .map_err(|e| format!("The alert was not saved. {e}"))
            }))
        },
        move |ok| {
            if ok {
                d();
            }
        },
    );
    save.add_css_class("suggested-action");
    let acts = wrapped(&[&save]);
    if !new {
        acts.append(&button("Cancel", move || done()));
    }
    card(&[
        &heading(if new { "New alert" } else { "Edit this alert" }),
        &typed("Market", &start.symbol, "Such as EURUSD", 14, |f, v| {
            f.symbol = v.trim().to_uppercase()
        }),
        &asks,
        &g,
        &pause,
        &typed(
            "Note (optional)",
            &start.note,
            "What you want to remember when it goes off",
            36,
            |f, v| f.note = v,
        ),
        &options,
        &acts,
    ])
    .upcast()
}

// ---- economic releases -----------------------------------------------------------

pub fn calendar_page() -> gtk::Widget {
    let body = signed_in("The calendar shows here once you are signed in.", || {
        loaded(
            "the calendar",
            || app_desk().0.ask_hub("GET", "/v1/market/calendar", None),
            |v, again| {
                let all = match calendar::read(&v) {
                    Ok(all) => Rc::new(all),
                    Err(e) => {
                        let a = again.clone();
                        return notice(&[
                            &text(&format!("▲ {e}")),
                            &wrapped(&[&button("Try again", move || a())]),
                        ])
                        .upcast();
                    }
                };
                let actuals = list(&v, "events")
                    .iter()
                    .any(|e| !json_text(e, "actual").is_empty());
                let look = Rc::new(RefCell::new((
                    "week".to_string(),
                    now_ms() / 1000,
                    String::new(),
                    String::new(),
                )));
                let host = redrawn(move |again| releases(&all, actuals, &look, again));
                // New figures come out through the day.
                let (a, w) = (again.clone(), host.downgrade());
                glib::timeout_add_seconds_local(600, move || match w.upgrade() {
                    Some(w) if w.is_mapped() => {
                        a();
                        glib::ControlFlow::Break
                    }
                    Some(_) => glib::ControlFlow::Continue,
                    None => glib::ControlFlow::Break,
                });
                host.upcast()
            },
        )
    });
    super::kit::page(&[
        &quiet(
            "Economic releases that can move your markets. Times are your own; days are UTC days.",
        ),
        &body,
    ])
}

/// What span is shown, around when, and only which currency and weight.
type Look = Rc<RefCell<(String, i64, String, String)>>;

fn long_day(t: i64) -> String {
    let w = clock::full(t);
    format!("{} {}", w.trim_end_matches(" 00:00"), clock::date(t).0)
}

fn releases(all: &Rc<Vec<Release>>, actuals: bool, look: &Look, again: &Again) -> gtk::Widget {
    let (span, at, currency, weight) = look.borrow().clone();
    let set = |f: Box<dyn Fn(&mut (String, i64, String, String))>| {
        let (look, again) = (look.clone(), again.clone());
        move || {
            f(&mut look.borrow_mut());
            again.draw();
        }
    };
    let (l, a) = (look.clone(), again.clone());
    let spans = chips(
        &[("day", "Day"), ("week", "Week"), ("month", "Month")],
        &span,
        move |v| {
            l.borrow_mut().0 = v.into();
            a.draw();
        },
    );
    let step = |label: &str, name: &str, by: i64| {
        named(
            button(
                label,
                set(Box::new(move |l| {
                    let to = calendar::step(&l.0, l.1, by);
                    l.1 = to;
                })),
            ),
            name,
        )
    };
    let mut known: Vec<(String, String)> = all
        .iter()
        .map(|r| r.currency.clone())
        .filter(|c| !c.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|c| (c.clone(), c))
        .collect();
    known.insert(0, (String::new(), "All currencies".into()));
    let (l, a) = (look.clone(), again.clone());
    let by_currency = pick("Currency", &known, &currency, move |v| {
        l.borrow_mut().2 = v.into();
        a.draw();
    });
    let (l, a) = (look.clone(), again.clone());
    let by_weight = pick(
        "Weight",
        &[
            ("", "Every weight"),
            ("medium", "▲ Medium and ◆ high"),
            ("high", "◆ High only"),
        ],
        &weight,
        move |v| {
            l.borrow_mut().3 = v.into();
            a.draw();
        },
    );
    let moves = line(&[
        &step("‹", &format!("The {span} before"), -1),
        &button("Today", set(Box::new(|l| l.1 = now_ms() / 1000))),
        &step("›", &format!("The next {span}"), 1),
    ]);
    for w in [spans.upcast_ref::<gtk::Widget>(), moves.upcast_ref()] {
        w.set_valign(gtk::Align::End);
    }
    let days = calendar::days(&span, at);
    let last = days[days.len() - 1];
    let title = match span.as_str() {
        "day" => long_day(days[0]),
        "month" => format!(
            "{} {}",
            clock::day(days[0]).trim_start_matches("1 "),
            clock::date(days[0]).0
        ),
        _ => format!(
            "{} to {} {}",
            clock::day(days[0]),
            clock::day(last),
            clock::date(last).0
        ),
    };
    let out = stack(
        14,
        &[
            &wrapped(&[&spans, &moves, &by_currency, &by_weight]),
            &heading(&title),
        ],
    );
    let mut shown: BTreeMap<i64, Vec<&Release>> = BTreeMap::new();
    for r in all.iter() {
        let heavy = weight.is_empty()
            || r.importance == "high"
            || (weight == "medium" && r.importance == "medium");
        if heavy && (currency.is_empty() || r.currency == currency) {
            shown.entry(calendar::day_of(r.time)).or_default().push(r);
        }
    }
    if span == "month" {
        let grid = gtk::Grid::builder()
            .column_spacing(4)
            .row_spacing(4)
            .column_homogeneous(true)
            .build();
        for (i, n) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .iter()
            .enumerate()
        {
            grid.attach(&quiet(n), i as i32, 0, 1, 1);
        }
        let lead = calendar::weekday(days[0]);
        for (i, day) in days.iter().enumerate() {
            let list = shown.get(day);
            let high = list.map_or(0, |l| l.iter().filter(|r| r.importance == "high").count());
            let n = list.map_or(0, Vec::len);
            let said = if n == 0 {
                " ".into()
            } else if high > 0 {
                format!("◆ {high} high")
            } else {
                format!("{n} listed")
            };
            let b = gtk::Button::builder()
                .child(&stack(0, &[&strong(&(i + 1).to_string()), &quiet(&said)]))
                .build();
            let (go, day) = (
                set(Box::new({
                    let day = *day;
                    move |l| {
                        l.0 = "day".into();
                        l.1 = day;
                    }
                })),
                *day,
            );
            b.connect_clicked(move |_| go());
            let b = named(
                b,
                &format!(
                    "{}: {}. Show the day",
                    clock::day(day),
                    if n == 0 {
                        "nothing listed".into()
                    } else {
                        format!("{n} listed, {high} high")
                    }
                ),
            );
            let at = lead + i as i64;
            grid.attach(&b, (at % 7) as i32, (at / 7) as i32 + 1, 1, 1);
        }
        out.append(&card(&[&grid]));
    }
    let now = now_ms() / 1000;
    let mut any = false;
    for day in &days {
        let Some(list) = shown.get(day) else {
            if span != "month" {
                out.append(&card(&[
                    &heading(&long_day(*day)),
                    &quiet("Nothing listed."),
                ]));
            }
            continue;
        };
        any = true;
        let c = card(&[&heading(&format!(
            "{}{}",
            long_day(*day),
            if *day == calendar::day_of(now) {
                ", today"
            } else {
                ""
            }
        ))]);
        for r in list {
            let mut about = capital(&r.figures);
            if !about.is_empty() {
                about.push('.');
            }
            if r.time <= now {
                about = format!("{about} Already out.").trim().to_string();
            }
            let mark = quiet(r.mark());
            mark.set_wrap(false);
            c.append(&row(
                &two(
                    format!("{}  {} {}", clock::hm(local(r.time)), r.currency, r.name).trim(),
                    &about,
                ),
                &[&mark],
            ));
        }
        out.append(&c);
    }
    if !any && span == "month" {
        out.append(&quiet(
            "Nothing listed. The calendar covers the weeks around now.",
        ));
    }
    if !actuals {
        out.append(&quiet("This feed gives forecast and previous only. Look at your news source for the actual figure."));
    }
    out.upcast()
}
