//! Open trades and waiting orders of the account in use, and what can be done
//! with each, or with several at once.

use gtk::prelude::*;
use gtk4 as gtk;
use libadwaita::prelude::PreferencesGroupExt;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::{app, watch};
use super::kit::*;
use super::orders::{self, digits, name};
use crate::core::engine_state::{Snapshot, Trade};
use crate::core::json::{flag, text as json_text};
use crate::core::markets::{friendly, plain as plain_symbol};
use crate::core::money::{self, plain};
use crate::core::orders::Held;
use crate::core::price_axis::format_price;
use crate::core::trade_book::{merge_problem, merged, run_group, Action, Merged};
use crate::service::desk::{place, Trading};

/// Whether new trades are paused, and why.
#[derive(Clone, Default, PartialEq, Debug)]
struct Pause {
    paused: bool,
    stopped: String,
    why: String,
}

#[derive(Default)]
struct S {
    held: RefCell<Pause>,
    picking: Cell<bool>,
    picked: RefCell<BTreeSet<i64>>,
    turn: Cell<u32>,
}

impl S {
    fn again(&self) {
        self.turn.set(self.turn.get() + 1);
        // Seen by the page as a change.
        app().desk.look_soon();
    }
}

fn market(symbol: &str) -> String {
    friendly(&plain_symbol(symbol))
}

pub fn page() -> gtk::Widget {
    let s: Rc<S> = Rc::default();
    let read = {
        let s = s.clone();
        Rc::new(move || {
            let Some(on) = app().desk.now() else { return };
            let (d, s, o) = (app_desk(), s.clone(), on.clone());
            work(
                move || d.0.core(&on, "GET", "/execution", None),
                move |r| {
                    let Ok(v) = r else { return };
                    if app().desk.still(&o) {
                        let a = &v["account"];
                        let now = Pause {
                            paused: flag(a, "paused"),
                            stopped: json_text(a, "hard_stop"),
                            why: json_text(a, "pause_reason"),
                        };
                        if *s.held.borrow() != now {
                            s.held.replace(now);
                            s.again();
                        }
                    }
                },
            );
        })
    };
    let s2 = s.clone();
    let r2 = read.clone();
    let body = with_account(
        "Your balance, open trades and waiting orders appear here.",
        move |_| {
            r2();
            let (k, b, r) = (s2.clone(), s2.clone(), r2.clone());
            live(
                move || shape(&k),
                move || {
                    app()
                        .desk
                        .now()
                        .map_or_else(|| column(0).upcast(), |on| draw(&on, &b, &r))
                },
            )
            .upcast()
        },
    );
    let w = body.downgrade();
    gtk::glib::timeout_add_seconds_local(10, move || match w.upgrade() {
        Some(w) => {
            if w.is_mapped() {
                read();
            }
            gtk::glib::ControlFlow::Continue
        }
        None => gtk::glib::ControlFlow::Break,
    });
    super::kit::page(&[&orders::waiting_card(), &body])
}

/// What the page is made of. The money moves on its own and is not part of it.
fn shape(s: &S) -> String {
    let d = &app().desk;
    let Some(on) = d.now() else {
        return "none".into();
    };
    let all: Vec<String> = on
        .state
        .trades()
        .map(|t| format!("{}:{}:{}:{}:{}", t.ticket, t.volume, t.sl, t.tp, t.entry))
        .collect();
    format!(
        "{} {} {} {:?} {} {} {:?} {:?} {:?} {}",
        on.account.name,
        on.state.armed,
        on.state.transport_up,
        s.held.borrow(),
        d.waiting().is_some(),
        s.picking.get(),
        s.picked.borrow(),
        on.state.groups,
        all,
        s.turn.get()
    )
}

