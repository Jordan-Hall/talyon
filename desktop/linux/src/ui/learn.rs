//! Learning and the community: courses, chart drills and calculators, live
//! calls, events and the brand's traders.

use adw::prelude::*;
use gtk::glib;
use gtk4 as gtk;
use libadwaita as adw;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;

use super::accounts::{app_desk, sign_in};
use super::app::app;
use super::chart::Chart;
use super::journal::{curve, picture};
use super::kit::*;
use super::settings::{copy, open_link, save_file};
use crate::core::chart_view::View;
use crate::core::clock;
use crate::core::json::{flag, flag_or, int, list, num, num_opt, seg, text as json_text, words};
use crate::core::markets::{now_ms, Bar};
use crate::core::money::{grouped, plain, typed};
use crate::core::order_draft::Line;
use crate::core::scene::{LineId, PriceLine, Tone};
use crate::core::training::{self as train, Drill, Graded, GOLD_H1, GOLD_M15};

thread_local! {
    static TAB: RefCell<String> = RefCell::new("courses".into());
    static REPLAY: Cell<bool> = const { Cell::new(false) };
}

fn catalogue() -> Result<Value, String> {
    let d = app_desk();
    let path = if d.0.signed_in() {
        "/v1/training/me"
    } else {
        "/v1/public/training/catalogue"
    };
    d.0.ask_hub("GET", path, None)
}

fn cleared(me: &Value) -> bool {
    json_text(&me["state"], "risk_status") == "cleared"
}

fn done(me: &Value) -> Vec<String> {
    words(&me["state"], "completed_lessons")
}

/// Opens the drills on one, from a course or the coach.
fn open_drill(id: &str) {
    TAB.with(|t| {
        t.replace(
            if id.starts_with("pine:") {
                "scripts"
            } else {
                "drills"
            }
            .into(),
        )
    });
    REPLAY.with(|r| r.set(id == train::REPLAY_ID));
    if app().here() == "/training" {
        app().again()
    } else {
        app().go("/training")
    }
}

// ---- training --------------------------------------------------------------------

pub fn training() -> gtk::Widget {
    let body = redrawn(|a| {
        let now = TAB.with(|t| t.borrow().clone());
        let g = a.clone();
        let bar = chips(
            &[
                ("courses", "Courses"),
                ("drills", "Chart drills"),
                ("scripts", "Script practice"),
                ("sums", "Calculators"),
            ],
            &now,
            move |t| {
                TAB.with(|x| x.replace(t.into()));
                g.draw();
            },
        );
        let body: gtk::Widget = match now.as_str() {
            "drills" => drills(),
            "scripts" => script_practice().upcast(),
            "sums" => calculators().upcast(),
            _ => courses(),
        };
        stack(14, &[&bar, &body]).upcast()
    });
    super::kit::page(&[&quiet("Courses, chart drills and calculators. For learning only, not financial advice. Trading can lose you money."), &body])
}

/// Read again when the member signs in or out.
fn by_member(build: impl Fn() -> gtk::Widget + 'static) -> gtk::Widget {
    live(
        || format!("{:?}", app().desk.auth.user().map(|u| u.id)),
        build,
    )
    .upcast()
}

fn courses() -> gtk::Widget {
    by_member(|| {
        loaded("the courses", catalogue, |me: Value, again| {
            let state = &me["state"];
            let b = column(14);
            if app().desk.signed_in() {
                let check = match json_text(state, "risk_status").as_str() {
                    "cleared" => "✓ Done",
                    "hold" => "▲ On hold",
                    _ => "Not done yet",
                };
                b.append(&card(&[
                    &figures(&[
                        (
                            "Ready to trade",
                            format!("{:.0}%", num(state, "readiness_score")),
                        ),
                        ("Days in a row", int(state, "streak_days").to_string()),
                        ("Lessons done", done(&me).len().to_string()),
                        ("First check", check.into()),
                    ]),
                    &wrapped(&[&button("Practise on a paper account", || {
                        app().go("/settings/accounts?add")
                    })]),
                ]));
                if !cleared(&me) {
                    b.append(&gate(&me, again));
                }
            } else {
                b.append(&card(&[
                    &text("Sign in to keep your progress, take the quizzes and earn the certificate. You can read the lessons without it."),
                    &wrapped(&[&primary("Sign in", sign_in)]),
                ]));
            }
            for c in list(state, "certificates") {
                let or = |k: &str, usual: &str| {
                    Some(json_text(c, k))
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| usual.into())
                };
                b.append(&notice(&[&two(
                    &or("title", "Trading readiness certificate"),
                    &format!(
                        "Awarded to {}. Number {}.",
                        or("holder", "you"),
                        json_text(c, "id")
                    ),
                )]));
            }
            if app().desk.signed_in() {
                let d = app_desk();
                b.append(&loaded(
                    "your coach",
                    move || d.0.ask_hub("GET", "/v1/training/coach", None),
                    |v: Value, _| coach(&v).upcast(),
                ));
            }
            list(&me, "tracks")
                .iter()
                .for_each(|t| b.append(&course(t, &me)));
            b.upcast()
        })
    })
}

fn coach(v: &Value) -> gtk::Box {
    let tips = list(v, "recommendations");
    if tips.is_empty() {
        return column(0);
    }
    let c = card(&[
        &heading("What would help you most"),
        &quiet(&format!(
            "From {} of your closed trades.",
            int(v, "trades_analysed")
        )),
    ]);
    for r in tips {
        let (title, track, drill) = (
            json_text(r, "title"),
            json_text(r, "track_id"),
            json_text(r, "drill_id"),
        );
        let acts = wrapped(&[]);
        if !track.is_empty() {
            acts.append(&named(
                button("Open the course", move || {
                    app().go(&format!("/training/{track}"))
                }),
                &format!("Open the course for {title}"),
            ));
        }
        if !drill.is_empty() {
            acts.append(&named(
                button("Open the drill", move || open_drill(&drill)),
                &format!("Open the drill for {title}"),
            ));
        }
        c.append(&two(
            &format!(
                "{}{title}",
                if json_text(r, "severity") == "high" {
                    "▲ "
                } else {
                    ""
                }
            ),
            &json_text(r, "detail"),
        ));
        c.append(&acts);
    }
    c
}

fn course(t: &Value, me: &Value) -> gtk::Box {
    let (lessons, read_already, title, id) = (
        list(t, "lessons"),
        done(me),
        json_text(t, "title"),
        json_text(t, "id"),
    );
    let read = lessons
        .iter()
        .filter(|l| read_already.contains(&json_text(l, "id")))
        .count();
    let quiz = &me["state"]["quiz_scores"][json_text(t, "quiz_id").as_str()];
    let stands = if flag(quiz, "passed") {
        format!("✓ Quiz passed, {:.0}%.", num(quiz, "best_pct"))
    } else if flag(t, "free") {
        "Free.".into()
    } else {
        String::new()
    };
    let about = stack(
        2,
        &[
            &two(
                &format!("{}. {title}", int(t, "number")),
                &json_text(t, "subtitle"),
            ),
            &quiet(&format!(
                "{read} of {} lessons, {} min. {stands}",
                lessons.len(),
                int(t, "estimated_minutes")
            )),
        ],
    );
    let go = button(
        if read > 0 && read < lessons.len() {
            "Carry on"
        } else {
            "Open"
        },
        move || app().go(&format!("/training/{id}")),
    );
    card(&[&row(&about, &[&named(go, &format!("Open {title}"))])])
}

