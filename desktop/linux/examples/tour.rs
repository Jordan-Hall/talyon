//! Walks through the app against the practice hub and saves a picture of each
//! step, so every page can be looked at without anyone being contacted:
//!   cargo run --example practice_hub -- 8099
//!   KEDGE_BRAND_CONFIG=brand.json KEDGE_DESKTOP_DATA=<empty folder> \
//!     cargo run --features native-gtk --example tour -- <pictures folder> [steps file]
//! brand.json needs id, name, app_id, hub_url (http://127.0.0.1:8099) and the
//! four accent colours, as in deploy/desktop.
//!
//! A step is one line: `go /trade`, `press Buy`, `maybe OK`, `shut` (the menus), `open Edit`, `type Email = sam@example.com`,
//! `front` (a picture of the newest chart window), `window 400 600` (its size), `wait 500`, `shot name`, `size 900 700`, `dark`, `light`, `say` (what is on screen, in words).

use adw::prelude::*;
use gtk::glib;
use gtk4 as gtk;
use libadwaita as adw;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use talyon_desktop::core::chart_view::Theme;
use talyon_desktop::ui::app::{app, started};

const STEPS: &str = include_str!("tour.txt");

fn all(w: &gtk::Widget, found: &mut Vec<gtk::Widget>) {
    let mut c = w.first_child();
    while let Some(w) = c {
        if w.is_mapped() {
            found.push(w.clone());
            all(&w, found);
        }
        c = w.next_sibling();
    }
}

/// Everything on screen, the newest window or dialog first.
fn shown() -> Vec<gtk::Widget> {
    let mut found = vec![];
    for w in gtk::Window::list_toplevels()
        .into_iter()
        .rev()
        .filter(|w| w.is_mapped())
    {
        let mut here = vec![];
        all(&w, &mut here);
        found.extend(here);
    }
    for d in dialogs() {
        let mut here = vec![];
        all(d.upcast_ref(), &mut here);
        here.append(&mut found);
        found = here;
    }
    found
}

/// A question may be over any of the app's windows.
fn dialogs() -> Vec<adw::Dialog> {
    gtk::Window::list_toplevels()
        .iter()
        .filter_map(|w| w.downcast_ref::<adw::ApplicationWindow>()?.visible_dialog())
        .collect()
}

/// The chart's own window opened last.
fn newest() -> Option<adw::ApplicationWindow> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<adw::ApplicationWindow>().ok())
        .filter(|w| *w != app().window && w.is_visible())
        .last()
}

fn words_in(w: &gtk::Widget) -> String {
    if let Some(l) = w.downcast_ref::<gtk::Label>() {
        return l.text().to_string();
    }
    // A menu belongs to its button, but what it says is not the button's name.
    let (mut said, mut c) = (vec![], w.first_child());
    while let Some(k) = c {
        c = k.next_sibling();
        if k.is_mapped() && !k.is::<gtk::Popover>() {
            said.push(words_in(&k));
        }
    }
    said.retain(|s| !s.is_empty());
    said.join(" ")
}

fn press(what: &str) -> bool {
    let all = shown();
    let hit = |exact: bool| {
        all.iter().find(|w| {
            let named = w.tooltip_text().is_some_and(|t| t == what);
            let said = words_in(w);
            (w.is::<gtk::Button>()
                || w.is::<gtk::MenuButton>()
                || w.is::<gtk::CheckButton>()
                || w.is::<adw::ActionRow>())
                && w.is_sensitive()
                && (named
                    || if exact {
                        said.trim() == what
                    } else {
                        said.contains(what)
                    })
        })
    };
    let Some(w) = hit(true).or_else(|| hit(false)) else {
        return false;
    };
    if let Some(b) = w.downcast_ref::<gtk::Button>() {
        b.emit_clicked();
    } else if let Some(m) = w.downcast_ref::<gtk::MenuButton>() {
        m.popup();
    } else if let Some(c) = w.downcast_ref::<gtk::CheckButton>() {
        c.set_active(!c.is_active());
    } else {
        w.activate();
    }
    true
}

fn open(what: &str) -> bool {
    shown()
        .iter()
        .filter_map(|w| w.downcast_ref::<gtk::Expander>())
        .find(|e| !e.is_expanded() && e.label().is_some_and(|l| l.starts_with(what)))
        .map(|e| e.set_expanded(true))
        .is_some()
}

