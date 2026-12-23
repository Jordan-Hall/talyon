//! Whether the platform works: services, speed, members' connections, and the
//! anonymous totals. Names stay hidden until they are asked for.

use gtk::prelude::*;
use gtk4 as gtk;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use super::accounts::app_desk;
use super::app::app;
use super::kit::*;
use super::settings::{copy, open_link};
use crate::core::json::{capital, flag, int, list, num, seg, text as json_text};
use crate::core::markets::now_ms;
use crate::core::money::{format as money, grouped, plain};
use crate::core::staff;

struct View {
    hours: Cell<i64>,
    days: Cell<i64>,
    hide: Cell<bool>,
    source: RefCell<String>,
    find: Arc<Mutex<String>>,
}

fn may(power: &str) -> bool {
    app().desk.may().contains(power)
}

/// Looked at again every 15 seconds for as long as it is shown.
fn kept<T: Send + 'static>(
    what: &str,
    load: impl Fn() -> Result<T, String> + Send + Sync + 'static,
    show: impl Fn(T) -> gtk::Widget + 'static,
) -> (gtk::Widget, Rc<RefCell<Option<Reload>>>) {
    let held: Rc<RefCell<Option<Reload>>> = Rc::default();
    let h = held.clone();
    let w = loaded(what, load, move |v, again| {
        h.replace(Some(again.clone()));
        show(v)
    });
    let h = held.clone();
    every(15, &w, move || {
        let again = h.borrow().clone();
        if let Some(again) = again {
            again();
        }
    });
    (w, held)
}

pub fn page() -> gtk::Widget {
    let body = signed_in("Sign in with a staff account to see this.", || {
        let v = Rc::new(View {
            hours: Cell::new(24),
            days: Cell::new(30),
            hide: Cell::new(true),
            source: RefCell::new("trade".into()),
            find: Arc::default(),
        });
        live(
            || format!("{:?}", app().desk.may()),
            move || {
                let v = v.clone();
                redrawn(move |a| show(&v, a)).upcast()
            },
        )
        .upcast()
    });
    super::kit::page(&[
        &quiet("Service health, speed and connections. Looked at again every 15 seconds."),
        &body,
    ])
}

