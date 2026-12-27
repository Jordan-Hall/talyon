//! The menus of a chart: its studies, drawing, how it looks and what it shows.
//! One list that turns its own pages, so nothing opens on top of anything.

use adw::prelude::*;
use gtk::glib;
use gtk4 as gtk;
use libadwaita as adw;
use serde_json::json;
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::app;
use super::chart_orders::pop;
use super::chart_page::{known_markets, Pane, Slot};
use super::kit::{more as more_of, *};
use crate::core::chart_box::ChartBox;
use crate::core::chart_view::{Style, KINDS, NEEDS_RANGE, TRADE_BAR, VOLUME};
use crate::core::drawings::{Drawing, Kind as Tool};
use crate::core::markets::{now_ms, with_symbol};
use crate::core::money::{plain, typed};
use crate::core::saved_views as views;
use crate::core::scripts as core;
use crate::core::studies::{self, MODES};

/// What a page of the menu needs: its chart, and a way to turn to another page.
#[derive(Clone)]
struct Menu {
    pane: Rc<Pane>,
    body: gtk::Box,
    pop: gtk::Popover,
}

impl Menu {
    fn open(pane: &Rc<Pane>, at: &gtk::Button, page: &str) {
        let body = column(6);
        body.set_width_request(320);
        let scroll = gtk::ScrolledWindow::builder()
            .child(&body)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(520)
            .build();
        let m = Self {
            pane: pane.clone(),
            body,
            pop: pop(at, &scroll),
        };
        m.show(page);
    }

    fn show(&self, page: &str) {
        clear(&self.body);
        match page {
            "show" => self.shows(),
            "studies" => self.on_chart(),
            "add" => self.add(),
            "look" => self.look(),
            "compare" => self.compare(),
            "views" => self.views(),
            p if p.starts_with("set:") => self.settings(&p[4..]),
            p if p.starts_with("script:") => self.script(&p[7..]),
            _ => self.first(),
        }
    }