const GATE: [(&str, &str); 7] = [
    ("is_18_or_older", "I am 18 or older."),
    ("can_afford_loss", "I would only risk money I can lose completely, with no effect on rent, bills or family."),
    ("using_borrowed_money", "I plan to trade with borrowed money, a credit card, an overdraft or a loan."),
    ("in_financial_distress", "I am behind on bills, or hoping trading will clear a debt."),
    ("trading_under_emotional_distress", "I am very upset at the moment, or feel driven to win back losses."),
    ("understands_no_guarantees", "I understand this is teaching, not financial advice, and that most people lose money trading these markets."),
    ("commits_to_risk_cap", "I will learn to size my trades, risking 1% or less, and to use stops, before I use real money."),
];

/// The check before the courses can count. What it asks for and what it
/// decides are the hub's.
fn gate(me: &Value, again: &Reload) -> gtk::Box {
    let state = &me["state"];
    let hold = json_text(state, "risk_status") == "hold";
    let c = card(&[&heading("Should you be trading right now?")]);
    if hold {
        c.append(&text("Your answers say that trading could do you real harm at the moment, so the courses are paused. This is to look after you, and it can change."));
        words(state, "risk_reasons")
            .iter()
            .for_each(|r| c.append(&text(&format!("• {r}"))));
        c.append(&strong("Free and confidential help in the UK:"));
        for s in list(me, "uk_support") {
            let (name, url) = (json_text(s, "name"), json_text(s, "url"));
            c.append(&row(
                &two(
                    &format!("{name}, {}", json_text(s, "phone")),
                    &json_text(s, "note"),
                ),
                &[&named(
                    button("Open", move || open_link(&url)),
                    &format!("Open the website of {name}"),
                )],
            ));
        }
        c.append(&text("When things have settled you can answer again."));
    } else {
        c.append(&text("A minute of honest answers, before the lessons, quizzes and drills can count. Tick what is true for you."));
    }
    let answers = Rc::new(RefCell::new(json!({})));
    for (key, said) in GATE {
        answers.borrow_mut()[key] = json!(false);
        let (l, t) = (text(said), gtk::CheckButton::new());
        l.set_hexpand(true);
        t.set_child(Some(&l));
        t.update_property(&[gtk::accessible::Property::Label(said)]);
        let a = answers.clone();
        t.connect_toggled(move |t| a.borrow_mut()[key] = json!(t.is_active()));
        c.append(&t);
    }
    let again = again.clone();
    let send = work_then(
        if hold {
            "Send my answers again"
        } else {
            "Send my answers"
        },
        move || {
            let (d, body) = (app_desk(), answers.borrow().clone());
            Some(job(move || {
                d.0.ask_hub("POST", "/v1/training/risk-gate", Some(&body))
                    .map(|_| String::new())
            }))
        },
        move |ok| {
            if ok {
                again();
            }
        },
    );
    send.add_css_class("suggested-action");
    c.append(&wrapped(&[&send]));
    c
}

fn script_practice() -> gtk::Box {
    let all = [
        (
            "Averages on the candles",
            "Draw a fast and a slow average on gold, one hour candles, and look for where they cross.",
            "//@version=6\nindicator(\"Training EMA 9/21\", overlay=true)\nfast = ta.ema(close, 9)\nslow = ta.ema(close, 21)\nplot(fast, \"Fast EMA\", color=color.blue, linewidth=2)\nplot(slow, \"Slow EMA\", color=color.orange, linewidth=2)\n",
        ),
        (
            "A study in its own pane",
            "Draw RSI under the candles, with lines at 70 and 30. overlay=false is what gives it a pane of its own.",
            "//@version=6\nindicator(\"Training RSI 14\", overlay=false)\nr = ta.rsi(close, 14)\nplot(r, \"RSI 14\", color=color.purple, linewidth=2)\nhline(70, \"Overbought\", color=color.red)\nhline(30, \"Oversold\", color=color.green)\n",
        ),
    ];
    let c = card(&[&heading("Learn to write a script"), &quiet("Each opens in the script editor with the code ready. Run it to see it on recorded gold candles, then change a number and run it again.")]);
    for (name, about, code) in all {
        c.append(&row(
            &two(name, about),
            &[&named(
                button("Open in the script editor", move || {
                    super::scripts::begin(code, true)
                }),
                &format!("Open {name} in the script editor"),
            )],
        ));
    }
    c
}

// ---- one course ------------------------------------------------------------------

/// Reads a lesson aloud with this computer's own voice.
#[derive(Default)]
struct Voice(RefCell<Option<Child>>);

