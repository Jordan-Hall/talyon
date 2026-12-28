//! The few building blocks every page is made of.

use adw::prelude::*;
use gtk::glib;
use gtk4 as gtk;
use libadwaita as adw;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use super::app::{app, watch};
use crate::core::colours::Palette;
use crate::core::money;
use crate::service::desk::{Event, Trading};

/// Does something that waits, away from the thread that draws, then shows it.
pub fn work<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(T) + 'static,
) {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(f());
    });
    glib::spawn_future_local(async move {
        if let Ok(v) = rx.recv().await {
            then(v);
        }
    });
}

/// Something to do that waits: what it did, in words, or why it was not done.
pub type Job = Box<dyn FnOnce() -> Result<String, String> + Send>;

pub fn job(f: impl FnOnce() -> Result<String, String> + Send + 'static) -> Job {
    Box::new(f)
}

// ---- layout ---------------------------------------------------------------------

pub fn column(gap: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, gap)
}

pub fn stack(gap: i32, items: &[&dyn AsRef<gtk::Widget>]) -> gtk::Box {
    let b = column(gap);
    items.iter().for_each(|w| b.append(w.as_ref()));
    b
}

pub fn line(items: &[&dyn AsRef<gtk::Widget>]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    items.iter().for_each(|w| b.append(w.as_ref()));
    b
}

/// Side by side, and onto the next line when there is no room.
pub fn wrapped(items: &[&dyn AsRef<gtk::Widget>]) -> gtk::Box {
    super::columns::wrapped(8, items)
}

/// Cards side by side while there is room for them.
pub use super::columns::columns;

pub fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

/// A page's own scrolling column.
pub fn page(items: &[&dyn AsRef<gtk::Widget>]) -> gtk::Widget {
    let b = stack(16, items);
    b.set_margin_top(18);
    b.set_margin_bottom(40);
    b.set_margin_start(18);
    b.set_margin_end(18);
    let clamp = adw::Clamp::builder().maximum_size(980).child(&b).build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build()
        .upcast()
}

pub fn card(items: &[&dyn AsRef<gtk::Widget>]) -> gtk::Box {
    let b = stack(10, items);
    b.add_css_class("card");
    b.add_css_class("pad");
    b
}

/// Something to notice before anything else.
pub fn notice(items: &[&dyn AsRef<gtk::Widget>]) -> gtk::Box {
    let b = card(items);
    b.add_css_class("notice");
    b
}

/// Words on the left that take the room, and something on the right.
pub fn row(left: &impl IsA<gtk::Widget>, right: &[&dyn AsRef<gtk::Widget>]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    left.set_hexpand(true);
    left.set_valign(gtk::Align::Center);
    b.append(left);
    for w in right {
        w.as_ref().set_valign(gtk::Align::Center);
        // "Not working" at the end of a row stays on one line.
        if let Some(l) = w
            .as_ref()
            .downcast_ref::<gtk::Label>()
            .filter(|l| l.text().chars().count() < 28)
        {
            l.set_wrap(false);
        }
        b.append(w.as_ref());
    }
    b
}

// ---- words ----------------------------------------------------------------------

pub fn text(s: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(s)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .xalign(0.0)
        .build()
}

pub fn quiet(s: &str) -> gtk::Label {
    let l = text(s);
    l.add_css_class("dim-label");
    l
}

pub fn strong(s: &str) -> gtk::Label {
    let l = text(s);
    l.add_css_class("strong");
    l
}

pub fn heading(s: &str) -> gtk::Label {
    let l = text(s);
    l.add_css_class("title-3");
    l.set_accessible_role(gtk::AccessibleRole::Heading);
    l
}

/// A name over a quieter line.
pub fn two(title: &str, detail: &str) -> gtk::Box {
    let b = stack(2, &[&strong(title)]);
    if !detail.is_empty() {
        b.append(&quiet(detail));
    }
    b
}

/// A figure under its name. Never in the heading typeface.
pub fn figure(name: &str, value: &str) -> gtk::Box {
    let v = text(value);
    v.add_css_class("figure");
    v.set_wrap(false);
    stack(2, &[&quiet(name), &v])
}