/// A result that keeps up with the price, for these tickets.
fn money_of(tickets: Vec<i64>) -> gtk::Label {
    let l = strong("");
    l.set_wrap(false);
    live_words(&l, move |l| {
        if let Some(on) = app().desk.now() {
            let v: f64 = on
                .state
                .positions
                .iter()
                .filter(|p| tickets.contains(&p.ticket))
                .map(|p| p.net)
                .sum();
            l.set_text(&money::words(v, &on.state.currency));
            paint(l, v);
        }
    });
    l
}

fn figure_of(label: &str, f: fn(&Snapshot) -> f64, result: bool) -> gtk::Box {
    let v = text("");
    v.set_wrap(false);
    v.add_css_class("figure");
    live_words(&v, move |l| {
        if let Some(on) = app().desk.now() {
            let n = f(&on.state);
            l.set_text(&if result {
                money::words(n, &on.state.currency)
            } else {
                money::format(n, &on.state.currency, false)
            });
            if result {
                paint(l, n);
            }
        }
    });
    stack(2, &[&quiet(label), &v])
}

fn draw(on: &Trading, s: &Rc<S>, read: &Rc<impl Fn() + 'static>) -> gtk::Widget {
    let st = &on.state;
    let ready = st.transport_up && app().desk.waiting().is_none();
    let can = ready && st.armed && !on.account.view_only();
    let all = column(14);
    let sums = super::columns::wrapped(
        28,
        &[
            &figure_of("Balance", |s| s.balance, false),
            &figure_of("Equity", |s| s.equity, false),
            &figure_of("Open profit or loss", Snapshot::open_result, true),
            &figure_of("Free margin", |s| s.margin_free, false),
        ],
    );
    all.append(&card(&[&quiet(&place(&on.account)), &sums]));
    if !st.transport_up {
        all.append(&notice(&[&text("▲ Reconnecting to the account. These are the last figures, and nothing can be sent until it is back.")]));
    }
    if on.account.view_only() {
        all.append(&notice(&[&text(
            "This account is view only. It cannot trade.",
        )]));
    } else if !st.armed {
        let (why, fix) = if on.account.paper() {
            ("Trading is paused on this paper account.", "Turn it on")
        } else {
            (
                "○ Disarmed: nothing can be sent to this account until you arm it.",
                "Arm it",
            )
        };
        all.append(&notice(&[&row(&text(why), &[&primary(fix, orders::arm)])]));
    }
    let held = s.held.borrow().clone();
    let stopped = held.paused || !held.stopped.is_empty();
    if !held.stopped.is_empty() {
        all.append(&notice(&[&text(&format!(
            "▲ New trades are stopped: {}",
            held.stopped
        ))]));
    } else if held.paused {
        let why = if held.why.is_empty() {
            String::new()
        } else {
            format!(": {}", held.why)
        };
        all.append(&notice(&[&text(&format!(
            "New trades are paused{why}. Open ones are still managed."
        ))]));
    }

    let winners: Vec<Trade> = st
        .positions
        .iter()
        .filter(|p| p.net > 0.0)
        .cloned()
        .collect();
    let acts = wrapped(&[&usable(
        primary("New order", || app().go("/trade/new")),
        ready,
    )]);
    let first = st.trades().next().map(|t| plain_symbol(&t.symbol));
    acts.append(&button("Open the chart", move || match &first {
        Some(m) => app().show_market(m),
        None => app().go("/chart"),
    }));
    acts.append(&go_button("Your rules", "/rules"));
    // Nothing new can be sent while it is not armed, so there is nothing to pause.
    if !on.account.view_only() && (st.armed || stopped) {
        let (o, r) = (on.clone(), read.clone());
        acts.append(&usable(
            button(
                if stopped {
                    "Resume new trades"
                } else {
                    "Pause new trades"
                },
                move || pause(&o, stopped, r.clone()),
            ),
            ready,
        ));
    }
    let many = |label: &str,
                title: &'static str,
                trades: Vec<Trade>,
                act: fn() -> Action,
                yes: &'static str| {
        let on = on.clone();
        let some = !trades.is_empty();
        usable(
            button(label, move || several(&on, title, &trades, act(), yes)),
            can && some,
        )
    };
    if st.positions.len() > 1 {
        acts.append(&many(
            "Winners to breakeven",
            "Move winners to breakeven?",
            winners.clone(),
            || Action::Breakeven,
            "Move their stops",
        ));
        acts.append(&many(
            "Close all in profit",
            "Close every trade in profit?",
            winners,
            || Action::Close,
            "Close them",
        ));
    }
    if st.orders.len() > 1 {
        acts.append(&many(
            "Cancel all waiting orders",
            "Cancel every waiting order?",
            st.orders.clone(),
            || Action::Close,
            "Cancel them",
        ));
    }
    if !on.account.view_only() && st.trades().next().is_some() {
        acts.append(&usable(
            button("Close everything…", orders::close_everything),
            ready,
        ));
    }
    all.append(&acts);

    let groups = merged(st);
    let inside: BTreeSet<i64> = groups
        .iter()
        .flat_map(|g| g.trades.iter().map(|t| t.ticket))
        .collect();
    all.append(&heading(&format!("Open trades ({})", st.positions.len())));
    if st.positions.is_empty() {
        all.append(&quiet("Nothing open."));
    }
    for g in &groups {
        all.append(&group_card(on, g, can));
    }
    for t in st.positions.iter().filter(|t| !inside.contains(&t.ticket)) {
        all.append(&trade_card(on, t, can));
    }
    all.append(&heading(&format!("Waiting orders ({})", st.orders.len())));
    if st.orders.is_empty() {
        all.append(&quiet("None."));
    }
    for t in st.orders.iter().filter(|t| !inside.contains(&t.ticket)) {
        all.append(&trade_card(on, t, can));
    }
    if can
        && st
            .orders
            .iter()
            .enumerate()
            .any(|(i, a)| st.orders[i + 1..].iter().any(|b| a.symbol == b.symbol))
    {
        let o = on.clone();
        all.append(&wrapped(&[&button(
            "Link two waiting orders…",
            move || link_orders(&o),
        )]));
    }
    let same = st.trades().any(|a| {
        st.trades()
            .any(|b| a.ticket != b.ticket && a.symbol == b.symbol && a.buy() == b.buy())
    });
    if s.picking.get() {
        all.append(&picker(on, s));
    } else if same {
        let s = s.clone();
        all.append(&wrapped(&[&button("Merge trades", move || {
            s.picking.set(true);
            s.again();
        })]));
    }
    all.upcast()
}

