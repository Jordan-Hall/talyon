//! Changes to trades and waiting orders, each looked at and confirmed before
//! it is sent; arming; and the card for a request that had no answer.

use adw::prelude::*;
use gtk4 as gtk;
use libadwaita as adw;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::{app, watch};
use super::kit::*;
use crate::core::engine_state::{Snapshot, Trade};
use crate::core::json::text as json_text;
use crate::core::json::{capital, flag, num_opt, seg};
use crate::core::markets::{friendly, plain as plain_symbol};
use crate::core::money::{self, plain};
use crate::core::order_draft::{broker_lots, money_at_level, part};
use crate::core::orders::{Held, Lookup, Outcome, State};
use crate::core::price_axis::{digits_by_size, format_price};
use crate::service::desk::{place, Trading};

/// "▲ Buy limit 0.1 Gold".
pub fn name(t: &Trade) -> String {
    format!(
        "{} {} {} {}",
        if t.buy() { "▲" } else { "▼" },
        capital(&t.direction.replace('_', " ")),
        plain(t.volume),
        friendly(&plain_symbol(&t.symbol))
    )
}

pub fn digits(s: &Snapshot, symbol: &str, price: f64) -> usize {
    s.specs
        .get(symbol)
        .map_or_else(|| digits_by_size(price), |x| x.digits)
}

pub fn find(s: &Snapshot, ticket: i64) -> Option<Trade> {
    s.trades().find(|t| t.ticket == ticket).cloned()
}

/// Has the engine look a size up, so 1-click is answered at once.
pub fn size_ready(on: &Trading, symbol: &str, lots: f64) {
    let (d, on, path) = (app_desk(), on.clone(), crate::core::price_range::size_path(symbol, lots));
    work(move || drop(d.0.core(&on, "GET", &path, None)), |_| {});
}

/// Runs `go` when an order this large may be sent: nothing to ask, or the trader said yes. `at_once` is 1-click, which
/// nobody has looked over.
pub fn size_agreed(on: &Trading, symbol: &str, lots: f64, at_once: bool, go: impl Fn() + 'static) {
    let (d, on, path) = (app_desk(), on.clone(), crate::core::price_range::size_path(symbol, lots));
    work(
        // An answer of no, as from a paper account, is an answer: only silence is not known.
        move || match d.0.ask(&on, "GET", &path, None) {
            Ok(a) => Some(if a.ok() { serde_json::from_str(&a.body).unwrap_or_default() } else { Value::Null }),
            Err(_) => None,
        },
        move |v| {
            let view = app().state.borrow().panes[0].view.clone();
            let question = crate::core::price_range::size_question(v.as_ref(), at_once, &view);
            if question.is_empty() {
                go()
            } else {
                ask(&format!("Send {} lots?", plain(lots)), &question, "Yes, send it", true, go)
            }
        },
    );
}

/// Says what became of an order. Only a yes from the account is "done".
pub fn told(o: &Outcome) {
    match o.state {
        State::Placed => tell(&o.words),
        State::Refused => problem(&o.words),
        // The card for it is on screen, with what to do.
        State::Unknown => problem(&format!("▲ {}", o.words)),
    }
}

/// Sends one change and says what became of it.
pub fn send(
    on: &Trading,
    t: &Trade,
    operation: Value,
    about: &str,
    done: impl FnOnce(bool) + 'static,
) {
    let held = Held::change(&on.account.id, &on.state, t, operation, about);
    let (d, on) = (app_desk(), on.clone());
    work(
        move || d.0.send(&on, &held),
        move |o| {
            told(&o);
            done(o.state == State::Placed);
        },
    );
}

pub fn close(on: &Trading, t: &Trade) {
    let d = digits(&on.state, &t.symbol, t.entry);
    let (title, body, yes) = if t.pending() {
        (
            "Cancel this order?",
            format!(
                "{} at {}, on {}.",
                name(t),
                format_price(t.entry, d),
                place(&on.account)
            ),
            "Cancel the order".to_string(),
        )
    } else {
        (
            "Close this trade?",
            format!(
                "{} from {}, on {}. It closes at the market price, now about {}.",
                name(t),
                format_price(t.entry, d),
                place(&on.account),
                money::words(t.net, &on.state.currency)
            ),
            format!("Close {} lots", plain(t.volume)),
        )
    };
    let (on, t) = (on.clone(), t.clone());
    ask(title, &body, &yes, true, move || {
        let about = format!(
            "{} {}",
            if t.pending() { "Cancel" } else { "Close" },
            name(&t)
        );
        send(&on, &t, t.close(), &about, |_| {});
    });
}