impl Voice {
    /// Whether this computer has one.
    fn there() -> bool {
        std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("spd-say").is_file()))
    }

    fn stop(&self) -> bool {
        let Some(mut c) = self.0.take() else {
            return false;
        };
        let _ = Command::new("spd-say")
            .arg("--cancel")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = c.kill();
        let _ = c.wait();
        true
    }

    fn say(&self, words: &str, speed: i32) -> Result<(), String> {
        let c = Command::new("spd-say")
            .args(["--wait", "--rate", &speed.to_string(), "--", words])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        self.0
            .replace(Some(c.map_err(|_| "This computer’s voice did not start.")?));
        Ok(())
    }

    fn over(&self) -> bool {
        self.0
            .borrow_mut()
            .as_mut()
            .is_none_or(|c| !matches!(c.try_wait(), Ok(None)))
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Track {
    me: RefCell<Value>,
    id: String,
    at: Cell<usize>,
    voice: Voice,
}

pub fn track(id: &str) -> gtk::Widget {
    let id = id.to_string();
    let body = by_member(move || {
        let id = id.clone();
        loaded("this course", catalogue, move |me: Value, _| {
            let Some(t) = list(&me, "tracks")
                .into_iter()
                .find(|t| json_text(t, "id") == id)
            else {
                return card(&[&text("This course is not there any more.")]).upcast();
            };
            let read = done(&me);
            let at = list(t, "lessons")
                .iter()
                .position(|l| !read.contains(&json_text(l, "id")))
                .unwrap_or(0);
            let t = Rc::new(Track {
                me: RefCell::new(me),
                id: id.clone(),
                at: Cell::new(at),
                voice: Voice::default(),
            });
            redrawn(move |a| t.show(a).upcast()).upcast()
        })
    });
    super::kit::page(&[
        &wrapped(&[&link("‹ All courses", || app().go("/training"))]),
        &body,
    ])
}

impl Track {
    /// What the hub says is done now.
    fn took(&self, v: &Value) {
        let state = if v["state"].is_object() {
            &v["state"]
        } else {
            v
        };
        if state["completed_lessons"].is_array() {
            self.me.borrow_mut()["state"] = state.clone();
        }
    }

    fn show(self: &Rc<Self>, a: &Again) -> gtk::Box {
        self.voice.stop();
        let me = self.me.borrow().clone();
        let Some(t) = list(&me, "tracks")
            .into_iter()
            .find(|t| json_text(t, "id") == self.id)
        else {
            return column(0);
        };
        let (read, lessons, clear) = (done(&me), list(t, "lessons"), cleared(&me));
        let b = stack(
            14,
            &[&stack(
                4,
                &[
                    &heading(&format!("{}. {}", int(t, "number"), json_text(t, "title"))),
                    &quiet(&json_text(t, "subtitle")),
                ],
            )],
        );
        let drill = json_text(t, "drill_id");
        if !drill.is_empty() {
            b.append(&wrapped(&[&button("Open its drill", move || {
                open_drill(&drill)
            })]));
        }
        if app().desk.signed_in() && !clear {
            b.append(&notice(&[
                &text(
                    "Lessons and quizzes count once the first check on the Training page is done.",
                ),
                &wrapped(&[&go_button("Do the check", "/training")]),
            ]));
        }
        let names: Vec<(String, String)> = lessons
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let state = if read.contains(&json_text(l, "id")) {
                    ", done".into()
                } else {
                    format!(", {} min", int(l, "minutes"))
                };
                (
                    i.to_string(),
                    format!("{}. {}{state}", i + 1, json_text(l, "title")),
                )
            })
            .collect();
        let names: Vec<(&str, &str)> = names
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let (x, g) = (self.clone(), a.clone());
        b.append(&chips(&names, &self.at.get().to_string(), move |i| {
            x.at.set(i.parse().unwrap_or(0));
            g.draw();
        }));
        if let Some(l) = lessons.get(self.at.get()) {
            b.append(&self.lesson(
                l,
                read.contains(&json_text(l, "id")),
                clear,
                self.at.get() + 1 < lessons.len(),
                a,
            ));
        }
        if !list(t, "quiz_questions").is_empty() {
            b.append(&self.quiz(t, clear));
        }
        b
    }

    fn lesson(
        self: &Rc<Self>,
        l: &Value,
        read: bool,
        clear: bool,
        more: bool,
        a: &Again,
    ) -> gtk::Box {
        let c = card(&[
            &heading(&json_text(l, "title")),
            &quiet(&json_text(l, "summary")),
        ]);
        let acts = wrapped(&[]);
        if Voice::there() {
            self.listen(
                &acts,
                format!(
                    "{}. {}. {}",
                    json_text(l, "title"),
                    json_text(l, "summary"),
                    json_text(l, "body")
                ),
            );
        }
        let video = json_text(l, "video_url");
        if !video.is_empty() {
            acts.append(&named(
                button("Watch the video", move || open_link(&video)),
                "Watch the video. Opens your browser",
            ));
        }
        if acts.first_child().is_some() {
            c.append(&acts);
        }
        let body = text(&json_text(l, "body"));
        body.set_selectable(true);
        c.append(&body);
        words(l, "key_takeaways")
            .iter()
            .for_each(|k| c.append(&text(&format!("• {k}"))));
        let feet = wrapped(&[]);
        if !app().desk.signed_in() {
            feet.append(&button("Sign in to mark it done", sign_in));
        } else if read {
            feet.append(&strong("✓ Done"));
        } else {
            let (x, g, id) = (self.clone(), a.clone(), json_text(l, "id"));
            let mark = primary("Mark as done", move || {
                let (d, id, x, g) = (app_desk(), id.clone(), x.clone(), g.clone());
                work(
                    move || {
                        d.0.ask_hub(
                            "POST",
                            &format!("/v1/training/lessons/{}/complete", seg(&id)),
                            Some(&json!({})),
                        )
                    },
                    move |r| match r {
                        Ok(v) => {
                            x.took(&v);
                            if more {
                                x.at.set(x.at.get() + 1);
                            }
                            g.draw();
                        }
                        Err(e) => problem(&e),
                    },
                );
            });
            feet.append(&usable(mark, clear));
        }
        if more {
            let (x, g) = (self.clone(), a.clone());
            feet.append(&button("Next lesson", move || {
                x.at.set(x.at.get() + 1);
                g.draw();
            }));
        }
        c.append(&feet);
        c
    }

    fn listen(self: &Rc<Self>, acts: &gtk::Box, said: String) {
        let speed = Rc::new(Cell::new(0));
        let (x, s) = (self.clone(), speed.clone());
        let b = gtk::Button::with_label("Listen");
        b.set_tooltip_text(Some("Listen to this lesson, or stop"));
        b.connect_clicked(move |b| {
            if x.voice.stop() {
                return b.set_label("Listen");
            }
            if let Err(e) = x.voice.say(&said, s.get()) {
                return problem(&e);
            }
            b.set_label("Stop");
            let (b, x) = (b.downgrade(), Rc::downgrade(&x));
            glib::timeout_add_seconds_local(1, move || match (b.upgrade(), x.upgrade()) {
                (Some(b), Some(x)) if x.voice.over() => {
                    x.voice.stop();
                    b.set_label("Listen");
                    glib::ControlFlow::Break
                }
                (Some(_), Some(_)) => glib::ControlFlow::Continue,
                _ => glib::ControlFlow::Break,
            });
        });
        acts.append(&b);
        acts.append(&pick(
            "Speed",
            &[("0", "Normal speed"), ("25", "Faster"), ("50", "Fastest")],
            "0",
            move |v| speed.set(v.parse().unwrap_or(0)),
        ));
    }

    fn quiz(self: &Rc<Self>, t: &Value, clear: bool) -> gtk::Box {
        let c = card(&[
            &heading("Quiz"),
            &quiet(&format!(
                "{:.0}% passes. You can take it as often as you like.",
                num(t, "quiz_pass_pct")
            )),
        ]);
        let questions = list(t, "quiz_questions");
        let picked: Rc<RefCell<Vec<Option<usize>>>> =
            Rc::new(RefCell::new(vec![None; questions.len()]));
        for (i, q) in questions.iter().enumerate() {
            c.append(&strong(&format!("{}. {}", i + 1, json_text(q, "prompt"))));
            let mut first: Option<gtk::CheckButton> = None;
            for (n, o) in words(q, "options").iter().enumerate() {
                let (r, l) = (gtk::CheckButton::new(), text(o));
                r.set_child(Some(&l));
                r.update_property(&[gtk::accessible::Property::Label(o)]);
                r.set_group(first.as_ref());
                first.get_or_insert_with(|| r.clone());
                let p = picked.clone();
                r.connect_toggled(move |r| {
                    if r.is_active() {
                        p.borrow_mut()[i] = Some(n);
                    }
                });
                c.append(&r);
            }
        }
        let result = column(6);
        if !app().desk.signed_in() {
            c.append(&wrapped(&[&button("Sign in to take the quiz", sign_in)]));
            return c;
        }
        let (x, id, out) = (self.clone(), json_text(t, "quiz_id"), result.clone());
        let mark = primary("Mark my answers", move || {
            let all = picked.borrow().clone();
            if let Some(n) = all.iter().position(Option::is_none) {
                clear_with(
                    &out,
                    &[&text(&format!("▲ Answer question {} first.", n + 1))],
                );
                return;
            }
            let (d, id, x) = (app_desk(), id.clone(), x.clone());
            let body = json!({ "answers": all.into_iter().flatten().collect::<Vec<_>>() });
            into_place(
                &out,
                "Marking…",
                move || {
                    d.0.ask_hub(
                        "POST",
                        &format!("/v1/training/quizzes/{}/attempt", seg(&id)),
                        Some(&body),
                    )
                },
                move |r| {
                    x.took(&r);
                    let b = stack(
                        6,
                        &[&strong(&format!(
                            "{}: {:.0}%. {:.0}% is needed.",
                            if flag(&r, "passed") {
                                "✓ Passed"
                            } else {
                                "Not passed yet"
                            },
                            num(&r, "score_pct"),
                            num(&r, "pass_pct")
                        ))],
                    );
                    for f in list(&r, "feedback") {
                        b.append(&text(&format!(
                            "{} {}",
                            if flag(f, "correct") {
                                "✓ Right."
                            } else {
                                "✕ Not right."
                            },
                            json_text(f, "explanation")
                        )));
                    }
                    b.upcast()
                },
            );
        });
        c.append(&wrapped(&[&usable(mark, clear)]));
        c.append(&result);
        c
    }
}

