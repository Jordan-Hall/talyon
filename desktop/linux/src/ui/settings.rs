//! Settings: one front page with every setting in groups, a search over all of
//! them at the top of each, and the pages about the member and this app.

use adw::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use libadwaita as adw;
use serde_json::{json, Value};
use std::time::Duration;

use super::accounts::app_desk;
use super::app::app;
use super::kit::*;
use super::orders;
use crate::core::chart_view::{Theme, TRADE_BAR};
use crate::core::colours::Palette;
use crate::core::hub::password_problem;
use crate::core::json::{flag, int, list, text as json_text, words};
use crate::core::places::{self, Found};
use crate::service::brand;

// ---- searching ------------------------------------------------------------------

fn found_list(all: &[Found], query: &str, before: impl Fn() + Clone + 'static) -> gtk::Box {
    let list = column(2);
    for f in all {
        let b = gtk::Button::builder()
            .child(&two(&f.label, &f.place))
            .build();
        b.add_css_class("flat");
        let (f, before) = (f.clone(), before.clone());
        b.connect_clicked(move |_| {
            before();
            open_found(&f);
        });
        list.append(&b);
    }
    if all.is_empty() {
        list.append(&quiet(&places::no_setting(query)));
    }
    list
}

/// Opens the page, scrolls to the setting and outlines it for a moment.
fn open_found(f: &Found) {
    app().go(f.to);
    let Some(name) = f.setting else { return };
    // A page that is still reading gets a few more chances.
    let left = std::cell::Cell::new(12);
    glib::timeout_add_local(Duration::from_millis(250), move || {
        let done = find_named(app().window.upcast_ref(), name).map(|w| {
            show_widget(&w);
        });
        left.set(left.get() - 1);
        if done.is_some() || left.get() == 0 {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

/// The widget that carries this setting's name, or whose heading says it.
fn find_named(w: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if !w.is_mapped() {
        return None;
    }
    if w.widget_name() == name {
        return Some(w.clone());
    }
    let mut c = w.first_child();
    while let Some(x) = c {
        if let Some(found) = find_named(&x, name) {
            return Some(found);
        }
        c = x.next_sibling();
    }
    if let Some(r) = w.downcast_ref::<adw::PreferencesRow>() {
        return (r.title() == name).then(|| w.clone());
    }
    if let Some(g) = w.downcast_ref::<adw::PreferencesGroup>() {
        return (g.title() == name).then(|| w.clone());
    }
    let l = w
        .downcast_ref::<gtk::Label>()
        .filter(|l| l.has_css_class("title-3") && l.text() == name)?;
    l.parent()
}

pub fn show_widget(w: &gtk::Widget) {
    let scroll = w
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>();
    if let Some(s) = scroll {
        if let (Some(inside), adj) = (s.child(), s.vadjustment()) {
            let inside = inside
                .downcast_ref::<gtk::Viewport>()
                .and_then(|v| v.child())
                .unwrap_or(inside);
            if let Some(b) = w.compute_bounds(&inside) {
                adj.set_value(
                    (f64::from(b.y()) - 60.0).clamp(0.0, (adj.upper() - adj.page_size()).max(0.0)),
                );
            }
        }
    }
    w.add_css_class("found");
    w.child_focus(gtk::DirectionType::TabForward);
    let w = w.downgrade();
    glib::timeout_add_seconds_local_once(3, move || {
        if let Some(w) = w.upgrade() {
            w.remove_css_class("found");
        }
    });
}

/// "Search settings", for the top of every settings page.
pub fn search() -> gtk::Box {
    let e = gtk::SearchEntry::builder()
        .placeholder_text("Search settings")
        .hexpand(true)
        .build();
    let out = column(0);
    let o = out.clone();
    let e2 = e.clone();
    e.connect_search_changed(move |e| {
        clear(&o);
        let q = e.text();
        if !q.trim().is_empty() {
            let e = e2.clone();
            o.append(&card(&[&found_list(
                &places::find_settings(&q, &app().places()),
                &q,
                move || e.set_text(""),
            )]));
        }
    });
    e.connect_activate(|e| {
        if let Some(f) = places::find_settings(&e.text(), &app().places()).first() {
            e.set_text("");
            open_found(f);
        }
    });
    stack(8, &[&e, &out])
}

/// Every page and setting, from anywhere, with Ctrl+K.
pub fn finder() {
    let e = gtk::SearchEntry::builder()
        .placeholder_text("Find a page or a setting")
        .build();
    let out = column(2);
    let body = stack(
        10,
        &[
            &e,
            &gtk::ScrolledWindow::builder()
                .child(&out)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .min_content_height(340)
                .build(),
        ],
    );
    for m in [
        gtk::Box::set_margin_start,
        gtk::Box::set_margin_end,
        gtk::Box::set_margin_bottom,
    ] {
        m(&body, 14);
    }
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&body));
    let d = adw::Dialog::builder()
        .title("Find")
        .content_width(480)
        .child(&view)
        .build();
    let all = |q: &str| -> Vec<Found> {
        let open = app().places();
        let q = q.trim().to_lowercase();
        let mut out: Vec<Found> = open
            .iter()
            .flat_map(|(p, pages)| {
                pages.iter().map(move |g| Found {
                    label: g.label.into(),
                    place: p.label.into(),
                    to: g.to,
                    setting: None,
                })
            })
            .filter(|f| {
                q.is_empty()
                    || format!("{} {}", f.label, f.place)
                        .to_lowercase()
                        .contains(&q)
            })
            .collect();
        for f in places::find_settings(&q, &open) {
            if !out.iter().any(|o| o.to == f.to && o.setting == f.setting) {
                out.push(f);
            }
        }
        out
    };
    let (o, shut) = (out.clone(), d.downgrade());
    let fill = move |q: &str| {
        clear(&o);
        let shut = shut.clone();
        o.append(&found_list(&all(q), q, move || {
            if let Some(d) = shut.upgrade() {
                d.close();
            }
        }));
    };
    fill("");
    e.connect_search_changed(move |e| fill(&e.text()));
    let shut = d.downgrade();
    e.connect_activate(move |e| {
        if let Some(f) = all(&e.text()).into_iter().next() {
            if let Some(d) = shut.upgrade() {
                d.close();
            }
            open_found(&f);
        }
    });
    d.present(Some(&app().front()));
    e.grab_focus();
}

// ---- the front ------------------------------------------------------------------

/// What it is set to now, where a few words can say it; otherwise what it is for.
fn now(to: &str) -> String {
    let d = &app().desk;
    let s = app().state.borrow().clone();
    match to {
        "/settings/accounts" => d.active().map_or("None added yet".into(), |a| {
            format!("{}, {}", a.name, app().account_line())
        }),
        "/account/details" => d.auth.user().map_or("Not signed in".into(), |u| {
            if u.name.is_empty() {
                u.email
            } else {
                format!("{}, {}", u.name, u.email)
            }
        }),
        "/settings/appearance" => format!(
            "{}, {}",
            match s.theme {
                Theme::System => "As the computer is set",
                Theme::Dark => "Dark",
                Theme::Light => "Light",
            },
            if s.palette == Palette::ColourBlind {
                "blue and orange"
            } else {
                "green and red"
            }
        ),
        "/settings/chart" => {
            let bar = TRADE_BAR
                .iter()
                .find(|b| b.0 == s.panes[0].view.trade_bar)
                .map_or("", |b| b.1)
                .to_lowercase();
            format!(
                "Buy and Sell {bar}. 1-click {}",
                if d.active().is_some_and(|a| orders::one_click(&a.id)) {
                    "on"
                } else {
                    "off"
                }
            )
        }
        "/settings/about" => format!("Version {}", brand::version()),
        _ => places::front(to).1.into(),
    }
}

pub fn front() -> gtk::Widget {
    let all = column(16);
    all.append(&search());
    let open: Vec<&str> = app()
        .places()
        .iter()
        .flat_map(|(_, v)| v.iter().map(|p| p.to))
        .chain(["/settings/chart"])
        .collect();
    for (title, pages) in places::GROUPS {
        let g = group(title, "");
        for to in pages.iter().filter(|t| open.contains(t)) {
            let r = adw::ActionRow::builder()
                .title(glib::markup_escape_text(places::front(to).0))
                .activatable(true)
                .build();
            r.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let to: &'static str = to;
            super::app::watch(&r, move |r, _| {
                r.set_subtitle(&glib::markup_escape_text(&now(to)))
            });
            r.connect_activated(move |_| app().go(to));
            g.add(&r);
        }
        all.append(&g);
    }
    page(&[&all])
}

// ---- this app -------------------------------------------------------------------

pub fn appearance() -> gtk::Widget {
    let s = app().state.borrow().clone();
    let theme = match s.theme {
        Theme::System => "system",
        Theme::Dark => "dark",
        Theme::Light => "light",
    };
    let a = card(&[
        &heading("Theme"),
        &chips(
            &[
                ("system", "As the computer is set"),
                ("dark", "Dark"),
                ("light", "Light"),
            ],
            theme,
            |k| {
                let t = match k {
                    "dark" => Theme::Dark,
                    "light" => Theme::Light,
                    _ => Theme::System,
                };
                app().change(|s| s.theme = t);
                app().look();
                again();
            },
        ),
    ]);
    let blind = s.palette == Palette::ColourBlind;
    let b = card(&[
        &heading("Colours for profit and loss"),
        &quiet("A sign or an arrow always says the same as the colour."),
        &chips(
            &[
                ("standard", "Green and red"),
                ("blind", "Blue and orange, for colour-blind eyes"),
            ],
            if blind { "blind" } else { "standard" },
            |k| {
                let p = if k == "blind" {
                    Palette::ColourBlind
                } else {
                    Palette::Standard
                };
                app().change(|s| s.palette = p);
                app().look();
                again();
            },
        ),
        &wrapped(&[&result(125.4, "GBP"), &result(-80.25, "GBP")]),
    ]);
    page(&[&search(), &a, &b])
}

fn again() {
    glib::idle_add_local_once(|| app().again());
}

pub fn chart() -> gtk::Widget {
    let one = live(
        || {
            app().desk.active().map_or(String::new(), |a| {
                format!("{} {}", a.id, orders::one_click(&a.id))
            })
        },
        || {
            let Some(a) = app().desk.active() else {
                return card(&[
                    &heading("1-click trading"),
                    &quiet("It is set for each account. Add an account to choose."),
                ])
                .upcast();
            };
            let on = orders::one_click(&a.id);
            let t = Toggle::new("1-click trading", &format!("On {}. Orders skip the question first. No stop or target is added, and your own rules still apply.", a.name), on);
            let t2 = t.clone();
            t.changed(move |_| {
                // It is on only once the question has been answered.
                t2.set(on);
                orders::toggle_one_click(again);
            });
            let g = group("", "");
            g.add(&t.row);
            g.upcast()
        },
    );
    let step = text("");
    let show = |l: &gtk::Label| {
        l.set_text(&match (app().desk.signed_in(), app().synced.borrow().as_ref()) {
            (false, _) => "Sign in, and the main chart’s look, your drawings and your scripts are the same on all your apps.".to_string(),
            (true, None) => "Reading what your other apps have…".into(),
            (true, Some(Ok(at))) => format!("✓ The main chart’s look, your drawings and your scripts are the same on all your apps. Last checked {}.", when(*at)),
            (true, Some(Err(e))) => format!("▲ Not checked against your other apps. {e} It is tried again every 15 seconds, and what you change here is kept until then."),
        });
    };
    live_words(&step, show);
    let step_card = card(&[&heading("Your other apps"), &step]);
    let l = step.downgrade();
    every(5, &step, move || {
        if let Some(l) = l.upgrade() {
            show(&l);
        }
    });
    page(&[&search(), &one, &step_card, &super::chart_menu::settings()])
}

pub fn about() -> gtk::Widget {
    let b = &app().desk.brand;
    let site = |path: &str| {
        let url = format!(
            "{}{path}",
            app().desk.brand.website_url.trim_end_matches('/')
        );
        move || open_link(&url)
    };
    let terms = card(&[&heading("Terms and licences")]);
    if !b.website_url.is_empty() {
        terms.append(&row(
            &two("Terms and privacy", "On the website."),
            &[&named(
                button("Open", site("/terms")),
                "Open terms and privacy in your browser",
            )],
        ));
    }
    terms.append(&row(
        &two(
            "GTK and libadwaita",
            "The windows are made with them. GNU Lesser General Public License 2.1 or later.",
        ),
        &[&named(
            button("Open", || open_link("https://www.gtk.org")),
            "Open the GTK website in your browser",
        )],
    ));
    terms.append(&two("Charts", "Drawn by the app’s own chart engine."));
    page(&[
        &search(),
        &card(&[
            &heading(&format!("{} for Linux", b.name)),
            &text(&format!("Version {}", brand::version())),
            &quiet("It is updated by the place you installed it from."),
        ]),
        &terms,
        &card(&[
            &heading("Where it keeps things"),
            &text(&format!(
                "Your layout, drawings and the engine’s own files are in {}.",
                app().desk.root.display()
            )),
            &quiet(if app().desk.keeps_secrets() {
                "Passwords and your sign-in are in the desktop’s keyring, never in that folder."
            } else {
                crate::service::keyring::NOT_KEPT
            }),
        ]),
    ])
}

/// Opens a web address in the member's own browser. Nothing but https goes.
pub fn open_link(url: &str) {
    if !url.starts_with("https://") {
        return problem("That address is not a secure one, so it was not opened.");
    }
    gtk::UriLauncher::new(url).launch(Some(&app().front()), gio::Cancellable::NONE, |r| {
        if r.is_err() {
            problem("Your browser could not be opened.");
        }
    });
}

pub fn copy(s: &str) {
    app().window.clipboard().set_text(s);
    tell("Copied.");
}

// ---- the member -----------------------------------------------------------------

fn hub(method: &'static str, path: String, body: Option<Value>, said: impl Into<String>) -> Job {
    let (d, said) = (app_desk(), said.into());
    job(move || d.0.ask_hub(method, &path, body.as_ref()).map(|_| said))
}

pub fn details() -> gtk::Widget {
    let mine = signed_in(
        "Your name and contacts show here once you are signed in.",
        || {
            loaded(
                "your details",
                || app_desk().0.ask_hub("GET", "/v1/me", None),
                |v, _| {
                    let u = &v["user"];
                    let g = group("", "");
                    let (name, phone, telegram) = (
                        entry("Name", &json_text(u, "name")),
                        entry("WhatsApp number", &json_text(u, "whatsapp")),
                        entry("Telegram username", &json_text(u, "telegram")),
                    );
                    for e in [&name, &phone, &telegram] {
                        g.add(e);
                    }
                    let save = work_button(
                        "Save details",
                        move || {
                            let t = |e: &adw::EntryRow| e.text().trim().to_string();
                            Some(hub(
                                "PATCH",
                                "/v1/me/profile".into(),
                                Some(
                                    json!({ "name": t(&name), "whatsapp": t(&phone), "telegram": t(&telegram) }),
                                ),
                                "Your details have been saved.",
                            ))
                        },
                        || {},
                    );
                    save.add_css_class("suggested-action");
                    let link = work_button(
                        "Create Telegram link",
                        || {
                            let d = app_desk();
                            Some(job(move || {
                                let v = d.0.ask_hub("POST", "/v1/me/telegram/link", None)?;
                                let url = json_text(&v, "url");
                                if !url.starts_with("https://t.me/") {
                                    return Err(
                                        "The Telegram link is not valid. Ask the brand’s staff."
                                            .into(),
                                    );
                                }
                                TELEGRAM
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .clone_from(&url);
                                Ok("The link is ready. It opens in your browser.".into())
                            }))
                        },
                        || {
                            let url = std::mem::take(
                                &mut *TELEGRAM.lock().unwrap_or_else(|e| e.into_inner()),
                            );
                            if !url.is_empty() {
                                open_link(&url);
                            }
                        },
                    );
                    stack(
                    16,
                    &[
                        &card(&[&g, &quiet("Include the country code in the WhatsApp number."), &wrapped(&[&save])]),
                        &card(&[&heading("Link Telegram"), &text("Open the brand’s bot to connect your Telegram account to your membership."), &wrapped(&[&link])]),
                    ],
                )
                .upcast()
                },
            )
        },
    );
    page(&[&search(), &mine])
}

static TELEGRAM: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn security() -> gtk::Widget {
    let body = signed_in(
        "Your password and two-step sign-in are here once you are signed in.",
        || {
            let first = app().desk.must_change_password();
            let pass = card(&[&heading("Password")]);
            if first {
                pass.append(&text("You were set up with a one-time password. Choose your own to finish signing in; the one-time one stops working."));
            }
            pass.append(&wrapped(&[&button(
                if first {
                    "Choose your own password"
                } else {
                    "Change password"
                },
                move || change_password(first),
            )]));
            let two_step = loaded(
                "your sign-in settings",
                || app_desk().0.ask_hub("GET", "/v1/me/security", None),
                two_step,
            );
            let leave = card(&[
            &heading("Sign out"),
            &quiet("Trades that are open stay open at your broker. A paper account closes here until you sign in again."),
            &wrapped(&[
                &button("Sign out on this computer", super::accounts::sign_out),
                &button("Sign out everywhere", || {
                    ask("Sign out everywhere?", "Every phone, browser and computer is signed out, and every AI access token is deleted. Trades that are open stay open.", "Sign out everywhere", true, || {
                        let d = app_desk();
                        run(
                            job(move || {
                                d.0.ask_hub("POST", "/v1/me/logout-all", None).map_err(|e| format!("Not signed out everywhere. {e}"))?;
                                d.0.sign_out();
                                Ok("You are signed out everywhere.".into())
                            }),
                            |_| {},
                        );
                    });
                }),
            ]),
        ]);
            stack(16, &[&pass, &two_step, &leave]).upcast()
        },
    );
    page(&[&search(), &body])
}

fn change_password(first: bool) {
    let (now, next, again) = (
        secret(if first {
            "One-time password"
        } else {
            "Current password"
        }),
        secret("New password"),
        secret("Repeat new password"),
    );
    let g = group(
        "",
        if first {
            ""
        } else {
            "Your other devices are signed out."
        },
    );
    for e in [&now, &next, &again] {
        g.add(e);
    }
    form(
        if first {
            "Choose your own password"
        } else {
            "Change password"
        },
        &g,
        "Save my password",
        move || {
            let (a, b, c) = (
                now.text().to_string(),
                next.text().to_string(),
                again.text().to_string(),
            );
            if a.is_empty() {
                return Err("Enter your current password.".into());
            }
            if let Some(e) = password_problem(&b) {
                return Err(e);
            }
            if b != c {
                return Err("The two new passwords are not the same.".into());
            }
            if a == b {
                return Err("The new password is the same as the old one.".into());
            }
            let d = app_desk();
            Ok(job(move || {
                d.0.ask_hub(
                    "POST",
                    "/v1/me/password",
                    Some(&json!({ "current": a, "new": b })),
                )?;
                d.0.read_member();
                Ok(if first {
                    "Password saved. You are signed in."
                } else {
                    "Password changed. Your other devices have been signed out."
                }
                .into())
            }))
        },
        again_soon,
    );
}

fn again_soon() {
    again();
}

fn two_step(v: Value, _: &Reload) -> gtk::Widget {
    let (totp, mail, ready) = (
        flag(&v, "totp"),
        flag(&v, "email_codes"),
        flag(&v, "email_ready"),
    );
    let step = |method: &'static str, on: bool, can: bool| {
        let what = if method == "totp" {
            "an authenticator app"
        } else {
            "email codes"
        };
        if on {
            named(
                button("Turn off", move || turn_off(method)),
                &format!("Turn off {what}"),
            )
        } else {
            usable(
                named(
                    button("Set up", move || set_up(method)),
                    &format!("Set up {what}"),
                ),
                can,
            )
        }
    };
    let c = card(&[
        &heading("Two-step sign-in"),
        &quiet("A code as well as your password, so a stolen password is not enough."),
        &row(
            &two("Authenticator app", if totp { "✓ On" } else { "Off" }),
            &[&step("totp", totp, true)],
        ),
        &row(
            &two(
                "Email codes",
                if mail {
                    "✓ On"
                } else if ready {
                    "Off"
                } else {
                    "Off. The brand has not set up sending email; ask its staff."
                },
            ),
            &[&step("email", mail, ready)],
        ),
    ]);
    if totp || mail {
        c.append(&row(
            &two(
                "Recovery codes",
                &format!(
                    "{} left. Each works once when you cannot get a code.",
                    int(&v, "recovery_left")
                ),
            ),
            &[&named(
                button("Make new ones", new_codes),
                "Make new recovery codes",
            )],
        ));
    }
    c.upcast()
}

/// A step that needs the current password; `then` gets what came back.
fn with_password(
    title: &str,
    about: &str,
    yes: &str,
    path: String,
    body: Value,
    then: impl Fn(Value) + 'static,
) {
    let p = secret("Current password");
    let g = group("", about);
    g.add(&p);
    let got: std::sync::Arc<std::sync::Mutex<Option<Value>>> = Default::default();
    let keep = got.clone();
    form(
        title,
        &g,
        yes,
        move || {
            let typed = p.text().to_string();
            if typed.is_empty() {
                return Err("Enter your current password.".into());
            }
            let mut body = body.clone();
            body["password"] = json!(typed);
            let (d, path, keep) = (app_desk(), path.clone(), keep.clone());
            Ok(job(move || {
                let v = d.0.ask_hub("POST", &path, Some(&body))?;
                *keep.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
                Ok(String::new())
            }))
        },
        move || {
            if let Some(v) = got.lock().unwrap_or_else(|e| e.into_inner()).take() {
                then(v);
            }
        },
    );
}

fn set_up(method: &'static str) {
    let app_way = method == "totp";
    with_password(
        if app_way {
            "Set up an authenticator app"
        } else {
            "Set up email codes"
        },
        if app_way {
            "You need an app such as Google Authenticator or 1Password."
        } else {
            "A code is sent to your email each time you sign in."
        },
        "Continue",
        format!("/v1/me/security/{method}/start"),
        json!({}),
        move |v| confirm(app_way, method, &json_text(&v, "secret")),
    );
}

fn confirm(app_way: bool, method: &'static str, key: &str) {
    let body = stack(
        12,
        &[&text(if app_way {
            "Add this setup key to your authenticator app, then enter the code it shows."
        } else {
            "Enter the code we sent you."
        })],
    );
    if app_way {
        let l = strong(key);
        l.set_selectable(true);
        l.add_css_class("code");
        body.append(&l);
        let k = key.to_string();
        body.append(&wrapped(&[&button("Copy the key", move || copy(&k))]));
    }
    let code = entry("Code", "");
    let g = group("", "");
    g.add(&code);
    body.append(&g);
    let got: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let keep = got.clone();
    form(
        "Confirm it works",
        &body,
        "Turn on",
        move || {
            let c = code.text().trim().to_string();
            if c.is_empty() {
                return Err("Enter the code.".into());
            }
            let (d, keep) = (app_desk(), keep.clone());
            Ok(job(move || {
                let v = d.0.ask_hub(
                    "POST",
                    &format!("/v1/me/security/{method}/confirm"),
                    Some(&json!({ "code": c })),
                )?;
                *keep.lock().unwrap_or_else(|e| e.into_inner()) = words(&v, "recovery_codes");
                Ok(if app_way {
                    "The authenticator app is on."
                } else {
                    "Email codes are on."
                }
                .into())
            }))
        },
        move || {
            show_codes(&std::mem::take(
                &mut *got.lock().unwrap_or_else(|e| e.into_inner()),
            ));
            again();
        },
    );
}

fn turn_off(method: &'static str) {
    with_password(
        if method == "totp" {
            "Turn off the authenticator app"
        } else {
            "Turn off email codes"
        },
        "Signing in will no longer ask for this code.",
        "Turn it off",
        "/v1/me/security/off".into(),
        json!({ "method": method }),
        |_| {
            tell("Turned off.");
            again();
        },
    );
}

fn new_codes() {
    with_password(
        "Make new recovery codes",
        "The old ones stop working.",
        "Make new codes",
        "/v1/me/security/recovery-codes".into(),
        json!({}),
        |v| {
            show_codes(&words(&v, "recovery_codes"));
            again();
        },
    );
}

fn show_codes(codes: &[String]) {
    if codes.is_empty() {
        return;
    }
    show_once(
        "Save your recovery codes",
        "Keep these somewhere private. Each works once. They are shown only here.",
        &codes.join("\n"),
    );
}

/// Something that is shown this once, such as a token.
fn show_once(title: &str, about: &str, what: &str) {
    let l = strong(what);
    l.set_selectable(true);
    l.add_css_class("code");
    let w = what.to_string();
    let d = adw::AlertDialog::new(Some(title), Some(about));
    d.set_extra_child(Some(&stack(
        10,
        &[&l, &wrapped(&[&button("Copy", move || copy(&w))])],
    )));
    d.add_response("ok", "I have saved it");
    d.present(Some(&app().front()));
}

pub fn data() -> gtk::Widget {
    let name = app().desk.brand.name.clone();
    let body = signed_in(
        &format!("What {name} holds about you is here once you are signed in."),
        move || {
            let stats = loaded(
                "your choice about statistics",
                || app_desk().0.ask_hub("GET", "/v1/me/stats-consent", None),
                |v, _| {
                    let t = Toggle::new(
                    "Anonymised platform statistics",
                    "Unless turned off, the results of your closed trades (market, lots, currency and profit or loss) count in anonymous platform totals. Never your name, email or account number.",
                    flag(&v, "share_anonymized_stats"),
                );
                    let t2 = t.clone();
                    t.changed(move |on| {
                        let said = if on {
                            "On. Your closed trades count, anonymously."
                        } else {
                            "Off. Your trades are left out of all platform statistics."
                        };
                        let t = t2.clone();
                        run(
                            hub(
                                "PUT",
                                "/v1/me/stats-consent".into(),
                                Some(json!({ "share_anonymized_stats": on })),
                                said,
                            ),
                            move |ok| {
                                if !ok {
                                    t.set(!on);
                                }
                            },
                        );
                    });
                    let g = group("", "");
                    g.add(&t.row);
                    g.upcast()
                },
            );
            let name = app().desk.brand.name.clone();
            let down = card(&[
            &heading("Download my data"),
            &text(&format!("A copy of everything {name} holds about you: your account, linked MT5 account numbers, journal, bookings, alerts and more. Passwords are never in it.")),
            &wrapped(&[&button("Download my data", || {
                save_file("my-data.json", || {
                    let v = app_desk().0.ask_hub("GET", "/v1/me/data", None)?;
                    serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())
                });
            })]),
        ]);
            let gone = card(&[
            &heading("Delete my account"),
            &text(&format!("Erases your sign-in, name, email and contacts, linked MT5 account numbers, journal, charts, scripts, event bookings, alerts and trader profile, and removes you from {name}’s Telegram groups. This cannot be undone.")),
            &quiet("Kept without your name, because the law requires it: a record that the account was erased (2 years), exchange data-usage records (24 months) and broker commission records (6 years). Backups drop your data within 30 days. Your broker account and any open trades are not touched: close those yourself first."),
            &wrapped(&[&button("Delete my account…", delete_me)]),
        ]);
            stack(16, &[&stats, &down, &gone]).upcast()
        },
    );
    page(&[&search(), &body])
}