pub fn figures(items: &[(&str, String)]) -> gtk::Box {
    let all: Vec<gtk::Box> = items
        .iter()
        .filter(|i| !i.0.is_empty())
        .map(|(n, v)| figure(n, v))
        .collect();
    super::columns::wrapped(
        28,
        &all.iter()
            .map(|b| b as &dyn AsRef<gtk::Widget>)
            .collect::<Vec<_>>(),
    )
}

/// Colours a result. Its arrow and sign say the same without the colour.
pub fn paint(l: &gtk::Label, value: f64) {
    for (class, on) in [("gain", value > 0.004), ("loss", value < -0.004)] {
        if on {
            l.add_css_class(class)
        } else {
            l.remove_css_class(class)
        }
    }
}

pub fn result(value: f64, currency: &str) -> gtk::Label {
    let l = strong(&money::words(value, currency));
    l.set_wrap(false);
    paint(&l, value);
    l
}

pub fn colour_blind() -> bool {
    app().state.borrow().palette == Palette::ColourBlind
}

/// Words that keep up with the account and the price.
pub fn live_words(l: &gtk::Label, f: impl Fn(&gtk::Label) + 'static) {
    watch(l, move |l, _| f(l));
}

// ---- pressing -------------------------------------------------------------------

pub fn button(label: &str, f: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::with_label(label);
    b.connect_clicked(move |_| f());
    b
}

pub fn primary(label: &str, f: impl Fn() + 'static) -> gtk::Button {
    let b = button(label, f);
    b.add_css_class("suggested-action");
    b
}

/// The same button with its full meaning for a screen reader and the pointer.
pub fn named(b: gtk::Button, name: &str) -> gtk::Button {
    b.set_tooltip_text(Some(name));
    b.update_property(&[gtk::accessible::Property::Label(name)]);
    b
}

pub fn usable(b: gtk::Button, on: bool) -> gtk::Button {
    b.set_sensitive(on);
    b
}

pub fn link(label: &str, f: impl Fn() + 'static) -> gtk::Button {
    let b = button(label, f);
    b.add_css_class("flat");
    b
}

pub fn go_button(label: &str, to: &str) -> gtk::Button {
    let to = to.to_string();
    button(label, move || app().go(&to))
}

/// A choice among a few, all on screen. The one chosen is ticked, not only coloured.
pub fn chips(all: &[(&str, &str)], chosen: &str, f: impl Fn(&str) + 'static) -> gtk::Box {
    let f = Rc::new(f);
    let made: Vec<gtk::Button> = all
        .iter()
        .map(|(key, label)| {
            let on = *key == chosen;
            let (f, key) = (f.clone(), key.to_string());
            let b = button(
                &if on {
                    format!("✓ {label}")
                } else {
                    label.to_string()
                },
                move || f(&key),
            );
            b.add_css_class("chip");
            if on {
                b.add_css_class("chosen");
            }
            b
        })
        .collect();
    wrapped(
        &made
            .iter()
            .map(|b| b as &dyn AsRef<gtk::Widget>)
            .collect::<Vec<_>>(),
    )
}

/// Runs a job when pressed, and says what came of it. It cannot be pressed twice.
pub fn work_button(
    label: &str,
    make: impl Fn() -> Option<Job> + 'static,
    done: impl Fn() + 'static,
) -> gtk::Button {
    work_then(label, make, move |_| done())
}

/// The same, told whether it worked.
pub fn work_then(
    label: &str,
    make: impl Fn() -> Option<Job> + 'static,
    done: impl Fn(bool) + 'static,
) -> gtk::Button {
    let b = gtk::Button::with_label(label);
    let (label, done) = (label.to_string(), Rc::new(done));
    b.connect_clicked(move |b| {
        let Some(job) = make() else { return };
        b.set_sensitive(false);
        b.set_label("Working…");
        let (b, label, done) = (b.clone(), label.clone(), done.clone());
        work(job, move |r| {
            b.set_sensitive(true);
            b.set_label(&label);
            let ok = r.is_ok();
            match r {
                Ok(s) => tell(&s),
                Err(e) => problem(&e),
            }
            done(ok);
        });
    });
    b
}

