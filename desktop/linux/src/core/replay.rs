//! One finished trade looked at again: its parts, the candles to read, how far
//! it has been played, and what it teaches. Nothing is shown before it had
//! happened. The same rules as the website, the phones and Windows.

use serde_json::{json, Value};

use super::json::{flag, int, list, num, num_opt, rows, text};
use super::markets::{bar_json, friendly, plain, Bar};
use super::price_axis::format_price;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Signal,
    Entry,
    Part,
    Exit,
}

impl Part {
    pub fn words(self) -> &'static str {
        match self {
            Part::Signal => "Signal",
            Part::Entry => "Entry",
            Part::Part => "Part closed",
            Part::Exit => "Exit",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub part: Part,
    pub time: i64,
    pub price: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub symbol: String,
    pub buy: bool,
    pub open_time: i64,
    pub close_time: i64,
    pub entry: f64,
    pub exit: Option<f64>,
    pub stop: Option<f64>,
    pub targets: Vec<f64>,
    pub marks: Vec<Mark>,
    pub net: Option<f64>,
    /// What it was opened with, which may name the message it came from.
    pub comment: String,
}

fn goes_in(d: &Value) -> bool {
    matches!(text(d, "entry").as_str(), "in" | "in_out" | "inout")
}

fn goes_out(d: &Value) -> bool {
    matches!(
        text(d, "entry").as_str(),
        "out" | "in_out" | "inout" | "out_by"
    )
}

fn weighted(deals: &[&Value]) -> f64 {
    let size: f64 = deals.iter().map(|d| num(d, "volume")).sum();
    if size > 0.0 {
        deals
            .iter()
            .map(|d| num(d, "price") * num(d, "volume"))
            .sum::<f64>()
            / size
    } else {
        deals.last().map_or(0.0, |d| num(d, "price"))
    }
}

/// The broker stamps a closing deal "[sl 2640.5]" or "[tp 2660]".
fn stamp(comment: &str, stop: &mut Option<f64>, targets: &mut Vec<f64>) {
    let c = comment.to_ascii_lowercase();
    for (mark, is_stop) in [("[sl ", true), ("[tp ", false)] {
        let Some(at) = c.find(mark) else { continue };
        let digits: String = c[at + mark.len()..]
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let Some(level) = digits
            .trim_end_matches('.')
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
        else {
            continue;
        };
        if is_stop {
            stop.get_or_insert(level);
        } else if !targets.contains(&level) {
            targets.push(level);
        }
    }
}

impl Review {
    pub fn title(&self) -> String {
        format!(
            "{} {}",
            if self.buy { "▲ Buy" } else { "▼ Sell" },
            friendly(&plain(&self.symbol))
        )
    }

    /// From one position's deals: each "in" an entry, each "out" before the
    /// last a part closed, and the last the exit.
    pub fn from_deals(deals: &[Value]) -> Option<Self> {
        let mut all: Vec<&Value> = deals.iter().collect();
        all.sort_by_key(|d| int(d, "time"));
        let ins: Vec<&Value> = all.iter().copied().filter(|d| goes_in(d)).collect();
        let outs: Vec<&Value> = all.iter().copied().filter(|d| goes_out(d)).collect();
        let first = *ins.first()?;
        let mark = |part, d: &Value| Mark {
            part,
            time: int(d, "time"),
            price: Some(num(d, "price")),
        };
        let mut marks: Vec<Mark> = ins.iter().map(|d| mark(Part::Entry, d)).collect();
        marks.extend(outs.iter().enumerate().map(|(i, d)| {
            mark(
                if i + 1 == outs.len() {
                    Part::Exit
                } else {
                    Part::Part
                },
                d,
            )
        }));
        let (mut stop, mut targets) = (None, vec![]);
        outs.iter()
            .for_each(|d| stamp(&text(d, "comment"), &mut stop, &mut targets));
        Some(Self {
            symbol: text(first, "symbol"),
            buy: text(first, "side") == "buy",
            open_time: int(first, "time"),
            close_time: int(outs.last().or(ins.last())?, "time"),
            entry: weighted(&ins),
            exit: (!outs.is_empty()).then(|| weighted(&outs)),
            stop,
            targets,
            marks,
            net: (!outs.is_empty()).then(|| {
                all.iter()
                    .map(|d| num(d, "profit") + num(d, "swap") + num(d, "commission"))
                    .sum()
            }),
            comment: text(first, "comment"),
        })
    }

