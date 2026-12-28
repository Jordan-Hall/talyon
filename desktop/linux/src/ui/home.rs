//! The first page: how the account stands, what is open, and what is coming.

use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::app;
use super::kit::*;
use super::orders::{digits, name};
use super::trades::watch_prices;
use crate::core::calendar::{self, Release};
use crate::core::json::{int, list, num, num_opt, text as json_text, words};
use crate::core::markets::{friendly, now_ms};
use crate::core::money;
use crate::core::price_axis::format_price;
use crate::core::signals;

pub fn page() -> gtk::Widget {
    let on = app().desk.switches().unwrap_or_default();
    let standing = live(
        || {
            let d = &app().desk;
            let s = d.now().map(|t| {
                (
                    t.state.equity,
                    t.state.balance,
                    t.state.positions.len(),
                    t.state.today.as_ref().map(|t| t.start_equity),
                )
            });
            format!(
                "{:?} {:?} {:?} {:?}",
                d.active().map(|a| (a.id, a.name)),
                d.status(),
                s,
                d.auth.user().map(|u| u.name)
            )
        },
        || standing().upcast(),
    );
    let armed = live(
        || {
            format!(
                "{:?} {:?}",
                app().desk.armed(),
                app().desk.active().map(|a| a.paper())
            )
        },
        || {
            let d = &app().desk;
            let all = d.armed();
            // Home is about the account in use: on paper, a broker's account elsewhere is under Accounts.
            if all.is_empty() || d.active().is_some_and(|a| a.paper()) {
                return column(0).upcast();
            }
            let c = card(&[&row(
                &heading("Trading now"),
                &[&go_button("Accounts", "/settings/accounts")],
            )]);
            for a in all {
                c.append(&two(&a.login.to_string(), &a.words()));
            }
            c.upcast()
        },
    );
    let open = live(
        || {
            app().desk.now().map_or(String::new(), |t| {
                format!(
                    "{} {:?} {}",
                    t.account.id,
                    t.state
                        .positions
                        .iter()
                        .map(|p| (p.ticket, p.volume, p.sl, format!("{:.2}", p.net)))
                        .collect::<Vec<_>>(),
                    t.state.orders.len()
                )
            })
        },
        || open_trades().upcast(),
    );
    let cards = columns(&[&open, &prices()]);
    cards.append(&section(
        "Latest signals",
        "/signals",
        signed(
            "Each call from your channels shows here in plain English.",
            || {
                loaded(
                    "your signals",
                    || app_desk().0.ask_hub("GET", "/v1/signals?limit=3", None),
                    |v, _| latest(&v),
                )
            },
        ),
    ));
    cards.append(&section(
        "Calendar",
        "/calendar",
        signed(
            "The week’s releases show here once you are signed in.",
            || {
                loaded(
                    "the calendar",
                    || app_desk().0.ask_hub("GET", "/v1/market/calendar", None),
                    |v, _| news(&v),
                )
            },
        ),
    ));
    if on.contains("journal") {
        cards.append(&section(
            "Journal",
            "/history",
            signed("Your journal shows here once you are signed in.", || {
                loaded(
                    "your journal",
                    || app_desk().0.ask_hub("GET", "/v1/me/journal/summary", None),
                    |v, _| journal(&v),
                )
            }),
        ));
    }
    if on.contains("live_calls") {
        cards.append(&section(
            "Live calls",
            "/live-calls",
            signed("Calls show here once you are signed in.", || {
                loaded(
                    "the next live call",
                    || app_desk().0.ask_hub("GET", "/v1/live-calls/next", None),
                    |v, _| next(&v["session"], "No call is scheduled yet."),
                )
            }),
        ));
    }
    if on.contains("hubs_and_events") {
        cards.append(&section(
            "Events",
            "/events",
            signed("Events show here once you are signed in.", || {
                loaded(
                    "the next event",
                    || app_desk().0.ask_hub("GET", "/v1/events/next", None),
                    |v, _| {
                        next(
                            if v["event"].is_object() {
                                &v["event"]
                            } else {
                                &v
                            },
                            "Nothing is scheduled yet.",
                        )
                    },
                )
            }),
        ));
    }
    super::kit::page(&[&super::orders::waiting_card(), &unfinished(), &standing, &armed, &cards])
}

