//! Scripts: which are on the charts, the marketplace, and Pine Studio to
//! write, run and test one. A script draws; it places no orders by itself.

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
use super::chart::Chart;
use super::journal::curve;
use super::kit::*;
use crate::core::chart_view::View;
use crate::core::json::{flag, flag_or, int, list, num, seg, text as json_text, words};
use crate::core::markets::{seconds, Bar, TIMEFRAMES};
use crate::core::money::{plain, typed};
use crate::core::orders::{random_hex, uuid};
use crate::core::price_axis::feed_digits;
use crate::core::scripts::{
    self as core, hub_id, id_of, Input, Script, Shelf, AUDIENCES, IDEAS, MOST, STARTER, TIERS,
};
use crate::core::strategies;
use crate::core::training::GOLD_H1;

const INTRO: &str = "Scripts draw on your charts. They cannot place orders by themselves.";

// ---- the scripts on the charts ---------------------------------------------------

/// A marketplace script the member installed. The hub runs it, so its code is
/// never sent here.
#[derive(Clone)]
pub struct Installed {
    pub id: String,
    pub title: String,
    pub inputs: Value,
}

thread_local! {
    static VERSION: Cell<u64> = const { Cell::new(1) };
    /// Whose they are, and them. Nobody's is 0.
    static INSTALLED: RefCell<(i64, Vec<Installed>)> = const { RefCell::new((0, vec![])) };
}

/// Moves on whenever what the charts should draw changes.
pub fn version() -> u64 {
    follow_member();
    VERSION.with(Cell::get)
}

fn moved_on() {
    VERSION.with(|v| v.set(v.get() + 1));
}

pub fn shelf() -> Shelf {
    app().state.borrow().scripts.clone()
}

pub fn change<R>(f: impl FnOnce(&mut Shelf) -> R) -> R {
    let mut out = None;
    app().change(|s| out = Some(f(&mut s.scripts)));
    moved_on();
    out.expect("it ran just now")
}

/// The list was changed as a whole: by a saved view, or by another device.
pub fn replaced() {
    moved_on();
}

pub fn installed() -> Vec<Installed> {
    follow_member();
    INSTALLED.with(|i| i.borrow().1.clone())
}

fn member() -> i64 {
    app().desk.auth.user().map_or(0, |u| u.id)
}

/// Another member's scripts never stay on the charts.
fn follow_member() {
    let me = member();
    if INSTALLED.with(|i| i.borrow().0) == me {
        return;
    }
    INSTALLED.with(|i| i.replace((me, vec![])));
    moved_on();
    if me > 0 {
        refresh(|| {});
    }
}

fn read_installed(d: &crate::service::desk::Desk) -> Result<Vec<Installed>, String> {
    let v = d.ask_hub("GET", "/v1/scripts?scope=installed&q=", None)?;
    Ok(list(&v, "scripts")
        .into_iter()
        .take(MOST)
        .map(|s| {
            let id = int(s, "id");
            // One whose settings cannot be read is drawn at its usual ones.
            let inputs = d
                .ask_hub("GET", &format!("/v1/scripts/{id}"), None)
                .ok()
                .map(|o| o["install"].clone())
                .filter(Value::is_object);
            Installed {
                id: id_of(id),
                title: json_text(s, "name"),
                inputs: inputs.unwrap_or_else(|| json!({})),
            }
        })
        .collect())
}

fn refresh(then: impl FnOnce() + 'static) {
    let (d, me) = (app_desk(), member());
    work(
        move || read_installed(&d.0),
        move |r| {
            // Asked again when a script page opens.
            if let Ok(all) = r {
                if me == member() {
                    INSTALLED.with(|i| i.replace((me, all)));
                    moved_on();
                }
            }
            then();
        },
    );
}

/// Installs a marketplace script, or takes it off. One with a trial starts it
/// first when nothing else opens it.
fn install(d: &crate::service::desk::Desk, id: i64, on: bool) -> Result<(), String> {
    if !on {
        return d
            .ask_hub("DELETE", &format!("/v1/scripts/{id}/install"), None)
            .map(|_| ());
    }
    let v = d.ask_hub("GET", &format!("/v1/scripts/{id}"), None)?;
    let s = &v["script"];
    if !flag_or(s, "entitled", true) && int(s, "trial_days") > 0 {
        d.ask_hub("POST", &format!("/v1/scripts/{id}/trial"), Some(&json!({})))?;
    }
    d.ask_hub(
        "PUT",
        &format!("/v1/scripts/{id}/install"),
        Some(&json!({ "inputs": {} })),
    )
    .map(|_| ())
}

/// Something every chart draws. Its source is only here for the member's own.
#[derive(Clone)]
pub struct Drawn {
    pub id: String,
    pub title: String,
    pub source: Option<String>,
    pub inputs: Value,
}

pub fn to_draw() -> Vec<Drawn> {
    let own = shelf().on.into_iter().filter(|s| s.enabled).map(|s| Drawn {
        id: s.id,
        title: s.title,
        source: Some(s.source),
        inputs: s.inputs,
    });
    own.chain(installed().into_iter().map(|s| Drawn {
        id: s.id,
        title: s.title,
        source: None,
        inputs: s.inputs,
    }))
    .collect()
}

/// Works one out: here for the member's own, on the hub for an installed one.
pub fn answer(
    d: &crate::service::desk::Desk,
    s: &Drawn,
    symbol: &str,
    tf: &str,
    bars: &[Bar],
) -> Value {
    match (&s.source, hub_id(&s.id)) {
        (Some(source), _) => core::run(source, &s.inputs, symbol, tf, bars),
        (None, Some(id)) => match d.ask_hub(
            "POST",
            &format!("/v1/scripts/{id}/run"),
            Some(&core::request(None, &s.inputs, symbol, tf, bars)),
        ) {
            Ok(mut v) => v["result"].take(),
            Err(e) => json!({ "error": { "message": e } }),
        },
        _ => json!({ "error": { "message": "It could not be found." } }),
    }
}

