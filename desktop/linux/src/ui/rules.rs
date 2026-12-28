//! The trader's own non-negotiables, how open trades are looked after, and a
//! prop firm's limits. None of them is on until the trader turns it on.

use adw::prelude::*;
use gtk::glib;
use gtk4 as gtk;
use libadwaita as adw;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use super::accounts::app_desk;
use super::app::{app, watch};
use super::kit::*;
use super::orders;
use super::settings::search;
use crate::core::guardian;
use crate::core::json::{capital, flag, int, list, num, num_opt, seg, text as json_text, words};
use crate::core::markets::now_ms;
use crate::core::money::{self, plain};
use crate::core::rule_draft::{
    does_words, packs, same, trigger_words, Draft, DAYS, KINDS, WHO, ZONES,
};
use crate::core::saved_settings::{
    choice_value, chosen, number, on as is_on, reshapes, sections, Edits, Kind, Section,
};
use crate::service::desk::{Desk, Trading};

// ---- non-negotiables -------------------------------------------------------------

thread_local! {
    /// What was typed in the trader's own words, kept until it has been added.
    static SAID: RefCell<String> = const { RefCell::new(String::new()) };
}

pub fn page() -> gtk::Widget {
    let body = with_account("Your non-negotiables are kept with each account.", |on| {
        let (d, o) = (app_desk(), on.clone());
        loaded(
            "your rules",
            move || d.0.core(&o, "GET", "/rulebook", None),
            book,
        )
    });
    super::kit::page(&[&quiet("Promises you make to yourself. Every order is checked against them, by hand or automatic. None are set for you."), &body])
}

fn id_of(line: &Value) -> String {
    json_text(&line["rule"], "id")
}

fn left(ms: i64) -> String {
    let m = ((ms + 59_999) / 60_000).max(1);
    if m >= 60 {
        format!("{} h {} min", m / 60, m % 60)
    } else {
        format!("{m} min")
    }
}

fn book(v: Value, again: &Reload) -> gtk::Widget {
    let v = Rc::new(v);
    let (b, a) = (v.clone(), again.clone());
    let all = stack(
        14,
        &[&wrapped(&[&primary("Add rules", move || {
            add(b.clone(), a.clone())
        })])],
    );
    let lines = list(&v, "rules");
    let most = lines
        .iter()
        .map(|l| &l["rule"]["limit"])
        .filter(|l| json_text(l, "metric") == "day_pnl_pct" && num(l, "value") < 0.0)
        .map(|l| -num(l, "value"))
        .reduce(f64::min);
    if let Some(most) = most {
        all.append(&lost_today(most));
    }
    if lines.is_empty() {
        all.append(&card(&[
            &heading("None set yet"),
            &text("Start with a pack, or say your rules in your own words."),
        ]));
    }
    let cards = columns(&[]);
    let (waiting, now) = (list(&v, "pending"), int(&v, "now_ms"));
    for l in &lines {
        let id = id_of(l);
        cards.append(&rule_card(
            l,
            waiting.iter().find(|p| json_text(p, "id") == id).copied(),
            now,
            &v,
            again,
        ));
    }
    all.append(&cards);
    let (b, a) = (v.clone(), again.clone());
    all.append(&card(&[
        &heading("Quick packs"),
        &pack_list(move |n| pack(n, b.clone(), a.clone())),
    ]));
    // The time left to change a rule moves on.
    let (a, w) = (again.clone(), all.downgrade());
    glib::timeout_add_seconds_local(60, move || match w.upgrade() {
        Some(w) if w.is_mapped() => {
            a();
            glib::ControlFlow::Break
        }
        Some(_) => glib::ControlFlow::Continue,
        None => glib::ControlFlow::Break,
    });
    all.upcast()
}

/// How much of today's limit is used, kept up with the account.
fn lost_today(most: f64) -> gtk::Box {
    let (l, bar) = (strong(""), gtk::LevelBar::for_interval(0.0, most));
    // Its own colours would say good or bad; the figure beside it does.
    for name in ["low", "high", "full"] {
        bar.remove_offset_value(Some(name));
    }
    l.set_wrap(false);
    let b = bar.clone();
    live_words(&l, move |l| {
        let on = app().desk.now();
        let Some((start, equity)) = on
            .and_then(|on| {
                on.state
                    .today
                    .as_ref()
                    .map(|t| (t.for_percent(), on.state.equity))
            })
            .filter(|t| t.0 > 0.0)
        else {
            return l.set_text("Not known yet");
        };
        let lost = ((start - equity) / start * 100.0).max(0.0);
        let words = format!("{lost:.1}% of {}%", plain(most));
        l.set_text(&words);
        b.set_value(lost.min(most));
        b.update_property(&[gtk::accessible::Property::Label(&format!(
            "Lost today against your limit: {words}"
        ))]);
    });
    card(&[&row(&text("Lost today"), &[&l]), &bar])
}

