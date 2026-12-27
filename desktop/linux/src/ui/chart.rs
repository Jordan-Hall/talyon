//! One chart as a widget: it paints what `core::scene` worked out, and turns
//! the pointer and the keyboard into moves, new prices for lines, and drawings.

use gtk::prelude::*;
use gtk::{cairo, gdk, glib, pango};
use gtk4 as gtk;
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::app::app;
use super::kit::local;
use crate::core::chart_box::ChartBox;
use crate::core::chart_view::View;
use crate::core::colours::{colours, rgb};
use crate::core::drawings::{self, time_at, Drawing, Kind, Set};
use crate::core::markets::{apply_tick, now_ms, Bar, DayLevels, Quote};
use crate::core::order_draft::at_digits;
use crate::core::scene::{build, Align, Input, LineId, Note, PriceLine, Scene, Shape, Under};
use crate::core::scripts;
use crate::core::studies::{compute, Drawn};
use crate::core::viewport::Viewport;

/// One market's drawings, which every chart of that market shares.
pub type Shared = Rc<RefCell<Set>>;

/// What a press took hold of, until it is let go.
#[derive(Clone)]
enum Hold {
    Pan,
    Price,
    Time,
    Line(LineId, bool, f64),
    Box(String, &'static str, ChartBox),
    /// The drawing as it was, and which end is held: Some(true) is the first.
    Drawing(Drawing, Option<bool>),
    Make(Drawing),
    Nothing,
}

type Pick = Box<dyn FnOnce(i64, f64)>;

struct S {
    bars: Vec<Bar>,
    tf: i64,
    digits: usize,
    view: View,
    port: Viewport,
    quote: Option<Quote>,
    drawn: Vec<Drawn>,
    /// What each script answered: (id, title, answer). Matched to the candles by time.
    scripts: Vec<(String, String, Rc<Value>)>,
    worked_out: Option<Instant>,
    stale: bool,
    set: Shared,
    /// Other members' drawings, which are only looked at.
    copied: Vec<Drawing>,
    chosen: Option<String>,
    lines: Vec<PriceLine>,
    notes: Vec<Note>,
    day: Option<DayLevels>,
    compare: Option<(String, Vec<Bar>)>,
    ranges: Vec<crate::core::price_range::PriceRange>,
    pointer: Option<(f64, f64)>,
    held: Option<String>,
    scene: Scene,
    hold: Hold,
    from: (f64, f64),
    last: (f64, f64),
    moved: bool,
    tool: Option<Kind>,
    pick: Option<Pick>,
    fresh: bool,
}

/// What the pane around it is told.
pub enum Heard {
    /// A line follows the pointer; None when it was let go of without a move.
    Dragging(LineId, Option<f64>),
    Dropped(LineId, f64),
    Pressed(LineId),
    /// A study was put somewhere.
    Placed(String, ChartBox),
    /// Drawings were added, moved or removed, or one was chosen.
    Drawings,
    /// Words go here: what they are is asked for.
    Words(i64, f64),
    /// The oldest candle is on screen: more of the past is wanted.
    Older,
    /// Whether it follows the newest candle, or its scale was set by hand.
    Moved,
    /// The other button, at this place and price.
    Menu(f64, f64, i64, f64),
}

pub struct Chart {
    pub area: gtk::DrawingArea,
    s: RefCell<S>,
    tell: RefCell<Option<Rc<dyn Fn(Heard)>>>,
}

const FONT: &str = "Sans";
pub const FULL: &str = "This market has 200 drawings, the most there can be. Remove one first.";

impl Chart {
    pub fn new() -> Rc<Self> {
        let area = gtk::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .focusable(true)
            .width_request(260)
            .height_request(130)
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        let me = Rc::new(Self {
            area: area.clone(),
            s: RefCell::new(S {
                bars: vec![],
                tf: 900,
                digits: 2,
                view: View::default(),
                port: Viewport::default(),
                quote: None,
                drawn: vec![],
                scripts: vec![],
                worked_out: None,
                stale: true,
                set: Shared::default(),
                copied: vec![],
                chosen: None,
                lines: vec![],
                notes: vec![],
                day: None,
                compare: None,
                ranges: Vec::new(),
                pointer: None,
                held: None,
                scene: Scene::default(),
                hold: Hold::Nothing,
                from: (0.0, 0.0),
                last: (0.0, 0.0),
                moved: false,
                tool: None,
                pick: None,
                fresh: true,
            }),
            tell: RefCell::new(None),
        });
        let c = Rc::downgrade(&me);
        area.set_draw_func(move |_, cr, w, h| {
            if let Some(c) = c.upgrade() {
                c.draw(cr, f64::from(w), f64::from(h));
            }
        });
        me.listen();
        // The time left on the candle, and a price that has gone old.
        let c = Rc::downgrade(&me);
        glib::timeout_add_seconds_local(1, move || match c.upgrade() {
            Some(c) => {
                if c.area.is_mapped() {
                    c.area.queue_draw();
                }
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        me
    }

    pub fn on(&self, f: impl Fn(Heard) + 'static) {
        self.tell.replace(Some(Rc::new(f)));
    }

    fn tell(&self, h: Heard) {
        let f = self.tell.borrow().clone();
        if let Some(f) = f {
            f(h);
        }
    }

    fn redraw(&self) {
        self.area.queue_draw();
    }

    // ---- what it shows ------------------------------------------------------

    /// The candles, whole. `start` shows them from the newest again.
    pub fn set_bars(&self, bars: Vec<Bar>, tf: i64, digits: usize, start: bool) {
        let mut s = self.s.borrow_mut();
        let was = s.bars.len();
        (s.bars, s.tf, s.digits, s.stale, s.worked_out) = (bars, tf, digits, true, None);
        if start {
            s.fresh = true;
        } else {
            let n = s.bars.len();
            // What is on screen stays where it is when it was scrolled back.
            if !s.port.follow {
                s.port.first += n as f64 - was as f64;
            }
            s.port.bars_changed(n);
        }
        drop(s);
        self.redraw();
    }

    pub fn add_older(&self, mut older: Vec<Bar>) {
        let mut s = self.s.borrow_mut();
        let Some(first) = s.bars.first().map(|b| b.time) else {
            return;
        };
        older.retain(|b| b.time < first);
        s.port.first += older.len() as f64;
        older.append(&mut s.bars);
        s.bars = older;
        s.stale = true;
        s.worked_out = None;
        drop(s);
        self.redraw();
    }

    pub fn bars(&self) -> Vec<Bar> {
        self.s.borrow().bars.clone()
    }

    pub fn first_time(&self) -> Option<i64> {
        self.s.borrow().bars.first().map(|b| b.time)
    }

    pub fn set_quote(&self, q: Option<Quote>, tick: bool) {
        let mut s = self.s.borrow_mut();
        if let Some(q) = q.as_ref().filter(|_| tick) {
            let tf = s.tf;
            let n = s.bars.len();
            if n > 0 {
                apply_tick(&mut s.bars, tf, q.bid, q.updated_ms);
                let now = s.bars.len();
                if now != n {
                    s.port.bars_changed(now);
                }
                s.stale = true;
            }
        }
        s.quote = q;
        drop(s);
        self.redraw();
    }

    pub fn set_view(&self, v: &View) {
        let mut s = self.s.borrow_mut();
        if s.view.drawn() != v.drawn() || s.view.settings != v.settings {
            s.stale = true;
            s.worked_out = None;
        }
        s.view = v.clone();
        if s.held.as_ref().is_some_and(|k| {
            if k == "volume" {
                v.volume != "bottom"
            } else {
                !v.boxes.contains_key(k)
            }
        }) {
            s.held = None;
        }
        drop(s);
        self.redraw();
    }

    pub fn set_scripts(&self, all: Vec<(String, String, Rc<Value>)>) {
        {
            let mut s = self.s.borrow_mut();
            s.scripts = all;
            s.stale = true;
            s.worked_out = None;
        }
        self.redraw();
    }

    pub fn keep_in_sight(&self, prices: Vec<f64>) {
        self.s.borrow_mut().port.seen = prices;
        self.redraw();
    }

    pub fn set_lines(&self, l: Vec<PriceLine>) {
        if self.s.borrow().lines != l {
            self.s.borrow_mut().lines = l;
            self.redraw();
        }
    }

    pub fn set_notes(&self, n: Vec<Note>) {
        self.s.borrow_mut().notes = n;
        self.redraw();
    }

    /// Has these candles on screen, which may run past either end.
    pub fn frame(&self, from: f64, to: f64) {
        let mut s = self.s.borrow_mut();
        s.fresh = false;
        s.port.follow = false;
        s.port.visible = (to - from + 1.0).max(10.0);
        s.port.first = from;
        drop(s);
        self.redraw();
    }

    pub fn set_day(&self, d: Option<DayLevels>) {
        self.s.borrow_mut().day = d;
        self.redraw();
    }

    pub fn set_compare(&self, c: Option<(String, Vec<Bar>)>) {
        self.s.borrow_mut().compare = c;
        self.redraw();
    }

    pub fn set_ranges(&self, r: Vec<crate::core::price_range::PriceRange>) {
        self.s.borrow_mut().ranges = r;
        self.redraw();
    }

    pub fn set_copied(&self, d: Vec<Drawing>) {
        if self.s.borrow().copied != d {
            self.s.borrow_mut().copied = d;
            self.redraw();
        }
    }

    /// Whether a drawing is in hand, so nothing else may change them now.
    pub fn drawing(&self) -> bool {
        matches!(self.s.borrow().hold, Hold::Drawing(..) | Hold::Make(_))
    }

    pub fn set_drawings(&self, d: Shared) {
        let mut s = self.s.borrow_mut();
        s.set = d;
        s.chosen = None;
        drop(s);
        self.redraw();
    }

    pub fn drawings<R>(&self, f: impl FnOnce(&mut Set) -> R) -> R {
        let set = self.s.borrow().set.clone();
        let r = f(&mut set.borrow_mut());
        self.redraw();
        r
    }

    pub fn chosen(&self) -> Option<Drawing> {
        let s = self.s.borrow();
        let set = s.set.borrow();
        set.items
            .iter()
            .find(|d| Some(&d.id) == s.chosen.as_ref())
            .cloned()
    }

    /// Puts words on it, picked, as if they had just been drawn.
    pub fn add_words(&self, t: i64, p: f64, words: String) -> bool {
        let d = Drawing {
            words,
            ..Drawing::new(Kind::Text, t, p)
        };
        let id = d.id.clone();
        let room = self.drawings(|s| s.add(d));
        if room {
            self.s.borrow_mut().chosen = Some(id);
        }
        self.tell(Heard::Drawings);
        room
    }

    /// The tool in hand; None moves the chart.
    pub fn set_tool(&self, t: Option<Kind>) {
        let mut s = self.s.borrow_mut();
        (s.tool, s.pick, s.chosen) = (t, None, None);
        drop(s);
        self.area.set_cursor_from_name(t.map(|_| "crosshair"));
        self.redraw();
    }

    pub fn tool(&self) -> Option<Kind> {
        self.s.borrow().tool
    }

    /// The next press on the candles gives its time and price, and nothing else.
    pub fn pick(&self, f: impl FnOnce(i64, f64) + 'static) {
        self.s.borrow_mut().pick = Some(Box::new(f));
        self.area.set_cursor_from_name(Some("crosshair"));
    }

    pub fn stop_picking(&self) -> bool {
        self.area.set_cursor_from_name(None);
        self.s.borrow_mut().pick.take().is_some()
    }

    pub fn follows(&self) -> bool {
        self.s.borrow().port.follow
    }

    pub fn by_hand(&self) -> bool {
        self.s.borrow().port.hand.is_some()
    }

    pub fn latest(&self) {
        let mut s = self.s.borrow_mut();
        let n = s.bars.len();
        s.port.go_to_latest(n);
        drop(s);
        self.redraw();
        self.tell(Heard::Moved);
    }

    pub fn fit(&self) {
        self.s.borrow_mut().port.hand = None;
        self.redraw();
        self.tell(Heard::Moved);
    }

    /// Shows these candles, with some room on either side.
    pub fn show_range(&self, from: usize, to: usize) {
        let mut s = self.s.borrow_mut();
        let room = ((to - from) as f64 * 0.35).max(8.0);
        s.fresh = false;
        s.port.follow = false;
        s.port.visible = (to as f64 - from as f64 + 2.0 * room).max(24.0);
        s.port.first = from as f64 - room;
        drop(s);
        self.redraw();
    }

    // ---- what a place on it means -------------------------------------------

    /// The price at a height, when that is over the candles.
    pub fn price_at(&self, x: f64, y: f64) -> Option<f64> {
        let s = self.s.borrow();
        s.scene
            .plot
            .has(x, y)
            .then(|| s.scene.scale.map(|k| at_digits(k.price(y), s.digits)))
            .flatten()
            .filter(|p| *p > 0.0)
    }

    /// How far down the candles a price is: 0 at the top, 1 at the bottom.
    pub fn fraction(&self, price: f64) -> Option<f64> {
        let s = self.s.borrow();
        s.scene.scale.map(|k| k.y(price) / s.scene.plot.h.max(1.0))
    }

    /// How much price it shows from top to bottom.
    pub fn span(&self) -> f64 {
        self.s.borrow().scene.scale.map_or(0.0, |k| k.max - k.min)
    }

    pub fn digits(&self) -> usize {
        self.s.borrow().digits
    }

    fn anchor(&self, x: f64, y: f64) -> (i64, f64) {
        let s = self.s.borrow();
        let i = s.port.index_at(x, s.scene.plot.w).floor();
        let price = s
            .scene
            .scale
            .map_or(0.0, |k| k.price(y.clamp(0.0, s.scene.plot.h)));
        (time_at(&s.bars, i, s.tf), at_digits(price, s.digits))
    }

    // ---- the pointer --------------------------------------------------------

    fn listen(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        let c = Rc::downgrade(self);
        drag.connect_drag_begin(move |_, x, y| {
            if let Some(c) = c.upgrade() {
                c.area.grab_focus();
                c.press(x, y);
            }
        });
        let c = Rc::downgrade(self);
        drag.connect_drag_update(move |_, dx, dy| {
            if let Some(c) = c.upgrade() {
                let (x, y) = c.s.borrow().from;
                c.drag(x + dx, y + dy);
            }
        });
        let c = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(c) = c.upgrade() {
                c.release();
            }
        });
        let c = Rc::downgrade(self);
        drag.connect_cancel(move |_, _| {
            if let Some(c) = c.upgrade() {
                c.let_go();
            }
        });
        self.area.add_controller(drag);

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let c = Rc::downgrade(self);
        click.connect_released(move |_, n, x, y| {
            let Some(c) = c.upgrade().filter(|_| n == 2) else {
                return;
            };
            let under = c.s.borrow().scene.under(x, y, None);
            match under {
                // Twice on a scale puts it back as it was.
                Under::PriceAxis => c.fit(),
                Under::TimeAxis => {
                    let mut s = c.s.borrow_mut();
                    let (n, w) = (s.bars.len(), s.scene.plot.w);
                    s.port.reset(n, w);
                    drop(s);
                    c.redraw();
                    c.tell(Heard::Moved);
                }
                _ => {}
            }
        });
        self.area.add_controller(click);

        let other = gtk::GestureClick::new();
        other.set_button(gdk::BUTTON_SECONDARY);
        let c = Rc::downgrade(self);
        other.connect_pressed(move |_, _, x, y| {
            let Some(c) = c.upgrade() else { return };
            if let Some(p) = c.price_at(x, y) {
                let (t, _) = c.anchor(x, y);
                c.tell(Heard::Menu(x, y, t, p));
            }
        });
        self.area.add_controller(other);

        let motion = gtk::EventControllerMotion::new();
        let c = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            let Some(c) = c.upgrade() else { return };
            let cursor = {
                let mut s = c.s.borrow_mut();
                if s.pointer == Some((x, y)) {
                    return;
                }
                s.pointer = Some((x, y));
                if s.tool.is_some() || s.pick.is_some() || !matches!(s.hold, Hold::Nothing) {
                    None
                } else {
                    Some(cursor(&s.scene.under(x, y, s.held.as_deref())))
                }
            };
            if let Some(name) = cursor {
                c.area.set_cursor_from_name(name);
            }
            c.redraw();
        });
        let c = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            if let Some(c) = c.upgrade() {
                c.s.borrow_mut().pointer = None;
                c.redraw();
            }
        });
        self.area.add_controller(motion);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let c = Rc::downgrade(self);
        scroll.connect_scroll(move |e, dx, dy| {
            let Some(c) = c.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let sideways = dx != 0.0
                || e.current_event_state()
                    .contains(gdk::ModifierType::SHIFT_MASK);
            {
                let mut s = c.s.borrow_mut();
                let (n, w) = (s.bars.len(), s.scene.plot.w);
                if sideways {
                    let by = if dx != 0.0 { dx } else { dy };
                    s.port.pan(-by * 40.0, w, n);
                } else {
                    let at = s.pointer.map_or(w, |p| p.0.min(w));
                    s.port.zoom((-dy * 0.12).exp(), at, w, n);
                }
            }
            c.moved();
            glib::Propagation::Stop
        });
        self.area.add_controller(scroll);

        let zoom = gtk::GestureZoom::new();
        let c = Rc::downgrade(self);
        let before = std::cell::Cell::new(1.0);
        zoom.connect_scale_changed(move |g, scale| {
            let Some(c) = c.upgrade() else { return };
            let was = if g.device().is_some() {
                before.replace(scale)
            } else {
                1.0
            };
            let at = g.bounding_box_center().map_or(0.0, |p| p.0);
            {
                let mut s = c.s.borrow_mut();
                let (n, w) = (s.bars.len(), s.scene.plot.w);
                s.port.zoom((scale / was).clamp(0.5, 2.0), at, w, n);
            }
            c.moved();
        });
        self.area.add_controller(zoom);

        let keys = gtk::EventControllerKey::new();
        let c = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| {
            match c.upgrade().filter(|c| c.key(key, mods)) {
                Some(_) => glib::Propagation::Stop,
                None => glib::Propagation::Proceed,
            }
        });
        self.area.add_controller(keys);
    }

    fn moved(&self) {
        self.redraw();
        self.tell(Heard::Moved);
        if self.s.borrow().port.first < 20.0 {
            self.tell(Heard::Older);
        }
    }

    fn press(&self, x: f64, y: f64) {
        let mut s = self.s.borrow_mut();
        (s.from, s.last, s.moved) = ((x, y), (x, y), false);
        if s.bars.is_empty() || s.scene.scale.is_none() {
            s.hold = Hold::Nothing;
            return;
        }
        let over = s.scene.plot.has(x, y);
        if let Some(kind) = s.tool.filter(|_| over) {
            drop(s);
            let (t, p) = self.anchor(x, y);
            if kind == Kind::Text {
                self.s.borrow_mut().hold = Hold::Nothing;
                self.set_tool(None);
                return self.tell(Heard::Words(t, p));
            }
            self.s.borrow_mut().hold = Hold::Make(Drawing::new(kind, t, p));
            return self.redraw();
        }
        if over {
            if let Some(f) = s.pick.take() {
                s.hold = Hold::Nothing;
                drop(s);
                self.area.set_cursor_from_name(None);
                let (t, p) = self.anchor(x, y);
                return f(t, p);
            }
        }
        let under = s.scene.under(x, y, s.held.as_deref());
        let was = s.chosen.clone();
        s.chosen = None;
        let key = if let Under::Box(k, _) = &under {
            Some(k.clone())
        } else {
            None
        };
        s.held = key;
        s.hold = match under {
            Under::PriceAxis => Hold::Price,
            Under::TimeAxis => Hold::Time,
            Under::Line(id, drags) => {
                let price = s.lines.iter().find(|l| l.id == id).map_or(0.0, |l| l.price);
                Hold::Line(id, drags, price)
            }
            Under::Box(k, grip) => {
                let b = s
                    .scene
                    .boxes
                    .iter()
                    .find(|b| b.0 == k)
                    .map_or(ChartBox::VOLUME, |b| b.1);
                Hold::Box(k, grip, b)
            }
            Under::Plot => {
                let (w, scale) = (s.scene.plot.w, s.scene.scale.expect("checked above"));
                let half = s.port.bar_width(w) / 2.0;
                let at = |t: i64| s.port.x_of(drawings::index_of(&s.bars, t, s.tf), w) + half;
                let hit = if s.view.shows("drawings") {
                    drawings::hit(&s.set.borrow().items, at, |p| scale.y(p), x, y)
                } else {
                    None
                };
                let hit = hit.map(|i| s.set.borrow().items[i].clone());
                match hit {
                    Some(d) => {
                        let near = |t: i64, p: f64| {
                            (at(t) - x).abs() <= 9.0 && (scale.y(p) - y).abs() <= 9.0
                        };
                        let end = if d.kind.one_point() {
                            None
                        } else if near(d.t1, d.p1) {
                            Some(true)
                        } else if near(d.t2, d.p2) {
                            Some(false)
                        } else {
                            None
                        };
                        s.chosen = Some(d.id.clone());
                        Hold::Drawing(d, end)
                    }
                    None => Hold::Pan,
                }
            }
            Under::Pane(_) => Hold::Pan,
            Under::Nothing => Hold::Nothing,
        };
        let changed = was != s.chosen;
        drop(s);
        if changed {
            self.tell(Heard::Drawings);
        }
        self.redraw();
    }

    fn drag(&self, x: f64, y: f64) {
        let (hold, from, last, moved) = {
            let s = self.s.borrow();
            (s.hold.clone(), s.from, s.last, s.moved)
        };
        if !moved && (x - from.0).abs() < 3.0 && (y - from.1).abs() < 3.0 {
            return;
        }
        {
            let mut s = self.s.borrow_mut();
            s.moved = true;
            s.last = (x, y);
            s.pointer = Some((x, y));
        }
        let (dx, dy) = (x - last.0, y - last.1);
        match hold {
            Hold::Pan => {
                let mut s = self.s.borrow_mut();
                let (n, w, h, log) = (s.bars.len(), s.scene.plot.w, s.scene.plot.h, s.view.log);
                s.port.pan(dx, w, n);
                // A price window set by hand moves up and down with the pointer too.
                s.port.pan_prices(dy, h, log);
                drop(s);
                return self.moved();
            }
            Hold::Price => {
                let mut s = self.s.borrow_mut();
                if let Some(k) = s.scene.scale {
                    let (h, log) = (s.scene.plot.h, s.view.log);
                    s.port.scale_prices(dy, h, (k.min, k.max), log);
                }
                drop(s);
                return self.moved();
            }
            Hold::Time => {
                let mut s = self.s.borrow_mut();
                let (n, w) = (s.bars.len(), s.scene.plot.w);
                s.port.scale_time(dx, w, n);
                drop(s);
                return self.moved();
            }
            Hold::Line(id, true, _) => {
                let price = self.anchor(x, y).1;
                self.s.borrow_mut().hold = Hold::Line(id.clone(), true, price);
                self.tell(Heard::Dragging(id, Some(price)));
            }
            Hold::Box(key, grip, was) => {
                let mut s = self.s.borrow_mut();
                let b = was.drag(grip, x - from.0, y - from.1, s.scene.plot.w, s.scene.plot.h);
                s.view.place(&key, Some(b));
            }
            Hold::Drawing(was, end) => {
                let (to, start) = (self.anchor(x, y), self.anchor(from.0, from.1));
                let new = match end {
                    Some(first) => was.with_end(first, to.0, to.1),
                    None => was.moved(to.0 - start.0, to.1 - start.1),
                };
                self.drawings(|s| {
                    if let Some(d) = s.items.iter_mut().find(|d| d.id == new.id) {
                        *d = new;
                    }
                });
            }
            Hold::Make(d) => {
                let (t, p) = self.anchor(x, y);
                let new = if d.kind.one_point() {
                    d.with_end(true, d.t1, p)
                } else {
                    d.with_end(false, t, p)
                };
                self.s.borrow_mut().hold = Hold::Make(new);
            }
            Hold::Line(..) | Hold::Nothing => {}
        }
        self.redraw();
    }

    fn release(&self) {
        let (hold, moved) = {
            let mut s = self.s.borrow_mut();
            (std::mem::replace(&mut s.hold, Hold::Nothing), s.moved)
        };
        match hold {
            Hold::Line(id, drags, price) => {
                if moved && drags {
                    self.tell(Heard::Dropped(id, price));
                } else {
                    self.tell(Heard::Pressed(id));
                }
            }
            Hold::Box(key, ..) if moved => {
                let b = {
                    let s = self.s.borrow();
                    if key == "volume" {
                        s.view.volume_box
                    } else {
                        s.view.boxes.get(&key).copied()
                    }
                };
                if let Some(b) = b {
                    self.tell(Heard::Placed(key, b));
                }
            }
            Hold::Drawing(was, _) if moved => {
                self.drawings(|set| {
                    // Put back first, so undo returns to where it was.
                    let new = set.items.iter().find(|d| d.id == was.id).cloned();
                    if let Some(d) = set.items.iter_mut().find(|d| d.id == was.id) {
                        *d = was;
                    }
                    if let Some(new) = new {
                        set.replace(new);
                    }
                });
                self.tell(Heard::Drawings);
            }
            Hold::Make(d) => {
                // A press without a drag makes nothing, except a level, which needs only one point.
                if d.kind.one_point() || d.t1 != d.t2 || d.p1 != d.p2 {
                    let id = d.id.clone();
                    let room = self.drawings(|s| s.add(d));
                    self.set_tool(None);
                    if room {
                        self.s.borrow_mut().chosen = Some(id);
                    } else {
                        super::kit::problem(FULL);
                    }
                }
                self.tell(Heard::Drawings);
            }
            _ => {}
        }
        self.redraw();
    }

    fn let_go(&self) {
        let (hold, moved) = {
            let mut s = self.s.borrow_mut();
            (std::mem::replace(&mut s.hold, Hold::Nothing), s.moved)
        };
        match hold {
            Hold::Line(id, true, _) if moved => self.tell(Heard::Dragging(id, None)),
            Hold::Box(key, _, was) if moved => self.s.borrow_mut().view.place(&key, Some(was)),
            Hold::Drawing(was, _) if moved => {
                self.drawings(|s| {
                    if let Some(d) = s.items.iter_mut().find(|d| d.id == was.id) {
                        *d = was;
                    }
                });
            }
            _ => {}
        }
        self.redraw();
    }

    // ---- the keyboard -------------------------------------------------------

    fn key(&self, key: gdk::Key, mods: gdk::ModifierType) -> bool {
        let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
        if mods.contains(gdk::ModifierType::CONTROL_MASK) {
            let did = match key {
                gdk::Key::z => self.drawings(|s| s.can_undo().then(|| s.undo())),
                gdk::Key::y | gdk::Key::Z => self.drawings(|s| s.can_redo().then(|| s.redo())),
                _ => return false,
            };
            if did.is_some() {
                self.tell(Heard::Drawings);
            }
            return true;
        }
        let step = match key {
            gdk::Key::Left => (-1.0, 0.0),
            gdk::Key::Right => (1.0, 0.0),
            gdk::Key::Up => (0.0, -1.0),
            gdk::Key::Down => (0.0, 1.0),
            _ => (0.0, 0.0),
        };
        let held = self.s.borrow().held.clone();
        if let Some(k) = held.filter(|_| step != (0.0, 0.0)) {
            // The box in hand: arrows move it, Shift and arrows resize it.
            let b = {
                let s = self.s.borrow();
                let now = s.scene.boxes.iter().find(|b| b.0 == k).map(|b| b.1);
                now.map(|b| {
                    b.drag(
                        if shift { "se" } else { "move" },
                        step.0 * 10.0,
                        step.1 * 10.0,
                        s.scene.plot.w,
                        s.scene.plot.h,
                    )
                })
            };
            if let Some(b) = b {
                self.tell(Heard::Placed(k, b));
            }
            return true;
        }
        let mut s = self.s.borrow_mut();
        let (n, w, h) = (s.bars.len(), s.scene.plot.w, s.scene.plot.h);
        let log = s.view.log;
        match key {
            gdk::Key::Left | gdk::Key::Right => {
                s.port
                    .pan(-step.0 * if shift { w / 2.0 } else { 40.0 }, w, n)
            }
            gdk::Key::Up | gdk::Key::Down => {
                if let Some(k) = s.scene.scale {
                    s.port
                        .scale_prices(step.1 * h * 0.06, h, (k.min, k.max), log);
                }
            }
            gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => s.port.zoom(1.15, w, w, n),
            gdk::Key::minus | gdk::Key::KP_Subtract => s.port.zoom(1.0 / 1.15, w, w, n),
            gdk::Key::End => s.port.go_to_latest(n),
            gdk::Key::Escape => {
                let had = s.tool.take().is_some()
                    | s.pick.take().is_some()
                    | s.chosen.take().is_some()
                    | s.held.take().is_some();
                drop(s);
                if had {
                    self.area.set_cursor_from_name(None);
                    self.tell(Heard::Drawings);
                    self.redraw();
                }
                return had;
            }
            gdk::Key::Delete | gdk::Key::BackSpace => {
                let Some(id) = s.chosen.take() else {
                    return false;
                };
                drop(s);
                self.drawings(|s| s.remove(&id));
                self.tell(Heard::Drawings);
                self.redraw();
                return true;
            }
            _ => return false,
        }
        drop(s);
        self.moved();
        true
    }

    // ---- drawing ------------------------------------------------------------

    fn draw(&self, cr: &cairo::Context, w: f64, h: f64) {
        let mut s = self.s.borrow_mut();
        let s = &mut *s;
        if s.fresh && !s.bars.is_empty() && w > 50.0 {
            s.fresh = false;
            s.port.reset(s.bars.len(), (w - 70.0).max(50.0));
        }
        // At most about once a second while prices stream in.
        if s.stale
            && s.worked_out
                .is_none_or(|t| t.elapsed() > Duration::from_millis(900))
        {
            s.drawn = compute(&s.bars, &s.view.drawn(), &s.view.settings);
            for (id, title, answer) in &s.scripts {
                s.drawn.extend(scripts::drawn(id, title, answer, &s.bars));
            }
            s.stale = false;
            s.worked_out = Some(Instant::now());
        }
        let now = now_ms() / 1000;
        let palette = app().state.borrow().palette;
        let set = s.set.borrow();
        let items: Vec<Drawing>;
        let shown = if let Hold::Make(d) = &s.hold {
            items = set.items.iter().cloned().chain([d.clone()]).collect();
            &items
        } else {
            &set.items
        };
        let making = if let Hold::Make(d) = &s.hold {
            Some(d.id.as_str())
        } else {
            s.chosen.as_deref()
        };
        let input = Input {
            width: w,
            height: h,
            bars: &s.bars,
            tf: s.tf,
            digits: s.digits,
            view: &s.view,
            port: &s.port,
            quote: s.quote.as_ref(),
            studies: &s.drawn,
            drawings: shown,
            copied: &s.copied,
            chosen: making,
            lines: &s.lines,
            notes: &s.notes,
            day: s.day,
            compare: s.compare.as_ref().map(|c| (c.0.as_str(), c.1.as_slice())),
            ranges: &s.ranges,
            pointer: s.pointer,
            held: s.held.as_deref(),
            now,
            offset: local(now) - now,
            colours: colours(app().dark(), palette),
        };
        let scene = build(&input);
        paint(cr, &scene, &self.area.create_pango_layout(None));
        drop(set);
        s.scene = scene;
    }
}

