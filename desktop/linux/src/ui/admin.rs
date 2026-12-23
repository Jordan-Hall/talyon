//! The brand's own admin. Each part is shown to those the hub lets use it, and
//! the hub checks again on every change. Someone from the platform may act for
//! another brand; the page then says whose brand it is changing.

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
use super::app::app;
use super::journal::picture;
use super::kit::*;
use super::settings::save_file;
use crate::core::json::{
    capital, flag, flag_or, int, list, num, num_opt, seg, text as json_text, words,
};
use crate::core::markets::now_ms;
use crate::core::money::plain;
use crate::core::staff;

type W = gtk::Widget;

/// One change, before it is sent.
struct Call {
    method: &'static str,
    path: String,
    body: Option<Value>,
    ask: Option<(String, String)>,
    danger: bool,
    done: String,
}

fn call(
    method: &'static str,
    path: impl Into<String>,
    body: Value,
    done: impl Into<String>,
) -> Call {
    Call {
        method,
        path: path.into(),
        body: Some(body),
        ask: None,
        danger: false,
        done: done.into(),
    }
}

impl Call {
    fn ask(mut self, title: impl Into<String>, body: impl Into<String>) -> Self {
        self.ask = Some((title.into(), body.into()));
        self
    }

    fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

/// Whose brand is being changed; empty for the member's own.
struct Staff {
    acting: RefCell<String>,
    at: RefCell<String>,
    others: RefCell<Vec<(String, String)>>,
}

fn may(power: &str) -> bool {
    app().desk.may().contains(power)
}

fn ms(at: i64) -> String {
    when(at / 1000)
}

fn or(v: &Value, key: &str, usual: impl Into<String>) -> String {
    Some(json_text(v, key))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| usual.into())
}

/// Local date and time to unix seconds; none for an hour the clocks skip.
fn zone(y: i64, m: i64, d: i64, h: i64, min: i64) -> Option<i64> {
    let t =
        glib::DateTime::from_local(y as i32, m as i32, d as i32, h as i32, min as i32, 0.0).ok()?;
    (i64::from(t.hour()) == h && i64::from(t.minute()) == min).then(|| t.to_unix())
}

fn typed_time(v: &Value, key: &str) -> String {
    if int(v, key) > 0 {
        staff::time(local(int(v, key) / 1000))
    } else {
        String::new()
    }
}

fn tick(label: &str, on: bool) -> gtk::CheckButton {
    let c = gtk::CheckButton::with_label(label);
    c.set_active(on);
    c
}

fn many(gap: i32, all: impl IntoIterator<Item = W>) -> gtk::Box {
    let b = column(gap);
    all.into_iter().for_each(|w| b.append(&w));
    b
}

/// The rows of an answer, or why there are none.
fn rows_or(v: &Value, key: &str, none: &str, row: impl Fn(&Value) -> W) -> W {
    let all = list(v, key);
    if all.is_empty() {
        text(none).upcast()
    } else {
        many(10, all.into_iter().map(row)).upcast()
    }
}

/// A password made by the hub, shown this once.
fn once(place: &gtk::Box, v: &Value) {
    clear(place);
    let password = json_text(v, "temporary_password");
    if !password.is_empty() {
        let t = strong(&password);
        t.set_selectable(true);
        place.append(&notice(&[
            &text("One-time password. Give it to them securely: it is shown only here, once."),
            &t,
        ]));
    }
}

pub fn page() -> W {
    let body = signed_in("Sign in with a staff account to manage the brand.", || {
        live(
            || {
                format!(
                    "{:?} {:?}",
                    app().desk.auth.user().map(|u| u.id),
                    app().desk.may()
                )
            },
            || {
                let x = Rc::new(Staff {
                    acting: RefCell::default(),
                    at: RefCell::default(),
                    others: RefCell::default(),
                });
                let menu: Rc<RefCell<Option<Again>>> = Rc::default();
                let (m, y) = (menu.clone(), x.clone());
                let places = redrawn(move |a| {
                    m.replace(Some(a.clone()));
                    y.menu(a)
                });
                stack(14, &[&x.whose(menu), &places]).upcast()
            },
        )
        .upcast()
    });
    super::kit::page(&[&body])
}

impl Staff {
    /// Only the brand's own admin is asked for another brand. The platform's
    /// lists never are.
    fn brand_for(&self, path: &str) -> Option<String> {
        Some(self.acting.borrow().clone())
            .filter(|a| !a.is_empty() && path.starts_with("/v1/admin/"))
    }

    fn read(
        &self,
        what: &str,
        path: impl Into<String>,
        show: impl Fn(Value, &Reload) -> W + 'static,
    ) -> W {
        let path = path.into();
        let (d, brand) = (app_desk(), self.brand_for(&path));
        loaded(
            what,
            move || d.0.ask_hub_as(brand.as_deref(), "GET", &path, None),
            show,
        )
    }