fn show(v: &Rc<View>, a: &Again) -> gtk::Widget {
    if !["channels.manage", "tenants.manage", "audit.view_all"]
        .iter()
        .any(|p| may(p))
    {
        return text("Your role cannot see this.").upcast();
    }
    let hub = crate::service::brand::hub_url(&app().desk.brand);
    let (x, g, hours) = (v.clone(), a.clone(), v.hours.get());
    let b = stack(
        14,
        &[&chips(
            &[
                ("1", "1 hour"),
                ("6", "6 hours"),
                ("24", "24 hours"),
                ("168", "7 days"),
            ],
            &hours.to_string(),
            move |h| {
                x.hours.set(h.parse().unwrap_or(24));
                g.draw();
            },
        )],
    );
    let (x, g, traces) = (v.clone(), a.clone(), format!("{hub}/telemetry/"));
    b.append(&wrapped(&[
        &button(
            if v.hide.get() {
                "Show names and numbers"
            } else {
                "Hide names and numbers"
            },
            move || {
                x.hide.set(!x.hide.get());
                g.draw();
            },
        ),
        &named(
            button("Open traces", move || open_link(&traces)),
            "Open traces in your browser",
        ),
    ]));
    if may("channels.manage") {
        let (d, users) = (app_desk(), may("users.view"));
        b.append(
            &kept(
                "the services",
                move || {
                    let s = d.0.ask_hub("GET", "/v1/platform/status", None)?;
                    Ok((
                        s,
                        if users {
                            d.0.ask_hub("GET", "/v1/admin/telemetry/status", None).ok()
                        } else {
                            None
                        },
                    ))
                },
                |(s, sent): (Value, Option<Value>)| services(&s, sent.as_ref()),
            )
            .0,
        );
        let d = app_desk();
        b.append(&kept("the speed", move || d.0.ask_hub("GET", &format!("/v1/platform/speed?hours={hours}"), None), |s| {
            let c = card(&[&heading("Speed")]);
            let all = list(&s, "summaries");
            if all.is_empty() {
                c.append(&text("Nothing was measured in this time."));
            }
            for s in all {
                c.append(&two(
                    &format!("{}, {}", capital(&json_text(s, "kind").replace('_', " ")), json_text(s, "who")),
                    &format!("{} times. Half within {:.0} ms, 95% within {:.0} ms, longest {:.0} ms.", int(s, "count"), num(s, "p50_ms"), num(s, "p95_ms"), num(s, "max_ms")),
                ));
            }
            c.upcast()
        }).0);
    }
    let asked = [
        (
            "Brands",
            "tenants.manage",
            "/v1/platform/tenants",
            "tenants",
        ),
        (
            "Channels",
            "channels.manage",
            "/v1/platform/channels",
            "channels",
        ),
        ("Users", "users.view", "/v1/admin/users?q=", "users"),
        (
            "MT5 accounts",
            "accounts.view",
            "/v1/admin/accounts",
            "accounts",
        ),
    ];
    let asked: Vec<_> = asked.into_iter().filter(|(_, p, ..)| may(p)).collect();
    if !asked.is_empty() {
        let d = app_desk();
        b.append(
            &kept(
                "the totals",
                move || {
                    Ok(asked
                        .iter()
                        .map(|(name, _, path, key)| {
                            (
                                *name,
                                d.0.ask_hub("GET", path, None)
                                    .map_or("Not known".into(), |v| {
                                        list(&v, key).len().to_string()
                                    }),
                            )
                        })
                        .collect::<Vec<_>>())
                },
                |all| card(&[&heading("How many"), &figures(&all)]).upcast(),
            )
            .0,
        );
    }
    if !may("audit.view_all") {
        return b.upcast();
    }
    let was = v.find.lock().map(|f| f.clone()).unwrap_or_default();
    let (find_box, find) = field(
        "Search connections",
        &was,
        "Name, brand, number or error",
        30,
    );
    let (d, typed, hide, base) = (app_desk(), v.find.clone(), v.hide.get(), hub);
    let (lines, again) = kept(
        "the connections",
        move || {
            let q = typed
                .lock()
                .map(|t| t.trim().to_string())
                .unwrap_or_default();
            d.0.ask_hub(
                "GET",
                &format!(
                    "/v1/platform/diagnostics?hours={hours}&limit=80&anonymize={hide}{}",
                    if q.is_empty() {
                        String::new()
                    } else {
                        format!("&q={}", seg(&q))
                    }
                ),
                None,
            )
        },
        move |v| connections(&v, hide, &base),
    );
    let (t, e) = (v.find.clone(), find.clone());
    let look = Rc::new(move || {
        if let Ok(mut t) = t.lock() {
            *t = e.text().to_string();
        }
        let again = again.borrow().clone();
        if let Some(again) = again {
            again();
        }
    });
    let l = look.clone();
    find.connect_activate(move |_| l());
    let go = named(button("Search", move || look()), "Search connections");
    go.set_valign(gtk::Align::End);
    b.append(&wrapped(&[&find_box, &go]));
    b.append(&lines);
    let (days, source) = (v.days.get(), v.source.borrow().clone());
    let (x, g) = (v.clone(), a.clone());
    b.append(&chips(
        &[
            ("7", "7 days"),
            ("30", "30 days"),
            ("90", "90 days"),
            ("0", "All time"),
        ],
        &days.to_string(),
        move |d| {
            x.days.set(d.parse().unwrap_or(30));
            g.draw();
        },
    ));
    let (x, g) = (v.clone(), a.clone());
    b.append(&chips(
        &[("trade", "Broker trades"), ("all", "All journal")],
        &source,
        move |s| {
            x.source.replace(s.into());
            g.draw();
        },
    ));
    let d = app_desk();
    b.append(
        &kept(
            "the anonymous results",
            move || {
                d.0.ask_hub(
                    "GET",
                    &format!("/v1/platform/performance?days={days}&source={source}"),
                    None,
                )
            },
            move |v| results(&v, days),
        )
        .0,
    );
    b.upcast()
}