    fn turn(&self, page: &str) -> impl Fn() + 'static {
        let (m, page) = (self.clone(), page.to_string());
        move || m.show(&page)
    }

    /// Does something to the chart and shuts the menu.
    fn act(&self, f: impl Fn(&Rc<Pane>) + 'static) -> impl Fn() + 'static {
        let m = self.clone();
        move || {
            m.pop.popdown();
            f(&m.pane);
        }
    }

    fn head(&self, title: &str, back: &str) {
        self.body.append(&row(
            &heading(title),
            &[&named(button("‹", self.turn(back)), "Back")],
        ));
    }

    fn go(&self, label: &str, about: &str, page: &str) {
        let b = gtk::Button::builder()
            .child(&row(&two(label, about), &[&gtk::Label::new(Some("›"))]))
            .build();
        b.add_css_class("flat");
        let f = self.turn(page);
        b.connect_clicked(move |_| f());
        self.body.append(&b);
    }

    fn first(&self) {
        let v = self.pane.view();
        let off = v.off.len();
        self.go(
            "Show on the chart",
            &if off == 0 {
                "Everything is shown".to_string()
            } else {
                format!("{off} hidden")
            },
            "show",
        );
        let n = v.studies.len();
        let volume = if v.volume == "off" { "" } else { " and volume" };
        self.go(
            "On this chart",
            &format!("{n} {}{volume}", if n == 1 { "study" } else { "studies" }),
            "studies",
        );
        self.go(
            "Look",
            "Candles, volume, Buy and Sell, scale, another market",
            "look",
        );
        self.go(
            "Saved views",
            "Keep these charts under a name, or open one",
            "views",
        );
        let add = |label: &str, on: bool, f: Box<dyn Fn(&Rc<Pane>)>| {
            let b = link(label, self.act(move |p| f(p)));
            if let Some(words) = b.child() {
                words.set_halign(gtk::Align::Start);
            }
            self.body.append(&usable(b, on));
        };
        if self.pane.replaying() {
            add("Stop the replay", true, Box::new(|p| p.end_replay()));
        } else {
            add("Replay the past", true, Box::new(|p| p.start_replay()));
        }
        add("Fit the price scale", true, Box::new(|p| p.chart.fit()));
        add(
            "Jump to the latest candle",
            true,
            Box::new(|p| p.chart.latest()),
        );
        let own = matches!(self.pane.at, Slot::Window(_));
        if !own {
            add(
                "Another chart beside this one",
                Pane::can_add(),
                Box::new(|p| p.add_chart()),
            );
        }
        add(
            if own {
                "Another window like this"
            } else {
                "Open in its own window"
            },
            true,
            Box::new(|p| super::chart_window::another(p.saved())),
        );
        if own || app().state.borrow().panes.len() > 1 {
            add(
                if own {
                    "Close this window"
                } else {
                    "Close this chart"
                },
                true,
                Box::new(|p| p.remove_chart()),
            );
        }
        add(
            "Chart settings",
            true,
            Box::new(|_| app().go("/settings/chart")),
        );
    }

    fn tick(&self, label: &str, on: bool, f: impl Fn(&Rc<Pane>, bool) + 'static) {
        let c = gtk::CheckButton::builder().label(label).active(on).build();
        let p = self.pane.clone();
        c.connect_toggled(move |c| f(&p, c.is_active()));
        self.body.append(&c);
    }

    fn shows(&self) {
        self.head("Show on the chart", "");
        let v = self.pane.view();
        for (key, label) in KINDS.into_iter().filter(|k| shown_here(k.0)) {
            self.tick(label, v.shows(key), move |p, on| {
                p.change(|v| v.show(key, on));
                if key == "trades" && !on {
                    p.orders.clear();
                }
            });
        }
        self.tick("Yesterday’s high and low", v.levels, |p, on| {
            p.change(|v| v.levels = on)
        });
    }

    /// Charts saved under a name: the member's own on every app when signed
    /// in, this computer's until then.
    fn views(&self) {
        self.head("Saved views", "");
        let (name_box, name) = field("Save these charts as", "", "Gold morning", 24);
        name.set_max_length(60);
        let beside = (app().state.borrow().panes.len() > 1
            && matches!(self.pane.at, Slot::Page(_)))
        .then(|| {
            gtk::CheckButton::builder()
                .label("With the charts beside this one")
                .active(true)
                .build()
        });
        let m = self.clone();
        let (n, b) = (name.clone(), beside.clone());
        let keep = Rc::new(move |id: Option<String>, said: Option<String>| {
            let name = said.unwrap_or_else(|| n.text().to_string());
            let mut state = app().state.borrow().clone();
            match m.pane.at {
                Slot::Page(i) => state.panes.swap(0, i),
                Slot::Window(_) => state.panes = vec![m.pane.saved()],
            }
            let (beside, now) = (b.as_ref().is_some_and(|b| b.is_active()), now_ms());
            m.edit_views(
                move |saved| views::save(saved, id.as_deref(), &name, &state, beside, now),
                "The view is saved.",
            );
        });
        let k = keep.clone();
        name.connect_activate(move |_| k(None, None));
        self.body.append(&name_box);
        if let Some(b) = &beside {
            self.body.append(b);
        }
        let k = keep.clone();
        self.body
            .append(&wrapped(&[&primary("Save view", move || k(None, None))]));
        let signed = app().desk.signed_in();
        let local = app().state.borrow().views.clone();
        let count = views::all(&local).len();
        if signed && count > 0 {
            let m = self.clone();
            self.body.append(&wrapped(&[&button(&if count == 1 { "Add the view saved on this computer".to_string() } else { format!("Add {count} views saved on this computer") }, move || {
                let (d, mine, m) = (app_desk(), app().state.borrow().views.clone(), m.clone());
                work(move || d.0.edit_workspace(|s| Ok(views::adopt(s, &mine))), move |r| match r {
                    Ok(there) => {
                        app().change(|s| there.iter().for_each(|id| views::delete(&mut s.views, id)));
                        if views::all(&app().state.borrow().views).is_empty() {
                            tell("Added. They are on all your apps now.");
                        } else {
                            problem(&format!("You have {} views, the most there can be. Delete one to add the rest.", views::MOST));
                        }
                        m.show("views");
                    }
                    Err(e) => problem(&e),
                });
            })]));
        }
        let (d, m) = (app_desk(), self.clone());
        self.body.append(&loaded(
            "your views",
            move || {
                if signed {
                    d.0.workspace().map(|w| w.1)
                } else {
                    Ok(local.clone())
                }
            },
            move |saved, _| {
                let b = column(8);
                let all = views::all(&saved);
                if all.is_empty() {
                    b.append(&quiet(
                        "No saved views yet. Name these charts above to keep them.",
                    ));
                }
                for v in all {
                    let more = match v.beside {
                        0 => String::new(),
                        1 => ", 1 chart beside it".into(),
                        n => format!(", {n} charts beside it"),
                    };
                    let left = two(
                        &v.name,
                        &format!(
                            "{} {}{more}{}",
                            v.symbol,
                            v.timeframe,
                            if v.in_use { ". ✓ In use" } else { "" }
                        ),
                    );
                    let (x, id) = (m.clone(), v.id.clone());
                    let open = named(
                        button("Open", move || x.open_view(&id)),
                        &format!("Open {}", v.name),
                    );
                    let (k, x, id, id2, n) = (
                        keep.clone(),
                        m.clone(),
                        v.id.clone(),
                        v.id.clone(),
                        v.name.clone(),
                    );
                    let n2 = v.name.clone();
                    let acts = more_of(
                        &v.name,
                        vec![
                            (
                                "Save these charts over it",
                                Box::new(move || k(Some(id.clone()), Some(n.clone())))
                                    as Box<dyn Fn()>,
                            ),
                            (
                                "Delete view",
                                Box::new(move || {
                                    let id = id2.clone();
                                    x.edit_views(
                                        move |s| {
                                            views::delete(s, &id);
                                            Ok(())
                                        },
                                        &format!("{n2} is deleted."),
                                    );
                                }),
                            ),
                        ],
                    );
                    b.append(&row(&left, &[&open, &acts]));
                }
                if !signed {
                    b.append(&quiet(
                        "Saved on this computer. Sign in to use them on your other apps.",
                    ));
                }
                b.upcast()
            },
        ));
    }

    fn edit_views(
        &self,
        change: impl Fn(&mut serde_json::Value) -> Result<(), String> + Send + 'static,
        said: &str,
    ) {
        let (m, said) = (self.clone(), said.to_string());
        let done = move |r: Result<(), String>| match r {
            Ok(()) => {
                tell(&said);
                m.show("views");
            }
            Err(e) => problem(&e),
        };
        if app().desk.signed_in() {
            let d = app_desk();
            work(move || d.0.edit_workspace(change), done);
        } else {
            let mut now = app().state.borrow().views.clone();
            let r = change(&mut now);
            if r.is_ok() {
                app().change(|s| s.views = now);
            }
            done(r);
        }
    }

    fn open_view(&self, id: &str) {
        let (mut state, id, pop) = (
            app().state.borrow().clone(),
            id.to_string(),
            self.pop.clone(),
        );
        // In a window of its own a view opens there, alone.
        let own = matches!(self.pane.at, Slot::Window(_)).then(|| self.pane.clone());
        if own.is_some() {
            state.panes = vec![self.pane.saved()];
        }
        let done = move |r: Result<crate::core::chart_view::AppState, String>| match r {
            Ok(new) => {
                pop.popdown();
                app().change(|s| (s.drawings, s.scripts) = (new.drawings, new.scripts));
                app().drawings_replaced();
                super::scripts::replaced();
                match &own {
                    Some(p) => p.become_this(new.panes[0].clone()),
                    None => {
                        app().change(|s| s.panes = new.panes);
                        app().again();
                    }
                }
            }
            Err(e) => problem(&e),
        };
        if app().desk.signed_in() {
            let d = app_desk();
            work(
                move || {
                    d.0.edit_workspace(|s| {
                        let mut new = state.clone();
                        views::open(s, &id, &mut new).map(|()| new)
                    })
                },
                done,
            );
        } else {
            let (mut saved, mut new) = (state.views.clone(), state);
            let r = views::open(&mut saved, &id, &mut new).map(|()| new);
            app().change(|s| s.views = saved);
            done(r);
        }
    }

    fn on_chart(&self) {
        self.head("On this chart", "");
        let v = self.pane.view();
        let mut all: Vec<String> = v.studies.clone();
        if v.volume != "off" {
            all.insert(0, "volume".into());
        }
        if all.is_empty() {
            self.body
                .append(&quiet("Nothing yet. Add a study to see it here."));
        }
        for key in all {
            let hidden = v.is_hidden(&key);
            let name = studies::name_of(&v.settings, &key);
            let own = key == "volume" && v.volume == "bottom"
                || studies::info(&key).is_some_and(|i| i.own_pane);
            let boxed = if key == "volume" {
                v.volume_box.is_some()
            } else {
                v.boxes.contains_key(&key)
            };
            let mut acts: Vec<gtk::Button> = Vec::new();
            let step = |f: Rc<dyn Fn(&Rc<Pane>)>| {
                let m = self.clone();
                move || {
                    f(&m.pane);
                    m.show("studies");
                }
            };
            if key != "volume" {
                let k = key.clone();
                acts.push(named(
                    button(
                        if hidden { "Show" } else { "Hide" },
                        step(Rc::new(move |p| p.change(|v| v.hide(&k, !hidden)))),
                    ),
                    &format!("{} {name}", if hidden { "Show" } else { "Hide" }),
                ));
                if !studies::fields(&v.settings, &key).is_empty() {
                    acts.push(named(
                        button("Set…", self.turn(&format!("set:{key}"))),
                        &format!("Settings of {name}"),
                    ));
                }
            }
            if own {
                let (k, others) = (key.clone(), v.boxes.len());
                if boxed {
                    acts.push(button(
                        if key == "volume" {
                            "Standard place"
                        } else {
                            "Own pane"
                        },
                        step(Rc::new(move |p| p.change(|v| v.place(&k, None)))),
                    ));
                } else {
                    let start = if key == "volume" {
                        ChartBox::VOLUME
                    } else {
                        ChartBox::first(others)
                    };
                    acts.push(named(
                        button(
                            "Move",
                            step(Rc::new(move |p| p.change(|v| v.place(&k, Some(start))))),
                        ),
                        &format!("Put {name} on the candles, to drag anywhere and to any length"),
                    ));
                }
            }
            let k = key.clone();
            acts.push(named(
                button(
                    "Remove",
                    step(Rc::new(move |p| p.change(|v| v.study(&k, false)))),
                ),
                &format!("Remove {name}"),
            ));
            self.body.append(&stack(
                4,
                &[
                    &strong(&format!("{name}{}", if hidden { ", hidden" } else { "" })),
                    &wrapped(
                        &acts
                            .iter()
                            .map(|b| b as &dyn AsRef<gtk::Widget>)
                            .collect::<Vec<_>>(),
                    ),
                ],
            ));
        }
        self.scripts();
        self.body.append(&quiet(
            "One on the candles is moved by dragging it, and made longer or taller by its edges.",
        ));
        self.body
            .append(&wrapped(&[&primary("+ Add a study", self.turn("add"))]));
    }

    /// The member's scripts. They are on every chart, and hidden or placed on each.
    fn scripts(&self) {
        let v = self.pane.view();
        for (s, answer) in self.pane.script_answers() {
            let key = format!("{}{}", core::KEY, s.id);
            let hidden = v.is_hidden(&key);
            let mut state = if hidden {
                ", hidden".to_string()
            } else {
                String::new()
            };
            let wrong = answer.as_ref().and_then(|a| core::problem_in(a));
            if answer.is_none() {
                state += ", working it out";
            }
            let b = stack(4, &[&strong(&format!("{}{state}", s.title))]);
            if let Some(w) = wrong {
                b.append(&quiet(&format!("▲ {w}")));
            }
            let acts = wrapped(&[]);
            let (m, k) = (self.clone(), key.clone());
            acts.append(&named(
                button(if hidden { "Show" } else { "Hide" }, move || {
                    m.pane.change(|v| v.hide(&k, !hidden));
                    m.show("studies");
                }),
                &format!("{} {}", if hidden { "Show" } else { "Hide" }, s.title),
            ));
            if answer
                .as_ref()
                .is_some_and(|a| !core::inputs(a, &s.inputs).is_empty())
            {
                acts.append(&named(
                    button("Set…", self.turn(&format!("script:{}", s.id))),
                    &format!("Settings of {}", s.title),
                ));
            }
            let own = answer.as_ref().is_some_and(|a| core::draws_below(a));
            if own {
                let (m, k, boxed, n) = (
                    self.clone(),
                    key.clone(),
                    v.boxes.contains_key(&key),
                    v.boxes.len(),
                );
                acts.append(&button(
                    if boxed { "Own pane" } else { "Move" },
                    move || {
                        m.pane
                            .change(|v| v.place(&k, (!boxed).then(|| ChartBox::first(n))));
                        m.show("studies");
                    },
                ));
            }
            let (m, id, title) = (self.clone(), s.id.clone(), s.title.clone());
            acts.append(&named(
                button("Take off", move || {
                    let m = m.clone();
                    super::scripts::take_off(&id, &title, move || m.show("studies"));
                }),
                &format!("Take {} off every chart", s.title),
            ));
            b.append(&acts);
            self.body.append(&b);
        }
        self.body.append(&wrapped(&[&link(
            "Scripts…",
            self.act(|_| app().go("/scripts")),
        )]));
    }

    fn script(&self, id: &str) {
        let Some((s, Some(answer))) = self
            .pane
            .script_answers()
            .into_iter()
            .find(|a| a.0.id == id)
        else {
            return self.show("studies");
        };
        self.head(&s.title, "studies");
        let now = Rc::new(std::cell::RefCell::new(s.inputs.clone()));
        let id = id.to_string();
        self.body.append(&super::scripts::ask_inputs(
            &core::inputs(&answer, &s.inputs),
            move |name, v| {
                let next = {
                    let mut n = now.borrow_mut();
                    n[name] = v;
                    n.clone()
                };
                super::scripts::set_inputs(&id, next);
            },
        ));
        self.body.append(&quiet("Changed on every chart."));
    }

    fn add(&self) {
        self.head("Studies", "studies");
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Find a study")
            .build();
        let list = column(4);
        self.body.append(&search);
        self.body.append(&list);
        let pane = self.pane.clone();
        let fill = {
            let search = search.clone();
            move || {
                clear(&list);
                let typed = search.text().trim().to_lowercase();
                let v = pane.view();
                let mut group = String::new();
                let mut any = false;
                for i in studies::catalogue()
                    .iter()
                    .filter(|i| i.listed || v.studies.contains(&i.key))
                {
                    if !typed.is_empty()
                        && !format!("{} {} {}", i.name, i.about, i.group)
                            .to_lowercase()
                            .contains(&typed)
                    {
                        continue;
                    }
                    any = true;
                    if group != i.group {
                        group = i.group.clone();
                        list.append(&strong(&group));
                    }
                    let c = gtk::CheckButton::builder()
                        .active(v.studies.contains(&i.key))
                        .child(&two(&i.name, &i.about))
                        .build();
                    c.update_property(&[gtk::accessible::Property::Label(&i.name)]);
                    let (p, key) = (pane.clone(), i.key.clone());
                    c.connect_toggled(move |c| p.change(|v| v.study(&key, c.is_active())));
                    list.append(&c);
                }
                if !any {
                    list.append(&quiet("No study matches that."));
                }
            }
        };
        fill();
        search.connect_search_changed(move |_| fill());
    }

    fn settings(&self, key: &str) {
        let v = self.pane.view();
        self.head(&studies::name_of(&v.settings, key), "studies");
        let says = text("");
        for f in studies::fields(&v.settings, key) {
            let (p, key, name, s) = (
                self.pane.clone(),
                key.to_string(),
                f.name.clone(),
                says.clone(),
            );
            let set = move |value: serde_json::Value| {
                let mut good = false;
                p.change(|v| good = studies::set(&mut v.settings, &key, &name, value));
                s.set_text(if good {
                    ""
                } else {
                    "That value can’t be used here."
                });
            };
            if let Some(on) = f.value.as_bool() {
                let c = gtk::CheckButton::builder()
                    .label(&f.label)
                    .active(on)
                    .build();
                c.connect_toggled(move |c| set(json!(c.is_active())));
                self.body.append(&c);
            } else if let Some(n) = f.value.as_f64() {
                let whole = f.value.is_i64() || f.value.is_u64();
                let e = gtk::Entry::builder()
                    .text(plain(n))
                    .width_chars(8)
                    .max_width_chars(8)
                    .build();
                e.update_property(&[gtk::accessible::Property::Label(&f.label)]);
                e.connect_changed(move |e| {
                    if let Some(v) = typed(&e.text()) {
                        set(if whole && v.fract() == 0.0 {
                            json!(v as i64)
                        } else {
                            json!(v)
                        });
                    }
                });
                self.body.append(&row(&text(&f.label), &[&e]));
            } else if let Some(now) = f.value.as_str().filter(|n| MODES.contains(n)) {
                let names: Vec<String> = MODES
                    .iter()
                    .map(|m| crate::core::json::capital(m))
                    .collect();
                let d = gtk::DropDown::from_strings(
                    &names.iter().map(String::as_str).collect::<Vec<_>>(),
                );
                d.set_selected(MODES.iter().position(|m| *m == now).unwrap_or(0) as u32);
                d.connect_selected_notify(move |d| set(json!(MODES[d.selected().min(2) as usize])));
                self.body.append(&row(&text(&f.label), &[&d]));
            }
        }
        self.body.append(&says);
        let (m, k) = (self.clone(), key.to_string());
        self.body
            .append(&wrapped(&[&button("Back to the usual", move || {
                m.pane.change(|v| {
                    if let Some(o) = v.settings.as_object_mut() {
                        o.shift_remove(&k);
                    }
                });
                m.show(&format!("set:{k}"));
            })]));
    }

    fn look(&self) {
        self.head("Look", "");
        look(&self.body, &self.pane.view(), {
            let m = self.clone();
            Rc::new(move |f| {
                m.pane.change(f);
                // Built again after the press, so the ticks are right.
                m.show("look");
            })
        });
        let v = self.pane.view();
        self.go(
            "Compare with another market",
            &if v.compare.is_empty() {
                "None".into()
            } else {
                with_symbol(&v.compare)
            },
            "compare",
        );
    }

    fn compare(&self) {
        self.head("Compare", "look");
        self.body.append(&quiet(
            "Both lines start level at the left edge of the chart.",
        ));
        let now = self.pane.view().compare;
        let own = self.pane.saved().symbol;
        for s in std::iter::once(String::new())
            .chain(known_markets())
            .filter(|s| *s != own)
        {
            let on = s == now;
            let label = if s.is_empty() {
                "No other market".into()
            } else {
                with_symbol(&s)
            };
            let m = self.clone();
            self.body.append(&link(
                &format!("{}{label}", if on { "✓ " } else { "" }),
                move || {
                    m.pane.change(|v| v.compare = s.clone());
                    m.show("compare");
                },
            ));
        }
    }
}

