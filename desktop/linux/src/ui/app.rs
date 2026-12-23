//! The window: the side bar of places, the account in use above it, the page
//! that is open, and everything the app remembers.

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4 as gtk;
use libadwaita as adw;
use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use super::{kit::*, pages, style};
use crate::core::accounts::Link;
use crate::core::chart_view::{AppState, Theme};
use crate::core::colours::Palette;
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
    let id = if gio::Application::id_is_valid(&brand.app_id) { brand.app_id.clone() } else { "com.talyon.desktop".into() };
    let gtk_app = adw::Application::builder().application_id(id).build();
    gtk_app.connect_activate(move |a| {
        // Started again while it is open: the one window comes forward.
        if let Some(w) = a.active_window() {
            return w.present();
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
    let usual = AppState { palette: if brand.colour_blind_default { Palette::ColourBlind } else { Palette::Standard }, ..AppState::default() };
    let file = root.join("state.json");
    let state = std::fs::read_to_string(&file).map_or_else(|_| usual.clone(), |s| AppState::read(&s, &usual));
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
    let window = adw::ApplicationWindow::builder().application(gtk_app).title(&desk.brand.name).default_width(state.window.0).default_height(state.window.1).width_request(380).height_request(460).build();
    let side = gtk::ListBox::new();
    side.add_css_class("navigation-sidebar");
    let title = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
    title.add_css_class("place-title");
    let back = named(gtk::Button::from_icon_name("go-previous-symbolic"), "Back");
    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    let host = adw::Bin::builder().vexpand(true).hexpand(true).build();
    let toasts = adw::ToastOverlay::new();
    let css = gtk::CssProvider::new();
    if let Some(d) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&d, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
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
    });
    APP.with(|a| a.set(me.clone())).unwrap_or_else(|_| unreachable!("one window"));
    me.look();
    adw::StyleManager::default().connect_dark_notify(|_| app().look());

    // The side bar: the account in use, then the places.
    let head = adw::HeaderBar::new();
    head.set_title_widget(Some(&strong(&me.desk.brand.name)));
    let left = adw::ToolbarView::new();
    left.add_top_bar(&head);
    left.set_content(Some(&stack(4, &[&super::accounts::switcher(), &gtk::ScrolledWindow::builder().vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).child(&side).build()])));
    // The page.
    let top = adw::HeaderBar::new();
    top.set_show_title(false);
    top.pack_start(&back);
    top.pack_start(&title);
    let find = named(gtk::Button::from_icon_name("system-search-symbolic"), "Find a page or a setting (Ctrl+K)");
    find.connect_clicked(|_| super::settings::finder());
    top.pack_end(&find);
    let right = adw::ToolbarView::new();
    right.add_top_bar(&top);
    let strip = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&tabs).build();
    tabs.bind_property("visible", &strip, "visible").sync_create().build();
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
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxWidth, 820.0, adw::LengthUnit::Sp));
    narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(narrow);

    let s = split.clone();
    side.connect_row_activated(move |_, row| {
        let a = app();
        let to = a.keys.borrow().get(row.index() as usize).and_then(|k| a.places().into_iter().find(|p| p.0.key == *k)).map(|p| p.1[0].to);
        if let Some(to) = to.filter(|_| !a.moving.get()) {
            a.go(to);
        }
        s.set_show_content(true);
    });
    back.connect_clicked(|_| app().back());
    let keys = gtk::ShortcutController::new();
    keys.set_scope(gtk::ShortcutScope::Global);
    for (key, f) in [("<Control>k", super::settings::finder as fn()), ("<Alt>Left", || app().back())] {
        keys.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(key),
            Some(gtk::CallbackAction::new(move |_, _| {
                f();
                glib::Propagation::Stop
            })),
        ));
    }
    window.add_controller(keys);
    window.connect_close_request(|w| {
        let a = app();
        a.state.borrow_mut().window = (w.width(), w.height());
        a.save_now();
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

    pub fn toast(&self, s: &str) {
        self.toasts.add_toast(adw::Toast::builder().title(glib::markup_escape_text(s)).timeout(5).build());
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
                let label = gtk::Label::builder().label(p.label).xalign(0.0).wrap(true).build();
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
        self.side.select_row(i.and_then(|i| self.side.row_at_index(i as i32)).as_ref());
        self.moving.set(false);
    }

    fn show_tabs(&self) {
        let here = self.here();
        let of = places::of(&here);
        let pages = of.map(|(p, _)| self.places().into_iter().find(|x| x.0.key == p.key).map(|x| x.1).unwrap_or_default()).unwrap_or_default();
        clear(&self.tabs);
        // Settings has its own front page, and one page needs no tabs.
        self.tabs.set_visible(pages.len() > 1 && of.is_some_and(|p| p.0.key != "settings"));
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
        self.here.borrow().split('?').next().unwrap_or_default().to_string()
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
        let path = if places::of(path).is_some() || path == "/settings/chart" { path } else { "/" };
        self.here.replace(if what.is_empty() { path.to_string() } else { format!("{path}?{what}") });
        self.back.set_visible(!self.trail.borrow().is_empty());
        self.title.set_text(places::of(path).map_or("Settings", |p| p.0.label));
        self.host.set_child(Some(&pages::build(path, what)));
        self.mark();
        self.show_tabs();
        self.state.borrow_mut().page = path.into();
        self.save();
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
        let Some(a) = d.active() else { return "No account in use".into() };
        match (d.now(), d.status()) {
            (Some(t), _) if a.view_only() => format!("{}, view only{}", a.kind(), if t.state.transport_up { "" } else { ", reconnecting" }),
            (Some(t), _) => format!("{} · {}", a.kind(), if t.state.armed { "● Armed" } else { "○ Disarmed" }),
            (None, Some(s)) => format!("{} · {} {}", a.kind(), s.mark(), s.title),
            _ => a.kind().into(),
        }
    }

    pub fn linked(&self) -> bool {
        self.desk.status().is_some_and(|s| s.link == Link::Connected)
    }
}

/// Icon themes have no chart, so that one is drawn: two candles.
fn icon(name: &str) -> gtk::Widget {
    if name != "chart" {
        return gtk::Image::from_icon_name(name).upcast();
    }
    let a = gtk::DrawingArea::builder().content_width(16).content_height(16).valign(gtk::Align::Center).build();
    a.set_draw_func(|a, cr, _, _| {
        let c = a.color();
        cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), c.alpha().into());
        cr.set_line_width(1.5);
        for (x, top, bottom, from, to) in [(4.5, 4.0, 15.0, 6.5, 12.5), (11.5, 1.0, 12.0, 3.5, 9.5)] {
            cr.move_to(x, top);
            cr.line_to(x, bottom);
            let _ = cr.stroke();
            cr.rectangle(x - 2.5, from, 5.0, to - from);
            let _ = cr.fill();
        }
    });
    a.upcast()
}
