//! The member's journal: what it adds up to, each trade to write up, how they
//! felt, notes, starting balances, and who may read it.

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4 as gtk;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::app;
use super::kit::*;
use super::replay;
use crate::core::history::day_number;
use crate::core::journal::{
    figure as typed_figure, rate, result as result_words, side, tags, RESULTS,
};
use crate::core::json::{flag, int, list, num, num_opt, seg, text as json_text, words};
use crate::core::markets::{friendly, now_ms, plain as plain_symbol};
use crate::core::money::{self, plain, typed};
use crate::core::replay::Review;

const TABS: [(&str, &str); 5] = [
    ("dashboard", "Dashboard"),
    ("trades", "Trades"),
    ("mindset", "Mindset"),
    ("notes", "Notes"),
    ("sharing", "Balances and sharing"),
];

#[derive(Default)]
struct S {
    tab: RefCell<String>,
    account: RefCell<String>,
    accounts: RefCell<Vec<String>>,
    setup: RefCell<String>,
    tag: RefCell<String>,
    source: RefCell<String>,
    /// Whose shared journal is open.
    theirs: RefCell<String>,
}

fn hub_job(method: &'static str, path: String, body: Option<Value>, done: String) -> Job {
    let d = app_desk();
    job(move || d.0.ask_hub(method, &path, body.as_ref()).map(|_| done))
}

fn tz() -> i64 {
    let now = now_ms() / 1000;
    (local(now) - now) / 60
}

fn market(symbol: &str) -> String {
    friendly(&plain_symbol(symbol))
}

fn mood(v: Option<f64>) -> String {
    v.map_or("—".into(), |v| format!("{v:.0} of 5"))
}

fn person(p: &Value) -> String {
    Some(json_text(p, "name"))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| format!("Member {}", int(p, "id")))
}

pub fn page() -> gtk::Widget {
    let s: Rc<S> = Rc::default();
    s.tab.replace("dashboard".into());
    let body = signed_in(
        "Your journal is kept with your account, on every device.",
        move || {
            let s2 = s.clone();
            let place = redrawn(move |again| tab(&s2, again));
            // Without the list there is simply no account to filter by.
            let (d, s, p) = (app_desk(), s.clone(), place.downgrade());
            work(
                move || d.0.ask_hub("GET", "/v1/me/journal/accounts", None),
                move |r| {
                    let Ok(v) = r else { return };
                    s.accounts.replace(
                        list(&v, "accounts")
                            .into_iter()
                            .map(|a| json_text(a, "account"))
                            .collect(),
                    );
                    if let Some(p) = p.upgrade().filter(|_| !s.accounts.borrow().is_empty()) {
                        let s = s.clone();
                        clear(&p);
                        p.append(&redrawn(move |again| tab(&s, again)));
                    }
                },
            );
            let top = wrapped(&[
                &primary("Log a trade", || app().go("/journal/new")),
                &go_button("Closed trades on this account", "/history/account"),
            ]);
            stack(14, &[&top, &place]).upcast()
        },
    );
    super::kit::page(&[
        &quiet(
            "Your trades, how they went and what you thought. Only you see it unless you share it.",
        ),
        &body,
    ])
}