type Change = Rc<dyn Fn(Box<dyn FnOnce(&mut crate::core::chart_view::View)>)>;

/// How a chart looks, for its menu and for the settings page.
pub fn look(
    body: &gtk::Box,
    v: &crate::core::chart_view::View,
    change: Rc<dyn Fn(Box<dyn FnOnce(&mut crate::core::chart_view::View)>)>,
) {
    let pick = |title: &str,
                all: Vec<(&str, &str)>,
                now: &str,
                set: fn(&mut crate::core::chart_view::View, &str)| {
        body.append(&strong(title));
        let c: Change = change.clone();
        body.append(&chips(&all, now, move |k| {
            let k = k.to_string();
            c(Box::new(move |v| set(v, &k)));
        }));
    };
    let style = Style::ALL
        .iter()
        .find(|s| s.0 == v.style)
        .map_or("Candles", |s| s.1);
    pick(
        "Candles",
        Style::ALL.iter().map(|s| (s.1, s.2)).collect(),
        style,
        |v, k| {
            v.style = Style::ALL
                .iter()
                .find(|s| s.1 == k)
                .map_or(Style::Candles, |s| s.0)
        },
    );
    pick("Volume", VOLUME.to_vec(), &v.volume, |v, k| {
        v.volume = k.into()
    });
    pick("Buy and Sell", TRADE_BAR.to_vec(), &v.trade_bar, |v, k| {
        v.trade_bar = k.into()
    });
    pick(
        "Price scale",
        vec![("", "Even steps"), ("log", "Even percentages")],
        if v.log { "log" } else { "" },
        |v, k| v.log = k == "log",
    );
}