fn rule_card(
    line: &Value,
    waiting: Option<&Value>,
    now: i64,
    book: &Rc<Value>,
    again: &Reload,
) -> gtk::Box {
    let (id, said, links) = (id_of(line), json_text(line, "text"), words(line, "links"));
    let c = card(&[]);
    if links.len() > 1 {
        let fired = int(&line["progress"], "fired").max(0) as usize;
        for (i, w) in links.iter().enumerate() {
            let w = format!("{}{}. {w}", if i < fired { "✓ " } else { "" }, i + 1);
            c.append(&if i == 0 { strong(&w) } else { text(&w) });
        }
        if line["progress"].is_object() {
            let reached = if fired == 0 {
                "No step reached today.".into()
            } else {
                format!(
                    "Step {} of {} reached today.",
                    fired.min(links.len()),
                    links.len()
                )
            };
            c.append(&quiet(&format!("{reached} Starts over at midnight UTC.")));
        }
    } else {
        c.append(&strong(&said));
    }
    if let Some(p) = waiting {
        let to = json_text(p, "text");
        c.append(&text(&format!(
            "◷ {} in {}{}",
            if p["to"].is_null() {
                "Comes off"
            } else {
                "Changes"
            },
            left(int(p, "effective_ms") - now),
            if to.is_empty() {
                String::new()
            } else {
                format!(" to: {to}")
            }
        )));
        let a = again.clone();
        let keep = work_button(
            "Keep it as it is",
            move || {
                let id = id.clone();
                Some(engine_job(move |d, on| {
                    d.core(
                        on,
                        "DELETE",
                        &format!("/rulebook/pending/{}", seg(&id)),
                        None,
                    )
                    .map(|_| "The rule stays as it is.".into())
                }))
            },
            move || a(),
        );
        c.append(&wrapped(&[&named(keep, &format!("Keep as it is: {said}"))]));
        return c;
    }
    let free = int(line, "free_until_ms");
    c.append(&quiet(&if now < free {
        format!("Free to change for {} more", left(free - now))
    } else {
        "Changes take 24 hours".into()
    }));
    let acts = wrapped(&[]);
    let draft = Some(&line["rule"])
        .filter(|r| r.is_object())
        .and_then(Draft::from_rule);
    let odd = draft.is_none();
    if let Some(d) = draft {
        let (b, a) = (book.clone(), again.clone());
        acts.append(&named(
            button("Edit", move || {
                rule_form(d.clone(), None, b.clone(), a.clone())
            }),
            &format!("Edit: {said}"),
        ));
    }
    let (s, a) = (said.clone(), again.clone());
    acts.append(&named(
        button("Remove", move || {
            let when = if now_ms() < free {
                "It is less than a day old, so it comes off now."
            } else {
                "It comes off in 24 hours. You can change your mind until then."
            };
            let (id, a) = (id.clone(), a.clone());
            ask(
                "Remove this rule?",
                &format!("{s}\n\n{when}"),
                "Remove",
                true,
                move || {
                    let (id, a) = (id.clone(), a.clone());
                    run(
                        engine_job(move |d, on| {
                            let v = d.core(
                                on,
                                "DELETE",
                                &format!("/rulebook/rules/{}", seg(&id)),
                                None,
                            )?;
                            Ok(
                                if list(&v, "pending").iter().any(|p| json_text(p, "id") == id) {
                                    "The rule comes off in 24 hours."
                                } else {
                                    "Rule removed."
                                }
                                .into(),
                            )
                        }),
                        move |_| a(),
                    );
                },
            );
        }),
        &format!("Remove: {said}"),
    ));
    c.append(&acts);
    if odd {
        c.append(&quiet(
            "This one was written on another device and can only be removed here.",
        ));
    }
    c
}

/// Something asked of the engine of the account in use as it is pressed.
fn engine_job(f: impl FnOnce(&Desk, &Trading) -> Result<String, String> + Send + 'static) -> Job {
    let (d, on) = (app_desk(), app().desk.now());
    job(move || f(&d.0, &on.ok_or("The account is not connected yet.")?))
}

fn pack_list(look: impl Fn(usize) + 'static) -> gtk::Box {
    let look = Rc::new(look);
    let all = column(8);
    for (n, p) in packs().iter().enumerate() {
        let look = look.clone();
        all.append(&row(
            &two(p.name, p.about),
            &[&named(
                button("Look", move || look(n)),
                &format!("Look at {}", p.name),
            )],
        ));
    }
    all
}

fn preview(d: &Draft) -> gtk::Box {
    let said = d.words();
    let b = notice(&[]);
    for (i, w) in said.iter().enumerate() {
        b.append(&text(&if said.len() > 1 {
            format!("{}. {w}", i + 1)
        } else {
            w.clone()
        }));
    }
    b
}

/// Adds each that is not there yet, one after another. How many went in is
/// said, also when one did not.
fn put(book: &Value, wanted: Vec<Value>) -> Job {
    let have: Vec<Value> = list(book, "rules")
        .into_iter()
        .map(|l| l["rule"].clone())
        .filter(Value::is_object)
        .collect();
    let n = wanted.len();
    let rules: Vec<Value> = wanted
        .into_iter()
        .filter(|r| !have.iter().any(|h| same(h, r)))
        .collect();
    engine_job(move |d, on| {
        if rules.is_empty() {
            return Ok(if n == 1 {
                "You already have that rule."
            } else {
                "You already have those rules."
            }
            .into());
        }
        for (done, r) in rules.iter().enumerate() {
            if let Err(e) = d.core(on, "POST", "/rulebook/rules", Some(r)) {
                return if done == 0 {
                    Err(e)
                } else {
                    Ok(format!(
                        "{done} of {} were added. The next one was not: {e}",
                        rules.len()
                    ))
                };
            }
        }
        let one = rules.len() == 1;
        Ok(format!(
            "{} rule{} added. Every order is checked against {} from now on.",
            rules.len(),
            if one { "" } else { "s" },
            if one { "it" } else { "them" }
        ))
    })
}

fn pack(n: usize, book: Rc<Value>, again: Reload) {
    let Some(p) = packs().into_iter().nth(n) else {
        return;
    };
    let body = stack(10, &[&text(p.about)]);
    p.rules.iter().for_each(|r| body.append(&preview(r)));
    let rules: Vec<Value> = p.rules.iter().map(Draft::to_rule).collect();
    let yes = if rules.len() == 1 {
        "Add the rule".into()
    } else {
        format!("Add {} rules", rules.len())
    };
    form(
        p.name,
        &body,
        &yes,
        move || Ok(put(&book, rules.clone())),
        move || again(),
    );
}

/// In the trader's own words, step by step, or from a pack.
fn add(book: Rc<Value>, again: Reload) {
    let (b, v) = writing("In your own words", &SAID.with(|s| s.borrow().clone()), 110);
    let hint = quiet(
        "Such as: Never risk more than 1%. Stop after 3 losses in a row. No trades near big news.",
    );
    let got: Arc<Mutex<Value>> = Arc::default();
    let shut: Rc<RefCell<Option<adw::Dialog>>> = Rc::default();
    let close = {
        let shut = shut.clone();
        move || {
            if let Some(d) = shut.take() {
                d.close();
            }
        }
    };
    let (bk, a, c) = (book.clone(), again.clone(), close.clone());
    let step = button("Build one step by step", move || {
        c();
        rule_form(
            Draft {
                value: "1".into(),
                ..Draft::new("risk_pct")
            },
            None,
            bk.clone(),
            a.clone(),
        );
    });
    let (bk, a) = (book.clone(), again.clone());
    let packs = pack_list(move |n| {
        close();
        pack(n, bk.clone(), a.clone());
    });
    let body = stack(
        12,
        &[
            &b,
            &hint,
            &wrapped(&[&step]),
            &heading("Or add a pack"),
            &packs,
        ],
    );
    let g = got.clone();
    let d = form(
        "Add non-negotiables",
        &body,
        "Read them",
        move || {
            let s = written(&v).trim().to_string();
            if s.is_empty() {
                return Err("Type a rule first.".into());
            }
            SAID.with(|k| k.replace(s.clone()));
            let g = g.clone();
            Ok(engine_job(move |d, on| {
                let v = d.core(on, "POST", "/rulebook/read", Some(&json!({ "text": s })))?;
                *g.lock().unwrap_or_else(|e| e.into_inner()) = v;
                Ok(String::new())
            }))
        },
        move || {
            let v = std::mem::take(&mut *got.lock().unwrap_or_else(|e| e.into_inner()));
            meant(v, book.clone(), again.clone());
        },
    );
    shut.replace(Some(d));
}