fn clear_with(b: &gtk::Box, items: &[&dyn AsRef<gtk::Widget>]) {
    clear(b);
    items.iter().for_each(|w| b.append(w.as_ref()));
}

// ---- the drills ------------------------------------------------------------------

fn drills() -> gtk::Widget {
    by_member(|| {
        // Practising needs no sign-in, so a hub that is away does not stop it.
        loaded(
            "your training",
            || {
                Ok(if app_desk().0.signed_in() {
                    catalogue().unwrap_or(Value::Null)
                } else {
                    Value::Null
                })
            },
            |me: Value, _| {
                let counts = cleared(&me);
                redrawn(move |a| {
                let replay = REPLAY.with(Cell::get);
                let g = a.clone();
                let b = stack(12, &[&chips(&[("mark", "Mark the chart"), ("play", "Play the trade")], if replay { "play" } else { "mark" }, move |k| {
                    REPLAY.with(|r| r.set(k == "play"));
                    g.draw();
                })]);
                if !counts {
                    b.append(&quiet(if app().desk.signed_in() {
                        "You can practise now. Your score is kept once the first check under Courses is done."
                    } else {
                        "You can practise now. Sign in to keep your score."
                    }));
                }
                b.append(&if replay { play(counts) } else { mark(counts) });
                b.upcast()
            })
            .upcast()
            },
        )
    })
}

fn drill_chart() -> Rc<Chart> {
    let c = Chart::new();
    c.area.set_height_request(400);
    c.set_view(&View {
        volume: "off".into(),
        levels: false,
        ..View::default()
    });
    c
}

fn level(what: Line, price: f64, label: &str, tone: Tone) -> PriceLine {
    PriceLine {
        id: LineId::Draft(what),
        price,
        label: label.into(),
        tone,
        drags: false,
    }
}

/// Keeps a drill's score, and says whether it was kept.
fn keep(counts: bool, id: &'static str, g: &Graded, risk: f64, says: &gtk::Label) {
    let said = format!(
        "{} {}%. {}",
        if g.passed { "✓" } else { "✕" },
        g.score,
        g.words
    );
    says.set_text(&said);
    if !counts {
        return;
    }
    let (d, says) = (app_desk(), says.downgrade());
    let body = json!({ "passed": g.passed, "score_pct": g.score, "summary": g.words, "max_risk_pct": risk });
    work(
        move || {
            d.0.ask_hub(
                "POST",
                &format!("/v1/training/drills/{}/submit", seg(id)),
                Some(&body),
            )
        },
        move |r| {
            if let Some(l) = says.upgrade() {
                l.set_text(&match r {
                    Ok(_) => format!("{said} Saved to your training."),
                    Err(e) => format!("{said} ▲ Not saved. {e}"),
                });
            }
        },
    );
}

fn mark(counts: bool) -> gtk::Box {
    let (chart, says, price, graded) = (
        drill_chart(),
        text(""),
        Rc::new(Cell::new(0.0)),
        Rc::new(Cell::new(false)),
    );
    let (price_box, e) = field("Your price", "", "Press the chart, or type it", 18);
    chart.set_bars(GOLD_H1[..train::MARK_SHOWN].to_vec(), 3600, 2, true);
    let lines = {
        let (c, p, g) = (chart.clone(), price.clone(), graded.clone());
        Rc::new(move || {
            let mut l = vec![];
            if p.get() > 0.0 {
                l.push(level(Line::Entry, p.get(), "Your mark", Tone::Plain));
            }
            if g.get() {
                l.push(level(
                    Line::Target,
                    train::HIGHER_LOW,
                    "The low that broke",
                    Tone::Up,
                ));
            }
            c.set_lines(l);
        })
    };
    let (p, l) = (price.clone(), lines.clone());
    e.connect_changed(move |e| {
        p.set(typed(&e.text()).unwrap_or(0.0));
        l();
    });
    // Each press on the chart is a new mark.
    fn listen(c: &Rc<Chart>, e: &gtk::Entry) {
        let (w, x) = (Rc::downgrade(c), e.clone());
        c.pick(move |_, p| {
            x.set_text(&format!("{p:.2}"));
            let (w, x) = (w.clone(), x.clone());
            glib::idle_add_local_once(move || {
                if let Some(c) = w.upgrade() {
                    listen(&c, &x);
                }
            });
        });
    }
    listen(&chart, &e);
    let (s, area) = (says.clone(), chart.area.clone());
    let check = primary("Check my mark", move || {
        let g = train::grade_mark(price.get());
        graded.set(price.get() > 0.0);
        lines();
        keep(counts && price.get() > 0.0, train::MARK_ID, &g, 0.0, &s);
    });
    // The chart lives as long as what draws it.
    let held = chart.clone();
    area.connect_destroy(move |_| {
        let _ = &held;
    });
    card(&[
        &heading("Where did the trend break?"),
        &quiet("Real gold candles, one hour each, 24 to 28 July 2026. Mark the higher low whose break showed that the uptrend was over."),
        &area,
        &wrapped(&[&price_box, &check]),
        &says,
    ])
}

struct Play {
    chart: Rc<Chart>,
    shown: Cell<usize>,
    trades: RefCell<Vec<Drill>>,
    risk: Cell<f64>,
    first: Cell<bool>,
    stop: gtk::Entry,
    target: gtk::Entry,
    says: gtk::Label,
    counts: bool,
}

fn play(counts: bool) -> gtk::Box {
    let ((stop_box, stop), (target_box, target)) = (
        field("Stop, dollars away", "6", "", 10),
        field("Target, dollars away", "12", "", 10),
    );
    let p = Rc::new(Play {
        chart: drill_chart(),
        shown: Cell::new(train::REPLAY_SHOWN),
        trades: RefCell::default(),
        risk: Cell::new(0.5),
        first: Cell::new(true),
        stop,
        target,
        says: text(""),
        counts,
    });
    let (says, area) = (p.says.clone(), p.chart.area.clone());
    let place = redrawn(move |a| p.show(a).upcast());
    card(&[
        &heading("Play the London session"),
        &quiet("Real gold candles, 15 minutes each, 14 July 2026. You see one candle at a time and none of what comes next. To pass: a stop and a target on each trade, a target at least 1.5 times the stop, and 1% or less at risk. Nothing here is sent anywhere as an order."),
        &area,
        &wrapped(&[&stop_box, &target_box]),
        &place,
        &says,
    ])
}

impl Play {
    fn now(&self) -> Bar {
        GOLD_M15[self.shown.get() - 1]
    }

    fn open(&self) -> Option<usize> {
        self.trades.borrow().iter().position(|t| t.closed.is_none())
    }

    fn step(&self, by: usize) {
        for _ in 0..by {
            let Some(bar) = GOLD_M15.get(self.shown.get()) else {
                return;
            };
            self.trades
                .borrow_mut()
                .iter_mut()
                .for_each(|t| t.step(bar));
            self.shown.set(self.shown.get() + 1);
        }
    }