    /// From a journal entry. One without an opening price cannot be shown; one
    /// still open runs to `now`.
    pub fn from_journal(e: &Value, now: i64) -> Option<Self> {
        let (symbol, opened) = (text(e, "symbol"), int(e, "opened_ms") / 1000);
        let entry = num_opt(e, "open_price").filter(|p| *p > 0.0)?;
        if symbol.trim().is_empty() || opened <= 0 {
            return None;
        }
        let closed = Some(int(e, "closed_ms") / 1000).filter(|c| *c >= opened);
        let level = |k: &str| num_opt(e, k).filter(|v| *v > 0.0);
        let (mut stop, mut targets) = (
            level("stop_loss"),
            level("take_profit").into_iter().collect::<Vec<_>>(),
        );
        let mut deals = list(e, "deals");
        deals.sort_by_key(|d| int(d, "time_ms"));
        let mut marks = vec![];
        if deals.iter().any(|d| text(d, "type") == "in") {
            for d in deals {
                let part = match text(d, "type").as_str() {
                    "in" => Part::Entry,
                    "partial" => Part::Part,
                    "out" => Part::Exit,
                    _ => continue,
                };
                marks.push(Mark {
                    part,
                    time: int(d, "time_ms") / 1000,
                    price: num_opt(d, "price"),
                });
                if part != Part::Entry {
                    stamp(&text(d, "comment"), &mut stop, &mut targets);
                }
            }
        } else {
            marks.push(Mark {
                part: Part::Entry,
                time: opened,
                price: Some(entry),
            });
            if let Some(time) = closed {
                marks.push(Mark {
                    part: Part::Exit,
                    time,
                    price: num_opt(e, "close_price"),
                });
            }
        }
        Some(Self {
            symbol,
            buy: !text(e, "side").to_ascii_lowercase().starts_with("sell"),
            open_time: opened,
            close_time: closed.unwrap_or(now.max(opened)),
            entry,
            exit: closed.and(num_opt(e, "close_price")),
            stop,
            targets,
            marks,
            net: num_opt(e, "profit"),
            comment: String::new(),
        })
    }

    /// Whether it may name the message it came from ("Omegas Pulses 4203").
    pub fn names_message(&self) -> bool {
        message_of(&self.comment).is_some()
    }

    /// When the message behind it was sent, from the engine's own signals.
    pub fn signal_time(&self, history: &Value) -> Option<i64> {
        let (channel, id) = message_of(&self.comment)?;
        rows(history)
            .into_iter()
            .map(|r| &r["message"])
            .find_map(|m| {
                let from = text(m, "channel");
                let at = int(m, "at_ms");
                (m.get("message_id").is_some()
                    && int(m, "message_id") == id
                    && (from.is_empty() || from == channel)
                    && at > 0)
                    .then_some(at / 1000)
            })
    }
}

fn message_of(comment: &str) -> Option<(String, i64)> {
    let (name, id) = comment.trim().rsplit_once(char::is_whitespace)?;
    let name = name.trim_end();
    (!name.is_empty() && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        .then(|| Some((name.to_string(), id.parse().ok()?)))
        .flatten()
}

// ---- which candles ---------------------------------------------------------------

pub const FRAMES: [(&str, i64); 4] = [("M1", 60), ("M5", 300), ("M15", 900), ("H1", 3600)];
const WARM_UP: i64 = 150;
const LEAD: i64 = 40;
const TAIL: i64 = 30;
const MOST: i64 = 2000;

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub tf: i64,
    /// Candles strictly before this time.
    pub before: i64,
    pub count: i64,
    /// The first candle that playing uncovers from.
    pub from: i64,
    /// Too long for these candles: its start is cut off.
    pub cut: bool,
}

/// The smallest candles the trade fits on.
pub fn frame_for(open: i64, close: i64) -> &'static str {
    let held = (close - open).max(0);
    FRAMES
        .iter()
        .find(|f| held / f.1 <= 120)
        .unwrap_or(&FRAMES[3])
        .0
}