/// Asks where to put a file, reads what goes in it, and says when it is there.
pub fn save_file(name: &str, read: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static) {
    let d = gtk::FileDialog::builder()
        .title("Save")
        .initial_name(name)
        .build();
    d.save(Some(&app().front()), gio::Cancellable::NONE, move |r| {
        let Ok(f) = r else { return };
        let Some(path) = f.path() else {
            return problem("Choose a place on this computer.");
        };
        app().toast("Preparing…");
        run(
            job(move || {
                let bytes = read()?;
                crate::core::files::write_private(&path, &bytes)
                    .map_err(|_| "The file could not be written there.".to_string())?;
                Ok(format!(
                    "Saved as {}.",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ))
            }),
            |_| {},
        );
    });
}

fn delete_me() {
    let (p, word) = (secret("Your password"), entry("Type DELETE to confirm", ""));
    let g = group("", "This cannot be undone.");
    g.add(&p);
    g.add(&word);
    form(
        "Delete my account?",
        &g,
        "Delete my account",
        move || {
            let (p, w) = (p.text().to_string(), word.text().trim().to_string());
            if p.is_empty() {
                return Err("Enter your password.".into());
            }
            if w != "DELETE" {
                return Err("Type DELETE, in capitals, to confirm.".into());
            }
            let d = app_desk();
            Ok(job(move || {
                d.0.ask_hub(
                    "POST",
                    "/v1/me/delete",
                    Some(&json!({ "password": p, "confirm": w })),
                )?;
                d.0.sign_out();
                Ok("Your account was deleted.".into())
            }))
        },
        || {},
    );
}