fn services(s: &Value, sent: Option<&Value>) -> gtk::Widget {
    let c = card(&[&heading("Services"), &strong(&staff::health(s, sent))]);
    for s in list(s, "services") {
        let (up, down) = (flag(s, "up"), int(s, "down_since_ms"));
        let since = if !up && down > 0 {
            format!(" Down since {}.", when(down / 1000))
        } else {
            String::new()
        };
        let about = format!(
            "{} Seen {}.{since}",
            json_text(s, "detail"),
            staff::ago(int(s, "seen_ms"), now_ms())
        );
        c.append(&row(
            &two(staff::service(&json_text(s, "service")), about.trim()),
            &[&strong(if up { "✓ Working" } else { "✕ Not working" })],
        ));
    }
    if let Some(r) = sent {
        c.append(&figures(&[
            ("Trace spans sent", grouped(num(r, "sent_spans"), 0)),
            ("Batches failed", plain(num(r, "failed_batches"))),
        ]));
        let e = json_text(r, "last_error");
        if !e.is_empty() {
            c.append(&quiet(&format!("▲ {e}")));
        }
    }
    c.upcast()
}

fn connections(v: &Value, hide: bool, hub: &str) -> gtk::Widget {
    let or = |v: &Value, k: &str| Some(json_text(v, k)).filter(|t| !t.is_empty());
    let who = |v: &Value| {
        or(v, "user_name")
            .or_else(|| or(v, "user_email"))
            .unwrap_or_else(|| format!("User {}", int(v, "user_id")))
    };
    let n = |k: &str| plain(num(&v["summary"], k));
    let c = card(&[
        &heading("MT5 connections"),
        &figures(&[
            ("Login errors", n("mt5_login_errors")),
            ("Lines dropped", n("broker_disconnects")),
            ("Sign-ins ended", n("revoked_sessions")),
            ("Orders refused", n("order_refusals")),
            ("Trading now", n("active_leases")),
        ]),
    ]);
    for a in list(v, "accounts") {
        let errors = int(a, "login_errors_window");
        let state = if json_text(a, "session_state") == "revoked" {
            "✕ Sign-in ended".into()
        } else if errors > 0 {
            format!(
                "✕ {errors} login {}",
                if errors == 1 { "error" } else { "errors" }
            )
        } else if flag(a, "lease_live") {
            "✓ Trading now".into()
        } else {
            or(a, "session_state").map_or("—".into(), |s| capital(&s))
        };
        let login = if hide {
            or(a, "login_masked").unwrap_or_else(|| "••••".into())
        } else {
            int(a, "login").to_string()
        };
        let mut about = json_text(a, "diagnosis");
        for more in [
            or(a, "last_device"),
            or(a, "app_version").map(|v| format!("version {v}")),
            Some(int(a, "drops_window"))
                .filter(|d| *d > 0)
                .map(|d| format!("dropped {d} times")),
        ]
        .into_iter()
        .flatten()
        {
            about += &format!(" {}.", capital(&more));
        }
        c.append(&row(
            &two(
                &format!(
                    "{} ({}), {login}, {}",
                    who(a),
                    json_text(a, "tenant_id"),
                    json_text(a, "server")
                ),
                about.trim(),
            ),
            &[&strong(&state)],
        ));
    }
    let (all, hub): (Vec<Value>, String) = (
        list(v, "incidents").into_iter().cloned().collect(),
        hub.to_string(),
    );
    let rows: Vec<(String, String, String)> = all
        .iter()
        .take(50)
        .map(|i| {
            let device = or(i, "device_model")
                .map(|d| format!(" {d}."))
                .unwrap_or_default();
            (
                format!(
                    "{}, {} ({})",
                    staff::cause(&json_text(i, "category")),
                    who(i),
                    json_text(i, "tenant_id")
                ),
                format!(
                    "{}. {}{device}",
                    capital(&staff::ago(int(i, "at_ms"), now_ms())),
                    json_text(i, "message")
                ),
                json_text(i, "trace_id"),
            )
        })
        .collect();
    c.append(&fold(
        &format!("What went wrong ({})", all.len()),
        move || {
            let b = column(8);
            if rows.is_empty() {
                b.append(&text("Nothing in this time."));
            }
            for (title, about, trace) in &rows {
                let left = two(title, about);
                if trace.is_empty() {
                    b.append(&left);
                } else {
                    let to = format!("{hub}/telemetry/trace/{}", seg(trace));
                    b.append(&row(
                        &left,
                        &[&named(
                            button("Trace", move || open_link(&to)),
                            "Open its trace in your browser",
                        )],
                    ));
                }
            }
            b.upcast()
        },
    ));
    c.upcast()
}