pub fn studies(p: &Rc<Pane>, at: &gtk::Button) {
    Menu::open(
        p,
        at,
        if p.view().studies.is_empty() {
            "add"
        } else {
            "studies"
        },
    );
}

pub fn more(p: &Rc<Pane>, at: &gtk::Button) {
    Menu::open(p, at, "");
}

pub fn draw(p: &Rc<Pane>, at: &gtk::Button) {
    let body = column(2);
    let shut = pop(at, &body);
    let add = |label: &str, on: bool, f: Box<dyn Fn(&Rc<Pane>)>| {
        let (p, shut) = (p.clone(), shut.clone());
        body.append(&usable(
            link(label, move || {
                shut.popdown();
                f(&p);
            }),
            on,
        ));
    };
    for t in Tool::ALL {
        add(t.words(), true, Box::new(move |p| p.take_tool(Some(t))));
    }
    let (undo, redo, any) = p
        .chart
        .drawings(|s| (s.can_undo(), s.can_redo(), !s.items.is_empty()));
    let edit = |f: fn(&mut crate::core::drawings::Set)| -> Box<dyn Fn(&Rc<Pane>)> {
        Box::new(move |p| {
            p.chart.drawings(f);
            p.keep_drawings();
            p.show_note();
        })
    };
    add("Undo", undo, edit(|s| s.undo()));
    add("Redo", redo, edit(|s| s.redo()));
    add("Remove every drawing", any, edit(|s| s.clear()));
}

