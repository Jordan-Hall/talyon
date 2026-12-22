//! The Linux window: a chart, the account in use, and signing in to an MT5
//! account. Everything it knows comes from `talyon_desktop_ffi::accounts`, which
//! may wait on the network, so every request runs on a background thread.

use crate::LinuxWorkspaceController;
use adw::prelude::*;
use gtk4::{gio, glib};
use libadwaita as adw;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use talyon_desktop_ffi::accounts;

const TIMEFRAMES: [&str; 6] = ["M1", "M5", "M15", "H1", "H4", "D1"];

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

async fn ask(request: Value) -> Value {
    gio::spawn_blocking(move || accounts::call(&request))
        .await
        .unwrap_or_else(|_| json!({"ok": false, "error": "Something went wrong. Try again."}))
}

fn label(words: &str, class: Option<&str>) -> gtk4::Label {
    let l = gtk4::Label::builder()
        .label(words)
        .wrap(true)
        .xalign(0.0)
        .build();
    if let Some(class) = class {
        l.add_css_class(class);
    }
    l
}

fn button(words: &str, class: Option<&str>) -> gtk4::Button {
    let b = gtk4::Button::with_label(words);
    b.set_valign(gtk4::Align::Center);
    if let Some(class) = class {
        b.add_css_class(class);
    }
    b
}

/// A row of words. The words are a broker's or a member's: never markup.
fn row(title: &str, detail: &str) -> adw::ActionRow {
    let r = adw::ActionRow::new();
    r.set_use_markup(false);
    r.set_title(title);
    r.set_subtitle(detail);
    r
}

fn field(title: &str, value: &str) -> adw::EntryRow {
    let e = adw::EntryRow::builder().title(title).build();
    e.set_text(value);
    e
}

fn secret(title: &str) -> adw::PasswordEntryRow {
    adw::PasswordEntryRow::builder().title(title).build()
}

fn clear(b: &gtk4::Box) {
    while let Some(child) = b.first_child() {
        b.remove(&child);
    }
}

// ---- the accounts window ----------------------------------------------------

#[derive(Clone)]
enum Page {
    Home,
    Find,
    /// The login form: for a server just picked, or an account already known.
    Login {
        id: String,
        login: i64,
        server: String,
        broker: String,
    },
}

pub struct AccountsWindow {
    window: adw::Window,
    body: gtk4::Box,
    message: gtk4::Label,
    spinner: gtk4::Spinner,
    state: RefCell<Value>,
    page: RefCell<Page>,
    changed: Box<dyn Fn()>,
}

impl AccountsWindow {
    pub fn open(parent: &impl IsA<gtk4::Window>, changed: impl Fn() + 'static) {
        let body = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
        let message = label("", Some("error"));
        message.set_visible(false);
        let spinner = gtk4::Spinner::new();
        let inside = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        for set in [
            gtk4::Box::set_margin_top,
            gtk4::Box::set_margin_bottom,
            gtk4::Box::set_margin_start,
            gtk4::Box::set_margin_end,
        ] {
            set(&inside, 18);
        }
        inside.append(&message);
        inside.append(&body);
        let scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vexpand(true)
            .child(&inside)
            .build();
        let header = adw::HeaderBar::new();
        header.pack_end(&spinner);
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.append(&header);
        root.append(&scroll);
        let window = adw::Window::builder()
            .title("MT5 accounts")
            .default_width(520)
            .default_height(640)
            .modal(true)
            .transient_for(parent)
            .content(&root)
            .build();
        let this = Rc::new(Self {
            window,
            body,
            message,
            spinner,
            state: RefCell::new(Value::Null),
            page: RefCell::new(Page::Home),
            changed: Box::new(changed),
        });
        // The buttons hold it weakly, so the open window is what keeps it.
        let keep = RefCell::new(Some(Rc::clone(&this)));
        this.window.connect_close_request(move |_| {
            keep.take();
            glib::Propagation::Proceed
        });
        this.window.present();
        this.send(json!({"op": "state"}), |ui, _| ui.show());
    }

