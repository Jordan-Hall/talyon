//! Drawings shared between members: follow a trader's, copy them onto your
//! own charts, or share yours.

use adw::prelude::*;
use gtk4 as gtk;
use libadwaita as adw;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::app;
use super::kit::*;
use crate::core::drawings::{Drawing, Kind};
use crate::core::json::{flag, int, list, num_opt, text as json_text};
use crate::core::markets::{market_key, now_ms, TIMEFRAMES};
use crate::core::money::{plain, typed};
use crate::core::orders::uuid;
use crate::core::shared_charts::{self as core, AUDIENCES, USUAL};

const ELSEWHERE: &str = "Nothing was changed: the chart changed somewhere else meanwhile. The newest version is shown now. Look at it, then try again.";

/// What the parts of the page share: the chart that is open, and how to read
/// each part again.
struct Desk {
    open: Cell<i64>,
    one: gtk::Box,
    charts: gtk::Box,
    all: RefCell<Vec<Value>>,
    scope: RefCell<String>,
    find: gtk::SearchEntry,
    list: RefCell<Option<Reload>>,
    detail: RefCell<Option<Reload>>,
}

fn me() -> i64 {
    app().desk.auth.user().map_or(0, |u| u.id)
}

pub fn page() -> gtk::Widget {
    let intro = quiet("Share drawings with your brand or your followers. Your trades, balance and account stay private.");
    super::kit::page(&[
        &intro,
        &signed_in("Shared charts show here once you are signed in.", desk),
    ])
}

fn desk() -> gtk::Widget {
    let find = gtk::SearchEntry::builder()
        .placeholder_text("Trader, market or timeframe")
        .width_request(260)
        .build();
    find.update_property(&[gtk::accessible::Property::Label("Search shared charts")]);
    let d = Rc::new(Desk {
        open: Cell::new(0),
        one: column(0),
        charts: column(10),
        all: RefCell::default(),
        scope: RefCell::new("all".into()),
        find,
        list: RefCell::default(),
        detail: RefCell::default(),
    });
    let x = d.clone();
    d.find.connect_search_changed(move |_| x.filter());
    let x = Rc::downgrade(&d);
    let show = pick(
        "Show",
        &[
            ("all", "All I can see"),
            ("mine", "My charts"),
            ("copied", "Copied to my charts"),
        ],
        "all",
        move |s| {
            if let Some(d) = x.upgrade() {
                d.scope.replace(s.into());
                d.filter();
            }
        },
    );
    let (desk, x) = (app_desk(), d.clone());
    let charts = loaded(
        "the shared charts",
        move || desk.0.ask_hub("GET", "/v1/charts", None),
        move |v: Value, again| {
            x.list.replace(Some(again.clone()));
            x.all
                .replace(list(&v, "charts").into_iter().cloned().collect());
            x.filter();
            if x.charts.parent().is_some() {
                x.charts.unparent();
            }
            card(&[&heading("Charts"), &x.charts]).upcast()
        },
    );
    let body = stack(
        16,
        &[
            &wrapped(&[&stack(4, &[&quiet("Search shared charts"), &d.find]), &show]),
            &d.one,
            &charts,
            &d.create(),
            &traders(&d),
        ],
    );
    // What others share changes by itself; nothing is taken from under someone typing.
    let x = Rc::downgrade(&d);
    every(20, &body, move || {
        let Some(d) = x.upgrade() else { return };
        d.again();
        let busy = d.one.focus_child().is_some() || app().window.visible_dialog().is_some();
        if d.open.get() > 0 && !busy {
            d.read_detail();
        }
    });
    body.upcast()
}