/// What was read, each to keep or leave out before anything is added.
fn meant(v: Value, book: Rc<Value>, again: Reload) {
    let rules = list(&v, "rules");
    let body = column(12);
    let g = group("", "");
    let on: Vec<(Toggle, Value)> = rules
        .iter()
        .map(|r| {
            let t = Toggle::new(
                &json_text(r, "text"),
                &format!("You said: “{}”", json_text(r, "sentence")),
                true,
            );
            g.add(&t.row);
            (t, r["rule"].clone())
        })
        .collect();
    if rules.is_empty() {
        body.append(&text(
            "None of that could be read as a rule. Set one up step by step instead.",
        ));
    } else {
        body.append(&g);
    }
    let unread = words(&v, "unread");
    let shut: Rc<RefCell<Option<adw::Dialog>>> = Rc::default();
    let build = {
        let (shut, book, again) = (shut.clone(), book.clone(), again.clone());
        Rc::new(move |s: Option<String>| {
            if let Some(d) = shut.take() {
                d.close();
            }
            rule_form(Draft::new("risk_pct"), s, book.clone(), again.clone());
        })
    };
    if !unread.is_empty() {
        body.append(&heading("Not read as a rule"));
    }
    for s in unread {
        let (b, w) = (build.clone(), s.clone());
        body.append(&row(
            &text(&format!("“{s}”")),
            &[&named(
                button("Set it up", move || b(Some(w.clone()))),
                &format!("Set up: {s}"),
            )],
        ));
    }
    let none = on.is_empty();
    let d = form(
        "Is this what you meant?",
        &body,
        if none {
            "Set one up"
        } else {
            "Add the ones that are on"
        },
        move || {
            if none {
                return Ok(job(|| Ok(String::new())));
            }
            let wanted: Vec<Value> = on
                .iter()
                .filter(|r| r.0.on())
                .map(|r| r.1.clone())
                .collect();
            if wanted.is_empty() {
                return Err("Turn on the ones to add, or cancel.".into());
            }
            Ok(put(&book, wanted))
        },
        move || {
            if none {
                build(None);
            } else {
                SAID.with(|s| s.borrow_mut().clear());
                again();
            }
        },
    );
    shut.replace(Some(d));
}

fn rule_form(start: Draft, said: Option<String>, book: Rc<Value>, again: Reload) {
    let base = start.base.clone();
    let d = Rc::new(RefCell::new(start));
    let (shown, wrong) = (column(0), quiet(""));
    let look = {
        let (d, shown, wrong) = (d.clone(), shown.clone(), wrong.clone());
        Rc::new(move || {
            clear(&shown);
            shown.append(&preview(&d.borrow()));
            wrong.set_text(
                &d.borrow()
                    .problem()
                    .map(|p| format!("▲ {p}"))
                    .unwrap_or_default(),
            );
        })
    };
    look();
    let (d2, l) = (d.clone(), look.clone());
    let fields = redrawn(move |again| rule_fields(&d2, &l, again));
    let body = column(12);
    if let Some(s) = said {
        body.append(&quiet(&format!("You said: “{s}”")));
    }
    for w in [
        shown.upcast_ref::<gtk::Widget>(),
        fields.upcast_ref(),
        wrong.upcast_ref(),
    ] {
        body.append(w);
    }
    let new = base.is_none();
    form(
        if new { "Add a rule" } else { "Edit rule" },
        &body,
        if new {
            "Add the rule"
        } else {
            "Save the change"
        },
        move || {
            let d = d.borrow();
            if let Some(p) = d.problem() {
                return Err(p);
            }
            let rule = d.to_rule();
            let Some(was) = &base else {
                return Ok(put(&book, vec![rule]));
            };
            let id = json_text(was, "id");
            Ok(engine_job(move |d, on| {
                let v = d.core(
                    on,
                    "PUT",
                    &format!("/rulebook/rules/{}", seg(&id)),
                    Some(&rule),
                )?;
                Ok(
                    if list(&v, "pending").iter().any(|p| json_text(p, "id") == id) {
                        "The change comes in after 24 hours. The old rule stands until then."
                    } else {
                        "Rule changed."
                    }
                    .into(),
                )
            }))
        },
        move || again(),
    );
}

