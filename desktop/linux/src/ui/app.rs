//! The window: the side bar of places, the account in use above it, the page
//! that is open, and everything the app remembers.

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4 as gtk;
use libadwaita as adw;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use super::chart::Shared;
use super::{chart_page, chart_window, kit::*, pages, style};
use crate::core::accounts::Link;
use crate::core::chart_sync;
use crate::core::chart_view::{AppState, Theme};
use crate::core::colours::Palette;
use crate::core::drawings::Set;
use crate::core::files::{data_folder, write_private};
use crate::core::places::{self, Page, Place};
use crate::service::desk::{Desk, Event};
use crate::service::{brand, host::InProcess, keyring::Keyring};

type Watcher = (glib::WeakRef<gtk::Widget>, Rc<dyn Fn(&gtk::Widget, &Event)>);

pub struct App {
    pub desk: Arc<Desk>,
    pub state: RefCell<AppState>,
    pub window: adw::ApplicationWindow,
    file: PathBuf,
    toasts: adw::ToastOverlay,
    side: gtk::ListBox,
    keys: RefCell<Vec<&'static str>>,
    title: gtk::Label,
    back: gtk::Button,
    tabs: gtk::Box,
    host: adw::Bin,
    here: RefCell<String>,
    trail: RefCell<Vec<String>>,
    watchers: RefCell<Vec<Watcher>>,
    css: gtk::CssProvider,
    saving: Cell<bool>,
    moving: Cell<bool>,
    /// Every market's drawings that a chart has shown, with what can be undone.
    sets: RefCell<HashMap<String, Shared>>,
    syncing: Cell<bool>,
    /// Who was signed in when it was last looked at.
    member: Cell<i64>,
    /// How the last sync went: when it worked, or why it did not.
    pub synced: RefCell<Option<Result<i64, String>>>,
    /// The app is closing as a whole: its chart windows open again next time.
    pub leaving: Cell<bool>,
}

thread_local! {
    static APP: OnceCell<Rc<App>> = const { OnceCell::new() };
}

/// Whether the window is there yet.
pub fn started() -> bool {
    APP.with(|a| a.get().is_some())
}

/// The app. Only used once its window is there.
pub fn app() -> Rc<App> {
    APP.with(|a| a.get().expect("the window is made first").clone())
}

/// Calls `f` now, when it comes on screen, and on every change while it is there.
pub fn watch<W: IsA<gtk::Widget>>(w: &W, f: impl Fn(&W, &Event) + 'static) {
    let f: Rc<dyn Fn(&gtk::Widget, &Event)> = Rc::new(move |w, e| {
        if let Some(w) = w.downcast_ref::<W>() {
            f(w, e);
        }
    });
    let w: &gtk::Widget = w.upcast_ref();
    f(w, &Event::Changed);
    let g = f.clone();
    w.connect_map(move |w| g(w, &Event::Changed));
    app().watchers.borrow_mut().push((w.downgrade(), f));
}

pub fn run() -> glib::ExitCode {
    run_with(&std::env::args().collect::<Vec<_>>())
}

pub fn run_with(args: &[impl AsRef<str>]) -> glib::ExitCode {
    let brand = brand::load();
    let Some(root) = data_folder(&brand.id) else {
        eprintln!("Could not find your home folder, so there is nowhere to keep your accounts.");
        return glib::ExitCode::FAILURE;
    };
    let id = if gio::Application::id_is_valid(&brand.app_id) {
        brand.app_id.clone()
    } else {
        "com.talyon.desktop".into()
    };
    let gtk_app = adw::Application::builder().application_id(id).build();
    gtk_app.connect_activate(move |a| {
        // Started again while it is open: the one window comes forward.
        if started() {
            return app().window.present();
        }
        open(a, root.clone());
    });
    gtk_app.connect_shutdown(|_| {
        APP.with(|a| {
            if let Some(a) = a.get() {
                a.save_now();
                // Ends the engine, which disarms as it stops.
                a.desk.close();
            }
        });
    });
    gtk_app.run_with_args(args)
}