    fn trade(&self, buy: bool) {
        let (Some(s), Some(t)) = (
            typed(&self.stop.text()).filter(|v| *v > 0.0),
            typed(&self.target.text()).filter(|v| *v > 0.0),
        ) else {
            return self
                .says
                .set_text("▲ Give the stop and the target a distance.");
        };
        if self.open().is_none() {
            self.trades
                .borrow_mut()
                .push(Drill::new(buy, self.now().close, s, t, self.risk.get()));
        }
    }

    fn show(self: &Rc<Self>, a: &Again) -> gtk::Box {
        let (shown, now, open) = (self.shown.get(), self.now(), self.open());
        self.chart.set_bars(
            GOLD_M15[..shown].to_vec(),
            900,
            2,
            self.first.replace(false),
        );
        self.chart.latest();
        self.chart.set_lines(open.map_or(vec![], |i| {
            let t = &self.trades.borrow()[i];
            let (said, tone) = if t.buy {
                ("▲ Bought", Tone::Up)
            } else {
                ("▼ Sold", Tone::Down)
            };
            vec![
                level(Line::Entry, t.entry, said, tone),
                level(Line::Stop, t.stop, "Stop", Tone::Down),
                level(Line::Target, t.target, "Target", Tone::Up),
            ]
        }));
        let act = |label: &str, on: bool, f: fn(&Rc<Self>)| {
            let (x, g) = (self.clone(), a.clone());
            usable(
                button(label, move || {
                    x.says.set_text("");
                    f(&x);
                    g.draw();
                }),
                on,
            )
        };
        let left = shown < GOLD_M15.len();
        let (x, g) = (self.clone(), a.clone());
        let risks = [0.25, 0.5, 1.0, 2.5].map(|r| (r.to_string(), format!("Risk {}%", plain(r))));
        let risks: Vec<(&str, &str)> = risks
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let b = stack(
            10,
            &[
                &strong(&format!(
                    "Candle {shown} of {}. Price now {:.2}.",
                    GOLD_M15.len(),
                    now.close
                )),
                &chips(&risks, &self.risk.get().to_string(), move |r| {
                    x.risk.set(r.parse().unwrap_or(0.5));
                    g.draw();
                }),
            ],
        );
        b.append(&match open {
            None => wrapped(&[
                &named(
                    act("▲ Buy", left, |x| x.trade(true)),
                    "Buy at the price now, in this practice",
                ),
                &named(
                    act("▼ Sell", left, |x| x.trade(false)),
                    "Sell at the price now, in this practice",
                ),
            ]),
            Some(i) => {
                let (ahead, _) = {
                    let t = &self.trades.borrow()[i];
                    (
                        if t.buy {
                            now.close > t.entry
                        } else {
                            now.close < t.entry
                        },
                        (),
                    )
                };
                wrapped(&[
                    &act("Stop to entry", ahead, |x| {
                        if let Some(i) = x.open() {
                            let t = &mut x.trades.borrow_mut()[i];
                            t.stop = t.entry;
                        }
                    }),
                    &act("Close it now", true, |x| {
                        if let Some(i) = x.open() {
                            let price = x.now().close;
                            x.trades.borrow_mut()[i].close(price, "closed by you");
                        }
                    }),
                ])
            }
        });
        let next = act("Next candle", left, |x| x.step(1));
        next.add_css_class("suggested-action");
        let (x, g) = (self.clone(), a.clone());
        let finish = button("Finish and mark it", move || {
            let price = x.now().close;
            x.trades
                .borrow_mut()
                .iter_mut()
                .for_each(|t| t.close(price, "closed at the end"));
            let (grade, most) = train::grade_replay(&x.trades.borrow());
            keep(
                x.counts && !x.trades.borrow().is_empty(),
                train::REPLAY_ID,
                &grade,
                most,
                &x.says,
            );
            g.draw();
        });
        b.append(&wrapped(&[
            &next,
            &named(act("Next 5", left, |x| x.step(5)), "Next 5 candles"),
            &finish,
            &act("Start again", true, |x| {
                x.shown.set(train::REPLAY_SHOWN);
                x.trades.borrow_mut().clear();
                x.first.set(true);
            }),
        ]));
        self.trades
            .borrow()
            .iter()
            .rev()
            .for_each(|t| b.append(&text(&train::drill_words(t))));
        b
    }
}

// ---- calculators -----------------------------------------------------------------

fn calculators() -> gtk::Box {
    let sessions = column(8);
    let show = {
        let s = sessions.downgrade();
        move || {
            let Some(s) = s.upgrade() else { return };
            let now = now_ms() / 1000;
            clear(&s);
            s.append(&quiet(&format!(
                "It is {} UTC, {} on this computer.",
                clock::hm(now),
                clock::hm(local(now))
            )));
            for (name, hours, open, about) in train::sessions(now.rem_euclid(86_400) / 3600) {
                s.append(&row(
                    &two(name, &format!("{hours}. {about}")),
                    &[&strong(if open { "● Open" } else { "○ Closed" })],
                ));
            }
        }
    };
    show();
    every(30, &sessions, show);
    stack(
        14,
        &[&size(), &ruin(), &card(&[&heading("Sessions"), &sessions])],
    )
}

/// Boxes for numbers that all lead to the same sum.
fn boxes(all: &[(&str, String)], work_out: Rc<dyn Fn(&[f64])>) -> (gtk::Box, Vec<gtk::Entry>) {
    let row = wrapped(&[]);
    let made: Vec<gtk::Entry> = all
        .iter()
        .map(|(label, value)| {
            let (b, e) = field(label, value, "", 10);
            row.append(&b);
            e
        })
        .collect();
    for e in &made {
        let (all, f) = (
            made.iter().map(|e| e.downgrade()).collect::<Vec<_>>(),
            work_out.clone(),
        );
        e.connect_changed(move |_| {
            f(&all
                .iter()
                .map(|e| {
                    e.upgrade()
                        .and_then(|e| typed(&e.text()))
                        .unwrap_or(f64::NAN)
                })
                .collect::<Vec<_>>())
        });
    }
    work_out(
        &made
            .iter()
            .map(|e| typed(&e.text()).unwrap_or(f64::NAN))
            .collect::<Vec<_>>(),
    );
    (row, made)
}

fn size() -> gtk::Box {
    let place = column(8);
    let contract = Rc::new(Cell::new(train::MARKETS[0].contract));
    let (p, k) = (place.clone(), contract.clone());
    let (inputs, made) = boxes(
        &[
            ("Balance", String::new()),
            ("Risk, %", String::new()),
            ("Entry", String::new()),
            ("Stop", String::new()),
        ],
        Rc::new(move |v| {
            let s = train::position_size(v[0], v[1], v[2], v[3], k.get());
            clear_with(
                &p,
                &[&figures(&[
                    ("Size", format!("{:.2} lots", s.lots)),
                    (
                        "Lost if the stop is reached",
                        format!("{} ({:.2}%)", grouped(s.money, 2), s.percent),
                    ),
                    (
                        "Distance to the stop",
                        plain((s.distance * 1e5).round() / 1e5),
                    ),
                ])],
            );
            if let Some(w) = s.warning {
                p.append(&text(&format!("▲ {w}")));
            }
        }),
    );
    let names: Vec<(&str, &str)> = train::MARKETS.iter().map(|m| (m.symbol, m.name)).collect();
    let market = pick("Market", &names, "XAUUSD", move |s| {
        if let Some(m) = train::MARKETS.iter().find(|m| m.symbol == s) {
            contract.set(m.contract);
            // Another market's prices are no use for this one.
            made[2].set_text("");
            made[3].set_text("");
        }
    });
    card(&[
        &heading("Position size"),
        &quiet("For an account in dollars and a usual contract size. Your broker’s own contract may differ: the order ticket uses the real one."),
        &wrapped(&[&market]),
        &inputs,
        &place,
    ])
}