fn tab(s: &Rc<S>, again: &Again) -> gtk::Widget {
    let all = column(14);
    let now = s.tab.borrow().clone();
    let theirs = s.theirs.borrow().clone();
    if !theirs.is_empty() {
        let (s, a) = (s.clone(), again.clone());
        all.append(&wrapped(&[&button(
            "← Back to your journal",
            move || {
                s.theirs.borrow_mut().clear();
                a.draw();
            },
        )]));
        all.append(&shared(theirs));
        return all.upcast();
    }
    let (s2, a) = (s.clone(), again.clone());
    all.append(&chips(&TABS, &now, move |t| {
        s2.tab.replace(t.into());
        a.draw();
    }));
    if !s.accounts.borrow().is_empty() && now != "sharing" {
        let mut from: Vec<(String, String)> = s
            .accounts
            .borrow()
            .iter()
            .map(|a| (a.clone(), a.clone()))
            .collect();
        from.insert(0, (String::new(), "All accounts".into()));
        let (s2, a) = (s.clone(), again.clone());
        let p = pick("Account", &from, &s.account.borrow(), move |v| {
            s2.account.replace(v.into());
            a.draw();
        });
        p.set_halign(gtk::Align::Start);
        all.append(&p);
    }
    let account = if s.account.borrow().is_empty() {
        String::new()
    } else {
        format!("&account={}", seg(&s.account.borrow()))
    };
    match now.as_str() {
        "trades" => {
            let ((a, setup), (b, tag)) = (field("Setup", &s.setup.borrow(), "Any", 14), field("Tag", &s.tag.borrow(), "Any", 14));
            let from = Rc::new(RefCell::new(s.source.borrow().clone()));
            let f = from.clone();
            let c = pick("From", &[("", "Everywhere"), ("trade", "Your accounts"), ("manual", "Logged by hand")], &s.source.borrow(), move |v| {
                f.replace(v.into());
            });
            let (s2, again) = (s.clone(), again.clone());
            let go = button("Show these", move || {
                s2.setup.replace(setup.text().trim().into());
                s2.tag.replace(tag.text().trim().into());
                s2.source.replace(from.borrow().clone());
                again.draw();
            });
            go.set_valign(gtk::Align::End);
            all.append(&wrapped(&[&a, &b, &c, &go]));
            let part = |k: &str, v: &str| if v.is_empty() { String::new() } else { format!("&{k}={}", seg(v)) };
            all.append(&entries([account, part("setup", &s.setup.borrow()), part("tag", &s.tag.borrow()), part("source", &s.source.borrow())].concat(), |_| Some(String::new()), "No trades match."));
        }
        "mindset" => all.append(&entries(
            account,
            |e| {
                let (before, after, felt) = (num_opt(e, "mindset_before"), num_opt(e, "mindset_after"), words(e, "emotions"));
                (before.is_some() || after.is_some() || !felt.is_empty()).then(|| format!("Before {}, after {}. {}", mood(before), mood(after), felt.join(", ")).trim_end().into())
            },
            "No check-ins yet. Open a trade and rate how you felt before and after it.",
        )),
        "notes" => all.append(&entries(account, |e| Some(json_text(e, "notes").trim().to_string()).filter(|n| !n.is_empty()), "No notes yet. Open a trade and write what you saw, what you did and what you would change.")),
        "sharing" => {
            all.append(&balances());
            all.append(&sharing(s, again));
        }
        _ => {
            let path = format!("/v1/me/journal/summary?tz={}{account}", tz());
            let d = app_desk();
            all.append(&loaded("your journal", move || d.0.ask_hub("GET", &path, None), |v, _| sums(&v["summary"])));
        }
    }
    all.upcast()
}

/// What a journal adds up to.
fn sums(s: &Value) -> gtk::Widget {
    if !s.is_object() {
        return quiet("The journal had no figures in it.").upcast();
    }
    if int(s, "trades") == 0 && int(s, "open") == 0 {
        return card(&[&text("No closed trades yet. Your phone adds the ones it sees, and you can log a trade here. What closed on the account in use is under Closed trades.")]).upcast();
    }
    let all = words(s, "currencies");
    let currency = if all.len() == 1 {
        all[0].clone()
    } else {
        String::new()
    };
    let cash = |k: &str| num_opt(s, k).map_or("—".into(), |v| money::words(v, &currency));
    let c = card(&[&figures(&[
        ("Net", cash("net")),
        ("Win rate", rate(num_opt(s, "win_rate"))),
        (
            "Won, lost, breakeven",
            format!(
                "{}, {}, {}",
                int(s, "wins"),
                int(s, "losses"),
                int(s, "breakeven")
            ),
        ),
        (
            "Won for each 1 lost",
            num_opt(s, "profit_factor").map_or("—".into(), |f| format!("{f:.2}")),
        ),
        ("Average win", cash("average_win")),
        ("Average loss", cash("average_loss")),
        (
            "Average result against risk",
            num_opt(s, "average_r").map_or("—".into(), |v| {
                format!(
                    "{}{:.2} R",
                    if v > 0.004 {
                        "+"
                    } else if v < -0.004 {
                        "−"
                    } else {
                        ""
                    },
                    v.abs()
                )
            }),
        ),
        ("Best", cash("best")),
        ("Worst", cash("worst")),
        (
            "Balance",
            num_opt(s, "balance").map_or("Set a starting balance".into(), |b| {
                money::format(b, &currency, false)
            }),
        ),
    ])]);
    if int(s, "open") > 0 {
        c.append(&quiet(&format!(
            "{} still open: they count once they close.",
            int(s, "open")
        )));
    }
    if int(s, "r_trades") > 0 {
        c.append(&quiet(&format!("The result against risk is over {} trades that had a stop. 1 R is what the stop would have lost.", int(s, "r_trades"))));
    }
    let out = stack(14, &[&c]);
    let mut points: Vec<f64> = list(s, "equity")
        .into_iter()
        .map(|e| num(e, "balance"))
        .collect();
    if let Some(start) = num_opt(s, "starting_balance") {
        points.insert(0, start);
    }
    if points.len() > 1 {
        let (low, high) = points
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        let f = |v: f64| money::format(v, &currency, false);
        let said = format!(
            "From {} to {}. Lowest {}, highest {}.",
            f(points[0]),
            f(points[points.len() - 1]),
            f(low),
            f(high)
        );
        out.append(&card(&[
            &heading("Balance after each closed trade"),
            &curve(points, &said),
            &quiet(&said),
        ]));
    }
    let by = columns(&[]);
    for (title, key, name) in [
        ("By setup", "by_setup", "setup"),
        ("By tag", "by_tag", "tag"),
        ("By day", "by_day", "day"),
    ] {
        let rows = list(s, key);
        if rows.is_empty() {
            continue;
        }
        let c = card(&[&heading(title)]);
        for r in rows.into_iter().take(40) {
            let n = int(r, "trades");
            let what = Some(json_text(r, name))
                .filter(|n| !n.is_empty())
                .unwrap_or("None".into());
            c.append(&row(
                &two(
                    &what,
                    &format!(
                        "{n} {}, {} won",
                        if n == 1 { "trade" } else { "trades" },
                        rate(num_opt(r, "win_rate"))
                    ),
                ),
                &[&result(num(r, "net"), &currency)],
            ));
        }
        by.append(&c);
    }
    out.append(&by);
    out.upcast()
}