fn open(gtk_app: &adw::Application, root: PathBuf) {
    let brand = brand::load();
    let usual = AppState {
        palette: if brand.colour_blind_default {
            Palette::ColourBlind
        } else {
            Palette::Standard
        },
        ..AppState::default()
    };
    let file = root.join("state.json");
    let state = std::fs::read_to_string(&file)
        .map_or_else(|_| usual.clone(), |s| AppState::read(&s, &usual));
    let (tx, rx) = async_channel::unbounded::<Event>();
    let secrets = Arc::new(Keyring::new(&brand.app_id));
    let desk = Desk::new(
        brand,
        root,
        secrets,
        Arc::new(InProcess),
        Arc::new(move |e| {
            let _ = tx.send_blocking(e);
        }),
    );

    super::accounts::keep_desk(desk.clone());
    let window = adw::ApplicationWindow::builder()
        .application(gtk_app)
        .title(&desk.brand.name)
        .default_width(state.window.0)
        .default_height(state.window.1)
        .width_request(380)
        .height_request(460)
        .build();
    let side = gtk::ListBox::new();
    side.add_css_class("navigation-sidebar");
    let title = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    title.add_css_class("place-title");
    let back = named(gtk::Button::from_icon_name("go-previous-symbolic"), "Back");
    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    let host = adw::Bin::builder().vexpand(true).hexpand(true).build();
    let toasts = adw::ToastOverlay::new();
    let css = gtk::CssProvider::new();
    if let Some(d) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &d,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    let me = Rc::new(App {
        desk,
        state: RefCell::new(state),
        window: window.clone(),
        file,
        toasts: toasts.clone(),
        side: side.clone(),
        keys: RefCell::default(),
        title: title.clone(),
        back: back.clone(),
        tabs: tabs.clone(),
        host: host.clone(),
        here: RefCell::default(),
        trail: RefCell::default(),
        watchers: RefCell::default(),
        css,
        saving: Cell::new(false),
        moving: Cell::new(false),
        sets: RefCell::default(),
        syncing: Cell::new(false),
        member: Cell::new(0),
        synced: RefCell::new(None),
        leaving: Cell::new(false),
    });
    APP.with(|a| a.set(me.clone()))
        .unwrap_or_else(|_| unreachable!("one window"));
    me.look();
    adw::StyleManager::default().connect_dark_notify(|_| app().look());

    // The side bar: the account in use, then the places.
    let head = adw::HeaderBar::new();
    let name = strong(&me.desk.brand.name);
    name.set_wrap(false);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    head.set_title_widget(Some(&name));
    let left = adw::ToolbarView::new();
    left.add_top_bar(&head);
    left.set_content(Some(&stack(
        4,
        &[
            &super::accounts::switcher(),
            &gtk::ScrolledWindow::builder()
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&side)
                .build(),
        ],
    )));
    // The page.
    let top = adw::HeaderBar::new();
    top.set_show_title(false);
    // In a narrow window the places are a page of their own. GTK's arrow to
    // them looks the same as the one for the page before.
    top.set_show_back_button(false);
    let places = named(
        gtk::Button::from_icon_name("open-menu-symbolic"),
        "All the places",
    );
    top.pack_start(&places);
    top.pack_start(&back);
    top.pack_start(&title);
    let find = named(
        gtk::Button::from_icon_name("system-search-symbolic"),
        "Find a page or a setting (Ctrl+K)",
    );
    find.connect_clicked(|_| super::settings::finder());
    top.pack_end(&find);
    let ask_ai = named(
        gtk::Button::with_label("Ask AI"),
        "Open instant on-device AI over the current chart (Alt+A)",
    );
    ask_ai.add_css_class("suggested-action");
    let ask_ai_btn = ask_ai.clone();
    ask_ai.connect_clicked(move |btn| show_quick_ai_popover(btn));
    top.pack_end(&ask_ai);
    let right = adw::ToolbarView::new();
    right.add_top_bar(&top);
    let strip = gtk::ScrolledWindow::builder()
        .vscrollbar_policy(gtk::PolicyType::Never)
        .hscrollbar_policy(gtk::PolicyType::External)
        .child(&tabs)
        .build();
    tabs.bind_property("visible", &strip, "visible")
        .sync_create()
        .build();
    right.add_top_bar(&strip);
    right.set_content(Some(&host));

    let split = adw::NavigationSplitView::builder()
        .sidebar(&adw::NavigationPage::new(&left, "Places"))
        .content(&adw::NavigationPage::new(&right, "Page"))
        .min_sidebar_width(230.0)
        .max_sidebar_width(270.0)
        .show_content(true)
        .build();
    toasts.set_child(Some(&split));
    window.set_content(Some(&toasts));
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        820.0,
        adw::LengthUnit::Sp,
    ));
    narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(narrow);

    split
        .bind_property("collapsed", &places, "visible")
        .sync_create()
        .build();
    let s = split.clone();
    places.connect_clicked(move |_| s.set_show_content(false));
    let s = split.clone();
    side.connect_row_activated(move |_, row| {
        let a = app();
        let to = a
            .keys
            .borrow()
            .get(row.index() as usize)
            .and_then(|k| a.places().into_iter().find(|p| p.0.key == *k))
            .map(|p| p.1[0].to);
        if let Some(to) = to.filter(|_| !a.moving.get()) {
            a.go(to);
        }
        s.set_show_content(true);
    });
    back.connect_clicked(|_| app().back());
    let keys = gtk::ShortcutController::new();
    keys.set_scope(gtk::ShortcutScope::Global);
    for (key, f) in [
        ("<Control>k", super::settings::finder as fn()),
        ("<Alt>Left", || app().back()),
    ] {
        keys.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(key),
            Some(gtk::CallbackAction::new(move |_, _| {
                f();
                glib::Propagation::Stop
            })),
        ));
    }
    let ask_shortcut_btn = ask_ai_btn.clone();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Alt>a"),
        Some(gtk::CallbackAction::new(move |_, _| {
            show_quick_ai_popover(&ask_shortcut_btn);
            glib::Propagation::Stop
        })),
    ));
    window.add_controller(keys);
    chart_window::keys(&window);
    window.connect_close_request(|_| {
        let a = app();
        a.keep_size();
        a.save_now();
        // Its chart windows stay open, and the way back here is in each of them.
        if chart_window::any() && !a.leaving.get() {
            a.window.set_visible(false);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });

    watch(&side, |_, e| {
        if matches!(e, Event::Changed) {
            app().show_places();
        }
    });
    let first = me.state.borrow().page.clone();
    me.go(&first);
    window.present();
    chart_window::open_saved();
    glib::timeout_add_seconds_local(15, || {
        app().sync();
        glib::ControlFlow::Continue
    });
    me.desk.start();
    glib::spawn_future_local(async move {
        while let Ok(mut e) = rx.recv().await {
            // Only the newest of a run of the same news matters.
            while let Ok(next) = rx.try_recv() {
                if !matches!((&e, &next), (Event::Changed, Event::Changed)) {
                    app().heard(&e);
                }
                e = next;
            }
            app().heard(&e);
        }
    });
}

