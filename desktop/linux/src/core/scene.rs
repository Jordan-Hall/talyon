//! Everything on the chart as plain shapes, worked out without a window, so
//! what is drawn and what the pointer can take hold of are tested as numbers.

use super::chart_box::ChartBox;
use super::chart_view::{Style, View};
use super::clock;
use super::colours::{parse, Colours, LINES};
use super::drawings::{index_of, Drawing, Kind, FIB};
use super::markets::{Bar, DayLevels, Quote};
use super::order_draft::Line;
use super::price_axis::{format_price, ticks, wanted_labels};
use super::studies::{self, volume_at_price, Drawn};
use super::viewport::{PriceScale, Viewport};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn has(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Fill {
        at: Rect,
        colour: u32,
        alpha: f64,
    },
    Frame {
        at: Rect,
        colour: u32,
        width: f64,
    },
    Path {
        points: Vec<(f64, f64)>,
        colour: u32,
        alpha: f64,
        width: f64,
        dash: bool,
    },
    /// `y` is the middle of the text.
    Text {
        x: f64,
        y: f64,
        text: String,
        colour: u32,
        size: f64,
        align: Align,
    },
    /// What follows is cut off at this rectangle.
    Clip(Rect),
    Unclip,
}

/// What a line on the chart stands for.
#[derive(Debug, Clone, PartialEq)]
pub enum LineId {
    Trade(i64, Line),
    Draft(Line),
    Alert(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Up,
    Down,
    Plain,
}

/// A price line of an open trade, a waiting order, an alert or a draft.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceLine {
    pub id: LineId,
    pub price: f64,
    /// Says what it is in words: colour is never the only signal.
    pub label: String,
    pub tone: Tone,
    /// Shows ↕ and can be dragged.
    pub drags: bool,
}

/// Something said at a candle: a level it stood for, or where a trade began.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// The candles its line runs over; no line when they are the same.
    pub from: usize,
    pub to: usize,
    /// The candle the words are at.
    pub at: usize,
    pub price: f64,
    pub words: String,
    /// The words stand under the price instead of over it.
    pub under: bool,
    pub tone: Tone,
    /// No longer in force.
    pub past: bool,
}

pub struct Input<'a> {
    pub width: f64,
    pub height: f64,
    pub bars: &'a [Bar],
    pub tf: i64,
    pub digits: usize,
    pub view: &'a View,
    pub port: &'a Viewport,
    pub quote: Option<&'a Quote>,
    pub studies: &'a [Drawn],
    pub drawings: &'a [Drawing],
    /// Other members' drawings, under the member's own. The pointer goes through them.
    pub copied: &'a [Drawing],
    pub chosen: Option<&'a str>,
    pub lines: &'a [PriceLine],
    pub notes: &'a [Note],
    pub day: Option<DayLevels>,
    pub compare: Option<(&'a str, &'a [Bar])>,
    /// Where price is likely to end up, shaded under everything else.
    pub ranges: &'a [super::price_range::PriceRange],
    pub pointer: Option<(f64, f64)>,
    /// The study box being moved, which shows its handles.
    pub held: Option<&'a str>,
    pub now: i64,
    /// Local time less UTC, in seconds.
    pub offset: i64,
    pub colours: Colours,
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub shapes: Vec<Shape>,
    pub plot: Rect,
    pub price_axis: Rect,
    pub time_axis: Rect,
    pub scale: Option<PriceScale>,
    /// Studies in panes of their own, by key.
    pub panes: Vec<(String, Rect)>,
    /// Volume and studies placed on the chart, by key.
    pub boxes: Vec<(String, ChartBox)>,
    /// Lines and labels the pointer can take hold of.
    pub handles: Vec<(LineId, f64, Rect, bool)>,
}

/// What is under the pointer.
#[derive(Debug, Clone, PartialEq)]
pub enum Under {
    PriceAxis,
    TimeAxis,
    Line(LineId, bool),
    Box(String, &'static str),
    Pane(String),
    Plot,
    Nothing,
}

const FONT: f64 = 11.5;
const LINE: f64 = FONT * 1.37;

fn text_width(s: &str) -> f64 {
    s.chars().count() as f64 * FONT * 0.58
}

/// How many study panes fit under the candles, and how tall each is. The
/// candles keep at least 160 px, except that one pane always shows.
pub fn pane_room(wanted: usize, height: f64) -> (usize, f64) {
    if wanted == 0 || height < 160.0 {
        return (0, 0.0);
    }
    let best = (height * 0.22).clamp(60.0, 160.0).round();
    let room = height - 160.0;
    let count = ((room / 48.0).floor().max(1.0) as usize).min(wanted);
    if count == 1 {
        (1, best)
    } else {
        (count, best.min(120.0).min(room / count as f64).floor())
    }
}

/// Labels that share a place are moved apart, in order, and kept on the plot.
fn spread_out(mut ys: Vec<(usize, f64)>, gap: f64, top: f64, bottom: f64) -> Vec<(usize, f64)> {
    ys.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut last = f64::NEG_INFINITY;
    for (_, y) in &mut ys {
        *y = y.max(last + gap).max(top);
        last = *y;
    }
    let mut next = bottom + gap;
    for (_, y) in ys.iter_mut().rev() {
        *y = y.min(next - gap);
        next = *y;
    }
    ys
}

pub fn heikin_ashi(bars: &[Bar]) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::with_capacity(bars.len());
    for b in bars {
        let close = (b.open + b.high + b.low + b.close) / 4.0;
        let open = out
            .last()
            .map_or((b.open + b.close) / 2.0, |p| (p.open + p.close) / 2.0);
        out.push(Bar {
            open,
            close,
            high: b.high.max(open).max(close),
            low: b.low.min(open).min(close),
            ..*b
        });
    }
    out
}

/// The other market in this chart's prices, level at the first candle shown,
/// and its move in percent. A later price is never read.
fn compared(bars: &[Bar], other: &[Bar], from: usize, to: usize) -> Option<(Vec<f64>, f64)> {
    let mut out = vec![f64::NAN; bars.len()];
    let (mut scale, mut start, mut latest) = (0.0, 0.0, 0.0);
    for i in from..=to {
        let n = other.partition_point(|b| b.time <= bars[i].time);
        let Some(b) = n.checked_sub(1).map(|n| other[n]) else {
            continue;
        };
        latest = b.close;
        if start == 0.0 {
            start = latest;
            scale = bars[i].close / start;
        }
        out[i] = latest * scale;
    }
    (start > 0.0).then(|| (out, (latest / start - 1.0) * 100.0))
}

struct Painter<'a> {
    i: &'a Input<'a>,
    s: Scene,
}

pub fn build(i: &Input) -> Scene {
    let mut p = Painter {
        i,
        s: Scene::default(),
    };
    p.all();
    p.s
}