    /// For what is made from more than one answer.
    fn asker(&self) -> impl Fn(&str) -> Result<Value, String> + Send + Sync + Clone + 'static {
        let (d, brand) = (Arc::new(app_desk()), self.brand_for("/v1/admin/"));
        move |path| {
            d.0.ask_hub_as(
                brand.as_deref().filter(|_| path.starts_with("/v1/admin/")),
                "GET",
                path,
                None,
            )
        }
    }

    /// A button that makes one change. What matters is asked about first.
    fn act(
        self: &Rc<Self>,
        label: &str,
        who: &str,
        make: impl Fn() -> Result<Call, String> + 'static,
        then: impl Fn(Value) + 'static,
    ) -> gtk::Button {
        let b = gtk::Button::with_label(label);
        if !who.is_empty() {
            b.update_property(&[gtk::accessible::Property::Label(&format!("{label}: {who}"))]);
        }
        let (x, then, yes) = (self.clone(), Rc::new(then), label.to_string());
        b.connect_clicked(move |b| {
            let c = match make() {
                Ok(c) => c,
                Err(e) => return problem(&e),
            };
            let (question, danger) = (c.ask.clone(), c.danger);
            let (c, x, then, b) = (
                RefCell::new(Some(c)),
                x.clone(),
                then.clone(),
                b.downgrade(),
            );
            let go = move || {
                let Some(c) = c.take() else { return };
                let (d, brand, then, b) =
                    (app_desk(), x.brand_for(&c.path), then.clone(), b.clone());
                if let Some(b) = b.upgrade() {
                    b.set_sensitive(false);
                }
                let done = c.done.clone();
                work(
                    move || {
                        d.0.ask_hub_as(brand.as_deref(), c.method, &c.path, c.body.as_ref())
                    },
                    move |r| {
                        if let Some(b) = b.upgrade() {
                            b.set_sensitive(true);
                        }
                        match r {
                            Ok(v) => {
                                if !done.is_empty() {
                                    tell(&format!("✓ {done}"));
                                }
                                then(v);
                            }
                            Err(e) => problem(&e),
                        }
                    },
                );
            };
            match question {
                Some((title, body)) => ask(&title, &body, &yes, danger, go),
                None => go(),
            }
        });
        b
    }

    /// The same, for a change whose answer only means the list is read again.
    fn change(
        self: &Rc<Self>,
        label: &str,
        who: &str,
        again: &Reload,
        make: impl Fn() -> Result<Call, String> + 'static,
    ) -> gtk::Button {
        let g = again.clone();
        self.act(label, who, make, move |_| g())
    }

    /// Whose brand this is. Someone from the platform may choose another.
    fn whose(self: &Rc<Self>, menu: Rc<RefCell<Option<Again>>>) -> W {
        let (x, get) = (self.clone(), self.asker());
        let read = move || {
            let me = get("/v1/me/capabilities")?;
            let brands = if flag(&me, "acts_on_other_brands") {
                get("/v1/platform/tenants")?
            } else {
                Value::Null
            };
            Ok((me, brands))
        };
        loaded(
            "the brands you may act for",
            read,
            move |(me, brands): (Value, Value), _| {
                let own = json_text(&me["tenant"], "id");
                let others: Vec<(String, String)> = list(&brands, "tenants")
                    .iter()
                    .map(|r| {
                        (
                            json_text(&r["tenant"], "id"),
                            json_text(&r["tenant"], "name"),
                        )
                    })
                    .filter(|(id, _)| *id != own)
                    .collect();
                if others.is_empty() {
                    return column(0).upcast();
                }
                x.others.replace(others.clone());
                let mut all = vec![(
                    String::new(),
                    format!("{} (yours)", json_text(&me["tenant"], "name")),
                )];
                all.extend(others);
                let said = strong("");
                said.set_visible(false);
                let (y, s, m) = (x.clone(), said.clone(), menu.clone());
                let pick = pick("Brand to manage", &all, &x.acting.borrow(), move |id| {
                    y.acting.replace(id.into());
                    let name = y
                        .others
                        .borrow()
                        .iter()
                        .find(|(k, _)| k == id)
                        .map(|(_, n)| n.clone());
                    s.set_visible(name.is_some());
                    s.set_text(&format!(
                        "▲ You are changing {}, not your own brand.",
                        name.unwrap_or_default()
                    ));
                    let m = m.borrow().clone();
                    if let Some(a) = m {
                        a.draw();
                    }
                });
                stack(6, &[&wrapped(&[&pick]), &said]).upcast()
            },
        )
    }

    fn menu(self: &Rc<Self>, a: &Again) -> W {
        let open = staff::open(&app().desk.may(), !self.acting.borrow().is_empty());
        let Some(first) = open.first() else {
            return text("Your role has nothing to manage here.").upcast();
        };
        if open.iter().all(|s| s.key != *self.at.borrow()) {
            self.at.replace(first.key.into());
        }
        let at = self.at.borrow().clone();
        let b = column(8);
        let mut groups: Vec<&str> = open.iter().map(|s| s.group).collect();
        groups.dedup();
        for g in groups {
            let all: Vec<(&str, &str)> = open
                .iter()
                .filter(|s| s.group == g)
                .map(|s| (s.key, s.title))
                .collect();
            let (x, a) = (self.clone(), a.clone());
            b.append(&stack(
                4,
                &[
                    &quiet(g),
                    &chips(&all, &at, move |k| {
                        x.at.replace(k.into());
                        a.draw();
                    }),
                ],
            ));
        }
        if let Some(s) = open.iter().find(|s| s.key == at) {
            b.append(&two(s.title, s.about));
            b.append(&self.section(s.key));
        }
        b.upcast()
    }

    fn section(self: &Rc<Self>, key: &str) -> W {
        let x = self.clone();
        match key {
            "members" => self.people("members"),
            "users" => self.people("users"),
            "roles" => self.roles(),
            "accounts" => self.read("the accounts", "/v1/admin/accounts", |v, _| {
                rows_or(&v, "accounts", "No accounts yet.", |a| {
                    card(&[&two(
                        &format!("{}, {}", int(a, "login"), json_text(a, "server")),
                        &format!(
                            "{}. User {}.",
                            capital(&json_text(a, "mode")),
                            int(a, "user_id")
                        ),
                    )])
                    .upcast()
                })
            }),
            "channels" => self.read("the channels", "/v1/admin/channels", move |v, again| {
                rows_or(&v, "channels", "No channels yet.", |c| x.channel(c, again))
            }),
            "profiles" => self.read(
                "the broker profiles",
                "/v1/admin/native-profiles",
                move |v, again| {
                    rows_or(&v, "profiles", "No profiles have been supplied.", |p| {
                        let (server, at) = (json_text(p, "server"), int(p, "updated_ms"));
                        let s = server.clone();
                        let gone = x.change("Delete", &server, again, move || {
                            Ok(call(
                                "DELETE",
                                format!(
                                    "/v1/admin/native-profiles/{}?expected_updated_ms={at}",
                                    seg(&s)
                                ),
                                json!({}),
                                "Profile deleted.",
                            )
                            .ask(
                                format!("Delete the profile for {s}?"),
                                "Members can no longer use it to connect to this server.",
                            )
                            .danger())
                        });
                        card(&[&row(
                            &two(
                                &server,
                                &format!("{}, changed {}", json_text(p, "broker"), ms(at)),
                            ),
                            &[&gone],
                        )])
                        .upcast()
                    })
                },
            ),
            "live" => self.timed(
                "live-calls",
                "sessions",
                "calls",
                "Add a call",
                Self::live_form,
            ),
            "events" => self.events(),
            "traders" => self.read("the traders", "/v1/admin/traders", move |v, again| {
                rows_or(
                    &v,
                    "traders",
                    "No trader profiles yet. Make a user a provider first.",
                    |t| x.trader(t, again),
                )
            }),
            "training" => self.training(),
            "branding" => self.branding(),
            "telegram" => self.telegram(),
            "audit" => self.audit("/v1/admin/audit", false),
            "platform-audit" => self.audit("/v1/platform/audit", true),
            "brands" => self.brands(),
            "partners" => self.partners(),
            _ => self.platform_channels(),
        }
    }

    // ---- people ------------------------------------------------------------------

    fn people(self: &Rc<Self>, kind: &'static str) -> W {
        let typed = Arc::new(Mutex::new(String::new()));
        let (find_box, find) = field(&format!("Search {kind}"), "", "Name or email", 28);
        let list_place = column(0);
        let (x, t, get) = (self.clone(), typed.clone(), self.asker());
        let held: Rc<RefCell<Option<Reload>>> = Rc::default();
        let h = held.clone();
        let all = loaded(
            &format!("the {kind}"),
            move || {
                let q = t.lock().map(|t| t.clone()).unwrap_or_default();
                get(&format!("/v1/admin/{kind}?q={}", seg(&q))).map(|v| (v, q))
            },
            move |(v, q): (Value, String), again| {
                h.replace(Some(again.clone()));
                let none = if q.is_empty() {
                    format!("No {kind} yet.")
                } else {
                    format!("Nobody matches “{q}”.")
                };
                rows_or(&v, kind, &none, |p| {
                    if kind == "members" {
                        x.member(p, again)
                    } else {
                        x.user(p, again)
                    }
                })
            },
        );
        list_place.append(&all);
        let look: Reload = Rc::new(move || {
            if let Ok(mut t) = typed.lock() {
                *t = find.text().trim().into();
            }
            let again = held.borrow().clone();
            if let Some(again) = again {
                again();
            }
        });
        if let Some(e) = find_box.last_child().and_downcast::<gtk::Entry>() {
            let l = look.clone();
            e.connect_activate(move |_| l());
        }
        let b = column(12);
        if kind == "users" {
            b.append(&self.usage());
        }
        if may("users.manage") {
            let (x, l) = (self.clone(), look.clone());
            b.append(&fold(
                if kind == "members" {
                    "Add a member"
                } else {
                    "Add a user"
                },
                move || {
                    if kind == "members" {
                        x.add_member(&l)
                    } else {
                        x.add_user(&l)
                    }
                },
            ));
        }
        let go = button("Search", move || look());
        go.set_valign(gtk::Align::End);
        b.append(&wrapped(&[&find_box, &go]));
        b.append(&list_place);
        b.upcast()
    }

    fn member(self: &Rc<Self>, m: &Value, again: &Reload) -> W {
        let (id, email) = (int(m, "id"), json_text(m, "email"));
        let (who, status) = (or(m, "name", email.clone()), json_text(m, "member_status"));
        let numbers: Vec<String> = list(m, "accounts")
            .iter()
            .map(|a| int(a, "login").to_string())
            .collect();
        let c = card(&[
            &two(
                &who,
                &format!(
                    "{email}. {}, {}.",
                    capital(&status),
                    if flag(m, "entitled") {
                        "receives signals"
                    } else {
                        "no signal access"
                    }
                ),
            ),
            &quiet(&format!(
                "WhatsApp: {}. Telegram: {}, {}. MT5: {}.",
                or(m, "whatsapp", "not set"),
                or(m, "telegram", "not set"),
                if flag(m, "telegram_linked") {
                    "linked"
                } else {
                    "not linked"
                },
                if numbers.is_empty() {
                    "none".into()
                } else {
                    numbers.join(", ")
                }
            )),
        ]);
        if may("users.manage") {
            let (x, m, g) = (self.clone(), m.clone(), again.clone());
            c.append(&fold("Edit", move || {
                let ((nb, n), (wb, w), (tb, t)) = (field("Name", &json_text(&m, "name"), "", 20), field("WhatsApp", &json_text(&m, "whatsapp"), "Full international number", 22), field("Telegram username", &json_text(&m, "telegram"), "", 18));
                let (w1, w2) = (who.clone(), who.clone());
                let save = x.change("Save", &who, &g, move || Ok(call("PATCH", format!("/v1/admin/members/{id}"), json!({ "name": n.text().trim(), "whatsapp": w.text().trim(), "telegram": t.text().trim() }), format!("{w1} saved."))));
                let gone = status == "removed";
                let other = x.change(if gone { "Restore member" } else { "Remove member" }, &who, &g, move || {
                    Ok(if gone {
                        call("POST", format!("/v1/admin/members/{id}/restore"), json!({}), format!("{w2} restored.")).ask(format!("Restore {w2}?"), "They get their access back.")
                    } else {
                        call("POST", format!("/v1/admin/members/{id}/remove"), json!({}), format!("{w2} removed.")).ask(format!("Remove {w2}?"), "They lose signals and the Telegram groups.").danger()
                    })
                });
                stack(10, &[&wrapped(&[&nb, &wb, &tb]), &wrapped(&[&save, &other])]).upcast()
            }));
        }
        c.upcast()
    }

    fn add_member(self: &Rc<Self>, again: &Reload) -> W {
        let all = [
            field("Name", "", "", 20),
            field("Email", "", "", 24),
            field("WhatsApp", "", "Full international number", 22),
            field("Telegram username", "", "", 18),
            field("MT5 account numbers", "", "Spaces or commas between", 24),
        ];
        let row = wrapped(&[]);
        all.iter().for_each(|(b, _)| row.append(b));
        let e: Vec<gtk::Entry> = all.into_iter().map(|(_, e)| e).collect();
        let (made, g, e2) = (column(0), again.clone(), e.clone());
        let place = made.clone();
        let save = self.act(
            "Save member",
            "",
            move || {
                let t = |i: usize| e[i].text().trim().to_string();
                let name = staff::need(&t(0), "Name")?;
                Ok(call("POST", "/v1/admin/members", json!({ "name": name, "email": t(1), "whatsapp": t(2), "telegram": t(3), "accounts": staff::logins(&t(4))? }), format!("{name} added.")))
            },
            move |v| {
                once(&place, &v);
                e2.iter().for_each(|e| e.set_text(""));
                g();
            },
        );
        save.add_css_class("suggested-action");
        stack(10, &[&row, &wrapped(&[&save]), &made]).upcast()
    }

    /// The roles this member may give, with the one now first.
    /// Tells the key of the one chosen, and its name.
    fn role_pick(&self, now: &str, name: &str, set: impl Fn(&str, &str) + Clone + 'static) -> W {
        let (now, name) = (now.to_string(), name.to_string());
        self.read("the roles", "/v1/admin/roles", move |v, _| {
            let mut all = vec![(now.clone(), name.clone())];
            all.extend(
                list(&v, "roles")
                    .iter()
                    .filter(|r| flag(r, "editable_by_you") && json_text(r, "key") != now)
                    .map(|r| {
                        (
                            json_text(r, "key"),
                            staff::role_name(&json_text(r, "name"), &json_text(r, "key")),
                        )
                    }),
            );
            let (set, names) = (set.clone(), all.clone());
            let chosen = move |k: &str| set(k, names.iter().find(|n| n.0 == k).map_or(k, |n| &n.1));
            wrapped(&[&pick("Role", &all, &now, chosen)]).upcast()
        })
    }

    fn add_user(self: &Rc<Self>, again: &Reload) -> W {
        let ((nb, n), (eb, e), (tb, t)) = (
            field("Name", "", "", 20),
            field("Email", "", "", 24),
            field("Telegram username", "", "", 18),
        );
        let role = Rc::new(RefCell::new("customer".to_string()));
        let b = stack(10, &[&wrapped(&[&nb, &eb, &tb])]);
        if may("users.promote") {
            let r = role.clone();
            b.append(&self.role_pick("customer", "Customer", move |v, _| {
                r.replace(v.into());
            }));
        }
        let (made, g, all) = (column(0), again.clone(), [n.clone(), e.clone(), t.clone()]);
        let place = made.clone();
        let save = self.act(
            "Create user",
            "",
            move || {
                let name = staff::need(&n.text(), "Name")?;
                Ok(call("POST", "/v1/admin/users", json!({ "name": name, "email": staff::need(&e.text(), "Email")?, "telegram": t.text().trim(), "role": role.borrow().clone() }), format!("{name} added.")))
            },
            move |v| {
                once(&place, &v);
                all.iter().for_each(|e| e.set_text(""));
                g();
            },
        );
        save.add_css_class("suggested-action");
        b.append(&wrapped(&[&save]));
        b.append(&made);
        b.upcast()
    }

    fn user(self: &Rc<Self>, u: &Value, again: &Reload) -> W {
        let who = or(u, "name", json_text(u, "email"));
        let role = staff::role_name(&json_text(u, "role_name"), &json_text(u, "role"));
        let on = json_text(u, "status") == "active";
        let about = format!(
            "{}. {role}, {}{}.",
            json_text(u, "email"),
            if on { "can sign in" } else { "sign-in off" },
            if flag(u, "provider") {
                ", provider"
            } else {
                ""
            }
        );
        let (x, u, g, name) = (self.clone(), u.clone(), again.clone(), who.clone());
        card(&[
            &two(&who, &about),
            &fold("Manage", move || x.user_tools(&u, &name, &role, on, &g)),
        ])
        .upcast()
    }

    fn user_tools(
        self: &Rc<Self>,
        u: &Value,
        who: &str,
        role_name: &str,
        on: bool,
        again: &Reload,
    ) -> W {
        let id = int(u, "id");
        let path = format!("/v1/admin/users/{id}");
        let b = column(12);
        if may("users.promote") {
            let was = json_text(u, "role");
            let role = Rc::new(RefCell::new((was.clone(), role_name.to_string())));
            let r = role.clone();
            let pick = self.role_pick(&was, role_name, move |v, name| {
                r.replace((v.into(), name.into()));
            });
            let (p, w, from) = (path.clone(), who.to_string(), role_name.to_string());
            let save = self.change("Change role", who, again, move || {
                let (to, called) = role.borrow().clone();
                if to == was {
                    return Err("Choose another role first.".into());
                }
                Ok(call(
                    "PUT",
                    format!("{p}/role"),
                    json!({ "role": to }),
                    "Role changed.",
                )
                .ask(
                    format!("Change {w}’s role?"),
                    format!("From {from} to {called}. It changes what they may do at once."),
                ))
            });
            b.append(&pick);
            b.append(&wrapped(&[&save]));
        }
        if may("channels.grant") {
            b.append(&self.grants(&path));
        }
        // A change that is only asked about, with nothing to fill in.
        let tool = |label: &'static str,
                    method: &'static str,
                    end: &'static str,
                    body: Value,
                    ask: String,
                    danger: bool,
                    done: &'static str| {
            let (p, w) = (format!("{path}{end}"), who.to_string());
            self.change(label, who, again, move || {
                let c = call(method, p.clone(), body.clone(), done);
                let c = if ask.is_empty() {
                    c
                } else {
                    c.ask(format!("{label}: {w}?"), ask.clone())
                };
                Ok(if danger { c.danger() } else { c })
            })
        };
        if may("users.manage") {
            let provider = flag(u, "provider");
            let (d, brand, p, w) = (
                Arc::new(app_desk()),
                self.brand_for(&path),
                format!("{path}/data"),
                who.to_string(),
            );
            let data = named(
                button("Save their data", move || {
                    let (d, brand, p) = (d.clone(), brand.clone(), p.clone());
                    ask(&format!("Save the data of {w}?"), "Everything held about them. Check the request came from them first, and send it to them securely.", "Save their data", false, move || {
                        let (d, brand, p) = (d.clone(), brand.clone(), p.clone());
                        save_file(&format!("user-{id}-data.json"), move || serde_json::to_vec_pretty(&d.0.ask_hub_as(brand.as_deref(), "GET", &p, None)?).map_err(|e| e.to_string()));
                    });
                }),
                &format!("Save their data: {who}"),
            );
            b.append(&wrapped(&[
                &tool(if provider { "Remove provider status" } else { "Make provider" }, "PATCH", "", json!({ "provider": !provider }), format!("This changes whether {who} is one of the brand’s traders."), false, "Changed."),
                &tool(
                    if on { "Turn sign-in off" } else { "Turn sign-in on" },
                    "PATCH",
                    "",
                    json!({ "status": if on { "disabled" } else { "active" } }),
                    if on { format!("{who} is not able to sign in until it is turned on again.") } else { format!("{who} can sign in again.") },
                    on,
                    "Changed.",
                ),
                &tool("Email a password reset", "POST", "/send-reset", json!({}), String::new(), false, "Reset sent."),
                &tool("Reset two-step sign-in", "POST", "/reset-2fa", json!({}), "This turns off their authenticator, email codes and recovery codes and signs out every device. Check it is really them first.".into(), true, "Two-step sign-in reset."),
                &data,
                &tool("Erase this user", "POST", "/erase", json!({ "confirm": "ERASE" }), "Erases their sign-in, name, email and contacts, MT5 numbers, journal, charts, scripts, bookings, alerts and trader profile, and removes them from the Telegram groups. It cannot be undone. Kept without their name, as the law requires: a record of the erasure (2 years), exchange data-usage records (24 months) and broker commission records (6 years). Check the request came from them first.".into(), true, "Erased."),
            ]));
        }
        if may("sessions.revoke") {
            b.append(&wrapped(&[&tool(
                "Sign out all devices",
                "POST",
                "/sessions/revoke",
                json!({}),
                format!("Every sign-in of {who} ends."),
                true,
                "Signed out.",
            )]));
        }
        if may("push.manage") {
            let (x, p) = (self.clone(), path.clone());
            b.append(&self.read(
                "their devices",
                format!("{path}/devices"),
                move |v, again| {
                    rows_or(&v, "devices", "No devices get notifications.", |d| {
                        let (id, p, kind) =
                            (int(d, "id"), p.clone(), capital(&json_text(d, "kind")));
                        let gone =
                            x.change("Remove", &format!("{kind} device"), again, move || {
                                Ok(call(
                                    "DELETE",
                                    format!("{p}/devices/{id}"),
                                    json!({}),
                                    "Device removed.",
                                ))
                            });
                        row(
                            &two(
                                &format!("{kind} device"),
                                &format!("Added {}.", ms(int(d, "created_ms"))),
                            ),
                            &[&gone],
                        )
                        .upcast()
                    })
                },
            ));
        }
        b.upcast()
    }

    fn grants(self: &Rc<Self>, path: &str) -> W {
        let (get, x, p, p2) = (
            self.asker(),
            self.clone(),
            path.to_string(),
            path.to_string(),
        );
        let read = move || Ok((get("/v1/admin/channels")?, get(&format!("{p}/grants"))?));
        loaded(
            "their channels",
            read,
            move |(channels, v): (Value, Value), again| {
                let gets: Vec<i64> = v["entitled_channels"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                rows_or(&channels, "channels", "The brand has no channels.", |c| {
                    let (id, name) = (int(c, "channel_id"), or(c, "label", json_text(c, "name")));
                    let said = list(&v, "grants")
                        .into_iter()
                        .find(|g| int(g, "channel_id") == id)
                        .map(|g| flag(g, "allow"));
                    let state = match said {
                        Some(true) => "✓ Granted",
                        Some(false) => "✕ Blocked",
                        None if gets.contains(&id) => "✓ Gets it",
                        None => "Not granted",
                    };
                    let set = |label: &str, method: &'static str, allow: bool| {
                        let p = p2.clone();
                        x.change(label, &name, again, move || {
                            Ok(call(
                                method,
                                format!("{p}/grants/{id}"),
                                json!({ "allow": allow }),
                                "Changed.",
                            ))
                        })
                    };
                    let acts = line(&[&if said.is_some() {
                        set("Clear", "DELETE", true)
                    } else {
                        set("Grant", "PUT", true)
                    }]);
                    if said != Some(false) {
                        acts.append(&set("Block", "PUT", false));
                    }
                    row(&two(&name, state), &[&acts]).upcast()
                })
            },
        )
    }

    fn roles(self: &Rc<Self>) -> W {
        let (get, x) = (self.asker(), self.clone());
        let read = move || {
            let (me, roles) = (get("/v1/me/capabilities")?, get("/v1/admin/roles")?);
            Ok((me, roles))
        };
        let acting = self.acting.borrow().clone();
        loaded("the roles", read, move |(me, v): (Value, Value), again| {
            // Another brand is never the platform's own.
            let can = staff::grantable(
                words(&me, "capabilities"),
                acting.is_empty() && flag(&me["tenant"], "platform"),
            );
            let (y, c, g) = (x.clone(), can.clone(), again.clone());
            let add = fold("Add a role", move || {
                let ((kb, k), (nb, n)) = (
                    field("Short name, for the records", "", "for example support", 24),
                    field("Role name", "", "for example Support team", 26),
                );
                let (ticks, chosen) = powers(&c, &[]);
                let save = y.change("Create role", "", &g, move || Ok(call("POST", "/v1/admin/roles", json!({ "key": staff::need(&k.text(), "Short name")?, "name": staff::need(&n.text(), "Role name")?, "capabilities": chosen() }), "Role created.")));
                stack(10, &[&wrapped(&[&kb, &nb]), &ticks, &wrapped(&[&save])]).upcast()
            });
            stack(
                12,
                &[
                    &add,
                    &rows_or(&v, "roles", "No roles yet.", |r| x.role(r, &can, again)),
                ],
            )
            .upcast()
        })
    }

    fn role(self: &Rc<Self>, r: &Value, can: &[String], again: &Reload) -> W {
        let (key, has, users) = (
            json_text(r, "key"),
            words(r, "capabilities"),
            int(r, "users"),
        );
        let name = staff::role_name(&json_text(r, "name"), &key);
        let builtin = flag(r, "builtin");
        let plain = key == "customer" && builtin;
        let c = card(&[&two(
            &name,
            &format!(
                "{users} {}. {}.",
                if users == 1 { "user" } else { "users" },
                if has.is_empty() {
                    "No staff powers".into()
                } else {
                    staff::powers(&has)
                }
            ),
        )]);
        if flag(r, "editable_by_you") {
            let (x, can, g) = (self.clone(), can.to_vec(), again.clone());
            c.append(&fold("Edit", move || {
                let (nb, n) = field("Role name", &name, "", 24);
                let b = stack(10, &[&wrapped(&[&nb])]);
                // A power this member cannot give is kept as it is.
                let kept: Vec<String> = has.iter().filter(|h| !can.contains(h)).cloned().collect();
                let chosen: Box<dyn Fn() -> Vec<String>> = if plain {
                    b.append(&quiet(
                        "The sign-up role never has staff powers. Add another role for those.",
                    ));
                    Box::new(Vec::new)
                } else {
                    let (ticks, chosen) = powers(&can, &has);
                    b.append(&ticks);
                    if !kept.is_empty() {
                        b.append(&quiet(&format!(
                            "It also keeps what you cannot give or take: {}.",
                            staff::powers(&kept)
                        )));
                    }
                    Box::new(move || kept.iter().cloned().chain(chosen()).collect())
                };
                let path = format!("/v1/admin/roles/{}", seg(&key));
                let (p, was) = (path.clone(), name.clone());
                let acts = wrapped(&[&x.change("Save role", &name, &g, move || {
                    let mut body = json!({ "name": staff::need(&n.text(), "Role name")? });
                    let all = chosen();
                    let said = if all.is_empty() {
                        "no staff powers".into()
                    } else {
                        staff::powers(&all)
                    };
                    if !plain {
                        body["capabilities"] = json!(all);
                    }
                    Ok(call("PATCH", p.clone(), body, "Role saved.").ask(
                        format!("Change {was}?"),
                        format!("For everyone with this role ({users} now). It will have: {said}."),
                    ))
                })]);
                if !builtin {
                    let n = name.clone();
                    acts.append(&x.change("Delete role", &name, &g, move || {
                        Ok(call("DELETE", path.clone(), json!({}), "Role deleted.")
                            .ask(format!("Delete {n}?"), "The role is removed.")
                            .danger())
                    }));
                }
                b.append(&acts);
                b.upcast()
            }));
        }
        c.upcast()
    }

    // ---- channels ----------------------------------------------------------------

    fn channel(self: &Rc<Self>, c: &Value, again: &Reload) -> W {
        let (id, name, trail) = (
            int(c, "channel_id"),
            json_text(c, "name"),
            flag_or(c, "trailing_allowed", true),
        );
        let b = card(&[&two(
            &name,
            &format!(
                "{}. {} Trailing stops {}.",
                if flag(c, "live") { "✓ Live" } else { "Off" },
                Some(json_text(c, "default_symbol"))
                    .filter(|s| !s.is_empty())
                    .map(|s| s + ".")
                    .unwrap_or_default(),
                if trail { "allowed" } else { "not allowed" }
            ),
        )]);
        if may("channels.label") {
            let (lb, l) = field("Name members see", &json_text(c, "label"), "", 26);
            let save = self.change("Save name", &name, again, move || {
                Ok(call(
                    "PUT",
                    format!("/v1/admin/channels/{id}"),
                    json!({ "label": l.text().trim() }),
                    "Channel saved.",
                ))
            });
            save.set_valign(gtk::Align::End);
            b.append(&wrapped(&[&lb, &save]));
        }
        if may("channels.trailing") {
            let n = name.clone();
            b.append(&wrapped(&[&self.change(
                if trail {
                    "Stop trailing"
                } else {
                    "Allow trailing"
                },
                &name,
                again,
                move || {
                    let said = if trail {
                        format!("Members’ apps stop trailing stops on trades from {n}.")
                    } else {
                        format!("Members’ apps may trail stops on trades from {n}.")
                    };
                    Ok(call(
                        "PUT",
                        format!("/v1/admin/channels/{id}/trailing"),
                        json!({ "trailing_allowed": !trail }),
                        "Channel saved.",
                    )
                    .ask(
                        if trail {
                            "Stop trailing?"
                        } else {
                            "Allow trailing?"
                        },
                        said,
                    ))
                },
            )]));
        }
        b.upcast()
    }

    fn platform_channels(self: &Rc<Self>) -> W {
        let held: Rc<RefCell<Option<Reload>>> = Rc::default();
        let (h, both) = (held.clone(), may("channels.offer") && may("tenants.manage"));
        let bring = fold("Bring channels in from the desk", move || {
            let h = h.clone();
            let choose = button("Choose the file", move || {
                let h = h.clone();
                open_file(
                    "The desk’s settings",
                    "Settings file",
                    &["json"],
                    move |path| {
                        let name = path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string();
                        let v: Value = match std::fs::read_to_string(&path)
                            .ok()
                            .and_then(|t| serde_json::from_str(&t).ok())
                            .filter(|v: &Value| !v.is_null())
                        {
                            Some(v) => v,
                            None => return problem("That file is not the desk’s settings."),
                        };
                        ask(
                            "Bring these channels in?",
                            &format!("From {name}."),
                            "Bring in",
                            false,
                            move || {
                                let (d, v, h) = (app_desk(), v.clone(), h.clone());
                                work(
                                    move || {
                                        d.0.ask_hub(
                                            "POST",
                                            "/v1/platform/channels/import",
                                            Some(&v),
                                        )
                                    },
                                    move |r| {
                                        match r {
                                            Ok(v) if int(&v, "imported") > 0 => tell(&format!(
                                                "✓ Channels brought in: {}.",
                                                int(&v, "imported")
                                            )),
                                            Ok(_) => problem("The file had no channels in it."),
                                            Err(e) => problem(&e),
                                        }
                                        let again = h.borrow().clone();
                                        if let Some(again) = again {
                                            again();
                                        }
                                    },
                                );
                            },
                        );
                    },
                );
            });
            stack(8, &[&quiet("Choose the settings file the desk exported. Channels already here stay on or off as they are; new ones start off."), &wrapped(&[&choose])]).upcast()
        });
        let (get, x) = (self.asker(), self.clone());
        let read = move || {
            Ok((
                get("/v1/platform/channels")?,
                if both {
                    get("/v1/platform/tenants")?
                } else {
                    Value::Null
                },
            ))
        };
        let all = loaded(
            "the channels",
            read,
            move |(v, brands): (Value, Value), again| {
                held.replace(Some(again.clone()));
                let brands: Vec<(String, String)> = list(&brands, "tenants")
                    .iter()
                    .map(|r| {
                        (
                            json_text(&r["tenant"], "id"),
                            json_text(&r["tenant"], "name"),
                        )
                    })
                    .collect();
                let rows = staff::channels(list(&v, "channels"));
                if rows.is_empty() {
                    return text("No channels yet.").upcast();
                }
                many(
                    10,
                    rows.into_iter()
                        .map(|(c, topic)| x.platform_channel(c, &topic, &brands, again)),
                )
                .upcast()
            },
        );
        stack(
            12,
            &[
                &bring,
                &quiet("Each topic of a forum group is a channel of its own. New ones start off."),
                &all,
            ],
        )
        .upcast()
    }

    fn platform_channel(
        self: &Rc<Self>,
        c: &Value,
        topic: &str,
        brands: &[(String, String)],
        again: &Reload,
    ) -> W {
        let (id, name, on, usual) = (
            int(c, "id"),
            json_text(c, "name"),
            flag(c, "enabled"),
            json_text(c, "default_symbol"),
        );
        let at = if topic.is_empty() {
            format!("Number {id}")
        } else {
            topic.into()
        };
        let b = card(&[&two(
            &name,
            &format!(
                "{at}. {}. {}.",
                if usual.is_empty() {
                    "No usual market"
                } else {
                    &usual
                },
                if on { "✓ On" } else { "Off" }
            ),
        )]);
        let (x, g, n) = (self.clone(), again.clone(), name.clone());
        b.append(&fold("Edit", move || {
            let ((nb, e), (sb, s)) = (field("Name", &n, "", 26), field("Usual market", &usual, "", 14));
            let path = format!("/v1/platform/channels/{id}");
            let (p1, p2, p3, n1, n2) = (path.clone(), path.clone(), path, n.clone(), n.clone());
            wrapped(&[
                &nb,
                &sb,
                &x.change("Save channel", &n, &g, move || Ok(call("PUT", p1.clone(), json!({ "name": staff::need(&e.text(), "Name")?, "default_symbol": s.text().trim() }), "Channel saved."))),
                &x.change(if on { "Turn off" } else { "Turn on" }, &n, &g, move || {
                    let c = call("PUT", p2.clone(), json!({ "enabled": !on }), "Changed.").ask(format!("Turn {n1} {}?", if on { "off" } else { "on" }), "This changes whether every brand with this channel gets its signals.");
                    Ok(if on { c.danger() } else { c })
                }),
                &x.change("Remove channel", &n, &g, move || {
                    let mut c = call("DELETE", p3.clone(), Value::Null, "Channel removed.").ask(format!("Remove {n2}?"), "It goes from every list, and nothing it posts is read or sent again. Its past signals are kept.").danger();
                    c.body = None;
                    Ok(c)
                }),
            ])
            .upcast()
        }));
        if !brands.is_empty() {
            let (x, brands) = (self.clone(), brands.to_vec());
            b.append(&fold("Offer to a brand", move || {
                let to = Rc::new(RefCell::new(String::new()));
                let mut all = vec![(String::new(), "Choose".to_string())];
                all.extend(brands.iter().cloned());
                let t = to.clone();
                let which = pick("Brand", &all, "", move |v| {
                    t.replace(v.into());
                });
                let (lb, l) = field("The brand’s name for it", "", &name, 24);
                let chosen = {
                    let brands = brands.clone();
                    move || {
                        brands
                            .iter()
                            .find(|(k, _)| *k == *to.borrow())
                            .cloned()
                            .ok_or("Choose a brand first.".to_string())
                    }
                };
                let (c2, n1, n2) = (chosen.clone(), name.clone(), name.clone());
                let offer = x.act(
                    "Offer",
                    &name,
                    move || {
                        let (b, who) = chosen()?;
                        Ok(call(
                            "PUT",
                            format!("/v1/platform/tenants/{}/channels/{id}", seg(&b)),
                            json!({ "access": "grant", "label": l.text().trim() }),
                            format!("{n1} offered to {who}."),
                        )
                        .ask(
                            format!("Offer {n1} to {who}?"),
                            "The brand can give it to its members.",
                        ))
                    },
                    |_| {},
                );
                let back = x.act(
                    "Withdraw",
                    &name,
                    move || {
                        let (b, who) = c2()?;
                        Ok(call(
                            "DELETE",
                            format!("/v1/platform/tenants/{}/channels/{id}", seg(&b)),
                            json!({}),
                            format!("{n2} withdrawn from {who}."),
                        )
                        .ask(
                            format!("Withdraw {n2} from {who}?"),
                            "Its members stop getting the signals.",
                        )
                        .danger())
                    },
                    |_| {},
                );
                stack(10, &[&wrapped(&[&which, &lb]), &wrapped(&[&offer, &back])]).upcast()
            }));
        }
        b.upcast()
    }

    // ---- community ---------------------------------------------------------------

    /// What is coming and what is past, each opened to change it.
    fn timed(
        self: &Rc<Self>,
        path: &'static str,
        key: &'static str,
        name: &'static str,
        add: &str,
        form: fn(&Rc<Self>, Option<&Value>, &Reload) -> W,
    ) -> W {
        let past = Rc::new(Cell::new(false));
        let held: Rc<RefCell<Option<Again>>> = Rc::default();
        let (x, h) = (self.clone(), held.clone());
        let new = fold(add, move || {
            let h = h.clone();
            form(
                &x,
                None,
                &(Rc::new(move || {
                    let a = h.borrow().clone();
                    if let Some(a) = a {
                        a.draw();
                    }
                }) as Reload),
            )
        });
        let x = self.clone();
        let all = redrawn(move |a| {
            held.replace(Some(a.clone()));
            let (p, g, old, y) = (past.clone(), a.clone(), past.get(), x.clone());
            let bar = chips(
                &[("next", "Coming up"), ("past", &format!("Past {name}"))],
                if old { "past" } else { "next" },
                move |k| {
                    p.set(k == "past");
                    g.draw();
                },
            );
            let rows = x.read(
                &format!("the {name}"),
                format!("/v1/admin/{path}?past={old}"),
                move |v, again| {
                    rows_or(&v, key, &format!("No {name} here."), |r| {
                        let (y, r, g) = (y.clone(), r.clone(), again.clone());
                        fold(
                            &format!(
                                "{}, {}. {}",
                                json_text(&r, "title"),
                                ms(int(&r, "starts_ms")),
                                capital(&json_text(&r, "status"))
                            ),
                            move || form(&y, Some(&r), &g),
                        )
                        .upcast()
                    })
                },
            );
            stack(10, &[&bar, &rows]).upcast()
        });
        stack(12, &[&new, &all]).upcast()
    }

    fn live_form(self: &Rc<Self>, c: Option<&Value>, again: &Reload) -> W {
        let (new, was) = (c.is_none(), c.cloned().unwrap_or(Value::Null));
        let mut f = Form::default();
        f.line("title", "Call title", &json_text(&was, "title"), "", 36)
            .long(
                "description",
                "Description",
                &json_text(&was, "description"),
            );
        f.row();
        let minutes = if new {
            "60".into()
        } else {
            int(&was, "duration_min").to_string()
        };
        let trader = Some(int(&was["educator"], "id"))
            .filter(|n| *n > 0)
            .map(|n| n.to_string())
            .unwrap_or_default();
        f.line(
            "starts",
            "Starts",
            &typed_time(&was, "starts_ms"),
            "2027-03-31 18:30",
            18,
        )
        .line("minutes", "Minutes", &minutes, "", 6)
        .line("trader", "Trader’s user number", &trader, "", 10);
        f.row();
        f.line(
            "join",
            "Join link",
            &json_text(&was, "join_url"),
            "https://",
            36,
        )
        .line(
            "recording",
            "Recording link",
            &json_text(&was, "recording_url"),
            "https://",
            36,
        );
        let members = tick("Members only", new || flag(&was, "members_only"));
        f.all.append(&members);
        if !new {
            f.status(&json_text(&was, "status"));
        }
        let path = if new {
            "/v1/admin/live-calls".to_string()
        } else {
            format!("/v1/admin/live-calls/{}", int(&was, "id"))
        };
        self.save_and_delete(
            f,
            "call",
            &json_text(&was, "title"),
            new,
            path,
            "It is removed for everyone.",
            again,
            move |get| staff::live_call(get, members.is_active(), !new, &zone),
        )
    }

    fn save_and_delete(
        self: &Rc<Self>,
        f: Form,
        what: &'static str,
        title: &str,
        new: bool,
        path: String,
        gone: &'static str,
        again: &Reload,
        make: impl Fn(&dyn Fn(&str) -> String) -> Result<Value, String> + 'static,
    ) -> W {
        let (values, p, t) = (f.values, path.clone(), title.to_string());
        let save = self.change(&format!("Save {what}"), title, again, move || {
            let get = |k: &str| {
                values
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v())
                    .unwrap_or_default()
            };
            Ok(call(
                if new { "POST" } else { "PATCH" },
                p.clone(),
                make(&get)?,
                format!("{} saved.", capital(what)),
            ))
        });
        save.add_css_class("suggested-action");
        let acts = wrapped(&[&save]);
        if !new {
            acts.append(
                &self.change(&format!("Delete {what}"), title, again, move || {
                    Ok(call(
                        "DELETE",
                        path.clone(),
                        json!({}),
                        format!("{} deleted.", capital(what)),
                    )
                    .ask(format!("Delete {t}?"), gone)
                    .danger())
                }),
            );
        }
        f.all.append(&acts);
        f.all.upcast()
    }

    fn events(self: &Rc<Self>) -> W {
        let x = self.clone();
        let hubs = self.read("the hubs", "/v1/admin/hubs", move |v, again| {
            let c = card(&[&heading("Hubs")]);
            for h in list(&v, "hubs") {
                let (y, h, g) = (x.clone(), h.clone(), again.clone());
                c.append(&fold(
                    &format!(
                        "{}, {}. Number {}",
                        json_text(&h, "name"),
                        json_text(&h, "city"),
                        int(&h, "id")
                    ),
                    move || y.venue(Some(&h), &g),
                ));
            }
            let (y, g) = (x.clone(), again.clone());
            c.append(&fold("Add a hub", move || y.venue(None, &g)));
            c.upcast()
        });
        stack(
            14,
            &[
                &hubs,
                &heading("Events"),
                &self.timed(
                    "events",
                    "events",
                    "events",
                    "Add an event",
                    Self::event_form,
                ),
            ],
        )
        .upcast()
    }

    fn venue(self: &Rc<Self>, v: Option<&Value>, again: &Reload) -> W {
        let (new, was) = (v.is_none(), v.cloned().unwrap_or(Value::Null));
        let mut f = Form::default();
        f.row();
        f.line("name", "Hub name", &json_text(&was, "name"), "", 24)
            .line("city", "City", &json_text(&was, "city"), "", 18)
            .line("address", "Address", &json_text(&was, "address"), "", 36);
        f.long(
            "description",
            "Description",
            &json_text(&was, "description"),
        );
        let members = tick("Members only", new || flag(&was, "members_only"));
        f.all.append(&members);
        let path = if new {
            "/v1/admin/hubs".to_string()
        } else {
            format!("/v1/admin/hubs/{}", int(&was, "id"))
        };
        self.save_and_delete(f, "hub", &json_text(&was, "name"), new, path, "Its events stay, without a hub.", again, move |get| {
            Ok(json!({ "name": staff::need(&get("name"), "Hub name")?, "city": get("city").trim(), "address": get("address").trim(), "description": get("description"), "members_only": members.is_active() }))
        })
    }

    fn event_form(self: &Rc<Self>, e: Option<&Value>, again: &Reload) -> W {
        let (new, was) = (e.is_none(), e.cloned().unwrap_or(Value::Null));
        let count = |v: &Value, k: &str| {
            Some(int(v, k))
                .filter(|n| *n > 0)
                .map(|n| n.to_string())
                .unwrap_or_default()
        };
        let mut f = Form::default();
        f.line("title", "Event title", &json_text(&was, "title"), "", 36)
            .long(
                "description",
                "Description",
                &json_text(&was, "description"),
            );
        f.row();
        f.choice(
            "kind",
            "Where it happens",
            &[("in_person", "In person"), ("online", "Online")],
            if json_text(&was, "kind") == "online" {
                "online"
            } else {
                "in_person"
            },
        );
        f.line("hub", "Hub number", &count(&was["hub"], "id"), "None", 8)
            .line(
                "room",
                "Room or address",
                &json_text(&was, "location"),
                "",
                26,
            )
            .line(
                "join",
                "Join link (online)",
                &json_text(&was, "join_url"),
                "https://",
                30,
            );
        f.row();
        f.line(
            "starts",
            "Starts",
            &typed_time(&was, "starts_ms"),
            "2027-03-31 18:30",
            18,
        )
        .line(
            "ends",
            "Ends",
            &typed_time(&was, "ends_ms"),
            "2027-03-31 20:00",
            18,
        );
        f.line("places", "Places", &count(&was, "capacity"), "No limit", 8)
            .line(
                "cutoff",
                "Bookings close (hours before)",
                &num_opt(&was, "cutoff_min")
                    .map(|m| plain(m / 60.0))
                    .unwrap_or_default(),
                "At the end",
                10,
            );
        let members = tick("Members only", new || flag(&was, "members_only"));
        f.all.append(&members);
        let series = tick("This and later dates in the series", false);
        if new {
            f.row();
            f.choice(
                "every",
                "Repeats",
                &[
                    ("", "Once only"),
                    ("week", "Every week"),
                    ("month", "Every month"),
                ],
                "",
            )
            .line(
                "dates",
                "How many dates, with the first, when it repeats",
                "4",
                "",
                6,
            );
        } else {
            f.status(&json_text(&was, "status"));
            if num_opt(&was, "series_id").is_some() {
                f.all.append(&series);
            }
        }
        let id = int(&was, "id");
        let path = if new {
            "/v1/admin/events".to_string()
        } else {
            format!("/v1/admin/events/{id}")
        };
        let b = column(12);
        b.append(&self.save_and_delete(
            f,
            "event",
            &json_text(&was, "title"),
            new,
            path,
            "It is removed for everyone, with its bookings.",
            again,
            move |get| {
                let mut o =
                    staff::event(get, members.is_active(), !new, series.is_active(), &zone)?;
                if new {
                    if let Some(r) = staff::repeat(
                        local(int(&o, "starts_ms") / 1000),
                        &get("every"),
                        &get("dates"),
                        &zone,
                    )? {
                        o["repeat"] = r;
                    }
                }
                Ok(o)
            },
        ));
        if !new {
            let x = self.clone();
            b.append(&fold(
                &format!(
                    "Who is coming: {} booked, {} waiting",
                    int(&was, "going"),
                    int(&was, "waiting")
                ),
                move || x.attendees(id),
            ));
            b.append(&wrapped(&[&self.report(
                "Save the list as CSV",
                &format!("Save who is coming to {} as CSV", json_text(&was, "title")),
                move || {
                    Ok((
                        format!("/v1/admin/events/{id}/attendees.csv"),
                        format!("event-{id}-attendees.csv"),
                    ))
                },
            )]));
        }
        b.upcast()
    }

    fn attendees(self: &Rc<Self>, id: i64) -> W {
        let x = self.clone();
        self.read(
            "who is coming",
            format!("/v1/admin/events/{id}/rsvps"),
            move |v, again| {
                let all = list(&v, "attendees");
                if all.is_empty() {
                    return text("Nobody yet.").upcast();
                }
                let b = column(8);
                for a in all {
                    let (user, here, waits) = (
                        int(a, "user_id"),
                        flag(a, "attended"),
                        json_text(a, "state") == "waiting",
                    );
                    let name = or(a, "name", format!("User {user}"));
                    let about = two(
                        &name,
                        &if waits {
                            format!("Waiting, number {}", int(a, "position"))
                        } else if here {
                            "✓ Checked in".into()
                        } else {
                            "Booked".into()
                        },
                    );
                    if waits {
                        b.append(&about);
                    } else {
                        let set = x.change(
                            if here { "Undo check-in" } else { "Check in" },
                            &name,
                            again,
                            move || {
                                Ok(call(
                                    "POST",
                                    format!("/v1/admin/events/{id}/check-in"),
                                    json!({ "user_id": user, "attended": !here }),
                                    "",
                                ))
                            },
                        );
                        b.append(&row(&about, &[&set]));
                    }
                }
                let (mb, m) = writing("Message them", "", 80);
                let to = Rc::new(RefCell::new("booked".to_string()));
                let t = to.clone();
                let who = pick(
                    "To",
                    &[
                        ("booked", "People with a place"),
                        ("waiting", "The waiting list"),
                        ("everyone", "Everyone"),
                    ],
                    "booked",
                    move |v| {
                        t.replace(v.into());
                    },
                );
                let m2 = m.clone();
                let send = x.act(
                    "Send",
                    "the message",
                    move || {
                        let said = staff::need(&written(&m), "The message")?;
                        Ok(call(
                            "POST",
                            format!("/v1/admin/events/{id}/message"),
                            json!({ "text": said, "to": to.borrow().clone() }),
                            "",
                        )
                        .ask("Send this message?", said))
                    },
                    move |v| {
                        m2.buffer().set_text("");
                        tell(&format!("✓ Sent to {}.", int(&v, "recipients")));
                    },
                );
                send.set_valign(gtk::Align::End);
                b.append(&mb);
                b.append(&wrapped(&[&who, &send]));
                b.upcast()
            },
        )
    }

    fn trader(self: &Rc<Self>, t: &Value, again: &Reload) -> W {
        let (x, t, g, name) = (self.clone(), t.clone(), again.clone(), json_text(t, "name"));
        fold(&name.clone(), move || {
            let path = format!("/v1/admin/traders/{}", int(&t, "id"));
            let ((hb, head), (bb, bio), (sb, best), (nb, notes)) = (field("Headline", &json_text(&t, "headline"), "", 36), writing("Biography", &json_text(&t, "bio"), 100), field("Specialities", &words(&t, "specialities").join(", "), "Commas between", 36), writing("Learning notes", &json_text(&t, "learning_notes"), 100));
            let steps = Several::new(
                "Learning step",
                30,
                &[
                    Blank::Choice("Kind", &[("note", "Note"), ("course", "Course"), ("lesson", "Lesson"), ("link", "Link")]),
                    Blank::Line("Title", "", 22),
                    Blank::Line("Link", "https://", 28),
                    Blank::Line("Course ID", "None", 14),
                    Blank::Long("Note"),
                ],
                list(&t, "path").into_iter().map(|s| (["kind", "title", "url", "course_id", "note"].map(|k| json_text(s, k)).to_vec(), None)).collect(),
            );
            let (p, s) = (path.clone(), steps.clone());
            let save = x.change("Save profile", &name, &g, move || {
                let best: Vec<String> = best.text().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                Ok(call("PATCH", p.clone(), json!({ "headline": head.text().trim(), "bio": written(&bio), "specialities": best, "learning_notes": written(&notes), "path": s.read(staff::step)? }), "Profile saved."))
            });
            stack(10, &[&x.face(&t, &path, &g), &hb, &bb, &sb, &nb, &steps.all, &wrapped(&[&save])]).upcast()
        })
        .upcast()
    }

    // ---- pictures and reports ----------------------------------------------------

    /// Sends a picture after asking. Its type and size are looked at first.
    fn picture_button(
        self: &Rc<Self>,
        label: &'static str,
        who: String,
        note: String,
        path: String,
        most: usize,
        done: &'static str,
        again: &Reload,
    ) -> gtk::Button {
        let (x, g) = (self.clone(), again.clone());
        let name = format!("{label}: {who}");
        named(
            button(label, move || {
                let (x, g, note, path) = (x.clone(), g.clone(), note.clone(), path.clone());
                open_file(
                    label,
                    "Pictures",
                    &["png", "jpg", "jpeg", "webp"],
                    move |file| {
                        let name = file
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string();
                        let Some(kind) = staff::picture_type(&name) else {
                            return problem("Choose a PNG, JPEG or WebP picture.");
                        };
                        // The size is looked at before a huge file is read.
                        let size = std::fs::metadata(&file).map_or(0, |m| m.len() as usize);
                        if let Err(e) = staff::picture_fits(size, most) {
                            return problem(&e);
                        }
                        let Ok(bytes) = std::fs::read(&file) else {
                            return problem("That file could not be read.");
                        };
                        ask(
                            &format!("{label}?"),
                            &format!("{name}. {note}"),
                            label,
                            false,
                            move || {
                                let (d, brand, path, bytes, g) = (
                                    app_desk(),
                                    x.brand_for(&path),
                                    path.clone(),
                                    bytes.clone(),
                                    g.clone(),
                                );
                                run(
                                    job(move || {
                                        d.0.put_picture_as(brand.as_deref(), &path, &bytes, kind)
                                            .map(|_| done.into())
                                    }),
                                    move |ok| {
                                        if ok {
                                            g();
                                        }
                                    },
                                );
                            },
                        );
                    },
                );
            }),
            &name,
        )
    }

    fn face(self: &Rc<Self>, t: &Value, path: &str, again: &Reload) -> W {
        let (name, at) = (json_text(t, "name"), json_text(t, "avatar_url"));
        let b = column(6);
        if at.is_empty() {
            b.append(&quiet("No picture yet."));
        } else if self.acting.borrow().is_empty() {
            b.append(&picture(&at, &format!("The picture of {name}"), 96));
        } else {
            b.append(&quiet("✓ Has a picture."));
        }
        let to = format!("{path}/avatar");
        let acts = wrapped(&[&self.picture_button(
            if at.is_empty() {
                "Add a picture"
            } else {
                "Change the picture"
            },
            name.clone(),
            format!("Members see it on {name}’s profile."),
            to.clone(),
            512 * 1024,
            "Picture changed.",
            again,
        )]);
        if !at.is_empty() {
            let n = name.clone();
            acts.append(&self.change("Remove the picture", &name, again, move || {
                let mut c = call("DELETE", to.clone(), Value::Null, "Picture removed.")
                    .ask(
                        "Remove the picture?",
                        format!("{n}’s profile has no picture until one is added."),
                    )
                    .danger();
                c.body = None;
                Ok(c)
            }));
        }
        b.append(&acts);
        b.upcast()
    }

    /// A report as a file for a spreadsheet. `make` gives its address and name.
    fn report(
        self: &Rc<Self>,
        label: &str,
        name: &str,
        make: impl Fn() -> Result<(String, String), String> + 'static,
    ) -> gtk::Button {
        let x = self.clone();
        named(
            button(label, move || match make() {
                Err(e) => problem(&e),
                Ok((path, file)) => {
                    let (d, brand) = (app_desk(), x.brand_for(&path));
                    // The mark at the start tells a spreadsheet the letters are UTF-8.
                    save_file(&file, move || {
                        d.0.file_as(brand.as_deref(), &path)
                            .map(|b| [b"\xEF\xBB\xBF".as_slice(), &b].concat())
                    });
                }
            }),
            name,
        )
    }

    fn usage(self: &Rc<Self>) -> W {
        let x = self.clone();
        fold("Order-flow use", move || {
            let (mb, m) = field("Month", &staff::last_month(now_ms() / 1000), "2027-03", 10);
            let save = x.report("Save as CSV", "Save order-flow use as CSV", move || {
                let m = staff::month(&m.text())?;
                Ok((
                    format!("/v1/admin/orderflow/usage?month={m}"),
                    format!("orderflow-usage-{m}.csv"),
                ))
            });
            save.set_valign(gtk::Align::End);
            stack(
                8,
                &[
                    &quiet("Who used order flow in a month, as the exchanges ask for it."),
                    &wrapped(&[&mb, &save]),
                ],
            )
            .upcast()
        })
        .upcast()
    }

    // ---- training ----------------------------------------------------------------

    fn training(self: &Rc<Self>) -> W {
        let b = column(14);
        if may("users.view") {
            let x = self.clone();
            b.append(&self.read("the training holds", "/v1/admin/training/risk-reviews", move |v, again| {
                let c = card(&[&text(&format!("{} cleared, {} held.", int(&v, "cleared_learners"), int(&v, "hold_learners")))]);
                for h in list(&v, "holds") {
                    let id = int(h, "user_id");
                    let who = or(h, "name", or(h, "email", format!("User {id}")));
                    let w = who.clone();
                    let free = x.change("Clear the hold", &who, again, move || {
                        Ok(call("POST", format!("/v1/admin/training/risk-reviews/{id}/clear"), json!({}), "Hold cleared.").ask(format!("Clear the hold on {w}?"), format!("Only once you have spoken with {w} and are sure they are safe to go on.")).danger())
                    });
                    c.append(&row(&two(&who, &words(h, "reasons").join(", ")), &[&free]));
                }
                c.upcast()
            }));
        }
        let x = self.clone();
        b.append(&heading("Your own courses"));
        b.append(&self.read(
            "the courses",
            "/v1/admin/training/courses",
            move |v, again| {
                let own: Vec<&Value> = list(&v, "tracks")
                    .into_iter()
                    .filter(|t| flag(t, "custom"))
                    .collect();
                // Saving over a course with the same ID would replace it.
                let taken: BTreeSet<String> = list(&v, "tracks")
                    .iter()
                    .map(|t| json_text(t, "id"))
                    .collect();
                let (y, g) = (x.clone(), again.clone());
                let b = stack(
                    10,
                    &[&fold("Add a course", move || {
                        y.course(None, taken.clone(), &g)
                    })],
                );
                if own.is_empty() {
                    b.append(&text(
                        "No courses of your own yet. Members see the built-in ones.",
                    ));
                }
                for c in own {
                    let (y, g, c, n) = (
                        x.clone(),
                        again.clone(),
                        c.clone(),
                        list(c, "lessons").len(),
                    );
                    b.append(&fold(
                        &format!(
                            "{}, {n} {}",
                            json_text(&c, "title"),
                            if n == 1 { "lesson" } else { "lessons" }
                        ),
                        move || y.course(Some(&c), BTreeSet::new(), &g),
                    ));
                }
                b.upcast()
            },
        ));
        b.upcast()
    }

    fn course(self: &Rc<Self>, c: Option<&Value>, taken: BTreeSet<String>, again: &Reload) -> W {
        let (new, was) = (c.is_none(), c.cloned().unwrap_or(Value::Null));
        let whole = json_text(&was, "id");
        let ((ib, id), (tb, title), (sb, summary)) = (
            field(
                "Course ID",
                whole.strip_prefix("custom:").unwrap_or(&whole),
                "london-gold",
                20,
            ),
            field("Course title", &json_text(&was, "title"), "", 30),
            field(
                "Summary",
                &json_text(&was, "subtitle"),
                "Shown in the list of courses",
                34,
            ),
        );
        id.set_sensitive(new);
        let lessons = Several::new(
            "Lesson",
            60,
            &[
                Blank::Line("Title", "", 26),
                Blank::Line("Minutes", "5", 6),
                Blank::Line("Summary", "", 28),
                Blank::Line("Video link", "https://", 28),
                Blank::Long("What it teaches"),
            ],
            list(&was, "lessons")
                .into_iter()
                .map(|l| {
                    (
                        vec![
                            json_text(l, "title"),
                            int(l, "minutes").to_string(),
                            json_text(l, "summary"),
                            json_text(l, "video_url"),
                            json_text(l, "body_md"),
                        ],
                        Some(l.clone()),
                    )
                })
                .collect(),
        );
        // The hub does not say whether a course is published, so a change always asks.
        let shown = Rc::new(RefCell::new(String::new()));
        let s = shown.clone();
        let see = pick(
            "Members",
            &[
                ("", "Choose"),
                ("yes", "Can see it"),
                ("no", "Cannot see it yet"),
            ],
            "",
            move |v| {
                s.replace(v.into());
            },
        );
        let (name, order, l) = (
            if new {
                "a new course".into()
            } else {
                json_text(&was, "title")
            },
            num_opt(&was, "number").map(|n| n as i64),
            lessons.clone(),
        );
        let save = self.change("Save course", &name, again, move || {
            let shown = match shown.borrow().as_str() {
                "" => return Err("Choose whether members can see it.".into()),
                v => v == "yes",
            };
            let key = staff::course_id(&id.text())?;
            if taken.contains(&format!("custom:{key}")) {
                return Err(
                    "There is already a course with that ID. Open it below to change it.".into(),
                );
            }
            let body = staff::course(
                &key,
                &title.text(),
                &summary.text(),
                shown,
                order,
                l.read(|i, v, was| staff::lesson(&key, i, v, was))?,
            )?;
            Ok(
                call("PUT", "/v1/admin/training/courses", body, "Course saved.").ask(
                    format!("Save {}?", title.text().trim()),
                    if shown {
                        "Every learner of the brand can see it at once."
                    } else {
                        "Learners cannot see it until you change that."
                    },
                ),
            )
        });
        let acts = wrapped(&[&save]);
        if !new {
            let n = name.clone();
            acts.append(&self.change("Delete course", &name, again, move || {
                Ok(call(
                    "DELETE",
                    format!("/v1/admin/training/courses/{}", seg(&whole)),
                    json!({}),
                    "Course deleted.",
                )
                .ask(
                    format!("Delete {n}?"),
                    "It is removed for every learner, with its lessons.",
                )
                .danger())
            }));
        }
        stack(
            10,
            &[
                &wrapped(&[&ib, &tb, &sb]),
                &lessons.all,
                &wrapped(&[&see]),
                &acts,
            ],
        )
        .upcast()
    }

    // ---- the brand ---------------------------------------------------------------

    fn branding(self: &Rc<Self>) -> W {
        let (get, x, acting) = (self.asker(), self.clone(), self.acting.borrow().clone());
        let read = {
            let acting = acting.clone();
            move || {
                let me = get("/v1/me/capabilities")?;
                let t = if acting.is_empty() {
                    me["tenant"].clone()
                } else {
                    let all = get("/v1/platform/tenants")?;
                    list(&all, "tenants")
                        .iter()
                        .map(|r| r["tenant"].clone())
                        .find(|t| json_text(t, "id") == acting)
                        .ok_or("That brand is not there any more.")?
                };
                Ok((flag(&me, "owner"), t))
            }
        };
        loaded(
            "the brand",
            read,
            move |(owner, t): (bool, Value), again| {
                let ((nb, name), (ab, accent)) = (
                    field("Brand name", &json_text(&t, "name"), "", 26),
                    field("Accent colour", &json_text(&t, "accent"), "#d9a441", 10),
                );
                let open = Rc::new(RefCell::new(json_text(&t, "registration")));
                let o = open.clone();
                let who = pick(
                    "New members",
                    &[
                        ("open", "Anyone can sign up"),
                        ("closed", "Only staff add them"),
                    ],
                    &json_text(&t, "registration"),
                    move |v| {
                        o.replace(v.into());
                    },
                );
                let c = card(&[&wrapped(&[&nb, &ab, &who])]);
                let on: Vec<String> = staff::SWITCHES
                    .iter()
                    .filter(|k| flag(&t["switches"], k))
                    .map(|k| k.to_string())
                    .collect();
                let chosen = owner.then(|| {
                    let all: Vec<(String, String)> = staff::SWITCHES
                        .iter()
                        .map(|k| (k.to_string(), capital(&k.replace('_', " "))))
                        .collect();
                    let now = Rc::new(RefCell::new(on.clone()));
                    let n = now.clone();
                    c.append(&ticks("What members can use", &all, &on, move |v| {
                        n.replace(v);
                    }));
                    now
                });
                let brand = json_text(&t, "name");
                c.append(&strong("Logo"));
                let logo = json_text(&t, "logo_url");
                if !logo.is_empty() {
                    c.append(&picture(&logo, &format!("The logo of {brand}"), 120));
                }
                c.append(&quiet("PNG, JPEG or WebP, up to 256 KB."));
                c.append(&wrapped(&[&x.picture_button(
                    "Change the logo",
                    brand.clone(),
                    format!("Every member of {brand} sees it."),
                    "/v1/admin/branding/logo".into(),
                    256 * 1024,
                    "Logo changed.",
                    again,
                )]));
                let (g, own) = (again.clone(), acting.is_empty());
                let save = x.act(
                    "Save branding",
                    "",
                    move || {
                        let body = staff::branding(
                            &name.text(),
                            &accent.text(),
                            &open.borrow(),
                            chosen.as_ref().map(|c| c.borrow().clone()).as_deref(),
                        )?;
                        Ok(
                            call("PATCH", "/v1/admin/branding", body, "Brand saved.").ask(
                                "Save branding?",
                                format!("Every member of {} sees this.", name.text().trim()),
                            ),
                        )
                    },
                    move |_| {
                        if own {
                            let d = app_desk();
                            std::thread::spawn(move || d.0.read_member());
                        }
                        g();
                    },
                );
                save.add_css_class("suggested-action");
                c.append(&wrapped(&[&save]));
                c.upcast()
            },
        )
    }

    fn telegram(self: &Rc<Self>) -> W {
        let x = self.clone();
        self.read("the bot’s settings", "/v1/admin/telegram", move |v, again| {
            let (bot, version) = (json_text(&v, "username"), json_text(&v, "version"));
            let action = Rc::new(RefCell::new("preserve".to_string()));
            let token = gtk::PasswordEntry::builder().show_peek_icon(true).width_chars(36).build();
            token.update_property(&[gtk::accessible::Property::Label("Bot token")]);
            let token_box = stack(4, &[&quiet("Bot token"), &token]);
            let groups = Several::new(
                "Group",
                100,
                &[Blank::Line("Chat ID", "-1001234567890", 18), Blank::Line("Title", "", 20), Blank::Line("Invite link", "https://t.me/…", 30)],
                list(&v, "groups").into_iter().map(|g| (["chat_id", "title", "invite_link"].map(|k| json_text(g, k)).to_vec(), None)).collect(),
            );
            let clears = strong("▲ This removes the bot’s token and every group.");
            token_box.set_visible(false);
            clears.set_visible(false);
            let (a, t, tb, gb, cl) = (action.clone(), token.clone(), token_box.clone(), groups.all.clone(), clears.clone());
            let which = pick("The bot’s token", &[("preserve", "Keep it as it is"), ("change", if bot.is_empty() { "Set it" } else { "Replace it" }), ("clear", "Remove the bot")], "preserve", move |v| {
                a.replace(v.into());
                t.set_text("");
                tb.set_visible(v == "change");
                gb.set_visible(v != "clear");
                cl.set_visible(v == "clear");
            });
            // Once sent, the settings may have changed whatever the answer says.
            let unsure = Rc::new(Cell::new(false));
            let (x2, g, gs) = (x.clone(), again.clone(), groups.clone());
            let save = button("Save bot", move || {
                if unsure.get() {
                    return problem("Read the settings again first, then check them before you save.");
                }
                let action = action.borrow().clone();
                let body = if action == "clear" { staff::bot(&action, "", vec![]) } else { gs.read(staff::group).and_then(|all| staff::bot(&action, &token.text(), all)) };
                let body = match body {
                    Ok(b) => b,
                    Err(e) => return problem(&e),
                };
                let all: Vec<String> = list(&body, "groups").iter().map(|g| format!("{} ({}), {}", or(g, "title", "no title"), json_text(g, "chat_id"), or(g, "invite_link", "no invite link"))).collect();
                let first = match action.as_str() {
                    "clear" => "The bot is removed.",
                    "change" => "The token is replaced.",
                    _ => "The token stays as it is.",
                };
                let said = format!("{first} {}", if all.is_empty() { "No groups.".into() } else { format!("Groups: {}.", all.join("; ")) });
                let (x, g, unsure, token, version) = (x2.clone(), g.clone(), unsure.clone(), token.clone(), version.clone());
                ask("Save the bot?", &said, "Save bot", action == "clear", move || {
                    unsure.set(true);
                    token.set_text("");
                    let path = format!("/v1/admin/telegram?expected_version={}", seg(&version));
                    let (d, brand, body, was, g) = (app_desk(), x.brand_for(&path), body.clone(), version.clone(), g.clone());
                    work(move || d.0.ask_hub_as(brand.as_deref(), "PUT", &path, Some(&body)), move |r| match r {
                        Err(e) => problem(&e),
                        Ok(v) if !staff::newer(&was, &json_text(&v, "version")) => problem("The change could not be confirmed. Read the settings again and check them."),
                        Ok(_) => {
                            tell("✓ Bot saved.");
                            g();
                        }
                    });
                });
            });
            save.add_css_class("suggested-action");
            let g = again.clone();
            card(&[&strong(&if bot.is_empty() { "No bot is set up yet.".into() } else { format!("✓ The bot is @{bot}.") }), &wrapped(&[&which]), &token_box, &clears, &groups.all, &wrapped(&[&save, &button("Read the settings again", move || g())])]).upcast()
        })
    }

    fn audit(self: &Rc<Self>, path: &'static str, all: bool) -> W {
        let before = Rc::new(Cell::new(0));
        let x = self.clone();
        redrawn(move |a| {
            let (b, a, now) = (before.clone(), a.clone(), before.get());
            x.read(
                "the log",
                format!(
                    "{path}?limit=100{}",
                    if now > 0 {
                        format!("&before={now}")
                    } else {
                        String::new()
                    }
                ),
                move |v, _| {
                    let rows = list(&v, "audit");
                    let to = |label: &str, at: i64, on: bool| {
                        let (b, a) = (b.clone(), a.clone());
                        usable(
                            button(label, move || {
                                b.set(at);
                                a.draw();
                            }),
                            on,
                        )
                    };
                    let c = card(&[&wrapped(&[
                        &to("Newest", 0, now > 0),
                        &to(
                            "Older",
                            rows.last().map_or(0, |r| int(r, "id")),
                            rows.len() == 100,
                        ),
                    ])]);
                    if rows.is_empty() {
                        c.append(&text("Nothing here yet."));
                    }
                    for r in rows {
                        let who =
                            num_opt(r, "actor").map_or("System".into(), |n| format!("User {n:.0}"));
                        let brand = if all {
                            format!(", {}", json_text(r, "tenant_id"))
                        } else {
                            String::new()
                        };
                        c.append(&two(
                            format!("{} {}", json_text(r, "action"), json_text(r, "target")).trim(),
                            &format!("{}. {who}{brand}", ms(int(r, "at_ms"))),
                        ));
                    }
                    c.upcast()
                },
            )
        })
        .upcast()
    }

    // ---- the platform ------------------------------------------------------------

    fn brands(self: &Rc<Self>) -> W {
        let x = self.clone();
        self.read("the brands", "/v1/platform/tenants", move |v, again| {
            let (y, g) = (x.clone(), again.clone());
            let add = fold("Create a brand", move || {
                let ((ib, id), (nb, n), (ab, a)) = (field("Brand ID", "", "", 18), field("Brand name", "", "", 24), field("Accent colour", "#d9a441", "", 10));
                let save = y.change("Create brand", "", &g, move || Ok(call("POST", "/v1/platform/tenants", json!({ "id": staff::need(&id.text(), "Brand ID")?, "name": staff::need(&n.text(), "Brand name")?, "accent": a.text().trim() }), "Brand created.")));
                stack(10, &[&wrapped(&[&ib, &nb, &ab]), &wrapped(&[&save])]).upcast()
            });
            stack(12, &[&add, &rows_or(&v, "tenants", "No brands yet.", |r| x.brand(r, again))]).upcast()
        })
    }

    fn brand(self: &Rc<Self>, r: &Value, again: &Reload) -> W {
        let t = &r["tenant"];
        let (id, name, on) = (
            json_text(t, "id"),
            json_text(t, "name"),
            json_text(t, "status") == "active",
        );
        let channels: Vec<String> = list(r, "channels")
            .iter()
            .map(|c| json_text(c, "name"))
            .collect();
        let about = two(
            &format!("{name}, {id}"),
            &format!(
                "{}. Channels: {}.",
                if on { "✓ Active" } else { "Suspended" },
                if channels.is_empty() {
                    "none".into()
                } else {
                    channels.join(", ")
                }
            ),
        );
        let path = format!("/v1/platform/tenants/{}", seg(&id));
        let c = if flag(t, "platform") {
            card(&[&about])
        } else {
            let (p, n) = (path.clone(), name.clone());
            card(&[&row(
                &about,
                &[&self.change(
                    if on {
                        "Suspend brand"
                    } else {
                        "Activate brand"
                    },
                    &name,
                    again,
                    move || {
                        let c = call(
                            "PATCH",
                            p.clone(),
                            json!({ "status": if on { "suspended" } else { "active" } }),
                            "Brand changed.",
                        )
                        .ask(
                            format!("{} {n}?", if on { "Suspend" } else { "Activate" }),
                            if on {
                                "None of its members can sign in or get signals."
                            } else {
                                "Its members can sign in and get signals again."
                            },
                        );
                        Ok(if on { c.danger() } else { c })
                    },
                )],
            )])
        };
        let (x, p, n) = (self.clone(), path.clone(), name.clone());
        c.append(&fold("Appoint an owner", move || {
            let ((nb, e1), (eb, e2)) = (field("Owner’s name", "", "", 22), field("Owner’s email", "", "", 26));
            let (made, p) = (column(0), p.clone());
            let place = made.clone();
            let save = x.act("Create owner", &n, move || Ok(call("POST", format!("{p}/users"), json!({ "name": staff::need(&e1.text(), "Name")?, "email": staff::need(&e2.text(), "Email")?, "role": "owner" }), "Owner created.")), move |v| once(&place, &v));
            stack(10, &[&wrapped(&[&nb, &eb]), &wrapped(&[&save]), &made]).upcast()
        }));
        let x = self.clone();
        c.append(&fold("Web addresses", move || {
            x.addresses(&format!("{path}/domains"), &name)
        }));
        c.upcast()
    }

    fn addresses(self: &Rc<Self>, path: &str, brand: &str) -> W {
        let (x, p, brand) = (self.clone(), path.to_string(), brand.to_string());
        self.read("the web addresses", path, move |v, again| {
            let b = column(10);
            let (target, set) = (json_text(&v, "cname_target"), words(&v, "config_domains"));
            if !target.is_empty() {
                b.append(&text(&format!("At the address’s own provider, add a CNAME record that points to {target}. Then add the address here and check it.")));
            }
            if !set.is_empty() {
                b.append(&quiet(&format!("Set on the server: {}.", set.join(", "))));
            }
            let all = list(&v, "domains");
            if all.is_empty() {
                b.append(&quiet("No addresses added yet."));
            }
            for d in all {
                let (at, seen) = (json_text(d, "host"), int(d, "verified_ms"));
                let one = format!("{p}/{}", seg(&at));
                let (o, g, a) = (format!("{one}/verify"), again.clone(), at.clone());
                let check = x.act("Check", &at, move || Ok(call("POST", o.clone(), json!({}), "")), move |r| {
                    if flag(&r, "ok") {
                        tell(&format!("✓ {a} points here."));
                    } else {
                        problem(&or(&r, "error", format!("{a} does not point here yet.")));
                    }
                    g();
                });
                let (a, n) = (at.clone(), brand.clone());
                let gone = x.change("Remove", &at, again, move || Ok(call("DELETE", one.clone(), json!({}), format!("{a} removed.")).ask(format!("Remove {a}?"), format!("{n} no longer opens there.")).danger()));
                b.append(&row(&two(&at, &if seen > 0 { format!("✓ Checked {}", ms(seen)) } else { "▲ Not pointing here yet".into() }), &[&check, &gone]));
            }
            let (hb, h) = field("Web address", "", "app.brand.com", 26);
            let p = p.clone();
            let add = x.change("Add address", &brand, again, move || {
                let to = staff::host(&h.text())?;
                Ok(call("POST", p.clone(), json!({ "host": to }), format!("{to} added. Check it once its record is in place.")))
            });
            add.set_valign(gtk::Align::End);
            b.append(&wrapped(&[&hb, &add]));
            b.upcast()
        })
    }

    fn partners(self: &Rc<Self>) -> W {
        let (get, x) = (self.asker(), self.clone());
        loaded(
            "the applications",
            move || {
                Ok((
                    get("/v1/platform/partners")?,
                    get("/v1/platform/affiliates")?,
                ))
            },
            move |(apps, v): (Value, Value), again| {
                let (payments, partners) = (list(&v, "payments"), list(&v, "partners"));
                stack(
                    12,
                    &[
                        &heading("White-label brands"),
                        &rows_or(
                            &apps,
                            "applications",
                            "No one has applied yet. You are emailed about each application.",
                            |a| {
                                x.application(
                                    a,
                                    payments
                                        .iter()
                                        .filter(|p| int(p, "application") == int(a, "id"))
                                        .map(|p| (*p).clone())
                                        .collect(),
                                    again,
                                )
                            },
                        ),
                        &heading("Partners"),
                        &rows_or(
                            &v,
                            "partners",
                            "No one has asked to be a partner yet.",
                            |p| x.partner(p, &partners, again),
                        ),
                    ],
                )
                .upcast()
            },
        )
    }

    fn application(self: &Rc<Self>, a: &Value, payments: Vec<Value>, again: &Reload) -> W {
        let (brand, email, status) = (
            json_text(a, "brand"),
            json_text(a, "email"),
            json_text(a, "status"),
        );
        let path = format!("/v1/platform/partners/{}", int(a, "id"));
        let at = Some(int(a, "decided_ms"))
            .filter(|d| *d > 0)
            .unwrap_or_else(|| int(a, "created_ms"));
        let code = json_text(a, "introduced_by");
        let who: Vec<String> = [
            json_text(a, "contact"),
            email.clone(),
            json_text(a, "website"),
            if code.is_empty() {
                code
            } else {
                format!("partner code {code}")
            },
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
        let c = card(&[
            &two(&brand, &format!("{}, {}", staff::standing(&status), ms(at))),
            &text(&staff::terms(a)),
            &quiet(&who.join(", ")),
        ]);
        let said = json_text(a, "message");
        if !said.is_empty() {
            c.append(&text(&said));
        }
        if status == "waiting" {
            let (ib, id) = field(
                "Brand ID",
                &staff::brand_id(&brand),
                "Small letters and numbers",
                22,
            );
            let (p, b, e) = (path.clone(), brand.clone(), email.clone());
            let yes = self.change("Approve", &brand, again, move || {
                let key = staff::need(&id.text(), "Brand ID")?;
                Ok(call("POST", format!("{p}/approve"), json!({ "tenant": key }), format!("{b} approved.")).ask(format!("Approve {b}?"), format!("This creates the brand {b} ({key}) and an owner’s sign-in for {e}, who is emailed at once. The ID cannot be changed later.")))
            });
            let (p, b, e) = (path.clone(), brand.clone(), email.clone());
            let no = self.change("Turn down", &brand, again, move || {
                Ok(call(
                    "POST",
                    format!("{p}/reject"),
                    json!({}),
                    format!("{b} turned down."),
                )
                .ask(
                    format!("Turn down {b}?"),
                    format!("{e} is emailed at once."),
                )
                .danger())
            });
            c.append(&wrapped(&[&ib]));
            c.append(&wrapped(&[&yes, &no]));
        }
        if status == "approved" {
            let (hb, h) = field("Web address", &json_text(a, "address"), "app.brand.com", 26);
            c.append(&quiet(&format!("Brand ID: {}. Collect payment yourself: it is only recorded here. The apps in the plan are built by the platform.", json_text(a, "tenant_id"))));
            let (p, b) = (path.clone(), brand.clone());
            let save = self.change("Save web address", &brand, again, move || {
                let to = if h.text().trim().is_empty() { None } else { Some(staff::host(&h.text())?) };
                let c = call("PUT", format!("{p}/address"), json!({ "address": to }), "Web address saved.");
                Ok(match to {
                    None => c.ask(format!("Take the web address away from {b}?"), "It no longer opens there.").danger(),
                    Some(to) => c.ask(format!("Open {b} at {to}?"), format!("Its record and the server’s route must be in place first. {email} is emailed.")),
                })
            });
            save.set_valign(gtk::Align::End);
            c.append(&wrapped(&[&hb, &save]));
            let (x, g) = (self.clone(), again.clone());
            c.append(&fold(
                &format!("Payments ({})", payments.len()),
                move || x.payments(&brand, &path, &payments, &g),
            ));
        }
        c.upcast()
    }

    fn payments(self: &Rc<Self>, brand: &str, path: &str, payments: &[Value], again: &Reload) -> W {
        let b = column(10);
        if payments.is_empty() {
            b.append(&quiet("None recorded."));
        }
        for p in payments {
            let (id, what, much, back) = (
                int(p, "id"),
                json_text(p, "reference"),
                staff::pounds(num(p, "amount")),
                int(p, "refunded_ms") > 0,
            );
            let about = two(
                &format!("{much}, {what}"),
                &format!(
                    "{}{}",
                    ms(int(p, "paid_ms")),
                    if back { ", given back" } else { "" }
                ),
            );
            if back {
                b.append(&about);
            } else {
                let w = what.clone();
                b.append(&row(
                    &about,
                    &[&self.change("Given back", &what, again, move || {
                        Ok(call(
                            "POST",
                            format!("/v1/platform/payments/{id}/refund"),
                            json!({}),
                            "Recorded as given back.",
                        )
                        .ask(
                            format!("Was {w} given back?"),
                            format!("{much}. Any commission on it is taken back too."),
                        )
                        .danger())
                    })],
                ));
            }
        }
        let ((rb, r), (ab, a), (db, d)) = (
            field("Invoice or bank reference", "", "", 22),
            field("Amount without tax, in pounds", "", "250.00", 12),
            field(
                "Date paid",
                &staff::time(now_ms() / 1000)[..10],
                "2027-03-31",
                12,
            ),
        );
        let (p, n) = (format!("{path}/payments"), brand.to_string());
        let save = self.change("Record payment", brand, again, move || {
            let (r, pence) = (
                staff::need(&r.text(), "The reference")?,
                staff::pence(&a.text())?,
            );
            Ok(call(
                "POST",
                p.clone(),
                json!({ "reference": r, "amount": pence, "paid_ms": staff::day_ms(&d.text())? }),
                "Payment recorded.",
            )
            .ask(
                format!("Has {n} paid {}?", staff::pounds(pence as f64)),
                "This only records it. Commission is worked out from it.",
            ))
        });
        b.append(&wrapped(&[&rb, &ab, &db]));
        b.append(&wrapped(&[&save]));
        b.upcast()
    }

    fn partner(self: &Rc<Self>, p: &Value, all: &[&Value], again: &Reload) -> W {
        let (status, code, owed) = (json_text(p, "status"), json_text(p, "code"), int(p, "owed"));
        let (name, path) = (
            or(p, "name", format!("Partner {code}")),
            format!("/v1/platform/affiliates/{}", int(p, "id")),
        );
        let by = num_opt(p, "upline")
            .and_then(|u| all.iter().find(|x| int(x, "id") == u as i64))
            .map(|b| format!("introduced by partner {}", json_text(b, "code")))
            .unwrap_or_default();
        let who: Vec<String> = [json_text(p, "email"), json_text(p, "website"), by]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        let c = card(&[
            &two(&name, &format!("{}, code {code}", staff::standing(&status))),
            &quiet(&who.join(", ")),
        ]);
        let decide =
            |label: &'static str, to: &'static str, note: String, done: String, danger: bool| {
                let (path, n) = (path.clone(), name.clone());
                self.change(label, &name, again, move || {
                    let c = call(
                        "POST",
                        format!("{path}/decide"),
                        json!({ "status": to }),
                        done.clone(),
                    )
                    .ask(format!("{label}: {n}?"), note.clone());
                    Ok(if danger { c.danger() } else { c })
                })
            };
        let acts = wrapped(&[]);
        if status == "waiting" {
            acts.append(&decide(
                "Approve",
                "approved",
                format!("{name} may sell for commission, and is emailed their code."),
                format!("{name} approved."),
                false,
            ));
            acts.append(&decide(
                "Turn down",
                "rejected",
                format!("{name} is emailed at once."),
                format!("{name} turned down."),
                true,
            ));
        } else {
            c.append(&text(&format!(
                "Earned {}, {} owed.",
                staff::pounds(num(p, "earned")),
                staff::pounds(owed as f64)
            )));
        }
        if owed > 0 {
            let (path, n) = (path.clone(), name.clone());
            acts.append(&self.change("Mark as paid", &name, again, move || {
                Ok(call(
                    "POST",
                    format!("{path}/paid"),
                    json!({ "amount": owed }),
                    "Recorded as paid.",
                )
                .ask(
                    format!("Have you paid {n} {}?", staff::pounds(owed as f64)),
                    "This only records it.",
                ))
            }));
        } else if status == "approved" {
            acts.append(&decide(
                "Close",
                "closed",
                format!("{name}’s partner account is closed and their details removed."),
                format!("{name}’s account closed."),
                true,
            ));
        }
        if acts.first_child().is_some() {
            c.append(&acts);
        }
        c.upcast()
    }
}