fn rule_fields(
    d: &Rc<RefCell<Draft>>,
    look: &Rc<impl Fn() + 'static>,
    again: &Again,
) -> gtk::Widget {
    let now = d.borrow().clone();
    let info = now.info();
    let all = column(12);
    // One that only changes a word, and one after which other questions are asked.
    let quietly = |f: fn(&mut Draft, String)| {
        let (d, look) = (d.clone(), look.clone());
        move |v: String| {
            f(&mut d.borrow_mut(), v);
            look();
        }
    };
    let afresh = |f: Box<dyn Fn(&mut Draft)>| {
        let (d, look, again) = (d.clone(), look.clone(), again.clone());
        move || {
            f(&mut d.borrow_mut());
            look();
            again.draw();
        }
    };
    let typed = |label: &str, value: &str, hint: &str, wide: i32, f: fn(&mut Draft, String)| {
        let (b, e) = field(label, value, hint, wide);
        let set = quietly(f);
        e.connect_changed(move |e| set(e.text().to_string()));
        (b, e)
    };
    let kinds: Vec<(&str, String)> = KINDS
        .iter()
        .map(|k| (k.key, format!("{}: {}", k.group, k.label)))
        .collect();
    let (d2, l, a) = (d.clone(), look.clone(), again.clone());
    all.append(&pick("What to watch", &kinds, now.kind, move |k| {
        let next = d2.borrow().with_kind(k);
        d2.replace(next);
        l();
        a.draw();
    }));
    if let Some(unit) = info.unit {
        let (b, e) = typed(&capital(unit), &now.value, "", 12, |d, v| d.value = v);
        let quick = wrapped(&[]);
        for q in info.quick {
            let (e, q) = (e.clone(), plain(*q));
            quick.append(&button(&q.clone(), move || e.set_text(&q)));
        }
        quick.set_valign(gtk::Align::End);
        all.append(&line(&[&b, &quick]));
    }
    let can = Draft::does_for(now.kind);
    if can.len() > 1 {
        let list: Vec<(&str, &str)> = can.iter().map(|c| (*c, does_words(c))).collect();
        let (d2, l, a) = (d.clone(), look.clone(), again.clone());
        all.append(&pick("What happens", &list, &now.does, move |v| {
            {
                let mut d = d2.borrow_mut();
                d.does = v.into();
                d.steps.clear();
            }
            l();
            a.draw();
        }));
    }
    if now.does == "pause_minutes" {
        all.append(
            &typed("Pause for how many minutes", &now.minutes, "", 8, |d, v| {
                d.minutes = v
            })
            .0,
        );
    }
    if info.chain {
        all.append(&heading("And if it keeps going"));
        for i in 0..now.steps.len() {
            all.append(&step_card(d, &now, i, look, again));
        }
        if now.can_add_step() {
            all.append(&wrapped(&[&button(
                "Add a step",
                afresh(Box::new(Draft::add_step)),
            )]));
        } else if now.steps.is_empty() {
            all.append(&quiet("Nothing can follow this."));
        }
    }
    let who = quietly(|d, v| d.who = v);
    all.append(&pick(
        "Whose trades",
        &WHO,
        &now.who,
        move |v| who(v.into()),
    ));
    all.append(&heading("Markets, days and hours"));
    all.append(
        &typed(
            "Markets, separated by commas. Blank is all of them",
            &now.markets,
            "XAUUSD, BTCUSD",
            30,
            |d, v| d.markets = v,
        )
        .0,
    );
    let hours = |label: &str, from: &'static str, to: &'static str| {
        button(
            label,
            afresh(Box::new(move |d| {
                (d.from, d.to, d.zone) = (from.into(), to.into(), "london".into());
            })),
        )
    };
    all.append(&wrapped(&[
        &button("Weekdays", afresh(Box::new(|d| d.days = (1..=5).collect()))),
        &hours("London 08:00 to 13:00", "08:00", "13:00"),
        &hours("Overlap 13:00 to 17:00", "13:00", "17:00"),
        &hours("London and New York 08:00 to 17:00", "08:00", "17:00"),
        &button(
            "Clear",
            afresh(Box::new(|d| {
                d.days.clear();
                d.from.clear();
                d.to.clear();
            })),
        ),
    ]));
    let days = wrapped(&[]);
    for (i, name) in DAYS.iter().enumerate() {
        let n = i as i64 + 1;
        let on = now.days.contains(&n);
        let b = button(
            &if on {
                format!("✓ {name}")
            } else {
                (*name).into()
            },
            afresh(Box::new(move |d| {
                if d.days.contains(&n) {
                    d.days.retain(|x| *x != n);
                } else {
                    d.days.push(n);
                    d.days.sort_unstable();
                }
            })),
        );
        b.add_css_class("chip");
        if on {
            b.add_css_class("chosen");
        }
        days.append(&b);
    }
    all.append(&days);
    let zone = quietly(|d, v| d.zone = v);
    all.append(&wrapped(&[
        &typed("From", &now.from, "08:00", 7, |d, v| {
            d.from = v.trim().into()
        })
        .0,
        &typed("To", &now.to, "17:00", 7, |d, v| d.to = v.trim().into()).0,
        &pick("Time zone", &ZONES, &now.zone, move |v| zone(v.into())),
    ]));
    all.upcast()
}

fn step_card(
    d: &Rc<RefCell<Draft>>,
    now: &Draft,
    i: usize,
    look: &Rc<impl Fn() + 'static>,
    again: &Again,
) -> gtk::Box {
    let (s, above) = (now.steps[i].clone(), now.above(i).to_string());
    let c = card(&[&strong(&format!("Step {}", i + 2))]);
    let after: Vec<(&str, &str)> = Draft::triggers_after(&above)
        .iter()
        .map(|t| (*t, trigger_words(t)))
        .collect();
    let (d2, l, a, up) = (d.clone(), look.clone(), again.clone(), above.clone());
    c.append(&pick("If this happens next", &after, &s.on, move |v| {
        {
            let mut d = d2.borrow_mut();
            let s = &mut d.steps[i];
            let does = Draft::does_after(&up, v);
            s.on = v.into();
            s.value = if v == "at_once" {
                String::new()
            } else if s.value.is_empty() {
                "1".into()
            } else {
                s.value.clone()
            };
            if !does.contains(&s.does.as_str()) {
                s.does = does[0].into();
            }
        }
        l();
        a.draw();
    }));
    let typed = |label: &str, value: &str, minutes: bool| {
        let (b, e) = field(label, value, "", 8);
        let (d, l) = (d.clone(), look.clone());
        e.connect_changed(move |e| {
            {
                let mut d = d.borrow_mut();
                let Some(s) = d.steps.get_mut(i) else { return };
                *if minutes {
                    &mut s.minutes
                } else {
                    &mut s.value
                } = e.text().to_string();
            }
            l();
        });
        b
    };
    if s.on != "at_once" {
        c.append(&typed(
            if s.on == "losses" {
                "How many more"
            } else {
                "Percent"
            },
            &s.value,
            false,
        ));
    }
    let does: Vec<(&str, &str)> = Draft::does_after(&above, &s.on)
        .iter()
        .map(|k| (*k, does_words(k)))
        .collect();
    let (d2, l, a) = (d.clone(), look.clone(), again.clone());
    c.append(&pick("Do this", &does, &s.does, move |v| {
        {
            let mut d = d2.borrow_mut();
            d.steps[i].does = v.into();
            // What came after may not follow this any more.
            d.steps.truncate(i + 1);
        }
        l();
        a.draw();
    }));
    if s.does == "pause_minutes" {
        c.append(&typed("For how many minutes", &s.minutes, true));
    }
    let (d2, l, a) = (d.clone(), look.clone(), again.clone());
    c.append(&wrapped(&[&button("Remove this step", move || {
        d2.borrow_mut().steps.truncate(i);
        l();
        a.draw();
    })]));
    c
}