pub fn run(job: Job, done: impl FnOnce(bool) + 'static) {
    work(job, move |r| {
        let ok = r.is_ok();
        match r {
            Ok(s) => tell(&s),
            Err(e) => problem(&e),
        }
        done(ok);
    });
}

/// Said briefly at the foot of the window. A long one waits until it is read.
pub fn tell(s: &str) {
    if s.is_empty() {
        return;
    }
    if s.chars().count() > 110 || s.contains('\n') {
        return say("", s);
    }
    app().toast(s);
}

/// What went wrong stays until it has been read.
pub fn problem(s: &str) {
    say("That was not done", s);
}

fn say(title: &str, body: &str) {
    let d = adw::AlertDialog::new(Some(title).filter(|t| !t.is_empty()), Some(body));
    d.add_response("ok", "OK");
    d.present(Some(&app().front()));
}

pub fn ask(title: &str, body: &str, yes: &str, danger: bool, f: impl Fn() + 'static) {
    let d = adw::AlertDialog::new(Some(title), Some(body));
    d.add_response("no", if danger { "Leave it" } else { "Not now" });
    d.add_response("yes", yes);
    d.set_response_appearance(
        "yes",
        if danger {
            adw::ResponseAppearance::Destructive
        } else {
            adw::ResponseAppearance::Suggested
        },
    );
    // Enter never answers a question about money by itself.
    d.set_close_response("no");
    if !danger {
        d.set_default_response(Some("yes"));
    }
    d.connect_response(Some("yes"), move |_, _| f());
    d.present(Some(&app().front()));
}

/// A small form over the window. `make` says what is wrong, or what to do;
/// the form stays, with the reason in it, until that has worked.
pub fn form(
    title: &str,
    body: &impl IsA<gtk::Widget>,
    yes: &str,
    make: impl Fn() -> Result<Job, String> + 'static,
    done: impl Fn() + 'static,
) -> adw::Dialog {
    let d = adw::Dialog::builder()
        .title(title)
        .content_width(480)
        .build();
    let says = text("");
    says.add_css_class("problem");
    says.set_visible(false);
    let (no, go) = (
        gtk::Button::with_label("Cancel"),
        gtk::Button::with_label(yes),
    );
    go.add_css_class("suggested-action");
    let feet = line(&[&no, &go]);
    feet.set_halign(gtk::Align::End);
    let all = stack(14, &[body]);
    all.set_margin_top(6);
    // What went wrong and the buttons stay in sight however long the form is.
    let foot = stack(10, &[&says, &feet]);
    foot.set_margin_top(8);
    for m in [
        gtk::Box::set_margin_start,
        gtk::Box::set_margin_end,
        gtk::Box::set_margin_bottom,
    ] {
        m(&all, 18);
        m(&foot, 18);
    }
    all.set_margin_bottom(8);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.add_bottom_bar(&foot);
    view.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&all)
            .build(),
    ));
    d.set_child(Some(&view));
    let shut = d.downgrade();
    no.connect_clicked(move |_| {
        if let Some(d) = shut.upgrade() {
            d.close();
        }
    });
    let (me, yes, done) = (d.downgrade(), yes.to_string(), Rc::new(done));
    go.connect_clicked(move |go| {
        let show = |e: &str| {
            says.set_text(e);
            says.set_visible(!e.is_empty());
        };
        let job = match make() {
            Ok(j) => j,
            Err(e) => return show(&e),
        };
        show("");
        go.set_sensitive(false);
        go.set_label("Working…");
        let (go, says, me, yes, done) = (
            go.clone(),
            says.clone(),
            me.clone(),
            yes.clone(),
            done.clone(),
        );
        work(job, move |r| {
            go.set_sensitive(true);
            go.set_label(&yes);
            match r {
                Ok(s) => {
                    if let Some(d) = me.upgrade() {
                        d.close();
                    }
                    tell(&s);
                    done();
                }
                Err(e) => {
                    says.set_text(&e);
                    says.set_visible(true);
                }
            }
        });
    });
    d.present(Some(&app().front()));
    d
}