/// Presses the largest chart at one place and lets go at another, as parts of
/// its width and height: `chart 0.3 0.4 0.6 0.5`.
fn hand(what: &str) -> bool {
    let v: Vec<f64> = what.split(' ').filter_map(|n| n.parse().ok()).collect();
    let Some(area) = shown()
        .into_iter()
        .filter(|w| w.is::<gtk::DrawingArea>())
        .max_by_key(|w| w.width() * w.height())
    else {
        return false;
    };
    let all: Vec<glib::Object> = area
        .observe_controllers()
        .iter::<glib::Object>()
        .flatten()
        .collect();
    let Some(hand) = all.iter().find(|c| c.is::<gtk::GestureDrag>()) else {
        return false;
    };
    let (w, h) = (f64::from(area.width()), f64::from(area.height()));
    let by = ((v[2] - v[0]) * w, (v[3] - v[1]) * h);
    hand.emit_by_name::<()>("drag-begin", &[&(v[0] * w), &(v[1] * h)]);
    for part in 1..=4 {
        hand.emit_by_name::<()>(
            "drag-update",
            &[
                &(by.0 * f64::from(part) / 4.0),
                &(by.1 * f64::from(part) / 4.0),
            ],
        );
    }
    hand.emit_by_name::<()>("drag-end", &[&by.0, &by.1]);
    true
}

/// Drags on the chart as a mouse would: `line 1 60` takes the first line that
/// can be moved 60 pixels down, `prices 0 60` pulls on the price scale.
fn drag(what: &str) -> bool {
    let v: Vec<&str> = what.split(' ').collect();
    let (nth, by): (usize, f64) = (v[1].parse().unwrap(), v[2].parse().unwrap());
    let Some(area) = shown()
        .into_iter()
        .filter(|w| w.is::<gtk::DrawingArea>())
        .max_by_key(|w| w.width() * w.height())
    else {
        return false;
    };
    let all: Vec<glib::Object> = area
        .observe_controllers()
        .iter::<glib::Object>()
        .flatten()
        .collect();
    let Some(motion) = all.iter().find(|c| c.is::<gtk::EventControllerMotion>()) else {
        return false;
    };
    let Some(hand) = all.iter().find(|c| c.is::<gtk::GestureDrag>()) else {
        return false;
    };
    let (w, h) = (f64::from(area.width()), f64::from(area.height()));
    let from = if v[0] == "prices" {
        Some((w - 20.0, h / 2.0))
    } else {
        // Where the pointer turns into the one for moving up and down.
        let mut found = vec![];
        let mut before = false;
        for y in 2..(h * 0.7) as i32 {
            motion.emit_by_name::<()>("motion", &[&(w * 0.3), &f64::from(y)]);
            let on = area
                .cursor()
                .and_then(|c| c.name())
                .is_some_and(|n| n == "ns-resize");
            if on && !before {
                found.push(f64::from(y) + 3.0);
            }
            before = on;
        }
        println!("  lines that move: {found:?}");
        found.get(nth - 1).map(|y| (w * 0.3, *y))
    };
    let Some((x, y)) = from else { return false };
    hand.emit_by_name::<()>("drag-begin", &[&x, &y]);
    for part in 1..=6 {
        hand.emit_by_name::<()>("drag-update", &[&0.0, &(by * f64::from(part) / 6.0)]);
    }
    hand.emit_by_name::<()>("drag-end", &[&0.0, &by]);
    true
}

/// Types in the box whose name comes just before it.
fn write(label: &str, value: &str) -> bool {
    let mut near = false;
    for w in shown() {
        let row = w.downcast_ref::<adw::EntryRow>();
        if let Some(r) = row.filter(|r| r.title() == label) {
            r.set_text(value);
            return true;
        }
        if let Some(e) = w.downcast_ref::<gtk::Entry>() {
            if near || e.placeholder_text().is_some_and(|t| t == label) {
                e.set_text(value);
                return true;
            }
        }
        if let Some(l) = w.downcast_ref::<gtk::Label>() {
            near = l.text() == label;
        }
    }
    false
}

fn shot(folder: &std::path::Path, name: &str) -> Result<(), String> {
    save(
        app().window.upcast_ref(),
        &folder.join(format!("{name}.png")),
    )?;
    // A menu is a window of its own, so it is a picture of its own.
    let open = shown().into_iter().filter(|w| w.is::<gtk::Popover>());
    open.enumerate()
        .try_for_each(|(n, w)| save(&w, &folder.join(format!("{name}-menu{n}.png"))))
}

fn save(w: &gtk::Widget, to: &std::path::Path) -> Result<(), String> {
    let (width, height) = (w.width(), w.height());
    let picture = gtk::WidgetPaintable::new(Some(w));
    let drawn = || {
        let snapshot = gtk::Snapshot::new();
        picture.snapshot(&snapshot, f64::from(width), f64::from(height));
        snapshot.to_node()
    };
    // Between two frames there is nothing to take: wait for the next one.
    let node = (0..50)
        .find_map(|_| {
            drawn().or_else(|| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                while glib::MainContext::default().iteration(false) {}
                drawn()
            })
        })
        .ok_or("nothing was drawn")?;
    let r = w.native().and_then(|n| n.renderer()).ok_or("no renderer")?;
    r.render_texture(
        node,
        Some(&gtk::graphene::Rect::new(
            0.0,
            0.0,
            width as f32,
            height as f32,
        )),
    )
    .save_to_png(to)
    .map_err(|e| e.to_string())
}