const COLOURS: [(&str, &str); 6] = [
    ("#38BDF8", "Blue"),
    ("#F59E0B", "Orange"),
    ("#22C55E", "Green"),
    ("#EF4444", "Red"),
    ("#A78BFA", "Purple"),
    ("#94A3B8", "Grey"),
];

/// The picked drawing's colour and width.
pub fn looks(p: &Pane, d: &Drawing) -> gtk::Box {
    // One it was given on another device, or none yet: that is a choice as well.
    let list = |label: &str, mut names: Vec<&str>, at: Option<usize>, own: &'static str| {
        if at.is_none() {
            names.push(own);
        }
        let l = gtk::DropDown::from_strings(&names);
        l.set_selected(at.unwrap_or(names.len() - 1) as u32);
        l.update_property(&[gtk::accessible::Property::Label(label)]);
        l
    };
    let colour = list(
        "Colour of this drawing",
        COLOURS.iter().map(|c| c.1).collect(),
        COLOURS
            .iter()
            .position(|c| c.0.eq_ignore_ascii_case(&d.colour)),
        if d.colour.is_empty() {
            "Usual colour"
        } else {
            "Its own colour"
        },
    );
    let widths = [1, 2, 4];
    let width = list(
        "Width of this drawing",
        vec!["Thin", "Medium", "Thick"],
        widths.iter().position(|w| *w == d.width),
        "Its own width",
    );
    let (chart, id) = (p.chart.clone(), d.id.clone());
    // As it is by then: it may have been moved, here or on another device.
    let set = Rc::new(move |f: &dyn Fn(&mut Drawing)| {
        chart.drawings(|s| {
            if let Some(mut new) = s.items.iter().find(|d| d.id == id).cloned() {
                f(&mut new);
                s.replace(new);
            }
        });
    });
    let (s, me, own) = (set.clone(), p.weak(), d.colour.clone());
    colour.connect_selected_notify(move |l| {
        let c = COLOURS
            .get(l.selected() as usize)
            .map_or(own.as_str(), |c| c.0);
        s(&|d| d.colour = c.into());
        if let Some(p) = me.upgrade() {
            p.keep_drawings();
        }
    });
    let (me, own) = (p.weak(), d.width);
    width.connect_selected_notify(move |l| {
        let w = widths.get(l.selected() as usize).copied().unwrap_or(own);
        set(&|d| d.width = w);
        if let Some(p) = me.upgrade() {
            p.keep_drawings();
        }
    });
    let (me, id) = (p.weak(), d.id.clone());
    let gone = named(
        button("Delete", move || {
            if let Some(p) = me.upgrade() {
                p.chart.drawings(|s| s.remove(&id));
                p.keep_drawings();
                p.show_note();
            }
        }),
        "Delete this drawing",
    );
    let (me, id) = (p.weak(), d.id.clone());
    let words = named(
        button(
            if d.kind == Tool::Text {
                "Words…"
            } else {
                "Label…"
            },
            move || {
                if let Some(p) = me.upgrade() {
                    p.change_words(&id);
                }
            },
        ),
        if d.kind == Tool::Text {
            "Change these words"
        } else {
            "Write a label on this drawing"
        },
    );
    wrapped(&[&colour, &width, &words, &gone])
}