fn ruin() -> gtk::Box {
    let place = column(8);
    let p = place.clone();
    let (inputs, _) = boxes(
        &[
            ("Win rate, %", "45".into()),
            ("Win size, times the risk", "2".into()),
            ("Risk a trade, %", "0.75".into()),
            ("Trades", "100".into()),
            ("Loss you cannot pass, %", "10".into()),
        ],
        Rc::new(move |v| {
            if v.iter().any(|x| !x.is_finite()) {
                return clear_with(&p, &[&text("Give every box a number.")]);
            }
            let (each, even, said) = train::expectancy(v[0], v[1]);
            let r = train::risk_of_ruin(v[0], v[1], v[2], v[3], v[4]);
            let one = |x: f64| plain((x * 10.0).round() / 10.0);
            clear_with(&p, &[
                &figures(&[
                    (&format!("Chance of losing {}%", one(v[4])), format!("{}%", one(r.percent))),
                    ("Average result of a trade", format!("{}{:.2}R", if each < 0.0 { "−" } else { "+" }, each.abs())),
                    ("Win rate to break even", format!("{}%", one(even))),
                    ("Deepest fall, 19 times in 20", format!("{}% or less", one(r.deepest))),
                    ("Losses in a row, 19 times in 20", format!("{} or fewer", r.streak)),
                ]),
                &text(said),
                &curve(r.sample, "One made-up run of these trades"),
                &quiet("One of the 1,000 made-up runs behind these figures, from a balance of 100. It is not a forecast."),
            ]);
        }),
    );
    card(&[&heading("Risk of a deep loss"), &quiet("The same results in a thousand different orders, to show how deep a normal run of losses can go."), &inputs, &place])
}

// ---- live calls ------------------------------------------------------------------

pub fn live_calls() -> gtk::Widget {
    let body = signed_in("The schedule shows here once you are signed in.", || {
        let d = app_desk();
        let remind = loaded(
            "your reminders",
            move || d.0.ask_hub("GET", "/v1/me/live-alerts", None),
            |v: Value, _| {
                let t = Toggle::new(
                    "Remind me",
                    "On your phone and by email, as your details allow.",
                    flag(&v, "on"),
                );
                let me = t.clone();
                t.changed(move |on| {
                    let (d, me) = (app_desk(), me.clone());
                    run(
                        job(move || {
                            d.0.ask_hub("PUT", "/v1/me/live-alerts", Some(&json!({ "on": on })))
                                .map(|_| {
                                    if on {
                                        "Reminders are on.".into()
                                    } else {
                                        "Reminders are off.".into()
                                    }
                                })
                        }),
                        move |ok| {
                            if !ok {
                                me.set(!on);
                            }
                        },
                    );
                });
                let l = gtk::ListBox::builder()
                    .selection_mode(gtk::SelectionMode::None)
                    .css_classes(["boxed-list"])
                    .build();
                l.append(&t.row);
                l.upcast()
            },
        );
        let past = Rc::new(Cell::new(false));
        let calls = redrawn(move |a| {
            let (p, g, old) = (past.clone(), a.clone(), past.get());
            let bar = chips(
                &[("next", "Coming up"), ("past", "Past calls")],
                if old { "past" } else { "next" },
                move |k| {
                    p.set(k == "past");
                    g.draw();
                },
            );
            let d = app_desk();
            let path = if old {
                "/v1/live-calls?past=true"
            } else {
                "/v1/live-calls"
            };
            let all = loaded(
                "the live calls",
                move || d.0.ask_hub("GET", path, None),
                move |v: Value, _| {
                    let all = list(&v, "sessions");
                    if all.is_empty() {
                        return text(if old { "No calls have ended yet. Recordings appear here after each call." } else { "No call is scheduled yet. The next one appears here, and on Home, as soon as it is." }).upcast();
                    }
                    let b = column(12);
                    all.iter().for_each(|c| b.append(&call(c)));
                    b.upcast()
                },
            );
            stack(12, &[&bar, &all]).upcast()
        });
        stack(14, &[&remind, &calls]).upcast()
    });
    super::kit::page(&[&quiet("Live sessions with the traders. Reminders tell you a day and 15 minutes before each call you can join."), &body])
}

fn call(c: &Value) -> gtk::Box {
    let (now, start, minutes, title) = (
        now_ms(),
        int(c, "starts_ms"),
        int(c, "duration_min"),
        json_text(c, "title"),
    );
    let (end, cancelled, may) = (
        start + minutes * 60_000,
        json_text(c, "status") == "cancelled",
        flag(c, "entitled"),
    );
    let state = if cancelled {
        "Cancelled".into()
    } else if now >= end {
        "Ended".into()
    } else if now >= start {
        "● Live now".into()
    } else {
        format!("Starts in {}", train::until(start - now))
    };
    let who = json_text(&c["educator"], "name");
    let about = format!(
        "{}{}, {minutes} min.{}",
        if who.is_empty() {
            String::new()
        } else {
            format!("With {who}. ")
        },
        when(start / 1000),
        if flag(c, "members_only") {
            " Members only."
        } else {
            ""
        }
    );
    let b = card(&[&row(&two(&title, &about), &[&strong(&state)])]);
    let d = json_text(c, "description");
    if !d.is_empty() {
        b.append(&text(&d));
    }
    let (join, recording) = (json_text(c, "join_url"), json_text(c, "recording_url"));
    let acts = wrapped(&[]);
    if may && !join.is_empty() && !cancelled && now < end {
        let j = join.clone();
        acts.append(&named(
            primary("Join the call", move || open_link(&j)),
            &format!("Join {title}. Opens your browser"),
        ));
    }
    if may && !recording.is_empty() {
        acts.append(&named(
            button("Watch the recording", move || open_link(&recording)),
            &format!("Watch the recording of {title}. Opens your browser"),
        ));
    }
    if acts.first_child().is_some() {
        b.append(&acts);
    }
    if !may {
        b.append(&quiet("This call is for members. Link an MT5 account under the brand to get its join link and recording."));
    } else if join.is_empty() && !cancelled && now < start {
        b.append(&quiet("The join link appears here before the call starts."));
    }
    b
}

// ---- events ----------------------------------------------------------------------

pub fn events() -> gtk::Widget {
    let body = signed_in("Events show here once you are signed in.", || {
        let tab = Rc::new(RefCell::new("next".to_string()));
        redrawn(move |a| {
            let (t, g, now) = (tab.clone(), a.clone(), tab.borrow().clone());
            let bar = chips(&[("next", "Coming up"), ("mine", "Your bookings"), ("past", "Past events"), ("hubs", "Hubs"), ("feed", "Your own calendar")], &now, move |k| {
                t.replace(k.into());
                g.draw();
            });
            let body = match now.as_str() {
                "mine" => event_list("your bookings", "/v1/me/rsvps", "You have not booked anything yet."),
                "past" => event_list("the past events", "/v1/events?past=true", "No events have ended yet."),
                "hubs" => hubs(),
                "feed" => feed(),
                _ => event_list("the events", "/v1/events", "Nothing is scheduled yet. The next event appears here, and on Home, as soon as it is."),
            };
            stack(12, &[&bar, &body]).upcast()
        })
        .upcast()
    });
    super::kit::page(&[&quiet("Meet-ups at the hubs and online events. Book a place, or join the waiting list when one is full."), &body])
}