/// When one of two waiting orders fills, the other is cancelled.
fn link_orders(on: &Trading) {
    let words = |t: &Trade| {
        format!(
            "{}, waits for {}, #{}",
            name(t),
            format_price(t.entry, digits(&on.state, &t.symbol, t.entry)),
            t.ticket
        )
    };
    let all: Vec<(String, String)> = on
        .state
        .orders
        .iter()
        .map(|t| (t.ticket.to_string(), words(t)))
        .collect();
    let (a, b) = (
        Choice::new("First order", &all, ""),
        Choice::new("Second order", &all, &all[1].0),
    );
    let g = group(
        "",
        "When one fills, the other is cancelled. Both must be on the same market.",
    );
    g.add(&a.row);
    g.add(&b.row);
    let on = on.clone();
    form(
        "Link two waiting orders",
        &g,
        "Link them",
        move || {
            let find = |c: &Choice| {
                c.get()
                    .parse()
                    .ok()
                    .and_then(|t| orders::find(&on.state, t))
            };
            let (Some(a), Some(b)) = (find(&a), find(&b)) else {
                return Err("Choose two orders.".into());
            };
            if a.ticket == b.ticket {
                return Err("Choose two different orders.".into());
            }
            if a.symbol != b.symbol {
                return Err("Both orders must be on the same market.".into());
            }
            let body = json!({ "id": format!("oco-{}", crate::core::orders::uuid()), "symbol": a.symbol, "leg_a_ticket": a.ticket, "leg_b_ticket": b.ticket });
            let (d, on) = (app_desk(), on.clone());
            Ok(job(move || {
                d.0.core(&on, "POST", "/orders/oco", Some(&body)).map(|_| {
                    format!(
                        "Orders #{} and #{} are linked. When one fills, the other is cancelled.",
                        a.ticket, b.ticket
                    )
                })
            }))
        },
        || {},
    );
}