// ---- tokens for assistants ------------------------------------------------------

pub fn access() -> gtk::Widget {
    let body = signed_in(
        "Your access tokens show here once you are signed in.",
        || {
            loaded(
                "your access tokens",
                || app_desk().0.ask_hub("GET", "/v1/me/access-tokens", None),
                tokens,
            )
        },
    );
    page(&[&search(), &body])
}

const SCOPES: [(&str, &str, &str); 4] = [
    (
        "settings",
        "Change settings, strategies and channels",
        "An armed device follows these changes, so they can lead to trades.",
    ),
    ("views", "Save and open chart views", ""),
    ("alerts", "Add and change price alerts", ""),
    (
        "disarm",
        "Ask a device to disarm",
        "It can never arm one, or place or close a trade.",
    ),
];

fn scope_name(s: &str) -> String {
    match s {
        "views" => "chart views".into(),
        "computer" => "your computer’s AI".into(),
        s => s.into(),
    }
}

fn tokens(v: Value, again: &Reload) -> gtk::Widget {
    let address = format!("{}/v1/mcp", app().desk.base);
    let shown = strong(&address);
    shown.set_selectable(true);
    let c = card(&[
        &heading("AI assistants"),
        &quiet("Let an assistant that supports MCP read your account, and change only what you allow. Give it this address and an access token."),
        &row(&shown, &[&named(button("Copy", move || copy(&address)), "Copy the address")]),
    ]);
    let all = list(&v, "tokens");
    if all.is_empty() {
        c.append(&quiet("No tokens yet."));
    }
    for t in all {
        let (id, name) = (int(t, "id"), json_text(t, "name"));
        let can = words(t, "scopes")
            .iter()
            .map(|s| scope_name(s))
            .collect::<Vec<_>>()
            .join(", ");
        let day = |k: &str| crate::core::clock::full(local(int(t, k) / 1000));
        let used = if int(t, "last_used_ms") > 0 {
            format!("Last used {}.", day("last_used_ms"))
        } else {
            "Not used yet.".into()
        };
        let about = format!(
            "{}. Ends {}. {used}",
            crate::core::json::capital(&can),
            day("expires_ms")
        );
        let a = again.clone();
        let n = name.clone();
        let gone = button("Delete", move || {
            let (a, n2) = (a.clone(), n.clone());
            ask(
                &format!("Delete “{n}”?"),
                "Whatever uses it stops working at once.",
                "Delete it",
                true,
                move || {
                    let a = a.clone();
                    run(
                        hub(
                            "DELETE",
                            format!("/v1/me/access-tokens/{id}"),
                            None,
                            format!("{n2} can no longer use your account."),
                        ),
                        move |_| a(),
                    );
                },
            );
        });
        c.append(&row(
            &two(&name, &about),
            &[&named(gone, &format!("Delete {name}"))],
        ));
    }
    let a = again.clone();
    c.append(&wrapped(&[&primary("Create an access token", move || {
        make_token(a.clone())
    })]));
    c.append(&quiet(
        "Changing your password or signing out everywhere deletes every token.",
    ));
    c.upcast()
}