/// How every chart looks, for the settings page.
pub fn settings() -> gtk::Box {
    let host = column(16);
    fill(&host);
    host
}

fn fill(host: &gtk::Box) {
    clear(host);
    let v = app().state.borrow().panes[0].view.clone();
    let every = {
        let host = host.clone();
        Rc::new(
            move |f: Box<dyn FnOnce(&mut crate::core::chart_view::View)>| {
                app().change(|s| {
                    f(&mut s.panes[0].view);
                    let from = s.panes[0].view.clone();
                    for p in s.panes.iter_mut().skip(1) {
                        (
                            p.view.style,
                            p.view.volume,
                            p.view.trade_bar,
                            p.view.log,
                            p.view.off,
                            p.view.levels,
                        ) = (
                            from.style,
                            from.volume.clone(),
                            from.trade_bar.clone(),
                            from.log,
                            from.off.clone(),
                            from.levels,
                        );
                    }
                });
                // After the press has been dealt with: the button pressed is taken away.
                let host = host.downgrade();
                glib::idle_add_local_once(move || {
                    if let Some(h) = host.upgrade() {
                        fill(&h);
                    }
                });
            },
        )
    };
    let looks = column(10);
    looks.append(&heading("How charts look"));
    looks.append(&quiet(
        "These apply to every chart that is open. Each chart’s own ⋮ menu changes that one alone.",
    ));
    look(&looks, &v, every.clone());
    looks.add_css_class("card");
    looks.add_css_class("pad");
    looks.set_widget_name("Where Buy and Sell sits");
    host.append(&looks);
    let g: adw::PreferencesGroup = group(
        "What the chart shows",
        "Hidden lines are still there: a hidden trade is still open.",
    );
    for (key, label) in KINDS
        .into_iter()
        .filter(|k| shown_here(k.0))
        .chain([("levels", "Yesterday’s high and low")])
    {
        let on = if key == "levels" {
            v.levels
        } else {
            v.shows(key)
        };
        let t = Toggle::new(label, "", on);
        let e = every.clone();
        t.changed(move |on| {
            e(Box::new(move |v| {
                if key == "levels" {
                    v.levels = on
                } else {
                    v.show(key, on)
                }
            }));
        });
        g.add(&t.row);
    }
    host.append(&g);
}

/// The range and what hangs on it are not offered until the range may be shown at all.
fn shown_here(key: &str) -> bool {
    !NEEDS_RANGE.contains(&key) || crate::core::local_ai::range_on()
}
