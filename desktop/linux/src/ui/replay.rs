//! One trade on the chart as it was, played again candle by candle.

use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use super::accounts::app_desk;
use super::app::app;
use super::chart::{Chart, Heard};
use super::kit::*;
use super::orders::digits;
use crate::core::chart_view::View;
use crate::core::json::seg;
use crate::core::markets::{now_ms, parse_bars, plain as plain_symbol, Bar};
use crate::core::order_draft::Line;
use crate::core::price_axis::{digits_by_size, format_price};
use crate::core::replay::{
    self as past, Lesson, Mark, Part, Play, Review, Step, Structure, FRAMES, SPEEDS,
};
use crate::core::scene::{LineId, Note, PriceLine, Tone};
use crate::service::desk::Trading;

const PAGE: &str = "/history/replay";

#[derive(Clone)]
struct Asked {
    trade: Review,
    /// The account its prices come from; None is the platform's own.
    on: Option<Trading>,
}

#[derive(Clone, Copy)]
struct Shows {
    averages: bool,
    vwap: bool,
    structure: bool,
}

thread_local! {
    // Opened by what shows the trade, never by its address alone.
    static ASKED: RefCell<Option<Asked>> = const { RefCell::new(None) };
    static SHOWS: Cell<Shows> = const { Cell::new(Shows { averages: false, vwap: false, structure: true }) };
}

pub fn open(trade: Review, on: Option<Trading>) {
    ASKED.with(|a| a.replace(Some(Asked { trade, on })));
    app().go(PAGE);
}

/// What was read for these candles.
struct Read {
    bars: Vec<Bar>,
    tf: i64,
    placed: Vec<(Mark, usize)>,
    entry: Option<usize>,
    exit: Option<usize>,
    structure: Structure,
    lesson: Option<Lesson>,
    steps: Vec<Step>,
    from: i64,
    cut: bool,
}

struct Player {
    me: Weak<Player>,
    asked: Asked,
    digits: usize,
    chart: Rc<Chart>,
    over: gtk::Box,
    centre: gtk::Button,
    play: gtk::Button,
    back: gtk::Button,
    on: gtk::Button,
    slider: gtk::Scale,
    parts: gtk::Box,
    now: gtk::Label,
    said: gtk::Label,
    notes: gtk::Label,
    lesson: gtk::Box,
    frame: RefCell<String>,
    speed: Cell<u32>,
    read: RefCell<Option<Rc<Read>>>,
    at: Cell<Option<Play>>,
    /// The chart keeps to the trade until it is moved by hand.
    follow: Cell<bool>,
    setting: Cell<bool>,
    taught: Cell<bool>,
    turn: Cell<u32>,
    run: Cell<u32>,
}