impl Painter<'_> {
    fn fill(&mut self, at: Rect, colour: u32, alpha: f64) {
        if at.w > 0.0 && at.h > 0.0 {
            self.s.shapes.push(Shape::Fill { at, colour, alpha });
        }
    }

    fn path(&mut self, points: Vec<(f64, f64)>, colour: u32, width: f64, dash: bool) {
        if points.len() > 1 {
            self.s.shapes.push(Shape::Path {
                points,
                colour,
                alpha: 1.0,
                width,
                dash,
            });
        }
    }

    fn text(&mut self, x: f64, y: f64, text: impl Into<String>, colour: u32, align: Align) {
        self.s.shapes.push(Shape::Text {
            x,
            y,
            text: text.into(),
            colour,
            size: FONT,
            align,
        });
    }

    /// A filled label with its words in it. `x` is its left edge.
    fn tag(&mut self, x: f64, y: f64, text: &str, ground: u32, ink: u32) -> Rect {
        let at = Rect::new(x, y - LINE / 2.0 - 1.0, text_width(text) + 10.0, LINE + 2.0);
        self.fill(at, ground, 1.0);
        self.text(x + 5.0, y, text, ink, Align::Left);
        at
    }

    /// Joins the finite values; a gap starts a new line.
    fn series(
        &mut self,
        values: &[f64],
        from: usize,
        to: usize,
        x: impl Fn(usize) -> f64,
        y: impl Fn(f64) -> f64,
        colour: u32,
        width: f64,
    ) {
        let mut run = Vec::new();
        for i in from..=to {
            match values.get(i).filter(|v| v.is_finite()) {
                Some(v) => run.push((x(i), y(*v))),
                None => self.path(std::mem::take(&mut run), colour, width, false),
            }
        }
        self.path(run, colour, width, false);
    }

    fn all(&mut self) {
        let i = self.i;
        let c = i.colours;
        self.fill(Rect::new(0.0, 0.0, i.width, i.height), c.background, 1.0);
        let own: Vec<&Drawn> = i
            .studies
            .iter()
            .filter(|d| d.own_pane && !i.view.boxes.contains_key(&d.key))
            .collect();
        let widest = i
            .bars
            .iter()
            .rev()
            .take(200)
            .map(|b| format_price(b.high, i.digits).len())
            .max()
            .unwrap_or(7);
        let axis = (widest as f64 * FONT * 0.6 + 16.0).max(64.0);
        let time = LINE + 10.0;
        let inner = i.height - time;
        let (count, each) = pane_room(own.len(), inner);
        let plot = Rect::new(
            0.0,
            0.0,
            (i.width - axis).max(10.0),
            (inner - count as f64 * each).max(10.0),
        );
        self.s.plot = plot;
        self.s.price_axis = Rect::new(plot.w, 0.0, axis, plot.h);
        self.s.time_axis = Rect::new(0.0, inner, plot.w, time);
        let Some((from, to)) = i.port.range(i.bars.len()) else {
            return;
        };
        let last = i.quote.map_or(0.0, |q| q.bid);
        let Some(range) = i.port.prices(i.bars, last) else {
            return;
        };
        let scale = PriceScale::new(range, plot.h, i.view.log);
        self.s.scale = Some(scale);
        self.s.shapes.push(Shape::Clip(plot));
        self.likely(scale);
        self.s.shapes.push(Shape::Unclip);
        self.grid(scale, from, to);
        self.s.shapes.push(Shape::Clip(plot));
        self.volume(scale, from, to);
        self.day(scale);
        self.zones(scale);
        self.grounds(from, to);
        self.candles(scale, from, to);
        self.overlays(scale, from, to);
        self.compare(scale, from, to);
        self.scripts(scale);
        self.notes(scale);
        self.boxed(from, to);
        if i.view.shows("drawings") {
            self.drawings(scale);
        }
        self.s.shapes.push(Shape::Unclip);
        for (n, d) in own.into_iter().take(count).enumerate() {
            let at = Rect::new(0.0, plot.h + n as f64 * each, plot.w, each);
            self.s.panes.push((d.key.clone(), at));
            self.path(vec![(0.0, at.y), (i.width, at.y)], c.outline, 1.0, false);
            self.pane(d, at, from, to, true);
        }
        self.price_lines(scale);
        self.latest(scale);
        self.pointer(scale);
        if own_left(i, count) > 0 {
            self.text(
                8.0,
                plot.h - LINE,
                format!("{} more below: make the window taller", own_left(i, count)),
                c.muted,
                Align::Left,
            );
        }
    }

    /// One quiet colour, painted first: it says nothing about up or down, and no label or line is ever behind it.
    fn likely(&mut self, scale: PriceScale) {
        let (i, plot) = (self.i, self.s.plot);
        let Some(last) = i.bars.last().filter(|_| i.view.shows("range")) else {
            return;
        };
        for (from, to, r) in super::price_range::boxes(i.ranges, i.tf) {
            // The range starts as its last candle ends, which may be part of the way through this chart's candle.
            let start = i.bars.len() as f64 - 1.0 + (r.at - last.time) as f64 / i.tf.max(1) as f64;
            let (a, b) = (i.port.x_of(start + from, plot.w), i.port.x_of(start + to, plot.w));
            for (half, alpha) in [(r.half_95, 0.07), (r.half_50, 0.10)] {
                let top = scale.y(r.price + half);
                self.fill(Rect::new(a, top, b - a, scale.y(r.price - half) - top), i.colours.muted, alpha);
            }
        }
    }

    fn mid(&self, index: f64) -> f64 {
        self.i.port.x_of(index + 0.5, self.s.plot.w)
    }

    fn grid(&mut self, scale: PriceScale, from: usize, to: usize) {
        let (i, c, plot) = (self.i, self.i.colours, self.s.plot);
        let on = i.view.shows("grid");
        // The latest price and its countdown are written here, not over a label.
        let taken = i
            .bars
            .last()
            .map(|b| scale.y(b.close))
            .map(|y| y - LINE..y + LINE * if i.view.shows("countdown") { 2.0 } else { 1.0 });
        for t in ticks(
            scale.min,
            scale.max,
            wanted_labels(plot.h, LINE * 1.5),
            i.digits,
        ) {
            let y = scale.y(t.value);
            if y < LINE / 2.0 || y > plot.h - LINE / 2.0 {
                continue;
            }
            if on {
                self.path(vec![(0.0, y), (plot.w, y)], c.outline, 0.5, false);
            }
            if !taken.as_ref().is_some_and(|r| r.contains(&y)) {
                self.text(plot.w + 8.0, y, t.text, c.axis, Align::Left);
            }
        }
        // Every so many candles, as far apart as a label needs.
        let step = ((86.0 / i.port.bar_width(plot.w)).ceil() as usize).max(1);
        let step = [1, 2, 3, 4, 6, 8, 12, 24, 48, 96, 192, 384]
            .into_iter()
            .find(|s| *s >= step)
            .unwrap_or(step);
        let y = self.s.time_axis.y + self.s.time_axis.h / 2.0;
        let mut day = i64::MIN;
        for n in (from..=to).filter(|n| n % step == 0) {
            let (x, t) = (self.mid(n as f64), i.bars[n].time + i.offset);
            if x < 24.0 || x > plot.w - 24.0 {
                continue;
            }
            let today = t.div_euclid(86_400);
            let words = if i.tf >= 86_400 || today != day {
                clock::day(t)
            } else {
                clock::hm(t)
            };
            day = today;
            if on {
                self.path(
                    vec![(x, 0.0), (x, self.s.time_axis.y)],
                    c.outline,
                    0.5,
                    false,
                );
            }
            self.text(x, y, words, c.axis, Align::Centre);
        }
        self.path(
            vec![(plot.w, 0.0), (plot.w, i.height)],
            c.outline,
            1.0,
            false,
        );
        self.path(
            vec![(0.0, self.s.time_axis.y), (i.width, self.s.time_axis.y)],
            c.outline,
            1.0,
            false,
        );
    }

    fn volume(&mut self, scale: PriceScale, from: usize, to: usize) {
        let (i, c, plot) = (self.i, self.i.colours, self.s.plot);
        if i.view.is_hidden("volume") || i.view.volume == "off" {
            return;
        }
        if i.view.volume != "bottom" {
            let rows = ((plot.h / 6.0) as usize).clamp(10, 120);
            let v = volume_at_price(&i.bars[from..=to], scale.min, scale.max, rows);
            let most = v.iter().copied().fold(0.0, f64::max);
            if most > 0.0 {
                let step = (scale.max - scale.min) / rows as f64;
                for (n, v) in v.into_iter().enumerate() {
                    let (top, bottom) = (
                        scale.y(scale.min + step * (n + 1) as f64),
                        scale.y(scale.min + step * n as f64),
                    );
                    let w = v / most * plot.w * 0.22;
                    let x = if i.view.volume == "left" {
                        0.0
                    } else {
                        plot.w - w
                    };
                    self.fill(
                        Rect::new(x, top, w, (bottom - top - 1.0).max(0.5)),
                        c.muted,
                        0.28,
                    );
                }
            }
            return;
        }
        let b = i.view.volume_box.unwrap_or(ChartBox::VOLUME);
        self.s.boxes.push(("volume".into(), b));
        let at = on_plot(b, plot);
        let shown: Vec<usize> = (from..=to)
            .filter(|n| at.has(self.mid(*n as f64), at.y))
            .collect();
        let most = shown.iter().map(|n| i.bars[*n].volume).fold(0.0, f64::max);
        if b != ChartBox::VOLUME {
            self.fill(at, c.surface, 0.55);
        }
        if most > 0.0 {
            let w = (i.port.bar_width(plot.w) * 0.7).max(1.0);
            for n in shown {
                let bar = &i.bars[n];
                let h = bar.volume / most * (at.h - LINE);
                let colour = if bar.close >= bar.open { c.up } else { c.down };
                self.fill(
                    Rect::new(self.mid(n as f64) - w / 2.0, at.bottom() - h, w, h),
                    colour,
                    0.38,
                );
            }
        }
        self.box_name("volume", "Volume", at);
    }

    /// The name of a box, which is how it is moved, and its edges while held.
    fn box_name(&mut self, key: &str, name: &str, at: Rect) {
        let c = self.i.colours;
        let held = self.i.held == Some(key);
        self.text(
            at.x + 6.0,
            at.y + LINE / 2.0 + 1.0,
            if held {
                format!("↔ {name}")
            } else {
                name.into()
            },
            c.muted,
            Align::Left,
        );
        if held {
            self.s.shapes.push(Shape::Frame {
                at,
                colour: c.last,
                width: 1.5,
            });
            for x in [at.x, at.x + at.w / 2.0, at.right()] {
                for y in [at.y, at.y + at.h / 2.0, at.bottom()] {
                    if (x, y) != (at.x + at.w / 2.0, at.y + at.h / 2.0) {
                        self.fill(Rect::new(x - 3.0, y - 3.0, 6.0, 6.0), c.last, 1.0);
                    }
                }
            }
        }
    }

    fn day(&mut self, scale: PriceScale) {
        let (i, plot) = (self.i, self.s.plot);
        let Some(d) = i.day.filter(|_| i.view.levels) else {
            return;
        };
        for (price, name, taken) in [
            (d.high, "Yesterday's high", d.high_taken),
            (d.low, "Yesterday's low", d.low_taken),
        ] {
            let y = scale.y(price);
            if (0.0..=plot.h).contains(&y) {
                self.path(vec![(0.0, y), (plot.w, y)], i.colours.level, 1.0, true);
                let words = if taken {
                    format!("{name}, passed today")
                } else {
                    name.into()
                };
                self.text(8.0, y - LINE / 2.0, words, i.colours.level, Align::Left);
            }
        }
    }

    fn zones(&mut self, scale: PriceScale) {
        let (i, c) = (self.i, self.i.colours);
        for d in i.studies.iter().filter(|d| !d.own_pane) {
            for z in &d.zones {
                let (a, b) = (
                    self.mid(index_of(i.bars, z.start, i.tf)),
                    self.mid(index_of(i.bars, z.end, i.tf)),
                );
                let at = Rect::new(
                    a,
                    scale.y(z.high),
                    (b - a).max(1.0),
                    scale.y(z.low) - scale.y(z.high),
                );
                self.fill(at, c.level, 0.10);
                self.text(
                    a + 4.0,
                    at.y + LINE / 2.0,
                    z.name.clone(),
                    c.muted,
                    Align::Left,
                );
            }
        }
    }

    fn candles(&mut self, scale: PriceScale, from: usize, to: usize) {
        let (i, c) = (self.i, self.i.colours);
        let made = (i.view.style == Style::HeikinAshi).then(|| heikin_ashi(&i.bars[..=to]));
        let bars = made.as_deref().unwrap_or(i.bars);
        if i.view.style == Style::Line {
            let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
            let (port, w) = (i.port.clone(), self.s.plot.w);
            self.series(
                &closes,
                from,
                to,
                |n| port.x_of(n as f64 + 0.5, w),
                |v| scale.y(v),
                c.last,
                1.6,
            );
            return;
        }
        let painted: Vec<_> = i
            .studies
            .iter()
            .filter_map(|d| d.extra.as_ref())
            .filter(|x| !x.bars.is_empty())
            .collect();
        let w = (i.port.bar_width(self.s.plot.w) * 0.72).max(1.0);
        for (n, b) in bars.iter().enumerate().take(to + 1).skip(from) {
            let x = self.mid(n as f64);
            let up = b.close >= b.open;
            let own = painted.iter().find_map(|x| x.bars.get(&n)).copied();
            let colour = own.unwrap_or(if up { c.up } else { c.down });
            self.fill(
                Rect::new(
                    x - 0.5,
                    scale.y(b.high),
                    1.0,
                    (scale.y(b.low) - scale.y(b.high)).max(1.0),
                ),
                colour,
                1.0,
            );
            let (top, bottom) = (scale.y(b.open.max(b.close)), scale.y(b.open.min(b.close)));
            let body = Rect::new(x - w / 2.0, top, w, (bottom - top).max(1.0));
            // Rising is hollow in this style, so direction shows without colour.
            if i.view.style == Style::Hollow && up && w > 3.0 {
                self.fill(body, c.background, 1.0);
                self.s.shapes.push(Shape::Frame {
                    at: body,
                    colour,
                    width: 1.0,
                });
            } else {
                self.fill(body, colour, 1.0);
            }
        }
    }

    fn overlays(&mut self, scale: PriceScale, from: usize, to: usize) {
        let i = self.i;
        let mut names = LINE / 2.0 + 4.0;
        for (n, d) in i.studies.iter().filter(|d| !d.own_pane).enumerate() {
            let colour = d
                .colours
                .first()
                .copied()
                .flatten()
                .unwrap_or(LINES[n % LINES.len()]);
            self.lines(d, from, to, &|v| scale.y(v), colour, self.s.plot);
            // Each line's name is by its colour, so it can be told apart without it.
            self.path(vec![(8.0, names), (22.0, names)], colour, 2.0, false);
            self.text(27.0, names, d.name.clone(), i.colours.muted, Align::Left);
            names += LINE;
        }
    }

    /// The lines of one study, each by what it is.
    fn lines(
        &mut self,
        d: &Drawn,
        from: usize,
        to: usize,
        y: &dyn Fn(f64) -> f64,
        colour: u32,
        at: Rect,
    ) {
        let c = self.i.colours;
        let (port, w) = (self.i.port.clone(), self.s.plot.w);
        let x = |n: usize| port.x_of(n as f64 + 0.5, w);
        let zero = y(0.0).clamp(at.y, at.bottom());
        for (n, line) in d.lines.iter().enumerate() {
            let flag = |k: usize| d.flags.get(k).copied().flatten().unwrap_or(true);
            let own = d.colours.get(n).copied().flatten();
            match d.role(n) {
                "histogram" => {
                    let bar = (port.bar_width(w) * 0.6).max(1.0);
                    for k in from..=to {
                        let v = d.at(n, k);
                        if v.is_finite() {
                            let (top, bottom) = (y(v).min(zero), y(v).max(zero));
                            self.fill(
                                Rect::new(x(k) - bar / 2.0, top, bar, (bottom - top).max(1.0)),
                                own.unwrap_or(if v >= 0.0 { c.up } else { c.down }),
                                0.55,
                            );
                        }
                    }
                }
                role @ ("dots" | "mark_up" | "mark_down") => {
                    for k in from..=to {
                        let v = d.at(n, k);
                        if !v.is_finite() {
                            continue;
                        }
                        match role {
                            "dots" => self.fill(
                                Rect::new(x(k) - 1.5, y(v) - 1.5, 3.0, 3.0),
                                own.unwrap_or(if flag(k) { c.up } else { c.down }),
                                1.0,
                            ),
                            "mark_up" => {
                                self.text(x(k), y(v) + LINE * 0.7, "▲", c.up, Align::Centre)
                            }
                            _ => self.text(x(k), y(v) - LINE * 0.7, "▼", c.down, Align::Centre),
                        }
                    }
                }
                "trend" => {
                    for up in [true, false] {
                        let part: Vec<f64> = (0..line.len())
                            .map(|k| if flag(k) == up { line[k] } else { f64::NAN })
                            .collect();
                        self.series(&part, from, to, x, y, if up { c.up } else { c.down }, 1.8);
                    }
                }
                "middle" => self.series(line, from, to, x, y, c.muted, 1.0),
                "signal" => self.series(line, from, to, x, y, LINES[1], 1.2),
                "cloud_a" => self.series(line, from, to, x, y, c.up, 1.0),
                "cloud_b" => self.series(line, from, to, x, y, c.down, 1.0),
                _ => self.series(
                    line,
                    from,
                    to,
                    x,
                    y,
                    own.unwrap_or(colour),
                    d.widths.get(n).map_or(1.5, |w| w + 0.3),
                ),
            }
        }
    }

    /// The ground a script coloured behind some candles.
    fn grounds(&mut self, from: usize, to: usize) {
        let (i, plot) = (self.i, self.s.plot);
        let w = i.port.bar_width(plot.w);
        for (n, colour, alpha) in i
            .studies
            .iter()
            .filter(|d| !d.own_pane)
            .filter_map(|d| d.extra.as_ref())
            .flat_map(|x| &x.backs)
            .filter(|b| (from..=to).contains(&b.0))
        {
            self.fill(
                Rect::new(self.mid(*n as f64) - w / 2.0, 0.0, w, plot.h),
                *colour,
                *alpha,
            );
        }
    }

    /// What scripts put on the candles besides their lines.
    fn scripts(&mut self, scale: PriceScale) {
        let (i, c, plot) = (self.i, self.i.colours, self.s.plot);
        for x in i
            .studies
            .iter()
            .filter(|d| !d.own_pane)
            .filter_map(|d| d.extra.as_ref())
        {
            for (price, name, colour) in &x.levels {
                let (y, colour) = (scale.y(*price), colour.unwrap_or(c.level));
                self.path(vec![(0.0, y), (plot.w, y)], colour, 1.0, true);
                if !name.is_empty() {
                    self.text(
                        plot.w - 6.0,
                        y - LINE / 2.0,
                        name.clone(),
                        colour,
                        Align::Right,
                    );
                }
            }
            for s in &x.segments {
                let (a, b) = (
                    self.mid(index_of(i.bars, s.t1, i.tf)),
                    self.mid(index_of(i.bars, s.t2, i.tf)),
                );
                self.path(
                    vec![(a, scale.y(s.p1)), (b, scale.y(s.p2))],
                    s.colour.unwrap_or(c.level),
                    s.width,
                    false,
                );
            }
            for m in &x.marks {
                let at = self.mid(m.at as f64);
                if at < 0.0 || at > plot.w {
                    continue;
                }
                let sign = m.up.map_or("", |u| if u { "▲" } else { "▼" });
                let colour = m.colour.unwrap_or(match m.up {
                    Some(true) => c.up,
                    Some(false) => c.down,
                    None => c.text,
                });
                let y = scale.y(m.price) + if m.under { LINE * 0.7 } else { -LINE * 0.7 };
                self.text(
                    at,
                    y,
                    format!("{sign} {}", m.words).trim().to_string(),
                    colour,
                    Align::Centre,
                );
            }
            for t in &x.tables {
                self.table(t);
            }
        }
    }

    /// A script's table, in the corner or along the edge it asked for.
    fn table(&mut self, t: &super::scripts::Table) {
        let (c, plot) = (self.i.colours, self.s.plot);
        let columns = t.rows.first().map_or(0, Vec::len);
        let wide: Vec<f64> = (0..columns)
            .map(|k| {
                t.rows
                    .iter()
                    .map(|r| text_width(&r[k].0))
                    .fold(0.0, f64::max)
                    + 12.0
            })
            .collect();
        let (w, h) = (wide.iter().sum::<f64>(), t.rows.len() as f64 * (LINE + 4.0));
        let along = |a: bool, b: bool, room: f64, size: f64| {
            if a {
                8.0
            } else if b {
                (room - size - 8.0).max(8.0)
            } else {
                ((room - size) / 2.0).max(8.0)
            }
        };
        let x = along(
            t.place.contains("left"),
            t.place.contains("right"),
            plot.w,
            w,
        );
        let y = along(
            t.place.contains("top"),
            t.place.contains("bottom"),
            plot.h,
            h,
        );
        self.fill(Rect::new(x, y, w, h), c.surface, 0.88);
        for (n, r) in t.rows.iter().enumerate() {
            let (top, mut left) = (y + n as f64 * (LINE + 4.0), x);
            for (k, (words, ground)) in r.iter().enumerate() {
                let ink = ground.map_or(c.text, |g| {
                    let (r, g, b) = super::colours::rgb(g);
                    if 0.299 * r + 0.587 * g + 0.114 * b > 0.55 {
                        0x10151B
                    } else {
                        0xFFFFFF
                    }
                });
                if let Some(g) = ground {
                    self.fill(Rect::new(left, top, wide[k], LINE + 4.0), *g, 1.0);
                }
                self.text(
                    left + 6.0,
                    top + LINE / 2.0 + 2.0,
                    words.clone(),
                    ink,
                    Align::Left,
                );
                left += wide[k];
            }
        }
    }

    fn notes(&mut self, scale: PriceScale) {
        let (i, c, plot) = (self.i, self.i.colours, self.s.plot);
        // Words that would cover others move on, away from their candle.
        let mut taken: Vec<Rect> = vec![];
        for n in i.notes {
            let y = scale.y(n.price);
            let colour = match n.tone {
                _ if n.past => c.muted,
                Tone::Up => c.up,
                Tone::Down => c.down,
                Tone::Plain => c.text,
            };
            if n.to > n.from {
                self.path(
                    vec![(self.mid(n.from as f64), y), (self.mid(n.to as f64), y)],
                    colour,
                    1.0,
                    n.past,
                );
            }
            let (half, by) = (
                text_width(&n.words) / 2.0,
                if n.under { LINE } else { -LINE },
            );
            let x = self.mid(n.at as f64);
            if x < 0.0 || x > plot.w {
                continue;
            }
            let x = x.clamp(
                (half + 4.0).min(plot.w / 2.0),
                (plot.w - half - 4.0).max(plot.w / 2.0),
            );
            let mut at = y + by * 0.8;
            for _ in 0..6 {
                let r = Rect::new(x - half, at - LINE / 2.0, half * 2.0, LINE);
                if !taken.iter().any(|t| {
                    t.x < r.right() && r.x < t.right() && t.y < r.bottom() && r.y < t.bottom()
                }) {
                    break;
                }
                at += by;
            }
            taken.push(Rect::new(x - half, at - LINE / 2.0, half * 2.0, LINE));
            self.text(x, at, n.words.clone(), colour, Align::Centre);
        }
    }

    fn compare(&mut self, scale: PriceScale, from: usize, to: usize) {
        let i = self.i;
        let Some((name, other)) = i.compare else {
            return;
        };
        let Some((values, pct)) = compared(i.bars, other, from, to) else {
            return;
        };
        let (port, w) = (i.port.clone(), self.s.plot.w);
        self.series(
            &values,
            from,
            to,
            |n| port.x_of(n as f64 + 0.5, w),
            |v| scale.y(v),
            LINES[7],
            1.4,
        );
        if let Some(v) = values[..=to].iter().rev().find(|v| v.is_finite()) {
            let words = format!(
                "{name} {}{:.2}%",
                if pct < 0.0 { "▼ −" } else { "▲ +" },
                pct.abs()
            );
            self.text(
                w - 8.0,
                scale.y(*v) - LINE * 0.7,
                words,
                LINES[7],
                Align::Right,
            );
        }
    }

    fn boxed(&mut self, from: usize, to: usize) {
        let (i, plot) = (self.i, self.s.plot);
        for d in i.studies.iter().filter(|d| d.own_pane) {
            let Some(b) = i.view.boxes.get(&d.key) else {
                continue;
            };
            let at = on_plot(*b, plot);
            self.s.boxes.push((d.key.clone(), *b));
            self.fill(at, i.colours.surface, 0.72);
            // Bars stay under their own candles: a shorter box shows fewer of them.
            let first = i.port.index_at(at.x, plot.w).floor().max(from as f64) as usize;
            let last = (i.port.index_at(at.right(), plot.w).floor().max(0.0) as usize).min(to);
            if first <= last {
                self.s.shapes.push(Shape::Clip(at));
                self.pane(d, at, first, last, false);
                self.s.shapes.push(Shape::Unclip);
                self.s.shapes.push(Shape::Clip(plot));
            }
            self.box_name(&d.key, "", at);
        }
    }

    fn pane(&mut self, d: &Drawn, at: Rect, from: usize, to: usize, axis: bool) {
        let c = self.i.colours;
        let latest = d.at(0, self.i.bars.len() - 1);
        let words = if latest.is_finite() {
            format!("{}  {}", d.name, studies::value(latest))
        } else {
            d.name.clone()
        };
        if let Some((lo, hi)) = d.scale(from, to) {
            let (top, h) = (at.y + LINE + 3.0, (at.h - LINE - 8.0).max(8.0));
            let y = move |v: f64| top + h * (1.0 - (v - lo) / (hi - lo));
            for l in d.levels.iter().filter(|l| (lo..=hi).contains(*l)) {
                self.path(
                    vec![(at.x, y(*l)), (at.right(), y(*l))],
                    c.outline,
                    1.0,
                    true,
                );
                if axis {
                    self.text(
                        at.right() + 8.0,
                        y(*l),
                        studies::value(*l),
                        c.axis,
                        Align::Left,
                    );
                }
            }
            self.lines(d, from, to, &y, LINES[0], Rect::new(at.x, top, at.w, h));
        } else {
            self.text(
                at.x + at.w / 2.0,
                at.y + at.h / 2.0,
                "Needs more candles",
                c.muted,
                Align::Centre,
            );
        }
        self.text(
            at.x + if axis { 8.0 } else { 20.0 },
            at.y + LINE / 2.0 + 1.0,
            words,
            c.text,
            Align::Left,
        );
    }

    fn drawings(&mut self, scale: PriceScale) {
        let (i, c, plot) = (self.i, self.i.colours, self.s.plot);
        for d in i.copied.iter().chain(i.drawings) {
            let colour = parse(&d.colour).unwrap_or(c.level);
            let (x1, x2) = (
                self.mid(index_of(i.bars, d.t1, i.tf)),
                self.mid(index_of(i.bars, d.t2, i.tf)),
            );
            let (y1, y2) = (scale.y(d.p1), scale.y(d.p2));
            let w = d.width as f64 + 0.3;
            match d.kind {
                Kind::Horizontal => {
                    self.path(vec![(0.0, y1), (plot.w, y1)], colour, w, false);
                    self.text(
                        plot.w - 6.0,
                        y1 - LINE / 2.0,
                        format_price(d.p1, i.digits),
                        colour,
                        Align::Right,
                    );
                }
                Kind::Trend => self.path(vec![(x1, y1), (x2, y2)], colour, w, false),
                Kind::Text => {
                    // Its colour is the bar beside it, so the words can always be read.
                    self.fill(
                        Rect::new(x1, y1 - LINE / 2.0, 1.5 + d.width as f64, LINE),
                        colour,
                        1.0,
                    );
                    self.text(
                        x1 + 6.0 + d.width as f64,
                        y1,
                        d.words.clone(),
                        c.text,
                        Align::Left,
                    );
                }
                Kind::Rectangle => {
                    let at = Rect::new(x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs());
                    self.fill(at, colour, 0.12);
                    self.s.shapes.push(Shape::Frame {
                        at,
                        colour,
                        width: w,
                    });
                }
                Kind::Fibonacci => {
                    for l in FIB {
                        let y = scale.y(d.fib(l));
                        self.path(vec![(x1.min(x2), y), (x1.max(x2), y)], colour, w, false);
                        let pct = format!(
                            "{}%  {}",
                            super::money::plain((l * 1000.0).round() / 10.0),
                            format_price(d.fib(l), i.digits)
                        );
                        self.text(x1.min(x2) + 4.0, y - LINE / 2.0, pct, colour, Align::Left);
                    }
                }
            }
            if !d.words.is_empty() {
                match d.kind {
                    Kind::Horizontal => {
                        self.text(6.0, y1 - LINE / 2.0, d.words.clone(), c.text, Align::Left)
                    }
                    // On the side the line leaves free: under one that rises, over one that falls.
                    Kind::Trend => {
                        let ((x, y), (_, end)) = if x1 <= x2 {
                            ((x1, y1), (x2, y2))
                        } else {
                            ((x2, y2), (x1, y1))
                        };
                        self.text(
                            x + 4.0,
                            y + (LINE / 2.0 + 1.0) * if end < y { 1.0 } else { -1.0 },
                            d.words.clone(),
                            c.text,
                            Align::Left,
                        );
                    }
                    Kind::Rectangle => self.text(
                        x1.min(x2) + 4.0,
                        y1.min(y2) - LINE / 2.0 - 1.0,
                        d.words.clone(),
                        c.text,
                        Align::Left,
                    ),
                    Kind::Fibonacci => self.text(
                        x1.min(x2) + 4.0,
                        y1.max(y2) + LINE / 2.0 + 1.0,
                        d.words.clone(),
                        c.text,
                        Align::Left,
                    ),
                    Kind::Text => {}
                }
            }
            if i.chosen == Some(d.id.as_str()) {
                let ends = if d.kind.one_point() {
                    vec![(x1, y1)]
                } else {
                    vec![(x1, y1), (x2, y2)]
                };
                for (x, y) in ends {
                    self.fill(Rect::new(x - 4.0, y - 4.0, 8.0, 8.0), c.last, 1.0);
                }
            }
        }
    }

    fn price_lines(&mut self, scale: PriceScale) {
        let (i, c, plot) = (self.i, self.i.colours, self.s.plot);
        let shown: Vec<&PriceLine> = i
            .lines
            .iter()
            .filter(|l| match l.id {
                LineId::Trade(..) => i.view.shows("trades"),
                LineId::Alert(_) => i.view.shows("alerts"),
                LineId::Draft(_) => true,
            })
            .filter(|l| l.price > 0.0 && (-1.0..=plot.h + 1.0).contains(&scale.y(l.price)))
            .collect();
        let ys = shown
            .iter()
            .enumerate()
            .map(|(n, l)| (n, scale.y(l.price)))
            .collect();
        for (n, at) in spread_out(ys, LINE + 4.0, LINE, plot.h - LINE) {
            let l = shown[n];
            let y = scale.y(l.price);
            let colour = match l.tone {
                Tone::Up => c.up,
                Tone::Down => c.down,
                Tone::Plain => c.last,
            };
            let dash = !matches!(
                l.id,
                LineId::Trade(_, Line::Entry) | LineId::Draft(Line::Entry)
            );
            self.path(vec![(0.0, y), (plot.w, y)], colour, 1.2, dash);
            let words = format!("{}{}", if l.drags { "↕ " } else { "" }, l.label);
            let x = (plot.w * 0.5 - text_width(&words) / 2.0).max(8.0);
            let ink = if l.tone == Tone::Plain {
                0x000000
            } else {
                c.on_direction
            };
            let tag = self.tag(x, at, &words, colour, ink);
            self.tag(
                plot.w + 1.0,
                at,
                &format_price(l.price, i.digits),
                colour,
                ink,
            );
            self.s.handles.push((l.id.clone(), y, tag, l.drags));
        }
    }

    fn latest(&mut self, scale: PriceScale) {
        let (i, c, plot) = (self.i, self.i.colours, self.s.plot);
        let Some(last) = i.bars.last() else { return };
        if let Some(q) = i.quote.filter(|_| i.view.shows("quotes")) {
            for (price, name) in [(q.ask, "Ask"), (q.bid, "Bid")] {
                let y = scale.y(price);
                if (0.0..=plot.h).contains(&y) {
                    self.path(vec![(0.0, y), (plot.w, y)], c.muted, 0.8, true);
                    self.text(
                        plot.w - 6.0,
                        if name == "Ask" {
                            y - LINE / 2.0
                        } else {
                            y + LINE / 2.0
                        },
                        name,
                        c.muted,
                        Align::Right,
                    );
                }
            }
        }
        let y = scale.y(last.close);
        if !(0.0..=plot.h).contains(&y) {
            return;
        }
        let words = format_price(last.close, i.digits);
        self.fill(
            Rect::new(
                plot.w + 1.0,
                y - LINE / 2.0 - 1.0,
                self.s.price_axis.w - 1.0,
                LINE + 2.0,
            ),
            c.last,
            1.0,
        );
        self.text(plot.w + 8.0, y, words, 0x000000, Align::Left);
        let left = last.time + i.tf - i.now;
        if i.view.shows("countdown") && (0..=i.tf).contains(&left) && y + LINE * 2.0 < plot.h {
            self.text(
                plot.w + 8.0,
                y + LINE + 1.0,
                clock::left(left),
                c.muted,
                Align::Left,
            );
        }
    }

    fn pointer(&mut self, scale: PriceScale) {
        let (i, c, plot) = (self.i, self.i.colours, self.s.plot);
        let Some((x, y)) = i
            .pointer
            .filter(|(x, _)| i.view.shows("crosshair") && *x < plot.w)
        else {
            return;
        };
        let n = i.port.index_at(x, plot.w).floor();
        let x = self.mid(n);
        self.path(vec![(x, 0.0), (x, self.s.time_axis.y)], c.axis, 0.8, true);
        if plot.has(1.0, y) {
            self.path(vec![(0.0, y), (plot.w, y)], c.axis, 0.8, true);
            self.tag(
                plot.w + 1.0,
                y,
                &format_price(scale.price(y), i.digits),
                c.axis,
                c.background,
            );
        }
        let Some(b) = (n >= 0.0).then(|| i.bars.get(n as usize)).flatten() else {
            return;
        };
        let time = b.time + i.offset;
        let when = if i.tf >= 86_400 {
            clock::day(time)
        } else {
            clock::full(time)
        };
        let half = text_width(&when) / 2.0 + 5.0;
        self.tag(
            (x - half).clamp(0.0, (plot.w - half * 2.0).max(0.0)),
            self.s.time_axis.y + self.s.time_axis.h / 2.0,
            &when,
            c.axis,
            c.background,
        );
        let p = |v| format_price(v, i.digits);
        let move_ = b.close - b.open;
        let words = format!(
            "Open {}  High {}  Low {}  Close {}  {}{}",
            p(b.open),
            p(b.high),
            p(b.low),
            p(b.close),
            if move_ > 0.0 {
                "▲ +"
            } else if move_ < 0.0 {
                "▼ −"
            } else {
                ""
            },
            p(move_.abs())
        );
        let names = i.studies.iter().filter(|d| !d.own_pane).count() as f64;
        self.text(
            8.0,
            LINE / 2.0 + 4.0 + names * LINE,
            words,
            c.text,
            Align::Left,
        );
    }
}