// ---- trade management ------------------------------------------------------------

pub fn management() -> gtk::Widget {
    let chosen = Rc::new(RefCell::new("here".to_string()));
    let c = chosen.clone();
    let body = live(
        move || {
            let d = &app().desk;
            let others: Vec<i64> = d.brand_accounts().iter().map(|a| a.id).collect();
            format!(
                "{} {} {others:?} {}",
                c.borrow(),
                d.now().map_or_else(
                    || format!("none {:?}", d.status().map(|s| s.title)),
                    |t| t.account.id
                ),
                d.signed_in()
            )
        },
        move || {
            let d = &app().desk;
            let others = if d.signed_in() {
                d.brand_accounts()
            } else {
                vec![]
            };
            let all = column(14);
            if !others.iter().any(|a| a.id.to_string() == *chosen.borrow()) {
                chosen.replace("here".into());
            }
            if !others.is_empty() {
                let mut from = vec![(
                    "here".to_string(),
                    d.active()
                        .map_or("The account in use on this computer".into(), |a| {
                            format!("{}, on this computer", a.name)
                        }),
                )];
                from.extend(others.iter().map(|o| {
                    (
                        o.id.to_string(),
                        format!(
                            "{}, {}: its saved copy for your other devices",
                            o.login, o.server
                        ),
                    )
                }));
                let c = chosen.clone();
                all.append(&pick("Account", &from, &chosen.borrow(), move |v| {
                    c.replace(v.into());
                    app().desk.look_soon();
                }));
            }
            if let Some(o) = others.iter().find(|a| a.id.to_string() == *chosen.borrow()) {
                all.append(&elsewhere(o.id, &o.login.to_string()));
                return all.upcast();
            }
            let Some(on) = d.now() else {
                all.append(&no_account(
                    "Breakeven, trailing and layering are set for each account.",
                ));
                return all.upcast();
            };
            all.append(&here(&on));
            if !on.account.paper() {
                all.append(&quiet("These are this computer’s own. A phone or another computer that trades the same account keeps its own copy, listed above when there is one."));
            }
            all.append(&small_accounts(&on));
            all.upcast()
        },
    );
    super::kit::page(&[
        &search(),
        &quiet("How open trades are looked after. Nothing here is on until you turn it on."),
        &body,
    ])
}

fn here(on: &Trading) -> gtk::Widget {
    let (d, o) = (app_desk(), on.clone());
    let on = on.clone();
    loaded(
        "your settings",
        move || d.0.core(&o, "GET", "/settings", None),
        move |v, again| {
            let on = on.clone();
            settings_form(v, again, move |edits| {
                let (d, on) = (app_desk(), on.clone());
                job(move || {
                    // Over the newest copy: what changed meanwhile is not put back.
                    let newest = d.0.core(&on, "GET", "/settings", None)?;
                    if !newest.is_object() {
                        return Err(
                            "The settings could not be read, so nothing was changed.".into()
                        );
                    }
                    let next = edits.over(&newest);
                    if let Some(p) = edits.problem(&next) {
                        return Err(p);
                    }
                    d.0.core(&on, "PUT", "/settings", Some(&next))?;
                    let armed = d.0.now().is_some_and(|t| t.state.armed);
                    let from = if armed {
                        "They apply from now on."
                    } else if on.account.paper() {
                        "They apply once trading is on again."
                    } else {
                        "They apply once the account is armed."
                    };
                    Ok(format!("Saved for {}. {from}", on.account.name))
                })
            })
        },
    )
}

fn elsewhere(id: i64, login: &str) -> gtk::Widget {
    let (d, login) = (app_desk(), login.to_string());
    let path = format!("/v1/accounts/{id}/config");
    let p = path.clone();
    loaded(
        "its settings",
        move || d.0.ask_hub("GET", &p, None).map(|v| v["config"].clone()),
        move |v, again| {
            let settings = v["settings"].clone();
            if int(&v, "version") == 0 || settings.as_object().is_none_or(serde_json::Map::is_empty)
            {
                return card(&[&text(&format!("{login} has no saved settings yet. Connect it once in the app that trades it; its settings then appear here."))]).upcast();
            }
            let (login, path) = (login.clone(), path.clone());
            settings_form(settings, again, move |edits| {
                let (d, login, path) = (app_desk(), login.clone(), path.clone());
                job(move || {
                    // A copy saved meanwhile by another device is read again.
                    for turn in 0..3 {
                        let v = d.0.ask_hub("GET", &path, None)?["config"].clone();
                        if !v["settings"].is_object() {
                            return Err(
                                "The settings could not be read, so nothing was changed.".into()
                            );
                        }
                        let next = edits.over(&v["settings"]);
                        if let Some(p) = edits.problem(&next) {
                            return Err(p);
                        }
                        match d.0.hub("PUT", &path, Some(&json!({ "base_version": v["version"], "settings": next, "source": "client" }))) {
                        Ok(_) => return Ok(format!("Saved for {login}. Your devices pick it up when they are next online.")),
                        Err(e) if e.code == 409 && turn < 2 => {}
                        Err(e) => return Err(d.0.words(&e)),
                    }
                    }
                    Err(
                        "Another device keeps changing these settings. Try again in a moment."
                            .into(),
                    )
                })
            })
        },
    )
}