/// Orders that stopped half-way come first. Nothing more is sent until a button is pressed.
fn unfinished() -> gtk::Widget {
    live(
        || format!("{:?}", app().desk.now().map(|t| t.state.unfinished.clone())),
        || {
            let host = super::kit::column(12);
            for u in app().desk.now().map(|t| t.state.unfinished.clone()).unwrap_or_default() {
                let c = card(&[&heading(&u.title)]);
                for (title, lines) in [("In place", &u.in_place), ("Not in place", &u.missing)] {
                    if !lines.is_empty() {
                        c.append(&super::kit::strong(title));
                        lines.iter().for_each(|w| c.append(&text(&format!("{}.", w.trim_end_matches('.')))));
                    }
                }
                for (button, note) in [(&u.finish, &u.finish_note), (&u.cancel, &u.cancel_note)] {
                    if !note.is_empty() {
                        c.append(&quiet(&if button.is_empty() { note.clone() } else { format!("{button}: {note}") }));
                    }
                }
                let buttons = wrapped(&[]);
                for (label, press) in [(&u.finish, "finish"), (&u.cancel, "cancel")] {
                    if label.is_empty() {
                        continue;
                    }
                    let path = format!("/orders/plan/{}/{press}", u.id);
                    let b = super::kit::work_button(
                        label,
                        move || {
                            let on = app().desk.now()?;
                            let (d, path) = (app_desk(), path.clone());
                            Some(super::kit::job(move || {
                                let answer = d.0.core(&on, "POST", &path, Some(&serde_json::json!({})))?;
                                if press == "finish" { crate::core::engine_state::Unfinished::came(&answer) } else { Ok("Done. Nothing more is sent.".into()) }
                            }))
                        },
                        || app().again(),
                    );
                    if press == "finish" {
                        b.add_css_class("suggested-action");
                    }
                    buttons.append(&b);
                }
                c.append(&buttons);
                host.append(&c);
            }
            host.upcast()
        },
    )
    .upcast()
}

fn section(title: &str, to: &str, body: impl IsA<gtk::Widget>) -> gtk::Box {
    let open = named(
        go_button("Open", to),
        &format!("Open {}", title.to_lowercase()),
    );
    let c = card(&[&row(&heading(title), &[&open]), &body]);
    c.set_valign(gtk::Align::Start);
    c
}

fn signed(why: &'static str, build: impl Fn() -> gtk::Widget + 'static) -> gtk::Widget {
    live(
        || format!("{:?}", app().desk.auth.user().map(|u| u.id)),
        move || {
            if app().desk.signed_in() {
                build()
            } else {
                stack(
                    8,
                    &[
                        &quiet(why),
                        &wrapped(&[&button("Sign in", super::accounts::sign_in)]),
                    ],
                )
                .upcast()
            }
        },
    )
    .upcast()
}