    /// Sends one request. The form is locked until the answer is back; a
    /// failure is shown and what was typed stays.
    fn send(self: &Rc<Self>, request: Value, then: impl FnOnce(&Rc<Self>, Value) + 'static) {
        let ui = Rc::clone(self);
        ui.body.set_sensitive(false);
        ui.message.set_visible(false);
        ui.spinner.start();
        glib::spawn_future_local(async move {
            let answer = ask(request).await;
            ui.spinner.stop();
            ui.body.set_sensitive(true);
            if answer["state"].is_object() {
                ui.state.replace(answer["state"].clone());
            }
            if answer["ok"] == true {
                then(&ui, answer["result"].clone());
            } else {
                let ended = ui.state.borrow()["ended"].is_string();
                if ended {
                    ui.go(Page::Home);
                }
                ui.say(text(&answer, "error"));
            }
            (ui.changed)();
        });
    }

    fn say(&self, words: &str) {
        self.message.set_label(words);
        self.message.set_visible(!words.is_empty());
    }

    fn go(self: &Rc<Self>, page: Page) {
        self.page.replace(page);
        self.show();
    }

    fn group(&self, title: &str, detail: &str) -> adw::PreferencesGroup {
        let g = adw::PreferencesGroup::new();
        g.set_title(&glib::markup_escape_text(title));
        if !detail.is_empty() {
            g.set_description(Some(&glib::markup_escape_text(detail)));
        }
        self.body.append(&g);
        g
    }

