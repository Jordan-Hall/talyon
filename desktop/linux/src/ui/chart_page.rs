//! The charts: one to four of them, each with its market, timeframe, studies,
//! drawings and its own Buy and Sell. While an account is connected a chart
//! shows that account's own candles and prices, otherwise the public ones.
//! Never a mix of the two.

use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use super::accounts::app_desk;
use super::app::{app, watch};
use super::chart::{Chart, Heard, FULL};
use super::chart_menu;
use super::chart_orders::{pop, Orders};
use super::kit::*;
use crate::core::chart_view::{Pane as Saved, View, MOST_PANES};
use crate::core::clock;
use crate::core::drawings::{one_line, Kind as Tool};
use crate::core::markets::{
    day_levels, friendly, market_key, now_ms, plain as plain_symbol, same_market, seconds, spoken,
    with_symbol, Bar, TIMEFRAMES,
};
use crate::core::order_draft::{kind_at, Kind};
use crate::core::price_axis::{feed_digits, format_price};
use crate::core::scripts::KEY;
use crate::service::desk::{Event, Trading};

const BARS: i64 = 500;

#[derive(Default)]
struct S {
    /// Every candle there is while a replay shows only some of them.
    all: Vec<Bar>,
    replay: Option<i64>,
    broker: bool,
    account: String,
    load: u64,
    ok: bool,
    refresh_at: Option<Instant>,
    compare_at: Option<Instant>,
    /// The market and quarter of an hour the likely range was asked for. Empty when it is not shown.
    range_for: String,
    prev_close: f64,
    older: bool,
    first_known: bool,
    picking: String,
}

/// Which chart it is: one of those on the Chart page, or one in a window of its own.
#[derive(Clone, Copy, PartialEq)]
pub enum Slot {
    Page(usize),
    Window(u32),
}

pub struct Pane {
    me: Weak<Self>,
    pub at: Slot,
    pub chart: Rc<Chart>,
    pub orders: Rc<Orders>,
    pub root: gtk::Box,
    market: gtk::Label,
    account: gtk::Label,
    frame: gtk::Label,
    left: gtk::Label,
    price: gtk::Label,
    change: gtk::Label,
    top: gtk::Box,
    bottom: gtk::Box,
    note: gtk::Box,
    says: gtk::Label,
    stop: gtk::Button,
    replay: gtk::Box,
    play: gtk::Button,
    looks: gtk::Box,
    message: gtk::Box,
    message_text: gtk::Label,
    retry: gtk::Button,
    latest: gtk::Button,
    fit: gtk::Button,
    playing: Cell<bool>,
    pace: Cell<u32>,
    /// Counts the runs, so an old timer knows it has been replaced.
    run: Cell<u32>,
    scripts: RefCell<Scripts>,
    s: RefCell<S>,
}

/// What each script answered for the candles on this chart.
#[derive(Default)]
struct Scripts {
    answers: Vec<(super::scripts::Drawn, Rc<Value>)>,
    /// What the answers are for, without and with the latest price.
    candle: String,
    price: String,
    turn: u32,
    busy: bool,
    at: Option<Instant>,
}

thread_local! {
    static OPEN: RefCell<Vec<Weak<Pane>>> = const { RefCell::new(vec![]) };
}

/// Every chart that is open, on the page and in windows.
pub fn all_open() -> Vec<Rc<Pane>> {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        o.retain(|p| p.strong_count() > 0);
        o.iter().filter_map(Weak::upgrade).collect()
    })
}

/// Active chart's symbol, timeframe, and already-loaded live candles for zero-fetch on-device AI.
pub fn active_chart_context() -> Option<(String, String, Vec<Bar>)> {
    let first = all_open().into_iter().next()?;
    let saved = first.saved();
    let bars = first.s.borrow().all.clone();
    Some((saved.symbol, saved.timeframe, bars))
}

/// Apply structured AI chart actions (`DrawHLine`, `ClearAiDrawings`) directly onto open panes for `symbol`.
pub fn apply_ai_chart_actions(symbol: &str, actions: &[crate::core::local_ai::LocalChartAction]) {
    if actions.is_empty() {
        return;
    }
    let key = market_key(symbol);
    let now_sec = now_ms() / 1000;
    for pane in all_open() {
        if market_key(&pane.saved().symbol) != key {
            continue;
        }
        pane.chart.drawings(|set| {
            for act in actions {
                match act {
                    crate::core::local_ai::LocalChartAction::ClearAiDrawings => {
                        let ids: Vec<String> = set
                            .items
                            .iter()
                            .filter(|d| d.id.starts_with("ai-"))
                            .map(|d| d.id.clone())
                            .collect();
                        for id in ids {
                            set.remove(&id);
                        }
                    }
                    crate::core::local_ai::LocalChartAction::DrawHLine {
                        id,
                        price,
                        label,
                        colour,
                        dashed,
                    } => {
                        if price.is_finite() && *price > 0.0 {
                            let full_id = if id.starts_with("ai-") {
                                id.clone()
                            } else {
                                format!("ai-{id}")
                            };
                            set.remove(&full_id);
                            let _ = set.add(crate::core::drawings::Drawing {
                                id: full_id,
                                kind: crate::core::drawings::Kind::Horizontal,
                                t1: now_sec,
                                p1: *price,
                                t2: now_sec,
                                p2: *price,
                                colour: colour.clone(),
                                width: if *dashed { 1 } else { 2 },
                                words: one_line(label),
                            });
                        }
                    }
                }
            }
        });
        pane.keep_drawings();
        pane.chart.area.queue_draw();
    }
}

/// Has the account send prices for every chart there is.
pub fn watch_all() {
    let a = app();
    let all: Vec<String> = {
        let s = a.state.borrow();
        s.panes
            .iter()
            .chain(s.windows.iter().map(|w| &w.pane))
            .map(|p| p.symbol.clone())
            .collect()
    };
    a.desk.watch(all);
}