/// Changes what one is set to, wherever it is kept.
pub fn set_inputs(id: &str, inputs: Value) {
    let Some(hub) = hub_id(id) else {
        return change(|s| s.set(id, inputs));
    };
    INSTALLED.with(|i| {
        i.borrow_mut()
            .1
            .iter_mut()
            .filter(|s| s.id == id)
            .for_each(|s| s.inputs = inputs.clone())
    });
    moved_on();
    let d = app_desk();
    run(
        job(move || {
            d.0.ask_hub(
                "PUT",
                &format!("/v1/scripts/{hub}/install"),
                Some(&json!({ "inputs": inputs })),
            )
            .map(|_| String::new())
        }),
        |_| {},
    );
}

/// Off every chart. The member's own stays with their scripts.
pub fn take_off(id: &str, title: &str, then: impl Fn() + 'static) {
    let title = title.to_string();
    let Some(hub) = hub_id(id) else {
        change(|s| s.take_off(id));
        return then();
    };
    let d = app_desk();
    run(
        job(move || install(&d.0, hub, false).map(|_| format!("{title} is off your charts."))),
        move |_| refresh(then),
    );
}

/// The settings a script asks for, side by side.
pub fn ask_inputs(all: &[Input], set: impl Fn(&str, Value) + 'static) -> gtk::Box {
    let (side, under, set) = (wrapped(&[]), column(4), Rc::new(set));
    for i in all {
        let (s, name) = (set.clone(), i.name.clone());
        if i.value.is_boolean() {
            let c = gtk::CheckButton::builder()
                .label(&i.name)
                .active(i.value == true)
                .build();
            c.connect_toggled(move |c| s(&name, json!(c.is_active())));
            under.append(&c);
        } else if !i.options.is_empty() {
            let mut o: Vec<(String, String)> =
                i.options.iter().map(|o| (o.clone(), o.clone())).collect();
            let now = i.words();
            if o.iter().all(|x| x.0 != now) {
                o.push((now.clone(), now.clone()));
            }
            side.append(&pick(&i.name, &o, &now, move |k| s(&name, json!(k))));
        } else {
            let (b, e) = field(&i.name, &i.words(), "", 10);
            let wrong = quiet("▲ It takes a number.");
            wrong.set_visible(false);
            b.append(&wrong);
            let i = i.clone();
            e.connect_changed(move |e| {
                let v = i.typed(&e.text());
                wrong.set_visible(v.is_none());
                if let Some(v) = v {
                    s(&name, v);
                }
            });
            side.append(&b);
        }
    }
    stack(8, &[&side, &under])
}

// ---- my scripts ------------------------------------------------------------------

pub fn page() -> gtk::Widget {
    let on_charts = redrawn(|a| on_charts(a).upcast());
    let saved = signed_in(
        "Sign in to see the scripts saved with your account and to install others.",
        || {
            let d = app_desk();
            let mine = loaded(
                "your saved scripts",
                move || d.0.ask_hub("GET", "/v1/scripts?scope=mine&q=", None),
                |v: Value, again| {
                    let c = card(&[&heading("Saved with your account"), &quiet("Scripts you published or keep on the hub. They can be shared with others.")]);
                    let all = list(&v, "scripts");
                    if all.is_empty() {
                        c.append(&text(
                            "None yet. Write a script, then choose “Save with my account”.",
                        ));
                    }
                    all.iter().for_each(|s| c.append(&saved_row(s, again)));
                    c.upcast()
                },
            );
            let d = app_desk();
            let examples = loaded(
                "the examples",
                move || d.0.ask_hub("GET", "/v1/scripts/examples", None),
                |v: Value, _| {
                    let all = list(&v, "pine_examples");
                    if all.is_empty() {
                        return column(0).upcast();
                    }
                    let c = card(&[&heading("Examples to start from")]);
                    for e in all {
                        let (name, source) = (json_text(e, "name"), json_text(e, "source"));
                        c.append(&row(
                            &two(&name, &json_text(e, "description")),
                            &[&named(
                                button("Open", move || begin(&source, false)),
                                &format!("Open the example {name}"),
                            )],
                        ));
                    }
                    c.upcast()
                },
            );
            stack(16, &[&mine, &examples]).upcast()
        },
    );
    super::kit::page(&[
        &quiet(INTRO),
        &wrapped(&[&primary("Write a script", || begin("", false))]),
        &on_charts,
        &saved,
    ])
}

fn on_charts(a: &Again) -> gtk::Box {
    let c = card(&[&heading("On your charts")]);
    let s = shelf();
    let own =
        s.on.iter()
            .map(|x| (x, true))
            .chain(s.off.iter().map(|x| (x, false)));
    let mut any = false;
    for (x, on) in own {
        any = true;
        let (id, title) = (x.id.clone(), x.title.clone());
        let i = id.clone();
        let edit = named(
            button("Edit", move || {
                app().go(&format!("/scripts/studio/own/{i}"))
            }),
            &format!("Edit {title}"),
        );
        let (i, g, whole) = (id.clone(), a.clone(), x.clone());
        let put = button(if on { "Take off" } else { "Add" }, move || {
            let r = change(|s| {
                if on {
                    s.take_off(&i);
                    return Ok(());
                }
                s.save(Script {
                    enabled: true,
                    ..whole.clone()
                })
            });
            if let Err(e) = r {
                problem(&e);
            }
            g.draw();
        });
        let (g, t) = (a.clone(), title.clone());
        let gone = button("Delete", move || {
            let (id, g) = (id.clone(), g.clone());
            ask(
                &format!("Delete {t}?"),
                "Its code is deleted from this computer. This cannot be undone.",
                "Delete",
                true,
                move || {
                    change(|s| s.delete(&id));
                    g.draw();
                },
            );
        });
        let about = match (on, x.enabled) {
            (true, true) => "Yours. On every chart",
            (true, false) => "Yours. On the charts, hidden",
            _ => "Yours. Not on the charts",
        };
        c.append(&row(
            &two(&title, about),
            &[
                &edit,
                &named(
                    put,
                    &format!("{} {title}", if on { "Take off" } else { "Add" }),
                ),
                &named(gone, &format!("Delete {title}")),
            ],
        ));
    }
    for x in installed() {
        any = true;
        let g = a.clone();
        let (id, title) = (x.id.clone(), x.title.clone());
        let off = button("Take off", move || {
            let g = g.clone();
            take_off(&id, &title, move || g.draw());
        });
        c.append(&row(
            &two(&x.title, "Installed from the marketplace"),
            &[&named(off, &format!("Take {} off the charts", x.title))],
        ));
    }
    if !any {
        c.append(&text(
            "None yet. Write one, or add one from the marketplace.",
        ));
    }
    c
}