    fn action(
        self: &Rc<Self>,
        words: &str,
        class: Option<&str>,
        act: impl Fn(&Rc<Self>) + 'static,
    ) -> gtk4::Button {
        let b = button(words, class);
        let ui = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(ui) = ui.upgrade() {
                act(&ui);
            }
        });
        b
    }

    fn show(self: &Rc<Self>) {
        self.say("");
        clear(&self.body);
        let state = self.state.borrow().clone();
        if let Some(note) = state["note"].as_str() {
            self.body.append(&label(note, Some("warning")));
        }
        if state["needs_server"] == true {
            return self.show_server();
        }
        if state["code_methods"].is_array() {
            return self.show_code(&state);
        }
        let page = self.page.borrow().clone();
        match page {
            Page::Home => self.show_home(&state),
            Page::Find => self.show_find(),
            Page::Login {
                id,
                login,
                server,
                broker,
            } => self.show_login(id, login, server, broker),
        }
    }

    fn show_server(self: &Rc<Self>) {
        let g = self.group(
            "Your server",
            "This build has no brand. Enter the Talyon server you sign in to.",
        );
        let url = field("Server address", "https://");
        let tenant = field("Brand name on that server", "");
        g.add(&url);
        g.add(&tenant);
        self.body.append(
            &self.action("Continue", Some("suggested-action"), move |ui| {
                ui.send(
                    json!({"op": "set_hub", "url": url.text().as_str(), "tenant": tenant.text().as_str()}),
                    |ui, _| ui.show(),
                );
            }),
        );
    }

    fn show_sign_in(self: &Rc<Self>, state: &Value) {
        let brand = text(state, "brand");
        let why = state["ended"].as_str().map_or_else(
            || {
                format!(
                    "Your {brand} account tells this computer how to reach your broker. Your MT5 password stays on this computer."
                )
            },
            Into::into,
        );
        let g = self.group(&format!("Sign in to {brand}"), &why);
        let email = field("Email", "");
        let password = secret("Password");
        g.add(&email);
        g.add(&password);
        let go = self.action("Sign in", Some("suggested-action"), {
            let password = password.clone();
            move |ui| {
                ui.send(
                    json!({"op": "sign_in", "email": email.text().as_str(), "password": password.text().as_str()}),
                    |ui, _| ui.show(),
                );
            }
        });
        let enter = go.clone();
        password.connect_entry_activated(move |_| enter.emit_clicked());
        self.body.append(&go);
        if state["own_server"] == true {
            self.body
                .append(&self.action("Use another server", Some("flat"), |ui| {
                    clear(&ui.body);
                    ui.show_server();
                }));
        }
    }

    fn show_code(self: &Rc<Self>, state: &Value) {
        let names: Vec<(String, &str)> = list(&state["code_methods"])
            .filter_map(|m| {
                let words = match m.as_str()? {
                    "totp" => "Authenticator app",
                    "email" => "Email code",
                    "recovery" => "Recovery code",
                    _ => return None,
                };
                Some((m.as_str()?.to_owned(), words))
            })
            .collect();
        let g = self.group("One more step", "Enter the code for your account.");
        let words: Vec<&str> = names.iter().map(|(_, w)| *w).collect();
        let method = adw::ComboRow::builder()
            .title("Code from")
            .model(&gtk4::StringList::new(&words))
            .build();
        let code = field("Code", "");
        g.add(&method);
        g.add(&code);
        if names.iter().any(|(m, _)| m == "email") {
            self.body
                .append(&self.action("Email me a code", None, |ui| {
                    ui.send(json!({"op": "email_code"}), |ui, _| {
                        ui.say("Code sent. Check your email.");
                    });
                }));
        }
        let go = self.action("Continue", Some("suggested-action"), {
            let code = code.clone();
            move |ui| {
                let Some((method, _)) = names.get(method.selected() as usize) else {
                    return;
                };
                ui.send(
                    json!({"op": "answer", "method": method, "code": code.text().as_str()}),
                    |ui, _| ui.show(),
                );
            }
        });
        let enter = go.clone();
        code.connect_entry_activated(move |_| enter.emit_clicked());
        self.body.append(&go);
        self.body.append(&self.action("Cancel", Some("flat"), |ui| {
            ui.send(json!({"op": "cancel_code"}), |ui, _| ui.show());
        }));
    }

    fn show_home(self: &Rc<Self>, state: &Value) {
        let member = &state["member"];
        let signed_in = member.is_object();
        if state["accounts"].as_array().is_some_and(|a| !a.is_empty()) {
            let g = self.group(
                "On this computer",
                "View only: this computer shows the account and cannot trade it.",
            );
            for a in list(&state["accounts"]) {
                let name = text(a, "name");
                let title = if a["active"] == true {
                    format!("{name} (in use)")
                } else {
                    name.into()
                };
                let r = row(&title, text(a, "detail"));
                let account = a.clone();
                r.add_suffix(&self.action("Log in", None, move |ui| {
                    ui.go(Page::Login {
                        id: text(&account, "id").into(),
                        login: account["login"].as_i64().unwrap_or(0),
                        server: text(&account, "server").into(),
                        broker: String::new(),
                    });
                }));
                let id = text(a, "id").to_owned();
                let asked = Cell::new(false);
                let remove = button("Remove", Some("flat"));
                let ui = Rc::downgrade(self);
                remove.connect_clicked(move |b| {
                    if !asked.replace(true) {
                        b.set_label("Remove from this computer?");
                        b.add_css_class("destructive-action");
                    } else if let Some(ui) = ui.upgrade() {
                        ui.send(json!({"op": "remove", "id": id.as_str()}), |ui, _| {
                            ui.show()
                        });
                    }
                });
                r.add_suffix(&remove);
                g.add(&r);
            }
        }
        if !signed_in {
            self.show_sign_in(state);
        } else {
            if state["registered"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
            {
                let g = self.group("Your other accounts", "Only the MT5 password is needed.");
                for a in list(&state["registered"]) {
                    let r = row(&a["login"].to_string(), text(a, "detail"));
                    let account = a.clone();
                    r.add_suffix(&self.action("Log in", None, move |ui| {
                        ui.go(Page::Login {
                            id: String::new(),
                            login: account["login"].as_i64().unwrap_or(0),
                            server: text(&account, "server").into(),
                            broker: text(&account, "broker").into(),
                        });
                    }));
                    g.add(&r);
                }
            }
            self.body.append(
                &self.action("Add an MT5 account", Some("suggested-action"), |ui| {
                    ui.go(Page::Find)
                }),
            );
            let g = self.group("Signed in", "");
            let r = row(text(member, "email"), text(member, "name"));
            r.add_suffix(&self.action("Sign out", Some("flat"), |ui| {
                ui.send(json!({"op": "sign_out"}), |ui, _| ui.show());
            }));
            g.add(&r);
        }
        if state["connected"] == true {
            self.body.append(&self.action(
                "Disconnect from the account in use",
                Some("flat"),
                |ui| {
                    ui.send(json!({"op": "disconnect"}), |ui, _| ui.show());
                },
            ));
        }
    }

    fn show_find(self: &Rc<Self>) {
        self.body
            .append(&self.action("Back", Some("flat"), |ui| ui.go(Page::Home)));
        self.body
            .append(&label("Find your broker", Some("title-2")));
        let entry = gtk4::SearchEntry::builder()
            .placeholder_text("Broker or server name")
            .search_delay(350)
            .build();
        let found = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        self.body.append(&entry);
        self.body.append(&found);
        // Only the newest search is shown, whichever answer comes back last.
        let turn = Rc::new(Cell::new(0u32));
        let search = {
            let (ui, found, entry) = (Rc::downgrade(self), found.clone(), entry.downgrade());
            move |query: String| {
                let mine = turn.get() + 1;
                turn.set(mine);
                let (ui, found, entry, turn) =
                    (ui.clone(), found.clone(), entry.clone(), Rc::clone(&turn));
                glib::spawn_future_local(async move {
                    let answer = ask(json!({"op": "search", "q": query})).await;
                    if turn.get() != mine {
                        return;
                    }
                    if let Some(ui) = ui.upgrade() {
                        ui.show_servers(&found, entry.upgrade(), &query, &answer);
                    }
                });
            }
        };
        search(String::new());
        entry.connect_search_changed(move |e| search(e.text().into()));
        entry.grab_focus();
    }

    fn show_servers(
        self: &Rc<Self>,
        found: &gtk4::Box,
        entry: Option<gtk4::SearchEntry>,
        query: &str,
        answer: &Value,
    ) {
        clear(found);
        if answer["ok"] != true {
            self.say(text(answer, "error"));
            return;
        }
        self.say("");
        let result = &answer["result"];
        let g = adw::PreferencesGroup::new();
        found.append(&g);
        if query.trim().is_empty() {
            for b in list(&result["suggested"]) {
                let r = row(text(b, "name"), "");
                r.set_activatable(true);
                let (entry, q) = (entry.clone(), text(b, "query").to_owned());
                r.connect_activated(move |_| {
                    if let Some(e) = &entry {
                        e.set_text(&q);
                    }
                });
                g.add(&r);
            }
            return;
        }
        let mut any = false;
        for s in list(&result["servers"]) {
            any = true;
            let reachable = s["reachable"] == true;
            let kind = match (reachable, s["demo"] == true) {
                (false, _) => "Not reachable",
                (true, true) => "Demo",
                (true, false) => "Real money",
            };
            let r = row(text(s, "name"), &format!("{} · {kind}", text(s, "company")));
            r.set_sensitive(reachable);
            r.set_activatable(true);
            let (ui, s) = (Rc::downgrade(self), s.clone());
            r.connect_activated(move |_| {
                if let Some(ui) = ui.upgrade() {
                    ui.go(Page::Login {
                        id: String::new(),
                        login: 0,
                        server: text(&s, "name").into(),
                        broker: text(&s, "company").into(),
                    });
                }
            });
            g.add(&r);
        }
        if !any {
            found.append(&label(
                "No server found. Type the name as MetaTrader shows it, or your broker's company name.",
                None,
            ));
        } else if result["truncated"] == true {
            found.append(&label("More servers match. Type more of the name.", None));
        }
    }

    fn show_login(self: &Rc<Self>, id: String, login: i64, server: String, broker: String) {
        self.body
            .append(&self.action("Back", Some("flat"), |ui| ui.go(Page::Home)));
        let g = self.group(
            &server,
            "The password goes to your broker and to this computer's password store, nowhere else. \
             This computer shows the account and cannot trade it.",
        );
        let known = login > 0;
        let number = field(
            "MT5 account number",
            &if known {
                login.to_string()
            } else {
                String::new()
            },
        );
        number.set_editable(!known);
        let password = secret(if id.is_empty() {
            "MT5 password"
        } else {
            "MT5 password (blank: the saved one)"
        });
        let name = field("Name for this account (optional)", "");
        g.add(&number);
        g.add(&password);
        if id.is_empty() {
            g.add(&name);
        }
        let go = self.action("Connect", Some("suggested-action"), {
            let password = password.clone();
            move |ui| {
                let typed = password.text();
                let request = if id.is_empty() {
                    let Ok(login) = number.text().trim().parse::<i64>() else {
                        return ui.say("Enter your MT5 account number.");
                    };
                    json!({"op": "connect", "login": login, "server": server, "broker": broker,
                           "password": typed.as_str(), "name": name.text().as_str()})
                } else {
                    json!({"op": "log_in", "id": id, "password": typed.as_str()})
                };
                // The main window then shows the broker's own answer.
                ui.send(request, |ui, _| ui.window.close());
            }
        });
        let enter = go.clone();
        password.connect_entry_activated(move |_| enter.emit_clicked());
        self.body.append(&go);
    }
}