fn own_left(i: &Input, count: usize) -> usize {
    i.studies
        .iter()
        .filter(|d| d.own_pane && !i.view.boxes.contains_key(&d.key))
        .count()
        - count
}

pub fn on_plot(b: ChartBox, plot: Rect) -> Rect {
    Rect::new(b.x * plot.w, b.y * plot.h, b.w * plot.w, b.h * plot.h)
}

impl Scene {
    /// What a press here would take hold of. A box is taken by its name, or by
    /// its edges once it is held, so it never gets in the way of the chart.
    pub fn under(&self, x: f64, y: f64, held: Option<&str>) -> Under {
        if self.price_axis.has(x, y) {
            return Under::PriceAxis;
        }
        if self.time_axis.has(x, y) {
            return Under::TimeAxis;
        }
        if let Some((key, at)) = self.panes.iter().find(|p| p.1.has(x, y)) {
            let _ = at;
            return Under::Pane(key.clone());
        }
        if !self.plot.has(x, y) {
            return Under::Nothing;
        }
        // The labels first: they are moved apart, the lines may share a price.
        if let Some(h) = self.handles.iter().rev().find(|h| h.2.has(x, y)) {
            return Under::Line(h.0.clone(), h.3);
        }
        for (key, b) in self.boxes.iter().rev() {
            if held == Some(key) {
                if let Some(grip) = b.grip_at(x, y, self.plot.w, self.plot.h) {
                    return Under::Box(key.clone(), grip);
                }
            }
            let at = on_plot(*b, self.plot);
            if Rect::new(at.x, at.y, at.w.min(150.0), LINE + 4.0).has(x, y) {
                return Under::Box(key.clone(), "move");
            }
        }
        let near = self
            .handles
            .iter()
            .filter(|h| (h.1 - y).abs() <= 5.0)
            .min_by(|a, b| (a.1 - y).abs().total_cmp(&(b.1 - y).abs()));
        near.map_or(Under::Plot, |h| Under::Line(h.0.clone(), h.3))
    }
}

