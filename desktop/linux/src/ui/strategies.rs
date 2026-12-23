//! The strategies the account in use runs, the ready-made ones, and the ways
//! to find, test or build more. Nothing trades by itself until its owner says so.

use adw::prelude::*;
use gtk::glib;
use gtk4 as gtk;
use libadwaita as adw;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use super::accounts::app_desk;
use super::app::app;
use super::journal::curve;
use super::kit::*;
use super::settings::save_file;
use crate::core::clock;
use crate::core::json::{
    capital, flag, int, list, num, num_opt, rows, seg, text as json_text, words,
};
use crate::core::markets::{now_ms, TIMEFRAMES};
use crate::core::money::{self, plain, typed};
use crate::core::orders::{refusal, uuid};
use crate::core::strategies::{self as st, mode, name, r_words, Field, MODES, STEPS};
use crate::service::desk::{Desk, Trading};

const WHY: &str = "Strategies are kept with each account, and its engine runs them.";
const WAIT: &str = "Working through the candles. This can take a minute.";

thread_local! {
    static TAB: RefCell<String> = RefCell::new("mine".into());
    static MARKET: RefCell<String> = RefCell::new("XAUUSD".into());
    /// The one being worked on: looking at another page and coming back does not lose it.
    static DRAFT: RefCell<Option<Rc<Draft>>> = const { RefCell::new(None) };
}

pub fn page() -> gtk::Widget {
    let body = with_account(WHY, |on| {
        let on = on.clone();
        stack(16, &[&waiting(&on), &redrawn(move |a| tabs(&on, a))]).upcast()
    });
    super::kit::page(&[&quiet("A strategy watches a market for a setup you describe. It can tell you, or place the trade by itself. Yours to choose, for each one."), &body])
}

fn tabs(on: &Trading, a: &Again) -> gtk::Widget {
    let now = TAB.with(|t| t.borrow().clone());
    let g = a.clone();
    let bar = chips(
        &[
            ("mine", "Mine"),
            ("ready", "Ready-made"),
            ("find", "Find one for me"),
            ("replay", "Portfolio replay"),
        ],
        &now,
        move |t| {
            TAB.with(|x| x.replace(t.into()));
            g.draw();
        },
    );
    let body = match now.as_str() {
        "ready" => ready_made(on, a),
        "find" => find(on).upcast(),
        "replay" => portfolio(on).upcast(),
        _ => mine(on),
    };
    stack(14, &[&bar, &body]).upcast()
}

// ---- setups waiting for an answer ------------------------------------------------

fn waiting(on: &Trading) -> gtk::Box {
    let host = column(10);
    let seen: Rc<RefCell<String>> = Rc::default();
    let look: Rc<RefCell<Option<Reload>>> = Rc::default();
    let (weak, me, on) = (host.downgrade(), Rc::downgrade(&look), on.clone());
    let read: Reload = Rc::new(move || {
        let (d, o) = (app_desk(), on.clone());
        let (weak, me, on, seen) = (weak.clone(), me.clone(), on.clone(), seen.clone());
        work(
            move || d.0.core(&o, "GET", "/strategies/alerts", None),
            move |r| {
                // Looked for again soon.
                let (Ok(v), Some(host), Some(again)) = (
                    r,
                    weak.upgrade(),
                    me.upgrade().and_then(|m| m.borrow().clone()),
                ) else {
                    return;
                };
                let now = now_ms();
                let all: Vec<&Value> = rows(&v)
                    .into_iter()
                    .filter(|a| json_text(a, "decided").is_empty() && int(a, "expires_ms") > now)
                    .collect();
                let shape = all
                    .iter()
                    .map(|a| json_text(a, "id"))
                    .collect::<Vec<_>>()
                    .join(",");
                if *seen.borrow() == shape {
                    return;
                }
                seen.replace(shape);
                clear(&host);
                for a in all {
                    host.append(&setup(&on, a, &again));
                }
            },
        );
    });
    look.replace(Some(read.clone()));
    host.connect_destroy(move |_| {
        look.replace(None);
    });
    read();
    every(15, &host, move || read());
    host
}

fn setup(on: &Trading, a: &Value, again: &Reload) -> gtk::Box {
    let (id, symbol) = (json_text(a, "id"), json_text(a, "symbol"));
    let side = if json_text(a, "side").eq_ignore_ascii_case("sell") {
        "▼ Sell"
    } else {
        "▲ Buy"
    };
    let p = |k: &str| {
        if num(a, k) > 0.0 {
            plain(num(a, k))
        } else {
            "none".into()
        }
    };
    let said = format!(
        "{side} {symbol}, {} lots at about {}. Stop {}, target {}.",
        plain(num(a, "volume")),
        p("price"),
        p("sl"),
        p("tp")
    );
    let place = {
        let (on, id, said, side, symbol, again) = (
            on.clone(),
            id.clone(),
            said.clone(),
            side,
            symbol.clone(),
            again.clone(),
        );
        primary("Place it", move || {
            let (on, id, again, symbol) = (on.clone(), id.clone(), again.clone(), symbol.clone());
            ask(
                &format!("{side} {symbol}?"),
                &format!(
                    "{said} It goes to {}{}.",
                    on.account.name,
                    if on.account.paper() {
                        ", a paper account"
                    } else {
                        ""
                    }
                ),
                side,
                false,
                move || {
                    let (d, o, id, again) = (app_desk(), on.clone(), id.clone(), again.clone());
                    let symbol = symbol.clone();
                    run(
                        job(move || place_setup(&d.0, &o, &id, side, &symbol)),
                        move |_| again(),
                    );
                },
            );
        })
    };
    let leave = {
        let (on, id) = (on.clone(), id.clone());
        let again = again.clone();
        work_button(
            "Leave it",
            move || {
                let (d, o, id) = (app_desk(), on.clone(), id.clone());
                Some(job(move || {
                    d.0.core(
                        &o,
                        "POST",
                        &format!("/strategies/alerts/{}/dismiss", seg(&id)),
                        None,
                    )
                    .map(|_| "Left. Nothing was placed.".into())
                }))
            },
            move || again(),
        )
    };
    notice(&[
        &heading(&format!("{} found a setup", name(a))),
        &text(&said),
        &quiet(&format!(
            "It is good until {}.",
            when(int(a, "expires_ms") / 1000)
        )),
        &wrapped(&[
            &named(place, &format!("Place {side} {symbol}")),
            &named(leave, &format!("Leave the {symbol} setup")),
        ]),
    ])
}

/// The engine sends one setup once: asked again, it gives the first answer again.
fn place_setup(
    d: &Desk,
    on: &Trading,
    id: &str,
    side: &str,
    symbol: &str,
) -> Result<String, String> {
    let a = d.ask(on, "POST", &format!("/strategies/alerts/{}/place", seg(id)), None).map_err(|e| {
        if e.starts_with("The account") {
            return e;
        }
        "No answer yet. It may have gone through, so look at your trades. Pressing “Place it” again is safe: one setup is never placed twice.".into()
    })?;
    if !a.ok() {
        return Err(format!("Not placed. {}", refusal(&a)));
    }
    let v = a.json();
    if flag(&v, "ok") {
        return Ok(format!("✓ {side} {symbol} is placed."));
    }
    let why = json_text(&v, "error");
    Err(format!(
        "Refused: {}",
        if why.is_empty() {
            "no reason was given"
        } else {
            &why
        }
    ))
}

// ---- mine ------------------------------------------------------------------------

struct Mine {
    all: Vec<Value>,
    stats: BTreeMap<String, Value>,
    near: BTreeMap<String, Value>,
}