pub fn breakeven(on: &Trading, t: &Trade) {
    let price = format_price(t.entry, digits(&on.state, &t.symbol, t.entry));
    let body = format!(
        "{}, on {}. The stop moves to where it opened, {price}. Costs are not included.",
        name(t),
        place(&on.account)
    );
    let (on, t) = (on.clone(), t.clone());
    ask(
        "Move the stop to breakeven?",
        &body,
        "Move the stop",
        false,
        move || {
            send(
                &on,
                &t,
                t.breakeven(),
                &format!("Breakeven for {}", name(&t)),
                |_| {},
            )
        },
    );
}

/// A job that sends a change, for a form: the form stays open with the reason when it is refused.
fn change_job(on: &Trading, t: &Trade, op: Value, about: String) -> Job {
    let held = Held::change(&on.account.id, &on.state, t, op, &about);
    let (d, on) = (app_desk(), on.clone());
    job(move || {
        let o = d.0.send(&on, &held);
        match o.state {
            State::Placed => Ok(o.words),
            State::Refused => Err(o.words),
            State::Unknown => Err(format!("▲ {}", o.words)),
        }
    })
}

/// Whether part of this trade can be closed. Not known yet counts as yes.
pub fn splits(on: &Trading, t: &Trade) -> bool {
    on.state
        .specs
        .get(&t.symbol)
        .map_or(true, |s| part(t.volume, 50.0, Some(s)).is_some())
}

pub fn close_part(on: &Trading, t: &Trade) {
    let Some(spec) = on.state.specs.get(&t.symbol).cloned() else {
        return problem("Waiting for the account’s terms for this market.");
    };
    let Some(half) = part(t.volume, 50.0, Some(&spec)) else {
        return problem(&format!(
            "This trade is too small to split. The smallest size is {} lots.",
            plain(spec.volume_min)
        ));
    };
    let size = Figure::new("Lots to close", half, spec.volume_step, "");
    let quick = wrapped(&[]);
    for p in [25.0, 50.0, 75.0] {
        if let Some(v) = part(t.volume, p, Some(&spec)) {
            let s = size.clone();
            quick.append(&button(&format!("{p}%"), move || {
                s.entry.set_text(&plain(v))
            }));
        }
    }
    let body = stack(
        12,
        &[
            &text(&format!("{}, on {}.", name(t), place(&on.account))),
            &size.row,
            &quick,
        ],
    );
    let (on, t) = (on.clone(), t.clone());
    form(
        "Close part of this trade",
        &body,
        "Close this part",
        move || {
            let v = size
                .get()
                .filter(|v| (broker_lots(*v, &spec) - v).abs() < 1e-8)
                .ok_or_else(|| {
                    format!(
                        "Use steps of {} lots, from {}.",
                        plain(spec.volume_step),
                        plain(spec.volume_min)
                    )
                })?;
            if t.volume - v < spec.volume_min - 1e-9 {
                return Err(
                    "That leaves less than the smallest size. Close the whole trade instead."
                        .into(),
                );
            }
            Ok(change_job(
                &on,
                &t,
                Trade::partial(v),
                format!("Close {} lots of {}", plain(v), name(&t)),
            ))
        },
        || {},
    );
}