/// The same picture as an SVG, to look at one without a window.
pub fn svg(s: &Scene, width: f64, height: f64) -> String {
    let esc = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;");
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" font-family="sans-serif">"#
    );
    let mut open = 0;
    for (n, shape) in s.shapes.iter().enumerate() {
        out += &match shape {
            Shape::Fill { at, colour, alpha } => format!(
                r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#{colour:06x}" fill-opacity="{alpha}"/>"##,
                at.x, at.y, at.w, at.h
            ),
            Shape::Frame { at, colour, width } => format!(
                r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="none" stroke="#{colour:06x}" stroke-width="{width}"/>"##,
                at.x, at.y, at.w, at.h
            ),
            Shape::Path {
                points,
                colour,
                alpha,
                width,
                dash,
            } => {
                let p: Vec<String> = points
                    .iter()
                    .map(|(x, y)| format!("{x:.1},{y:.1}"))
                    .collect();
                format!(
                    r##"<polyline points="{}" fill="none" stroke="#{colour:06x}" stroke-opacity="{alpha}" stroke-width="{width}"{}/>"##,
                    p.join(" "),
                    if *dash {
                        r#" stroke-dasharray="5 4""#
                    } else {
                        ""
                    }
                )
            }
            Shape::Text {
                x,
                y,
                text,
                colour,
                size,
                align,
            } => {
                let anchor = match align {
                    Align::Left => "start",
                    Align::Centre => "middle",
                    Align::Right => "end",
                };
                format!(
                    r##"<text x="{x:.1}" y="{y:.1}" fill="#{colour:06x}" font-size="{size}" text-anchor="{anchor}" dominant-baseline="central">{}</text>"##,
                    esc(text)
                )
            }
            Shape::Clip(r) => {
                open += 1;
                format!(
                    r#"<clipPath id="c{n}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath><g clip-path="url(#c{n})">"#,
                    r.x, r.y, r.w, r.h
                )
            }
            Shape::Unclip => {
                let end = if open > 0 { "</g>" } else { "" };
                open = open.max(1) - 1;
                end.to_string()
            }
        };
    }
    out + "</g>".repeat(open).as_str() + "</svg>"
}