// ---- filling in -----------------------------------------------------------------

pub fn group(title: &str, about: &str) -> adw::PreferencesGroup {
    // Titles are read as markup.
    adw::PreferencesGroup::builder()
        .title(glib::markup_escape_text(title))
        .description(glib::markup_escape_text(about))
        .build()
}

pub fn entry(label: &str, value: &str) -> adw::EntryRow {
    adw::EntryRow::builder()
        .title(glib::markup_escape_text(label))
        .text(value)
        .build()
}

pub fn secret(label: &str) -> adw::PasswordEntryRow {
    adw::PasswordEntryRow::builder().title(label).build()
}

/// A list to choose one from.
#[derive(Clone)]
pub struct Choice {
    pub row: adw::ComboRow,
    keys: Rc<Vec<String>>,
}

impl Choice {
    pub fn new<A: AsRef<str>, B: AsRef<str>>(label: &str, all: &[(A, B)], chosen: &str) -> Self {
        let names: Vec<&str> = all.iter().map(|a| a.1.as_ref()).collect();
        let row = adw::ComboRow::builder()
            .title(glib::markup_escape_text(label))
            .model(&gtk::StringList::new(&names))
            .build();
        let keys: Vec<String> = all.iter().map(|a| a.0.as_ref().to_string()).collect();
        row.set_selected(keys.iter().position(|k| k == chosen).unwrap_or(0) as u32);
        Self {
            row,
            keys: Rc::new(keys),
        }
    }

    pub fn get(&self) -> String {
        self.keys
            .get(self.row.selected() as usize)
            .cloned()
            .unwrap_or_default()
    }

    pub fn changed(&self, f: impl Fn(&str) + 'static) {
        let me = self.keys.clone();
        self.row.connect_selected_notify(move |r| {
            if let Some(k) = me.get(r.selected() as usize) {
                f(k);
            }
        });
    }
}

/// A switch that also says "On" or "Off".
#[derive(Clone)]
pub struct Toggle {
    pub row: adw::ActionRow,
    pub switch: gtk::Switch,
    quiet: Rc<Cell<bool>>,
}

impl Toggle {
    pub fn new(label: &str, about: &str, on: bool) -> Self {
        let switch = gtk::Switch::builder()
            .active(on)
            .valign(gtk::Align::Center)
            .build();
        let said = gtk::Label::new(None);
        said.add_css_class("dim-label");
        let show = move |s: &gtk::Switch, l: &gtk::Label| {
            l.set_text(if s.is_active() { "✓ On" } else { "Off" });
        };
        show(&switch, &said);
        let l = said.clone();
        switch.connect_active_notify(move |s| show(s, &l));
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(label))
            .subtitle(glib::markup_escape_text(about))
            .activatable_widget(&switch)
            .build();
        row.add_suffix(&said);
        row.add_suffix(&switch);
        Self {
            row,
            switch,
            quiet: Rc::default(),
        }
    }

    pub fn on(&self) -> bool {
        self.switch.is_active()
    }

    /// Without telling anyone.
    pub fn set(&self, on: bool) {
        self.quiet.set(true);
        self.switch.set_active(on);
        self.quiet.set(false);
    }

    pub fn changed(&self, f: impl Fn(bool) + 'static) {
        let quiet = self.quiet.clone();
        self.switch.connect_active_notify(move |s| {
            if !quiet.get() {
                f(s.is_active());
            }
        });
    }
}

/// A price or a size being typed. Emptied, it is "not entered", never zero.
#[derive(Clone)]
pub struct Figure {
    pub row: gtk::Box,
    pub entry: gtk::Entry,
    step: Rc<Cell<f64>>,
    quiet: Rc<Cell<bool>>,
}