fn saved_row(s: &Value, again: &Reload) -> gtk::Box {
    let (id, name) = (int(s, "id"), json_text(s, "name"));
    let edit = named(
        button("Edit", move || app().go(&format!("/scripts/studio/{id}"))),
        &format!("Edit {name}"),
    );
    let (n, again) = (name.clone(), again.clone());
    let gone = button("Delete", move || {
        let (n, again) = (n.clone(), again.clone());
        ask(
            &format!("Delete {n}?"),
            "Members who installed it lose it too. This cannot be undone.",
            "Delete",
            true,
            move || {
                let (d, n, again) = (app_desk(), n.clone(), again.clone());
                run(
                    job(move || {
                        d.0.ask_hub("DELETE", &format!("/v1/scripts/{id}"), None)
                            .map(|_| format!("{n} is deleted."))
                    }),
                    move |_| {
                        again();
                        refresh(|| {});
                    },
                );
            },
        );
    });
    let about = format!(
        "{}. Version {}. Seen by: {}. {}.",
        core::kind(s),
        int(s, "version"),
        core::audience(&json_text(s, "visibility")),
        core::tier(s)
    );
    row(
        &two(&name, &about),
        &[&edit, &named(gone, &format!("Delete {name}"))],
    )
}

// ---- the marketplace -------------------------------------------------------------

#[derive(Clone)]
struct Wanted {
    query: String,
    kind: String,
    sort: String,
    checked: bool,
}

pub fn market() -> gtk::Widget {
    let body = signed_in("The marketplace shows here once you are signed in.", || {
        let want = Rc::new(RefCell::new(Wanted {
            query: String::new(),
            kind: String::new(),
            sort: "trending".into(),
            checked: false,
        }));
        let found = {
            let want = want.clone();
            redrawn(move |a| found(&want.borrow().clone(), a))
        };
        // The list is read again once the typing stops.
        let turn = Rc::new(Cell::new(0));
        let again = {
            let (found, turn) = (found.downgrade(), turn.clone());
            let want = want.clone();
            Rc::new(move |wait: u64| {
                turn.set(turn.get() + 1);
                let (mine, turn, found, want) =
                    (turn.get(), turn.clone(), found.clone(), want.clone());
                glib::timeout_add_local_once(Duration::from_millis(wait), move || {
                    if let Some(host) = found.upgrade().filter(|_| turn.get() == mine) {
                        clear(&host);
                        let w = want.clone();
                        host.append(&redrawn(move |a| self::found(&w.borrow().clone(), a)));
                    }
                });
            })
        };
        let (search_box, search) =
            field("Search the marketplace", "", "Name, or what it draws", 28);
        let (w, g) = (want.clone(), again.clone());
        search.connect_changed(move |e| {
            w.borrow_mut().query = e.text().trim().to_string();
            g(350);
        });
        let (w, g) = (want.clone(), again.clone());
        let kinds = pick(
            "Kind",
            &[
                ("", "All"),
                ("indicator", "Indicators"),
                ("strategy", "Strategies"),
            ],
            "",
            move |k| {
                w.borrow_mut().kind = k.into();
                g(0);
            },
        );
        let (w, g) = (want.clone(), again.clone());
        let sort = pick(
            "In order of",
            &[
                ("trending", "Most popular"),
                ("top_rated", "Best rated"),
                ("newest", "Newest"),
            ],
            "trending",
            move |k| {
                w.borrow_mut().sort = k.into();
                g(0);
            },
        );
        let c = gtk::CheckButton::with_label("Only scripts with a checked test");
        c.connect_toggled(move |c| {
            want.borrow_mut().checked = c.is_active();
            again(0);
        });
        stack(12, &[&wrapped(&[&search_box, &kinds, &sort]), &c, &found]).upcast()
    });
    super::kit::page(&[&quiet(INTRO), &body])
}

fn found(want: &Wanted, _: &Again) -> gtk::Widget {
    let mut path = format!(
        "/v1/scripts/marketplace?q={}&sort={}",
        seg(&want.query),
        want.sort
    );
    if !want.kind.is_empty() {
        path += &format!("&kind={}", want.kind);
    }
    if want.checked {
        path += "&verified_only=true";
    }
    let (d, all) = (
        app_desk(),
        want.query.is_empty() && want.kind.is_empty() && !want.checked,
    );
    loaded(
        "the marketplace",
        move || d.0.ask_hub("GET", &path, None),
        move |v: Value, again| {
            let found = list(&v, "scripts");
            if found.is_empty() {
                return text(if all {
                    "Nothing is published yet. Yours can be the first."
                } else {
                    "No script matches. Try fewer words, or show all."
                })
                .upcast();
            }
            let b = column(12);
            found.iter().for_each(|s| b.append(&offer(s, again)));
            b.upcast()
        },
    )
}