// ---- the powers of a role --------------------------------------------------------

fn powers(can: &[String], has: &[String]) -> (gtk::Box, impl Fn() -> Vec<String> + 'static) {
    let row = wrapped(&[]);
    let all: Vec<(String, gtk::CheckButton)> = can
        .iter()
        .map(|c| (c.clone(), tick(&staff::power(c), has.contains(c))))
        .collect();
    all.iter().for_each(|(_, t)| row.append(t));
    (row, move || {
        all.iter()
            .filter(|(_, t)| t.is_active())
            .map(|(c, _)| c.clone())
            .collect()
    })
}

// ---- a form, and a list the form adds to -----------------------------------------

type Get = Box<dyn Fn() -> String>;

/// Boxes with a name each, one under another or side by side.
struct Form {
    all: gtk::Box,
    side: Option<gtk::Box>,
    values: Vec<(&'static str, Get)>,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            all: column(10),
            side: None,
            values: vec![],
        }
    }
}

impl Form {
    /// What comes next goes side by side.
    fn row(&mut self) {
        let r = wrapped(&[]);
        self.all.append(&r);
        self.side = Some(r);
    }

    fn put(&mut self, w: &gtk::Box) {
        match &self.side {
            Some(r) => r.append(w),
            None => self.all.append(w),
        }
    }