pub fn page() -> gtk::Widget {
    let n = app().state.borrow().panes.len();
    let side_by_side = gtk::Box::builder()
        .homogeneous(true)
        .spacing(2)
        .vexpand(true)
        .hexpand(true)
        .build();
    let panes: Vec<Rc<Pane>> = (0..n).map(|i| Pane::new(Slot::Page(i))).collect();
    // Three: the first is twice as tall. Four: the third goes under the first.
    let columns: &[&[usize]] = match n {
        1 => &[&[0]],
        2 => &[&[0], &[1]],
        3 => &[&[0], &[1, 2]],
        _ => &[&[0, 2], &[1, 3]],
    };
    for column in columns {
        let c = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .homogeneous(true)
            .spacing(2)
            .build();
        column
            .iter()
            .filter_map(|i| panes.get(*i))
            .for_each(|p| c.append(&p.root));
        side_by_side.append(&c);
    }
    watch_all();
    let held = panes;
    watch(&side_by_side, move |_, e| {
        for p in &held {
            p.heard(e);
        }
    });
    side_by_side.upcast()
}

impl Pane {
    pub fn new(at: Slot) -> Rc<Self> {
        let chart = Chart::new();
        let orders = Orders::new(&chart);
        let small = || {
            let l = gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            l.add_css_class("caption");
            l
        };
        let market = strong("");
        market.set_wrap(false);
        market.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let account = small();
        let market_button = gtk::Button::builder()
            .child(&stack(0, &[&market, &account]))
            .build();
        market_button.add_css_class("flat");
        let frame = strong("");
        let left = small();
        let frame_button = gtk::Button::builder()
            .child(&stack(0, &[&frame, &left]))
            .build();
        frame_button.add_css_class("flat");
        let price = strong("");
        price.set_wrap(false);
        let change = small();
        let (studies, draw, order, more) = (
            gtk::Button::with_label("Studies"),
            gtk::Button::with_label("Draw"),
            gtk::Button::with_label("+ Order"),
            named(
                gtk::Button::from_icon_name("view-more-symbolic"),
                "More for this chart",
            ),
        );
        let tools = super::columns::one_or_two_lines(
            &line(&[&market_button, &frame_button, &stack(0, &[&price, &change])]),
            &line(&[&studies, &draw, &order, &more]),
        );
        tools.add_css_class("bar");
        for b in [&studies, &draw, &order, &more] {
            b.set_valign(gtk::Align::Center);
        }

        let says = text("");
        says.set_wrap(false);
        let stop = gtk::Button::with_label("Stop");
        let (back, next, play, end) = (
            named(gtk::Button::with_label("‹"), "Back one candle"),
            named(gtk::Button::with_label("›"), "On one candle"),
            gtk::Button::with_label("Play"),
            gtk::Button::with_label("Stop the replay"),
        );
        let paces = gtk::DropDown::from_strings(&["1 a second", "3 a second", "10 a second"]);
        paces.update_property(&[gtk::accessible::Property::Label("How fast it plays")]);
        let replay = line(&[&back, &play, &next, &paces, &end]);
        let looks = column(0);
        let note = wrapped(&[&says, &looks, &stop, &replay]);
        note.add_css_class("chart-card");
        note.set_halign(gtk::Align::Center);
        note.set_valign(gtk::Align::Start);
        // Under the line with the candle's prices.
        note.set_margin_top(26);
        note.set_visible(false);

        let message_text = text("");
        message_text.set_justify(gtk::Justification::Center);
        message_text.set_max_width_chars(46);
        let retry = gtk::Button::with_label("Try again");
        let message = stack(10, &[&message_text, &retry]);
        message.set_halign(gtk::Align::Center);
        message.set_valign(gtk::Align::Center);
        message.add_css_class("chart-card");
        let latest = named(
            gtk::Button::from_icon_name("go-last-symbolic"),
            "Jump to the latest candle",
        );
        let fit = named(
            gtk::Button::with_label("Fit"),
            "Fit the price scale to the candles",
        );
        let jumps = line(&[&fit, &latest]);
        jumps.set_halign(gtk::Align::End);
        jumps.set_valign(gtk::Align::End);
        jumps.set_margin_end(86);
        jumps.set_margin_bottom(34);

        let over = gtk::Overlay::builder()
            .child(&chart.area)
            .vexpand(true)
            .build();
        for w in [
            message.upcast_ref::<gtk::Widget>(),
            jumps.upcast_ref(),
            orders.host.upcast_ref(),
            note.upcast_ref(),
        ] {
            over.add_overlay(w);
        }
        let (top, bottom) = (column(0), column(0));
        let root = stack(0, &[&tools, &top, &over, &bottom]);

        let me = Rc::new_cyclic(|me| Self {
            me: me.clone(),
            at,
            chart,
            orders,
            root,
            market,
            account,
            frame,
            left,
            price,
            change,
            top,
            bottom,
            note,
            says,
            stop: stop.clone(),
            replay,
            play: play.clone(),
            looks,
            message,
            message_text,
            retry: retry.clone(),
            latest: latest.clone(),
            fit: fit.clone(),
            playing: Cell::new(false),
            pace: Cell::new(1000),
            run: Cell::new(0),
            scripts: RefCell::default(),
            s: RefCell::default(),
        });
        let press = |b: &gtk::Button, f: fn(&Rc<Self>, &gtk::Button)| {
            let me = Rc::downgrade(&me);
            b.connect_clicked(move |b| {
                if let Some(me) = me.upgrade() {
                    f(&me, b);
                }
            });
        };
        press(&market_button, |m, b| m.markets(b));
        press(&frame_button, |m, b| m.frames(b));
        press(&studies, |m, b| chart_menu::studies(m, b));
        press(&draw, |m, b| chart_menu::draw(m, b));
        press(&order, |m, b| m.order_kinds(b));
        press(&more, |m, b| chart_menu::more(m, b));
        press(&stop, |m, _| m.stop_picking());
        press(&back, |m, _| m.step(-1));
        press(&next, |m, _| m.step(1));
        press(&play, |m, _| m.set_playing(!m.playing.get()));
        press(&end, |m, _| m.end_replay());
        press(&retry, |m, _| m.load(true));
        press(&latest, |m, _| m.chart.latest());
        press(&fit, |m, _| m.chart.fit());
        let w = Rc::downgrade(&me);
        paces.connect_selected_notify(move |d| {
            if let Some(m) = w.upgrade() {
                m.pace.set([1000, 333, 100][d.selected().min(2) as usize]);
                if m.playing.get() {
                    m.set_playing(true);
                }
            }
        });
        let w = Rc::downgrade(&me);
        me.chart.on(move |h| {
            if let Some(m) = w.upgrade() {
                m.on_chart(h);
            }
        });
        let w = Rc::downgrade(&me);
        glib::timeout_add_seconds_local(1, move || match w.upgrade() {
            Some(m) => {
                if m.root.is_mapped() {
                    m.clock();
                }
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        // Escape puts away the nearest thing first.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Bubble);
        let w = Rc::downgrade(&me);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(m) = w.upgrade().filter(|_| key == gtk::gdk::Key::Escape) else {
                return glib::Propagation::Proceed;
            };
            if !m.s.borrow().picking.is_empty() {
                m.stop_picking();
            } else if !m.orders.clear() {
                return glib::Propagation::Proceed;
            }
            glib::Propagation::Stop
        });
        me.root.add_controller(keys);
        OPEN.with(|o| o.borrow_mut().push(Rc::downgrade(&me)));
        me.show_view();
        me.load(true);
        me
    }

    pub fn weak(&self) -> Weak<Self> {
        self.me.clone()
    }

    // ---- what is saved ------------------------------------------------------

    pub fn saved(&self) -> Saved {
        let a = app();
        let s = a.state.borrow();
        let mine = match self.at {
            Slot::Page(i) => s.panes.get(i).cloned(),
            Slot::Window(id) => s
                .windows
                .iter()
                .find(|w| w.id == id)
                .map(|w| w.pane.clone()),
        };
        mine.unwrap_or_default()
    }

    /// Changes what is saved of it.
    pub fn edit(&self, f: impl FnOnce(&mut Saved)) {
        app().change(|s| {
            let p = match self.at {
                Slot::Page(i) => s.panes.get_mut(i),
                Slot::Window(id) => s
                    .windows
                    .iter_mut()
                    .find(|w| w.id == id)
                    .map(|w| &mut w.pane),
            };
            if let Some(p) = p {
                f(p);
            }
        });
    }

    pub fn view(&self) -> View {
        self.saved().view
    }

    /// The chart drawn another way, and kept.
    pub fn change(&self, f: impl FnOnce(&mut View)) {
        let was = self.view();
        self.edit(|p| f(&mut p.view));
        self.looks_new(&was);
    }

    /// Shows how it is drawn now, after it was drawn as `was`.
    pub fn looks_new(&self, was: &View) {
        self.show_view();
        let now = self.view();
        if now.compare != was.compare {
            self.load_compare();
        }
        if now.hidden != was.hidden {
            self.show_scripts();
        }
    }

    fn show_view(&self) {
        let p = self.saved();
        self.chart.set_view(&p.view);
        self.orders.set_market(&p.symbol);
        for (host, name) in [(&self.top, "top"), (&self.bottom, "bottom")] {
            let here = p.view.trade_bar == name;
            if !here && self.orders.bar.parent().as_ref() == Some(host.upcast_ref()) {
                host.remove(&self.orders.bar);
            }
        }
        for (host, name) in [(&self.top, "top"), (&self.bottom, "bottom")] {
            if p.view.trade_bar == name && self.orders.bar.parent().is_none() {
                host.append(&self.orders.bar);
            }
        }
        self.show_heads();
        self.orders.refresh();
    }

    fn show_heads(&self) {
        let p = self.saved();
        self.market.set_text(&with_symbol(&p.symbol));
        self.account.set_text(&match app().desk.active() {
            Some(a) => format!("{} · {}", a.name, app().account_line()),
            None => "○ No account".into(),
        });
        self.frame.set_text(&p.timeframe);
        if let Slot::Window(id) = self.at {
            super::chart_window::name(id, &format!("{}, {}", with_symbol(&p.symbol), p.timeframe));
        }
    }

    pub fn show_market(&self, symbol: &str) {
        let symbol = symbol.to_uppercase();
        self.edit(|p| p.symbol = symbol);
        watch_all();
        self.show_view();
        self.load(true);
    }

    fn show_frame(&self, tf: &str) {
        self.edit(|p| p.timeframe = tf.into());
        self.show_view();
        self.load(true);
    }

    // ---- candles and prices -------------------------------------------------

    fn load(&self, fresh: bool) {
        let p = self.saved();
        let d = app_desk();
        let broker = d.0.shows_broker();
        let account = d.0.active().map(|a| a.id).unwrap_or_default();
        let (mine, fresh) = {
            let mut s = self.s.borrow_mut();
            let fresh = fresh || s.broker != broker || broker && s.account != account;
            s.load += 1;
            (s.broker, s.account) = (broker, account);
            s.refresh_at = None;
            if fresh {
                (s.ok, s.older, s.first_known, s.prev_close) = (false, false, false, 0.0);
            }
            (s.load, fresh)
        };
        let tf = seconds(&p.timeframe);
        if fresh {
            self.leave_replay();
            self.chart.set_bars(vec![], tf, 2, true);
            self.forget_scripts();
            self.chart.set_day(None);
            self.chart.set_quote(None, false);
            self.chart.set_compare(None);
            self.chart
                .set_drawings(app().drawings_for(&market_key(&p.symbol)));
            self.show_copied();
            self.message(
                &format!(
                    "Loading {} candles{}…",
                    friendly(&p.symbol),
                    if broker { " for this account" } else { "" }
                ),
                false,
            );
            self.load_compare();
        }
        let (me, q) = (self.me.clone(), p.clone());
        work(
            move || {
                let day = std::thread::scope(|t| {
                    let days = t.spawn(|| {
                        if q.timeframe == "D1" {
                            Ok(vec![])
                        } else {
                            d.0.bars(&q.symbol, "D1", 10, None)
                        }
                    });
                    let bars = d.0.bars(&q.symbol, &q.timeframe, BARS, None);
                    (bars, days.join().unwrap_or_else(|_| Ok(vec![])))
                });
                day
            },
            move |(bars, days)| {
                let Some(m) = me.upgrade().filter(|m| m.s.borrow().load == mine) else {
                    return;
                };
                m.arrived(&p, bars, days.unwrap_or_default(), fresh);
            },
        );
    }

    fn arrived(&self, p: &Saved, bars: Result<Vec<Bar>, String>, days: Vec<Bar>, fresh: bool) {
        let name = friendly(&p.symbol);
        let whose = if self.s.borrow().broker {
            "This account"
        } else {
            "The price feed"
        };
        let again = |s: u64| Some(Instant::now() + Duration::from_secs(s));
        let mut bars = match bars {
            Ok(b) if !b.is_empty() => b,
            other => {
                let mut s = self.s.borrow_mut();
                s.refresh_at = again(if other.is_ok() { 60 } else { 15 });
                let shown = s.ok;
                drop(s);
                if !shown {
                    self.message(
                        &match other {
                            Ok(_) => format!(
                                "{whose} has no {} candles for {name} right now.",
                                p.timeframe
                            ),
                            Err(e) => {
                                format!("Could not load {name} candles. {e} Trying again shortly.")
                            }
                        },
                        true,
                    );
                }
                return;
            }
        };
        let tf = seconds(&p.timeframe);
        // Candles already here that are older than what came are kept.
        if !fresh {
            let have = if self.s.borrow().replay.is_some() {
                self.s.borrow().all.clone()
            } else {
                self.chart.bars()
            };
            let first = bars[0].time;
            let mut all: Vec<Bar> = have.into_iter().filter(|b| b.time < first).collect();
            all.append(&mut bars);
            bars = all;
        }
        let d = &app().desk;
        let broker_digits = d
            .now()
            .filter(|_| self.s.borrow().broker)
            .and_then(|on| Some(on.state.digits(&on.state.broker_symbol(&p.symbol)?)));
        let digits = broker_digits.unwrap_or_else(|| {
            feed_digits(
                &bars[bars.len().saturating_sub(200)..]
                    .iter()
                    .flat_map(|b| [b.open, b.high, b.low, b.close])
                    .collect::<Vec<_>>(),
            )
        });
        let days = if p.timeframe == "D1" {
            bars.clone()
        } else {
            days
        };
        {
            let mut s = self.s.borrow_mut();
            s.ok = true;
            // A quiet look again puts right anything the prices missed.
            s.refresh_at = again(60);
            s.prev_close = if days.len() > 1 {
                days[days.len() - 2].close
            } else {
                0.0
            };
        }
        self.chart.set_day(day_levels(&days));
        self.message.set_visible(false);
        if self.s.borrow().replay.is_some() {
            self.s.borrow_mut().all = bars;
            self.show_replay();
        } else {
            self.chart.set_bars(bars, tf, digits, fresh);
            self.chart.set_quote(d.quote(&p.symbol), true);
        }
        self.show_price();
        self.moved();
        self.orders.refresh();
    }

    fn message(&self, s: &str, retry: bool) {
        self.message_text.set_text(s);
        self.retry.set_visible(retry);
        self.message.set_visible(true);
    }

    /// The range moves with each finished 15-minute candle, and is only asked for while it is shown. It comes from the
    /// account's own broker, or not at all.
    fn load_range(&self, symbol: &str, shown: bool, now: i64) {
        let on = app().desk.now().filter(|_| shown && self.s.borrow().broker && self.s.borrow().replay.is_none());
        let wanted = on.as_ref().map_or(String::new(), |on| format!("{}|{symbol}|{}", on.account.id, now / 900));
        if self.s.borrow().range_for == wanted {
            return;
        }
        self.s.borrow_mut().range_for = wanted.clone();
        self.chart.set_ranges(vec![]);
        let Some(on) = on else { return };
        let (d, me, path) = (app_desk(), self.me.clone(), format!("/price-range?symbol={}", crate::core::json::seg(symbol)));
        work(
            move || d.0.core(&on, "GET", &path, None).map(|v| crate::core::price_range::read(&v)).unwrap_or_default(),
            move |r| {
                if let Some(m) = me.upgrade().filter(|m| m.s.borrow().range_for == wanted) {
                    m.chart.set_ranges(r);
                }
            },
        );
    }

    pub fn load_compare(&self) {
        let p = self.saved();
        let other = p.view.compare.clone();
        self.s.borrow_mut().compare_at = None;
        if other.is_empty() || other == p.symbol {
            return self.chart.set_compare(None);
        }
        let (d, me, tf) = (app_desk(), self.me.clone(), p.timeframe.clone());
        let o = other.clone();
        work(
            move || d.0.bars(&o, &tf, BARS, None),
            move |r| {
                let Some(m) = me.upgrade() else { return };
                let now = m.saved();
                if now.view.compare != other || now.timeframe != p.timeframe {
                    return;
                }
                m.s.borrow_mut().compare_at = Some(Instant::now() + Duration::from_secs(30));
                match r {
                    Ok(b) if !b.is_empty() => m.chart.set_compare(Some((friendly(&other), b))),
                    _ => tell(&format!("No prices for {} right now.", friendly(&other))),
                }
            },
        );
    }

    /// The oldest candle is on screen: the ones before it are fetched.
    fn older(&self) {
        let p = self.saved();
        let Some(first) = self.chart.first_time() else {
            return;
        };
        {
            let mut s = self.s.borrow_mut();
            if s.older || s.first_known || s.replay.is_some() || !s.ok {
                return;
            }
            s.older = true;
        }
        let mine = self.s.borrow().load;
        let (d, me) = (app_desk(), self.me.clone());
        work(
            move || d.0.bars(&p.symbol, &p.timeframe, BARS, Some(first)),
            move |r| {
                let Some(m) = me.upgrade() else { return };
                // Another market since: these belong to the last one.
                if m.s.borrow().load != mine && m.chart.first_time() != Some(first) {
                    return;
                }
                match r {
                    Ok(b) if b.iter().any(|b| b.time < first) => {
                        m.chart.add_older(b);
                        m.s.borrow_mut().older = false;
                    }
                    // None before these, or none to be had: not asked for again and again.
                    Ok(_) => m.s.borrow_mut().first_known = true,
                    Err(_) => {
                        let m2 = Rc::downgrade(&m);
                        glib::timeout_add_seconds_local_once(20, move || {
                            if let Some(m) = m2.upgrade() {
                                m.s.borrow_mut().older = false;
                            }
                        });
                    }
                }
            },
        );
    }

    fn show_copied(&self) {
        let p = self.saved();
        self.chart
            .set_copied(app().desk.copied(&market_key(&p.symbol), &p.timeframe));
    }

    pub fn heard(&self, e: &Event) {
        let symbol = self.saved().symbol;
        match e {
            Event::Price(q) => {
                if same_market(&q.symbol, &symbol) {
                    self.price_now(&symbol);
                }
            }
            Event::Changed => {
                let d = &app().desk;
                let (broker, account) = (
                    d.shows_broker(),
                    d.active().map(|a| a.id).unwrap_or_default(),
                );
                let other = {
                    let s = self.s.borrow();
                    s.broker != broker || broker && s.account != account
                };
                if other {
                    self.load(true);
                }
                self.show_heads();
                self.show_copied();
                self.price_now(&symbol);
            }
            Event::Prices => self.price_now(&symbol),
            Event::Tell(_) => {}
        }
    }

    fn price_now(&self, symbol: &str) {
        if self.s.borrow().replay.is_none() {
            let q = app().desk.quote(symbol);
            self.chart.set_quote(q, self.s.borrow().ok);
        }
        self.show_price();
        self.orders.refresh();
    }

    fn show_price(&self) {
        let p = self.saved();
        let digits = self.chart.digits();
        let q = app().desk.quote(&p.symbol);
        let last = q
            .as_ref()
            .map(|q| q.bid)
            .or_else(|| self.chart.bars().last().map(|b| b.close))
            .unwrap_or(0.0);
        if last <= 0.0 || self.s.borrow().replay.is_some() {
            self.price.set_text(if self.s.borrow().replay.is_some() {
                "Replay"
            } else {
                "—"
            });
            return self.change.set_text("");
        }
        self.price.set_text(&format_price(last, digits));
        self.price.set_tooltip_text(Some(&q.map_or(
            "The last candle’s close. There is no live price now.".to_string(),
            |q| {
                format!(
                    "Bid {} · Ask {}",
                    format_price(q.bid, digits),
                    format_price(q.ask, digits)
                )
            },
        )));
        let close = self.s.borrow().prev_close;
        if close <= 0.0 {
            return self.change.set_text("");
        }
        let by = last - close;
        let amount = format_price(by.abs(), digits);
        // Too small to show at this market's digits is no move: no arrow, no sign.
        let flat = amount.chars().all(|c| "0.".contains(c));
        let (mark, sign) = if flat {
            ("", "")
        } else if by > 0.0 {
            ("▲ ", "+")
        } else {
            ("▼ ", "−")
        };
        self.change.set_text(&format!(
            "{mark}{sign}{amount} ({sign}{:.2}%)",
            (by / close * 100.0).abs()
        ));
        paint(&self.change, if flat { 0.0 } else { by.signum() });
    }

    fn clock(&self) {
        let p = self.saved();
        let tf = seconds(&p.timeframe);
        let now = now_ms() / 1000;
        let last = self.chart.bars().last().map_or(0, |b| b.time);
        let left = last + tf - now;
        let on = (1..=tf).contains(&left) && self.s.borrow().replay.is_none();
        // A closed market has no candle counting down.
        self.left
            .set_text(&if on { clock::left(left) } else { "–".into() });
        let due = |t: Option<Instant>| t.is_some_and(|t| t <= Instant::now());
        let (refresh, compare) = {
            let s = self.s.borrow();
            (due(s.refresh_at), due(s.compare_at))
        };
        if refresh {
            self.load(!self.s.borrow().ok);
        }
        if compare {
            self.load_compare();
        }
        self.load_range(&p.symbol, p.view.shows("range"), now);
        self.run_scripts();
        // A price that has gone old is not the price now.
        if app().desk.quote(&p.symbol).is_none() {
            self.price_now(&p.symbol);
        }
    }

    // ---- scripts ------------------------------------------------------------

    /// Another market's answers never stay on this one's candles.
    fn forget_scripts(&self) {
        let turn = self.scripts.borrow().turn + 1;
        self.scripts.replace(Scripts {
            turn,
            ..Scripts::default()
        });
        self.chart.set_scripts(vec![]);
    }

    /// Works the scripts out again when a candle was added, a script changed or
    /// a step was replayed, and about every five seconds while the price moves.
    /// The hub is only asked again for a new candle.
    fn run_scripts(&self) {
        let p = self.saved();
        let all = super::scripts::to_draw();
        let bars = self.chart.bars();
        let Some(last) = bars.last().copied().filter(|_| bars.len() > 20) else {
            return;
        };
        let candle = format!(
            "{} {} {} {} {}",
            super::scripts::version(),
            p.symbol,
            p.timeframe,
            bars.len(),
            last.time
        );
        let price = format!("{candle} {}", last.close);
        let (turn, new) = {
            let mut s = self.scripts.borrow_mut();
            if all.is_empty() {
                if !s.answers.is_empty() {
                    s.answers.clear();
                    drop(s);
                    self.chart.set_scripts(vec![]);
                }
                return;
            }
            let new = s.candle != candle;
            if s.busy
                || s.price == price
                || !new && s.at.is_some_and(|t| t.elapsed() < Duration::from_secs(5))
            {
                return;
            }
            s.busy = true;
            (s.candle, s.price, s.at) = (candle, price, Some(Instant::now()));
            (s.turn, new)
        };
        let (d, me) = (app_desk(), self.me.clone());
        let ask: Vec<super::scripts::Drawn> = all
            .iter()
            .filter(|s| new || s.source.is_some())
            .cloned()
            .collect();
        work(
            move || {
                ask.into_iter()
                    .map(|s| {
                        let v = super::scripts::answer(&d.0, &s, &p.symbol, &p.timeframe, &bars);
                        (s, v)
                    })
                    .collect::<Vec<_>>()
            },
            move |fresh| {
                let Some(m) = me.upgrade() else { return };
                {
                    let mut s = m.scripts.borrow_mut();
                    if s.turn != turn {
                        return;
                    }
                    s.busy = false;
                    let mut had = std::mem::take(&mut s.answers);
                    for (k, v) in fresh {
                        had.retain(|h| h.0.id != k.id);
                        had.push((k, Rc::new(v)));
                    }
                    s.answers = all
                        .iter()
                        .filter_map(|a| had.iter().find(|h| h.0.id == a.id).cloned())
                        .collect();
                }
                m.show_scripts();
            },
        );
    }

    fn show_scripts(&self) {
        let v = self.view();
        let all = self
            .scripts
            .borrow()
            .answers
            .iter()
            .filter(|a| !v.is_hidden(&format!("{KEY}{}", a.0.id)))
            .map(|a| (a.0.id.clone(), a.0.title.clone(), a.1.clone()))
            .collect();
        self.chart.set_scripts(all);
    }

    /// The scripts here, each with what it last answered.
    pub fn script_answers(&self) -> Vec<(super::scripts::Drawn, Option<Rc<Value>>)> {
        let s = self.scripts.borrow();
        super::scripts::to_draw()
            .into_iter()
            .map(|d| {
                let a = s
                    .answers
                    .iter()
                    .find(|a| a.0.id == d.id)
                    .map(|a| a.1.clone());
                (d, a)
            })
            .collect()
    }

    // ---- what is done on it -------------------------------------------------

    fn on_chart(&self, h: Heard) {
        if self.orders.heard(&h) {
            return;
        }
        match h {
            Heard::Placed(key, b) => self.change(|v| v.place(&key, Some(b))),
            Heard::Drawings => {
                self.keep_drawings();
                self.show_note();
            }
            Heard::Words(t, p) => self.ask_words(t, p),
            Heard::Older => self.older(),
            Heard::Moved => self.moved(),
            Heard::Menu(x, y, _, price) => self.menu(x, y, price),
            _ => {}
        }
    }

    fn moved(&self) {
        self.latest.set_visible(!self.chart.follows());
        self.fit.set_visible(self.chart.by_hand());
    }

    pub fn keep_drawings(&self) {
        let key = market_key(&self.saved().symbol);
        let v = self.chart.drawings(|s| s.to_json());
        if app().state.borrow().drawings.get(&key) == Some(&v) {
            return;
        }
        app().change(|s| {
            s.drawings.insert(key.clone(), v);
        });
        app().drawings_moved(&key);
    }

    /// Drawings of its market changed somewhere else.
    pub fn drawn_elsewhere(&self, market: &str) {
        if market_key(&self.saved().symbol) == market {
            self.chart.area.queue_draw();
            self.show_note();
        }
    }

    fn ask_words(&self, t: i64, p: f64) {
        self.show_note();
        let me = self.me.clone();
        words_form("Words on the chart", "", move |s| match me.upgrade() {
            Some(m) if !m.chart.add_words(t, p, s) => Err(FULL.into()),
            _ => Ok(()),
        });
    }

    /// Changes what a drawing says. Emptied, a line only loses its label.
    pub fn change_words(&self, id: &str) {
        let Some(d) = self
            .chart
            .drawings(|s| s.items.iter().find(|d| d.id == id).cloned())
        else {
            return;
        };
        let (me, id, needs) = (self.me.clone(), id.to_string(), d.kind == Tool::Text);
        words_form(
            if needs {
                "Words on the chart"
            } else {
                "Label on this drawing"
            },
            &d.words,
            move |s| {
                if let Some(m) = me.upgrade() {
                    m.chart.drawings(|set| {
                        if let Some(d) = set.items.iter().find(|d| d.id == id).cloned() {
                            set.replace(crate::core::drawings::Drawing { words: s, ..d });
                        }
                    });
                    m.keep_drawings();
                    m.show_note();
                }
                Ok(())
            },
        );
    }

    fn markets(&self, at: &gtk::Button) {
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Find a market")
            .build();
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("navigation-sidebar");
        let account = {
            let a = app().desk.active();
            let words = a.as_ref().map_or("No account in use".to_string(), |a| {
                format!("{}, {}", a.name, a.kind())
            });
            row(
                &two("Account", &words),
                &[&go_button(
                    if a.is_some() { "Switch" } else { "Add one" },
                    "/settings/accounts",
                )],
            )
        };
        let foot = wrapped(&[&go_button("Edit your markets…", "/markets")]);
        let scroll = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(320)
            .build();
        let body = stack(8, &[&account, &search, &scroll, &foot]);
        body.set_width_request(320);
        let p = pop(at, &body);
        let shown: Rc<RefCell<Vec<String>>> = Rc::default();
        let now = self.saved().symbol;
        let fill = {
            let (list, shown, search) = (list.clone(), shown.clone(), search.clone());
            move || {
                let typed = search.text().trim().to_lowercase();
                let all: Vec<String> = known_markets()
                    .into_iter()
                    .filter(|s| typed.is_empty() || with_symbol(s).to_lowercase().contains(&typed))
                    .collect();
                list.remove_all();
                for s in &all {
                    let on = *s == now;
                    list.append(&text(&format!(
                        "{}{}",
                        if on { "✓ " } else { "" },
                        with_symbol(s)
                    )));
                }
                if all.is_empty() {
                    list.append(&quiet("No market here has that name."));
                }
                shown.replace(all);
            }
        };
        fill();
        search.connect_search_changed(move |_| fill());
        let (me, s, shut) = (self.me.clone(), shown.clone(), p.clone());
        let pick = Rc::new(move |i: usize| {
            let symbol = s.borrow().get(i).cloned();
            if let (Some(m), Some(symbol)) = (me.upgrade(), symbol) {
                shut.popdown();
                m.show_market(&symbol);
            }
        });
        let k = pick.clone();
        list.connect_row_activated(move |_, r| k(r.index() as usize));
        search.connect_activate(move |_| pick(0));
        search.grab_focus();
    }

    fn frames(&self, at: &gtk::Button) {
        let now = self.saved().timeframe;
        let body = column(2);
        let p = pop(at, &body);
        for tf in TIMEFRAMES {
            let (me, shut) = (self.me.clone(), p.clone());
            let b = link(
                &format!("{}{tf}, {}", if tf == now { "✓ " } else { "" }, spoken(tf)),
                move || {
                    shut.popdown();
                    if let Some(m) = me.upgrade().filter(|m| m.saved().timeframe != tf) {
                        m.show_frame(tf);
                    }
                },
            );
            body.append(&b);
        }
    }

    fn order_kinds(&self, at: &gtk::Button) {
        let body = stack(
            8,
            &[
                &heading("Order at a price"),
                &quiet("Choose one, then press the chart at your price."),
            ],
        );
        body.set_width_request(320);
        let p = pop(at, &body);
        let blocked = self.orders.blocked();
        for (buy, kind, when) in [
            (true, Kind::Limit, "Buys if the price falls to it"),
            (true, Kind::Stop, "Buys if the price rises to it"),
            (false, Kind::Limit, "Sells if the price rises to it"),
            (false, Kind::Stop, "Sells if the price falls to it"),
        ] {
            let (me, shut) = (self.me.clone(), p.clone());
            let words = format!("{} {}", if buy { "▲ Buy" } else { "▼ Sell" }, kind.words());
            let b = gtk::Button::builder()
                .child(&two(&words, when))
                .sensitive(blocked.is_none())
                .build();
            b.connect_clicked(move |_| {
                shut.popdown();
                if let Some(m) = me.upgrade() {
                    m.pick_price(buy, kind);
                }
            });
            body.append(&b);
        }
        if let Some((why, _)) = blocked {
            body.append(&text(&why));
        }
        body.append(&quiet(
            "Quicker still: drag Buy or Sell onto the chart and let go at your price.",
        ));
        let market = self.saved().symbol;
        body.append(&link(
            "Full ticket, with stop limit and expiry",
            move || app().go(&format!("/trade/new?{market}")),
        ));
    }

    fn pick_price(&self, buy: bool, kind: Kind) {
        self.chart.set_tool(None);
        // An order cannot be watched while orders are hidden.
        if !self.view().shows("trades") {
            self.change(|v| v.show("trades", true));
        }
        self.orders.clear();
        let words = format!("{} {}", if buy { "buy" } else { "sell" }, kind.words());
        self.s.borrow_mut().picking = format!("Press the price for your {words}.");
        self.wait_for_price(buy, kind, words);
    }

    fn wait_for_price(&self, buy: bool, kind: Kind, words: String) {
        self.show_note();
        let me = self.me.clone();
        self.chart.pick(move |_, price| {
            let Some(m) = me.upgrade() else { return };
            if m.orders
                .quote()
                .is_some_and(|q| kind_at(buy, price, &q) != kind)
            {
                // Still picking: the next press is another try.
                m.s.borrow_mut().picking = format!(
                    "A {words} goes {} the price now. Press again.",
                    if (kind == Kind::Limit) == buy {
                        "below"
                    } else {
                        "above"
                    }
                );
                return m.wait_for_price(buy, kind, words);
            }
            m.stop_picking();
            // Its lines are dragged first, so it always waits for the button on its card.
            m.orders.start(buy, Some(price), true);
        });
    }

    fn stop_picking(&self) {
        self.s.borrow_mut().picking.clear();
        self.chart.stop_picking();
        self.show_note();
    }

    fn menu(&self, x: f64, y: f64, price: f64) {
        let at = format_price(price, self.chart.digits());
        let body = column(2);
        let p = pop(&self.chart.area, &body);
        p.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let add = |words: &str, on: bool, f: Box<dyn Fn(&Rc<Self>)>| {
            let (me, shut) = (self.me.clone(), p.clone());
            body.append(&usable(
                link(words, move || {
                    shut.popdown();
                    if let Some(m) = me.upgrade() {
                        f(&m);
                    }
                }),
                on,
            ));
        };
        if let Some(q) = self.orders.quote() {
            let can = self.orders.blocked().is_none();
            for buy in [true, false] {
                let words = format!(
                    "{} {} at {at}",
                    if buy { "▲ Buy" } else { "▼ Sell" },
                    kind_at(buy, price, &q).words()
                );
                add(
                    &words,
                    can,
                    Box::new(move |m| m.orders.start(buy, Some(price), true)),
                );
            }
        }
        let signed = app().desk.signed_in();
        add(
            &format!(
                "Price alert at {at}{}",
                if signed { "" } else { " (sign in first)" }
            ),
            signed,
            Box::new(move |m| m.add_alert(price)),
        );
        add("Fit the price scale", true, Box::new(|m| m.chart.fit()));
        add(
            "Jump to the latest candle",
            true,
            Box::new(|m| m.chart.latest()),
        );
    }

    fn add_alert(&self, price: f64) {
        let symbol = self.saved().symbol;
        let (draft, d) = (
            crate::core::alerts::Form::new(&symbol, Some(price)).to_draft(),
            app_desk(),
        );
        let words = format!(
            "Alert set for {} at {}.",
            friendly(&symbol),
            format_price(price, self.chart.digits())
        );
        let me = self.me.clone();
        run(
            job(move || {
                d.0.save_alert(None, &draft)
                    .map(|()| words)
                    .map_err(|e| format!("The alert was not set. {e}"))
            }),
            move |_| {
                if let Some(m) = me.upgrade() {
                    m.orders.refresh();
                }
            },
        );
    }

    // ---- the note at the top ------------------------------------------------

    pub fn take_tool(&self, t: Option<Tool>) {
        if t.is_some() && !self.view().shows("drawings") {
            self.change(|v| v.show("drawings", true));
        }
        self.s.borrow_mut().picking.clear();
        self.chart.set_tool(t);
        self.show_note();
    }

    pub fn show_note(&self) {
        let s = self.s.borrow();
        let chosen = self.chart.chosen();
        let words = match self.chart.tool() {
            Some(Tool::Trend) => {
                "Drag from one end of the line to the other. Esc to cancel.".to_string()
            }
            Some(Tool::Horizontal) => "Press the price for the level. Esc to cancel.".into(),
            Some(Tool::Rectangle) => "Drag from one corner to the other. Esc to cancel.".into(),
            Some(Tool::Fibonacci) => {
                "Drag from the start of the move to its end. Esc to cancel.".into()
            }
            Some(Tool::Text) => "Press where the words should go. Esc to cancel.".into(),
            None if !s.picking.is_empty() => s.picking.clone(),
            None if chosen.is_some() => "Drawing picked. Drag it, or press Delete.".into(),
            None => s
                .replay
                .map_or(String::new(), |t| format!("Replay: {}", when(t))),
        };
        self.says.set_text(&words);
        self.stop
            .set_visible(!s.picking.is_empty() || self.chart.tool().is_some());
        self.stop.set_label("Cancel");
        self.replay.set_visible(s.replay.is_some());
        self.note.set_visible(!words.is_empty());
        drop(s);
        clear(&self.looks);
        if let Some(d) = chosen {
            self.looks.append(&chart_menu::looks(self, &d));
        }
    }

    // ---- replay -------------------------------------------------------------

    pub fn replaying(&self) -> bool {
        self.s.borrow().replay.is_some()
    }

    pub fn start_replay(&self) {
        let all = self.chart.bars();
        if all.len() < 30 {
            return tell("There are not enough candles here to replay yet.");
        }
        let at = all[(all.len() * 2 / 3).clamp(20, all.len() - 1)].time;
        {
            let mut s = self.s.borrow_mut();
            (s.all, s.replay) = (all, Some(at));
        }
        self.orders.set_past(true);
        self.chart.set_quote(None, false);
        self.show_replay();
        self.chart.latest();
        self.show_price();
    }

    fn show_replay(&self) {
        let (bars, tf) = {
            let s = self.s.borrow();
            let Some(t) = s.replay else { return };
            let n = s.all.iter().filter(|b| b.time <= t).count().max(1);
            (s.all[..n].to_vec(), seconds(&self.saved().timeframe))
        };
        self.chart.set_bars(bars, tf, self.chart.digits(), false);
        self.run_scripts();
        self.show_note();
    }

    fn step(&self, by: i64) {
        let last = {
            let mut s = self.s.borrow_mut();
            let Some(t) = s.replay else { return };
            let at = s.all.iter().filter(|b| b.time <= t).count() as i64 - 1;
            let next = (at + by).clamp(0, s.all.len() as i64 - 1);
            s.replay = Some(s.all[next as usize].time);
            next == s.all.len() as i64 - 1
        };
        self.show_replay();
        if last {
            self.set_playing(false);
        }
    }

    fn set_playing(&self, on: bool) {
        self.playing.set(on);
        self.play.set_label(if on { "Pause" } else { "Play" });
        self.run.set(self.run.get() + 1);
        if !on {
            return;
        }
        let (me, mine) = (self.me.clone(), self.run.get());
        glib::timeout_add_local(
            Duration::from_millis(u64::from(self.pace.get())),
            move || match me
                .upgrade()
                .filter(|m| m.run.get() == mine && m.playing.get())
            {
                Some(m) => {
                    m.step(1);
                    glib::ControlFlow::Continue
                }
                None => glib::ControlFlow::Break,
            },
        );
    }

    fn leave_replay(&self) -> bool {
        self.set_playing(false);
        let was = {
            let mut s = self.s.borrow_mut();
            s.all.clear();
            s.replay.take().is_some()
        };
        if was {
            self.orders.set_past(false);
            self.show_note();
        }
        was
    }

    pub fn end_replay(&self) {
        let all = self.s.borrow().all.clone();
        if self.leave_replay() {
            self.chart.set_bars(
                all,
                seconds(&self.saved().timeframe),
                self.chart.digits(),
                false,
            );
            self.chart.latest();
            self.price_now(&self.saved().symbol);
            self.load(false);
        }
    }

    /// Another market, timeframe and look at once, such as a saved view.
    pub fn become_this(&self, p: Saved) {
        self.edit(|s| *s = p);
        watch_all();
        self.show_view();
        self.load(true);
    }

    // ---- more than one chart ------------------------------------------------

    pub fn can_add() -> bool {
        app().state.borrow().panes.len() < MOST_PANES
    }

    pub fn add_chart(&self) {
        let like = self.saved();
        app().change(|s| {
            if s.panes.len() < MOST_PANES {
                s.panes.push(like);
            }
        });
        app().again();
    }

    pub fn remove_chart(&self) {
        let at = match self.at {
            Slot::Page(i) => i,
            Slot::Window(id) => return super::chart_window::close(id),
        };
        app().change(|s| {
            if s.panes.len() > 1 && at < s.panes.len() {
                s.panes.remove(at);
            }
        });
        app().again();
    }
}

/// Asks for the words of a drawing: one line. An error keeps the form open.
fn words_form(title: &str, now: &str, set: impl Fn(String) -> Result<(), String> + 'static) {
    let new = now.is_empty();
    let (b, e) = field("Words", now, "Supply zone", 28);
    e.set_max_length(crate::core::drawings::MOST_WORDS as i32);
    e.set_activates_default(true);
    let label = title.starts_with("Label");
    let all = stack(6, &[&b]);
    if label {
        all.append(&quiet("Leave it empty for no label."));
    }
    let typed = e.clone();
    let make = move || {
        let s = one_line(&typed.text());
        if s.is_empty() && !label {
            return Err("Write the words first.".into());
        }
        set(s)?;
        Ok(job(|| Ok(String::new())))
    };
    form(
        title,
        &all,
        if new && !label {
            "Put them on the chart"
        } else {
            "Save"
        },
        make,
        || (),
    );
    e.grab_focus();
}

/// Every market there is a price for: the account's, or the public ones, with the member's own first.
pub fn known_markets() -> Vec<String> {
    let d = &app().desk;
    let mut all = app().state.borrow().markets.clone();
    let on: Option<Trading> = d.now().filter(|_| d.shows_broker());
    let more: Vec<String> = match &on {
        Some(on) => on.state.specs.keys().map(|s| plain_symbol(s)).collect(),
        None => d.feed.symbols(),
    };
    for s in more {
        if !all.contains(&s) {
            all.push(s);
        }
    }
    all
}