fn offer(s: &Value, again: &Reload) -> gtk::Box {
    let (id, name, on) = (int(s, "id"), json_text(s, "name"), flag(s, "installed"));
    let trial = if flag_or(s, "entitled", true) {
        0
    } else {
        int(s, "trial_days")
    };
    let label = match (on, trial > 0) {
        (true, _) => "Take off my charts",
        (_, true) => "Try it on my charts",
        _ => "Add to my charts",
    };
    let (n, g) = (name.clone(), again.clone());
    let act = work_then(
        label,
        move || {
            let (d, n) = (app_desk(), n.clone());
            Some(job(move || {
                install(&d.0, id, !on).map(|_| {
                    if on {
                        format!("{n} is off your charts.")
                    } else {
                        format!("{n} is on your charts.")
                    }
                })
            }))
        },
        move |ok| {
            if ok {
                g();
                refresh(|| {});
            }
        },
    );
    if !on {
        act.add_css_class("suggested-action");
    }
    let mut about = format!(
        "By {}. {}. {}.",
        json_text(&s["owner"], "name"),
        core::kind(s),
        core::tier(s)
    );
    if trial > 0 {
        about += &format!(" {trial} days to try it.");
    }
    let c = card(&[&row(
        &two(&name, &about),
        &[&named(act, &format!("{label}: {name}"))],
    )]);
    for words in [json_text(s, "description")] {
        if !words.is_empty() {
            c.append(&text(&words));
        }
    }
    let standing = core::standing(s);
    if !standing.is_empty() {
        c.append(&quiet(&standing));
    }
    let again = again.clone();
    c.append(&fold("More about it", move || {
        let (d, name, again) = (app_desk(), name.clone(), again.clone());
        loaded(
            "this script",
            move || d.0.ask_hub("GET", &format!("/v1/scripts/{id}"), None),
            move |v: Value, _| about_it(&v, id, &name, &again).upcast(),
        )
    }));
    c
}

fn about_it(v: &Value, id: i64, name: &str, again: &Reload) -> gtk::Box {
    let (s, source) = (&v["script"], json_text(v, "source"));
    let b = column(10);
    if source.is_empty() {
        b.append(&quiet(
            "Its author keeps the code hidden. It still runs on your charts.",
        ));
    } else {
        let (scroll, code) = editor(&source, false);
        let versions: Vec<(String, String)> = list(v, "versions")
            .into_iter()
            .map(|x| {
                (
                    json_text(x, "version"),
                    format!(
                        "{}, {}",
                        json_text(x, "version"),
                        when(int(x, "created_ms") / 1000)
                    ),
                )
            })
            .collect();
        if versions.len() > 1 {
            b.append(&wrapped(&[&pick(
                "Version",
                &versions,
                &json_text(s, "version"),
                move |n| {
                    let (d, path, code) = (
                        app_desk(),
                        format!("/v1/scripts/{id}/versions/{}", seg(n)),
                        code.clone(),
                    );
                    work(
                        move || d.0.ask_hub("GET", &path, None),
                        move |r| match r {
                            Ok(v) => code.buffer().set_text(&json_text(&v, "source")),
                            Err(e) => problem(&format!("That version did not open. {e}")),
                        },
                    );
                },
            )]));
        }
        b.append(&scroll);
        let n = name.to_string();
        b.append(&wrapped(&[&named(
            button("Make my own copy", move || {
                let d = app_desk();
                work(
                    move || {
                        d.0.ask_hub("POST", &format!("/v1/scripts/{id}/fork"), Some(&json!({})))
                    },
                    |r| match r {
                        Ok(v) => app().go(&format!("/scripts/studio/{}", int(&v["script"], "id"))),
                        Err(e) => problem(&e),
                    },
                );
            }),
            &format!("Make my own copy of {n}"),
        )]));
    }
    if flag(s, "mine") {
        b.append(&wrapped(&[&named(
            button("Edit", move || app().go(&format!("/scripts/studio/{id}"))),
            &format!("Edit {name}"),
        )]));
        return b;
    }
    let stars = Rc::new(RefCell::new("5".to_string()));
    let (words_box, said) = field("Your words about it, if you like", "", "", 32);
    let of: Vec<(String, String)> = (1..=5)
        .rev()
        .map(|n| (n.to_string(), format!("{n} out of 5")))
        .collect();
    let x = stars.clone();
    let rate = pick("Your rating", &of, "5", move |k| {
        x.replace(k.into());
    });
    let (n, g) = (name.to_string(), again.clone());
    let boost = work_button(
        "Boost it",
        move || {
            let (d, n) = (app_desk(), n.clone());
            let body = json!({ "rating": stars.borrow().parse::<i64>().unwrap_or(5), "review": said.text().trim() });
            Some(job(move || {
                d.0.ask_hub("POST", &format!("/v1/scripts/{id}/boost"), Some(&body))
                    .map(|_| format!("You boosted {n}."))
            }))
        },
        move || g(),
    );
    let g = again.clone();
    let back = work_button(
        "Take back my boost",
        move || {
            let d = app_desk();
            Some(job(move || {
                d.0.ask_hub("DELETE", &format!("/v1/scripts/{id}/boost"), None)
                    .map(|_| "Your boost is taken back.".into())
            }))
        },
        move || g(),
    );
    b.append(&wrapped(&[
        &rate,
        &words_box,
        &named(boost, &format!("Boost {name}")),
        &back,
    ]));
    b
}

// ---- Pine Studio -----------------------------------------------------------------

thread_local! {
    /// What was typed and not saved, by script, so opening another page does not lose it.
    static UNSAVED: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    static BEGIN: RefCell<Option<(String, bool)>> = const { RefCell::new(None) };
}

/// Opens a new script with this code in it. A lesson's runs on recorded
/// candles, so everyone sees the same.
pub fn begin(source: &str, practice: bool) {
    if !source.is_empty() {
        BEGIN.with(|b| b.replace(Some((source.into(), practice))));
    }
    app().go("/scripts/studio");
}