impl Figure {
    pub fn new(label: &str, value: f64, step: f64, hint: &str) -> Self {
        let entry = gtk::Entry::builder()
            .width_chars(10)
            .max_width_chars(12)
            .input_purpose(gtk::InputPurpose::Number)
            .placeholder_text(hint)
            .build();
        let name = quiet(label);
        entry.update_property(&[gtk::accessible::Property::Label(label)]);
        let row = stack(3, &[&name, &entry]);
        let me = Self {
            row,
            entry,
            step: Rc::new(Cell::new(step)),
            quiet: Rc::default(),
        };
        me.set(value);
        let keys = gtk::EventControllerKey::new();
        let it = me.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            let by = match key {
                gtk::gdk::Key::Up => 1.0,
                gtk::gdk::Key::Down => -1.0,
                _ => return glib::Propagation::Proceed,
            };
            let Some(v) = it.get() else {
                return glib::Propagation::Proceed;
            };
            let ten = if mods.contains(gtk::gdk::ModifierType::SHIFT_MASK) {
                10.0
            } else {
                1.0
            };
            let next = ((v + by * it.step.get() * ten) * 1e8).round() / 1e8;
            if next > 0.0 {
                it.entry.set_text(&money::plain(next));
            }
            glib::Propagation::Stop
        });
        me.entry.add_controller(keys);
        me
    }

    pub fn get(&self) -> Option<f64> {
        money::typed(&self.entry.text()).filter(|v| *v > 0.0)
    }

    pub fn empty(&self) -> bool {
        self.entry.text().trim().is_empty()
    }

    /// NaN for something that is not a price; 0 for none.
    pub fn or_none(&self) -> f64 {
        if self.empty() {
            0.0
        } else {
            self.get().unwrap_or(f64::NAN)
        }
    }

    pub fn step(&self, step: f64) {
        self.step.set(step);
    }

    /// What was typed stays as typed while it means the same number.
    pub fn set(&self, v: f64) {
        let good = v.is_finite() && v > 0.0;
        if good && self.get() == Some(v)
            || !good && (self.get().is_none() && (self.entry.has_focus() || self.empty()))
        {
            return;
        }
        self.quiet.set(true);
        self.entry
            .set_text(&if good { money::plain(v) } else { String::new() });
        self.entry.set_position(-1);
        self.quiet.set(false);
    }

    pub fn changed(&self, f: impl Fn(f64) + 'static) {
        let me = self.clone();
        self.entry.connect_changed(move |_| {
            if !me.quiet.get() {
                f(me.or_none());
            }
        });
    }
}

/// A short list to choose from, with its name over it.
pub fn pick<A: AsRef<str>, B: AsRef<str>>(
    label: &str,
    all: &[(A, B)],
    chosen: &str,
    f: impl Fn(&str) + 'static,
) -> gtk::Box {
    let names: Vec<&str> = all.iter().map(|a| a.1.as_ref()).collect();
    let keys: Vec<String> = all.iter().map(|a| a.0.as_ref().to_string()).collect();
    let d = gtk::DropDown::from_strings(&names);
    d.set_selected(keys.iter().position(|k| k == chosen).unwrap_or(0) as u32);
    d.update_property(&[gtk::accessible::Property::Label(label)]);
    d.connect_selected_notify(move |d| {
        if let Some(k) = keys.get(d.selected() as usize) {
            f(k);
        }
    });
    stack(4, &[&quiet(label), &d])
}

/// A box to type in, with its name over it.
pub fn field(label: &str, value: &str, hint: &str, wide: i32) -> (gtk::Box, gtk::Entry) {
    let e = gtk::Entry::builder()
        .text(value)
        .placeholder_text(hint)
        .width_chars(wide)
        .build();
    e.update_property(&[gtk::accessible::Property::Label(label)]);
    (stack(4, &[&quiet(label), &e]), e)
}

/// Room to write more than a line, with its name over it.
pub fn writing(label: &str, value: &str, high: i32) -> (gtk::Box, gtk::TextView) {
    let v = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(8)
        .right_margin(8)
        .build();
    v.buffer().set_text(value);
    v.update_property(&[gtk::accessible::Property::Label(label)]);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(high)
        .child(&v)
        .build();
    let frame = gtk::Frame::builder().child(&scroll).build();
    (stack(4, &[&quiet(label), &frame]), v)
}

pub fn written(v: &gtk::TextView) -> String {
    let b = v.buffer();
    b.text(&b.start_iter(), &b.end_iter(), false).to_string()
}