/// The stop and target, and the price of a waiting order. Any level may be left out.
pub fn edit(on: &Trading, t: &Trade) {
    let step = 10f64.powi(-(digits(&on.state, &t.symbol, t.entry) as i32));
    let price = Figure::new("Price", t.entry, step, "");
    price.row.set_visible(t.pending());
    let (sl, tp) = (
        Figure::new("Stop", t.sl, step, "None"),
        Figure::new("Target", t.tp, step, "None"),
    );
    let sums = quiet("");
    let show = {
        let (on, t, sl, tp, price, sums) = (
            on.clone(),
            t.clone(),
            sl.clone(),
            tp.clone(),
            price.clone(),
            sums.clone(),
        );
        Rc::new(move || {
            let entry = if t.pending() {
                price.or_none()
            } else {
                t.entry
            };
            let spec = on.state.specs.get(&t.symbol);
            let at = |what: &str, level: f64| {
                spec.and_then(|s| money_at_level(t.buy(), entry, level, t.volume, s))
                    .map_or(String::new(), |m| {
                        format!("At the {what}: {}. ", money::words(m, &on.state.currency))
                    })
            };
            let (s, g) = (sl.or_none(), tp.or_none());
            sums.set_text(&format!(
                "{}{}",
                if s > 0.0 {
                    at("stop", s)
                } else {
                    "No stop, so there is no set limit on the loss. ".into()
                },
                if g > 0.0 {
                    at("target", g)
                } else {
                    String::new()
                }
            ));
        })
    };
    show();
    for f in [&price, &sl, &tp] {
        let s = show.clone();
        f.changed(move |_| s());
    }
    let body = stack(
        12,
        &[
            &text(&format!(
                "{}, on {}. Leave a box empty for none.",
                name(t),
                place(&on.account)
            )),
            &wrapped(&[&price.row, &sl.row, &tp.row]),
            &sums,
        ],
    );
    let (on, t) = (on.clone(), t.clone());
    form(
        if t.pending() {
            "Edit this order"
        } else {
            "Stop and target"
        },
        &body,
        "Save",
        move || {
            let entry = if t.pending() {
                price.or_none()
            } else {
                t.entry
            };
            let (s, g) = (sl.or_none(), tp.or_none());
            // The price now, not the one when this was opened.
            let q = app()
                .desk
                .now()
                .and_then(|n| n.state.quotes.get(&t.symbol).cloned());
            if let Some(e) = t.edit_problem(s, g, entry, q.as_ref()) {
                return Err(e);
            }
            if s == t.sl && g == t.tp && entry == t.entry {
                return Err("Nothing has changed yet.".into());
            }
            Ok(change_job(
                &on,
                &t,
                t.edit(s, g, Some(entry)),
                format!("New levels for {}", name(&t)),
            ))
        },
        || {},
    );
}

/// How the app itself moves the stop of one trade.
pub fn trail(on: &Trading, t: &Trade) {
    let path = format!("/positions/{}/trailing", t.ticket);
    let (d, o, p) = (app_desk(), on.clone(), path.clone());
    let (on, t) = (on.clone(), t.clone());
    work(
        move || d.0.core(&o, "GET", &p, None),
        move |r| {
            let v = match r {
                Ok(v) => v,
                Err(e) => return problem(&e),
            };
            let channel = json_text(&v, "locked_channel");
            if !channel.is_empty() {
                return problem(&format!(
                    "This trade came from {channel}, which does not allow trailing."
                ));
            }
            let rule = v["override"].clone();
            let how = if !rule.is_object() {
                "usual"
            } else if flag(&rule, "enabled") {
                "own"
            } else {
                "never"
            };
            let start = |k: &str, or: f64| num_opt(&rule, k).unwrap_or(or);
            let pick = Choice::new(
                "This trade",
                &[
                    ("usual", "As set in Trade management"),
                    ("own", "Trail it by its own distance"),
                    ("never", "Never trail it"),
                ],
                how,
            );
            let unit = Choice::new(
                "Measured in",
                &[("pips", "Pips"), ("r", "R (its first risk)")],
                &json_text(&rule["start"], "unit"),
            );
            let after = Figure::new(
                "Start once it is ahead by",
                num_opt(&rule["start"], "value").unwrap_or(30.0),
                1.0,
                "",
            );
            let (distance, step) = (
                Figure::new(
                    "Distance behind price (pips)",
                    start("distance_pips", 20.0),
                    1.0,
                    "",
                ),
                Figure::new("Step (pips)", start("step_pips", 5.0), 1.0, ""),
            );
            let (g, h) = (group("", ""), group("", ""));
            g.add(&pick.row);
            h.add(&unit.row);
            let own = stack(12, &[&h, &wrapped(&[&after.row, &distance.row, &step.row])]);
            own.set_visible(how == "own");
            let o = own.clone();
            pick.changed(move |k| o.set_visible(k == "own"));
            let body = stack(12, &[&text(&format!("{}. The app moves the stop behind the price while it is open and the account is armed. It only ever tightens.", name(&t))), &g, &own]);
            form(
                "Trailing stop",
                &body,
                "Save",
                move || {
                    let (d, on, path, who) = (app_desk(), on.clone(), path.clone(), name(&t));
                    let how = pick.get();
                    if how == "usual" {
                        return Ok(job(move || {
                            d.0.core(&on, "DELETE", &path, None)
                                .map(|_| format!("{who} follows Trade management."))
                        }));
                    }
                    let mut next = if rule.is_object() {
                        rule.clone()
                    } else {
                        json!({})
                    };
                    next["enabled"] = json!(how == "own");
                    if how == "own" {
                        let (Some(a), Some(b), Some(c)) = (after.get(), distance.get(), step.get())
                        else {
                            return Err("Type a number above 0 in each box.".into());
                        };
                        next["start"] = json!({ "unit": unit.get(), "value": a });
                        next["distance_pips"] = json!(b);
                        next["step_pips"] = json!(c);
                    }
                    Ok(job(move || {
                        d.0.core(&on, "PUT", &path, Some(&next)).map(|_| {
                            if how == "own" {
                                format!("{who} trails the price once it is ahead.")
                            } else {
                                format!("{who} is never trailed.")
                            }
                        })
                    }))
                },
                || {},
            );
        },
    );
}