fn step(line: &str, folder: &std::path::Path) -> (u64, bool) {
    let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
    let ok = match verb {
        "go" => {
            app().go(rest);
            true
        }
        "press" => press(rest),
        "drag" => drag(rest),
        "chart" => hand(rest),
        "front" => newest()
            .is_some_and(|w| save(w.upcast_ref(), &folder.join(format!("{rest}.png"))).is_ok()),
        // Only there on some computers, such as the note about a missing keyring.
        "maybe" => {
            press(rest);
            true
        }
        "shut" => {
            shown()
                .iter()
                .filter_map(|w| w.downcast_ref::<gtk::Popover>())
                .for_each(|p| p.popdown());
            true
        }
        "open" => open(rest),
        "type" => rest.split_once(" = ").is_some_and(|(k, v)| write(k, v)),
        "window" => newest().is_some_and(|w| {
            let v: Vec<i32> = rest.split(' ').filter_map(|n| n.parse().ok()).collect();
            w.set_default_size(v[0], v[1]);
            true
        }),
        "size" => {
            let v: Vec<i32> = rest.split(' ').filter_map(|n| n.parse().ok()).collect();
            app().window.set_default_size(v[0], v[1]);
            true
        }
        // What is lower at its own width than it says it can ever be.
        "heights" => {
            for w in shown().iter().filter(|w| w.width() > 0) {
                let (any, here) = (
                    w.measure(gtk::Orientation::Vertical, -1).0,
                    w.measure(
                        gtk::Orientation::Vertical,
                        w.width().max(w.measure(gtk::Orientation::Horizontal, -1).0),
                    )
                    .0,
                );
                if any > here {
                    println!(
                        "  {} {} wide: {any} for any width, {here} here. {}",
                        w.type_(),
                        w.width(),
                        words_in(w).chars().take(60).collect::<String>()
                    );
                }
            }
            true
        }
        "dark" => {
            app().change(|s| s.theme = Theme::Dark);
            app().look();
            true
        }
        "light" => {
            app().change(|s| s.theme = Theme::Light);
            app().look();
            true
        }
        "say" => {
            let all: Vec<String> = shown()
                .iter()
                .filter_map(|w| w.downcast_ref::<gtk::Label>())
                .map(|l| l.text().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            println!("  | {}", all.join("\n  | "));
            true
        }
        "shot" => match shot(folder, rest) {
            Ok(()) => true,
            Err(e) => {
                println!("  {e}");
                false
            }
        },
        "wait" => return (rest.parse().unwrap_or(500), true),
        _ => false,
    };
    (if verb == "go" { 900 } else { 250 }, ok)
}

fn main() -> glib::ExitCode {
    let mut args = std::env::args().skip(1);
    // A brand file with a mistake in it is passed over without a word. Never the real hub.
    let hub = talyon_desktop::service::brand::hub_url(&talyon_desktop::service::brand::load());
    assert!(
        hub.starts_with("http://127.0.0.1:"),
        "the tour only runs against the practice hub, not {hub}"
    );
    let folder = PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    let steps = args.next().map_or_else(
        || STEPS.to_string(),
        |f| std::fs::read_to_string(f).expect("the steps file"),
    );
    let mut lines: Vec<String> = steps
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect();
    lines.reverse();
    let (left, missed) = (Rc::new(RefCell::new(lines)), Rc::new(RefCell::new(0)));
    fn next(folder: PathBuf, left: Rc<RefCell<Vec<String>>>, missed: Rc<RefCell<i32>>, wait: u64) {
        glib::timeout_add_local_once(Duration::from_millis(wait), move || {
            if !started() {
                return next(folder, left, missed, 500);
            }
            let Some(line) = left.borrow_mut().pop() else {
                println!("done, {} steps did not work", missed.borrow());
                // Closing the window with a dialog open only closes the dialog.
                dialogs().iter().for_each(|d| d.force_close());
                return app().quit();
            };
            let (wait, ok) = step(&line, &folder);
            println!("{} {line}", if ok { "ok  " } else { "MISS" });
            if !ok {
                *missed.borrow_mut() += 1;
            }
            next(folder, left, missed, wait);
        });
    }
    next(folder, left, missed, 2500);
    // What is after the program's name here is not for GTK.
    talyon_desktop::ui::app::run_with(&["talyon-desktop"])
}
