//! Drawings on a chart, held by time and price so they stay put on every
//! timeframe, with undo and redo.

use serde_json::{json, Value};

use super::colours::is_colour;
use super::json::{int, num, rows, text};
use super::markets::Bar;
use super::orders::uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Trend,
    Horizontal,
    Rectangle,
    Fibonacci,
    Text,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Trend,
        Kind::Horizontal,
        Kind::Rectangle,
        Kind::Fibonacci,
        Kind::Text,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Kind::Trend => "Trend",
            Kind::Horizontal => "Horizontal",
            Kind::Rectangle => "Rectangle",
            Kind::Fibonacci => "Fibonacci",
            Kind::Text => "Text",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Kind::Trend => "Trend line",
            Kind::Horizontal => "Price line",
            Kind::Rectangle => "Box",
            Kind::Fibonacci => "Fibonacci levels",
            Kind::Text => "Words",
        }
    }

    /// Held at one place: its second point is always its first.
    pub fn one_point(self) -> bool {
        matches!(self, Kind::Horizontal | Kind::Text)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub id: String,
    pub kind: Kind,
    pub t1: i64,
    pub p1: f64,
    pub t2: i64,
    pub p2: f64,
    /// "#38bdf8", or empty for the usual colour.
    pub colour: String,
    pub width: i64,
    /// Words beside the drawing, or the words themselves. One line.
    pub words: String,
}

/// The most letters a drawing keeps.
pub const MOST_WORDS: usize = 200;

/// What was typed, on one line.
pub fn one_line(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    s.trim()
        .chars()
        .take(MOST_WORDS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

pub const FIB: [f64; 7] = [0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];

impl Drawing {
    pub fn new(kind: Kind, t: i64, p: f64) -> Self {
        Self {
            id: uuid(),
            kind,
            t1: t,
            p1: p,
            t2: t,
            p2: p,
            colour: String::new(),
            width: 1,
            words: String::new(),
        }
    }

    pub fn moved(&self, seconds: i64, price: f64) -> Self {
        let p = |v: f64| (v + price).max(1e-9);
        Self {
            t1: self.t1 + seconds,
            t2: self.t2 + seconds,
            p1: p(self.p1),
            p2: p(self.p2),
            ..self.clone()
        }
    }

    pub fn with_end(&self, first: bool, t: i64, p: f64) -> Self {
        let mut d = self.clone();
        if first {
            (d.t1, d.p1) = (t, p);
        } else {
            (d.t2, d.p2) = (t, p);
        }
        if d.kind.one_point() {
            (d.t1, d.p1, d.t2, d.p2) = (t, p, t, p);
        }
        d
    }

    /// 0% is where the drag ended, 100% where it began.
    pub fn fib(&self, level: f64) -> f64 {
        self.p2 + (self.p1 - self.p2) * level
    }

    /// Whether a chart can show it. Nothing else is ever kept on this computer.
    pub fn sound(&self) -> bool {
        let good = |p: f64| p.is_finite() && p > 0.0;
        good(self.p1) && good(self.p2) && (self.kind != Kind::Text || !self.words.is_empty())
    }

    fn to_json(&self) -> Value {
        json!({ "id": self.id, "kind": self.kind.code(), "t1": self.t1, "p1": self.p1, "t2": self.t2, "p2": self.p2, "colour": self.colour, "width": self.width, "words": self.words })
    }

    fn read(v: &Value) -> Option<Self> {
        let kind = Kind::ALL
            .into_iter()
            .find(|k| k.code() == text(v, "kind"))?;
        let d = Self {
            id: Some(text(v, "id"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(uuid),
            kind,
            t1: int(v, "t1"),
            p1: num(v, "p1"),
            t2: int(v, "t2"),
            p2: num(v, "p2"),
            colour: Some(text(v, "colour"))
                .filter(|c| is_colour(c))
                .unwrap_or_default(),
            width: int(v, "width").clamp(1, 6),
            words: one_line(&text(v, "words")),
        };
        d.sound().then_some(d)
    }
}

pub const MOST: usize = 200;

/// A market's drawings.
#[derive(Debug, Clone, Default)]
pub struct Set {
    pub items: Vec<Drawing>,
    undo: Vec<Vec<Drawing>>,
    redo: Vec<Vec<Drawing>>,
}

impl Set {
    pub fn read(v: &Value) -> Self {
        Self {
            items: rows(v)
                .into_iter()
                .filter_map(Drawing::read)
                .take(MOST)
                .collect(),
            ..Self::default()
        }
    }

    /// What was synced or copied, in place of what is here. It starts afresh:
    /// undoing past it would put back what another device took away.
    pub fn of(items: Vec<Drawing>) -> Self {
        Self {
            items: items.into_iter().take(MOST).collect(),
            ..Self::default()
        }
    }

    pub fn to_json(&self) -> Value {
        self.items.iter().map(Drawing::to_json).collect()
    }

    fn change(&mut self, next: Vec<Drawing>) {
        if self.undo.len() >= 100 {
            self.undo.remove(0);
        }
        self.undo.push(std::mem::replace(&mut self.items, next));
        self.redo.clear();
    }

    /// False when there are already as many as a chart takes.
    pub fn add(&mut self, d: Drawing) -> bool {
        if self.items.len() >= MOST {
            return false;
        }
        let mut next = self.items.clone();
        next.push(d);
        self.change(next);
        true
    }

    pub fn replace(&mut self, d: Drawing) {
        if self.items.iter().any(|x| x.id == d.id && *x != d) {
            let next = self
                .items
                .iter()
                .map(|x| if x.id == d.id { d.clone() } else { x.clone() })
                .collect();
            self.change(next);
        }
    }

    pub fn remove(&mut self, id: &str) {
        if self.items.iter().any(|x| x.id == id) {
            let next = self.items.iter().filter(|x| x.id != id).cloned().collect();
            self.change(next);
        }
    }

    pub fn clear(&mut self) {
        if !self.items.is_empty() {
            self.change(Vec::new());
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(was) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.items, was));
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.items, next));
        }
    }
}