    fn line(
        &mut self,
        key: &'static str,
        label: &str,
        value: &str,
        hint: &str,
        wide: i32,
    ) -> &mut Self {
        let (b, e) = field(label, value, hint, wide);
        self.put(&b);
        self.values
            .push((key, Box::new(move || e.text().to_string())));
        self
    }

    fn long(&mut self, key: &'static str, label: &str, value: &str) -> &mut Self {
        let (b, v) = writing(label, value, 90);
        self.side = None;
        self.put(&b);
        self.values.push((key, Box::new(move || written(&v))));
        self
    }

    fn choice(
        &mut self,
        key: &'static str,
        label: &str,
        all: &[(&str, &str)],
        now: &str,
    ) -> &mut Self {
        let chosen = Rc::new(RefCell::new(now.to_string()));
        let c = chosen.clone();
        let b = pick(label, all, now, move |v| {
            c.replace(v.into());
        });
        self.put(&b);
        self.values
            .push((key, Box::new(move || chosen.borrow().clone())));
        self
    }

    fn status(&mut self, now: &str) {
        self.row();
        self.choice(
            "status",
            "Status",
            &[("scheduled", "Going ahead"), ("cancelled", "Cancelled")],
            now,
        );
    }
}

enum Blank {
    Line(&'static str, &'static str, i32),
    Long(&'static str),
    Choice(&'static str, &'static [(&'static str, &'static str)]),
}

struct Part {
    row: gtk::Box,
    title: gtk::Label,
    values: Vec<Get>,
    was: Option<Value>,
    buttons: [gtk::Button; 3],
}

/// Several of the same small form, in an order: steps, lessons or groups.
struct Several {
    all: gtk::Box,
    rows: gtk::Box,
    parts: RefCell<Vec<Part>>,
    what: &'static str,
    most: usize,
    add: gtk::Button,
}

impl Several {
    fn new(
        what: &'static str,
        most: usize,
        blanks: &'static [Blank],
        now: Vec<(Vec<String>, Option<Value>)>,
    ) -> Rc<Self> {
        let add = gtk::Button::with_label(&format!("Add a {}", what.to_lowercase()));
        let rows = column(14);
        let s = Rc::new(Self {
            all: stack(10, &[&rows, &wrapped(&[&add])]),
            rows,
            parts: RefCell::default(),
            what,
            most,
            add,
        });
        now.into_iter().for_each(|(v, was)| s.push(blanks, v, was));
        s.number();
        let w = Rc::downgrade(&s);
        s.add.connect_clicked(move |_| {
            if let Some(s) = w.upgrade() {
                s.push(blanks, vec![], None);
                s.number();
            }
        });
        // What moves the parts lives as long as what shows them.
        let held = RefCell::new(Some(s.clone()));
        s.all.connect_destroy(move |_| {
            held.take();
        });
        s
    }