pub fn window(frame: &str, open: i64, close: i64) -> Window {
    let tf = FRAMES.iter().find(|f| f.0 == frame).unwrap_or(&FRAMES[3]).1;
    let (first, last) = (open / tf * tf, open.max(close) / tf * tf);
    let span = (last - first) / tf + 1;
    Window {
        tf,
        before: last + (TAIL + 1) * tf,
        count: (WARM_UP + span + TAIL).min(MOST),
        from: first - LEAD * tf,
        cut: span + TAIL > MOST,
    }
}

/// One candle per time, oldest first, with wicks that cover the body.
pub fn clean(bars: Vec<Bar>, before: i64) -> Vec<Bar> {
    let mut by_time = std::collections::BTreeMap::new();
    for mut b in bars {
        let all = [b.open, b.high, b.low, b.close];
        if b.time > 0 && b.time < before && all.iter().all(|p| p.is_finite() && *p > 0.0) {
            b.high = all.iter().copied().fold(f64::MIN, f64::max);
            b.low = all.iter().copied().fold(f64::MAX, f64::min);
            by_time.insert(b.time, b);
        }
    }
    by_time.into_values().collect()
}

/// The candle a time falls in, or None off either end.
pub fn candle_at(bars: &[Bar], time: i64, tf: i64) -> Option<usize> {
    let (first, last) = (bars.first()?, bars.last()?);
    (time >= first.time && time < last.time + tf)
        .then(|| bars.partition_point(|b| b.time <= time) - 1)
}

pub fn placed(marks: &[Mark], bars: &[Bar], tf: i64) -> Vec<(Mark, usize)> {
    marks
        .iter()
        .filter_map(|m| Some((m.clone(), candle_at(bars, m.time, tf)?)))
        .collect()
}

/// Why a trade opened at `open` is on none of these candles.
pub fn unplaced(bars: &[Bar], open: i64) -> &'static str {
    if bars.last().is_some_and(|b| open > b.time) {
        "The candle this trade was opened in has not come yet. Open the replay again in a minute."
    } else {
        "The candles from when this trade was opened are no longer kept, so its parts cannot be marked."
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub label: &'static str,
    /// How many candles are shown there.
    pub cursor: usize,
}

/// The parts this trade has: an open one has no exit, and one that closed on
/// the last candle nothing after it.
pub fn steps(entry: usize, exit: Option<usize>, total: usize) -> Vec<Step> {
    let mut all = vec![
        Step {
            label: "Before",
            cursor: entry.max(1),
        },
        Step {
            label: "Entry",
            cursor: entry + 1,
        },
    ];
    if let Some(x) = exit {
        all.push(Step {
            label: "Exit",
            cursor: x + 1,
        });
    }
    if total > exit.unwrap_or(entry) + 1 {
        all.push(Step {
            label: if exit.is_none() { "Now" } else { "After" },
            cursor: total,
        });
    }
    all
}

pub fn step_at(steps: &[Step], cursor: usize) -> Option<Step> {
    steps
        .iter()
        .rev()
        .find(|s| cursor >= s.cursor)
        .or(steps.first())
        .copied()
}

// ---- playing ---------------------------------------------------------------------