// ---- the main window --------------------------------------------------------

struct Desk {
    ctrl: Rc<RefCell<LinuxWorkspaceController>>,
    area: gtk4::DrawingArea,
    account: gtk4::Button,
    title: gtk4::Label,
    detail: gtk4::Label,
    price: gtk4::Label,
    trades: gtk4::Box,
    symbol: RefCell<String>,
    timeframe: RefCell<String>,
    /// Which chart is drawn: a change clears it before the new candles arrive.
    drawn: RefCell<String>,
    account_id: RefCell<String>,
}

impl Desk {
    fn chart_key(&self) -> String {
        format!(
            "{}|{}|{}",
            self.account_id.borrow(),
            self.symbol.borrow(),
            self.timeframe.borrow()
        )
    }

    fn draw(&self, bars: Value) {
        if let Ok(bars) = serde_json::from_value::<Vec<talyon_studies::Bar>>(bars) {
            self.ctrl.borrow_mut().chart.set_bars(bars);
            self.area.queue_draw();
        }
    }

    async fn load_bars(&self) {
        let key = self.chart_key();
        if self.drawn.replace(key.clone()) != key {
            // Never one market's candles under another's name.
            self.draw(json!([]));
        }
        let request = json!({"op": "bars", "symbol": self.symbol.borrow().as_str(), "timeframe": self.timeframe.borrow().as_str(), "count": 300});
        let answer = ask(request).await;
        if answer["ok"] == true && self.chart_key() == key {
            self.draw(answer["result"].clone());
        }
    }