    fn read(
        &self,
        make: impl Fn(usize, &[String], Option<&Value>) -> Result<Value, String>,
    ) -> Result<Vec<Value>, String> {
        self.parts
            .borrow()
            .iter()
            .enumerate()
            .map(|(i, p)| {
                make(
                    i + 1,
                    &p.values.iter().map(|v| v()).collect::<Vec<_>>(),
                    p.was.as_ref(),
                )
            })
            .collect()
    }

    fn push(self: &Rc<Self>, blanks: &[Blank], values: Vec<String>, was: Option<Value>) {
        let mut f = Form::default();
        let title = strong("");
        f.all.append(&title);
        f.row();
        for (i, b) in blanks.iter().enumerate() {
            let v = values.get(i).map_or("", String::as_str);
            match b {
                Blank::Line(label, hint, wide) => f.line("", label, v, hint, *wide),
                Blank::Long(label) => f.long("", label, v),
                Blank::Choice(label, all) => f.choice(
                    "",
                    label,
                    all,
                    if all.iter().any(|(k, _)| *k == v) {
                        v
                    } else {
                        all[0].0
                    },
                ),
            };
        }
        let act = |label: &str, by: isize| {
            let (w, row) = (Rc::downgrade(self), f.all.downgrade());
            button(label, move || {
                if let (Some(s), Some(row)) = (w.upgrade(), row.upgrade()) {
                    s.shift(&row, by);
                }
            })
        };
        let buttons = [act("↑ Earlier", -1), act("↓ Later", 1), act("Remove", 0)];
        f.all
            .append(&wrapped(&[&buttons[0], &buttons[1], &buttons[2]]));
        self.rows.append(&f.all);
        self.parts.borrow_mut().push(Part {
            row: f.all,
            title,
            values: f.values.into_iter().map(|(_, v)| v).collect(),
            was,
            buttons,
        });
    }