/// The (fractional) candle index of a time, going on past either end.
pub fn index_of(bars: &[Bar], time: i64, tf: i64) -> f64 {
    let (Some(first), Some(last)) = (bars.first(), bars.last()) else {
        return 0.0;
    };
    let tf = tf.max(1) as f64;
    if time <= first.time {
        return (time - first.time) as f64 / tf;
    }
    if time >= last.time {
        return bars.len() as f64 - 1.0 + (time - last.time) as f64 / tf;
    }
    let i = bars.partition_point(|b| b.time <= time) - 1;
    // A time inside a market closure belongs at the end of the candle before it.
    let gap = tf.min((bars[i + 1].time - bars[i].time) as f64);
    i as f64 + ((time - bars[i].time) as f64 / gap).min(1.0)
}

pub fn time_at(bars: &[Bar], index: f64, tf: i64) -> i64 {
    if bars.is_empty() {
        return 0;
    }
    let i = index.floor().clamp(0.0, bars.len() as f64 - 1.0);
    bars[i as usize].time + ((index - i) * tf.max(1) as f64).round() as i64
}

/// How wide words are on a chart, near enough to take hold of them.
pub fn width_of(words: &str) -> f64 {
    words.chars().count() as f64 * 6.6 + 12.0
}

/// The topmost drawing near a point, by its place in the list.
pub fn hit(
    items: &[Drawing],
    x: impl Fn(i64) -> f64,
    y: impl Fn(f64) -> f64,
    px: f64,
    py: f64,
) -> Option<usize> {
    const REACH: f64 = 6.0;
    items.iter().rposition(|d| {
        let (x1, y1, x2, y2) = (x(d.t1), y(d.p1), x(d.t2), y(d.p2));
        let across = px >= x1.min(x2) - REACH && px <= x1.max(x2) + REACH;
        let near = |a: (f64, f64), b: (f64, f64)| distance((px, py), a, b) <= REACH;
        match d.kind {
            Kind::Horizontal => (py - y1).abs() <= REACH,
            Kind::Trend => near((x1, y1), (x2, y2)),
            Kind::Text => {
                px >= x1 - REACH && px <= x1 + width_of(&d.words) + REACH && (py - y1).abs() <= 11.0
            }
            Kind::Fibonacci => across && FIB.iter().any(|l| (py - y(d.fib(*l))).abs() <= REACH),
            Kind::Rectangle => {
                near((x1, y1), (x2, y1))
                    || near((x1, y2), (x2, y2))
                    || near((x1, y1), (x1, y2))
                    || near((x2, y1), (x2, y2))
            }
        }
    })
}