/// Opens to show more, which is only made once it is asked for.
pub fn fold(title: &str, build: impl Fn() -> gtk::Widget + 'static) -> gtk::Expander {
    let e = gtk::Expander::new(Some(title));
    e.connect_expanded_notify(move |e| {
        if e.is_expanded() && e.child().is_none() {
            let b = column(8);
            b.set_margin_top(10);
            b.append(&build());
            e.set_child(Some(&b));
        }
    });
    e
}

/// Makes the contents of its place again, once what was pressed in it has
/// finished. It does not keep that place alive.
#[derive(Clone)]
pub struct Again {
    host: glib::WeakRef<gtk::Box>,
    build: Rc<dyn Fn(&Again) -> gtk::Widget>,
}

impl Again {
    pub fn draw(&self) {
        let me = self.clone();
        glib::idle_add_local_once(move || {
            if let Some(host) = me.host.upgrade() {
                let new = (me.build)(&me);
                clear(&host);
                host.append(&new);
            }
        });
    }
}

pub fn redrawn(build: impl Fn(&Again) -> gtk::Widget + 'static) -> gtk::Box {
    let host = column(0);
    let a = Again {
        host: host.downgrade(),
        build: Rc::new(build),
    };
    host.append(&(a.build)(&a));
    host
}

/// Rows a page at a time: each press adds the next lot under the last.
pub fn by_page<T: 'static>(
    all: Vec<T>,
    each: usize,
    more: &str,
    show: impl Fn(&T, &gtk::Box) + 'static,
) -> gtk::Box {
    let (list, foot) = (column(10), column(0));
    let host = stack(10, &[&list, &foot]);
    let at = Rc::new(Cell::new(0));
    let next = {
        let (list, foot, more) = (list.downgrade(), foot.downgrade(), more.to_string());
        let button = gtk::Button::with_label(&more);
        button.set_halign(gtk::Align::Start);
        let fill = Rc::new(move || {
            let (Some(list), Some(foot)) = (list.upgrade(), foot.upgrade()) else {
                return;
            };
            let from = at.get();
            all.iter()
                .skip(from)
                .take(each)
                .for_each(|t| show(t, &list));
            at.set(from + each);
            foot.set_visible(from + each < all.len());
        });
        let f = fill.clone();
        button.connect_clicked(move |_| f());
        if let Some(foot) = host.last_child().and_downcast::<gtk::Box>() {
            foot.append(&button);
        }
        fill
    };
    next();
    host
}

/// Does something now and then, for as long as `w` is there and on screen.
pub fn every(seconds: u32, w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let w = w.downgrade();
    glib::timeout_add_seconds_local(seconds, move || match w.upgrade() {
        Some(w) => {
            if w.is_mapped() {
                f();
            }
            glib::ControlFlow::Continue
        }
        None => glib::ControlFlow::Break,
    });
}

/// Something slow, shown in `place` once it has come. What was there before
/// goes, and so does an older answer that comes in late.
pub fn into_place<T: Send + 'static>(
    place: &gtk::Box,
    waiting: &str,
    get: impl FnOnce() -> Result<T, String> + Send + 'static,
    show: impl FnOnce(T) -> gtk::Widget + 'static,
) {
    clear(place);
    let wait = quiet(waiting);
    place.append(&wait);
    let (place, wait) = (place.downgrade(), wait.downgrade());
    work(get, move |r| {
        let (Some(place), Some(wait)) = (place.upgrade(), wait.upgrade()) else {
            return;
        };
        if wait.parent().as_ref() != Some(place.upcast_ref()) {
            return;
        }
        clear(&place);
        place.append(&match r {
            Ok(v) => show(v),
            Err(e) => notice(&[&text(&format!("▲ {e}"))]).upcast(),
        });
    });
}