pub const SPEEDS: [u32; 4] = [1, 2, 5, 10];

/// How many candles are shown (1 to `total`), whether it plays and how fast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Play {
    pub total: usize,
    pub start: usize,
    pub cursor: usize,
    pub on: bool,
    pub speed: u32,
}

impl Play {
    /// Opens with everything shown. Playing starts again from `from`, with the
    /// candles before it already there.
    pub fn over(bars: &[Bar], from: i64) -> Self {
        let start = bars
            .partition_point(|b| b.time < from)
            .clamp(1, bars.len().max(1));
        Self {
            total: bars.len(),
            start,
            cursor: bars.len(),
            on: false,
            speed: 1,
        }
    }

    pub fn toggle(self) -> Self {
        let cursor = if !self.on && self.cursor >= self.total {
            self.start
        } else {
            self.cursor
        };
        Self {
            on: !self.on,
            cursor,
            ..self
        }
    }

    pub fn tick(self) -> Self {
        if !self.on {
            return self;
        }
        let cursor = (self.cursor + 1).min(self.total);
        Self {
            cursor,
            on: cursor < self.total,
            ..self
        }
    }

    pub fn step(self, by: i64) -> Self {
        Self {
            on: false,
            ..self.to(self.cursor as i64 + by)
        }
    }

    pub fn to(self, cursor: i64) -> Self {
        Self {
            cursor: cursor.clamp(1, self.total.max(1) as i64) as usize,
            ..self
        }
    }
}

/// Which candles to have on screen: the whole trade once all is shown, and
/// otherwise the newest.
pub fn frame(cursor: usize, total: usize, entry: Option<usize>, exit: Option<usize>) -> (f64, f64) {
    let last = cursor as f64 - 1.0;
    match entry.filter(|_| cursor == total) {
        Some(e) => {
            let shown = exit.map_or(last, |x| last.min(x as f64 + 12.0));
            let to = shown + if shown < last { 2.0 } else { 12.0 };
            ((e as f64 - 12.0).min(to - 24.0).max(-2.0), to)
        }
        None => ((last + 12.0 - 56.0).max(-2.0), last + 12.0),
    }
}

// ---- market structure ------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub kind: String,
    pub up: bool,
    pub known: usize,
}

/// One of the few marks that explain this trade.
#[derive(Debug, Clone, PartialEq)]
pub struct Focus {
    pub kind: String,
    pub up: bool,
    pub index: usize,
    /// The candle whose close made it known: never shown before that.
    pub known: usize,
    /// The candle that took or broke it.
    pub until: Option<usize>,
    pub price: f64,
    pub label: String,
    pub caption: String,
}