#[cfg(test)]
mod tests {
    use super::super::colours::{colours, Palette};
    use super::*;
    use serde_json::json;

    pub fn market(n: usize) -> Vec<Bar> {
        let mut last = 4000.0;
        (0..n)
            .map(|i| {
                let t = i as f64;
                let close = 4000.0 + (t / 19.0).sin() * 24.0 + (t / 5.0).sin() * 6.0 + t * 0.05;
                let b = Bar {
                    time: 1_798_000_200 + i as i64 * 900,
                    open: last,
                    close,
                    high: f64::max(last, close) + 2.0 + (t * 1.7).sin().abs() * 3.0,
                    low: f64::min(last, close) - 2.0 - (t * 2.3).cos().abs() * 3.0,
                    volume: 100.0 + (t * 0.9).sin().abs() * 400.0,
                };
                last = close;
                b
            })
            .collect()
    }

    struct World {
        bars: Vec<Bar>,
        view: View,
        port: Viewport,
        lines: Vec<PriceLine>,
        studies: Vec<Drawn>,
        drawings: Vec<Drawing>,
        copied: Vec<Drawing>,
        held: Option<&'static str>,
        dark: bool,
        ranges: Vec<super::super::price_range::PriceRange>,
    }

    impl World {
        fn new(view: View) -> Self {
            let bars = market(300);
            let mut port = Viewport::default();
            port.reset(bars.len(), 930.0);
            let studies = studies::compute(&bars, &view.drawn(), &view.settings);
            Self {
                bars,
                view,
                port,
                lines: Vec::new(),
                studies,
                drawings: Vec::new(),
                copied: Vec::new(),
                held: None,
                dark: true,
                ranges: Vec::new(),
            }
        }