impl App {
    fn heard(&self, e: &Event) {
        if let Event::Tell(s) = e {
            return tell(s);
        }
        let member = self.desk.auth.user().map_or(0, |u| u.id);
        if self.member.replace(member) != member {
            self.synced.replace(None);
            self.sync();
        }
        let now: Vec<Watcher> = {
            let mut all = self.watchers.borrow_mut();
            all.retain(|w| w.0.upgrade().is_some());
            all.clone()
        };
        for (w, f) in now {
            if let Some(w) = w.upgrade().filter(|w| w.is_mapped()) {
                f(&w, e);
            }
        }
    }

    /// Said in the window that is in front.
    pub fn toast(&self, s: &str) {
        let t = adw::Toast::builder()
            .title(glib::markup_escape_text(s))
            .timeout(5)
            .build();
        chart_window::toasts(&self.front())
            .unwrap_or_else(|| self.toasts.clone())
            .add_toast(t);
    }

    /// The window the user is in: a question about an order is asked there.
    pub fn front(&self) -> gtk::Window {
        let main: gtk::Window = self.window.clone().upcast();
        self.window
            .application()
            .and_then(|a| a.active_window())
            .filter(|w| w.is_visible() && (*w == main || chart_window::toasts(w).is_some()))
            .unwrap_or_else(|| {
                // None is in front. The main one may be hidden while charts are open.
                let chart = chart_window::newest().filter(|_| !main.is_visible());
                chart.unwrap_or(main)
            })
    }

    fn keep_size(&self) {
        // While it is hidden it has none.
        if self.window.is_visible() && self.window.width() > 0 && !self.window.is_maximized() {
            self.state.borrow_mut().window = (self.window.width(), self.window.height());
        }
    }

    /// Closes the app with all its windows. They open again next time.
    pub fn quit(&self) {
        self.keep_size();
        chart_window::keep_sizes();
        self.leaving.set(true);
        self.save_now();
        if let Some(a) = self.window.application() {
            a.quit();
        }
    }