/// The settings, with a Save that stays off until something was changed.
fn settings_form(
    stored: Value,
    again: &Reload,
    save: impl Fn(Edits) -> Job + 'static,
) -> gtk::Widget {
    let edits: Rc<RefCell<Edits>> = Rc::default();
    let stored = Rc::new(stored);
    let says = quiet("");
    let (e, s, a) = (edits.clone(), stored.clone(), again.clone());
    let w = says.clone();
    let go = work_then(
        "Save",
        move || {
            let e = e.borrow().clone();
            if let Some(p) = e.problem(&e.over(&s)) {
                w.set_text(&format!("▲ {p}"));
                return None;
            }
            Some(save(e))
        },
        // One that was not saved keeps what was typed.
        move |ok| {
            if ok {
                a();
            }
        },
    );
    go.add_css_class("suggested-action");
    go.set_sensitive(false);
    let (e, w, g) = (edits.clone(), says.clone(), go.clone());
    let changed = Rc::new(move |path: &str, v: Value| {
        e.borrow_mut().set(path, v);
        w.set_text("Not saved yet.");
        g.set_sensitive(true);
    });
    let fields = redrawn(move |again| {
        let now = edits.borrow().over(&stored);
        let all = column(14);
        for s in sections(&now) {
            all.append(&section(&s, &now, &changed, again));
        }
        all.upcast()
    });
    stack(14, &[&fields, &says, &wrapped(&[&go])]).upcast()
}

fn section(
    s: &Section,
    now: &Value,
    changed: &Rc<impl Fn(&str, Value) + 'static>,
    again: &Again,
) -> gtk::Box {
    // Its title is how the search finds it.
    let g = group(s.title, s.words);
    for set in &s.settings {
        let (path, c, a, redo) = (
            set.path.clone(),
            changed.clone(),
            again.clone(),
            reshapes(set),
        );
        match &set.kind {
            Kind::Amount { .. } => {
                let e = entry(set.label, &number(now, set).map(plain).unwrap_or_default());
                e.set_input_purpose(gtk::InputPurpose::Number);
                e.connect_changed(move |e| {
                    c(
                        &path,
                        money::typed(&e.text()).map_or(Value::Null, |v| json!(v)),
                    )
                });
                g.add(&e);
            }
            Kind::Choice(all) => {
                let p = Choice::new(set.label, all, &chosen(now, set));
                let s = set.clone();
                p.changed(move |v| {
                    c(&path, choice_value(&s, v));
                    if redo {
                        a.draw();
                    }
                });
                g.add(&p.row);
            }
            kind => {
                let t = Toggle::new(set.label, "", is_on(now, set));
                let optional = *kind == Kind::Optional;
                t.changed(move |on| {
                    c(
                        &path,
                        if !optional {
                            json!(on)
                        } else if on {
                            json!(0)
                        } else {
                            Value::Null
                        },
                    );
                    if redo {
                        a.draw();
                    }
                });
                g.add(&t.row);
            }
        }
    }
    stack(0, &[&g])
}

/// Strategies a small account may only run once its owner accepts the larger
/// share each trade risks.
fn small_accounts(on: &Trading) -> gtk::Box {
    let host = column(0);
    let (d, o, w, on) = (app_desk(), on.clone(), host.downgrade(), on.clone());
    work(
        move || d.0.core(&o, "GET", "/execution/low-account-override", None),
        move |r| {
            // Only an account that runs strategies has these.
            if let (Ok(v), Some(host)) = (r, w.upgrade()) {
                show_small(&host, &v, &on, false);
            }
        },
    );
    host
}

fn show_small(host: &gtk::Box, v: &Value, on: &Trading, accepted: bool) {
    clear(host);
    let all = list(v, "strategies");
    if all.is_empty() {
        return;
    }
    let accept = gtk::CheckButton::builder()
        .label("I accept the larger share of a small account each trade risks")
        .active(accepted)
        .build();
    let c = card(&[
        &heading("Small account strategies"),
        &quiet(&format!("Equity {} {}. These strategies are held back on an account this small unless you allow them.", json_text(v, "equity"), json_text(&v["account"], "currency"))),
        &accept,
    ]);
    for s in all {
        let (is, name, id) = (flag(s, "enabled"), json_text(s, "name"), json_text(s, "id"));
        let about = format!(
            "{}. Held back below {} {}. {}.",
            if flag(s, "eligible") {
                "Can be allowed"
            } else {
                "Not one that can be allowed"
            },
            json_text(s, "threshold_cash"),
            json_text(s, "currency"),
            if is { "✓ Allowed" } else { "Not allowed" }
        );
        let (o, a, account, h) = (
            on.clone(),
            accept.clone(),
            v["account"].clone(),
            host.downgrade(),
        );
        let press = button(if is { "Stop allowing" } else { "Allow" }, move || {
            let yes = a.is_active();
            if !is && !yes {
                return tell("Tick to say you accept it first.");
            }
            let body = json!({ "account": account, "strategy_id": id, "enabled": !is, "expected_enabled": is, "acknowledge": yes });
            let (d, on, o, h) = (app_desk(), o.clone(), o.clone(), h.clone());
            work(
                move || {
                    d.0.core(&on, "PUT", "/execution/low-account-override", Some(&body))
                },
                move |r| match r {
                    Ok(v) => {
                        if let Some(h) = h.upgrade() {
                            show_small(&h, &v, &o, yes);
                        }
                    }
                    Err(e) => problem(&e),
                },
            );
        });
        let press = usable(
            named(
                press,
                &format!("{} {name}", if is { "Stop allowing" } else { "Allow" }),
            ),
            is || flag(s, "eligible"),
        );
        c.append(&row(&two(&name, &about), &[&press]));
    }
    host.append(&c);
}

// ---- a prop firm's limits --------------------------------------------------------