        fn scene(&self) -> Scene {
            let last = self.bars.last().unwrap();
            let q = Quote::new("XAUUSD", last.close, last.close + 0.3);
            build(&Input {
                width: 1000.0,
                height: 600.0,
                bars: &self.bars,
                tf: 900,
                digits: 2,
                view: &self.view,
                port: &self.port,
                quote: Some(&q),
                studies: &self.studies,
                drawings: &self.drawings,
                copied: &self.copied,
                chosen: None,
                lines: &self.lines,
                notes: &[],
                day: Some(DayLevels {
                    high: 4030.0,
                    low: 3985.0,
                    high_taken: true,
                    low_taken: false,
                }),
                compare: None,
                ranges: &self.ranges,
                pointer: Some((400.0, 200.0)),
                held: self.held,
                now: last.time + 176,
                offset: 0,
                colours: colours(self.dark, Palette::ColourBlind),
            })
        }
    }

    #[test]
    fn the_likely_range_is_painted_first_and_only_when_it_is_asked_for() {
        let mut w = World::new(View::default());
        let last = *w.bars.last().unwrap();
        w.ranges = vec![super::super::price_range::PriceRange { hours: 1, at: last.time, price: last.close, half_50: 1.0, half_95: 3.0 }];
        w.port.first -= 0.0;
        let faint = |s: &Scene| s.shapes.iter().take(6).filter(|x| matches!(x, Shape::Fill { alpha, .. } if *alpha == 0.07 || *alpha == 0.10)).count();
        assert_eq!(faint(&w.scene()), 0);
        w.view.show("range", true);
        // Ground, clip, the two shades, unclip: before the grid and every label.
        assert_eq!(faint(&w.scene()), 2);
    }