fn trade_card(on: &Trading, t: &Trade, can: bool) -> gtk::Box {
    let d = digits(&on.state, &t.symbol, t.entry);
    let level = |v: f64| {
        if v > 0.0 {
            format_price(v, d)
        } else {
            "None".into()
        }
    };
    let now = quiet("");
    now.set_wrap(false);
    let ticket = t.ticket;
    live_words(&now, move |l| {
        let words = app().desk.now().and_then(|on| {
            let t = orders::find(&on.state, ticket)?;
            let q = on.state.quotes.get(&t.symbol)?;
            // What it would close at, or what a waiting order is waiting against.
            let p = if t.buy() == t.pending() { q.ask } else { q.bid };
            Some(format!(
                "now {}",
                format_price(p, digits(&on.state, &t.symbol, t.entry))
            ))
        });
        l.set_text(&words.unwrap_or_default());
    });
    let from = quiet(&format!(
        "{} {}, #{}",
        if t.pending() { "Waits for" } else { "From" },
        format_price(t.entry, d),
        t.ticket
    ));
    from.set_wrap(false);
    let head = stack(2, &[&strong(&name(t)), &line(&[&from, &now])]);
    let c = if t.pending() {
        card(&[&head])
    } else {
        card(&[&row(&head, &[&money_of(vec![t.ticket])])])
    };
    c.append(&figures(&[
        ("Stop", level(t.sl)),
        ("Target", level(t.tp)),
        if t.stop_limit > 0.0 {
            ("Limit price", level(t.stop_limit))
        } else {
            ("Size", format!("{} lots", plain(t.volume)))
        },
        if t.expiry > 0 {
            ("Ends", when(t.expiry))
        } else {
            ("", String::new())
        },
    ]));
    // Read again as it is pressed: it may have changed since the card was drawn.
    let act = |label: &str, f: fn(&Trading, &Trade)| {
        let b = button(label, move || {
            if let Some((on, t)) = app()
                .desk
                .now()
                .and_then(|on| orders::find(&on.state, ticket).map(|t| (on, t)))
            {
                f(&on, &t);
            }
        });
        usable(named(b, &format!("{label}: {}", name(t))), can)
    };
    let acts = wrapped(&[&act(
        if t.pending() {
            "Edit"
        } else {
            "Stop and target"
        },
        orders::edit,
    )]);
    if !t.pending() {
        for (label, f) in [
            ("Breakeven", orders::breakeven as fn(&Trading, &Trade)),
            ("Close part", orders::close_part),
            ("Trailing stop", orders::trail),
        ] {
            // A trade of the smallest size has no part to close.
            if label != "Close part" || orders::splits(on, &t) {
                acts.append(&act(label, f));
            }
        }
    }
    let m = plain_symbol(&t.symbol);
    acts.append(&named(
        button("On the chart", move || app().show_market(&m)),
        &format!("Open {} on the chart", name(t)),
    ));
    acts.append(&act(
        if t.pending() { "Cancel order" } else { "Close" },
        orders::close,
    ));
    c.append(&acts);
    c
}