pub fn guardian() -> gtk::Widget {
    let body = with_account(
        "The Guardian keeps an account inside a prop firm’s limits.",
        |on| {
            let (d, o, on) = (app_desk(), on.clone(), on.clone());
            let limits = loaded(
                "the Guardian",
                move || {
                    let guard = d.0.core(&o, "GET", "/propguard", None)?;
                    let presets = d.0.core(&o, "GET", "/propguard/presets", None)?;
                    Ok((guard, presets))
                },
                {
                    let on = on.clone();
                    move |(g, p), again| limits_of(&on, &g, &p, again)
                },
            );
            // The hub gives a paper account's limits to every device; an MT5 account's stay here.
            let here = quiet("These limits are kept on this computer. Set them on every device you trade this account from.");
            here.set_visible(!on.account.paper());
            let after = if on.account.paper() {
                "pauses new trades"
            } else {
                "disarms"
            };
            let close = button("Close everything…", orders::close_everything);
            let why = quiet("");
            let (c, w) = (close.clone(), why.clone());
            watch(&close, move |_, _| {
                let on = app().desk.now();
                let can = on
                    .as_ref()
                    .is_some_and(|on| on.state.transport_up && !on.account.view_only());
                c.set_sensitive(can);
                w.set_text(if can {
                    ""
                } else if on.is_some_and(|on| on.account.view_only()) {
                    "This account is view only."
                } else {
                    "The account is not connected right now."
                });
                w.set_visible(!can);
            });
            stack(
            14,
            &[
                &card(&[&heading("Prop firm limits"), &limits, &here]),
                &card(&[&heading("Close everything"), &text(&format!("Closes every trade at the market, cancels every waiting order and {after}. For when you need out now.")), &wrapped(&[&close]), &why]),
            ],
        )
        .upcast()
        },
    );
    super::kit::page(&[
        &search(),
        &quiet("Keeps an account inside a prop firm’s limits. Off until you pick your firm."),
        &body,
    ])
}

fn gauge(label: &str, used: f64, said: &str) -> gtk::Box {
    let bar = gtk::LevelBar::for_interval(0.0, 100.0);
    for name in ["low", "high", "full"] {
        bar.remove_offset_value(Some(name));
    }
    bar.set_value(used.clamp(0.0, 100.0));
    bar.update_property(&[gtk::accessible::Property::Label(&format!(
        "{label}: {said}"
    ))]);
    stack(4, &[&row(&text(label), &[&strong(said)]), &bar])
}

thread_local! {
    /// The best day already read, by account and limit, and when: a year of history is slow to read.
    static BEST_DAY: RefCell<Option<(String, String, i64)>> = const { RefCell::new(None) };
}

fn best_day(on: &Trading, rules: &Value) -> gtk::Label {
    let key = format!(
        "{}|{}|{}",
        on.account.id,
        num(rules, "consistency_cap_pct"),
        json_text(rules, "day_reset")
    );
    let line = text("");
    let known = BEST_DAY.with_borrow(|b| {
        b.as_ref()
            .filter(|b| b.0 == key && now_ms() - b.2 < 600_000)
            .map(|b| b.1.clone())
    });
    line.set_visible(known.as_ref().is_some_and(|k| !k.is_empty()));
    if let Some(known) = known {
        line.set_text(&known);
        return line;
    }
    // Marked as asked for, so the next redraw does not ask again.
    BEST_DAY.set(Some((key.clone(), String::new(), now_ms())));
    let (d, o, currency) = (app_desk(), on.clone(), on.state.currency.clone());
    let shown = line.downgrade();
    work(
        move || d.0.core(&o, "GET", "/propguard/best-day", None),
        move |read| {
            let said = match read {
                Ok(v) => {
                    guardian::best_day_words(&v["best_day"], |v| money::format(v, &currency, false))
                        .unwrap_or_default()
                }
                Err(_) => {
                    "Best day: not known, because the trade history could not be read.".into()
                }
            };
            BEST_DAY.with_borrow_mut(|b| {
                if let Some(b) = b.as_mut().filter(|b| b.0 == key) {
                    b.1 = said.clone();
                }
            });
            if let Some(line) = shown.upgrade() {
                line.set_visible(!said.is_empty());
                line.set_text(&said);
            }
        },
    );
    line
}

/// Limits in money for a firm with no preset.
fn own_limits(
    on: &Trading,
    rules: &Value,
    again: &Reload,
    editing: &Rc<Cell<bool>>,
) -> gtk::Widget {
    let own = flag(rules, "enabled") && rules["custom"].is_object();
    let (on, rules, again, touched) = (on.clone(), rules.clone(), again.clone(), editing.clone());
    let form = fold(
        if own {
            "✓ My own limits"
        } else {
            "My own limits"
        },
        move || {
            let all = column(10);
            all.append(&quiet("Copy these from your firm’s rules. Leave empty what it does not have. The best day only warns you: it never stops a trade."));
            let had = guardian::OwnLimits::of(&rules);
            let made = Rc::new(RefCell::new(had.clone()));
            let mark = touched.clone();
            let entry = {
                let (made, mark) = (made.clone(), mark.clone());
                move |label: &str,
                      value: &str,
                      hint: &str,
                      set: fn(&mut guardian::OwnLimits, String)| {
                    let (b, e) = field(label, value, hint, 16);
                    let (made, mark) = (made.clone(), mark.clone());
                    e.connect_changed(move |e| {
                        mark.set(true);
                        set(&mut made.borrow_mut(), e.text().to_string());
                    });
                    b
                }
            };
            all.append(&wrapped(&[
                &entry(guardian::START, &had.start, "", |o, v| o.start = v),
                &entry(guardian::DAILY, &had.daily, "No limit", |o, v| o.daily = v),
                &entry(guardian::TOTAL, &had.total, "No limit", |o, v| o.total = v),
            ]));
            let trail = gtk::CheckButton::with_label(
                "The lowest it may go moves up when a day ends on a new high",
            );
            trail.set_active(had.trail);
            let more = wrapped(&[
                &entry(guardian::LOCK, &had.lock, "", |o, v| o.lock = v),
                &entry(guardian::HIGH, &had.high, "", |o, v| o.high = v),
            ]);
            more.set_visible(had.trail);
            let (m, k, w) = (made.clone(), mark.clone(), more.clone());
            trail.connect_toggled(move |t| {
                k.set(true);
                m.borrow_mut().trail = t.is_active();
                w.set_visible(t.is_active());
            });
            all.append(&trail);
            all.append(&more);
            let (m, k) = (made.clone(), mark.clone());
            all.append(&wrapped(&[
                &entry(guardian::BEST, &had.best, "No limit", |o, v| o.best = v),
                &pick(
                    "The firm’s day starts at",
                    &guardian::RESETS,
                    &had.reset,
                    move |r| {
                        k.set(true);
                        m.borrow_mut().reset = r.into();
                    },
                ),
            ]));
            let (on, rules, again) = (on.clone(), rules.clone(), again.clone());
            all.append(&wrapped(&[&primary("Turn on my limits", move || {
                let sent = match made.borrow().build(&rules) {
                    Ok(sent) => sent,
                    Err(why) => return problem(&why),
                };
                let (d, on, a) = (app_desk(), on.clone(), again.clone());
                run(
                    job(move || {
                        d.0.core(&on, "PUT", "/propguard", Some(&sent))?;
                        Ok("Your limits are on. Orders that would break them are refused.".into())
                    }),
                    move |ok| {
                        if ok {
                            a();
                        }
                    },
                );
            })]));
            all.upcast()
        },
    );
    // Open, it waits for the trader rather than closing under them.
    let editing = editing.clone();
    form.connect_expanded_notify(move |e| editing.set(e.is_expanded()));
    form.upcast()
}