fn greeting() -> &'static str {
    match glib::DateTime::now_local().map_or(12, |d| d.hour()) {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

fn standing() -> gtk::Box {
    let d = &app().desk;
    let who = d
        .auth
        .user()
        .map(|u| u.name.split(' ').next().unwrap_or_default().to_string())
        .filter(|n| !n.is_empty())
        .map_or(String::new(), |n| format!(", {n}"));
    let (a, now) = (d.active(), d.now());
    let words = match (&a, &now) {
        (None, _) => "No account in use yet.".to_string(),
        (Some(a), None) => format!(
            "{}: {}",
            a.name,
            d.status().map_or("not connected".into(), |s| format!(
                "{} {}",
                s.mark(),
                s.title
            ))
        ),
        (_, Some(t)) => match t.state.positions.len() {
            0 => "Nothing open.".into(),
            1 => "1 trade open.".into(),
            n => format!("{n} trades open."),
        },
    };
    let title = heading(&words);
    let c = card(&[&quiet(&format!("{}{who}", greeting())), &title]);
    if let Some(t) = &now {
        let s = &t.state;
        let m = |v: f64| money::format(v, &s.currency, false);
        let today = s
            .today
            .as_ref()
            .filter(|t| t.start_equity > 0.0)
            .map(|t| (s.equity - t.start_equity, t.for_percent()));
        let f = figures(&[("Equity", m(s.equity)), ("Balance", m(s.balance))]);
        let v = text(&today.map_or("Reading…".into(), |(v, from)| {
            format!(
                "{} ({:.2}%)",
                money::words(v, &s.currency),
                ((s.equity / from - 1.0) * 100.0).abs()
            )
        }));
        v.add_css_class("figure");
        v.set_wrap(false);
        if let Some((v2, _)) = today {
            paint(&v, v2);
        }
        let how = s.today.as_ref().map_or("", |t| t.start_note.as_str());
        let today_label = if how.is_empty() { "Today".to_string() } else { format!("Today, {how}") };
        f.insert_child_after(&stack(2, &[&quiet(&today_label), &v]), f.first_child().as_ref());
        c.append(&f);
    }
    if a.is_none() {
        c.append(&text("Your balance, open trades and today’s result appear here once an account is in use. The chart already works."));
        c.append(&wrapped(&[
            &primary("Add an account", || app().go("/settings/accounts?add")),
            &go_button("Open the chart", "/chart"),
        ]));
    } else {
        c.append(&wrapped(&[
            &primary("Open the chart", || app().go("/chart")),
            &go_button("See your trades", "/trade"),
        ]));
    }
    c
}

fn open_trades() -> gtk::Box {
    let Some(t) = app().desk.now() else {
        return section(
            "Open trades",
            "/trade",
            quiet("They show here once an account is connected."),
        );
    };
    let s = &t.state;
    let all = column(10);
    if s.positions.is_empty() {
        all.append(&quiet("Nothing open."));
    }
    for p in s.positions.iter().take(5) {
        let from = format!(
            "From {}{}",
            format_price(p.entry, digits(s, &p.symbol, p.entry)),
            if p.sl > 0.0 { "" } else { ", no stop" }
        );
        all.append(&row(&two(&name(p), &from), &[&result(p.net, &s.currency)]));
    }
    if s.positions.len() > 5 {
        all.append(&quiet(&format!("And {} more.", s.positions.len() - 5)));
    }
    if !s.orders.is_empty() {
        all.append(&quiet(&format!(
            "{} waiting {}.",
            s.orders.len(),
            if s.orders.len() == 1 {
                "order"
            } else {
                "orders"
            }
        )));
    }
    section("Open trades", "/trade", all)
}

fn prices() -> gtk::Box {
    let all = column(8);
    for m in app().state.borrow().markets.iter().take(5).cloned() {
        let p = quiet("");
        watch_prices(&p, m.clone());
        let to = m.clone();
        all.append(&row(
            &stack(2, &[&strong(&friendly(&m)), &p]),
            &[&named(
                button("Chart", move || app().show_market(&to)),
                &format!("Open {} on the chart", friendly(&m)),
            )],
        ));
    }
    section("Your markets", "/markets", all)
}

fn latest(v: &Value) -> gtk::Widget {
    let all = column(10);
    for x in list(v, "events").into_iter().take(3) {
        let who = Some(json_text(x, "channel"))
            .filter(|c| !c.is_empty())
            .unwrap_or("Channel".into());
        all.append(&two(
            signals::lines(x)
                .first()
                .map_or(signals::kind(x), String::as_str),
            &format!("{who}, {}", when(int(x, "at_ms") / 1000)),
        ));
    }
    if all.first_child().is_none() {
        all.append(&quiet(
            "None yet. Each call from your channels shows here in plain English.",
        ));
    }
    all.upcast()
}

fn news(v: &Value) -> gtk::Widget {
    let Ok(all) = calendar::read(v) else {
        return text("▲ The calendar did not load, so check for news before you trade.").upcast();
    };
    let now = now_ms() / 1000;
    let coming: Vec<Release> = all
        .into_iter()
        .filter(|r| r.time > now && r.time < now + 2 * calendar::DAY)
        .collect();
    let mut money: Vec<String> = coming
        .iter()
        .map(|r| r.currency.clone())
        .filter(|c| !c.is_empty())
        .collect();
    money.sort();
    money.dedup();
    let host = column(8);
    show_news(
        &host,
        Rc::new(coming),
        Rc::new(money),
        Rc::new(RefCell::new(String::new())),
    );
    host.upcast()
}

fn show_news(
    host: &gtk::Box,
    all: Rc<Vec<Release>>,
    money: Rc<Vec<String>>,
    only: Rc<RefCell<String>>,
) {
    clear(host);
    let now = only.borrow().clone();
    if money.len() > 1 {
        let choices: Vec<(&str, &str)> = std::iter::once(("", "All"))
            .chain(money.iter().map(|m| (m.as_str(), m.as_str())))
            .collect();
        let (h, a, m, o) = (host.downgrade(), all.clone(), money.clone(), only.clone());
        host.append(&chips(&choices, &now, move |k| {
            o.replace(k.into());
            let (h, a, m, o) = (h.clone(), a.clone(), m.clone(), o.clone());
            glib::idle_add_local_once(move || {
                if let Some(h) = h.upgrade() {
                    show_news(&h, a, m, o);
                }
            });
        }));
    }
    let shown: Vec<&Release> = all
        .iter()
        .filter(|r| now.is_empty() || r.currency == now)
        .take(5)
        .collect();
    if shown.is_empty() {
        host.append(&quiet("Nothing scheduled in the next two days."));
    }
    for r in shown {
        host.append(&two(
            format!("{} {}", r.currency, r.name).trim(),
            &format!("{}, {}", r.mark(), when(r.time)),
        ));
    }
}

fn journal(v: &Value) -> gtk::Widget {
    let s = &v["summary"];
    let log = wrapped(&[&go_button("Log a trade", "/journal/new")]);
    let n = int(s, "trades");
    if n == 0 {
        return stack(8, &[&quiet("No closed trades in your journal yet. Your phone adds the ones it sees, and you can log a trade here."), &log]).upcast();
    }
    let money_in = words(s, "currencies");
    let f = figures(&[
        (
            "Journal net",
            money::words(
                num(s, "net"),
                if money_in.len() == 1 {
                    &money_in[0]
                } else {
                    ""
                },
            ),
        ),
        (
            "Win rate",
            num_opt(s, "win_rate").map_or("—".into(), |w| format!("{:.0}%", w * 100.0)),
        ),
        ("Closed trades", n.to_string()),
    ]);
    stack(
        10,
        &[
            &f,
            &quiet(&format!(
                "{} won, {} lost.",
                int(s, "wins"),
                int(s, "losses")
            )),
            &log,
        ],
    )
    .upcast()
}

fn next(v: &Value, none: &str) -> gtk::Widget {
    let title = json_text(v, "title");
    if title.is_empty() {
        return quiet(none).upcast();
    }
    let who = json_text(&v["educator"], "name");
    two(
        &title,
        &format!(
            "{}{}",
            if who.is_empty() {
                String::new()
            } else {
                format!("{who}, ")
            },
            when(int(v, "starts_ms") / 1000)
        ),
    )
    .upcast()
}