fn group_card(on: &Trading, g: &Merged, can: bool) -> gtk::Box {
    let filled: Vec<Trade> = g.trades.iter().filter(|t| !t.pending()).cloned().collect();
    let lots: f64 = filled.iter().map(|t| t.volume).sum();
    let d = digits(&on.state, &g.symbol, g.trades[0].entry);
    let m = market(&g.symbol);
    let waits = g.trades.len() - filled.len();
    let same = |f: fn(&Trade) -> f64| {
        let v = f(&g.trades[0]);
        if g.trades.iter().any(|t| f(t) != v) {
            "Different".to_string()
        } else if v > 0.0 {
            format_price(v, d)
        } else {
            "None".into()
        }
    };
    let head = two(
        &format!("{} {m}, merged", if g.buy { "▲ Buy" } else { "▼ Sell" }),
        &format!(
            "{} lots in {} {}{}",
            plain((lots * 1e8).round() / 1e8),
            filled.len(),
            if filled.len() == 1 { "trade" } else { "trades" },
            if waits > 0 {
                format!(", {waits} waiting")
            } else {
                String::new()
            }
        ),
    );
    let average = if lots > 0.0 {
        format_price(
            filled.iter().map(|t| t.volume * t.entry).sum::<f64>() / lots,
            d,
        )
    } else {
        "—".into()
    };
    let c = card(&[
        &row(
            &head,
            &[&money_of(g.trades.iter().map(|t| t.ticket).collect())],
        ),
        &figures(&[
            ("Average entry", average),
            ("Stop", same(|t| t.sl)),
            ("Target", same(|t| t.tp)),
        ]),
    ]);
    let many =
        |label: &str, title: String, trades: Vec<Trade>, act: fn() -> Action, yes: String| {
            let (on, some) = (on.clone(), !trades.is_empty());
            usable(
                named(
                    button(label, move || several(&on, &title, &trades, act(), &yes)),
                    &format!("{label}: merged {m}"),
                ),
                can && some,
            )
        };
    let (o, g2) = (on.clone(), g.clone());
    let levels = usable(
        button("Stop and target", move || group_levels(&o, &g2, d)),
        can,
    );
    let tickets: Vec<i64> = g.trades.iter().map(|t| t.ticket).collect();
    let o = on.clone();
    let split = work_button(
        "Split",
        move || {
            let (d, o, t) = (app_desk(), o.clone(), tickets.clone());
            Some(job(move || {
                d.0.core(
                    &o,
                    "POST",
                    "/trade-groups/split",
                    Some(&json!({ "tickets": t })),
                )
                .map(|_| "Split. Each trade is on its own again.".into())
            }))
        },
        || app().desk.look_soon(),
    );
    let n = g.trades.len();
    c.append(&wrapped(&[
        &many(
            "Breakeven",
            format!("Move all {m} stops to breakeven?"),
            filled.clone(),
            || Action::Breakeven,
            "Move the stops".into(),
        ),
        &levels,
        &many(
            "Close half",
            format!("Close half of each {m} trade?"),
            filled,
            || Action::Partial(50.0),
            "Close half".into(),
        ),
        &split,
        &many(
            &format!("Close all {n}"),
            format!("Close all {n} {m} trades?"),
            g.trades.clone(),
            || Action::Close,
            format!("Close all {n}"),
        ),
    ]));
    let each = column(8);
    for t in &g.trades {
        each.append(&trade_card(on, t, can));
    }
    c.append(
        &gtk::Expander::builder()
            .label("Each trade")
            .child(&each)
            .build(),
    );
    c
}