    async fn refresh(&self) {
        let request = json!({"op": "live", "symbol": self.symbol.borrow().as_str()});
        let answer = ask(request).await;
        let (live, state) = (&answer["result"], &answer["state"]);
        let active = list(&state["accounts"]).find(|a| a["active"] == true);
        self.account_id
            .replace(active.map_or(String::new(), |a| text(a, "id").into()));
        let status = &live["status"];
        self.account
            .set_label(active.map_or("Add an MT5 account", |a| text(a, "name")));
        self.title.set_label(text(status, "title"));
        self.detail.set_label(&match active {
            Some(a) => format!("{}\n{}", text(a, "detail"), text(status, "detail")),
            None => text(status, "detail").to_owned(),
        });
        self.price.set_label(&match &live["quote"] {
            Value::Object(q) => format!("Sell {}   Buy {}", q["bid"], q["ask"]),
            _ => String::new(),
        });
        clear(&self.trades);
        for p in list(&live["positions"]) {
            let words = format!(
                "{} {} {}   {}",
                text(p, "side"),
                p["volume"],
                text(p, "symbol"),
                text(p, "profit_words")
            );
            self.trades.append(&label(&words, None));
        }
        if live["positions"].as_array().is_some_and(Vec::is_empty) {
            self.trades.append(&label("No open trades.", None));
        }
    }
}