/// One line through some values, in the colour of the text.
pub fn curve(values: Vec<f64>, said: &str) -> gtk::DrawingArea {
    let a = gtk::DrawingArea::builder()
        .height_request(150)
        .hexpand(true)
        .accessible_role(gtk::AccessibleRole::Img)
        .build();
    a.update_property(&[gtk::accessible::Property::Label(said)]);
    a.set_draw_func(move |a, cr, w, h| {
        let (low, high) = values
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        let (span, c) = ((high - low).max(1e-9), a.color());
        cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), 1.0);
        cr.set_line_width(2.0);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        for (i, v) in values.iter().enumerate() {
            let x = 2.0 + (f64::from(w) - 4.0) * i as f64 / (values.len().max(2) - 1) as f64;
            cr.line_to(x, 4.0 + (f64::from(h) - 8.0) * (1.0 - (v - low) / span));
        }
        let _ = cr.stroke();
    });
    a
}

/// A picture kept by the hub, fetched with the member's sign-in.
pub fn picture(path: &str, name: &str, wide: i32) -> gtk::Box {
    let host = stack(0, &[&quiet("Loading the picture…")]);
    let (d, path, name, w) = (
        app_desk(),
        path.to_string(),
        name.to_string(),
        host.downgrade(),
    );
    work(
        move || d.0.picture(&path),
        move |r| {
            let Some(host) = w.upgrade() else { return };
            clear(&host);
            match r.and_then(|b| {
                gdk::Texture::from_bytes(&glib::Bytes::from_owned(b))
                    .map_err(|_| "It is not a picture this computer can show.".into())
            }) {
                Ok(t) => {
                    let p = gtk::Picture::for_paintable(&t);
                    p.set_alternative_text(Some(&name));
                    p.set_size_request(wide, wide * t.height() / t.width().max(1));
                    p.set_halign(gtk::Align::Start);
                    host.append(&p);
                }
                Err(e) => host.append(&quiet(&format!("▲ The picture did not load. {e}"))),
            }
        },
    );
    host
}

fn title_of(e: &Value) -> String {
    format!(
        "{} {}",
        side(&json_text(e, "side")),
        market(&json_text(e, "symbol"))
    )
}