    // ---- drawings, and keeping in step with the other apps ----------------------

    /// A market's drawings, the same ones for every chart of it.
    pub fn drawings_for(&self, market: &str) -> Shared {
        self.sets
            .borrow_mut()
            .entry(market.to_string())
            .or_insert_with(|| Rc::new(RefCell::new(self.saved_set(market))))
            .clone()
    }

    fn saved_set(&self, market: &str) -> Set {
        self.state
            .borrow()
            .drawings
            .get(market)
            .map(Set::read)
            .unwrap_or_default()
    }

    /// A chart changed them: the others of that market draw them again.
    pub fn drawings_moved(&self, market: &str) {
        chart_page::all_open()
            .iter()
            .for_each(|p| p.drawn_elsewhere(market));
    }

    /// What is saved took the place of what was drawn.
    pub fn drawings_replaced(&self) {
        let all: Vec<(String, Shared)> = self
            .sets
            .borrow()
            .iter()
            .map(|(k, s)| (k.clone(), s.clone()))
            .collect();
        for (market, set) in all {
            let new = self.saved_set(&market);
            if set.borrow().items != new.items {
                set.replace(new);
                self.drawings_moved(&market);
            }
        }
    }

    /// Brings the main chart, the drawings and the scripts here and on the
    /// member's other apps up to date with each other.
    /// ponytail: looks every 15 s; follow the hub's live stream if that feels slow.
    pub fn sync(&self) {
        let Some(user) = self.desk.auth.user().map(|u| u.id) else {
            return;
        };
        if self.syncing.replace(true) {
            return;
        }
        let (d, was) = (super::accounts::app_desk(), self.state.borrow().clone());
        work(
            move || {
                let news =
                    d.0.edit_workspace(|saved| Ok(chart_sync::merge(saved, &was, user)));
                (was, news)
            },
            move |(was, news)| {
                app().landed(was, news, user);
            },
        );
    }

    /// The hub answered. A drawing in hand is not taken out of it: the answer
    /// waits until it is let go.
    fn landed(&self, was: AppState, news: Result<chart_sync::News, String>, user: i64) {
        if chart_page::all_open().iter().any(|p| p.chart.drawing()) {
            return drop(glib::timeout_add_local_once(
                Duration::from_millis(300),
                move || app().landed(was, news, user),
            ));
        }
        self.syncing.set(false);
        if self.desk.auth.user().map(|u| u.id) != Some(user) {
            return;
        }
        let news = match news {
            Ok(n) => n,
            // Offline or busy: the next look does it.
            Err(e) => return drop(self.synced.replace(Some(Err(e)))),
        };
        self.synced
            .replace(Some(Ok(crate::core::markets::now_ms() / 1000)));
        let look = self.state.borrow().panes[0].view.clone();
        let before = self.state.borrow().synced.clone();
        let changed = chart_sync::take(&mut self.state.borrow_mut(), &was, news);
        if changed != chart_sync::Changed::default() || self.state.borrow().synced != before {
            self.save();
        }
        if !changed.markets.is_empty() {
            self.drawings_replaced();
        }
        if changed.scripts {
            super::scripts::replaced();
        }
        if changed.view {
            if let Some(p) = chart_page::all_open()
                .into_iter()
                .find(|p| p.at == chart_page::Slot::Page(0))
            {
                p.looks_new(&look);
            }
        }
    }

    // ---- places -------------------------------------------------------------

    pub fn places(&self) -> Vec<(&'static Place, Vec<&'static Page>)> {
        places::open(self.desk.switches().as_ref(), &self.desk.may())
    }

    fn show_places(&self) {
        let open = self.places();
        let keys: Vec<&'static str> = open.iter().map(|p| p.0.key).collect();
        if *self.keys.borrow() != keys {
            self.side.remove_all();
            for (p, _) in &open {
                let label = gtk::Label::builder()
                    .label(p.label)
                    .xalign(0.0)
                    .wrap(true)
                    .build();
                let b = line(&[&icon(p.icon), &label]);
                b.set_margin_top(4);
                b.set_margin_bottom(4);
                self.side.append(&b);
            }
            self.keys.replace(keys);
        }
        self.mark();
        self.show_tabs();
    }

    fn mark(&self) {
        let here = self.here();
        let at = places::of(&here).map(|p| p.0.key);
        let i = self.keys.borrow().iter().position(|k| Some(*k) == at);
        self.moving.set(true);
        self.side
            .select_row(i.and_then(|i| self.side.row_at_index(i as i32)).as_ref());
        self.moving.set(false);
    }