/// Boxes to tick, each on its own.
pub fn ticks<A: AsRef<str>, B: AsRef<str>>(
    title: &str,
    all: &[(A, B)],
    on: &[String],
    f: impl Fn(Vec<String>) + 'static,
) -> gtk::Box {
    let (chosen, f) = (Rc::new(RefCell::new(on.to_vec())), Rc::new(f));
    let boxes = wrapped(&[]);
    for (key, words) in all {
        let key = key.as_ref().to_string();
        let c = gtk::CheckButton::builder()
            .label(words.as_ref())
            .active(on.contains(&key))
            .build();
        let (chosen, f) = (chosen.clone(), f.clone());
        c.connect_toggled(move |c| {
            let now = {
                let mut v = chosen.borrow_mut();
                v.retain(|k| *k != key);
                if c.is_active() {
                    v.push(key.clone());
                }
                v.clone()
            };
            f(now);
        });
        boxes.append(&c);
    }
    if title.is_empty() {
        stack(4, &[&boxes])
    } else {
        stack(4, &[&text(title), &boxes])
    }
}

/// The rest of what can be done with one thing, behind "More".
pub fn more(name: &str, items: Vec<(&str, Box<dyn Fn()>)>) -> gtk::MenuButton {
    let menu = column(0);
    let pop = gtk::Popover::builder().child(&menu).build();
    for (words, f) in items {
        let p = pop.downgrade();
        let b = button(words, move || {
            if let Some(p) = p.upgrade() {
                p.popdown();
            }
            f();
        });
        b.add_css_class("flat");
        if let Some(l) = b.child().and_downcast::<gtk::Label>() {
            l.set_xalign(0.0);
        }
        menu.append(&b);
    }
    gtk::MenuButton::builder()
        .label("More")
        .popover(&pop)
        .tooltip_text(format!("More for {name}"))
        .build()
}

/// Asks for a file to read. `kinds` are its endings, such as "json".
pub fn open_file(
    title: &str,
    what: &str,
    kinds: &[&str],
    f: impl FnOnce(std::path::PathBuf) + 'static,
) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(what));
    kinds.iter().for_each(|k| filter.add_suffix(k));
    let d = gtk::FileDialog::builder()
        .title(title)
        .default_filter(&filter)
        .build();
    d.open(
        Some(&app().front()),
        gtk::gio::Cancellable::NONE,
        move |r| {
            if let Some(p) = r.ok().and_then(|f| f.path()) {
                f(p);
            }
        },
    );
}

// ---- things that keep up --------------------------------------------------------

/// Built again only when `key` says something it shows has changed, so a
/// price that moves never takes a button away from under the pointer.
pub fn live(
    key: impl Fn() -> String + 'static,
    build: impl Fn() -> gtk::Widget + 'static,
) -> gtk::Box {
    let host = column(0);
    let last: RefCell<Option<String>> = RefCell::new(None);
    watch(&host, move |host, e| {
        if !matches!(e, Event::Changed) {
            return;
        }
        let k = key();
        if last.borrow().as_deref() != Some(&k) {
            last.replace(Some(k));
            clear(host);
            host.append(&build());
        }
    });
    host
}

pub type Reload = Rc<dyn Fn()>;

thread_local! {
    /// The newest place that shows each thing read, by what it is called.
    static NEWEST: RefCell<std::collections::HashMap<String, (gtk::glib::WeakRef<gtk::Box>, std::rc::Weak<dyn Fn()>)>> = RefCell::default();
}