/// One entry, with some words under it.
fn entry_card(e: &Value, said: &str, opens: bool) -> gtk::Box {
    let (opened, closed) = (int(e, "opened_ms") / 1000, int(e, "closed_ms") / 1000);
    let about: Vec<String> = [
        result_words(&json_text(e, "result")).to_string(),
        json_text(e, "setup"),
        words(e, "tags").join(", "),
        if closed > 0 {
            format!("closed {}", when(closed))
        } else {
            format!("opened {}", when(opened))
        },
        if json_text(e, "source") == "manual" {
            "logged by hand".into()
        } else {
            "from your account".into()
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect();
    let name = title_of(e);
    let net = num_opt(e, "profit").map_or_else(|| strong("—"), |p| result(p, ""));
    let head = row(&two(&name, &about.join(", ")), &[&net]);
    if opens {
        head.append(&named(
            go_button("Open", &format!("/journal/{}", int(e, "id"))),
            &format!("Open {name}"),
        ));
    }
    let c = card(&[&head]);
    if !said.trim().is_empty() {
        c.append(&text(said));
    }
    c
}

/// Entries newest first, a page at a time. `show` gives the words under one,
/// or None to leave it out.
fn entries(
    filter: String,
    show: impl Fn(&Value) -> Option<String> + 'static,
    none: &str,
) -> gtk::Box {
    let (rows, foot) = (column(10), column(8));
    let host = stack(12, &[&rows, &foot]);
    more(
        filter,
        Rc::new(show),
        none.into(),
        rows.downgrade(),
        foot.downgrade(),
        None,
    );
    host
}

type Show = Rc<dyn Fn(&Value) -> Option<String>>;

fn more(
    filter: String,
    show: Show,
    none: String,
    rows: glib::WeakRef<gtk::Box>,
    foot: glib::WeakRef<gtk::Box>,
    next: Option<(i64, i64)>,
) {
    let Some(f) = foot.upgrade() else { return };
    clear(&f);
    f.append(&quiet("Reading your journal…"));
    let path = format!(
        "/v1/me/journal?by=closed&limit=50{filter}{}",
        next.map(|(ms, id)| format!("&before_ms={ms}&before_id={id}"))
            .unwrap_or_default()
    );
    let d = app_desk();
    work(
        move || d.0.ask_hub("GET", &path, None),
        move |r| {
            let (Some(list_box), Some(f)) = (rows.upgrade(), foot.upgrade()) else {
                return;
            };
            clear(&f);
            let again = move |next| {
                let (filter, show, none, rows, foot) = (
                    filter.clone(),
                    show.clone(),
                    none.clone(),
                    rows.clone(),
                    foot.clone(),
                );
                (none.clone(), show.clone(), move || {
                    let (filter, show, none, rows, foot) = (
                        filter.clone(),
                        show.clone(),
                        none.clone(),
                        rows.clone(),
                        foot.clone(),
                    );
                    glib::idle_add_local_once(move || more(filter, show, none, rows, foot, next));
                })
            };
            match r {
                Ok(v) => {
                    let after = Some(&v["next"])
                        .filter(|n| n.is_object())
                        .map(|n| (int(n, "before_ms"), int(n, "before_id")));
                    let (none, show, press) = again(after);
                    for e in list(&v, "entries") {
                        if let Some(said) = show(e) {
                            list_box.append(&entry_card(e, &said, true));
                        }
                    }
                    if after.is_some() {
                        f.append(&wrapped(&[&button("Show older entries", press)]));
                    } else if list_box.first_child().is_none() {
                        f.append(&card(&[&text(&none)]));
                    }
                }
                Err(e) => {
                    let (_, _, press) = again(next);
                    f.append(&card(&[
                        &strong("Could not read your journal"),
                        &text(&e),
                        &wrapped(&[&button("Try again", press)]),
                    ]));
                }
            }
        },
    );
}

// ---- balances and sharing --------------------------------------------------------

fn balances() -> gtk::Box {
    let ((a, number), (b, amount), (c, currency)) = (
        field("Account number", "", "", 14),
        field("Starting balance", "", "", 14),
        field("Currency", "GBP", "", 6),
    );
    currency.set_max_length(3);
    let again: Rc<RefCell<Option<Reload>>> = Rc::default();
    let (keep, n, m, k) = (
        again.clone(),
        number.clone(),
        amount.clone(),
        currency.clone(),
    );
    let set = loaded(
        "your starting balances",
        || app_desk().0.ask_hub("GET", "/v1/me/journal/accounts", None),
        move |v, reload| {
            keep.replace(Some(reload.clone()));
            let all = column(8);
            for b in list(&v, "accounts") {
                let (login, start, cur) = (
                    json_text(b, "account"),
                    num(b, "starting_balance"),
                    json_text(b, "currency"),
                );
                let (n, m, k, l, c) = (n.clone(), m.clone(), k.clone(), login.clone(), cur.clone());
                let change = button("Change", move || {
                    n.set_text(&l);
                    m.set_text(&plain(start));
                    k.set_text(&c);
                    m.grab_focus();
                });
                let (l, r) = (login.clone(), reload.clone());
                let gone = work_button(
                    "Remove",
                    move || {
                        Some(hub_job(
                            "DELETE",
                            format!("/v1/me/journal/accounts/{}", seg(&l)),
                            None,
                            format!("The starting balance of {l} was removed."),
                        ))
                    },
                    move || r(),
                );
                all.append(&row(
                    &two(&login, &money::format(start, &cur, false)),
                    &[
                        &named(change, &format!("Change the starting balance of {login}")),
                        &named(gone, &format!("Remove the starting balance of {login}")),
                    ],
                ));
            }
            if all.first_child().is_none() {
                all.append(&quiet("None set yet."));
            }
            all.upcast()
        },
    );
    let save = work_button(
        "Set a starting balance",
        move || {
            let Some(login) = number.text().trim().parse::<i64>().ok().filter(|n| *n > 0) else {
                tell("Enter the account number.");
                return None;
            };
            let Some(start) = typed(&amount.text()).filter(|v| *v >= 0.0) else {
                tell("Enter the balance the account started with.");
                return None;
            };
            let body = json!({ "starting_balance": start, "currency": currency.text().trim().to_uppercase() });
            Some(hub_job(
                "PUT",
                format!("/v1/me/journal/accounts/{login}"),
                Some(body),
                format!("Starting balance for {login} saved."),
            ))
        },
        move || {
            let r = again.borrow().clone();
            if let Some(r) = r {
                r();
            }
        },
    );
    save.add_css_class("suggested-action");
    save.set_valign(gtk::Align::End);
    card(&[
        &heading("Starting balances"),
        &quiet("The balance line starts from here. Set one for each account you trade."),
        &set,
        &wrapped(&[&a, &b, &c, &save]),
    ])
}

fn sharing(s: &Rc<S>, again: &Again) -> gtk::Box {
    let (s, again) = (s.clone(), again.clone());
    let who = loaded(
        "who can read your journal",
        || {
            let d = app_desk().0;
            let v = d.ask_hub("GET", "/v1/me/journal/shares", None)?;
            // There is no search for members: only the brand's traders and chart sharers are listed.
            let mut people: Vec<Value> = vec![];
            for (path, key) in [("/v1/traders", "traders"), ("/v1/providers", "providers")] {
                if let Ok(p) = d.hub("GET", path, None) {
                    people.extend(list(&p, key).into_iter().cloned());
                }
            }
            Ok((v, people))
        },
        move |(v, people), reload| {
            let all = column(10);
            let with = list(&v, "shared_with");
            if with.is_empty() {
                all.append(&text("Nobody can read your journal. It is private to you."));
            }
            for p in &with {
                let (id, name, r) = (int(p, "id"), person(p), reload.clone());
                let n = name.clone();
                let stop = work_button(
                    "Stop sharing",
                    move || {
                        Some(hub_job(
                            "DELETE",
                            format!("/v1/me/journal/shares/{id}"),
                            None,
                            format!("{n} can no longer read your journal."),
                        ))
                    },
                    move || r(),
                );
                all.append(&row(
                    &two(&name, "Can read your journal"),
                    &[&named(stop, &format!("Stop sharing with {name}"))],
                ));
            }
            let me = app().desk.auth.user().map_or(0, |u| u.id);
            let mut offer: Vec<(String, String)> = vec![];
            for p in &people {
                let id = int(p, "id");
                if id != me
                    && !with.iter().any(|w| int(w, "id") == id)
                    && !offer.iter().any(|o| o.0 == id.to_string())
                {
                    offer.push((id.to_string(), person(p)));
                }
            }
            if offer.is_empty() {
                all.append(&quiet(
                    "You can share with the brand’s traders once they are listed.",
                ));
            } else {
                offer.insert(0, (String::new(), "Choose who".into()));
                let chosen = Rc::new(RefCell::new(String::new()));
                let c = chosen.clone();
                let p = pick("Share with", &offer, "", move |v| {
                    c.replace(v.into());
                });
                let r = reload.clone();
                let go = button("Share my journal", move || {
                    let id = chosen.borrow().clone();
                    let Some((_, name)) =
                        offer.iter().find(|o| o.0 == id && !id.is_empty()).cloned()
                    else {
                        return tell("Choose who to share with.");
                    };
                    let r = r.clone();
                    ask(&format!("Share your journal with {name}?"), "They can read every trade, note and screenshot in it. They cannot change it, and you can stop at any time.", "Share it", false, move || {
                        let r = r.clone();
                        run(hub_job("PUT", format!("/v1/me/journal/shares/{id}"), Some(json!({})), format!("{name} can read your journal.")), move |_| r());
                    });
                });
                go.set_valign(gtk::Align::End);
                all.append(&wrapped(&[&p, &go]));
            }
            all.append(&heading("Shared with you"));
            let mine = list(&v, "shared_to_me");
            if mine.is_empty() {
                all.append(&quiet("Nobody has shared their journal with you."));
            }
            for p in mine {
                let (id, name, s, a) = (
                    int(p, "id").to_string(),
                    person(p),
                    s.clone(),
                    again.clone(),
                );
                let read = button("Read it", move || {
                    s.theirs.replace(id.clone());
                    a.draw();
                });
                all.append(&row(
                    &strong(&name),
                    &[&named(read, &format!("Read the journal of {name}"))],
                ));
            }
            all.upcast()
        },
    );
    card(&[
        &heading("Sharing"),
        &quiet("Let a coach or a trader read your journal. They cannot change it."),
        &who,
    ])
}

fn shared(id: String) -> gtk::Widget {
    let (d, path, i) = (
        app_desk(),
        format!("/v1/journals/{}?by=closed&limit=100&tz={}", seg(&id), tz()),
        id,
    );
    loaded(
        "the shared journal",
        move || d.0.ask_hub("GET", &path, None),
        move |v, _| {
            let all = stack(
                14,
                &[
                    &heading(&format!("{}: their journal", person(&v["owner"]))),
                    &quiet("Shared with you to read. Only they can change it."),
                    &sums(&v["summary"]),
                ],
            );
            let rows = list(&v, "entries");
            if rows.is_empty() {
                all.append(&text("No trades in it yet."));
            }
            for e in rows {
                let c = entry_card(e, &json_text(e, "notes"), false);
                for p in list(e, "images") {
                    c.append(&picture(
                        &format!("/v1/journals/{}/images/{}", seg(&i), int(p, "id")),
                        "Screenshot",
                        260,
                    ));
                }
                all.append(&c);
            }
            all.upcast()
        },
    )
}

// ---- one entry -------------------------------------------------------------------

pub fn entry_page(id: &str) -> gtk::Widget {
    let back = wrapped(&[&go_button("← Back to your journal", "/history")]);
    let id = id.to_string();
    let body = signed_in("Your journal is kept with your account.", move || {
        let Ok(n) = id.parse::<i64>() else {
            return new_entry();
        };
        let d = app_desk();
        loaded(
            "this entry",
            move || {
                d.0.ask_hub("GET", &format!("/v1/me/journal/{n}"), None)
                    .map(|v| {
                        if v["entry"].is_object() {
                            v["entry"].clone()
                        } else {
                            v
                        }
                    })
            },
            |v, again| editor(&v, again),
        )
    });
    super::kit::page(&[&back, &body])
}

const FIGURES: [(&str, &str); 6] = [
    ("lots", "Lots"),
    ("open_price", "Open price"),
    ("close_price", "Close price"),
    ("stop_loss", "Stop"),
    ("take_profit", "Target"),
    ("profit", "Profit or loss"),
];

/// Puts the typed figures in a request. An emptied box is sent as null when an
/// entry is changed, which clears it.
fn put_figures(
    to: &mut Value,
    boxes: &[(&'static str, &'static str, gtk::Entry)],
    blanks: bool,
) -> Result<(), String> {
    for (key, name, e) in boxes {
        match typed_figure(&e.text()).map_err(|()| format!("{name} must be a number, or empty."))? {
            Some(v) => to[*key] = json!(v),
            None if blanks => to[*key] = Value::Null,
            None => {}
        }
    }
    Ok(())
}

fn figure_boxes(e: &Value) -> (gtk::Box, Vec<(&'static str, &'static str, gtk::Entry)>) {
    let f = wrapped(&[]);
    let mut all = vec![];
    for (key, name) in FIGURES {
        let (b, e) = field(
            name,
            &num_opt(e, key).map(plain).unwrap_or_default(),
            if key == "profit" {
                "− for a loss"
            } else {
                ""
            },
            12,
        );
        f.append(&b);
        all.push((key, name, e));
    }
    (f, all)
}

/// A day and a time as typed, in milliseconds since 1970.
fn moment(day: &str, time: &str) -> Option<i64> {
    let (h, m) = time.trim().split_once(':')?;
    let (h, m) = (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?);
    if !(0..24).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    let guess = day_number(day)? * 86_400 + h * 3600 + m * 60;
    Some((guess - (local(guess) - guess)) * 1000)
}

fn new_entry() -> gtk::Widget {
    let now = crate::core::clock::iso(local(now_ms() / 1000));
    let (today, clock) = (now[..10].to_string(), now[11..16].to_string());
    let way = Rc::new(RefCell::new(String::new()));
    let w = way.clone();
    let sides = redrawn(move |again| {
        let (w2, a) = (w.clone(), again.clone());
        chips(
            &[("buy", "▲ Buy"), ("sell", "▼ Sell")],
            &w.borrow(),
            move |v| {
                w2.replace(v.into());
                a.draw();
            },
        )
        .upcast()
    });
    let (a, symbol) = field("Market", "", "Such as EURUSD", 16);
    let ((b, day), (c, time)) = (
        field("Opened on", &today, "2026-12-23", 12),
        field("at", &clock, "14:05", 6),
    );
    let ((d, end_day), (e, end_time)) = (
        field("Closed on, empty if still open", "", &today, 12),
        field("at", "", &clock, 6),
    );
    let (row_of, boxes) = figure_boxes(&Value::Null);
    let ((f, setup), (g, tag)) = (
        field("Setup", "", "Such as Breakout", 16),
        field("Tags, separated by commas", "", "London, A+", 24),
    );
    setup.set_max_length(60);
    let result = Rc::new(RefCell::new(String::new()));
    let r = result.clone();
    let h = pick("Result", &RESULTS, "", move |v| {
        r.replace(v.into());
    });
    let (i, account) = field("Account number (optional)", "", "", 16);
    let (n, notes) = writing("Notes", "", 120);
    let made = std::sync::Arc::new(std::sync::Mutex::new(0i64));
    let m = made.clone();
    let save = work_button(
        "Log this trade",
        move || {
            let body = (|| {
                let s = symbol.text().trim().to_uppercase();
                if s.is_empty() {
                    return Err("Enter the market, such as EURUSD.".to_string());
                }
                if way.borrow().is_empty() {
                    return Err("Choose ▲ Buy or ▼ Sell.".into());
                }
                let opened = moment(&day.text(), &time.text())
                    .ok_or("Enter when the trade opened, such as 2026-12-23 at 14:05.")?;
                let mut body = json!({ "origin": "manual", "symbol": s, "side": *way.borrow(), "opened_ms": opened });
                if !end_day.text().trim().is_empty() {
                    let closed = moment(&end_day.text(), &end_time.text())
                        .ok_or("Enter when the trade closed, day and time, or leave both empty.")?;
                    if closed < opened {
                        return Err("It cannot close before it opened.".into());
                    }
                    body["closed_ms"] = json!(closed);
                }
                put_figures(&mut body, &boxes, false)?;
                let number = account.text().trim().to_string();
                if !number.is_empty() {
                    body["account"] = json!(number
                        .parse::<i64>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or("The account number is digits only.")?);
                }
                for (k, v) in [
                    ("setup", setup.text().trim().to_string()),
                    ("result", result.borrow().clone()),
                    ("notes", written(&notes).trim().to_string()),
                ] {
                    if !v.is_empty() {
                        body[k] = json!(v);
                    }
                }
                let t = tags(&tag.text());
                if !t.is_empty() {
                    body["tags"] = json!(t);
                }
                Ok(body)
            })();
            match body {
                Ok(b) => {
                    let (d, m) = (app_desk(), m.clone());
                    Some(job(move || {
                        let v = d.0.ask_hub("POST", "/v1/me/journal", Some(&b))?;
                        *m.lock().unwrap_or_else(|e| e.into_inner()) = int(
                            if v["entry"].is_object() {
                                &v["entry"]
                            } else {
                                &v
                            },
                            "id",
                        );
                        Ok("Logged.".into())
                    }))
                }
                Err(e) => {
                    tell(&e);
                    None
                }
            }
        },
        move || {
            let id = std::mem::take(&mut *made.lock().unwrap_or_else(|e| e.into_inner()));
            if id > 0 {
                app().go(&format!("/journal/{id}"));
            }
        },
    );
    save.add_css_class("suggested-action");
    card(&[
        &heading("Log a trade"),
        &quiet("For a trade that is not in your journal yet. Your phone adds the ones it sees on your accounts."),
        &wrapped(&[&a, &i]),
        &sides,
        &wrapped(&[&b, &c, &d, &e]),
        &row_of,
        &quiet("Profit or loss is net, in the account’s currency."),
        &wrapped(&[&f, &g, &h]),
        &n,
        &wrapped(&[&save]),
    ])
    .upcast()
}

/// How they felt, 1 to 5, or nothing. Pressing the chosen one again clears it.
fn feeling(label: &'static str, at: Rc<Cell<Option<i64>>>) -> gtk::Box {
    let c = redrawn(move |again| {
        let now = at.get().map(|n| n.to_string()).unwrap_or_default();
        let (at, a) = (at.clone(), again.clone());
        let f = chips(
            &[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4"), ("5", "5")],
            &now,
            move |v| {
                let v = v.parse().ok();
                at.set(if at.get() == v { None } else { v });
                a.draw();
            },
        );
        let (mut i, mut next) = (1, f.first_child());
        while let Some(b) = next.and_downcast::<gtk::Button>() {
            next = b.next_sibling();
            named(b, &format!("{label}: {i} of 5"));
            i += 1;
        }
        f.upcast()
    });
    stack(4, &[&quiet(label), &c])
}

fn editor(e: &Value, again: &Reload) -> gtk::Widget {
    let (id, manual) = (int(e, "id"), json_text(e, "source") == "manual");
    let (opened, closed) = (int(e, "opened_ms") / 1000, int(e, "closed_ms") / 1000);
    let net = num_opt(e, "profit").map_or_else(|| strong("—"), |p| result(p, ""));
    let level = |k: &str| num_opt(e, k).filter(|v| *v > 0.0).map_or("—".into(), plain);
    let head = card(&[
        &row(
            &two(
                &title_of(e),
                &format!(
                    "{}{}",
                    if manual {
                        "Logged by hand"
                    } else {
                        "From your account"
                    },
                    if json_text(e, "account").is_empty() {
                        String::new()
                    } else {
                        format!(", account {}", json_text(e, "account"))
                    }
                ),
            ),
            &[&net],
        ),
        &figures(&[
            ("Opened", when(opened)),
            (
                "Closed",
                if closed > 0 {
                    when(closed)
                } else {
                    "Still open".into()
                },
            ),
            ("Lots", level("lots")),
            ("Open price", level("open_price")),
            ("Close price", level("close_price")),
            ("Stop", level("stop_loss")),
            ("Target", level("take_profit")),
        ]),
    ]);
    if let Some(r) = Review::from_journal(e, now_ms() / 1000) {
        head.append(&wrapped(&[&button("▶ Replay this trade", move || {
            replay::open(r.clone(), None)
        })]));
    }

    let (n, notes) = writing("Notes", &json_text(e, "notes"), 140);
    let ((f, setup), (g, tag)) = (
        field(
            "Setup",
            &json_text(e, "setup"),
            "Such as Breakout or Retest",
            20,
        ),
        field(
            "Tags, separated by commas",
            &words(e, "tags").join(", "),
            "London, A+",
            24,
        ),
    );
    setup.set_max_length(60);
    let (h, felt) = field(
        "How you felt, separated by commas",
        &words(e, "emotions").join(", "),
        "calm, rushed",
        30,
    );
    let result = Rc::new(RefCell::new(if flag(e, "result_set") {
        json_text(e, "result")
    } else {
        String::new()
    }));
    let r = result.clone();
    let chosen = result.borrow().clone();
    let k = pick("Result", &RESULTS, &chosen, move |v| {
        r.replace(v.into());
    });
    let mind = |k: &str| Rc::new(Cell::new(num_opt(e, k).map(|v| v as i64)));
    let (before, after) = (mind("mindset_before"), mind("mindset_after"));
    let (row_of, boxes) = figure_boxes(e);
    let c = card(&[&heading("Your notes")]);
    if !manual {
        c.append(&quiet("The figures come from your account and change only when it syncs. Everything below is yours to write."));
    }
    for w in [
        n.upcast_ref::<gtk::Widget>(),
        wrapped(&[&f, &k, &g]).upcast_ref(),
        feeling("How you felt before, 1 low to 5 high", before.clone()).upcast_ref(),
        feeling("How you felt after", after.clone()).upcast_ref(),
        h.upcast_ref(),
    ] {
        c.append(w);
    }
    if manual {
        c.append(&heading("The trade’s figures"));
        c.append(&row_of);
    }
    let a = again.clone();
    let save = work_button(
        "Save",
        move || {
            // An emptied feeling is sent as null, which clears it. A synced trade's own figures are never sent.
            let mut body = json!({
                "setup": setup.text().trim(), "result": *result.borrow(), "mindset_before": before.get(), "mindset_after": after.get(),
                "emotions": tags(&felt.text()), "notes": written(&notes), "tags": tags(&tag.text()),
            });
            if manual {
                if let Err(e) = put_figures(&mut body, &boxes, true) {
                    tell(&e);
                    return None;
                }
            }
            Some(hub_job(
                "PATCH",
                format!("/v1/me/journal/{id}"),
                Some(body),
                "Saved.".into(),
            ))
        },
        || {},
    );
    save.add_css_class("suggested-action");
    let acts = wrapped(&[&save]);
    if manual {
        acts.append(&button("Delete…", move || {
            ask(
                "Delete this entry?",
                "Its notes and screenshots go with it. This cannot be undone.",
                "Delete it",
                true,
                move || {
                    run(
                        hub_job(
                            "DELETE",
                            format!("/v1/me/journal/{id}"),
                            None,
                            "The entry was deleted.".into(),
                        ),
                        |ok| {
                            if ok {
                                app().go("/history");
                            }
                        },
                    );
                },
            );
        }));
    }
    c.append(&acts);
    stack(14, &[&head, &c, &pictures(e, id, a)]).upcast()
}

fn pictures(e: &Value, id: i64, again: Reload) -> gtk::Box {
    let all = list(e, "images");
    let c = card(&[&heading("Screenshots")]);
    if all.is_empty() {
        c.append(&quiet(
            "None yet. Add the chart as you saw it: PNG, JPEG or WebP, up to 2 MB, six at most.",
        ));
    }
    let f = wrapped(&[]);
    for i in &all {
        let (pid, a) = (int(i, "id"), again.clone());
        let gone = button("Remove this screenshot", move || {
            let a = a.clone();
            ask(
                "Remove this screenshot?",
                "It cannot be brought back.",
                "Remove it",
                true,
                move || {
                    let a = a.clone();
                    run(
                        hub_job(
                            "DELETE",
                            format!("/v1/me/journal/images/{pid}"),
                            None,
                            "The screenshot was removed.".into(),
                        ),
                        move |_| a(),
                    );
                },
            );
        });
        f.append(&stack(
            6,
            &[
                &picture(
                    &json_text(i, "url"),
                    &format!("Screenshot added {}", when(int(i, "created_ms") / 1000)),
                    260,
                ),
                &gone,
            ],
        ));
    }
    c.append(&f);
    if all.len() < 6 {
        c.append(&wrapped(&[&button("Add a screenshot…", move || {
            add_picture(id, again.clone())
        })]));
        c.append(&quiet(
            "Save your notes first: the page is read again once the picture is there.",
        ));
    }
    c
}

fn add_picture(id: i64, again: Reload) {
    let kinds = gtk::FileFilter::new();
    kinds.set_name(Some("Pictures"));
    ["image/png", "image/jpeg", "image/webp"]
        .iter()
        .for_each(|k| kinds.add_mime_type(k));
    let d = gtk::FileDialog::builder()
        .title("Choose a screenshot")
        .default_filter(&kinds)
        .build();
    d.open(Some(&app().front()), gio::Cancellable::NONE, move |r| {
        let Some(path) = r.ok().and_then(|f| f.path()) else {
            return;
        };
        let (desk, a) = (app_desk(), again.clone());
        run(
            job(move || {
                let kind = match path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_lowercase)
                    .as_deref()
                {
                    Some("png") => "image/png",
                    Some("jpg" | "jpeg") => "image/jpeg",
                    Some("webp") => "image/webp",
                    _ => return Err("Pictures must be PNG, JPEG or WebP images.".into()),
                };
                let size = std::fs::metadata(&path)
                    .map_err(|_| "That picture could not be read.")?
                    .len();
                if size > 2 * 1024 * 1024 {
                    return Err("That picture is over 2 MB. Save it smaller and try again.".into());
                }
                let bytes = std::fs::read(&path).map_err(|_| "That picture could not be read.")?;
                desk.0
                    .send_picture(&format!("/v1/me/journal/{id}/images"), &bytes, kind)?;
                Ok("The screenshot was added.".into())
            }),
            move |ok| {
                if ok {
                    a();
                }
            },
        );
    });
}