    fn show_tabs(&self) {
        let here = self.here();
        let of = places::of(&here);
        let pages = of
            .map(|(p, _)| {
                self.places()
                    .into_iter()
                    .find(|x| x.0.key == p.key)
                    .map(|x| x.1)
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        clear(&self.tabs);
        // Settings has its own front page, and one page needs no tabs.
        self.tabs
            .set_visible(pages.len() > 1 && of.is_some_and(|p| p.0.key != "settings"));
        for p in pages {
            let on = of.is_some_and(|x| x.1.to == p.to);
            let b = go_button(p.label, p.to);
            b.add_css_class("flat");
            b.add_css_class("tab");
            b.set_tooltip_text(Some(p.line));
            if on {
                b.add_css_class("chosen");
                b.update_state(&[gtk::accessible::State::Selected(Some(true))]);
            }
            self.tabs.append(&b);
        }
    }

    pub fn here(&self) -> String {
        self.here
            .borrow()
            .split('?')
            .next()
            .unwrap_or_default()
            .to_string()
    }

    /// Opens an address: "/trade", or "/settings/accounts?add" to do something there.
    pub fn go(&self, to: &str) {
        let was = self.here.borrow().clone();
        if !was.is_empty() && was != to {
            let mut t = self.trail.borrow_mut();
            t.push(was);
            let extra = t.len().saturating_sub(50);
            t.drain(..extra);
        }
        self.show(to);
    }

    pub fn back(&self) {
        let to = self.trail.borrow_mut().pop();
        if let Some(to) = to {
            self.show(to.split('?').next().unwrap_or("/"));
        }
    }

    /// The page again from the start, such as after what it is about was removed.
    pub fn again(&self) {
        let here = self.here();
        self.show(&here);
    }

    fn show(&self, to: &str) {
        let (path, what) = to.split_once('?').unwrap_or((to, ""));
        // An address from an older version, or for someone who may not open it, is the first page.
        let path = if places::of(path).is_some() || path == "/settings/chart" {
            path
        } else {
            "/"
        };
        self.here.replace(if what.is_empty() {
            path.to_string()
        } else {
            format!("{path}?{what}")
        });
        self.back.set_visible(!self.trail.borrow().is_empty());
        self.title
            .set_text(places::of(path).map_or("Settings", |p| p.0.label));
        self.host.set_child(Some(&pages::build(path, what)));
        self.mark();
        self.show_tabs();
        self.state.borrow_mut().page = path.into();
        self.save();
        // Asked for from a chart's own window: this one comes forward.
        if chart_window::toasts(&self.front()).is_some() || started() && !self.window.is_visible() {
            self.window.present();
        }
    }

    /// The chart on one market.
    pub fn show_market(&self, symbol: &str) {
        self.state.borrow_mut().panes[0].symbol = symbol.to_uppercase();
        self.go("/chart");
    }

    // ---- what it remembers --------------------------------------------------

    pub fn change(&self, f: impl FnOnce(&mut AppState)) {
        f(&mut self.state.borrow_mut());
        self.save();
    }

    pub fn save(&self) {
        if self.saving.replace(true) {
            return;
        }
        glib::timeout_add_local_once(Duration::from_millis(800), || app().save_now());
    }

    fn save_now(&self) {
        self.saving.set(false);
        let s = self.state.borrow().to_json();
        if write_private(&self.file, s.as_bytes()).is_err() {
            self.toast("▲ Your layout could not be saved. Check there is space on the disk.");
        }
    }

    pub fn dark(&self) -> bool {
        adw::StyleManager::default().is_dark()
    }

    /// Puts the theme and colours that are chosen on everything.
    pub fn look(&self) {
        let (theme, palette) = {
            let s = self.state.borrow();
            (s.theme, s.palette)
        };
        let m = adw::StyleManager::default();
        m.set_color_scheme(match theme {
            Theme::System => adw::ColorScheme::Default,
            Theme::Dark => adw::ColorScheme::ForceDark,
            Theme::Light => adw::ColorScheme::ForceLight,
        });
        self.css.load_from_string(&style::css(m.is_dark(), palette));
        self.heard(&Event::Prices);
    }

    /// "● Armed", "○ Disarmed", or how it is connected.
    pub fn account_line(&self) -> String {
        let d = &self.desk;
        let Some(a) = d.active() else {
            return "No account in use".into();
        };
        match (d.now(), d.status()) {
            (Some(t), _) if a.view_only() => format!(
                "{}, view only{}",
                a.kind(),
                if t.state.transport_up {
                    ""
                } else {
                    ", reconnecting"
                }
            ),
            (Some(t), _) => format!(
                "{} · {}",
                a.kind(),
                if t.state.armed {
                    "● Armed"
                } else {
                    "○ Disarmed"
                }
            ),
            (None, Some(s)) => format!("{} · {} {}", a.kind(), s.mark(), s.title),
            _ => a.kind().into(),
        }
    }

    pub fn linked(&self) -> bool {
        self.desk
            .status()
            .is_some_and(|s| s.link == Link::Connected)
    }
}

/// Fast non-navigating on-device local AI popover right over the Chart (and every other page).
fn show_quick_ai_popover(anchor: &gtk::Button) {
    let pop = gtk::Popover::new();
    pop.set_parent(anchor);
    pop.set_has_arrow(true);

    let chart_ctx = super::chart_page::active_chart_context();
    let initial_sym = chart_ctx
        .as_ref()
        .map(|(s, _, _)| s.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "XAUUSD".to_string());
    let initial_tf = chart_ctx
        .as_ref()
        .map(|(_, t, _)| t.clone())
        .filter(|t| matches!(t.as_str(), "M5" | "M15" | "H1" | "H4" | "D1"))
        .unwrap_or_else(|| "M15".to_string());
    let live_bars_rc = Rc::new(chart_ctx);

    let sym = gtk::Entry::new();
    sym.set_text(&initial_sym);
    sym.set_width_chars(10);
    let tf_val = Rc::new(RefCell::new(initial_tf.clone()));
    let tf_ref = tf_val.clone();
    let tf = pick(
        "Timeframe",
        &[("M5", "M5"), ("M15", "M15"), ("H1", "H1"), ("H4", "H4"), ("D1", "D1")],
        &initial_tf,
        move |v| {
            tf_ref.replace(v.to_string());
        },
    );
    let ask = gtk::Entry::new();
    ask.set_placeholder_text(Some("Ask about this chart, a headline, or risk…"));
    ask.set_hexpand(true);

    let out = column(6);
    out.append(&quiet("Ask about the trend, the price, support and resistance, or how much to risk."));

    let go = gtk::Button::with_label("Route Local");
    go.add_css_class("suggested-action");

    let run_query: Rc<dyn Fn(String)> = {
        let (sym_c, tf_c, out_c, go_c, bars_c) = (
            sym.clone(),
            tf_val.clone(),
            out.clone(),
            go.clone(),
            live_bars_rc.clone(),
        );
        Rc::new(move |q: String| {
            // Nothing asked, nothing answered.
            if q.trim().is_empty() {
                return;
            }
            let s = sym_c.text().to_string();
            let t = tf_c.borrow().clone();
            let d = super::accounts::app_desk();
            let site_url = d.0.brand.website_url.clone();
            let hub_url = d.0.base.clone();
            let now = app().desk.now();
            let eq = now.as_ref().map(|x| x.state.equity);
            let fm = now.as_ref().map(|x| x.state.margin_free);
            let account = now.as_ref().map(|x| x.state.clone());
            let market = s.trim().to_ascii_uppercase();
            super::kit::read_clock();
            let quote_ms = crate::core::local_ai::newest_quote_ms(&market, account.as_deref(), d.0.feed.quote(&market));
            let preloaded = bars_c.as_ref().as_ref().and_then(|(cs, ct, cb)| {
                if cs.eq_ignore_ascii_case(s.trim()) && ct.eq_ignore_ascii_case(t.trim()) && cb.len() >= 60 {
                    Some(cb.clone())
                } else {
                    None
                }
            });
            let bar_count = preloaded.as_ref().map_or(0, Vec::len);
            go_c.set_sensitive(false);
            go_c.set_label("Routing…");
            let (go_d, out_d) = (go_c.clone(), out_c.clone());
            let on = now.clone();
            work(
                move || {
                    Ok::<_, String>(crate::core::local_ai::route_local_with_bars(
                        &site_url,
                        &hub_url,
                        &s,
                        &t,
                        &q,
                        eq,
                        fm,
                        preloaded.as_deref(),
                        account.as_deref(),
                        quote_ms,
                        super::ai::range_of(&d, on.as_ref(), &s).as_ref(),
                    ))
                },
                move |res| {
                    go_d.set_sensitive(true);
                    go_d.set_label("Route Local");
                    clear(&out_d);
                    match res {
                        Ok(v) => {
                            if !v.chart_actions.is_empty() {
                                super::chart_page::apply_ai_chart_actions(&v.symbol, &v.chart_actions);
                            }
                            let glyph = match v.action.as_str() {
                                "BUY" => "▲ BUY",
                                "SELL" => "▼ SELL",
                                _ => "No buy or sell call",
                            };
                            let src = if bar_count >= 60 {
                                format!("On-device Local · {bar_count} chart candles")
                            } else {
                                "On-device Local".to_string()
                            };
                            if v.about_a_trade() {
                                out_d.append(&strong(&format!(
                                    "{glyph}{} ({} {} · {})",
                                    if v.action == "WAIT" { String::new() } else { format!(" · {:.0}%", v.confidence * 100.0) },
                                    v.symbol,
                                    v.timeframe,
                                    v.expert
                                )));
                                out_d.append(&quiet(&format!(
                                    "{src} · {} ms · Margin Shield: {} — {}",
                                    v.latency_ms, v.margin_status, v.margin_note
                                )));
                                out_d.append(&quiet(&v.guards_line));
                            }
                            out_d.append(&text(&v.answer));
                        }
                        Err(e) => problem(&e),
                    }
                },
            );
        })
    };

    let run_click = run_query.clone();
    let ask_click = ask.clone();
    go.connect_clicked(move |_| {
        let q = ask_click.text().to_string();
        ask_click.set_text("");
        run_click(q);
    });
    let run_enter = run_query.clone();
    ask.connect_activate(move |e| {
        let q = e.text().to_string();
        e.set_text("");
        run_enter(q);
    });

    let draw_btn = gtk::Button::with_label("Draw levels");
    let run_draw = run_query.clone();
    let (sym_draw, tf_draw) = (sym.clone(), tf_val.clone());
    draw_btn.connect_clicked(move |_| {
        run_draw(format!("Draw entry, stop loss, and target lines for {} {}", sym_draw.text(), tf_draw.borrow()));
    });
    let clear_btn = gtk::Button::with_label("Clear AI lines");
    let run_clear = run_query.clone();
    let sym_clear = sym.clone();
    clear_btn.connect_clicked(move |_| {
        run_clear(format!("Clear AI lines on {}", sym_clear.text()));
    });
    let quick_row = line(&[&draw_btn, &clear_btn]);

    let full = gtk::Button::with_label("Open full AI Desk");
    let pop_close = pop.clone();
    full.connect_clicked(move |_| {
        pop_close.popdown();
        app().go("/ai");
    });

    let header = strong(&format!("{} AI (On-Device)", app().desk.brand.name));
    let controls = line(&[&sym, &tf, &go]);
    let body = stack(8, &[&header, &controls, &quick_row, &ask, &out, &full]);
    body.set_margin_top(10);
    body.set_margin_bottom(10);
    body.set_margin_start(12);
    body.set_margin_end(12);
    body.set_width_request(400);
    pop.set_child(Some(&body));

    let pop_unparent = pop.clone();
    pop.connect_closed(move |_| {
        pop_unparent.unparent();
    });
    pop.popup();
}

/// Icon themes have no chart, so that one is drawn: two candles.
fn icon(name: &str) -> gtk::Widget {
    if name != "chart" {
        return gtk::Image::from_icon_name(name).upcast();
    }
    let a = gtk::DrawingArea::builder()
        .content_width(16)
        .content_height(16)
        .valign(gtk::Align::Center)
        .build();
    a.set_draw_func(|a, cr, _, _| {
        let c = a.color();
        cr.set_source_rgba(
            c.red().into(),
            c.green().into(),
            c.blue().into(),
            c.alpha().into(),
        );
        cr.set_line_width(1.5);
        for (x, top, bottom, from, to) in [(4.5, 4.0, 15.0, 6.5, 12.5), (11.5, 1.0, 12.0, 3.5, 9.5)]
        {
            cr.move_to(x, top);
            cr.line_to(x, bottom);
            let _ = cr.stroke();
            cr.rectangle(x - 2.5, from, 5.0, to - from);
            let _ = cr.fill();
        }
    });
    a.upcast()
}