fn limits_of(on: &Trading, g: &Value, presets: &Value, again: &Reload) -> gtk::Widget {
    let (rules, status, presets) = (&g["rules"], &g["status"], list(presets, "presets"));
    let (active, name) = (flag(rules, "enabled"), json_text(rules, "preset_name"));
    let level = match json_text(status, "level").as_str() {
        "clear" => "✓ Within limits",
        "caution" => "▲ Close to a limit",
        "blocked" => "■ New trades are blocked",
        _ => "Not checked yet",
    };
    let all = stack(
        10,
        &[&strong(&if active {
            format!("{level}, using {name} limits.")
        } else {
            "Off. Pick your firm to turn it on.".into()
        })],
    );
    if active {
        let part = |label: &str, used: &str, left: &str| {
            let said = guardian::used_words(status, used, left, |v| {
                money::format(v, &on.state.currency, false)
            });
            gauge(label, num(status, used), &said)
        };
        all.append(&part(
            "Daily loss used",
            "daily_loss_used_pct",
            "daily_buffer_cash",
        ));
        all.append(&part(
            "Total drawdown used",
            "total_dd_used_pct",
            "total_buffer_cash",
        ));
        if let Some(floor) = num_opt(status, "floor") {
            let check = if flag(&rules["custom"], "trail_day_end") {
                " Check it against the figure your firm shows."
            } else {
                ""
            };
            all.append(&text(&format!(
                "The lowest this account may go today: {}.{check}",
                money::format(floor, &on.state.currency, false)
            )));
        }
        if flag(status, "custom_limits") && num(rules, "consistency_cap_pct") > 0.0 {
            all.append(&best_day(on, rules));
        }
        for why in words(status, "blocked_reasons") {
            all.append(&notice(&[&text(&format!("▲ {why}"))]));
        }
    }
    if presets.is_empty() {
        all.append(&quiet(
            "The firm limits are worked out from your balance, which is not known yet.",
        ));
    } else {
        let mut seen = BTreeSet::new();
        let keyed: Vec<(String, String, Value)> = presets
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let label = if flag(p, "enabled") {
                    json_text(p, "preset_name")
                } else {
                    "Off".into()
                };
                seen.insert(label.clone())
                    .then(|| (i.to_string(), label, (*p).clone()))
            })
            .collect();
        let chosen = keyed
            .iter()
            .find(|k| {
                if active {
                    k.1 == name
                } else {
                    !flag(&k.2, "enabled")
                }
            })
            .map_or(String::new(), |k| k.0.clone());
        let names: Vec<(&str, &str)> = keyed.iter().map(|k| (k.0.as_str(), k.1.as_str())).collect();
        let (c, a, k, on) = (chosen.clone(), again.clone(), keyed.clone(), on.clone());
        all.append(&chips(&names, &chosen, move |v| {
            let Some((_, label, p)) = k.iter().find(|k| k.0 == v && v != c).cloned() else {
                return;
            };
            let (d, on, a) = (app_desk(), on.clone(), a.clone());
            run(
                job(move || {
                    d.0.core(&on, "PUT", "/propguard", Some(&p))?;
                    Ok(if flag(&p, "enabled") {
                        format!("{label} limits are on. Orders that would break them are refused.")
                    } else {
                        "The Guardian is off.".into()
                    })
                }),
                move |_| a(),
            );
        }));
    }
    let editing = Rc::new(Cell::new(false));
    // An engine from before limits in money would ignore them, so they are not offered on one.
    if flag(status, "custom_limits") {
        all.append(&own_limits(on, rules, again, &editing));
    }
    let own = rules["custom"].is_object();
    let mut typed: Option<(gtk::Entry, String)> = None;
    if active && !own {
        let saved = guardian::saved(rules);
        let (start, entry) = field("Starting balance of the account", &saved, "Not set", 16);
        let (e, a, on, kept) = (entry.clone(), again.clone(), on.clone(), rules.clone());
        let save = button("Save starting balance", move || {
            let Some(balance) = guardian::balance(&e.text()) else {
                problem("Not saved. Enter the starting balance as a number above zero.");
                return;
            };
            let (d, on, a, mut next) = (app_desk(), on.clone(), a.clone(), kept.clone());
            next["initial_balance"] = json!(balance);
            run(
                job(move || {
                    d.0.core(&on, "PUT", "/propguard", Some(&next))?;
                    Ok("Starting balance saved. The limits now use it.".into())
                }),
                move |ok| {
                    if ok {
                        a();
                    }
                },
            );
        });
        save.set_valign(gtk::Align::End);
        all.append(&wrapped(&[&start, &save]));
        all.append(&quiet(guardian::START_HELP));
        typed = Some((entry, saved));
        let n = |k: &str| num_opt(rules, k).map_or("—".into(), plain);
        all.append(&quiet(&format!(
            "Loses at most {}% in a day and {}% in total, and risks at most {}% on a trade. Check these against your firm’s current rules.",
            n("max_daily_loss_pct"),
            n("max_total_drawdown_pct"),
            n("max_trade_risk_pct")
        )));
    }
    all.append(&quiet(guardian::MOVES));
    // The figures move with the account.
    let (a, w) = (again.clone(), all.downgrade());
    glib::timeout_add_seconds_local(15, move || match w.upgrade() {
        // Redrawing would throw away a starting balance that is being typed.
        Some(w)
            if w.is_mapped()
                && !editing.get()
                && !typed.as_ref().is_some_and(|(e, saved)| {
                    e.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN)
                        || e.text() != saved.as_str()
                }) =>
        {
            a();
            glib::ControlFlow::Break
        }
        Some(_) => glib::ControlFlow::Continue,
        None => glib::ControlFlow::Break,
    });
    all.upcast()
}