pub fn open(app: &adw::Application, brand: &str, symbols: &[String]) {
    // Started again from the launcher: the window already open comes forward.
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let first = symbols.first().map_or("XAUUSD", String::as_str).to_owned();
    let ctrl = LinuxWorkspaceController::new(&first, "M15", 1080.0, 680.0, 1.0);
    let ctrl = Rc::new(RefCell::new(ctrl));

    let area = gtk4::DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    let drawing = Rc::clone(&ctrl);
    area.set_draw_func(move |_, cr, w, h| {
        let mut c = drawing.borrow_mut();
        c.chart.resize(w as f32, h as f32, 1.0);
        let rgba = c.render_frame_rgba();
        let (w, h) = (w.max(64), h.max(64));
        let Ok(mut surface) = gtk4::cairo::ImageSurface::create(gtk4::cairo::Format::ARgb32, w, h)
        else {
            return;
        };
        if let Ok(mut data) = surface.data() {
            for (src, dst) in rgba.chunks_exact(4).zip(data.chunks_exact_mut(4)) {
                dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
            }
        }
        let _ = cr.set_source_surface(&surface, 0.0, 0.0);
        let _ = cr.paint();
    });

    let names: Vec<&str> = symbols.iter().map(String::as_str).collect();
    let market = gtk4::DropDown::from_strings(&names);
    let frame = gtk4::DropDown::from_strings(&TIMEFRAMES);
    frame.set_selected(2);
    let account = gtk4::Button::with_label("MT5 account");
    let update = gtk4::Button::with_label("Update");
    update.add_css_class("suggested-action");
    update.set_visible(false);
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&gtk4::Label::new(Some(&format!("{brand} Desktop")))));
    header.pack_start(&market);
    header.pack_start(&frame);
    header.pack_start(&update);
    header.pack_end(&account);

    let side = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    side.set_width_request(300);
    for set in [
        gtk4::Box::set_margin_top,
        gtk4::Box::set_margin_bottom,
        gtk4::Box::set_margin_start,
        gtk4::Box::set_margin_end,
    ] {
        set(&side, 12);
    }
    let title = label("Starting…", Some("title-3"));
    let detail = label("", None);
    let price = label("", None);
    let trades = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    for w in [&title, &detail, &price] {
        side.append(w);
    }
    side.append(&trades);

    let body = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    body.append(&area);
    body.append(&side);
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    root.append(&header);
    root.append(&body);
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(format!("{brand} Desktop"))
        .default_width(1280)
        .default_height(780)
        .content(&root)
        .build();

    let desk = Rc::new(Desk {
        ctrl,
        area,
        account,
        title,
        detail,
        price,
        trades,
        symbol: RefCell::new(first),
        timeframe: RefCell::new("M15".into()),
        drawn: RefCell::new(String::new()),
        account_id: RefCell::new(String::new()),
    });

    let (d, symbols) = (Rc::clone(&desk), symbols.to_vec());
    market.connect_selected_notify(move |m| {
        if let Some(s) = symbols.get(m.selected() as usize) {
            d.symbol.replace(s.clone());
            let d = Rc::clone(&d);
            glib::spawn_future_local(async move { d.load_bars().await });
        }
    });
    let d = Rc::clone(&desk);
    frame.connect_selected_notify(move |f| {
        if let Some(tf) = TIMEFRAMES.get(f.selected() as usize) {
            d.timeframe.replace((*tf).into());
            let d = Rc::clone(&d);
            glib::spawn_future_local(async move { d.load_bars().await });
        }
    });
    let (d, parent) = (Rc::clone(&desk), window.downgrade());
    desk.account.connect_clicked(move |_| {
        if let Some(parent) = parent.upgrade() {
            let d = Rc::clone(&d);
            AccountsWindow::open(&parent, move || {
                let d = Rc::clone(&d);
                glib::spawn_future_local(async move { d.refresh().await });
            });
        }
    });
    look_for_update(&desk, &update);

    // The window closing ends the loop.
    let (d, open) = (Rc::clone(&desk), window.downgrade());
    glib::spawn_future_local(async move {
        ask(json!({"op": "start"})).await;
        let mut turn = 0u32;
        while open.upgrade().is_some() {
            d.refresh().await;
            if turn % 5 == 0 || d.drawn.borrow().as_str() != d.chart_key() {
                d.load_bars().await;
            }
            turn = turn.wrapping_add(1);
            glib::timeout_future(Duration::from_secs(1)).await;
        }
    });
    window.present();
}

fn look_for_update(desk: &Rc<Desk>, button: &gtk4::Button) {
    let (d, b) = (Rc::clone(desk), button.clone());
    glib::spawn_future_local(async move {
        let brand = d.ctrl.borrow().brand.clone();
        let check = gio::spawn_blocking(move || crate::check_for_update(&brand)).await;
        let Ok(Ok(check)) = check else { return };
        let Some(manifest) = check.manifest.filter(|_| check.update_available) else {
            return;
        };
        b.set_label(&format!("Update to {}", manifest.version));
        b.set_visible(true);
        b.connect_clicked(move |b| {
            b.set_sensitive(false);
            let (b, brand, manifest) = (b.clone(), d.ctrl.borrow().brand.clone(), manifest.clone());
            glib::spawn_future_local(async move {
                let done = gio::spawn_blocking(move || {
                    crate::download_and_apply_update(&brand, &manifest)
                })
                .await;
                if matches!(done, Ok(Ok(()))) {
                    std::process::exit(0);
                }
                b.set_label("Update with your package manager");
                b.set_sensitive(true);
            });
        });
    });
}