/// The same change to each of these and no other, after one question that names
/// them. Sent one by one; it stops at the first with no answer.
fn several(on: &Trading, title: &str, trades: &[Trade], act: Action, yes: &str) {
    let reach = trades
        .iter()
        .filter(|t| act.on(&on.state, t).is_some())
        .count();
    if reach == 0 {
        return tell("None of these trades can be changed that way.");
    }
    let names: Vec<String> = trades
        .iter()
        .map(|t| format!("{}, #{}", name(t), t.ticket))
        .collect();
    let body = format!(
        "On {}. {reach} of {}, and nothing else is touched:\n\n{}{}",
        place(&on.account),
        trades.len(),
        names.join("\n"),
        if matches!(act, Action::Close) && trades.iter().any(|t| !t.pending()) {
            "\n\nOpen trades close at the market price."
        } else {
            ""
        }
    );
    let (on, trades, act, what) = (
        on.clone(),
        trades.to_vec(),
        std::sync::Arc::new(act),
        yes.to_string(),
    );
    ask(title, &body, yes, true, move || {
        let (d, on, trades, act, what) = (
            app_desk(),
            on.clone(),
            trades.clone(),
            act.clone(),
            what.clone(),
        );
        app().toast("Sending…");
        work(
            move || {
                run_group(
                    &trades,
                    |t| act.on(&on.state, t),
                    |t, op: Value| {
                        d.0.send(
                            &on,
                            &Held::change(
                                &on.account.id,
                                &on.state,
                                t,
                                op,
                                &format!("{what}: {}", name(t)),
                            ),
                        )
                    },
                )
            },
            |words| tell(&words),
        );
    });
}

fn group_levels(on: &Trading, g: &Merged, d: usize) {
    let step = 10f64.powi(-(d as i32));
    let (stop, target) = (
        Figure::new("Stop", 0.0, step, "Leave as is"),
        Figure::new("Target", 0.0, step, "Leave as is"),
    );
    let (on, g, s, t) = (on.clone(), g.clone(), stop.clone(), target.clone());
    form(
        "Stop and target for all of them",
        &stack(
            12,
            &[
                &text(&format!(
                    "{} trades on {}. An empty box leaves each trade’s own.",
                    g.trades.len(),
                    place(&on.account)
                )),
                &wrapped(&[&stop.row, &target.row]),
            ],
        ),
        "Change them",
        move || {
            let read = |f: &Figure, what: &str| {
                if f.empty() {
                    Ok(None)
                } else {
                    f.get()
                        .map(Some)
                        .ok_or_else(|| format!("The {what} is not a price."))
                }
            };
            let (sl, tp) = (read(&s, "stop")?, read(&t, "target")?);
            if sl.is_none() && tp.is_none() {
                return Err("Type a stop or a target.".into());
            }
            let q = app()
                .desk
                .now()
                .and_then(|n| n.state.quotes.get(&g.symbol).cloned());
            if let Some(e) = g.trades.iter().find_map(|t| {
                t.edit_problem(sl.unwrap_or(t.sl), tp.unwrap_or(t.tp), t.entry, q.as_ref())
            }) {
                return Err(e);
            }
            let (d, on, trades, act) = (
                app_desk(),
                on.clone(),
                g.trades.clone(),
                Action::Edit { sl, tp },
            );
            Ok(job(move || {
                Ok(run_group(
                    &trades,
                    |t| act.on(&on.state, t),
                    |t, op| {
                        d.0.send(
                            &on,
                            &Held::change(
                                &on.account.id,
                                &on.state,
                                t,
                                op,
                                &format!("New levels for {}", name(t)),
                            ),
                        )
                    },
                ))
            }))
        },
        || {},
    );
}