/// Something read from the hub or the engine, with a word while it is on its
/// way, and a way to try again when it did not come.
pub fn loaded<T: Send + 'static>(
    what: &str,
    load: impl Fn() -> Result<T, String> + Send + Sync + 'static,
    show: impl Fn(T, &Reload) -> gtk::Widget + 'static,
) -> gtk::Widget {
    let host = column(0);
    let (load, what, named) = (Arc::new(load), what.to_string(), what.to_string());
    let again: Rc<RefCell<Option<Reload>>> = Rc::default();
    let show = Rc::new(show);
    let turn = Rc::new(Cell::new(0));
    let (weak, me) = (host.downgrade(), Rc::downgrade(&again));
    let read: Reload = Rc::new(move || {
        // A window can outlast the page it was opened from: the page that took
        // its place is the one to read again.
        let newest = NEWEST.with(|n| {
            n.borrow()
                .get(&what)
                .filter(|(h, _)| h.upgrade() != weak.upgrade())
                .and_then(|(_, r)| r.upgrade())
        });
        if let Some(newest) = newest {
            newest();
        }
        let Some(host) = weak.upgrade() else { return };
        // What is there stays until the new one has come.
        if host.first_child().is_none() {
            host.append(&quiet(&format!("Reading {what}…")));
        }
        turn.set(turn.get() + 1);
        let (mine, turn, load, show, what, weak, me) = (
            turn.get(),
            turn.clone(),
            load.clone(),
            show.clone(),
            what.clone(),
            weak.clone(),
            me.clone(),
        );
        work(
            move || load(),
            move |r| {
                let (Some(host), Some(again)) = (
                    weak.upgrade(),
                    me.upgrade().and_then(|a| a.borrow().clone()),
                ) else {
                    return;
                };
                if turn.get() != mine {
                    return;
                }
                clear(&host);
                host.append(&match r {
                    Ok(v) => show(v, &again),
                    Err(e) => {
                        let again = again.clone();
                        card(&[
                            &strong(&format!("Could not read {what}")),
                            &text(&e),
                            &wrapped(&[&button("Try again", move || again())]),
                        ])
                        .upcast()
                    }
                });
            },
        );
    });
    again.replace(Some(read.clone()));
    NEWEST.with(|n| {
        n.borrow_mut()
            .insert(named, (host.downgrade(), Rc::downgrade(&read)))
    });
    // Kept for as long as what it fills is there.
    host.connect_destroy(move |_| {
        again.replace(None);
    });
    read();
    host.upcast()
}

/// Something about the account in use: built for it once it is connected, and
/// again when another comes into use.
pub fn with_account(why: &str, build: impl Fn(&Trading) -> gtk::Widget + 'static) -> gtk::Widget {
    let why = why.to_string();
    live(
        || {
            let d = &app().desk;
            d.now().map_or_else(
                || {
                    format!(
                        "none {:?} {:?}",
                        d.active().map(|a| a.id),
                        d.status().map(|s| (s.title, s.detail))
                    )
                },
                |t| format!("on {}", t.account.id),
            )
        },
        move || match app().desk.now() {
            Some(t) => build(&t),
            None => no_account(&why).upcast(),
        },
    )
    .upcast()
}

pub fn no_account(why: &str) -> gtk::Box {
    let d = &app().desk;
    match (d.active(), d.status()) {
        (Some(a), Some(s)) => card(&[
            &heading(&format!("{} {}: {}", s.mark(), a.name, s.title)),
            &text(&s.detail),
            &wrapped(&[&go_button("Open accounts", "/settings/accounts")]),
        ]),
        _ => card(&[
            &heading("No account in use yet"),
            &text(why),
            &wrapped(&[&primary("Add an account", || {
                app().go("/settings/accounts?add")
            })]),
        ]),
    }
}

/// Something only a member sees: asks for the sign-in first.
pub fn signed_in(why: &str, build: impl Fn() -> gtk::Widget + 'static) -> gtk::Widget {
    let why = why.to_string();
    live(
        || format!("{:?}", app().desk.auth.user().map(|u| u.id)),
        move || {
            if app().desk.signed_in() {
                return build();
            }
            card(&[
                &heading("Sign in first"),
                &text(&why),
                &wrapped(&[&primary("Sign in", || super::accounts::sign_in())]),
            ])
            .upcast()
        },
    )
    .upcast()
}

/// Seconds since 1970 as this computer's own time.
pub fn local(seconds: i64) -> i64 {
    let off = glib::DateTime::from_unix_local(seconds).map_or(0, |d| d.utc_offset().as_seconds());
    seconds + off
}

pub fn when(seconds: i64) -> String {
    if seconds <= 0 {
        "—".into()
    } else {
        crate::core::clock::stamp(local(seconds))
    }
}

/// The reader's own clock, in minutes from UTC, read now: it changes twice a year while the app is open.
pub fn read_clock() -> i64 {
    let mins = glib::DateTime::now_local().map_or(0, |d| d.utc_offset().as_seconds() / 60);
    crate::core::price_range::UTC_OFFSET_MINS.store(mins, std::sync::atomic::Ordering::Relaxed);
    mins
}