fn make_token(again: Reload) {
    let name = entry("Name, such as what will use it", "");
    let lasts = Choice::new(
        "Lasts",
        &[
            ("7", "1 week"),
            ("30", "1 month"),
            ("90", "3 months"),
            ("365", "1 year"),
        ],
        "90",
    );
    let password = secret("Current password");
    let g = group("", "It can read your account. Also allow it to:");
    let boxes: Vec<(&str, Toggle)> = SCOPES
        .iter()
        .map(|(k, label, hint)| (*k, Toggle::new(label, hint, false)))
        .collect();
    for (_, t) in &boxes {
        g.add(&t.row);
    }
    let h = group("", "");
    h.add(&name);
    h.add(&lasts.row);
    h.add(&password);
    let got: std::sync::Arc<std::sync::Mutex<String>> = Default::default();
    let keep = got.clone();
    form(
        "Create an access token",
        &stack(12, &[&h, &g]),
        "Create it",
        move || {
            let (n, p) = (name.text().trim().to_string(), password.text().to_string());
            if n.is_empty() || n.chars().count() > 60 {
                return Err("Give it a name of up to 60 letters, so you know it later.".into());
            }
            if p.is_empty() {
                return Err("Enter your current password.".into());
            }
            let scopes: Vec<&str> = boxes.iter().filter(|b| b.1.on()).map(|b| b.0).collect();
            let body = json!({ "password": p, "name": n, "scopes": scopes, "days": lasts.get().parse::<i64>().unwrap_or(90) });
            let (d, keep) = (app_desk(), keep.clone());
            Ok(job(move || {
                let v = d.0.ask_hub("POST", "/v1/me/access-tokens", Some(&body))?;
                *keep.lock().unwrap_or_else(|e| e.into_inner()) = json_text(&v, "token");
                Ok(String::new())
            }))
        },
        move || {
            let t = std::mem::take(&mut *got.lock().unwrap_or_else(|e| e.into_inner()));
            if !t.is_empty() {
                show_once(
                    "Copy your token now",
                    "It is shown only here. Keep it as private as your password.",
                    &t,
                );
            }
            again();
        },
    );
}