/// Room for code: every letter the same width, and lines are not wrapped.
fn editor(source: &str, change: bool) -> (gtk::Frame, gtk::TextView) {
    let v = gtk::TextView::builder()
        .monospace(true)
        .editable(change)
        .wrap_mode(gtk::WrapMode::None)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(8)
        .right_margin(8)
        .build();
    v.buffer().set_text(source);
    v.update_property(&[gtk::accessible::Property::Label(if change {
        "The script’s code, to edit"
    } else {
        "The script’s code"
    })]);
    let s = gtk::ScrolledWindow::builder()
        .min_content_height(if change { 360 } else { 220 })
        .child(&v)
        .build();
    (gtk::Frame::builder().child(&s).build(), v)
}

struct Studio {
    key: String,
    hub: i64,
    practice: bool,
    code: gtk::TextView,
    says: gtk::Label,
    inputs: gtk::Box,
    result: gtk::Box,
    chart: Rc<Chart>,
    drawn: gtk::Box,
    values: RefCell<Value>,
    symbol: RefCell<String>,
    tf: RefCell<String>,
    id: RefCell<String>,
    kept: RefCell<String>,
    title: RefCell<String>,
    along: Cell<bool>,
    balance: Cell<f64>,
    spread: Cell<f64>,
    busy: Cell<bool>,
}

/// `which`: nothing for a new one, "own/<id>" for one on this computer, or its
/// number on the hub.
pub fn studio(which: &str) -> gtk::Widget {
    let intro = quiet("Write a script, or say what you want and have it written. For learning and testing only: a script and its test can both be wrong.");
    let back = wrapped(&[&link("‹ My scripts", || app().go("/scripts"))]);
    let body: gtk::Widget = if let Some(id) = which.strip_prefix("own/") {
        match shelf().find(id).cloned() {
            Some(s) => {
                let (inputs, title) = (s.inputs.clone(), s.title.clone());
                build(&s.id.clone(), 0, &s.source, false, inputs, &title, None).upcast()
            }
            None => card(&[&text("▲ That script is no longer on this computer.")]).upcast(),
        }
    } else if let Ok(hub) = which.parse::<i64>() {
        signed_in(
            "Sign in to open a script saved with your account.",
            move || {
                let d = app_desk();
                loaded(
                    "the script",
                    move || d.0.ask_hub("GET", &format!("/v1/scripts/{hub}"), None),
                    move |v: Value, _| {
                        let s = &v["script"];
                        let source = json_text(&v, "source");
                        if !flag(s, "mine") || source.is_empty() {
                            return card(&[&text("▲ Only a script’s author can edit it. Open it in the marketplace to make your own copy.")]).upcast();
                        }
                        build(
                            "",
                            hub,
                            &source,
                            false,
                            json!({}),
                            &json_text(s, "name"),
                            Some(s.clone()),
                        )
                        .upcast()
                    },
                )
            },
        )
    } else {
        let (source, practice) = BEGIN.with(|b| b.take()).unwrap_or_default();
        let begun = !source.is_empty();
        if begun && !practice {
            UNSAVED.with(|u| u.borrow_mut().insert("0".into(), source.clone()));
        }
        build(
            "",
            0,
            if begun { &source } else { STARTER },
            practice,
            json!({}),
            "",
            None,
        )
        .upcast()
    };
    super::kit::page(&[&back, &intro, &body])
}

fn build(
    own: &str,
    hub: i64,
    kept: &str,
    practice: bool,
    values: Value,
    title: &str,
    about: Option<Value>,
) -> gtk::Box {
    let key = if own.is_empty() {
        hub.to_string()
    } else {
        own.to_string()
    };
    let typed_before = if practice {
        None
    } else {
        UNSAVED.with(|u| u.borrow().get(&key).cloned())
    };
    let (frame, code) = editor(typed_before.as_deref().unwrap_or(kept), true);
    let says = text("");
    says.set_selectable(true);
    says.set_accessible_role(gtk::AccessibleRole::Status);
    let chart = Chart::new();
    chart.area.set_height_request(340);
    chart
        .area
        .update_property(&[gtk::accessible::Property::Label("What the script draws")]);
    let drawn = card(&[&chart.area]);
    drawn.set_visible(false);
    let (symbol, tf) = if practice {
        ("XAUUSD".to_string(), "H1".to_string())
    } else {
        let a = app();
        let s = a.state.borrow();
        (s.panes[0].symbol.clone(), s.panes[0].timeframe.clone())
    };
    let s = Rc::new(Studio {
        key: key.clone(),
        hub,
        practice,
        code: code.clone(),
        says: says.clone(),
        inputs: column(8),
        result: column(12),
        chart,
        drawn: drawn.clone(),
        values: RefCell::new(values),
        symbol: RefCell::new(symbol.clone()),
        tf: RefCell::new(tf.clone()),
        id: RefCell::new(own.into()),
        kept: RefCell::new(kept.into()),
        title: RefCell::new(title.into()),
        along: Cell::new(true),
        balance: Cell::new(10_000.0),
        spread: Cell::new(0.25),
        busy: Cell::new(false),
    });
    let x = Rc::downgrade(&s);
    code.buffer().connect_changed(move |_| {
        let Some(s) = x.upgrade().filter(|s| !s.practice) else {
            return;
        };
        let now = s.source();
        UNSAVED.with(|u| {
            if now == *s.kept.borrow() {
                u.borrow_mut().remove(&s.key)
            } else {
                u.borrow_mut().insert(s.key.clone(), now)
            }
        });
    });

    let (market_box, market) = field("Market", &symbol, "", 12);
    market.set_sensitive(!practice);
    let x = s.clone();
    market.connect_changed(move |e| {
        x.symbol.replace(e.text().trim().to_uppercase());
    });
    let frames: Vec<(&str, &str)> = TIMEFRAMES.iter().map(|t| (*t, *t)).collect();
    let x = s.clone();
    let frame_box = pick("Timeframe", &frames, &tf, move |t| {
        x.tf.replace(t.into());
    });
    frame_box.set_sensitive(!practice);

    let all = column(14);
    if practice {
        all.append(&notice(&[&text("A lesson: it runs on recorded gold candles, one hour each. Run it, change a number, and run it again.")]));
    }
    all.append(&s.describe());
    all.append(&frame);
    all.append(&s.inputs);
    all.append(&wrapped(&[&market_box, &frame_box]));
    let on = |label: &str, main: bool, f: fn(&Rc<Studio>)| {
        let x = s.clone();
        if main {
            primary(label, move || f(&x))
        } else {
            button(label, move || f(&x))
        }
    };
    let feet = wrapped(&[
        &on("Run it", true, Studio::run_it),
        &on("Test it", false, Studio::test_it),
    ]);
    if !practice {
        feet.append(&on(
            if own.is_empty() {
                "Add to my charts"
            } else {
                "Update on my charts"
            },
            false,
            Studio::add_it,
        ));
        feet.append(&on("Use as a strategy", false, Studio::as_strategy));
    }
    all.append(&feet);
    all.append(&says);
    all.append(&s.result);
    all.append(&drawn);
    all.append(&s.test_settings());
    if !practice {
        all.append(&s.publish(about));
    }
    all
}