fn results(v: &Value, days: i64) -> gtk::Widget {
    let (s, p) = (&v["summary"], &v["privacy"]);
    let usd = |k: &str, sign: f64| money(num(s, k) * sign, "USD", true);
    let (won, lost, net) = (
        usd("total_won_usd", 1.0),
        usd("total_lost_usd", -1.0),
        usd("net_pnl_usd", 1.0),
    );
    let small = usd("equal_weight_0_10_lot_net_usd", 1.0);
    let said = format!(
        "{} anonymous results ({}): {} closed trades over {:.2} lots, {:.1}% won, profit factor {:.2}. Won {won}, lost {lost}, net {net} in US dollars. At an equal 0.10 lots each: {small}. From members who share anonymously; they can stop at any time. Past results do not promise future ones.",
        app().desk.brand.name,
        if days == 0 { "all time".into() } else { format!("last {days} days") },
        grouped(num(s, "trades"), 0),
        num(s, "total_lots"),
        num(s, "win_rate_pct"),
        num(s, "profit_factor"),
    );
    let r = num(s, "avg_r");
    let c = card(&[
        &heading("Anonymous results"),
        &quiet(&format!(
            "{} traders counted. {} share, {} do not.",
            int(p, "contributing_traders"),
            int(p, "opted_in_users"),
            int(p, "opted_out_users")
        )),
        &figures(&[
            ("Won", won),
            ("Lost", lost),
            ("Net", net),
            ("Trades won", format!("{:.1}%", num(s, "win_rate_pct"))),
            ("Profit factor", format!("{:.2}", num(s, "profit_factor"))),
            (
                "Lots",
                format!(
                    "{:.2}, {:.2} each",
                    num(s, "total_lots"),
                    num(s, "avg_lot_size")
                ),
            ),
            ("At 0.10 lots each", small),
            (
                "At 1.00 lot each",
                usd("equal_weight_1_00_lot_net_usd", 1.0),
            ),
            (
                "Average R",
                if num(s, "r_tracked_trades") > 0.0 {
                    format!("{}{:.2}R", if r < 0.0 { "−" } else { "+" }, r.abs())
                } else {
                    "—".into()
                },
            ),
        ]),
    ]);
    for (title, key, name, value) in [
        ("By account currency", "by_currency", "currency", "net_pnl"),
        ("By market", "by_symbol", "symbol", "net_pnl_usd"),
    ] {
        let rows: Vec<(String, String)> = list(v, key)
            .iter()
            .take(if key == "by_symbol" { 10 } else { 100 })
            .map(|r| {
                let currency = if key == "by_symbol" {
                    "USD".into()
                } else {
                    json_text(r, "currency")
                };
                (
                    format!(
                        "{}: {} trades, {:.1}% won",
                        json_text(r, name),
                        int(r, "trades"),
                        num(r, "win_rate_pct")
                    ),
                    format!(
                        "{} over {:.2} lots",
                        money(num(r, value), &currency, true),
                        num(r, "total_lots")
                    ),
                )
            })
            .collect();
        if !rows.is_empty() {
            c.append(&fold(title, move || {
                let b = column(6);
                rows.iter()
                    .for_each(|(l, r)| b.append(&row(&text(l), &[&strong(r)])));
                b.upcast()
            }));
        }
    }
    c.append(&wrapped(&[&button("Copy a summary", move || copy(&said))]));
    let note = json_text(p, "fx_rates_note");
    if !note.is_empty() {
        c.append(&quiet(&note));
    }
    c.upcast()
}