fn cursor(u: &Under) -> Option<&'static str> {
    match u {
        Under::PriceAxis | Under::Line(_, true) => Some("ns-resize"),
        Under::TimeAxis => Some("ew-resize"),
        Under::Line(_, false) => Some("pointer"),
        Under::Box(_, grip) => Some(match *grip {
            "n" | "s" => "ns-resize",
            "e" | "w" => "ew-resize",
            "nw" | "se" => "nwse-resize",
            "ne" | "sw" => "nesw-resize",
            _ => "move",
        }),
        _ => None,
    }
}

/// Puts the shapes on a cairo surface. A shape that cannot be drawn is left out.
pub fn paint(cr: &cairo::Context, scene: &Scene, layout: &pango::Layout) {
    let ink = |c: u32, a: f64| {
        let (r, g, b) = rgb(c);
        cr.set_source_rgba(r, g, b, a);
    };
    for shape in &scene.shapes {
        match shape {
            Shape::Fill { at, colour, alpha } => {
                ink(*colour, *alpha);
                cr.rectangle(at.x, at.y, at.w, at.h);
                let _ = cr.fill();
            }
            Shape::Frame { at, colour, width } => {
                ink(*colour, 1.0);
                cr.set_line_width(*width);
                cr.rectangle(at.x, at.y, at.w, at.h);
                let _ = cr.stroke();
            }
            Shape::Path {
                points,
                colour,
                alpha,
                width,
                dash,
            } => {
                ink(*colour, *alpha);
                cr.set_line_width(*width);
                cr.set_dash(if *dash { &[5.0, 4.0] } else { &[] }, 0.0);
                for (n, (x, y)) in points.iter().enumerate() {
                    if n == 0 {
                        cr.move_to(*x, *y)
                    } else {
                        cr.line_to(*x, *y)
                    }
                }
                let _ = cr.stroke();
                cr.set_dash(&[], 0.0);
            }
            Shape::Text {
                x,
                y,
                text,
                colour,
                size,
                align,
            } => {
                let mut font = pango::FontDescription::from_string(FONT);
                font.set_absolute_size(size * f64::from(pango::SCALE));
                layout.set_font_description(Some(&font));
                layout.set_text(text);
                let (w, h) = layout.pixel_size();
                let left = match align {
                    Align::Left => *x,
                    Align::Centre => x - f64::from(w) / 2.0,
                    Align::Right => x - f64::from(w),
                };
                ink(*colour, 1.0);
                cr.move_to(left, y - f64::from(h) / 2.0);
                pangocairo::functions::show_layout(cr, layout);
            }
            Shape::Clip(r) => {
                let _ = cr.save();
                cr.rectangle(r.x, r.y, r.w, r.h);
                cr.clip();
            }
            Shape::Unclip => {
                let _ = cr.restore();
            }
        }
    }
}