type Ran = (Value, Vec<Bar>);

impl Studio {
    fn source(&self) -> String {
        written(&self.code)
    }

    fn say(&self, s: &str) {
        self.says.set_text(s);
    }

    /// Runs it on the candles chosen, draws it, and hands over what came back.
    fn draw(self: &Rc<Self>, waiting: &str, then: impl FnOnce(&Rc<Self>, Ran) + 'static) {
        if self.busy.replace(true) {
            return;
        }
        self.say(waiting);
        let (d, me) = (app_desk(), self.clone());
        let (symbol, tf, source, values, practice) = (
            self.symbol.borrow().clone(),
            self.tf.borrow().clone(),
            self.source(),
            self.values.borrow().clone(),
            self.practice,
        );
        work(
            move || -> Result<Ran, String> {
                if symbol.is_empty() {
                    return Err("Choose a market first.".into());
                }
                let bars = if practice {
                    GOLD_H1.to_vec()
                } else {
                    d.0.bars(&symbol, &tf, 1500, None)?
                };
                if bars.len() <= 20 {
                    return Err(format!("There are not enough candles for {symbol} yet."));
                }
                Ok((core::run(&source, &values, &symbol, &tf, &bars), bars))
            },
            move |r| {
                me.busy.set(false);
                let (answer, bars) = match r {
                    Ok(r) => r,
                    Err(e) => return me.say(&format!("▲ {e}")),
                };
                me.show_inputs(&answer);
                if let Some(e) = core::problem_in(&answer) {
                    return me.say(&format!("▲ {e}"));
                }
                let title = json_text(&answer, "title");
                let v = View {
                    volume: "off".into(),
                    levels: false,
                    ..View::default()
                };
                let last: Vec<f64> = bars
                    .iter()
                    .rev()
                    .take(200)
                    .flat_map(|b| [b.open, b.high, b.low, b.close])
                    .collect();
                me.chart.set_view(&v);
                me.chart.set_bars(
                    bars.clone(),
                    seconds(&me.tf.borrow()),
                    feed_digits(&last),
                    true,
                );
                me.chart.set_scripts(vec![(
                    "studio".into(),
                    title.clone(),
                    Rc::new(answer.clone()),
                )]);
                me.drawn.set_visible(true);
                me.title.replace(title);
                then(&me, (answer, bars));
            },
        );
    }

    /// The script's own settings, once a run has said what they are.
    fn show_inputs(self: &Rc<Self>, answer: &Value) {
        let all = core::inputs(answer, &self.values.borrow());
        clear(&self.inputs);
        if all.is_empty() {
            return;
        }
        let me = Rc::downgrade(self);
        self.inputs.append(&quiet(
            "The script’s settings. Run it again after a change.",
        ));
        self.inputs.append(&ask_inputs(&all, move |name, v| {
            if let Some(me) = me.upgrade() {
                me.values.borrow_mut()[name] = v;
            }
        }));
    }

    fn run_it(self: &Rc<Self>) {
        self.draw("Running…", |me, (answer, bars)| {
            let said = format!("✓ It runs. {} on {} {}, {} candles. {}", me.title.borrow(), me.symbol.borrow(), me.tf.borrow(), bars.len(), core::repaints(&answer));
            me.say(&said);
            if !me.practice || !app().desk.signed_in() {
                return;
            }
            let (d, me2) = (app_desk(), me.clone());
            let body = json!({ "passed": true, "score_pct": 100, "summary": format!("Ran {}", me.title.borrow()), "max_risk_pct": 0 });
            work(move || d.0.ask_hub("POST", &format!("/v1/training/drills/{}/submit", seg(crate::core::training::SCRIPT_ID)), Some(&body)), move |r| {
                if let Err(e) = r {
                    me2.say(&format!("{said} This was not added to your training record: {e}"));
                }
            });
        });
    }

    fn test_it(self: &Rc<Self>) {
        self.draw("Testing…", |me, (answer, bars)| {
            if !core::is_strategy(&answer) {
                clear(&me.result);
                return me.say("This script only draws, so there are no trades to test. A script that starts with strategy(…) can be tested.");
            }
            me.busy.set(true);
            let me = me.clone();
            let (symbol, tf, source, values) = (me.symbol.borrow().clone(), me.tf.borrow().clone(), me.source(), me.values.borrow().clone());
            let (along, balance, spread, n) = (me.along.get(), me.balance.get(), me.spread.get(), bars.len());
            work(move || core::backtest(&source, &values, &symbol, &tf, &bars, along, balance, spread), move |r| {
                me.busy.set(false);
                clear(&me.result);
                if let Some(e) = core::problem_in(&r["chart"]) {
                    return me.say(&format!("▲ {e}"));
                }
                if !r["report"].is_object() {
                    return me.say("▲ The test gave no result.");
                }
                me.result.append(&me.report(&r, &answer, n));
                me.say("The test is done.");
            });
        });
    }