fn mine(on: &Trading) -> gtk::Widget {
    let (o, d, show) = (on.clone(), app_desk(), on.clone());
    let list = loaded(
        "your strategies",
        move || {
            let s = d.0.core(&o, "GET", "/settings", None)?;
            // Their record and how near they are is extra: the list shows without it.
            let extra = |path: &str| -> BTreeMap<String, Value> {
                d.0.core(&o, "GET", path, None)
                    .map(|v| {
                        rows(&v)
                            .into_iter()
                            .map(|x| (json_text(x, "id"), x.clone()))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            Ok(Mine {
                all: list(&s, "strategies").into_iter().cloned().collect(),
                stats: extra("/strategies/stats?days=30"),
                near: extra("/strategies/watch"),
            })
        },
        move |m: Mine, again| {
            if m.all.is_empty() {
                return card(&[&text("None yet. Build one, step by step or in your own words, or take a ready-made one.")]).upcast();
            }
            let b = column(12);
            for (s, copy) in st::order(&m.all) {
                b.append(&strategy(&show, &s, copy, &m, again));
            }
            b.upcast()
        },
    );
    let on = on.clone();
    stack(
        12,
        &[
            &wrapped(&[&primary("Build a strategy", move || build_new(&on))]),
            &list,
        ],
    )
    .upcast()
}

/// "No trades in the last 30 days", or what they came to.
fn record(stats: Option<&Value>, currency: &str) -> String {
    let Some(s) = stats.filter(|s| num(s, "closed") + num(s, "open") > 0.0) else {
        return "No trades in the last 30 days.".into();
    };
    let open = int(s, "open");
    format!(
        "Last 30 days: {} closed, {} won, {}.{}",
        int(s, "closed"),
        int(s, "wins"),
        money::words(num(s, "realised"), currency),
        if open > 0 {
            format!(" {open} open now.")
        } else {
            String::new()
        }
    )
}

/// What its owner should know: why it is held back, or how it does live.
fn worries(s: &Value) -> Vec<String> {
    let (health, drift) = (&s["health"], &s["drift"]);
    let mut all = vec![json_text(s, "notice"), json_text(s, "blocked")];
    if matches!(json_text(health, "status").as_str(), "paused" | "caution") {
        all.push(json_text(health, "reason"));
    }
    if flag(drift, "outside") {
        let d = json_text(drift, "words");
        all.push(if d.is_empty() {
            "Its live results are below its test.".into()
        } else {
            d
        });
    }
    let mut out: Vec<String> = vec![];
    for w in all {
        if !w.is_empty() && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

fn strategy(on: &Trading, s: &Value, copy: bool, m: &Mine, again: &Reload) -> gtk::Box {
    let (id, title, now) = (json_text(s, "id"), name(s), mode(s));
    let sum = st::summary(s);
    let (stats, near) = (m.stats.get(&id), m.near.get(&id));
    let place = column(10);
    let modes: Vec<(&str, &str)> = MODES.iter().map(|m| (m.0, m.1)).collect();
    let how = {
        let (on, s, again) = (on.clone(), s.clone(), again.clone());
        chips(&modes, now, move |m| set_mode(&on, &s, m, &again))
    };
    let about = MODES.iter().find(|x| x.0 == now).map_or("", |x| x.2);
    let held = if now == "auto" && !on.state.armed {
        if on.account.paper() {
            " ▲ Paper trading is switched off for this account. It places nothing now."
        } else {
            " ▲ This account is not armed. It places nothing now."
        }
    } else {
        ""
    };
    let c = card(&[
        &heading(&if copy {
            format!("↳ {title}")
        } else {
            title.clone()
        }),
        &quiet(&format!("{}. {}.", sum[0], sum[1])),
        &how,
        &quiet(&format!("{about}{held}")),
    ]);
    for w in stats.map(worries).unwrap_or_default() {
        c.append(&text(&format!("▲ {w}")));
    }
    if let Some(line) = near
        .filter(|_| now != "off")
        .map(|w| json_text(w, "line"))
        .filter(|l| !l.is_empty())
    {
        c.append(&quiet(&line));
    }
    c.append(&quiet(&record(stats, &on.state.currency)));
    let change = {
        let (on, s) = (on.clone(), s.clone());
        button("Change", move || open(&on, s.clone(), false))
    };
    let test = {
        let (on, s, p) = (on.clone(), s.clone(), place.downgrade());
        button("Test", move || {
            let Some(p) = p.upgrade() else { return };
            let (d, o, x) = (app_desk(), on.clone(), s.clone());
            let (on, s) = (on.clone(), s.clone());
            into_place(
                &p,
                WAIT,
                move || test_run(&d.0, &o, &x, start_balance(&o), false),
                move |r| {
                    test_view(
                        &r,
                        Some(Box::new(move |h| {
                            open(&on, st::hours_copy(&s, &h, &uuid()), true)
                        })),
                    )
                    .upcast()
                },
            );
        })
    };
    let menu = extras(on, s, copy, m, &place, again);
    c.append(&wrapped(&[
        &named(change, &format!("Change {title}")),
        &named(test, &format!("Test {title} on recent candles")),
        &menu,
    ]));
    c.append(&place);
    if copy {
        c.set_margin_start(24);
    }
    c
}

fn extras(
    on: &Trading,
    s: &Value,
    copy: bool,
    m: &Mine,
    place: &gtk::Box,
    again: &Reload,
) -> gtk::MenuButton {
    let (id, title) = (json_text(s, "id"), name(s));
    let mut items: Vec<(&str, Box<dyn Fn()>)> = vec![];
    {
        let (on, id, p) = (on.clone(), id.clone(), place.downgrade());
        items.push((
            "Check it on candles it has not seen",
            Box::new(move || {
                let Some(p) = p.upgrade() else { return };
                let (d, o, id) = (app_desk(), on.clone(), id.clone());
                into_place(
                    &p,
                    WAIT,
                    move || {
                        d.0.core(
                            &o,
                            "POST",
                            &format!("/strategies/{}/walkforward", seg(&id)),
                            None,
                        )
                    },
                    |r| held_up(&r).upcast(),
                );
            }),
        ));
    }
    {
        let (on, s, p) = (on.clone(), s.clone(), place.downgrade());
        items.push((
            "Look for better settings",
            Box::new(move || {
                let Some(p) = p.upgrade() else { return };
                let (d, o) = (app_desk(), on.clone());
                let body = json!({ "strategy": s, "symbol": first_market(&s) });
                let (on, s) = (on.clone(), s.clone());
                into_place(
                    &p,
                    WAIT,
                    move || d.0.core(&o, "POST", "/strategies/optimise", Some(&body)),
                    move |r| better(&on, &s, &r).upcast(),
                );
            }),
        ));
    }
    if copy || m.all.iter().any(|c| json_text(c, "split_from") == id) {
        let (on, id, market, p) = (on.clone(), id.clone(), first_market(s), place.downgrade());
        let names: BTreeMap<String, String> = m
            .all
            .iter()
            .map(|x| (json_text(x, "id"), name(x)))
            .collect();
        items.push((
            "Test the copies together",
            Box::new(move || {
                let Some(p) = p.upgrade() else { return };
                let (d, o, names) = (app_desk(), on.clone(), names.clone());
                let path = format!(
                    "/strategies/{}/group_backtest?symbol={}&bars=1500",
                    seg(&id),
                    seg(&market)
                );
                let body = json!({ "start_balance": start_balance(&on), "compounding": false });
                into_place(
                    &p,
                    WAIT,
                    move || d.0.core(&o, "POST", &path, Some(&body)),
                    move |g| {
                        let b = stack(8, &[&test_view(&g["combined"], None)]);
                        for part in list(&g, "parts") {
                            let who = names
                                .get(&json_text(part, "id"))
                                .cloned()
                                .unwrap_or_default();
                            b.append(&text(&format!(
                                "{who}: {} trades, {}",
                                int(part, "trades"),
                                r_words(num(part, "total_r"))
                            )));
                        }
                        b.append(&quiet(&format!(
                            "At most {} open at once across the copies. The limit is {}.",
                            int(&g, "peak_open"),
                            int(&g, "max_positions")
                        )));
                        b.upcast()
                    },
                );
            }),
        ));
    } else {
        let (on, id, again) = (on.clone(), id.clone(), again.clone());
        items.push((
            "Make a copy for each session",
            Box::new(move || {
                let (d, o, id, again) = (app_desk(), on.clone(), id.clone(), again.clone());
                let make = job(move || {
                    let v =
                        d.0.core(&o, "POST", &format!("/strategies/{}/split", seg(&id)), None)?;
                    let copies: Vec<Value> = list(&v, "copies").into_iter().cloned().collect();
                    let n = copies.len();
                    if n > 0 {
                        d.0.change_settings(&o, |s| copies.iter().for_each(|c| st::put(s, c)))?;
                    }
                    let first = match n {
                        0 => "No copies were made.".into(),
                        1 => "Added 1 copy, off.".into(),
                        _ => format!("Added {n} copies, all off."),
                    };
                    Ok(std::iter::once(first)
                        .chain(words(&v, "notes"))
                        .collect::<Vec<_>>()
                        .join(" "))
                });
                run(make, move |_| again());
            }),
        ));
    }
    {
        let (on, again, title) = (on.clone(), again.clone(), title.clone());
        items.push(("Remove…", Box::new(move || {
            let (on, id, again, title) = (on.clone(), id.clone(), again.clone(), title.clone());
            ask(&format!("Remove {title}?"), "Its settings are deleted. Trades it has open stay open, and nothing manages them for it any more.", "Remove", true, move || {
                let (d, o, id, again, title) = (app_desk(), on.clone(), id.clone(), again.clone(), title.clone());
                run(job(move || d.0.change_settings(&o, |s| st::remove(s, &id)).map(|_| format!("{title} is removed."))), move |_| again());
            });
        })));
    }
    more(&title, items)
}

/// Asks before a strategy may place trades by itself. The other ways to run place nothing.
fn sure(on: &Trading, s: &Value, mode: &str, yes: impl Fn() + 'static) {
    if mode != "auto" {
        return yes();
    }
    let (whose, while_on) = if on.account.paper() {
        (
            ", with pretend money,",
            "for as long as paper trading is on",
        )
    } else if on.account.real_money() {
        (", with real money,", "for as long as the account is armed")
    } else {
        (
            ", with practice money,",
            "for as long as the account is armed",
        )
    };
    ask(
        &format!("Let {} place trades?", name(s)),
        &format!(
            "It places trades on {}{whose} without asking, {}% at risk each, {while_on}. Your non-negotiables still apply. You can turn it off at any time.",
            on.account.name,
            plain(num(s, "risk_pct"))
        ),
        "Let it trade",
        true,
        yes,
    );
}

fn set_mode(on: &Trading, s: &Value, to: &str, again: &Reload) {
    if mode(s) == to {
        return;
    }
    let mut next = s.clone();
    st::set_mode(&mut next, to);
    let (on2, again, to) = (on.clone(), again.clone(), to.to_string());
    let said = format!(
        "{}: {}.",
        name(s),
        MODES
            .iter()
            .find(|m| m.0 == to)
            .map_or(String::new(), |m| m.1.to_lowercase())
    );
    sure(on, s, &to, move || {
        let (d, o, next, said, again) = (
            app_desk(),
            on2.clone(),
            next.clone(),
            said.clone(),
            again.clone(),
        );
        run(
            job(move || d.0.change_settings(&o, |x| st::put(x, &next)).map(|_| said)),
            move |_| again(),
        );
    });
}

fn first_market(s: &Value) -> String {
    words(s, "symbols").into_iter().next().unwrap_or_default()
}

fn start_balance(on: &Trading) -> f64 {
    let b = on.state.balance;
    if b > 0.0 && b <= 1e9 {
        b
    } else {
        10_000.0
    }
}

/// Replays a strategy as it stands, saved or not.
fn test_run(
    d: &Desk,
    on: &Trading,
    s: &Value,
    balance: f64,
    compounding: bool,
) -> Result<Value, String> {
    let body = json!({ "strategy": s, "symbol": first_market(s), "bars": 1500, "start_balance": balance, "compounding": compounding });
    let r = d.core(on, "POST", "/strategies/test", Some(&body))?;
    if r.is_object() {
        Ok(r)
    } else {
        Err("The test gave no result.".into())
    }
}

fn held_up(r: &Value) -> gtk::Box {
    let line = |x: &Value| {
        if !x.is_object() {
            return "no figures".to_string();
        }
        let mut s = format!(
            "{} trades",
            num_opt(x, "trades").unwrap_or_else(|| num(x, "n"))
        );
        if let Some(p) = num_opt(x, "profit_factor") {
            s += &format!(", won ÷ lost {p:.2}");
        }
        if let Some(t) = num_opt(x, "total_r") {
            s += &format!(", {}", r_words(t));
        }
        s
    };
    let c = card(&[&heading(if flag(r, "passed") {
        "● It held up"
    } else {
        "▲ It did not hold up"
    })]);
    let why = json_text(r, "reason");
    if !why.is_empty() {
        c.append(&text(&why));
    }
    c.append(&quiet(&format!(
        "Where it was set up: {}. On candles it had not seen: {}.",
        line(&r["training"]),
        line(&r["holdout"])
    )));
    c
}

fn halves(x: &Value) -> String {
    format!(
        "First half {}, second half {}. {}",
        r_words(num(x, "first_half_r")),
        r_words(num(x, "second_half_r")),
        if flag(x, "holds") {
            "● Held in both"
        } else {
            "▲ Did not hold in both"
        }
    )
}

fn better(on: &Trading, s: &Value, r: &Value) -> gtk::Box {
    let c = card(&[
        &heading("Other settings, tried"),
        &text(&json_text(r, "summary")),
    ]);
    let words_of = |x: &Value| {
        format!(
            "{} trades, {}. {}",
            int(x, "trades"),
            r_words(num(x, "total_r")),
            halves(x)
        )
    };
    if r["current"].is_object() {
        c.append(&two(
            &format!("Now: {}", json_text(&r["current"], "label")),
            &words_of(&r["current"]),
        ));
    }
    let best = num_opt(r, "best").map(|b| b as usize);
    for (i, x) in list(r, "ranked").into_iter().enumerate() {
        let label = json_text(x, "label");
        let left = two(
            &format!("{}{label}", if Some(i) == best { "★ " } else { "" }),
            &words_of(x),
        );
        if !x["strategy"].is_object() {
            c.append(&left);
            continue;
        }
        let (on, next) = (on.clone(), st::better(s, &x["strategy"]));
        c.append(&row(
            &left,
            &[&named(
                button("Look at it", move || open(&on, next.clone(), false)),
                &format!("Look at {label}"),
            )],
        ));
    }
    c
}

// ---- ready-made ------------------------------------------------------------------

fn ready_made(on: &Trading, tab: &Again) -> gtk::Widget {
    let (d, o, show, tab) = (app_desk(), on.clone(), on.clone(), tab.clone());
    loaded(
        "the ready-made strategies",
        move || d.0.core(&o, "GET", "/strategies/library", None),
        move |library: Value, _| {
            let (library, on, tab) = (Rc::new(library), show.clone(), tab.clone());
            redrawn(move |a| {
                let markets: Vec<(String, String)> = list(&library, "markets")
                    .into_iter()
                    .map(|m| {
                        let (s, l) = (json_text(m, "symbol"), json_text(m, "label"));
                        (s.clone(), if l.is_empty() { s } else { l })
                    })
                    .collect();
                let mut now = MARKET.with(|m| m.borrow().clone());
                if let Some(first) = markets
                    .first()
                    .filter(|_| markets.iter().all(|m| m.0 != now))
                {
                    now = first.0.clone();
                    MARKET.with(|m| m.replace(now.clone()));
                }
                let a = a.clone();
                let b = stack(
                    12,
                    &[&wrapped(&[&pick("Market", &markets, &now, move |m| {
                        MARKET.with(|x| x.replace(m.into()));
                        a.draw();
                    })])],
                );
                let note = json_text(&library, "note");
                if !note.is_empty() {
                    b.append(&quiet(&note));
                }
                b.append(&pack(&on, &now, &tab));
                let mut any = false;
                for s in list(&library, "strategies") {
                    let tested: Vec<&Value> = list(s, "results")
                        .into_iter()
                        .chain(list(s, "by_timeframe"))
                        .filter(|r| json_text(r, "symbol") == now)
                        .collect();
                    if !tested.is_empty() {
                        any = true;
                        b.append(&ready_card(&on, s, &tested, &now));
                    }
                }
                if !any {
                    b.append(&text("None was tested on this market."));
                }
                b.upcast()
            })
            .upcast()
        },
    )
}

/// The market by this broker's name.
fn broker_name(on: &Trading, market: &str) -> String {
    on.state
        .broker_symbol(market)
        .unwrap_or_else(|| market.into())
}

/// The best few for one market, tested together.
fn pack(on: &Trading, market: &str, tab: &Again) -> gtk::Widget {
    let (d, o, m) = (app_desk(), on.clone(), market.to_string());
    let (on, market, tab) = (on.clone(), market.to_string(), tab.clone());
    loaded(
        "the best set for this market",
        move || {
            d.0.core(
                &o,
                "GET",
                &format!("/strategies/packs?symbol={}", seg(&m)),
                None,
            )
        },
        move |v: Value, _| {
            let Some(p) = list(&v, "packs")
                .into_iter()
                .find(|p| json_text(p, "symbol") == market)
                .cloned()
            else {
                return column(0).upcast();
            };
            let ids = words(&p, "pack_ids");
            let chosen: Vec<Value> = list(&p, "setups")
                .into_iter()
                .filter(|x| ids.contains(&json_text(x, "library_id")))
                .cloned()
                .collect();
            if chosen.is_empty() {
                return column(0).upcast();
            }
            let label = json_text(&p, "label");
            let which: Vec<_> = chosen
                .iter()
                .map(|c| format!("{} on {}", json_text(c, "name"), json_text(c, "timeframe")))
                .collect();
            let c = card(&[
                &heading(&format!(
                    "A set for {}",
                    if label.is_empty() { &market } else { &label }
                )),
                &text(&format!(
                    "{}. Together in the test: {}, largest drop {:.1}R.",
                    which.join(", "),
                    r_words(num(&p, "pack_total_r")),
                    num(&p, "pack_max_dd_r")
                )),
            ]);
            let line = numbers(&p, "pack_curve");
            if line.len() > 1 {
                c.append(&curve(line, "The set’s result in the test"));
            }
            c.append(&quiet("Past results do not promise future ones."));
            let (on, market, tab) = (on.clone(), market.clone(), tab.clone());
            c.append(&wrapped(&[&work_then(
                "Add the set, off",
                move || {
                    let (d, o, chosen, market) =
                        (app_desk(), on.clone(), chosen.clone(), market.clone());
                    Some(job(move || {
                        let real = broker_name(&o, &market);
                        let made: Vec<Value> = chosen
                            .iter()
                            .filter(|c| c["strategy"].is_object())
                            .map(|c| {
                                st::fresh(
                                    &c["strategy"],
                                    &uuid(),
                                    &format!(
                                        "{}, {market} {}",
                                        json_text(c, "name"),
                                        json_text(c, "timeframe")
                                    ),
                                    &real,
                                )
                            })
                            .collect();
                        d.0.change_settings(&o, |s| made.iter().for_each(|m| st::put(s, m)))?;
                        Ok(format!(
                            "Added {} strategies. They are off until you turn them on.",
                            made.len()
                        ))
                    }))
                },
                move |ok| {
                    if ok {
                        TAB.with(|t| t.replace("mine".into()));
                        tab.draw();
                    }
                },
            )]));
            c.upcast()
        },
    )
}

fn numbers(v: &Value, key: &str) -> Vec<f64> {
    list(v, key).into_iter().filter_map(Value::as_f64).collect()
}

fn ready_card(on: &Trading, s: &Value, tested: &[&Value], market: &str) -> gtk::Box {
    let title = json_text(s, "name");
    let c = card(&[
        &heading(&title),
        &text(&json_text(s, "line")),
        &quiet(format!("{}. {}", json_text(s, "family"), json_text(s, "verdict")).trim()),
    ]);
    let (on, s, market) = (on.clone(), s.clone(), market.to_string());
    let tested: Vec<Value> = tested.iter().map(|t| (*t).clone()).collect();
    c.append(&fold(
        &format!("How it works, and its results on {market}"),
        move || {
            let b = column(8);
            for h in words(&s, "how") {
                b.append(&text(&format!("• {h}")));
            }
            let origin = json_text(&s, "origin");
            if !origin.is_empty() {
                b.append(&quiet(&format!("From: {origin}")));
            }
            let mut done: Vec<String> = vec![];
            for r in &tested {
                let frame = json_text(r, "timeframe");
                if done.contains(&frame) {
                    continue;
                }
                done.push(frame.clone());
                let trades = num(r, "trades");
                let won = if trades > 0.0 {
                    format!("{:.0}% won", num(r, "wins") * 100.0 / trades)
                } else {
                    "none won".into()
                };
                let verdict = json_text(r, "verdict");
                let stands = if flag(r, "proven") {
                    "● Passed on candles it had not seen".to_string()
                } else if verdict == "holds" {
                    "● Made money in both halves".into()
                } else {
                    format!(
                        "▲ {}",
                        if verdict.is_empty() {
                            "Not proven".into()
                        } else {
                            capital(&verdict.replace('_', " "))
                        }
                    )
                };
                let left = two(
                    &format!("{frame}: {}", r_words(num(r, "total_r"))),
                    &format!(
                        "{trades} trades, {won}, won ÷ lost {:.2}, largest drop {:.1}R. {stands}",
                        num(r, "profit_factor"),
                        num(r, "max_drawdown_r")
                    ),
                );
                let (on, found, title, market) = (
                    on.clone(),
                    st::ready(&s, &frame),
                    json_text(&s, "name"),
                    market.clone(),
                );
                let said = format!("Use {title} on {market} {frame}");
                b.append(&row(
                    &left,
                    &[&named(
                        button("Use it", move || {
                            open(
                                &on,
                                st::fresh(&found, &uuid(), &title, &broker_name(&on, &market)),
                                true,
                            )
                        }),
                        &said,
                    )],
                ));
            }
            b.upcast()
        },
    ));
    c
}

// ---- found and replayed ----------------------------------------------------------

fn find(on: &Trading) -> gtk::Box {
    let (ask_box, want) = field(
        "What are you after?",
        "",
        "Example: steady gold breakouts in the London session",
        44,
    );
    let chart = app().state.borrow().panes[0].symbol.clone();
    let (market_box, market) = field("Market", &broker_name(on, &chart), "", 12);
    let (frame, style) = (
        Rc::new(RefCell::new("H1".to_string())),
        Rc::new(RefCell::new("auto".to_string())),
    );
    let (f, s) = (frame.clone(), style.clone());
    let frames: Vec<(&str, &str)> = TIMEFRAMES.iter().map(|t| (*t, *t)).collect();
    let place = column(12);
    let kinds = [
        ("auto", "Any"),
        ("smooth", "Steady"),
        ("trend", "Trend"),
        ("breakout", "Breakout"),
        ("reversal", "Reversal"),
        ("scalp", "Quick trades"),
    ];
    let (on, p) = (on.clone(), place.downgrade());
    let go = primary("Find and test", move || {
        let Some(p) = p.upgrade() else { return };
        let symbol = market.text().trim().to_string();
        if symbol.is_empty() {
            return problem("Choose a market first.");
        }
        let body = json!({ "prompt": want.text().trim(), "symbol": symbol, "timeframe": *frame.borrow(), "style": *style.borrow(), "risk_pct": 0.5 });
        let (d, o, on) = (app_desk(), on.clone(), on.clone());
        into_place(
            &p,
            "Building and testing several. This can take a few minutes.",
            move || d.0.core(&o, "POST", "/ai/strategy/discover", Some(&body)),
            move |r| {
                let b = stack(12, &[&text(&json_text(&r, "summary"))]);
                let best = num_opt(&r, "best_index").map(|b| b as usize);
                for (i, c) in list(&r, "candidates").into_iter().enumerate() {
                    b.append(&candidate(&on, c, Some(i) == best));
                }
                b.upcast()
            },
        );
    });
    stack(12, &[
        &card(&[
            &heading("Find a strategy for me"),
            &quiet("The engine builds several, tests each on your broker’s candles, and puts the ones that lasted first."),
            &ask_box,
            &wrapped(&[&market_box, &pick("Timeframe", &frames, "H1", move |t| { f.replace(t.into()); }), &pick("Kind", &kinds, "auto", move |t| { s.replace(t.into()); })]),
            &wrapped(&[&go]),
        ]),
        &place,
    ])
}

fn candidate(on: &Trading, c: &Value, best: bool) -> gtk::Box {
    let label = json_text(c, "label");
    let b = card(&[
        &heading(&format!("{}{label}", if best { "★ " } else { "" })),
        &text(&json_text(c, "why")),
        &figures(&[
            ("Result", r_words(num(c, "total_r"))),
            ("Trades", int(c, "trades").to_string()),
            ("Won", format!("{:.0}%", num(c, "win_rate_pct"))),
            ("Won ÷ lost", format!("{:.2}", num(c, "profit_factor"))),
            ("Largest drop", format!("{:.1}R", num(c, "max_drawdown_r"))),
        ]),
    ]);
    let line = numbers(c, "curve");
    if line.len() > 1 {
        b.append(&curve(line, "Its result in the test"));
    }
    b.append(&quiet(&halves(c)));
    if c["strategy"].is_object() {
        let (on, s, l) = (on.clone(), c["strategy"].clone(), label.clone());
        b.append(&wrapped(&[&named(
            button("Use it", move || {
                open(&on, st::fresh(&s, &uuid(), &l, ""), true)
            }),
            &format!("Use {label}"),
        )]));
    }
    b
}

fn portfolio(on: &Trading) -> gtk::Box {
    let place = column(10);
    let (on, p) = (on.clone(), place.downgrade());
    let choose = primary("Choose a research file…", move || {
        let (on, p) = (on.clone(), p.clone());
        open_file(
            "Choose a research file",
            "Research files",
            &["json"],
            move |path| {
                let Some(p) = p.upgrade() else { return };
                let (d, o) = (app_desk(), on.clone());
                into_place(
                    &p,
                    "Replaying. This can take a few minutes.",
                    move || {
                        if std::fs::metadata(&path)
                            .map_err(|_| "That file could not be opened.")?
                            .len()
                            > 16 * 1024 * 1024
                        {
                            return Err("That file is larger than 16 MB. Use the research command line for it.".into());
                        }
                        let bytes =
                            std::fs::read(&path).map_err(|_| "That file could not be read.")?;
                        let v: Value = serde_json::from_slice(&bytes)
                            .map_err(|_| "That is not a research file.")?;
                        d.0.core(&o, "POST", "/research/portfolio", Some(&v))
                    },
                    |r| replayed(r).upcast(),
                );
            },
        );
    });
    stack(12, &[
        &card(&[
            &heading("Portfolio replay"),
            &quiet("Compares markets and strategies on imported bid and ask data, sharing one account’s money. It never sends an order."),
            &wrapped(&[&choose]),
        ]),
        &place,
    ])
}

fn replayed(r: Value) -> gtk::Box {
    let kept_back = json_text(&r, "version") == "native-validation-v1";
    let one = if kept_back { &r["holdout"] } else { &r };
    let c = card(&[&heading(if kept_back {
        "On candles kept back"
    } else {
        "First look"
    })]);
    if kept_back {
        let s = json_text(&r, "selected");
        c.append(&text(&format!(
            "Chosen: {}",
            if s.is_empty() {
                "none, no strategy was good enough"
            } else {
                &s
            }
        )));
    }
    c.append(&text(&format!(
        "Result {} {}, largest drop {}%, {} closed trades.",
        json_text(one, "net"),
        json_text(one, "currency"),
        json_text(one, "max_drawdown_pct"),
        list(one, "trades").len()
    )));
    let line: Vec<f64> = list(one, "curve")
        .into_iter()
        .map(|p| num(p, "equity"))
        .collect();
    if line.len() > 1 {
        c.append(&curve(line, "The account through the replay"));
    }
    let hard = json_text(&r["stressed_holdout"], "net");
    if !hard.is_empty() {
        c.append(&text(&format!("With higher costs: {hard}.")));
    }
    for g in list(&one["diagnostics"], "by_strategy_symbol") {
        let s = &g["summary"];
        c.append(&two(
            &format!("{}, {}", json_text(g, "symbol"), json_text(g, "strategy")),
            &format!(
                "Result {}, before costs {}, commission {}, overnight {}",
                json_text(s, "net"),
                json_text(s, "gross"),
                json_text(s, "commission"),
                json_text(s, "financing")
            ),
        ));
    }
    for l in words(one, "limitations") {
        c.append(&quiet(&format!("• {l}")));
    }
    let whole = serde_json::to_vec_pretty(&r).unwrap_or_default();
    c.append(&wrapped(&[&button("Save the full report…", move || {
        let whole = whole.clone();
        save_file("portfolio-research.json", move || Ok(whole));
    })]));
    c
}

// ---- what a test found -----------------------------------------------------------

type Keep = Box<dyn Fn(Vec<i64>)>;

/// What the engine found when it replayed a strategy.
fn test_view(r: &Value, keep: Option<Keep>) -> gtk::Box {
    let (split, trades) = (&r["by_session"], num(r, "trades"));
    let c = card(&[
        &strong(&format!(
            "{trades} trades, {}, won {}",
            r_words(num(r, "total_r")),
            st::won(r)
        )),
        &quiet(&format!("{}. {}", st::prices(r), st::costs(r))),
    ]);
    for note in [
        json_text(r, "data_note"),
        json_text(r, "flow_note"),
        st::money_line(r),
    ] {
        if !note.is_empty() {
            c.append(&text(&note));
        }
    }
    let balance = st::balance(r);
    if balance.len() > 1 {
        c.append(&curve(balance, "Balance after each closed trade"));
        c.append(&quiet("Balance after each closed trade."));
    }
    let trust = st::trust(r);
    if !trust.is_empty() {
        c.append(&heading("How far to trust it"));
        trust.iter().for_each(|t| c.append(&text(t)));
    }
    if !list(split, "sessions").is_empty() && trades > 0.0 {
        c.append(&split_rows(
            "By session, UK time",
            &split["sessions"],
            false,
        ));
        c.append(&text(&st::lost(r)));
        let s = split.clone();
        c.append(&fold("Hours and days", move || {
            stack(
                10,
                &[
                    &split_rows("Hours, UK time", &s["blocks"], false),
                    &split_rows("Days", &s["days"], true),
                ],
            )
            .upcast()
        }));
        if let Some(keep) = keep {
            match st::best_hours(r) {
                Some(h) => c.append(&wrapped(&[&button(
                    "Make a copy that trades only the best hours",
                    move || keep(h.clone()),
                )])),
                None => c.append(&quiet(
                    "No hours made money on 5 trades or more, so there are none to keep yet.",
                )),
            }
        }
    }
    let sample: Vec<Value> = list(r, "sample").into_iter().cloned().collect();
    if !sample.is_empty() {
        let n = sample.len();
        c.append(&fold(
            &if flag(r, "trades_listed_all") {
                format!("All {n} trades")
            } else {
                format!("The {n} trades listed")
            },
            move || {
                by_page(sample.clone(), 40, "Show more trades", |t, into| {
                    into.append(&row(
                        &quiet(&st::trade(t, |at| format!("{} UTC", clock::stamp(at)))),
                        &[&strong(&r_words(num(t, "r")))],
                    ));
                })
                .upcast()
            },
        ));
    }
    c
}

fn split_rows(title: &str, all: &Value, traded_only: bool) -> gtk::Box {
    let b = stack(4, &[&strong(title)]);
    for x in rows(all)
        .into_iter()
        .filter(|x| !traded_only || num(x, "trades") > 0.0)
    {
        let said = if num(x, "trades") > 0.0 {
            format!(
                "{} trades, won {}, {}",
                num(x, "trades"),
                st::won(x),
                r_words(num(x, "total_r"))
            )
        } else {
            "no trades".into()
        };
        b.append(&row(&text(&json_text(x, "label")), &[&quiet(&said)]));
    }
    b
}

/// The result for every pair of two settings.
fn grid(r: &Value) -> gtk::Box {
    let (across, down) = (numbers(&r["x"], "values"), numbers(&r["y"], "values"));
    let (cells, best) = (
        r["cells"].as_array().cloned().unwrap_or_default(),
        num_opt(r, "best").map(|b| b as usize),
    );
    let g = gtk::Grid::builder()
        .column_spacing(16)
        .row_spacing(6)
        .build();
    let two_places = |v: f64| plain((v * 100.0).round() / 100.0);
    for (x, v) in across.iter().enumerate() {
        g.attach(&quiet(&two_places(*v)), x as i32 + 1, 0, 1, 1);
    }
    for (y, v) in down.iter().enumerate() {
        g.attach(&quiet(&two_places(*v)), 0, y as i32 + 1, 1, 1);
        for x in 0..across.len() {
            let at = y * across.len() + x;
            let l = text(&format!(
                "{}{}",
                if best == Some(at) { "★ " } else { "" },
                st::cell(cells.get(at))
            ));
            l.set_wrap(false);
            g.attach(&l, x as i32 + 1, y as i32 + 1, 1, 1);
        }
    }
    let c = card(&[
        &heading("Result for each pair, times the risk"),
        &quiet(&format!(
            "{} goes across. {} goes down. ★ is the best. — could not be tried.",
            json_text(r, "x_label"),
            json_text(r, "y_label")
        )),
        &gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .child(&g)
            .build(),
    ]);
    words(r, "words").iter().for_each(|w| c.append(&text(w)));
    c
}

// ---- building one ----------------------------------------------------------------

struct Draft {
    account: String,
    s: RefCell<Value>,
    fresh: bool,
    /// Started from nothing, so how to start it is still to be chosen.
    blank: Cell<bool>,
    way: RefCell<String>,
    /// What was typed or pasted for each way, and what the engine made of it.
    typed: RefCell<BTreeMap<String, String>>,
    read: RefCell<BTreeMap<String, Value>>,
    step: Cell<usize>,
    touched: Cell<bool>,
}

impl Draft {
    fn new(on: &Trading, s: Value, fresh: bool, blank: bool) -> Rc<Self> {
        Rc::new(Self {
            account: on.account.id.clone(),
            s: RefCell::new(s),
            fresh,
            blank: Cell::new(blank),
            way: RefCell::new("steps".into()),
            typed: RefCell::default(),
            read: RefCell::default(),
            step: Cell::new(0),
            touched: Cell::new(false),
        })
    }

    fn empty(on: &Trading) -> Rc<Self> {
        let chart = app().state.borrow().panes[0].symbol.clone();
        Self::new(on, st::new(&uuid(), &[broker_name(on, &chart)]), true, true)
    }

    /// Its account, while that is the one in use.
    fn on(&self) -> Result<Trading, String> {
        app()
            .desk
            .now()
            .filter(|t| t.account.id == self.account)
            .ok_or_else(|| {
                "The account this strategy belongs to is not connected. Go back to it first.".into()
            })
    }
}

/// Opens the builder on something saved, found or read.
pub fn open(on: &Trading, s: Value, fresh: bool) {
    DRAFT.with(|d| d.replace(Some(Draft::new(on, s, fresh, false))));
    app().go("/strategies/build");
}

/// A new strategy, or the new one that was being worked on and is not saved yet.
fn build_new(on: &Trading) {
    let keep = DRAFT.with(|d| {
        d.borrow()
            .as_ref()
            .is_some_and(|d| d.fresh && d.touched.get() && d.account == on.account.id)
    });
    if !keep {
        DRAFT.with(|d| d.replace(Some(Draft::empty(on))));
    }
    app().go("/strategies/build");
}

pub fn build_page() -> gtk::Widget {
    // Opened from the search there is nothing to work on yet, so a new one is started.
    let body = match DRAFT.with(|d| d.borrow().clone()) {
        Some(d) => builder(d).upcast(),
        None => with_account(WHY, |on| {
            let d = DRAFT.with(|x| x.borrow().clone()).unwrap_or_else(|| {
                let new = Draft::empty(on);
                DRAFT.with(|x| x.replace(Some(new.clone())));
                new
            });
            builder(d).upcast()
        }),
    };
    super::kit::page(&[&body])
}

struct Builder {
    d: Rc<Draft>,
    again: Again,
    says: gtk::Label,
    /// What is typed wrong now, by box.
    wrong: RefCell<BTreeMap<String, String>>,
    turn: Cell<u32>,
    busy: Cell<bool>,
}

/// Where in the strategy a group of boxes keeps its values.
type At = Rc<dyn for<'a> Fn(&'a mut Value) -> &'a mut Value>;

fn at(f: impl for<'a> Fn(&'a mut Value) -> &'a mut Value + 'static) -> At {
    Rc::new(f)
}

fn builder(d: Rc<Draft>) -> gtk::Box {
    redrawn(move |a| {
        let says = text("");
        says.add_css_class("problem");
        says.set_visible(false);
        let b = Rc::new(Builder {
            d: d.clone(),
            again: a.clone(),
            says,
            wrong: RefCell::default(),
            turn: Cell::new(0),
            busy: Cell::new(false),
        });
        b.show().upcast()
    })
}

impl Builder {
    fn say(&self, s: &str) {
        self.says.set_text(&if s.is_empty() {
            String::new()
        } else {
            format!("▲ {s}")
        });
        self.says.set_visible(!s.is_empty());
    }

    fn show(self: &Rc<Self>) -> gtk::Box {
        let (d, step) = (&self.d, self.d.step.get());
        let way = d.way.borrow().clone();
        let start = d.blank.get() && step == 0;
        let writing = start && way != "steps";
        let title = if writing {
            "Build a strategy".into()
        } else {
            format!("Step {} of {}: {}", step + 1, STEPS.len(), STEPS[step])
        };
        let x = d.clone();
        let leave = button("Leave without saving", move || {
            let go = || {
                DRAFT.with(|d| d.replace(None));
                app().go("/strategies");
            };
            if !x.touched.get() {
                return go();
            }
            ask(
                "Leave without saving?",
                if x.fresh {
                    "This strategy is not saved yet, so it is lost."
                } else {
                    "Your changes are lost. The saved strategy stays as it was."
                },
                "Leave",
                true,
                go,
            );
        });
        let all = stack(14, &[&row(&heading(&title), &[&leave])]);
        if start {
            let me = self.clone();
            all.append(&chips(&st::WAYS, &way, move |w| {
                me.d.way.replace(w.into());
                me.again.draw();
            }));
        }
        if writing {
            all.append(&self.write(&way));
            return all;
        }
        let steps: Vec<(String, String)> = STEPS
            .iter()
            .enumerate()
            .map(|(i, s)| (i.to_string(), format!("{}. {s}", i + 1)))
            .collect();
        let steps: Vec<(&str, &str)> = steps
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let me = self.clone();
        all.append(&chips(&steps, &step.to_string(), move |i| {
            me.turn_to(i.parse().unwrap_or(0))
        }));
        let place = column(12);
        for w in self.step() {
            place.append(&w);
        }
        all.append(&place);
        all.append(&self.says);
        let (back, next) = (self.clone(), self.clone());
        let feet = wrapped(&[&usable(
            button("Back", move || {
                back.turn_to(back.d.step.get().saturating_sub(1))
            }),
            step > 0,
        )]);
        if step + 1 < STEPS.len() {
            feet.append(&primary("Next", move || {
                next.turn_to(next.d.step.get() + 1)
            }));
        }
        all.append(&feet);
        self.look();
        all
    }

    fn turn_to(&self, step: usize) {
        if let Some(w) = self.wrong_now() {
            return self.say(&w);
        }
        self.d.step.set(step.min(STEPS.len() - 1));
        self.again.draw();
    }

    fn wrong_now(&self) -> Option<String> {
        self.wrong.borrow().values().next().cloned()
    }

    /// Something changed: the engine is asked, once the typing stops, whether it would run this.
    fn changed(self: &Rc<Self>, redraw: bool) {
        self.d.touched.set(true);
        if redraw {
            return self.again.draw();
        }
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let me = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(400), move || {
            if let Some(b) = me.upgrade().filter(|b| b.turn.get() == turn) {
                b.look();
            }
        });
    }

    fn edit(self: &Rc<Self>, redraw: bool, f: impl FnOnce(&mut Value)) {
        f(&mut self.d.s.borrow_mut());
        self.changed(redraw);
    }

    /// The strategy as it stands with its account, or what is wrong before anyone is asked.
    fn ready(&self) -> Result<(Trading, Value), String> {
        if let Some(w) = self.wrong_now() {
            return Err(w);
        }
        let s = self.d.s.borrow().clone();
        if words(&s, "symbols").is_empty() {
            return Err("Choose at least one market.".into());
        }
        Ok((self.d.on()?, s))
    }

    fn look(self: &Rc<Self>) {
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let (on, s) = match self.ready() {
            Ok(r) => r,
            Err(e) => return self.say(&e),
        };
        let (d, me) = (app_desk(), Rc::downgrade(self));
        work(
            move || checked(&d.0, &on, &s),
            move |r| {
                if let Some(b) = me.upgrade().filter(|b| b.turn.get() == turn) {
                    b.say(r.err().as_deref().unwrap_or_default());
                }
            },
        );
    }

    // ---- in words, or from Pine ----

    /// What was typed, a way to have it read, and exactly what was taken from
    /// it and what was not.
    fn write(self: &Rc<Self>, way: &str) -> gtk::Box {
        let pine = way == "pine";
        let had = self.d.typed.borrow().get(way).cloned().unwrap_or_default();
        let (row_box, view) = writing(
            if pine {
                "Pine strategy"
            } else {
                "In your own words"
            },
            &had,
            if pine { 260 } else { 130 },
        );
        view.set_monospace(pine);
        let answer = column(12);
        let show = {
            let (me, way, answer) = (Rc::downgrade(self), way.to_string(), answer.downgrade());
            Rc::new(move || {
                let (Some(me), Some(answer)) = (me.upgrade(), answer.upgrade()) else {
                    return;
                };
                clear(&answer);
                let read = me.d.read.borrow();
                if let Some(r) = read.get(&way) {
                    answer.append(&me.told(&way, r));
                }
            })
        };
        let (me, w, s) = (Rc::downgrade(self), way.to_string(), show.clone());
        view.buffer().connect_changed(move |b| {
            let Some(me) = me.upgrade() else { return };
            let now = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
            me.d.typed.borrow_mut().insert(w.clone(), now);
            me.d.touched.set(true);
            // What was read is of the words as they were.
            let had = me.d.read.borrow_mut().remove(&w).is_some();
            if had {
                s();
            }
        });
        let (me, w, v, s) = (self.clone(), way.to_string(), view.clone(), show.clone());
        let read = primary(if pine { "Convert it" } else { "Read it" }, move || {
            let typed = written(&v);
            if typed.trim().is_empty() {
                return problem(if pine {
                    "Paste the script first."
                } else {
                    "Write the strategy first."
                });
            }
            let on = match me.d.on() {
                Ok(o) => o,
                Err(e) => return problem(&e),
            };
            if me.busy.replace(true) {
                return;
            }
            let (path, body) = if pine {
                ("/strategies/import-pine", json!({ "source": typed }))
            } else {
                ("/strategies/read", json!({ "text": typed.trim() }))
            };
            let (d, me, w, v, s) = (app_desk(), me.clone(), w.clone(), v.clone(), s.clone());
            work(
                move || d.0.core(&on, "POST", path, Some(&body)),
                move |r| {
                    me.busy.set(false);
                    match r {
                        Ok(_) if written(&v) != typed => {}
                        Ok(r) => {
                            me.d.read.borrow_mut().insert(w, r);
                            s();
                        }
                        Err(e) => problem(&e),
                    }
                },
            );
        });
        let feet = wrapped(&[&read]);
        if pine {
            feet.append(&go_button("Open Pine Studio", "/scripts/studio"));
        }
        let c = card(&[&quiet(st::way_line(way)), &row_box]);
        if !pine {
            c.append(&quiet(&format!("Example: {}", st::EXAMPLE)));
        }
        c.append(&feet);
        show();
        stack(14, &[&c, &answer])
    }

    fn told(self: &Rc<Self>, way: &str, r: &Value) -> gtk::Box {
        let (taken, left, found) = st::read(way, r);
        let c = card(&[]);
        if found.is_none() {
            c.append(&notice(&[&text(&format!("▲ {}", st::nothing_read(way)))]));
        }
        if !taken.is_empty() {
            c.append(&heading("What we read"));
            taken
                .iter()
                .for_each(|t| c.append(&text(&format!("✓ {t}"))));
        }
        if !left.is_empty() {
            c.append(&heading(if way == "pine" {
                "Could not be converted"
            } else {
                "Not understood. Nothing was taken from these"
            }));
            left.iter().for_each(|t| c.append(&text(&format!("▲ {t}"))));
        }
        if let Some(found) = found {
            c.append(&quiet("It starts switched off. You can change every part of it in the steps before you save it."));
            let me = self.clone();
            c.append(&wrapped(&[&primary("Review, test and save", move || {
                me.d.s.replace(st::fresh(&found, &uuid(), "", ""));
                // From here it is a strategy to change: reading it again would undo what is changed in the steps.
                me.d.way.replace("steps".into());
                me.d.touched.set(true);
                me.d.blank.set(false);
                me.again.draw();
            })]));
        }
        c
    }

    // ---- what a step asks ----

    fn ask(
        self: &Rc<Self>,
        now: &Value,
        f: &Field,
        place: &At,
        id: &str,
        redraw: bool,
    ) -> gtk::Widget {
        let (me, place, g) = (self.clone(), place.clone(), f.clone());
        if f.is_switch() {
            let t = Toggle::new(f.label, &f.line, f.on(now));
            t.changed(move |on| me.edit(redraw, |s| g.set(place(s), json!(on))));
            return listed(&[&t.row]).upcast();
        }
        if !f.choices.is_empty() {
            let v = f.words(now);
            let mut all = f.choices.clone();
            if all.iter().all(|c| c.0 != v) {
                all.push((v.clone(), v.clone()));
            }
            return pick(f.label, &all, &v, move |k| {
                me.edit(redraw, |s| g.set(place(s), json!(k)))
            })
            .upcast();
        }
        let (b, e) = field(f.label, &f.words(now), "", 12);
        let id = format!("{id}.{}", f.key);
        e.connect_changed(move |e| match g.typed(&e.text()) {
            Ok(v) => {
                me.wrong.borrow_mut().remove(&id);
                me.edit(false, |s| g.set(place(s), v));
            }
            Err(why) => {
                me.wrong.borrow_mut().insert(id.clone(), why);
                me.changed(false);
            }
        });
        if !f.line.is_empty() {
            b.append(&quiet(&f.line));
        }
        b.upcast()
    }

    /// Numbers and choices side by side, switches under them.
    fn asks(self: &Rc<Self>, now: &Value, fields: &[Field], place: &At, id: &str) -> gtk::Box {
        let (side, under) = (wrapped(&[]), column(6));
        for f in fields {
            let w = self.ask(now, f, place, id, false);
            if f.is_switch() {
                under.append(&w);
            } else {
                side.append(&w);
            }
        }
        side.set_visible(side.first_child().is_some());
        under.set_visible(under.first_child().is_some());
        stack(8, &[&side, &under])
    }

    fn step(self: &Rc<Self>) -> Vec<gtk::Widget> {
        let s = self.d.s.borrow().clone();
        match self.d.step.get() {
            0 => self.markets(&s),
            1 => self.entry(&s),
            2 => self.checks(&s),
            3 => self.stop_and_target(&s),
            4 => self.exits(&s),
            5 => self.hours_and_risk(&s),
            _ => self.finish(&s),
        }
    }

    fn markets(self: &Rc<Self>, s: &Value) -> Vec<gtk::Widget> {
        let (name_box, e) = field("Name", &json_text(s, "name"), "", 28);
        let me = self.clone();
        e.connect_changed(move |e| {
            let t = e.text().to_string();
            me.edit(false, |s| s["name"] = json!(t));
        });
        let frames: Vec<(&str, &str)> = TIMEFRAMES.iter().map(|t| (*t, *t)).collect();
        let me = self.clone();
        let frame = pick("Timeframe", &frames, &json_text(s, "timeframe"), move |t| {
            me.edit(false, |s| s["timeframe"] = json!(t))
        });

        // What it trades, what is watched, and gold, bitcoin and the indices by
        // this broker's names. Any other is a word away.
        let own = words(s, "symbols");
        let on = self.d.on().ok();
        let known = on.as_ref().is_some_and(|o| !o.state.specs.is_empty());
        let mut offered: Vec<(String, String)> =
            own.iter().map(|m| (m.clone(), m.clone())).collect();
        let watched = app().state.borrow().markets.clone();
        for m in ["XAUUSD", "BTCUSD", "NAS100", "SP500", "GER40"]
            .map(String::from)
            .into_iter()
            .chain(watched)
        {
            let real = on
                .as_ref()
                .and_then(|o| o.state.broker_symbol(&m))
                .or_else(|| (!known).then_some(m));
            if let Some(r) = real.filter(|r| !offered.iter().any(|o| o.0.eq_ignore_ascii_case(r))) {
                offered.push((r.clone(), r));
            }
        }
        offered.truncate(40.max(own.len()));
        let me = self.clone();
        let boxes = ticks(
            "Markets. It never trades one you have not ticked.",
            &offered,
            &own,
            move |m| me.edit(false, |s| s["symbols"] = json!(m)),
        );

        let (other_box, other) = field("Another market", "", "", 14);
        let me = self.clone();
        let add = button("Add it", move || {
            let typed = other.text().trim().to_string();
            if typed.is_empty() {
                return;
            }
            let real = on
                .as_ref()
                .and_then(|o| o.state.broker_symbol(&typed))
                .or_else(|| (!known).then(|| typed.to_uppercase()));
            let Some(real) = real else {
                return me.say(&format!("This account has no market called {typed}."));
            };
            me.edit(true, |s| {
                let mut m = words(s, "symbols");
                if !m.contains(&real) {
                    m.push(real);
                }
                s["symbols"] = json!(m);
            });
        });
        vec![
            wrapped(&[&name_box, &frame]).upcast(),
            boxes.upcast(),
            wrapped(&[&other_box, &add]).upcast(),
        ]
    }

    fn entry(self: &Rc<Self>, s: &Value) -> Vec<gtk::Widget> {
        let all = st::all_triggers(s);
        let mut out: Vec<gtk::Widget> = vec![];
        for (i, e) in all.iter().enumerate() {
            let kind = json_text(e, "kind");
            let place = at(move |s| st::trigger_mut(s, i));
            let head = heading(&st::entry_words(e));
            let c = if i > 0 {
                let me = self.clone();
                card(&[&row(
                    &head,
                    &[&named(
                        button("Remove", move || {
                            me.edit(true, |s| st::remove_trigger(s, i))
                        }),
                        &format!("Remove trigger {}", i + 1),
                    )],
                )])
            } else {
                card(&[&head])
            };
            let (me, p) = (self.clone(), place.clone());
            let name = if i == 0 {
                "Main trigger".into()
            } else {
                format!("Trigger {}", i + 1)
            };
            c.append(&wrapped(&[&pick(
                &name,
                &st::triggers(i == 0, &kind),
                &kind,
                move |k| me.edit(true, |s| *p(s) = st::entry(k)),
            )]));
            if kind == "structure_break" {
                let (me, p) = (self.clone(), place.clone());
                c.append(&ticks(
                    "Which breaks",
                    &st::BREAKS,
                    &words(e, "kinds"),
                    move |k| me.edit(false, |s| p(s)["kinds"] = json!(k)),
                ));
            }
            if kind == "research" {
                let setup = st::setup_of(e);
                let (me, p) = (self.clone(), place.clone());
                c.append(&wrapped(&[&pick(
                    "Setup",
                    &st::setups_for(s, &setup),
                    &setup,
                    move |k| me.edit(true, |s| st::choose_setup(p(s), k)),
                )]));
                let p = place.clone();
                let model = at(move |s| {
                    let m = &mut p(s)["model"];
                    if !m.is_object() {
                        *m = json!({ "setup": "trend_pullback" });
                    }
                    m
                });
                c.append(&self.asks(
                    &e["model"],
                    &st::setup_fields(&setup),
                    &model,
                    &format!("setup{i}"),
                ));
            }
            if kind == "pine" {
                c.append(&quiet(
                    "Its code is the script you added. Change it in Pine Studio and add it again.",
                ));
            }
            c.append(&self.asks(e, &st::entry_fields(&kind), &place, &format!("entry{i}")));
            out.push(c.upcast());
        }
        let me = self.clone();
        out.push(
            wrapped(&[&usable(
                button("Add another trigger", move || {
                    me.edit(true, st::add_trigger)
                }),
                all.len() < st::MOST_TRIGGERS,
            )])
            .upcast(),
        );
        let whole = at(|s| s);
        if all.len() > 1 {
            let w = wrapped(&[&self.ask(s, &st::combine(), &whole, "", true)]);
            if json_text(s, "combine") != "any" {
                w.append(&self.ask(s, &st::within(), &whole, "", false));
            }
            out.push(card(&[&w]).upcast());
        }
        let t = Toggle::new(
            "Only with the market’s direction",
            "It takes buys only while the bigger trend is up, and sells only while it is down.",
            crate::core::json::flag_or(s, "with_bias_only", true),
        );
        let me = self.clone();
        t.changed(move |on| me.edit(false, |s| s["with_bias_only"] = json!(on)));
        out.push(listed(&[&t.row]).upcast());
        out
    }

    fn checks(self: &Rc<Self>, s: &Value) -> Vec<gtk::Widget> {
        let (frame, all) = (json_text(s, "timeframe"), list(s, "confirmations"));
        let mut out: Vec<gtk::Widget> = vec![
            quiet(if all.is_empty() {
                "None: the entry alone decides. Add one if a setup should also agree with something else."
            } else {
                "Every one must agree on the signal candle, or the trade is not taken."
            })
            .upcast(),
        ];
        for (i, c) in all.iter().enumerate() {
            let me = self.clone();
            let gone = button("Remove", move || {
                me.edit(true, |s| {
                    let mut left: Vec<Value> =
                        list(s, "confirmations").into_iter().cloned().collect();
                    if i < left.len() {
                        left.remove(i);
                    }
                    st::set_checks(s, left);
                });
            });
            let head = row(
                &heading(&st::check_words(c, &frame)),
                &[&named(gone, &format!("Remove confirmation {}", i + 1))],
            );
            let place = at(move |s| &mut s["confirmations"][i]);
            out.push(
                card(&[
                    &head,
                    &self.check(s, c, &frame, &place, &format!("check{i}"), false),
                ])
                .upcast(),
            );
        }
        let me = self.clone();
        let add = button("Add a confirmation", move || {
            me.edit(true, |s| {
                let mut all: Vec<Value> = list(s, "confirmations").into_iter().cloned().collect();
                if all.len() < st::MOST_CHECKS {
                    all.push(st::check("ema_trend", &json_text(s, "timeframe")));
                }
                st::set_checks(s, all);
            });
        });
        out.push(wrapped(&[&usable(add, all.len() < st::MOST_CHECKS)]).upcast());
        out
    }

    fn check(
        self: &Rc<Self>,
        s: &Value,
        c: &Value,
        frame: &str,
        place: &At,
        id: &str,
        inside: bool,
    ) -> gtk::Box {
        let kind = json_text(c, "kind");
        let (me, p, f) = (self.clone(), place.clone(), frame.to_string());
        let b = stack(
            8,
            &[
                &wrapped(&[&pick(
                    "Check",
                    &st::checks_for(s, &kind, inside),
                    &kind,
                    move |k| me.edit(true, |s| *p(s) = st::check(k, &f)),
                )]),
                &self.asks(c, &st::check_fields(&kind, frame), place, id),
            ],
        );
        if kind == "when_near" {
            let (me, p) = (self.clone(), place.clone());
            b.append(&ticks("Zones", &st::ZONES, &words(c, "zones"), move |z| {
                me.edit(false, |s| p(s)["zones"] = json!(z))
            }));
            if c["require"].is_object() {
                let p = place.clone();
                b.append(&text("Then this must agree:"));
                b.append(&self.check(
                    s,
                    &c["require"],
                    frame,
                    &at(move |s| &mut p(s)["require"]),
                    &format!("{id}.then"),
                    true,
                ));
            }
        }
        if kind == "any_of" {
            let inner = list(c, "checks");
            for (n, x) in inner.iter().enumerate() {
                let p = place.clone();
                let one = card(&[&self.check(
                    s,
                    x,
                    frame,
                    &at(move |s| &mut p(s)["checks"][n]),
                    &format!("{id}.{n}"),
                    true,
                )]);
                if inner.len() > 2 {
                    let (me, p) = (self.clone(), place.clone());
                    one.append(&link("Remove this one", move || {
                        me.edit(true, |s| {
                            if let Some(a) = p(s)["checks"]
                                .as_array_mut()
                                .filter(|a| a.len() > 2 && n < a.len())
                            {
                                a.remove(n);
                            }
                        });
                    }));
                }
                b.append(&one);
            }
            let (me, p, f) = (self.clone(), place.clone(), frame.to_string());
            let add = button("Add one to choose from", move || {
                me.edit(true, |s| {
                    if let Some(a) = p(s)["checks"].as_array_mut().filter(|a| a.len() < 6) {
                        a.push(st::check("candle", &f));
                    }
                });
            });
            b.append(&wrapped(&[&usable(add, inner.len() < 6)]));
        }
        b
    }

    fn stop_and_target(self: &Rc<Self>, s: &Value) -> Vec<gtk::Widget> {
        let mut s = s.clone();
        if !s["stop"].is_object() {
            s["stop"] = st::stop("last_swing");
            self.d.s.borrow_mut()["stop"] = s["stop"].clone();
        }
        let stop = &s["stop"];
        let mode = json_text(stop, "mode");
        let me = self.clone();
        let c = card(&[
            &heading("Stop"),
            &quiet("A strategy works out its size from its stop, so each one has its own. This has nothing to do with the orders you place yourself."),
            &wrapped(&[&pick("Where the stop goes", &st::STOPS, &mode, move |m| me.edit(true, |s| s["stop"] = st::stop(m)))]),
        ]);
        if mode == "level" {
            let me = self.clone();
            c.append(&ticks(
                "Levels it may sit beyond",
                &st::LEVELS,
                &st::levels_of(stop, &st::STOP_LEVELS),
                move |k| me.edit(false, |s| s["stop"]["kinds"] = json!(k)),
            ));
        }
        c.append(&self.asks(
            stop,
            &st::stop_fields(&mode),
            &at(|s| &mut s["stop"]),
            "stop",
        ));

        let next = st::at_next_level(&s);
        let me = self.clone();
        let where_to = pick(
            "Where the target goes",
            &[
                ("r", "A number of times the risk"),
                ("level", "At the next level"),
            ],
            if next { "level" } else { "r" },
            move |v| {
                let level = v == "level";
                me.edit(true, |s| st::choose_target(s, level));
            },
        );
        let t = card(&[&heading("Target"), &wrapped(&[&where_to])]);
        if next {
            let me = self.clone();
            t.append(&ticks(
                "Levels it may stop short of",
                &st::LEVELS,
                &st::levels_of(&s["target"], &st::TARGET_LEVELS),
                move |k| me.edit(false, |s| s["target"]["kinds"] = json!(k)),
            ));
            t.append(&self.asks(
                &s["target"],
                &st::target_fields(),
                &at(|s| &mut s["target"]),
                "target",
            ));
        } else {
            let (b, e) = field("Times the risk", &plain(st::target_r(&s)), "", 12);
            let me = self.clone();
            e.connect_changed(move |e| {
                match typed(&e.text()).filter(|v| (0.0..=20.0).contains(v)) {
                    Some(v) => {
                        me.wrong.borrow_mut().remove("target");
                        me.edit(false, |s| st::set_target_r(s, v));
                    }
                    None => {
                        me.wrong
                            .borrow_mut()
                            .insert("target".into(), "Target: a number from 0 to 20.".into());
                        me.changed(false);
                    }
                }
            });
            t.append(&wrapped(&[&b]));
            if let Some(aim) = st::own_aim(&s) {
                t.append(&quiet(&format!("0 aims for {aim}.")));
            }
        }
        vec![c.upcast(), t.upcast()]
    }

    fn exits(self: &Rc<Self>, s: &Value) -> Vec<gtk::Widget> {
        let mut out: Vec<gtk::Widget> = vec![quiet(if s["exits"].is_object() {
            "These replace the account’s breakeven and trailing for this strategy’s trades."
        } else {
            "None are on, so the account’s trade management looks after its trades."
        })
        .upcast()];
        for (i, x) in st::exits().into_iter().enumerate() {
            let on = st::exit_on(s, &x);
            let t = Toggle::new(x.label, x.line, on);
            let me = self.clone();
            t.changed(move |on| me.edit(true, |s| st::set_exit(s, &st::exits()[i], on)));
            let c = stack(8, &[&listed(&[&t.row])]);
            if on {
                let now = st::exit_part(&mut s.clone(), &x).clone();
                c.append(&self.asks(
                    &now,
                    &x.fields,
                    &at(move |s| st::exit_part(s, &st::exits()[i])),
                    x.key,
                ));
            }
            out.push(c.upcast());
        }
        out
    }

    fn hours_and_risk(self: &Rc<Self>, s: &Value) -> Vec<gtk::Widget> {
        let mut s = s.clone();
        let session = st::session_mut(&mut s).clone();
        let hours = card(&[&heading("Hours")]);
        if session["uk_hours"].is_null() {
            let one = |label: &'static str, key: &'static str| {
                let (b, e) = field(label, &st::clock(int(&session, key)), "08:30", 8);
                let me = self.clone();
                e.connect_changed(move |e| match st::minute(&e.text()) {
                    Some(m) => {
                        me.wrong.borrow_mut().remove(key);
                        me.edit(false, |s| st::session_mut(s)[key] = json!(m));
                    }
                    None => {
                        me.wrong
                            .borrow_mut()
                            .insert(key.into(), format!("{label}: write it as 08:30."));
                        me.changed(false);
                    }
                });
                b
            };
            hours.append(&wrapped(&[
                &one("From, broker time", "start_minute"),
                &one("To, broker time", "end_minute"),
            ]));
            hours.append(&quiet("The same time in both means all day."));
        } else {
            let me = self.clone();
            hours.append(&text("It trades only the UK hours that a test picked out."));
            hours.append(&wrapped(&[&button(
                "Use a start and an end instead",
                move || {
                    me.edit(true, |s| {
                        if let Some(o) = st::session_mut(s).as_object_mut() {
                            o.shift_remove("uk_hours");
                        }
                    });
                },
            )]));
        }
        let days: Vec<(String, &str)> = st::DAYS
            .iter()
            .enumerate()
            .map(|(i, d)| (i.to_string(), *d))
            .collect();
        let on: Vec<String> = st::days_of(&s)
            .iter()
            .enumerate()
            .filter(|d| *d.1)
            .map(|d| d.0.to_string())
            .collect();
        let me = self.clone();
        hours.append(&ticks("Days", &days, &on, move |on| {
            me.edit(false, |s| {
                st::session_mut(s)["days"] = json!((0..7)
                    .map(|i| on.contains(&i.to_string()))
                    .collect::<Vec<_>>())
            });
        }));
        let whole = at(|s| s);
        let risk = card(&[
            &heading("Risk"),
            &self.asks(&s, &st::risk(), &whole, "risk"),
        ]);
        let used = st::guards_on(&s);
        let (me, now) = (self.clone(), s.clone());
        let guards = fold(
            &format!(
                "When to stay out{}",
                if used > 0 {
                    format!(", {used} on")
                } else {
                    String::new()
                }
            ),
            move || {
                stack(
                    10,
                    &[
                        &quiet("0 is off."),
                        &me.asks(&now, &st::guards(), &at(|s| s), "guard"),
                    ],
                )
                .upcast()
            },
        );
        vec![hours.upcast(), risk.upcast(), guards.upcast()]
    }

    fn finish(self: &Rc<Self>, s: &Value) -> Vec<gtk::Widget> {
        let about = card(&[&heading(&name(s))]);
        st::summary(s)
            .iter()
            .for_each(|l| about.append(&text(&format!("• {l}"))));

        let place = column(10);
        let (balance_box, balance) = field(
            "Start balance",
            &plain(self.d.on().map_or(10_000.0, |o| start_balance(&o))),
            "",
            14,
        );
        let compounding =
            gtk::CheckButton::with_label("Each trade risks a share of the balance at the time");
        let money_of = {
            let (b, c) = (balance.clone(), compounding.clone());
            Rc::new(move || {
                typed(&b.text())
                    .filter(|v| *v > 0.0 && *v <= 1e9)
                    .map(|v| (v, c.is_active()))
                    .ok_or_else(|| "Start balance: a number above 0.".to_string())
            })
        };
        let test = {
            let (me, p, m) = (self.clone(), place.downgrade(), money_of.clone());
            primary("Test on recent candles", move || {
                let Some(p) = p.upgrade() else { return };
                let ((on, s), (start, grow)) = match me.ready().and_then(|r| Ok((r, m()?))) {
                    Ok(v) => v,
                    Err(e) => return me.say(&e),
                };
                let (d, o, x) = (app_desk(), on.clone(), s.clone());
                into_place(
                    &p,
                    WAIT,
                    move || {
                        checked(&d.0, &o, &x)?;
                        test_run(&d.0, &o, &x, start, grow)
                    },
                    move |r| {
                        test_view(
                            &r,
                            Some(Box::new(move |h| {
                                open(&on, st::hours_copy(&s, &h, &uuid()), true)
                            })),
                        )
                        .upcast()
                    },
                );
            })
        };
        let range = {
            let (me, p, m) = (self.clone(), place.downgrade(), money_of);
            button("Try a range of settings", move || {
                let Some(p) = p.upgrade() else { return };
                let (on, s) = match me.ready() {
                    Ok(v) => v,
                    Err(e) => return me.say(&e),
                };
                let (d, o, x, m) = (app_desk(), on.clone(), s.clone(), m.clone());
                into_place(
                    &p,
                    "Reading what can be varied…",
                    move || {
                        checked(&d.0, &o, &x)?;
                        let v = d.0.core(
                            &o,
                            "POST",
                            "/strategies/sweep/choices",
                            Some(&json!({ "strategy": x, "symbol": first_market(&x) })),
                        )?;
                        let all: Vec<Value> = rows(&v)
                            .into_iter()
                            .filter(|c| !list(c, "values").is_empty())
                            .cloned()
                            .collect();
                        if all.len() < 2 {
                            Err("This strategy has nothing to vary.".to_string())
                        } else {
                            Ok(all)
                        }
                    },
                    move |all| sweep(&on, &s, all, m).upcast(),
                );
            })
        };
        let testing = card(&[
            &heading("Test it"),
            &quiet("Replays it on the last 1,500 candles, as it stands here. Nothing is placed."),
            &wrapped(&[&balance_box, &compounding]),
            &wrapped(&[&test, &range]),
        ]);

        let now = mode(s);
        let modes: Vec<(&str, &str)> = MODES.iter().map(|m| (m.0, m.1)).collect();
        let me = self.clone();
        let how = chips(&modes, now, move |m| me.edit(true, |s| st::set_mode(s, m)));
        let me = self.clone();
        let save = primary(
            if self.d.fresh {
                "Add the strategy"
            } else {
                "Save the changes"
            },
            move || me.save(),
        );
        let run = card(&[
            &heading("When the setup appears"),
            &how,
            &quiet(MODES.iter().find(|m| m.0 == now).map_or("", |m| m.2)),
            &wrapped(&[&save]),
        ]);
        vec![
            about.upcast(),
            testing.upcast(),
            place.upcast(),
            run.upcast(),
        ]
    }

    fn save(self: &Rc<Self>) {
        let (on, s) = match self.ready() {
            Ok(v) => v,
            Err(e) => return self.say(&e),
        };
        let (me, on2, s2) = (self.clone(), on.clone(), s.clone());
        sure(&on, &s, mode(&s), move || {
            if me.busy.replace(true) {
                return;
            }
            let (d, o, s, me) = (app_desk(), on2.clone(), s2.clone(), me.clone());
            run(
                job(move || {
                    checked(&d.0, &o, &s)?;
                    d.0.change_settings(&o, |x| st::put(x, &s))?;
                    Ok(format!("✓ {} is saved on {}.", name(&s), o.account.name))
                }),
                move |ok| {
                    me.busy.set(false);
                    if ok {
                        DRAFT.with(|d| d.replace(None));
                        TAB.with(|t| t.replace("mine".into()));
                        app().go("/strategies");
                    }
                },
            );
        });
    }
}

/// Rows of a form in the frame they are made for.
fn listed(all: &[&dyn AsRef<gtk::Widget>]) -> gtk::ListBox {
    let l = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    all.iter().for_each(|w| l.append(w.as_ref()));
    l
}

/// Whether the engine would run it, and why not.
fn checked(d: &Desk, on: &Trading, s: &Value) -> Result<(), String> {
    let r = d
        .core(on, "POST", "/strategies/check", Some(s))
        .map_err(|e| format!("It could not be checked. {e}"))?;
    if flag(&r, "ok") {
        return Ok(());
    }
    let why = json_text(&r, "problem");
    Err(if why.is_empty() {
        "The engine would not run this.".into()
    } else {
        why
    })
}

type Money = Rc<dyn Fn() -> Result<(f64, bool), String>>;

fn sweep(on: &Trading, s: &Value, all: Vec<Value>, money_of: Money) -> gtk::Box {
    let names: Vec<(String, String)> = all
        .iter()
        .map(|c| (json_text(c, "key"), json_text(c, "label")))
        .collect();
    let (x, y) = (
        Rc::new(RefCell::new(names[0].0.clone())),
        Rc::new(RefCell::new(names[1].0.clone())),
    );
    let place = column(8);
    let (a, b, p) = (x.clone(), y.clone(), place.downgrade());
    let (on, s) = (on.clone(), s.clone());
    let across = pick("Across", &names, &names[0].0, move |k| {
        a.replace(k.into());
    });
    let down = pick("Down", &names, &names[1].0, move |k| {
        b.replace(k.into());
    });
    let go = button("Try them", move || {
        let Some(p) = p.upgrade() else { return };
        if *x.borrow() == *y.borrow() {
            return problem("Choose two different settings.");
        }
        let (start, grow) = match money_of() {
            Ok(m) => m,
            Err(e) => return problem(&e),
        };
        let axis = |key: &str| {
            let v: Vec<Value> = all
                .iter()
                .find(|c| json_text(c, "key") == key)
                .map(|c| list(c, "values").into_iter().take(6).cloned().collect())
                .unwrap_or_default();
            json!({ "key": key, "values": v })
        };
        let body = json!({ "strategy": s, "symbol": first_market(&s), "bars": 1500, "start_balance": start, "compounding": grow, "x": axis(&x.borrow()), "y": axis(&y.borrow()) });
        let (d, o) = (app_desk(), on.clone());
        into_place(
            &p,
            WAIT,
            move || d.0.core(&o, "POST", "/strategies/sweep", Some(&body)),
            |r| grid(&r).upcast(),
        );
    });
    card(&[
        &heading("Try a range of settings"),
        &quiet("Replays it on the same candles for each pair of values."),
        &wrapped(&[&across, &down]),
        &wrapped(&[&go]),
        &place,
    ])
}