fn event_list(what: &str, path: &'static str, none: &'static str) -> gtk::Widget {
    let d = app_desk();
    loaded(
        what,
        move || d.0.ask_hub("GET", path, None),
        move |v: Value, again| {
            let all = list(&v, "events");
            if all.is_empty() {
                return text(none).upcast();
            }
            let b = column(12);
            all.iter().for_each(|e| b.append(&event(e, again)));
            b.upcast()
        },
    )
}

fn joined(all: &[String]) -> String {
    all.iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(", ")
}

fn hubs() -> gtk::Widget {
    let d = app_desk();
    loaded(
        "the hubs",
        move || d.0.ask_hub("GET", "/v1/hubs", None),
        |v: Value, _| {
            let all = list(&v, "hubs");
            if all.is_empty() {
                return text("No hubs are listed yet.").upcast();
            }
            let b = column(12);
            for h in all {
                let city = json_text(h, "city");
                let c = card(&[
                    &heading(&json_text(h, "name")),
                    &quiet(&if flag(h, "locked") {
                        format!("{city}. The address is shown to members.")
                    } else {
                        joined(&[json_text(h, "address"), city])
                    }),
                ]);
                let d = json_text(h, "description");
                if !d.is_empty() {
                    c.append(&text(&d));
                }
                c.append(&quiet(&format!("{} coming up.", int(h, "upcoming"))));
                b.append(&c);
            }
            b.upcast()
        },
    )
}

/// A private link the member's own calendar reads. It is shown once.
fn feed() -> gtk::Widget {
    let made: std::sync::Arc<std::sync::Mutex<Option<Value>>> = std::sync::Arc::default();
    let (d, m) = (app_desk(), made.clone());
    loaded(
        "your calendar link",
        move || match m.lock().ok().and_then(|mut m| m.take()) {
            Some(v) => Ok(v),
            None => d.0.ask_hub("GET", "/v1/me/calendar-feed", None),
        },
        move |v: Value, again| {
            let (active, path) = (flag(&v, "active"), json_text(&v, "path"));
            let c = card(&[
                &heading("Your bookings in your own calendar"),
                &quiet("A private link that keeps your calendar app up to date. Anyone who has it can see your bookings, so keep it to yourself."),
            ]);
            if path.is_empty() {
                c.append(&text(if active {
                    "A link is in use. It is not shown again; make a new one if you have lost it."
                } else {
                    "No link yet."
                }));
            } else {
                let whole = format!(
                    "{}{path}",
                    crate::service::brand::hub_url(&app().desk.brand)
                );
                let shown = text(&whole);
                shown.set_selectable(true);
                c.append(&notice(&[
                    &strong("Copy it now. It is shown only once."),
                    &shown,
                    &wrapped(&[&button("Copy the link", move || copy(&whole))]),
                ]));
            }
            let (m, g) = (made.clone(), again.clone());
            let make = Rc::new(move || {
                let (d, m, g) = (app_desk(), m.clone(), g.clone());
                let new = job(move || {
                    let v =
                        d.0.ask_hub("POST", "/v1/me/calendar-feed", Some(&json!({})))?;
                    if let Ok(mut m) = m.lock() {
                        *m = Some(v);
                    }
                    Ok(String::new())
                });
                run(new, move |ok| {
                    if ok {
                        g();
                    }
                });
            });
            let acts = wrapped(&[&button(
                if active {
                    "Make a new link"
                } else {
                    "Make a link"
                },
                move || {
                    let make = make.clone();
                    if active {
                        ask("Make a new link?", "The old one stops working, so any calendar that uses it stops updating.", "Make a new one", false, move || make());
                    } else {
                        make();
                    }
                },
            )]);
            if active {
                let g = again.clone();
                acts.append(&work_button(
                    "Stop the link",
                    || {
                        let d = app_desk();
                        Some(job(move || {
                            d.0.ask_hub("DELETE", "/v1/me/calendar-feed", None)
                                .map(|_| "The link no longer works.".into())
                        }))
                    },
                    move || g(),
                ));
            }
            c.append(&acts);
            c.upcast()
        },
    )
}

/// Books, joins the waiting list or lets go, and says what a refusal means.
fn change_place(id: i64, method: &'static str, wait: bool, said: &'static str) -> Job {
    let d = app_desk();
    job(move || {
        let path = format!(
            "/v1/events/{id}/rsvp{}",
            if wait { "?waitlist=true" } else { "" }
        );
        let body = json!({});
        match d.0.hub(method, &path, (method == "PUT").then_some(&body)) {
            Ok(_) => Ok(said.into()),
            Err(e) => {
                let words = d.0.words(&e);
                if e.code == 403 && e.error.to_lowercase().contains("full") {
                    return Err("This event is full. You can join its waiting list.".into());
                }
                Err(if e.code == 403 {
                    "This event is for members only. Link an MT5 account under the brand to join."
                        .into()
                } else {
                    words
                })
            }
        }
    })
}

fn event(e: &Value, again: &Reload) -> gtk::Box {
    let (id, title, now) = (int(e, "id"), json_text(e, "title"), now_ms());
    let end = Some(int(e, "ends_ms"))
        .filter(|v| *v > 0)
        .unwrap_or_else(|| int(e, "starts_ms"));
    let mut booking = json_text(e, "my_booking");
    if booking.is_empty() && flag(e, "rsvp") {
        booking = "booked".into();
    }
    let (left, cancelled) = (
        num_opt(e, "spots_left"),
        json_text(e, "status") == "cancelled",
    );
    let (over, full) = (cancelled || end <= now, left.is_some_and(|l| l <= 0.0));
    let mut places = format!("{} going", int(e, "going"));
    if let Some(room) = num_opt(e, "capacity") {
        let l = left.unwrap_or(room);
        places += &if full {
            ", full".into()
        } else {
            format!(", {l} {} left", if l == 1.0 { "place" } else { "places" })
        };
    }
    if int(e, "waiting") > 0 {
        places += &format!(", {} waiting", int(e, "waiting"));
    }
    let spot = joined(&[json_text(e, "location"), json_text(&e["hub"], "name")]);
    let place = if json_text(e, "kind") == "online" {
        "Online".into()
    } else if !spot.is_empty() {
        spot
    } else if flag(e, "locked") {
        "Place shown to members".into()
    } else {
        "Place to be confirmed".into()
    };
    let repeats = json_text(e, "repeat_every");
    let about = format!(
        "{}. {place}. {places}.{}",
        when(int(e, "starts_ms") / 1000),
        if repeats.is_empty() {
            String::new()
        } else {
            format!(" Every {repeats}.")
        }
    );

    let change = |label: &str, method: &'static str, wait: bool, said: &'static str| {
        let g = again.clone();
        named(
            work_button(
                label,
                move || Some(change_place(id, method, wait, said)),
                move || g(),
            ),
            &format!("{label}: {title}"),
        )
    };
    let act: gtk::Widget = if over {
        quiet(if cancelled {
            "Cancelled"
        } else if flag(e, "attended") {
            "✓ You were there"
        } else {
            "Ended"
        })
        .upcast()
    } else if booking == "booked" {
        let (t, g) = (title.clone(), again.clone());
        named(
            button("Cancel my place", move || {
                let g = g.clone();
                ask(
                    &format!("Cancel your place at {t}?"),
                    "Someone on the waiting list may take it.",
                    "Cancel my place",
                    true,
                    move || {
                        let g = g.clone();
                        run(
                            change_place(id, "DELETE", false, "Your place is cancelled."),
                            move |_| g(),
                        );
                    },
                );
            }),
            &format!("Cancel my place at {title}"),
        )
        .upcast()
    } else if booking == "waiting" {
        change(
            "Leave the waiting list",
            "DELETE",
            false,
            "You left the waiting list.",
        )
        .upcast()
    } else if flag(e, "locked") {
        quiet("Members only").upcast()
    } else if !flag_or(e, "booking_open", true) {
        quiet("Booking is closed").upcast()
    } else if full {
        change(
            "Join the waiting list",
            "PUT",
            true,
            "You are on the waiting list.",
        )
        .upcast()
    } else {
        let b = change("Book a place", "PUT", false, "Your place is booked.");
        b.add_css_class("suggested-action");
        b.upcast()
    };
    let c = card(&[&row(&two(&title, &about), &[&act])]);
    let d = json_text(e, "description");
    if !d.is_empty() {
        c.append(&text(&d));
    }
    if booking == "booked" {
        c.append(&text("✓ You have a place."));
    } else if booking == "waiting" {
        let at = num_opt(e, "waiting_position").map_or(String::new(), |p| format!("number {p} "));
        c.append(&text(&format!("○ You are {at}on the waiting list.")));
    }
    let (join, acts) = (json_text(e, "join_url"), wrapped(&[]));
    if !join.is_empty() && !over {
        acts.append(&named(
            button("Join online", move || open_link(&join)),
            &format!("Join {title}. Opens your browser"),
        ));
    }
    if booking == "booked" && !over {
        acts.append(&named(
            button("Save for my calendar…", move || {
                let d = app_desk();
                save_file("event.ics", move || {
                    d.0.picture(&format!("/v1/events/{id}/ics"))
                });
            }),
            &format!("Save {title} for my calendar"),
        ));
    }
    if acts.first_child().is_some() {
        c.append(&acts);
    }
    c
}