pub fn page() -> gtk::Widget {
    let Some(asked) = ASKED.with(|a| a.borrow().clone()) else {
        return super::kit::page(&[&card(&[
            &heading("No trade chosen"),
            &text("Choose a trade in your history to see it again on the chart."),
            &wrapped(&[&primary("Open history", || app().go("/history/account"))]),
        ])]);
    };
    let t = asked.trade.clone();
    let digits = asked.on.as_ref().map_or_else(
        || digits_by_size(t.entry),
        |on| digits(&on.state, &t.symbol, t.entry),
    );
    let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 1.0, 2.0, 1.0);
    slider.set_draw_value(false);
    slider.set_hexpand(true);
    slider.update_property(&[gtk::accessible::Property::Label("Replay position")]);
    let p = Rc::new_cyclic(|me: &Weak<Player>| {
        let press = |label: &str, name: &str, f: fn(&Player)| {
            let me = me.clone();
            usable(
                named(
                    button(label, move || {
                        if let Some(p) = me.upgrade() {
                            f(&p);
                        }
                    }),
                    name,
                ),
                false,
            )
        };
        Player {
            me: me.clone(),
            digits,
            chart: Chart::new(),
            over: column(8),
            centre: usable(
                press("Centre the trade", "Centre the trade", |p| {
                    p.follow.set(true);
                    p.draw(false);
                }),
                true,
            ),
            play: press("▶ Play", "Play", |p| p.go(Play::toggle)),
            back: press("◀", "One candle back", |p| p.go(|r| r.step(-1))),
            on: press("▶", "One candle forward", |p| p.go(|r| r.step(1))),
            slider,
            parts: column(0),
            now: strong(""),
            said: quiet(""),
            notes: quiet(""),
            lesson: column(8),
            frame: RefCell::new(past::frame_for(t.open_time, t.close_time).into()),
            speed: Cell::new(1),
            read: RefCell::default(),
            at: Cell::default(),
            follow: Cell::new(true),
            setting: Cell::default(),
            taught: Cell::default(),
            turn: Cell::default(),
            run: Cell::default(),
            asked: asked.clone(),
        }
    });
    p.play.add_css_class("suggested-action");
    p.slider.set_sensitive(false);
    let price = |v: f64| format_price(v, digits);
    let title = heading(&t.title());
    title.set_wrap(false);
    let head = line(&[&button("← Back", || app().back()), &title]);
    if let Some(net) = t.net {
        head.append(&result(
            net,
            asked
                .on
                .as_ref()
                .map_or("", |on| on.state.currency.as_str()),
        ));
    }
    let facts = figures(&[
        ("Entry", price(t.entry)),
        ("Exit", t.exit.map_or("Still open".into(), price)),
        // The deals name a level only when it was hit.
        ("Stop", t.stop.map_or("Not recorded".into(), price)),
        (
            if t.targets.len() > 1 {
                "Targets"
            } else {
                "Target"
            },
            if t.targets.is_empty() {
                "Not recorded".into()
            } else {
                t.targets
                    .iter()
                    .map(|v| price(*v))
                    .collect::<Vec<_>>()
                    .join(", ")
            },
        ),
    ]);
    p.chart.area.set_height_request(380);
    p.chart
        .area
        .update_property(&[gtk::accessible::Property::Label(&format!(
            "{}, the chart as it was",
            t.title()
        ))]);
    p.over.set_halign(gtk::Align::Center);
    p.over.set_valign(gtk::Align::Center);
    p.centre.set_halign(gtk::Align::Center);
    p.centre.set_valign(gtk::Align::Start);
    p.centre.set_margin_top(10);
    p.centre.set_visible(false);
    let stage = gtk::Overlay::builder()
        .child(&p.chart.area)
        .vexpand(true)
        .build();
    stage.add_overlay(&p.over);
    stage.add_overlay(&p.centre);
    let me = p.me.clone();
    p.chart.on(move |h| {
        if let (Heard::Moved, Some(p)) = (h, me.upgrade()) {
            if p.at.get().is_some() && !p.setting.get() {
                p.follow.set(false);
                p.centre.set_visible(true);
            }
        }
    });
    let me = p.me.clone();
    p.slider.connect_value_changed(move |s| {
        if let Some(p) = me.upgrade().filter(|p| !p.setting.get()) {
            let to = s.value().round() as i64;
            p.go(|r| r.to(to));
        }
    });
    let me = p.me.clone();
    let speeds: Vec<(String, String)> = SPEEDS
        .iter()
        .map(|s| (s.to_string(), format!("{s}×")))
        .collect();
    let speed = pick("Speed", &speeds, "1", move |v| {
        if let Some(p) = me.upgrade() {
            p.speed.set(v.parse().unwrap_or(1));
            p.run();
        }
    });
    let me = p.me.clone();
    let candles = pick(
        "Candles",
        &FRAMES.map(|f| (f.0, f.0)),
        &p.frame.borrow(),
        move |v| {
            if let Some(p) = me.upgrade() {
                p.frame.replace(v.into());
                p.load();
            }
        },
    );
    let steps = line(&[&p.back, &p.play, &p.on]);
    steps.set_valign(gtk::Align::End);
    p.now.set_valign(gtk::Align::End);
    let controls = wrapped(&[&steps, &speed, &candles, &p.now]);
    let from = if asked.on.is_some() {
        "Prices are from the account it was on."
    } else {
        "Prices are the platform’s own, which can differ a little from your broker’s."
    };
    let body = super::kit::page(&[
        &row(&head, &[&p.what_to_show()]),
        &facts,
        &stage,
        &p.parts,
        &p.slider,
        &controls,
        &p.said,
        &p.notes,
        &p.lesson,
        &quiet(&format!("{from} Space plays and pauses, the arrow keys step one candle. Studies show only what was known at that candle.")),
    ]);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let me = p.me.clone();
    keys.connect_key_pressed(move |c, key, _, state| {
        let Some(p) = me.upgrade().filter(|p| p.at.get().is_some()) else {
            return glib::Propagation::Proceed;
        };
        // A control in use keeps its own keys: Space on a button presses that button.
        let at = c.widget().and_then(|w| w.root()).and_then(|r| r.focus());
        let is = |t: glib::Type| {
            at.as_ref()
                .is_some_and(|w| w.type_().is_a(t) || w.ancestor(t).is_some())
        };
        if state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK)
            || is(gtk::Scale::static_type())
            || is(gtk::DropDown::static_type())
            || is(gtk::Popover::static_type())
        {
            return glib::Propagation::Proceed;
        }
        match key {
            gdk::Key::space
                if !is(gtk::Button::static_type()) && !is(gtk::Expander::static_type()) =>
            {
                p.go(Play::toggle)
            }
            gdk::Key::Left => p.go(|r| r.step(-1)),
            gdk::Key::Right => p.go(|r| r.step(1)),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    body.add_controller(keys);
    p.load();
    // The page keeps the player: it stops when the page is left.
    let keep = RefCell::new(Some(p));
    body.connect_destroy(move |_| {
        keep.replace(None);
    });
    body
}

impl Player {
    fn what_to_show(&self) -> gtk::MenuButton {
        let now = SHOWS.with(Cell::get);
        let tick = |label: &str, on: bool, set: fn(&mut Shows, bool)| {
            let c = gtk::CheckButton::builder().label(label).active(on).build();
            let me = self.me.clone();
            c.connect_toggled(move |c| {
                SHOWS.with(|s| {
                    let mut v = s.get();
                    set(&mut v, c.is_active());
                    s.set(v);
                });
                if let Some(p) = me.upgrade() {
                    p.draw(false);
                }
            });
            c
        };
        let about = quiet(
            "Market structure marks what explains this trade. BOS: price broke the last high or low, so the trend went on. CHoCH: it broke the other way, so the other side took control. Liquidity: highs or lows at one price, where stops collect. Sweep: price ran through them and came back. Support and resistance: the nearest levels below and above.",
        );
        about.set_max_width_chars(44);
        let body = stack(
            6,
            &[
                &tick("Moving averages (20 and 50)", now.averages, |s, v| {
                    s.averages = v
                }),
                &tick("Day's average price", now.vwap, |s, v| s.vwap = v),
                &tick("Market structure", now.structure, |s, v| s.structure = v),
                &about,
            ],
        );
        gtk::MenuButton::builder()
            .label("What to show")
            .popover(&gtk::Popover::builder().child(&body).build())
            .build()
    }

    fn cover(&self, words: &str, retry: bool) {
        clear(&self.over);
        self.over.set_visible(!words.is_empty());
        self.chart
            .area
            .set_opacity(if words.is_empty() { 1.0 } else { 0.0 });
        if words.is_empty() {
            return;
        }
        let c = notice(&[&text(words)]);
        if retry {
            let me = self.me.clone();
            c.append(&wrapped(&[&button("Try again", move || {
                if let Some(p) = me.upgrade() {
                    p.load();
                }
            })]));
        }
        self.over.append(&c);
    }

    fn enable(&self, on: bool) {
        for w in [
            self.play.upcast_ref::<gtk::Widget>(),
            self.back.upcast_ref(),
            self.on.upcast_ref(),
            self.slider.upcast_ref(),
        ] {
            w.set_sensitive(on);
        }
    }

    fn load(&self) {
        self.turn.set(self.turn.get() + 1);
        self.at.set(None);
        self.run();
        self.read.replace(None);
        self.follow.set(true);
        self.taught.set(false);
        self.centre.set_visible(false);
        for l in [&self.said, &self.notes, &self.now] {
            l.set_text("");
        }
        clear(&self.lesson);
        clear(&self.parts);
        self.enable(false);
        self.cover(
            "Loading prices. Broker history can take up to half a minute.",
            false,
        );
        let (a, d, frame, digits) = (
            self.asked.clone(),
            app_desk(),
            self.frame.borrow().clone(),
            self.digits,
        );
        let (me, mine) = (self.me.clone(), self.turn.get());
        work(
            move || read(&d.0, &a, &frame, digits),
            move |r| {
                let Some(p) = me.upgrade().filter(|p| p.turn.get() == mine) else {
                    return;
                };
                match r {
                    Ok(r) => p.shown(r),
                    Err(e) => p.cover(&format!("▲ Prices are not available. {e}"), true),
                }
            },
        );
    }

    fn shown(&self, r: Read) {
        self.cover("", false);
        let mut notes = vec![];
        if r.cut {
            notes.push(format!("This trade is longer than {} history allows. Choose longer candles to see its start.", self.frame.borrow()));
        } else if r.entry.is_none() {
            notes.push(past::unplaced(&r.bars, self.asked.trade.open_time).into());
        }
        notes.extend(r.structure.problem.clone());
        self.notes.set_text(&notes.join(" "));
        self.notes.set_visible(!notes.is_empty());
        self.setting.set(true);
        self.slider.set_range(1.0, r.bars.len().max(2) as f64);
        self.setting.set(false);
        self.at.set(Some(Play::over(&r.bars, r.from)));
        self.read.replace(Some(Rc::new(r)));
        self.enable(true);
        self.draw(true);
        self.play.grab_focus();
    }

    /// A move made by hand: the chart goes back to the trade.
    fn go(&self, f: impl FnOnce(Play) -> Play) {
        self.follow.set(true);
        self.change(f);
    }

    fn change(&self, f: impl FnOnce(Play) -> Play) {
        let (Some(was), Some(r)) = (self.at.get(), self.read.borrow().clone()) else {
            return;
        };
        let now = f(was);
        self.at.set(Some(now));
        // What the newest candle made known is said as it arrives.
        if now.cursor == was.cursor + 1 {
            if let Some(s) = r
                .structure
                .arrived(now.cursor)
                .filter(|_| SHOWS.with(Cell::get).structure)
            {
                self.said.set_text(s);
            }
        } else if now.cursor != was.cursor {
            self.said.set_text("");
        }
        if now.on != was.on {
            self.run();
        }
        self.draw(now.cursor != was.cursor);
    }

    /// Starts the clock for as long as it plays, at the speed chosen.
    fn run(&self) {
        self.run.set(self.run.get() + 1);
        if !self.at.get().is_some_and(|p| p.on) {
            return;
        }
        let (me, mine) = (self.me.clone(), self.run.get());
        glib::timeout_add_local(
            Duration::from_millis(1000 / u64::from(self.speed.get().max(1))),
            move || {
                let Some(p) = me
                    .upgrade()
                    .filter(|p| p.run.get() == mine && p.chart.area.is_mapped())
                else {
                    return glib::ControlFlow::Break;
                };
                p.change(Play::tick);
                if p.at.get().is_some_and(|a| a.on) && p.run.get() == mine {
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            },
        );
    }

    fn draw(&self, moved: bool) {
        let (Some(at), Some(r)) = (self.at.get(), self.read.borrow().clone()) else {
            return;
        };
        self.play.set_label(if at.on { "Pause" } else { "▶ Play" });
        named(self.play.clone(), if at.on { "Pause" } else { "Play" });
        self.setting.set(true);
        self.slider.set_value(at.cursor as f64);
        if moved {
            self.chart
                .set_bars(r.bars[..at.cursor].to_vec(), r.tf, self.digits, false);
        }
        self.marks(&r, at.cursor);
        if self.follow.get() {
            let (from, to) = past::frame(at.cursor, at.total, r.entry, r.exit);
            self.chart.frame(from, to);
        }
        self.setting.set(false);
        self.centre.set_visible(!self.follow.get());
        self.now.set_text(&when(r.bars[at.cursor - 1].time));
        let step = past::step_at(&r.steps, at.cursor);
        clear(&self.parts);
        let me = self.me.clone();
        let steps = r.steps.clone();
        let names: Vec<(&str, &str)> = r.steps.iter().map(|s| (s.label, s.label)).collect();
        self.parts
            .append(&chips(&names, step.map_or("", |s| s.label), move |k| {
                let to = steps.iter().find(|s| s.label == k).map(|s| s.cursor as i64);
                // After this press: the chips are made again by it.
                let me = me.clone();
                glib::idle_add_local_once(move || {
                    if let (Some(p), Some(to)) = (me.upgrade(), to) {
                        p.go(|r| Play {
                            on: false,
                            ..r.to(to)
                        });
                    }
                });
            }));
        self.teach(
            &r,
            !at.on && step.is_some_and(|s| s.label == "Exit" || s.label == "After"),
        );
    }

    fn marks(&self, r: &Read, cursor: usize) {
        let (t, shows) = (&self.asked.trade, SHOWS.with(Cell::get));
        let mut v = View {
            levels: false,
            volume: "off".into(),
            trade_bar: "hidden".into(),
            ..View::default()
        };
        v.show("countdown", false);
        if shows.averages {
            v.studies.extend(["ema20".to_string(), "ema50".to_string()]);
        }
        if shows.vwap {
            v.studies.push("vwap".into());
        }
        self.chart.set_view(&v);
        let last = cursor - 1;
        let mut notes = vec![];
        for (m, i) in r.placed.iter().filter(|p| p.1 <= last) {
            let b = &r.bars[*i];
            // The way it went in, and the other way out of it.
            let up = if m.part == Part::Entry { t.buy } else { !t.buy };
            let price = m
                .price
                .map(|p| format!(" {}", format_price(p, self.digits)))
                .unwrap_or_default();
            let (arrow, under) = if m.part == Part::Signal {
                ("● ", false)
            } else if up {
                ("▲ ", true)
            } else {
                ("▼ ", false)
            };
            notes.push(Note {
                from: *i,
                to: *i,
                at: *i,
                price: if under { b.low } else { b.high },
                words: format!("{arrow}{}{price}", m.part.words()),
                under,
                tone: Tone::Plain,
                past: false,
            });
        }
        if shows.structure {
            for (f, taken) in r.structure.shown(cursor) {
                let to = if f.is_break() || f.kind == "sweep" {
                    f.known
                } else {
                    f.until.filter(|u| *u <= last).unwrap_or(last)
                };
                let tone = match f.kind.as_str() {
                    "bos" | "choch" if f.up => Tone::Up,
                    "bos" | "choch" | "resistance" => Tone::Down,
                    "support" => Tone::Up,
                    _ => Tone::Plain,
                };
                // Under its line when it holds price up, over it when it is overhead.
                let under = f.kind == "support" || (f.kind != "resistance" && !f.up);
                let words = if taken {
                    format!("{}, taken", f.label)
                } else {
                    f.label.clone()
                };
                notes.push(Note {
                    from: f.index,
                    to,
                    at: if f.is_break() { (f.index + to) / 2 } else { to },
                    price: f.price,
                    words,
                    under,
                    tone,
                    past: taken,
                });
            }
        }
        self.chart.set_notes(notes);
        let mut lines = vec![];
        if r.entry.is_some_and(|e| cursor > e) {
            let line = |l, price, label: &str, tone| PriceLine {
                id: LineId::Draft(l),
                price,
                label: label.into(),
                tone,
                drags: false,
            };
            lines.push(line(
                Line::Entry,
                t.entry,
                if t.buy { "▲ Entry" } else { "▼ Entry" },
                if t.buy { Tone::Up } else { Tone::Down },
            ));
            lines.extend(t.stop.map(|s| line(Line::Stop, s, "Stop", Tone::Down)));
            lines.extend(
                t.targets
                    .iter()
                    .map(|v| line(Line::Target, *v, "Target", Tone::Up)),
            );
        }
        self.chart.set_lines(lines);
        // A fill can lie outside the candles: the spread, or a price between two of them.
        let past = |i: Option<usize>, p| i.filter(|i| cursor > *i).and(p);
        self.chart.keep_in_sight(
            past(r.entry, Some(t.entry))
                .into_iter()
                .chain(past(r.exit, t.exit))
                .collect(),
        );
    }

    /// What the trade teaches, once it is over and nothing is moving.
    fn teach(&self, r: &Read, show: bool) {
        let Some(l) = r.lesson.as_ref() else { return };
        if self.taught.replace(show) == show {
            return;
        }
        clear(&self.lesson);
        if !show {
            return;
        }
        let c = card(&[
            &heading("What this trade shows"),
            &strong(&l.words),
            &text(&l.more),
        ]);
        if !l.others.is_empty() {
            c.append(&heading("Other set-ups in this window"));
        }
        for o in &l.others {
            let (me, to) = (self.me.clone(), o.index as i64 + 1);
            let go = button("Show", move || {
                let me = me.clone();
                glib::idle_add_local_once(move || {
                    if let Some(p) = me.upgrade() {
                        p.go(|r| Play {
                            on: false,
                            ..r.to(to)
                        });
                    }
                });
            });
            let about = format!(
                "At {}, {}. It ran {}.",
                format_price(o.price, self.digits),
                when(o.time),
                format_price(o.ran, self.digits)
            );
            c.append(&row(
                &two(&o.label, &about),
                &[&named(go, &format!("Show {}, {}", o.label, when(o.time)))],
            ));
        }
        self.lesson.append(&c);
    }
}

fn read(
    d: &crate::service::desk::Desk,
    a: &Asked,
    frame: &str,
    digits: usize,
) -> Result<Read, String> {
    let t = &a.trade;
    let w = past::window(frame, t.open_time, t.close_time);
    let (bars, sent) = match &a.on {
        Some(on) => std::thread::scope(|s| {
            // The engine keeps only so many signals: not finding it only leaves the mark out.
            let signal = s.spawn(|| {
                t.names_message()
                    .then(|| d.core(on, "GET", "/signals/history", None).ok())
                    .flatten()
                    .and_then(|h| t.signal_time(&h))
            });
            let v = d.core(
                on,
                "GET",
                &format!(
                    "/bars?symbol={}&tf={frame}&count={}&before={}",
                    seg(&t.symbol),
                    w.count,
                    w.before
                ),
                None,
            );
            (
                v.map(|v| parse_bars(&v.to_string())),
                signal.join().unwrap_or(None),
            )
        }),
        None => (
            d.hub_bars(
                &plain_symbol(&t.symbol),
                frame,
                w.count,
                Some(w.before.min(now_ms() / 1000 + w.tf)),
            ),
            None,
        ),
    };
    let bars = past::clean(bars?, w.before);
    if bars.is_empty() {
        return Err("No prices for this market at that time.".into());
    }
    let mut marks = t.marks.clone();
    if let Some(time) = sent {
        marks.insert(
            0,
            Mark {
                part: Part::Signal,
                time,
                price: None,
            },
        );
    }
    let placed = past::placed(&marks, &bars, w.tf);
    let entry = placed.iter().find(|p| p.0.part == Part::Entry).map(|p| p.1);
    let exit = placed
        .iter()
        .rev()
        .find(|p| p.0.part == Part::Exit)
        .map(|p| p.1);
    let structure = entry
        .map(|e| past::structure(&bars, t, e, exit, digits))
        .unwrap_or_default();
    let lesson = entry
        .filter(|_| t.exit.is_some())
        .and_then(|e| past::lesson(&bars, t, e, exit, &structure.events, digits));
    let steps = entry
        .map(|e| past::steps(e, exit, bars.len()))
        .unwrap_or_default();
    Ok(Read {
        tf: w.tf,
        placed,
        entry,
        exit,
        structure,
        lesson,
        steps,
        from: w.from,
        cut: w.cut,
        bars,
    })
}