    fn has(s: &Scene, words: &str) -> bool {
        s.shapes
            .iter()
            .any(|x| matches!(x, Shape::Text { text, .. } if text.contains(words)))
    }

    fn line(id: LineId, price: f64, label: &str, drags: bool) -> PriceLine {
        PriceLine {
            id,
            price,
            label: label.into(),
            tone: Tone::Up,
            drags,
        }
    }

    #[test]
    fn both_axes_can_be_taken_hold_of_and_the_words_are_there() {
        let w = World::new(View::default());
        let s = w.scene();
        assert_eq!(s.under(980.0, 100.0, None), Under::PriceAxis);
        assert_eq!(s.under(100.0, 595.0, None), Under::TimeAxis);
        assert_eq!(s.under(300.0, 100.0, None), Under::Plot);
        for words in [
            "Bid",
            "Ask",
            "12:04",
            "Yesterday's high, passed today",
            "Volume",
            "Open ",
        ] {
            assert!(has(&s, words), "{words}");
        }
    }

    #[test]
    fn what_is_switched_off_is_not_drawn() {
        let mut v = View::default();
        for k in ["quotes", "countdown", "crosshair", "trades", "grid"] {
            v.show(k, false);
        }
        v.volume = "off".into();
        v.levels = false;
        let mut w = World::new(v);
        w.lines = vec![line(
            LineId::Trade(1, Line::Entry),
            4005.0,
            "▲ Buy 0.10",
            false,
        )];
        let s = w.scene();
        for words in ["Bid", "12:04", "Yesterday", "Volume", "▲ Buy", "Open "] {
            assert!(!has(&s, words), "{words}");
        }
        assert!(s.handles.is_empty());
    }