// ---- traders ---------------------------------------------------------------------

pub fn traders() -> gtk::Widget {
    let body = signed_in("The traders show here once you are signed in.", || {
        let one = Rc::new(Cell::new(0));
        redrawn(move |a| {
            if one.get() == 0 {
                all_traders(&one, a)
            } else {
                trader(&one, a)
            }
        })
        .upcast()
    });
    super::kit::page(&[
        &quiet("The brand’s traders and teachers, what they teach and how they suggest you learn."),
        &body,
    ])
}

fn followers(t: &Value) -> String {
    let n = int(t, "followers");
    format!("{n} {}", if n == 1 { "follower" } else { "followers" })
}

fn follow(t: &Value, again: &Reload) -> gtk::Button {
    let (on, id, name, g) = (
        flag(t, "following"),
        json_text(t, "id"),
        json_text(t, "name"),
        again.clone(),
    );
    let b = work_button(
        if on { "✓ Following. Stop" } else { "Follow" },
        move || {
            let (d, path, body) = (app_desk(), format!("/v1/follows/{}", seg(&id)), json!({}));
            Some(job(move || {
                d.0.ask_hub(
                    if on { "DELETE" } else { "PUT" },
                    &path,
                    (!on).then_some(&body),
                )
                .map(|_| String::new())
            }))
        },
        move || g(),
    );
    named(
        b,
        &format!("{} {name}", if on { "Stop following" } else { "Follow" }),
    )
}

fn all_traders(one: &Rc<Cell<i64>>, a: &Again) -> gtk::Widget {
    let (d, one, a) = (app_desk(), one.clone(), a.clone());
    loaded(
        "the traders",
        move || d.0.ask_hub("GET", "/v1/traders", None),
        move |v: Value, again| {
            let all = list(&v, "traders");
            if all.is_empty() {
                return text("No traders are listed yet.").upcast();
            }
            let cards = columns(&[]);
            for t in all {
                let (name, id) = (json_text(t, "name"), int(t, "id"));
                let c = card(&[&heading(&name)]);
                for s in [json_text(t, "headline")].iter().filter(|s| !s.is_empty()) {
                    c.append(&text(s));
                }
                c.append(&quiet(
                    format!("{}\n{}", words(t, "specialities").join(", "), followers(t)).trim(),
                ));
                let (o, g) = (one.clone(), a.clone());
                let see = button("See their page", move || {
                    o.set(id);
                    g.draw();
                });
                c.append(&wrapped(&[
                    &named(see, &format!("See the page of {name}")),
                    &follow(t, again),
                ]));
                cards.append(&c);
            }
            cards.upcast()
        },
    )
}

fn trader(one: &Rc<Cell<i64>>, a: &Again) -> gtk::Widget {
    let (id, d, o, g) = (one.get(), app_desk(), one.clone(), a.clone());
    let back = link("‹ All traders", move || {
        o.set(0);
        g.draw();
    });
    let body = loaded(
        "this trader",
        move || d.0.ask_hub("GET", &format!("/v1/traders/{id}"), None),
        |v: Value, again| {
            let t = &v["trader"];
            if !t.is_object() {
                return text("This trader is no longer listed.").upcast();
            }
            let (name, face) = (json_text(t, "name"), json_text(t, "avatar_url"));
            let c = card(&[]);
            if face.starts_with('/') {
                c.append(&picture(&face, &format!("Photo of {name}"), 96));
            }
            c.append(&heading(&name));
            let special = words(t, "specialities").join(", ");
            for (s, faint) in [
                (json_text(t, "headline"), false),
                (
                    if special.is_empty() {
                        format!("{}.", followers(t))
                    } else {
                        format!("{special}. {}.", followers(t))
                    },
                    true,
                ),
                (json_text(t, "bio"), false),
            ] {
                if !s.is_empty() {
                    c.append(&if faint { quiet(&s) } else { text(&s) });
                }
            }
            c.append(&wrapped(&[
                &follow(t, again),
                &named(
                    go_button("Charts they share", "/shared-charts"),
                    &format!("Charts {name} shares"),
                ),
            ]));
            let b = stack(14, &[&c]);
            let notes = json_text(t, "learning_notes");
            if !notes.is_empty() {
                b.append(&card(&[
                    &heading("How they suggest you learn"),
                    &text(&notes),
                ]));
            }
            let path = list(t, "path");
            if !path.is_empty() {
                let c = card(&[&heading("Their learning path")]);
                for (i, p) in path.iter().enumerate() {
                    let (title, url, course) = (
                        json_text(p, "title"),
                        json_text(p, "url"),
                        json_text(p, "course_id"),
                    );
                    let left = two(&format!("{}. {title}", i + 1), &json_text(p, "note"));
                    if url.starts_with("https://") {
                        c.append(&row(
                            &left,
                            &[&named(
                                button("Open", move || open_link(&url)),
                                &format!("Open {title} in your browser"),
                            )],
                        ));
                    } else if !course.is_empty() {
                        c.append(&row(
                            &left,
                            &[&named(
                                button("Open the course", move || {
                                    app().go(&format!("/training/{}", seg(&course)))
                                }),
                                &format!("Open {title}"),
                            )],
                        ));
                    } else {
                        c.append(&left);
                    }
                }
                b.append(&c);
            }
            b.upcast()
        },
    );
    stack(12, &[&wrapped(&[&back]), &body]).upcast()
}