    fn report(&self, r: &Value, answer: &Value, candles: usize) -> gtk::Box {
        let rep = &r["report"];
        let c = card(&[
            &heading(&format!(
                "Test on {} {}, {candles} candles",
                self.symbol.borrow(),
                self.tf.borrow()
            )),
            &figures(&core::figures(rep)),
        ]);
        let line = core::equity(rep);
        if line.len() > 1 {
            c.append(&curve(line, "The balance through the test"));
        }
        c.append(&quiet(&core::repaints(answer)));
        let x = &r["excursions"];
        if x.is_object() {
            c.append(&quiet(&format!(
                "Before closing, trades moved {:.2} times as far for you as against you. Nine in ten winners never went more than {:.2}% against you, and half the trades reached {:.2}% in profit.",
                num(x, "edge_ratio"),
                num(x, "suggested_stop_mae_p90_pct").abs(),
                num(x, "suggested_tp_mfe_p50_pct")
            )));
        }
        c.append(&quiet(if self.along.get() {
            "Filled along each candle’s likely path, with the spread below."
        } else {
            "Filled on whole candles, with the spread below. Real fills are usually worse."
        }));
        c
    }

    fn test_settings(self: &Rc<Self>) -> gtk::Expander {
        let me = self.clone();
        fold("How it is tested", move || {
            let x = me.clone();
            let fills = pick(
                "Fills",
                &[("path", "Along the price path"), ("bars", "Whole candles")],
                if me.along.get() { "path" } else { "bars" },
                move |k| x.along.set(k == "path"),
            );
            let number = |label: &str, now: f64, low: f64, set: fn(&Studio, f64)| {
                let (b, e) = field(label, &plain(now), "", 12);
                let x = me.clone();
                e.connect_changed(move |e| {
                    if let Some(v) = typed(&e.text()).filter(|v| *v >= low) {
                        set(&x, v);
                    }
                });
                b
            };
            wrapped(&[
                &fills,
                &number("Start balance", me.balance.get(), 1.0, |s, v| {
                    s.balance.set(v)
                }),
                &number("Spread, in price", me.spread.get(), 0.0, |s, v| {
                    s.spread.set(v)
                }),
            ])
            .upcast()
        })
    }

    fn add_it(self: &Rc<Self>) {
        self.draw("Running…", |me, (answer, _)| {
            let (title, source) = (me.title.borrow().clone(), me.source());
            let mut id = me.id.borrow().clone();
            let new = id.is_empty();
            if new {
                id = core::id_for(&title, &random_hex(4));
            }
            let had = shelf().find(&id).cloned();
            let s = Script { id, title: title.clone(), source: source.clone(), inputs: me.values.borrow().clone(), enabled: true, overlay: flag_or(&answer, "overlay", true) };
            let (me2, known) = (me.clone(), had.is_some());
            let put = move || {
                let (id, title, source) = (s.id.clone(), s.title.clone(), s.source.clone());
                if let Err(e) = change(|x| x.save(s.clone())) {
                    return me2.say(&format!("▲ {e}"));
                }
                UNSAVED.with(|u| u.borrow_mut().remove(&me2.key));
                me2.id.replace(id);
                me2.kept.replace(source);
                me2.say(&format!("✓ {title} is {} your charts.", if known { "updated on" } else { "on" }));
            };
            match had.filter(|h| new && h.source != source) {
                Some(h) => ask(
                    &format!("Replace {}?", h.title),
                    "You already have a script with this name. Its code is replaced by this one. To keep both, give this one another name in its first line.",
                    "Replace it",
                    true,
                    put,
                ),
                None => put(),
            }
        });
    }

    fn as_strategy(self: &Rc<Self>) {
        let Some(on) = app().desk.now() else {
            return self.say("▲ Connect an account first: a strategy runs in its engine.");
        };
        self.draw("Running…", move |me, (answer, _)| {
            if !core::is_strategy(&answer) {
                return me.say("▲ This script only draws. One that starts with strategy(…) and enters trades can be used as a strategy.");
            }
            me.say("");
            let (title, symbol, tf) = (me.title.borrow().clone(), me.symbol.borrow().clone(), me.tf.borrow().clone());
            let real = on.state.broker_symbol(&symbol).unwrap_or_else(|| symbol.clone());
            let s = core::as_strategy(&format!("pine-{}", uuid()), &title, &me.source(), &me.values.borrow(), &real, &tf);
            let body = format!(
                "It is added to {}’s strategies, on {symbol} {tf}. It only tells you when it finds a setup. It places nothing unless you change that on the Strategies page.",
                on.account.name
            );
            let (me, on) = (me.clone(), on.clone());
            ask(&format!("Watch {symbol} with {title}?"), &body, "Add it", false, move || {
                let (d, o, s, me) = (app_desk(), on.clone(), s.clone(), me.clone());
                let said = format!("✓ {title} now watches {symbol} {tf} on {}. It only tells you.", on.account.name);
                work(
                    move || {
                        let r = d.0.core(&o, "POST", "/strategies/check", Some(&s))?;
                        if !flag(&r, "ok") {
                            return Err(json_text(&r, "problem"));
                        }
                        d.0.change_settings(&o, |x| strategies::put(x, &s)).map(|_| ())
                    },
                    move |r| me.say(&r.map_or_else(|e| format!("▲ Not added. {e}"), |()| said)),
                );
            });
        });
    }

