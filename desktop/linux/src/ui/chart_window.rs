//! Charts in windows of their own, up to twelve. They are remembered with
//! their market, timeframe, look and size, and open again next time. The
//! desktop decides where a window sits: GTK has no way to ask or to say.

use adw::prelude::*;
use gtk::glib;
use gtk4 as gtk;
use libadwaita as adw;
use std::cell::RefCell;
use std::rc::Rc;

use super::app::{app, watch};
use super::chart_page::{watch_all, Pane, Slot};
use super::kit::*;
use crate::core::chart_view::{ChartWindow, Pane as Saved, MOST_WINDOWS};

struct Open {
    id: u32,
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    title: adw::WindowTitle,
}

thread_local! {
    static OPEN: RefCell<Vec<Rc<Open>>> = const { RefCell::new(vec![]) };
}

fn all() -> Vec<Rc<Open>> {
    OPEN.with(|o| o.borrow().clone())
}

fn find(id: u32) -> Option<Rc<Open>> {
    all().into_iter().find(|o| o.id == id)
}

pub fn any() -> bool {
    !all().is_empty()
}

pub fn newest() -> Option<gtk::Window> {
    all().last().map(|o| o.window.clone().upcast())
}

/// Where a chart window says things; none for any other window.
pub fn toasts(w: &gtk::Window) -> Option<adw::ToastOverlay> {
    all()
        .into_iter()
        .find(|o| o.window.upcast_ref::<gtk::Window>() == w)
        .map(|o| o.toasts.clone())
}

/// What it is called, here and in the desktop's list of windows.
pub fn name(id: u32, words: &str) {
    if let Some(o) = find(id) {
        o.title.set_title(words);
        o.window
            .set_title(Some(&format!("{words} · {}", app().desk.brand.name)));
    }
}

/// Every window's way to close the whole app.
pub fn keys(w: &adw::ApplicationWindow) {
    let keys = gtk::ShortcutController::new();
    keys.set_scope(gtk::ShortcutScope::Global);
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>q"),
        Some(gtk::CallbackAction::new(|_, _| {
            app().quit();
            glib::Propagation::Stop
        })),
    ));
    w.add_controller(keys);
}

/// The charts that had windows when the app was last closed.
pub fn open_saved() {
    let saved = app().state.borrow().windows.clone();
    saved.iter().for_each(open);
    watch_all();
}

/// One more window, with a chart like this one.
pub fn another(like: Saved) {
    let made = {
        let a = app();
        let mut s = a.state.borrow_mut();
        if s.windows.len() >= MOST_WINDOWS {
            None
        } else {
            let id = s.windows.iter().map(|w| w.id).max().unwrap_or(0) + 1;
            let w = ChartWindow {
                id,
                pane: like,
                size: (900, 640),
                large: false,
            };
            s.windows.push(w.clone());
            Some(w)
        }
    };
    let Some(w) = made else {
        return problem(&format!("{MOST_WINDOWS} chart windows are open, which is the most the app keeps. Close one to open another."));
    };
    app().save();
    open(&w);
    watch_all();
}

fn open(w: &ChartWindow) {
    let a = app();
    let id = w.id;
    let window = adw::ApplicationWindow::builder()
        .default_width(w.size.0)
        .default_height(w.size.1)
        .maximized(w.large)
        .width_request(340)
        .height_request(320)
        .build();
    window.set_application(a.window.application().as_ref());
    let title = adw::WindowTitle::new("", "");
    let head = adw::HeaderBar::new();
    head.set_title_widget(Some(&title));
    let main = a.desk.brand.name.clone();
    head.pack_start(&named(
        button("Main window", || app().window.present()),
        &format!("Show the main {main} window"),
    ));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&head);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&view));
    window.set_content(Some(&toasts));
    keys(&window);
    OPEN.with(|o| {
        o.borrow_mut().push(Rc::new(Open {
            id,
            window: window.clone(),
            toasts,
            title,
        }))
    });

    let pane = Pane::new(Slot::Window(id));
    // The chart lives for as long as its place in the window does.
    let place = stack(0, &[&pane.root]);
    view.set_content(Some(&place));
    watch(&place, move |_, e| pane.heard(e));

    window.connect_close_request(move |_| {
        if app().leaving.get() {
            return glib::Propagation::Proceed;
        }
        // Closed by hand: it does not come back by itself.
        OPEN.with(|o| o.borrow_mut().retain(|w| w.id != id));
        app().change(|s| s.windows.retain(|w| w.id != id));
        watch_all();
        // It was the last one, and the main window was closed before it.
        if !any() && !app().window.is_visible() {
            app().quit();
        }
        glib::Propagation::Proceed
    });
    window.present();
}

pub fn close(id: u32) {
    if let Some(o) = find(id) {
        o.window.close();
    }
}

/// Writes down how large each is, as the app closes.
pub fn keep_sizes() {
    let sizes: Vec<(u32, (i32, i32), bool)> = all()
        .iter()
        .map(|o| {
            (
                o.id,
                (o.window.width(), o.window.height()),
                o.window.is_maximized(),
            )
        })
        .collect();
    let a = app();
    let mut s = a.state.borrow_mut();
    for (id, size, large) in sizes {
        if let Some(w) = s.windows.iter_mut().find(|w| w.id == id) {
            w.large = large;
            if !large && size.0 >= 300 && size.1 >= 240 {
                w.size = size;
            }
        }
    }
}