impl Desk {
    fn again(&self) {
        let f = self.list.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    fn read_detail(&self) {
        let f = self.detail.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    fn filter(self: &Rc<Self>) {
        clear(&self.charts);
        let (all, me) = (self.all.borrow(), me());
        let found = core::found(&all, me, &self.scope.borrow(), &self.find.text());
        if found.is_empty() {
            self.charts.append(&text(if all.is_empty() {
                "Nothing is shared yet. Make the first chart below."
            } else {
                "No chart matches. Try fewer words, or show all."
            }));
        }
        for c in found {
            let (id, title) = (
                int(c, "id"),
                format!("{} {}", json_text(c, "symbol"), json_text(c, "timeframe")),
            );
            let who = if core::owner(c) == me {
                "Yours".to_string()
            } else {
                format!("By {}", json_text(&c["owner"], "name"))
            };
            let about = format!(
                "{who}. {}.{}",
                core::audience(&json_text(c, "visibility")),
                if flag(c, "copying") {
                    " ✓ Copied to your charts."
                } else {
                    ""
                }
            );
            let (x, t) = (self.clone(), title.clone());
            self.charts.append(&row(
                &two(&title, &about),
                &[&named(
                    button("Open", move || x.show(id, &t)),
                    &format!("Open {title}, {who}"),
                )],
            ));
        }
    }

    fn show(self: &Rc<Self>, id: i64, title: &str) {
        self.open.set(id);
        clear(&self.one);
        let (d, x, t) = (app_desk(), Rc::downgrade(self), title.to_string());
        self.one.append(&loaded(
            &format!("{title}, shared chart"),
            move || d.0.ask_hub("GET", &format!("/v1/charts/{id}"), None),
            move |v: Value, again| {
                let Some(d) = x.upgrade() else {
                    return column(0).upcast();
                };
                d.detail.replace(Some(again.clone()));
                d.detail(&v, id, &t)
            },
        ));
        // It opens over the list, which may be further down than what is on screen.
        let one = self.one.clone();
        gtk::glib::idle_add_local_once(move || super::settings::show_widget(one.upcast_ref()));
    }

    fn shut(&self) {
        self.open.set(0);
        self.detail.replace(None);
        clear(&self.one);
    }

    /// A button that changes the chart as it was shown. If it changed
    /// elsewhere meanwhile, nothing is sent over that: it is read again first.
    fn change(
        self: &Rc<Self>,
        label: &str,
        method: &'static str,
        path: String,
        body: impl Fn() -> Result<Option<Value>, String> + 'static,
        done: &str,
    ) -> gtk::Button {
        let (x, done) = (self.clone(), done.to_string());
        let make = move || {
            let body = match body() {
                Ok(b) => b,
                Err(e) => {
                    problem(&e);
                    return None;
                }
            };
            Some(send(method, path.clone(), body, done.clone()))
        };
        work_button(label, make, move || x.changed())
    }

    fn changed(&self) {
        self.read_detail();
        self.again();
    }

    fn detail(self: &Rc<Self>, v: &Value, id: i64, title: &str) -> gtk::Widget {
        let chart = &v["chart"];
        let (symbol, version, mine) = (
            json_text(chart, "symbol"),
            int(v, "version"),
            core::owner(chart) == me(),
        );
        let at = format!("expected_version={version}");
        let who = if mine {
            "yours".to_string()
        } else {
            format!("by {}", json_text(&chart["owner"], "name"))
        };
        let x = self.clone();
        let c = card(&[&row(
            &heading(&format!("{title}, {who}")),
            &[&named(
                button("Close", move || x.shut()),
                &format!("Close {title}"),
            )],
        )]);
        let s = symbol.clone();
        let acts = wrapped(&[&button("Open this market", move || app().show_market(&s))]);
        if !mine {
            let copying = flag(v, "copying");
            let b = if copying {
                self.change(
                    "Stop copying",
                    "DELETE",
                    format!("/v1/charts/{id}/copy"),
                    || Ok(None),
                    "These drawings are off your charts.",
                )
            } else {
                self.change(
                    "Copy to my charts",
                    "PUT",
                    format!("/v1/charts/{id}/copy?{at}"),
                    || Ok(None),
                    &format!(
                        "These drawings are on your {symbol} charts, and follow every change."
                    ),
                )
            };
            if !copying {
                b.add_css_class("suggested-action");
            }
            acts.append(&b);
        }
        c.append(&acts);
        let drawings = list(v, "drawings");
        if drawings.is_empty() {
            c.append(&text("No drawings yet."));
        }
        for d in &drawings {
            c.append(&self.drawing(d, id, &at, mine));
        }
        if mine {
            self.owned(&c, chart, &drawings, id, &at, title);
        }
        c.upcast()
    }

    fn drawing(self: &Rc<Self>, d: &Value, chart: i64, at: &str, mine: bool) -> gtk::Box {
        let name = core::name(d);
        let about = format!(
            "{}{}{}",
            core::words(d, local),
            if flag(d, "estimated") {
                ". Estimated from a picture"
            } else {
                ""
            },
            if flag(d, "alert") {
                ". Alerts when price gets there"
            } else {
                ""
            }
        );
        let path = format!(
            "/v1/charts/{chart}/drawings/{}?{at}",
            crate::core::json::seg(&json_text(d, "id"))
        );
        if !mine {
            return row(&two(&name, &about), &[]);
        }
        let (x, d, n, p) = (self.clone(), d.clone(), name.clone(), path.clone());
        let edit = named(
            button("Edit", move || x.edit(&d, &n, &p)),
            &format!("Edit {name}"),
        );
        let (x, n) = (self.clone(), name.clone());
        let gone = named(
            button("Remove", move || {
                let (x, p) = (x.clone(), path.clone());
                ask(
                    &format!("Remove {n}?"),
                    "Everyone who follows or copied this chart loses it too.",
                    "Remove",
                    true,
                    move || {
                        let x = x.clone();
                        run(
                            send("DELETE", p.clone(), None, "Removed.".into()),
                            move |_| x.changed(),
                        );
                    },
                );
            }),
            &format!("Remove {name}"),
        );
        row(&two(&name, &about), &[&edit, &gone])
    }

    fn edit(self: &Rc<Self>, d: &Value, name: &str, path: &str) {
        let or = |s: String, usual: &str| if s.is_empty() { usual.to_string() } else { s };
        let ((lb, label), (cb, colour), (wb, width)) = (
            field("Label", &json_text(d, "text"), "", 28),
            field(
                "Colour, as # and six figures",
                &or(json_text(d, "colour"), USUAL),
                USUAL,
                12,
            ),
            field(
                "Line width",
                &plain(num_opt(d, "width").unwrap_or(1.0)),
                "1",
                8,
            ),
        );
        let frame = Rc::new(RefCell::new(json_text(d, "timeframe")));
        let f = frame.clone();
        let frames: Vec<(&str, &str)> = std::iter::once(("", "Every timeframe"))
            .chain(TIMEFRAMES.iter().map(|t| (*t, *t)))
            .collect();
        let on = pick("Shown on", &frames, &frame.borrow(), move |v| {
            f.replace(v.into());
        });
        let body = stack(10, &[&lb, &wrapped(&[&cb, &wb, &on])]);
        let alert = gtk::CheckButton::builder()
            .label("Alert when price gets there")
            .active(flag(d, "alert"))
            .build();
        if core::can_alert(d) {
            body.append(&alert);
        }
        let (d, path, x) = (d.clone(), path.to_string(), self.clone());
        let make = move || {
            let body = core::edited(
                &d,
                &label.text(),
                &colour.text(),
                typed(&width.text()).unwrap_or(0.0),
                &frame.borrow(),
                alert.is_active(),
            );
            core::problem(&body).map_or_else(
                || Ok(send("PUT", path.clone(), Some(body), "Saved.".into())),
                Err,
            )
        };
        form(&format!("Edit {name}"), &body, "Save", make, move || {
            x.changed()
        });
    }

    /// What only the owner can do: add drawings, choose who sees them, delete it.
    fn owned(
        self: &Rc<Self>,
        c: &gtk::Box,
        chart: &Value,
        drawings: &[&Value],
        id: i64,
        at: &str,
        title: &str,
    ) {
        let symbol = json_text(chart, "symbol");
        c.append(&heading(&format!("Add from my {symbol} chart")));
        let set = app().drawings_for(&market_key(&symbol));
        let own: Vec<(String, Value)> = set
            .borrow()
            .items
            .iter()
            .filter(|d| drawings.iter().all(|x| json_text(x, "id") != d.id))
            .filter_map(|d| Some((d.id.clone(), core::body(d, "", "")?)))
            .collect();
        if own.is_empty() {
            c.append(&quiet(&format!("There is nothing to add. Draw a line or a box, or write words, on your {symbol} chart, then come back.")));
        }
        for (mine, body) in own {
            let (name, place) = (core::name(&body), core::words(&body, local));
            let b = self.change(
                "Share it",
                "PUT",
                format!("/v1/charts/{id}/drawings/{mine}?{at}"),
                move || Ok(Some(body.clone())),
                "Shared.",
            );
            c.append(&row(
                &two(&name, &place),
                &[&named(b, &format!("Share {name} {place}"))],
            ));
        }
        let ((pb, price), (lb, label)) = (field("Price", "", "", 12), field("Label", "", "", 18));
        let add = self.change(
            "Add a line at this price",
            "PUT",
            format!("/v1/charts/{id}/drawings/{}?{at}", uuid()),
            move || {
                let p = typed(&price.text()).ok_or("Write the price as a number.")?;
                let body = core::body(
                    &Drawing::new(Kind::Horizontal, now_ms() / 1000, p),
                    label.text().trim(),
                    "",
                )
                .ok_or("Write the price as a number.")?;
                core::problem(&body).map_or(Ok(Some(body)), Err)
            },
            "Added.",
        );
        add.set_valign(gtk::Align::End);
        c.append(&wrapped(&[&pb, &lb, &add]));

        c.append(&heading("Sharing"));
        let seen = Rc::new(RefCell::new(json_text(chart, "visibility")));
        let s = seen.clone();
        c.append(&wrapped(&[&pick(
            "Who can see it",
            &AUDIENCES,
            &seen.borrow(),
            move |v| {
                s.replace(v.into());
            },
        )]));
        let live = gtk::CheckButton::builder()
            .active(flag(chart, "live"))
            .child(&two(
                "Send changes as they happen",
                "Off: others see a change when they next open the chart.",
            ))
            .build();
        c.append(&live);
        let frame = json_text(chart, "timeframe");
        let save = self.change("Save sharing", "PATCH", format!("/v1/charts/{id}?{at}"), move || Ok(Some(json!({ "visibility": seen.borrow().clone(), "live": live.is_active(), "timeframe": frame }))), "Saved.");
        let (x, title, path) = (
            self.clone(),
            title.to_string(),
            format!("/v1/charts/{id}?{at}"),
        );
        let gone = button("Delete this chart", move || {
            let (x, t, p) = (x.clone(), title.clone(), path.clone());
            ask(&format!("Delete {title}?"), "Its shared drawings go too, also for everyone who copied them. The drawings on your own chart stay.", "Delete", true, move || {
                let x = x.clone();
                run(send("DELETE", p.clone(), None, format!("{t} is deleted.")), move |ok| {
                    if ok {
                        x.shut();
                    } else {
                        x.read_detail();
                    }
                    x.again();
                });
            });
        });
        c.append(&wrapped(&[&save, &gone]));
    }

    fn create(self: &Rc<Self>) -> gtk::Box {
        let first = app()
            .state
            .borrow()
            .panes
            .first()
            .map_or("XAUUSD".into(), |p| market_key(&p.symbol));
        let (mb, market) = field("Market", &first, "XAUUSD", 12);
        let (frame, seen) = (
            Rc::new(RefCell::new("M15".to_string())),
            Rc::new(RefCell::new("private".to_string())),
        );
        let (f, s) = (frame.clone(), seen.clone());
        let frames: Vec<(&str, &str)> = TIMEFRAMES.iter().map(|t| (*t, *t)).collect();
        let row = wrapped(&[
            &mb,
            &pick("Timeframe", &frames, "M15", move |v| {
                f.replace(v.into());
            }),
            &pick("Who can see it", &AUDIENCES, "private", move |v| {
                s.replace(v.into());
            }),
        ]);
        let make = gtk::Button::with_label("Make the chart");
        make.add_css_class("suggested-action");
        let x = self.clone();
        make.connect_clicked(move |b| {
            let symbol = market.text().trim().to_uppercase();
            if symbol.is_empty() {
                return problem("Choose a market first.");
            }
            b.set_sensitive(false);
            let body = json!({ "symbol": symbol, "timeframe": frame.borrow().clone(), "visibility": seen.borrow().clone(), "live": true });
            let (d, b, x) = (app_desk(), b.clone(), x.clone());
            work(move || d.0.ask_hub("POST", "/v1/charts", Some(&body)), move |r| {
                b.set_sensitive(true);
                match r {
                    Ok(v) => {
                        let c = &v["chart"];
                        x.again();
                        x.show(int(c, "id"), &format!("{} {}", json_text(c, "symbol"), json_text(c, "timeframe")));
                    }
                    Err(e) => problem(&e),
                }
            });
        });
        card(&[
            &heading("Share a chart"),
            &quiet("Make it first, then add drawings from your own chart of that market."),
            &row,
            &wrapped(&[&make]),
        ])
    }
}

fn send(method: &'static str, path: String, body: Option<Value>, done: String) -> Job {
    let d = app_desk();
    job(move || {
        if d.0.change_chart(method, &path, body.as_ref())? {
            Ok(done)
        } else {
            Err(ELSEWHERE.into())
        }
    })
}

fn traders(d: &Rc<Desk>) -> gtk::Widget {
    let (desk, x) = (app_desk(), d.clone());
    loaded(
        "the traders to follow",
        move || desk.0.ask_hub("GET", "/v1/providers", None),
        move |v: Value, again| {
            let all = list(&v, "providers");
            if all.is_empty() {
                return column(0).upcast();
            }
            let c = card(&[&heading("Traders to follow")]);
            for p in all {
                let (following, name, id, n) = (
                    flag(p, "following"),
                    json_text(p, "name"),
                    int(p, "id"),
                    int(p, "charts"),
                );
                let about = format!(
                    "{n} shared {}{}",
                    if n == 1 { "chart" } else { "charts" },
                    if following {
                        ". ✓ You follow them"
                    } else {
                        ""
                    }
                );
                let label = if following {
                    "Stop following"
                } else {
                    "Follow"
                };
                let (x, g, said) = (
                    x.clone(),
                    again.clone(),
                    if following {
                        format!("You no longer follow {name}.")
                    } else {
                        format!("You follow {name}.")
                    },
                );
                let b = work_button(
                    label,
                    move || {
                        let (d, said) = (app_desk(), said.clone());
                        Some(job(move || {
                            d.0.ask_hub(
                                if following { "DELETE" } else { "PUT" },
                                &format!("/v1/follows/{id}"),
                                None,
                            )
                            .map(|_| said)
                        }))
                    },
                    move || {
                        g();
                        x.again();
                    },
                );
                c.append(&row(
                    &two(&name, &about),
                    &[&named(b, &format!("{label} {name}"))],
                ));
            }
            c.upcast()
        },
    )
}