// ---- arming ---------------------------------------------------------------------

/// What arming means, then the engine is asked. It is off again whenever the
/// account is opened.
pub fn arm() {
    let Some(on) = app().desk.now() else {
        return problem("The account is not connected yet.");
    };
    if on.account.view_only() {
        return problem("This account is view only. It cannot trade.");
    }
    let name = on.account.name.clone();
    if on.account.paper() {
        let d = app_desk();
        return run(
            job(move || {
                d.0.arm(&on)
                    .map(|()| format!("Trading is on for {name}. It is pretend money."))
            }),
            |_| {},
        );
    }
    let other = quiet("");
    other.set_visible(false);
    let (d, login, server) = (app_desk(), on.account.login, on.account.server.clone());
    let o = other.clone();
    work(
        move || {
            d.0.ask_hub(
                "GET",
                &format!("/v1/me/account-lease?login={login}&server={}", seg(&server)),
                None,
            )
        },
        move |r| {
            let words = match r {
                Ok(v) if !json_text(&v, "device_name").trim().is_empty() => format!("Armed now on {}. Disarm it there first, or arming here can be refused.", json_text(&v, "device_name").trim()),
                Ok(_) => return,
                Err(_) => "Could not check whether another device is armed. The engine checks again as it arms.".into(),
            };
            o.set_text(&words);
            o.set_visible(true);
        },
    );
    let read = gtk::CheckButton::with_label("I have read this");
    let real = gtk::CheckButton::with_label("I understand this is real money");
    let money = on.account.real_money();
    real.set_visible(money);
    let body = stack(
        12,
        &[
            &text(&format!(
                "Orders you place go to {name} ({}). Signals set to Auto, strategies that are on, breakeven and trailing will place and change orders on it without asking.",
                on.account.login
            )),
            &notice(&[&text("▲ Losses at the broker can be larger than you planned.")]),
            &other,
            &read,
            &real,
        ],
    );
    form(
        &format!("Arm {name}?"),
        &body,
        "Arm it",
        move || {
            if !read.is_active() || (money && !real.is_active()) {
                return Err("Tick to say you have read it first.".into());
            }
            let (d, on) = (app_desk(), on.clone());
            Ok(job(move || {
                d.0.arm(&on)
                    .map(|()| format!("{} is armed.", on.account.name))
            }))
        },
        || {},
    );
}

pub fn disarm() {
    let Some(on) = app().desk.now() else { return };
    let d = app_desk();
    run(
        job(move || {
            d.0.disarm(&on)
                .map(|()| {
                    if on.account.paper() {
                        format!("Trading is paused on {}.", on.account.name)
                    } else {
                        format!(
                            "{} is disarmed. Stops at the broker still hold.",
                            on.account.name
                        )
                    }
                })
                .map_err(|e| format!("▲ Not disarmed. {e}"))
        }),
        |_| {},
    );
}

/// Closes every trade, cancels every order and disarms.
pub fn close_everything() {
    let Some(on) = app().desk.now() else {
        return problem("The account is not connected, so nothing can be closed from here. Use MT5 on another device.");
    };
    let (open, waiting) = (on.state.positions.len(), on.state.orders.len());
    let body = format!(
        "On {}. {open} open {} at the market price, {waiting} waiting {} cancelled, and trading is turned off. This can’t be undone.",
        place(&on.account),
        if open == 1 { "trade closes" } else { "trades close" },
        if waiting == 1 { "order is" } else { "orders are" },
    );
    ask(
        "Close everything?",
        &body,
        "Close everything",
        true,
        move || {
            let (d, on) = (app_desk(), on.clone());
            app().toast("Closing everything…");
            work(
                move || d.0.close_everything(&on),
                |(all, words)| if all { tell(&words) } else { problem(&words) },
            );
        },
    );
}