    #[test]
    fn words_and_copied_drawings_are_on_the_chart() {
        let mut w = World::new(View::default());
        let (t, p) = (w.bars[290].time, w.bars[290].close);
        w.drawings = vec![
            Drawing {
                words: "Supply here".into(),
                ..Drawing::new(Kind::Text, t, p)
            },
            Drawing {
                words: "Weekly".into(),
                ..Drawing::new(Kind::Horizontal, t, p)
            },
        ];
        w.copied = vec![Drawing {
            words: "Theirs".into(),
            ..Drawing::new(Kind::Horizontal, t, p)
        }];
        let s = w.scene();
        for words in ["Supply here", "Weekly", "Theirs"] {
            assert!(has(&s, words), "{words}");
        }
        w.view.show("drawings", false);
        let s = w.scene();
        assert!(!has(&s, "Supply here") && !has(&s, "Theirs"));
    }

    #[test]
    fn a_stop_can_be_dragged_even_where_two_lines_meet() {
        let mut w = World::new(View::default());
        w.lines = vec![
            line(LineId::Trade(1, Line::Entry), 4005.0, "▲ Buy 0.10", false),
            line(LineId::Trade(1, Line::Stop), 4004.9, "Stop −£10.00", true),
        ];
        let s = w.scene();
        assert_eq!(s.handles.len(), 2);
        let (a, b) = (s.handles[0].2, s.handles[1].2);
        assert!(
            a.bottom() <= b.y + 0.01 || b.bottom() <= a.y + 0.01,
            "the labels overlap"
        );
        let stop = s
            .handles
            .iter()
            .find(|h| h.0 == LineId::Trade(1, Line::Stop))
            .unwrap();
        assert_eq!(
            s.under(stop.2.x + 3.0, stop.2.y + 3.0, None),
            Under::Line(LineId::Trade(1, Line::Stop), true)
        );
        assert!(has(&s, "↕ Stop −£10.00") && has(&s, "▲ Buy 0.10"));
        // A line past the edge of the chart is not drawn at a wrong price.
        w.lines[0].price = 9000.0;
        assert_eq!(w.scene().handles.len(), 1);
    }

    #[test]
    fn a_study_sits_in_its_pane_or_where_it_is_put() {
        let mut v = View::default();
        v.study("rsi", true);
        v.study("macd", true);
        let s = World::new(v.clone()).scene();
        assert_eq!(s.panes.len(), 2);
        assert_eq!(
            s.under(300.0, s.panes[0].1.y + 20.0, None),
            Under::Pane("rsi".into())
        );
        v.place(
            "rsi",
            Some(ChartBox {
                x: 0.3,
                y: 0.06,
                w: 0.5,
                h: 0.24,
            }),
        );
        let mut w = World::new(v);
        w.held = Some("rsi");
        let s = w.scene();
        assert_eq!((s.panes.len(), s.boxes.len()), (1, 2));
        let at = on_plot(s.boxes[1].1, s.plot);
        assert_eq!(
            s.under(at.x + 20.0, at.y + 8.0, None),
            Under::Box("rsi".into(), "move")
        );
        assert_eq!(
            s.under(at.right(), at.y + at.h / 2.0, Some("rsi")),
            Under::Box("rsi".into(), "e")
        );
        // The inside of a box that is not held is still the chart.
        assert_eq!(s.under(at.x + 200.0, at.y + 80.0, None), Under::Plot);
    }

    #[test]
    fn volume_keeps_its_place_as_a_share_of_the_plot() {
        let mut v = View::default();
        v.place(
            "volume",
            Some(ChartBox {
                x: 0.5,
                y: 0.5,
                w: 0.25,
                h: 0.25,
            }),
        );
        let s = World::new(v).scene();
        let at = on_plot(s.boxes[0].1, s.plot);
        assert!((at.x - s.plot.w / 2.0).abs() < 1e-9 && (at.h - s.plot.h / 4.0).abs() < 1e-9);
    }

    #[test]
    fn nothing_breaks_with_no_candles_or_no_room() {
        let mut w = World::new(View::default());
        w.bars.clear();
        w.studies.clear();
        let i = |width, height| {
            build(&Input {
                width,
                height,
                bars: &w.bars,
                tf: 900,
                digits: 2,
                view: &w.view,
                port: &w.port,
                quote: None,
                studies: &[],
                drawings: &[],
                copied: &[],
                chosen: None,
                lines: &[],
                notes: &[],
                day: None,
                compare: None,
                ranges: &[],
                pointer: None,
                held: None,
                now: 0,
                offset: 0,
                colours: colours(true, Palette::Standard),
            })
        };
        assert!(i(500.0, 300.0).scale.is_none());
        assert!(i(1.0, 1.0).scale.is_none());
        assert_eq!(pane_room(4, 400.0), (4, 60.0));
        assert_eq!(pane_room(3, 100.0), (0, 0.0));
        assert_eq!(pane_room(1, 200.0), (1, 60.0));
    }

    #[test]
    fn another_market_is_level_at_the_first_candle_shown() {
        let bars = market(50);
        let other: Vec<Bar> = bars
            .iter()
            .map(|b| Bar {
                close: b.close / 2.0,
                ..*b
            })
            .collect();
        let (v, pct) = compared(&bars, &other, 10, 49).unwrap();
        assert!(v[9].is_nan() && (v[49] - bars[49].close).abs() < 1e-6);
        assert!((pct - (bars[49].close / bars[10].close - 1.0) * 100.0).abs() < 1e-9);
        assert!(compared(&bars, &[], 0, 5).is_none());
    }

    /// Writes pictures to look at when TALYON_PICTURES names a folder.
    #[test]
    fn a_picture_can_be_made() {
        let mut v = View::default();
        for k in ["ema20", "ema50", "bollinger", "rsi", "macd", "supertrend"] {
            v.study(k, true);
        }
        v.place(
            "rsi",
            Some(ChartBox {
                x: 0.02,
                y: 0.62,
                w: 0.4,
                h: 0.24,
            }),
        );
        assert!(studies::set(&mut v.settings, "ema50", "period", json!(34)));
        let mut w = World::new(v);
        w.held = Some("rsi");
        w.lines = vec![
            line(
                LineId::Trade(1, Line::Entry),
                4005.0,
                "▲ Buy 0.10  ▲ +£24.57",
                false,
            ),
            PriceLine {
                tone: Tone::Down,
                ..line(
                    LineId::Trade(1, Line::Stop),
                    3994.0,
                    "Stop  ▼ −£88.00",
                    true,
                )
            },
            line(
                LineId::Trade(1, Line::Target),
                4028.0,
                "Target  ▲ +£184.00",
                true,
            ),
        ];
        let mut d = Drawing::new(Kind::Trend, w.bars[210].time, 3990.0);
        (d.t2, d.p2) = (w.bars[290].time, 4030.0);
        w.drawings.push(d);
        let dark = svg(&w.scene(), 1000.0, 600.0);
        assert!(dark.contains("EMA 34") && !dark.contains("NaN"));
        w.dark = false;
        w.view.style = Style::Hollow;
        w.view.volume = "right".into();
        let light = svg(&w.scene(), 1000.0, 600.0);
        if let Some(dir) = std::env::var_os("TALYON_PICTURES").map(std::path::PathBuf::from) {
            std::fs::write(dir.join("chart-dark.svg"), dark).unwrap();
            std::fs::write(dir.join("chart-light.svg"), light).unwrap();
        }
    }
}