    fn describe(self: &Rc<Self>) -> gtk::Expander {
        let me = self.clone();
        fold("Describe it and have it written", move || {
            let (want_box, want) = field(
                "Say what you want",
                "",
                "Example: buy when price breaks the last 20 candles’ high",
                48,
            );
            let ideas = wrapped(&[]);
            for (label, wish) in IDEAS {
                let e = want.clone();
                ideas.append(&button(label, move || e.set_text(wish)));
            }
            let change =
                gtk::CheckButton::with_label("Change the script below instead of starting again");
            let summary = column(2);
            let (me, c, sum) = (me.clone(), change.clone(), summary.clone());
            let write = primary("Write it", move || {
                let wish = want.text().trim().to_string();
                if wish.is_empty() {
                    return me.say("▲ Say what the script should do.");
                }
                if !app().desk.signed_in() {
                    return me.say("▲ Sign in first: the hub writes the script.");
                }
                if me.busy.replace(true) {
                    return;
                }
                me.say("Writing…");
                let mut body = json!({ "prompt": wish });
                if c.is_active() {
                    body["current_source"] = json!(me.source());
                }
                let (d, me, sum) = (app_desk(), me.clone(), sum.clone());
                work(
                    move || d.0.ask_hub("POST", "/v1/pine/generate", Some(&body)),
                    move |r| {
                        me.busy.set(false);
                        let v = match r {
                            Ok(v) => v,
                            Err(e) => return me.say(&format!("▲ {e}")),
                        };
                        let source = json_text(&v, "source");
                        if source.trim().is_empty() {
                            return me.say("▲ No script came back. Say it another way.");
                        }
                        me.code.buffer().set_text(&source);
                        me.values.replace(json!({}));
                        clear(&me.inputs);
                        clear(&sum);
                        words(&v, "summary")
                            .iter()
                            .for_each(|w| sum.append(&quiet(&format!("• {w}"))));
                        me.say("Written. Read it, then run it to see what it draws.");
                    },
                );
            });
            stack(
                10,
                &[&want_box, &ideas, &change, &wrapped(&[&write]), &summary],
            )
            .upcast()
        })
    }

    fn publish(self: &Rc<Self>, about: Option<Value>) -> gtk::Widget {
        let (me, about) = (self.clone(), about.unwrap_or(Value::Null));
        signed_in(
            "Sign in to save a script with your account or share it.",
            move || {
                let or = |k: &str, usual: &str| {
                    Some(json_text(&about, k))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| usual.into())
                };
                let hub = me.hub;
                let (name_box, name) = field("Name", &or("name", &me.title.borrow()), "", 30);
                let (what_box, what) = field("What it does", &or("description", ""), "", 44);
                let cents = num(&about, "price_cents");
                let (price_box, price) = field(
                    "Price in US dollars",
                    &if cents > 0.0 {
                        plain(cents / 100.0)
                    } else {
                        String::new()
                    },
                    "25",
                    10,
                );
                let (seen, tier) = (
                    Rc::new(RefCell::new(or("visibility", "private"))),
                    Rc::new(RefCell::new(or("access_tier", "open"))),
                );
                price_box.set_visible(*tier.borrow() == "paid");
                let x = seen.clone();
                let who = pick("Who can see it", &AUDIENCES, &seen.borrow(), move |k| {
                    x.replace(k.into());
                });
                let (x, p) = (tier.clone(), price_box.clone());
                let code = pick("Its code", &TIERS, &tier.borrow(), move |k| {
                    x.replace(k.into());
                    p.set_visible(k == "paid");
                });
                let me = me.clone();
                let made: Rc<Cell<i64>> = Rc::default();
                let made2 = made.clone();
                let save = work_then(
                    if hub > 0 {
                        "Save a new version"
                    } else {
                        "Save with my account"
                    },
                    move || {
                        let n = name.text().trim().to_string();
                        if n.is_empty() {
                            problem("Give it a name.");
                            return None;
                        }
                        let source = me.source();
                        let mut body = json!({ "name": n, "description": what.text().trim(), "source": source, "visibility": *seen.borrow(), "language": "pine", "access_tier": *tier.borrow() });
                        if *tier.borrow() == "paid" && !price.text().trim().is_empty() {
                            match typed(&price.text()).filter(|p| *p > 0.0 && *p < 100_000.0) {
                                Some(p) => body["price_cents"] = json!((p * 100.0).round() as i64),
                                None => {
                                    problem("Write the price as a number, such as 25.");
                                    return None;
                                }
                            }
                        }
                        let (d, who) = (app_desk(), seen.borrow().clone());
                        Some(job(move || {
                            let v = if hub > 0 {
                                d.0.ask_hub("PATCH", &format!("/v1/scripts/{hub}"), Some(&body))?
                            } else {
                                d.0.ask_hub("POST", "/v1/scripts", Some(&body))?
                            };
                            let who = if who == "private" {
                                "Only you can see it.".into()
                            } else {
                                format!(
                                    "It can be seen by: {}.",
                                    core::audience(&who).to_lowercase()
                                )
                            };
                            let id = int(&v["script"], "id");
                            SAVED.lock().map(|mut s| *s = id).ok();
                            Ok(format!("✓ {n} is saved. {who}"))
                        }))
                    },
                    move |ok| {
                        if !ok {
                            return;
                        }
                        UNSAVED.with(|u| u.borrow_mut().remove(&hub.to_string()));
                        made2.set(SAVED.lock().map_or(0, |s| *s));
                        // From here on a change is a new version of the one just saved.
                        if hub == 0 && made2.get() > 0 {
                            app().go(&format!("/scripts/studio/{}", made2.get()));
                        }
                    },
                );
                save.add_css_class("suggested-action");
                card(&[
                    &heading(if hub > 0 {
                        "Saved with your account"
                    } else {
                        "Keep or share it"
                    }),
                    &name_box,
                    &what_box,
                    &wrapped(&[&who, &code, &price_box]),
                    &wrapped(&[&save]),
                ])
                .upcast()
            },
        )
    }
}

/// The number of the script saved last, handed from the thread that saved it.
static SAVED: std::sync::Mutex<i64> = std::sync::Mutex::new(0);