fn picker(on: &Trading, s: &Rc<S>) -> gtk::Box {
    let picked = s.picked.borrow().clone();
    let chosen: Vec<Trade> = on
        .state
        .trades()
        .filter(|t| picked.contains(&t.ticket))
        .cloned()
        .collect();
    let wrong = merge_problem(&chosen);
    let c = card(&[
        &heading("Merge into one trade"),
        &quiet(wrong.filter(|_| !chosen.is_empty()).unwrap_or("Same market, same direction. The account keeps them as separate tickets, and each channel still manages its own.")),
    ]);
    for t in on.state.trades() {
        let label = format!(
            "{} at {}{} #{}",
            name(t),
            format_price(t.entry, digits(&on.state, &t.symbol, t.entry)),
            if t.pending() { " (waiting)" } else { "" },
            t.ticket
        );
        let on = picked.contains(&t.ticket);
        let fits = on
            || chosen
                .first()
                .is_none_or(|c| c.symbol == t.symbol && c.buy() == t.buy());
        let b = gtk::CheckButton::builder()
            .label(&label)
            .active(on)
            .sensitive(fits)
            .build();
        let (s, ticket) = (s.clone(), t.ticket);
        b.connect_toggled(move |b| {
            if b.is_active() {
                s.picked.borrow_mut().insert(ticket)
            } else {
                s.picked.borrow_mut().remove(&ticket)
            };
            s.again();
        });
        c.append(&b);
    }
    let o = on.clone();
    let done = s.clone();
    let n = chosen.len();
    let go = work_button(
        &if n > 0 {
            format!("Merge {n}")
        } else {
            "Merge".into()
        },
        move || {
            // A trade already merged brings the rest of its group with it.
            let groups = merged(&o.state);
            let tickets: BTreeSet<i64> = chosen
                .iter()
                .flat_map(|t| {
                    groups
                        .iter()
                        .find(|g| g.trades.iter().any(|x| x.ticket == t.ticket))
                        .map_or(vec![t.ticket], |g| {
                            g.trades.iter().map(|x| x.ticket).collect()
                        })
                })
                .collect();
            let (d, o) = (app_desk(), o.clone());
            Some(job(move || {
                d.0.core(
                    &o,
                    "POST",
                    "/trade-groups",
                    Some(&json!({ "tickets": tickets })),
                )
                .map(|_| {
                    format!(
                        "{} trades now act as one. Nothing changed on the account.",
                        tickets.len()
                    )
                })
            }))
        },
        move || {
            done.picking.set(false);
            done.picked.borrow_mut().clear();
            done.again();
        },
    );
    go.add_css_class("suggested-action");
    let s = s.clone();
    c.append(&wrapped(&[
        &usable(go, wrong.is_none()),
        &button("Cancel", move || {
            s.picking.set(false);
            s.picked.borrow_mut().clear();
            s.again();
        }),
    ]));
    c
}

fn pause(on: &Trading, resume: bool, read: Rc<impl Fn() + 'static>) {
    let send = {
        let on = on.clone();
        move || {
            let (d, on, read) = (app_desk(), on.clone(), read.clone());
            let j = job(move || {
                let (path, body) = if resume {
                    ("/execution/resume", json!({ "acknowledge": true }))
                } else {
                    (
                        "/execution/pause",
                        json!({ "reason": "Paused from the desktop app" }),
                    )
                };
                d.0.core(&on, "POST", path, Some(&body)).map(|_| {
                    if resume {
                        "New trades are on again.".into()
                    } else {
                        "New trades are paused. Open ones are still managed.".into()
                    }
                })
            });
            run(j, move |_| read());
        }
    };
    if resume {
        ask(
            "Resume new trades?",
            &format!(
                "New trades can be opened again on {}: yours, and automatic ones that are on.",
                place(&on.account)
            ),
            "Resume",
            false,
            send,
        );
    } else {
        send();
    }
}

/// Prices of the account's markets, on Home and the markets page.
pub fn watch_prices(l: &gtk::Label, symbol: String) {
    watch(l, move |l, _| {
        let words = app()
            .desk
            .quote(&symbol)
            .map_or("No live price now".to_string(), |q| {
                let d = app()
                    .desk
                    .now()
                    .and_then(|on| on.state.spec(&symbol).map(|s| s.digits))
                    .unwrap_or_else(|| crate::core::price_axis::digits_by_size(q.bid));
                format!(
                    "Bid {} · Ask {}",
                    format_price(q.bid, d),
                    format_price(q.ask, d)
                )
            });
        l.set_text(&words);
    });
}