impl Focus {
    pub fn is_break(&self) -> bool {
        self.kind == "bos" || self.kind == "choch"
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Structure {
    pub events: Vec<Event>,
    pub focus: Vec<Focus>,
    pub problem: Option<String>,
}

/// Asks the engine, which finds the same marks for every app.
pub fn structure(
    bars: &[Bar],
    t: &Review,
    entry: usize,
    exit: Option<usize>,
    digits: usize,
) -> Structure {
    let mut trade =
        json!({ "buy": t.buy, "entry_index": entry, "entry": t.entry, "digits": digits.min(8) });
    if let Some(x) = exit {
        trade["exit_index"] = json!(x);
    }
    let request = json!({ "bars": bars.iter().map(bar_json).collect::<Vec<_>>(), "trade": trade });
    read_structure(
        &super::studies::engine(talyon_desktop_ffi::gd_trade_review, &request),
        bars.len(),
    )
}

fn read_structure(v: &Value, count: usize) -> Structure {
    if !flag(v, "ok") {
        let why = Some(text(v, "error").replace('_', " "))
            .filter(|e| !e.is_empty())
            .unwrap_or("no reason was given".into());
        return Structure {
            problem: Some(format!("Market structure is not available: {why}.")),
            ..Structure::default()
        };
    }
    let on = |n: &&Value| {
        ["index", "known_at"]
            .iter()
            .all(|k| (0..count as i64).contains(&int(n, k)))
    };
    let up = |n: &Value| text(n, "direction") == "bullish";
    Structure {
        events: list(v, "events")
            .into_iter()
            .filter(on)
            .map(|e| Event {
                kind: text(e, "kind"),
                up: up(e),
                known: int(e, "known_at") as usize,
            })
            .collect(),
        focus: list(v, "focus")
            .into_iter()
            .filter(on)
            .map(|f| Focus {
                kind: text(f, "kind"),
                up: up(f),
                index: int(f, "index") as usize,
                known: int(f, "known_at") as usize,
                until: num_opt(f, "until")
                    .filter(|u| *u >= 0.0)
                    .map(|u| u as usize),
                price: num(f, "price"),
                label: text(f, "label"),
                caption: text(f, "caption").replace(" — ", ": "),
            })
            .collect(),
        problem: None,
    }
}

impl Structure {
    /// The marks known once this many candles had closed, and whether each was
    /// taken. One that was stays a few candles, then goes.
    pub fn shown(&self, cursor: usize) -> Vec<(&Focus, bool)> {
        let mut live: Vec<(&Focus, bool)> = self
            .focus
            .iter()
            .filter(|f| f.known < cursor)
            .map(|f| (f, f.until.is_some_and(|u| u < cursor)))
            .filter(|(f, taken)| !taken || cursor - 1 - f.until.unwrap_or(0) < 3)
            .collect();
        while live.len() > 5 {
            let drop = live
                .iter()
                .position(|f| f.1)
                .or_else(|| {
                    live.iter()
                        .position(|f| f.0.is_break() || f.0.kind == "sweep")
                })
                .unwrap_or(0);
            live.remove(drop);
        }
        live
    }

    /// What the newest candle made known.
    pub fn arrived(&self, cursor: usize) -> Option<&str> {
        self.focus
            .iter()
            .rev()
            .find(|f| f.known + 1 == cursor)
            .map(|f| f.caption.as_str())
            .filter(|c| !c.is_empty())
    }
}

// ---- what it teaches ---------------------------------------------------------------

/// A set-up in the same window that ran, outside the trade itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Other {
    pub index: usize,
    pub time: i64,
    pub price: f64,
    pub ran: f64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lesson {
    pub words: String,
    pub more: String,
    pub others: Vec<Other>,
}

/// The usual size of a candle just before `end`.
fn usual_range(bars: &[Bar], end: usize) -> f64 {
    let from = end.saturating_sub(13);
    let sum: f64 = (from..=end)
        .map(|i| {
            let before = if i > 0 {
                bars[i - 1].close
            } else {
                bars[i].open
            };
            (bars[i].high - bars[i].low)
                .max((bars[i].high - before).abs())
                .max((bars[i].low - before).abs())
        })
        .sum();
    (sum / (end - from + 1) as f64).max(1e-6)
}

pub fn lesson(
    bars: &[Bar],
    t: &Review,
    entry: usize,
    exit_at: Option<usize>,
    events: &[Event],
    digits: usize,
) -> Option<Lesson> {
    if entry >= bars.len() {
        return None;
    }
    let last = bars.len() - 1;
    let end = exit_at
        .filter(|x| *x >= entry)
        .map_or(last, |x| x.min(last));
    let exit = t.exit.unwrap_or(bars[end].close);
    let gain = |b: &Bar, at: f64| if t.buy { b.high - at } else { at - b.low };
    let loss = |b: &Bar, at: f64| if t.buy { at - b.low } else { b.high - at };
    let most = |list: &[Bar], far: &dyn Fn(&Bar) -> f64| list.iter().map(far).fold(0.0, f64::max);
    let (held, after) = (
        &bars[entry..=end],
        &bars[end + 1..(end + 31).min(bars.len())],
    );
    let (against, best) = (
        most(held, &|b| loss(b, t.entry)),
        most(held, &|b| gain(b, t.entry)),
    );
    let made = if t.buy {
        exit - t.entry
    } else {
        t.entry - exit
    };
    let kept = if best > 1e-9 {
        (made / best * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let (left, avoided, back) = (
        most(after, &|b| gain(b, exit)),
        most(after, &|b| loss(b, exit)),
        most(after, &|b| gain(b, t.entry)),
    );
    let usual = usual_range(bars, end);
    let lost = t.net.map_or(made < 0.0, |n| n < 0.0);
    let far = |v: f64| format_price(v, digits);
    let share = format!("{}%", kept.round());
    let words = if lost && back >= (usual * 1.2).max(against * 1.25) {
        format!("You were taken out at a loss, then price went {} your way. A wider stop, or waiting for the sweep first, could have kept you in.", far(back))
    } else if !lost && left > (usual * 1.2).max(made.abs() * 0.6) {
        format!("Price ran {} further your way after you got out. Leaving part of the trade on with a trailing stop would have caught some of it.", far(left))
    } else if !lost && avoided > usual {
        format!(
            "Good exit. You kept {share} of the best move, then price turned {} against you.",
            far(avoided)
        )
    } else if lost && best >= usual * 1.2 {
        format!("This trade was {} in profit before it lost. Moving the stop to breakeven on the way would have protected it.", far(best))
    } else {
        format!(
            "It went {} your way at best and {} against you.{}",
            far(best),
            far(against),
            if lost {
                String::new()
            } else {
                format!(" You kept {share} of the best move.")
            }
        )
    };
    let more = format!(
        "Furthest against you {}, furthest your way {}. You kept {share} of the best move.{}",
        far(against),
        far(best),
        if left > 0.0 {
            format!(" It ran {} further after you got out.", far(left))
        } else {
            String::new()
        }
    );
    let mut others: Vec<Other> = events
        .iter()
        .filter_map(|e| {
            let name = match e.kind.as_str() {
                "bos" => "break of structure",
                "choch" => "change of character",
                "order_block" => "order block",
                _ => return None,
            };
            let i = e.known;
            if i + 4 >= bars.len() || (i + 2 >= entry && i <= end + 1) {
                return None;
            }
            let from = bars[i].close;
            let ran = most(&bars[i + 1..(i + 16).min(bars.len())], &|b| {
                if e.up {
                    b.high - from
                } else {
                    from - b.low
                }
            });
            (ran >= usual * 1.5).then(|| Other {
                index: i,
                time: bars[i].time,
                price: from,
                ran,
                label: format!("{}, {name}", if e.up { "▲ Buy" } else { "▼ Sell" }),
            })
        })
        .collect();
    others.sort_by(|a, b| b.ran.total_cmp(&a.ran));
    others.truncate(3);
    Some(Lesson {
        words,
        more,
        others,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_candle_still_to_come_is_not_called_lost() {
        let bars = [Bar {
            time: 600,
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume: 1.0,
        }];
        assert!(unplaced(&bars, 665).contains("not come yet"));
        assert!(unplaced(&bars, 500).contains("no longer kept"));
    }

    fn deal(
        entry: &str,
        side: &str,
        vol: f64,
        price: f64,
        profit: f64,
        time: i64,
        comment: &str,
    ) -> Value {
        json!({ "symbol": "XAUUSD+", "entry": entry, "side": side, "volume": vol, "price": price, "profit": profit, "swap": 0, "commission": -1, "time": time, "comment": comment })
    }

    fn bars(closes: &[f64]) -> Vec<Bar> {
        closes
            .iter()
            .enumerate()
            .map(|(i, c)| Bar {
                time: 60 * (i as i64 + 1),
                open: *c,
                high: c + 0.5,
                low: c - 0.5,
                close: *c,
                volume: 1.0,
            })
            .collect()
    }

    fn trade(entry: f64, exit: f64, net: f64) -> Review {
        Review {
            symbol: "XAUUSD".into(),
            buy: true,
            open_time: 0,
            close_time: 0,
            entry,
            exit: Some(exit),
            stop: None,
            targets: vec![],
            marks: vec![],
            net: Some(net),
            comment: String::new(),
        }
    }

    #[test]
    fn a_trade_is_put_together_from_its_deals() {
        let r = Review::from_deals(&[
            deal("out", "sell", 0.1, 120.0, 20.0, 300, "[tp 120.00]"),
            deal("in", "buy", 0.2, 100.0, 0.0, 100, "Omegas Pulses 4203"),
            deal("out", "sell", 0.1, 110.0, 10.0, 200, ""),
        ])
        .unwrap();
        assert_eq!(
            (r.buy, r.entry, r.exit, r.net, r.stop),
            (true, 100.0, Some(115.0), Some(27.0), None)
        );
        assert_eq!(r.targets, [120.0]);
        assert_eq!(
            r.marks.iter().map(|m| m.part).collect::<Vec<_>>(),
            [Part::Entry, Part::Part, Part::Exit]
        );
        assert!(r.title().starts_with("▲ Buy "));
        assert!(r.names_message());
        let sent = json!([{ "message": { "message_id": 4203, "channel": "Someone else", "at_ms": 5000 } }, { "message": { "message_id": 4203, "channel": "Omegas Pulses", "at_ms": 90_000 } }]);
        assert_eq!(r.signal_time(&sent), Some(90));
        assert!(Review::from_deals(&[deal("out", "sell", 0.1, 1.0, 0.0, 1, "")]).is_none());
        let open = Review::from_deals(&[deal("in", "sell", 0.1, 100.0, 0.0, 5, "manual")]).unwrap();
        assert_eq!(
            (open.exit, open.net, open.names_message()),
            (None, None, false)
        );
    }

    #[test]
    fn a_journal_entry_needs_its_opening_price() {
        let e = json!({ "symbol": "EURUSD", "side": "sell", "opened_ms": 60_000, "closed_ms": 120_000, "open_price": 1.1, "close_price": 1.0, "stop_loss": 0, "take_profit": 1.0, "profit": 10 });
        let r = Review::from_journal(&e, 999).unwrap();
        assert_eq!(
            (r.buy, r.open_time, r.close_time, r.stop, r.marks.len()),
            (false, 60, 120, None, 2)
        );
        assert!(
            Review::from_journal(&json!({ "symbol": "EURUSD", "opened_ms": 60_000 }), 999)
                .is_none()
        );
        let open = Review::from_journal(
            &json!({ "symbol": "EURUSD", "opened_ms": 60_000, "open_price": 1.1 }),
            999,
        )
        .unwrap();
        assert_eq!((open.close_time, open.exit), (999, None));
    }

    #[test]
    fn the_window_holds_the_trade_and_says_when_it_cannot() {
        assert_eq!(
            (
                frame_for(0, 3600),
                frame_for(0, 86_400),
                frame_for(0, 90 * 86_400)
            ),
            ("M1", "M15", "H1")
        );
        let w = window("M1", 6000, 6600);
        assert_eq!(
            (w.tf, w.count, w.before, w.from, w.cut),
            (60, 191, 6600 + 31 * 60, 6000 - 40 * 60, false)
        );
        assert!(window("M1", 0, 30 * 86_400).cut);
    }

    #[test]
    fn candles_are_cleaned_and_found() {
        let mut b = bars(&[1.0, 2.0, 3.0]);
        b[1].high = 1.0;
        b.push(b[0].clone());
        b.push(Bar {
            time: 240,
            open: f64::NAN,
            ..b[0].clone()
        });
        let c = clean(b, 180);
        assert_eq!(c.iter().map(|b| b.time).collect::<Vec<_>>(), [60, 120]);
        assert_eq!(c[1].high, 2.0);
        assert_eq!(
            (
                candle_at(&c, 59, 60),
                candle_at(&c, 119, 60),
                candle_at(&c, 179, 60),
                candle_at(&c, 180, 60)
            ),
            (None, Some(0), Some(1), None)
        );
    }

    #[test]
    fn playing_starts_before_the_trade_and_stops_at_the_end() {
        let b = bars(&[1.0; 10]);
        let p = Play::over(&b, 240);
        assert_eq!((p.cursor, p.start, p.on), (10, 3, false));
        let mut p = p.toggle();
        assert_eq!((p.cursor, p.on), (3, true));
        for _ in 0..20 {
            p = p.tick();
        }
        assert_eq!((p.cursor, p.on), (10, false));
        assert_eq!(p.step(-1).cursor, 9);
        assert_eq!(p.to(-5).cursor, 1);
        let s = steps(4, Some(7), 10);
        assert_eq!(
            s.iter().map(|s| (s.label, s.cursor)).collect::<Vec<_>>(),
            [("Before", 4), ("Entry", 5), ("Exit", 8), ("After", 10)]
        );
        assert_eq!(step_at(&s, 6).unwrap().label, "Entry");
        assert_eq!(steps(4, None, 10).last().unwrap().label, "Now");
        assert_eq!(steps(4, Some(9), 10).len(), 3);
    }

    #[test]
    fn a_mark_never_shows_before_it_was_known() {
        let v = json!({ "ok": true, "events": [], "focus": [{ "kind": "sweep", "direction": "bullish", "index": 1, "known_at": 3, "until": 5, "price": 1, "label": "Sweep", "caption": "Swept — then turned" }, { "kind": "bos", "index": 99, "known_at": 99 }] });
        let s = read_structure(&v, 20);
        assert_eq!(s.focus.len(), 1);
        assert!(s.shown(3).is_empty());
        assert_eq!(s.shown(4).iter().map(|f| f.1).collect::<Vec<_>>(), [false]);
        assert_eq!(s.shown(6).iter().map(|f| f.1).collect::<Vec<_>>(), [true]);
        assert!(s.shown(9).is_empty());
        assert_eq!(s.arrived(4), Some("Swept: then turned"));
        assert!(
            read_structure(&json!({ "ok": false, "error": "invalid_request" }), 5)
                .problem
                .unwrap()
                .contains("invalid request")
        );
    }

    #[test]
    fn the_engine_reads_a_whole_trade() {
        let b = super::super::studies::tests::bars(120);
        let t = Review {
            entry: b[60].close,
            exit: Some(b[80].close),
            ..trade(1.0, 1.0, 1.0)
        };
        let s = structure(&b, &t, 60, Some(80), 2);
        assert_eq!(s.problem, None);
        assert!(lesson(&b, &t, 60, Some(80), &s.events, 2).is_some());
    }

    #[test]
    fn the_lesson_fits_what_happened() {
        let mut c = vec![100.0; 20];
        c.extend([98.0, 97.0]);
        c.extend([105.0, 110.0]);
        let said = |c: &[f64], exit: f64, net: f64, at: usize| {
            lesson(&bars(c), &trade(100.0, exit, net), 19, Some(at), &[], 2)
                .unwrap()
                .words
        };
        assert!(
            said(&c, 97.0, -30.0, 21).starts_with("You were taken out at a loss, then price went")
        );
        let up: Vec<f64> = [vec![100.0; 20], vec![102.0, 102.0, 95.0]].concat();
        assert!(said(&up, 102.0, 20.0, 21).starts_with("Good exit."));
        let run: Vec<f64> = [vec![100.0; 20], vec![102.0, 120.0]].concat();
        assert!(said(&run, 102.0, 20.0, 20).starts_with("Price ran"));
    }
}