    /// Moves a part, or takes it out for 0.
    fn shift(&self, row: &gtk::Box, by: isize) {
        let mut parts = self.parts.borrow_mut();
        let Some(from) = parts.iter().position(|p| p.row == *row) else {
            return;
        };
        if by == 0 {
            parts.remove(from);
            self.rows.remove(row);
        } else {
            let to = from as isize + by;
            if to < 0 || to as usize >= parts.len() {
                return;
            }
            let p = parts.remove(from);
            parts.insert(to as usize, p);
            let before = (to > 0).then(|| parts[to as usize - 1].row.clone());
            self.rows.reorder_child_after(row, before.as_ref());
        }
        drop(parts);
        self.number();
    }

    fn number(&self) {
        let parts = self.parts.borrow();
        for (i, p) in parts.iter().enumerate() {
            let name = format!("{} {}", self.what, i + 1);
            p.title.set_text(&name);
            p.buttons[0].set_sensitive(i > 0);
            p.buttons[1].set_sensitive(i + 1 < parts.len());
            for (b, said) in p.buttons.iter().zip([
                format!("Move {name} earlier"),
                format!("Move {name} later"),
                format!("Remove {name}"),
            ]) {
                b.update_property(&[gtk::accessible::Property::Label(&said)]);
            }
        }
        self.add.set_sensitive(parts.len() < self.most);
    }
}