// ---- no answer ------------------------------------------------------------------

/// A request was sent and nothing came back. The only safe thing is to look at
/// the account for that same one; it is offered to be sent again only once it
/// is nowhere to be found, and always as the same request.
pub fn waiting_card() -> gtk::Box {
    let host = column(0);
    let says = strong("");
    let (again, let_go) = (
        gtk::Button::with_label("Send the same one again"),
        gtk::Button::with_label("Let it go"),
    );
    let words = text("");
    let s = says.clone();
    let (a, l) = (again.clone(), let_go.clone());
    let check = gtk::Button::with_label("Check again");
    check.connect_clicked(move |b| {
        let Some(on) = app().desk.now() else {
            return s.set_text("The account cannot be read now. Check again once it is connected.");
        };
        b.set_sensitive(false);
        s.set_text("Checking…");
        let (d, b, s, a, l) = (app_desk(), b.clone(), s.clone(), a.clone(), l.clone());
        work(
            move || d.0.check(&on),
            move |(found, words)| {
                b.set_sensitive(true);
                s.set_text(words);
                a.set_visible(found == Lookup::NotFound);
                l.set_visible(found == Lookup::NotFound);
                if found == Lookup::Settled {
                    tell(words);
                }
            },
        );
    });
    again.connect_clicked(|_| {
        let d = &app().desk;
        let (Some(on), Some(held)) = (d.now(), d.waiting()) else {
            return problem("The account is not connected.");
        };
        // The market has moved since the first try, so it asks like any other order.
        let body = format!(
            "{}. It uses the price now, which may differ from your first try.",
            held.about.trim_end_matches('.')
        );
        ask(
            "Send the same one again?",
            &body,
            "Send it",
            false,
            move || {
                if app().desk.waiting().map(|h| h.id) != Some(held.id.clone()) {
                    return problem("That request is settled already.");
                }
                let (d, on) = (app_desk(), on.clone());
                work(move || d.0.send_again(&on), |o| told(&o));
            },
        );
    });
    let_go.connect_clicked(|_| {
        let d = &app().desk;
        if let Some(a) = d.active() {
            d.orders.let_go(&a.id);
            app().again();
        }
    });
    let card = notice(&[
        &heading("▲ No answer yet"),
        &words,
        &says,
        &wrapped(&[&check, &again, &let_go]),
    ]);
    host.append(&card);
    let of: RefCell<String> = RefCell::default();
    watch(&host, move |_, _| {
        let held = app().desk.waiting();
        card.set_visible(held.is_some());
        let id = held.as_ref().map(|h| h.id.clone()).unwrap_or_default();
        if *of.borrow() != id {
            of.replace(id);
            says.set_text("");
            again.set_visible(false);
            let_go.set_visible(false);
            words.set_text(&held.map_or(String::new(), |h| format!("{}. It may have gone through. Checking only reads your account, so nothing can be placed twice.", h.about.trim_end_matches('.'))));
        }
    });
    host
}

pub fn one_click(account: &str) -> bool {
    app().state.borrow().one_click.iter().any(|a| a == account)
}

/// Off at once; on after one question that says what it skips.
pub fn toggle_one_click(done: impl Fn() + 'static) {
    let Some(a) = app().desk.active() else {
        return problem("No account is in use yet.");
    };
    if one_click(&a.id) {
        app().change(|s| s.one_click.retain(|x| *x != a.id));
        tell("1-click trading is off. You are asked before each order.");
        return done();
    }
    let body = format!(
        "On {}. Buy, Sell, orders you drop on the chart and lines you drag are sent at once, without asking. No stop or target is added. Your own rules still apply.",
        place(&a)
    );
    let d = adw::AlertDialog::new(Some("Turn on 1-click trading?"), Some(&body));
    d.add_response("no", "Keep asking me");
    d.add_response("yes", "Turn on 1-click");
    d.set_close_response("no");
    d.connect_response(None, move |_, r| {
        if r == "yes" {
            app().change(|s| {
                s.one_click.retain(|x| *x != a.id);
                s.one_click.push(a.id.clone());
            });
            tell(&format!("● 1-click trading is on for {}.", a.name));
        }
        done();
    });
    d.present(Some(&app().front()));
}