fn distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len <= 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0)
    };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars() -> Vec<Bar> {
        [0, 60, 120, 1000]
            .iter()
            .map(|t| Bar {
                time: *t,
                ..Bar::default()
            })
            .collect()
    }

    #[test]
    fn a_time_finds_its_place_even_past_the_ends_and_in_a_gap() {
        let b = bars();
        for (t, i) in [(-60, -1.0), (0, 0.0), (90, 1.5), (500, 3.0), (1060, 4.0)] {
            assert_eq!(index_of(&b, t, 60), i, "{t}");
        }
        assert_eq!(time_at(&b, 1.5, 60), 90);
        assert_eq!(time_at(&b, 5.0, 60), 1120);
        assert_eq!(time_at(&b, -2.0, 60), -120);
        assert_eq!(index_of(&[], 5, 60), 0.0);
    }

    #[test]
    fn a_change_can_be_undone_and_done_again() {
        let mut s = Set::default();
        let d = Drawing::new(Kind::Trend, 0, 10.0);
        assert!(s.add(d.clone()));
        s.replace(d.with_end(false, 60, 20.0));
        assert_eq!(s.items[0].p2, 20.0);
        s.undo();
        assert_eq!(s.items[0].p2, 10.0);
        s.redo();
        s.remove(&d.id);
        assert!(s.items.is_empty() && s.can_undo() && !s.can_redo());
        s.undo();
        let again = Set::read(&s.to_json());
        assert_eq!(again.items, s.items);
        assert!(
            Set::read(&json!([{"kind": "Odd"}, {"kind": "Trend", "p1": 0, "p2": 1}]))
                .items
                .is_empty()
        );
    }

    #[test]
    fn the_pointer_finds_the_line_not_the_space_inside() {
        let mut r = Drawing::new(Kind::Rectangle, 0, 0.0);
        (r.t2, r.p2) = (100, 100.0);
        let items = [r, Drawing::new(Kind::Horizontal, 0, 50.0)];
        let at = |x: f64, y: f64| hit(&items, |t| t as f64, |p| p, x, y);
        assert_eq!(at(50.0, 2.0), Some(0));
        assert_eq!(at(50.0, 51.0), Some(1));
        assert_eq!(at(50.0, 25.0), None);
        assert_eq!(items[1].with_end(false, 9, 60.0).p1, 60.0);
    }

    #[test]
    fn words_are_one_line_at_one_place() {
        assert_eq!(one_line("  Sell\nzone\t "), "Sell zone");
        assert_eq!(one_line(&"é".repeat(300)).chars().count(), MOST_WORDS);
        let mut d = Drawing::new(Kind::Text, 10, 50.0);
        // Without words there is nothing to see or to keep.
        assert!(!d.sound());
        d.words = "Supply".into();
        let moved = d.with_end(true, 20, 60.0);
        assert_eq!(
            (moved.t1, moved.t2, moved.p1, moved.p2),
            (20, 20, 60.0, 60.0)
        );
        assert_eq!(
            Set::read(&Set::of(vec![d.clone()]).to_json()).items,
            [d.clone()]
        );
        let at = |x: f64, y: f64| hit(&[d.clone()], |t| t as f64, |p| p, x, y);
        assert_eq!(
            (at(40.0, 55.0), at(120.0, 50.0), at(40.0, 70.0)),
            (Some(0), None, None)
        );
    }
}
