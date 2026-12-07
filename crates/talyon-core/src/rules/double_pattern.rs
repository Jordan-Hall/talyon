//! The M (double top) and W (double bottom). An M is two highs at about the
//! same price with a low between them: that low is the middle line (the
//! neckline). Three ways in, the owner's choice:
//!
//! - `second_top`: sell as the second high is rejected; earliest, best price.
//! - `break`: sell the first close through the middle line.
//! - `retest`: after the break, sell when price comes back to the middle line
//!   and is rejected from it.
//!
//! The W is the mirror for buys. With no target of its own on the strategy,
//! the second top aims at the middle line and the other two at the M's height
//! measured from the line.
use super::strategy::Signal;
use crate::model::{Bar, Side};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    SecondTop,
    #[default]
    Break,
    Retest,
}

pub fn d_tolerance() -> f64 {
    0.3
}
pub fn d_depth() -> f64 {
    1.0
}
pub fn d_lookback() -> u32 {
    60
}
pub fn d_pivot() -> usize {
    3
}

/// A swing high (or low) confirmed `pivot` bars after it: index and price.
fn swings(bars: &[Bar], pivot: usize, high: bool) -> Vec<(usize, f64)> {
    let n = bars.len();
    let mut out = Vec::new();
    if n < 2 * pivot + 1 {
        return out;
    }
    for j in pivot..n - pivot {
        let p = if high { bars[j].high } else { bars[j].low };
        let beats = |k: usize| {
            if high {
                bars[k].high < p
            } else {
                bars[k].low > p
            }
        };
        let ties = |k: usize| {
            if high {
                bars[k].high <= p
            } else {
                bars[k].low >= p
            }
        };
        if (j - pivot..j).all(beats) && (j + 1..=j + pivot).all(ties) {
            out.push((j, p));
        }
    }
    out
}

/// One M (sell) or W (buy): the two extremes and the middle line between them.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    sell: bool,
    first: (usize, f64),
    second: (usize, f64),
    line: f64,
}

impl Shape {
    fn top(&self) -> f64 {
        if self.sell {
            self.first.1.max(self.second.1)
        } else {
            self.first.1.min(self.second.1)
        }
    }
    /// The measured move: the M's height carried on past the line.
    fn measured(&self) -> f64 {
        self.line - (self.top() - self.line)
    }
}

/// The newest complete M or W whose second extreme is within `lookback` bars.
fn shapes(
    bars: &[Bar],
    sell: bool,
    tolerance: f64,
    depth: f64,
    lookback: u32,
    pivot: usize,
) -> Option<Shape> {
    let n = bars.len();
    let tops = swings(bars, pivot, sell);
    let (&second, earlier) = tops.split_last()?;
    if n - 1 - second.0 > lookback as usize {
        return None;
    }
    for &first in earlier.iter().rev() {
        if second.0 - first.0 < 4 {
            continue;
        }
        if (first.1 - second.1).abs() > tolerance {
            continue;
        }
        let between = &bars[first.0 + 1..second.0];
        let line = if sell {
            between.iter().map(|b| b.low).fold(f64::INFINITY, f64::min)
        } else {
            between
                .iter()
                .map(|b| b.high)
                .fold(f64::NEG_INFINITY, f64::max)
        };
        if !line.is_finite() {
            continue;
        }
        let height = if sell {
            first.1.min(second.1) - line
        } else {
            line - first.1.max(second.1)
        };
        if height < depth {
            continue;
        }
        return Some(Shape {
            sell,
            first,
            second,
            line,
        });
    }
    None
}

/// An M (sell true) or W on the chart now, for describing it: its two tops (or bottoms), its
/// middle line, and whether a candle has closed through the line since the second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub sell: bool,
    pub first: f64,
    pub second: f64,
    pub line: f64,
    pub broken: bool,
}

/// The newest M or W in `bars`, if one is there.
pub fn seen(bars: &[Bar], tolerance: f64, depth: f64, lookback: u32, pivot: usize) -> Option<Seen> {
    let bars = &bars[bars.len().saturating_sub(bars_needed(lookback, pivot))..];
    [true, false]
        .into_iter()
        .filter_map(|sell| shapes(bars, sell, tolerance, depth, lookback, pivot))
        .max_by_key(|s| s.second.0)
        .map(|s| {
            let after = &bars[s.second.0 + 1..];
            let broken = after.iter().any(|b| {
                if s.sell {
                    b.close < s.line
                } else {
                    b.close > s.line
                }
            });
            Seen {
                sell: s.sell,
                first: s.first.1,
                second: s.second.1,
                line: s.line,
                broken,
            }
        })
}

/// The entry on the last bar, in the chosen way; `atr` scales the tolerance and depth.
pub fn signal(
    bars: &[Bar],
    way: Way,
    tolerance_atr: f64,
    depth_atr: f64,
    lookback: u32,
    pivot: usize,
    atr: f64,
) -> Option<Signal> {
    // Only the recent window can hold a young enough shape: reading it alone keeps long replays quick.
    let bars = &bars[bars.len().saturating_sub(bars_needed(lookback, pivot))..];
    if !(atr > 0.0) || bars.len() < 2 * pivot + 6 {
        return None;
    }
    let (tol, depth) = (tolerance_atr * atr, depth_atr * atr);
    for sell in [true, false] {
        if let Some(s) = one(bars, sell, way, tol, depth, lookback, pivot) {
            return Some(s);
        }
    }
    None
}

fn one(
    bars: &[Bar],
    sell: bool,
    way: Way,
    tol: f64,
    depth: f64,
    lookback: u32,
    pivot: usize,
) -> Option<Signal> {
    let n = bars.len();
    let last = bars.last()?;
    let side = if sell { Side::Sell } else { Side::Buy };
    let name = if sell { "M" } else { "W" };
    // Beyond the line, the way of the trade.
    let past = |price: f64, line: f64| if sell { price < line } else { price > line };
    let turned = if sell {
        last.close < last.open
    } else {
        last.close > last.open
    };
    match way {
        Way::SecondTop => {
            // The first extreme is confirmed; the last bar comes back to it and turns, with the line below intact.
            let firsts = swings(&bars[..n - 1], pivot, sell);
            let &(i1, p1) = firsts.last()?;
            if n - 1 - i1 < 4 || n - 1 - i1 > lookback as usize {
                return None;
            }
            let between = &bars[i1 + 1..n - 1];
            let line = if sell {
                between.iter().map(|b| b.low).fold(f64::INFINITY, f64::min)
            } else {
                between
                    .iter()
                    .map(|b| b.high)
                    .fold(f64::NEG_INFINITY, f64::max)
            };
            if !line.is_finite() || (if sell { p1 - line } else { line - p1 }) < depth {
                return None;
            }
            // Nothing in between went past the first extreme, nor closed through the line.
            if between.iter().any(|b| {
                if sell {
                    b.high > p1 + tol
                } else {
                    b.low < p1 - tol
                }
            }) {
                return None;
            }
            if between.iter().any(|b| past(b.close, line)) {
                return None;
            }
            let reached = if sell {
                (last.high - p1).abs() <= tol
            } else {
                (last.low - p1).abs() <= tol
            };
            let rejected = turned
                && if sell {
                    last.close < p1 - tol.min((p1 - line) / 2.0)
                } else {
                    last.close > p1 + tol.min((line - p1) / 2.0)
                };
            if !(reached && rejected) {
                return None;
            }
            let stop = if sell {
                p1.max(last.high)
            } else {
                p1.min(last.low)
            };
            Some(Signal {
                side,
                reason: format!("second top of an {name} rejected"),
                stop_anchor: stop,
                target: Some(line),
            })
        }
        Way::Break => {
            let s = shapes(&bars[..n - 1], sell, tol, depth, lookback, pivot)?;
            let after = &bars[s.second.0 + 1..n - 1];
            if after.iter().any(|b| past(b.close, s.line)) {
                return None;
            }
            if !past(last.close, s.line) {
                return None;
            }
            Some(Signal {
                side,
                reason: format!("{name} middle line broken"),
                stop_anchor: s.second.1,
                target: Some(s.measured()),
            })
        }
        Way::Retest => {
            let s = shapes(&bars[..n - 1], sell, tol, depth, lookback, pivot)?;
            let after = &bars[s.second.0 + 1..n - 1];
            let broke = after.iter().position(|b| past(b.close, s.line))?;
            let since = &after[broke + 1..];
            // Still beyond the line on every close since the break, and not back above the tops.
            if since.iter().any(|b| !past(b.close, s.line)) {
                return None;
            }
            if since.iter().any(|b| {
                if sell {
                    b.high > s.top()
                } else {
                    b.low < s.top()
                }
            }) {
                return None;
            }
            let tested = if sell {
                last.high >= s.line - tol
            } else {
                last.low <= s.line + tol
            };
            if !(tested && turned && past(last.close, s.line)) {
                return None;
            }
            let stop = if sell {
                last.high.max(s.line + tol)
            } else {
                last.low.min(s.line - tol)
            };
            Some(Signal {
                side,
                reason: format!("{name} middle line retested and rejected"),
                stop_anchor: stop,
                target: Some(s.measured()),
            })
        }
    }
}

pub fn validate(
    tolerance_atr: f64,
    depth_atr: f64,
    lookback: u32,
    pivot: usize,
) -> Result<(), String> {
    if !tolerance_atr.is_finite() || !(0.05..=3.0).contains(&tolerance_atr) {
        return Err("M/W: tops within 0.05 to 3 ATR".into());
    }
    if !depth_atr.is_finite() || !(0.2..=10.0).contains(&depth_atr) {
        return Err("M/W: depth 0.2 to 10 ATR".into());
    }
    if !(10..=500).contains(&lookback) {
        return Err("M/W: look back 10 to 500 candles".into());
    }
    if !(1..=10).contains(&pivot) {
        return Err("M/W: swing size 1 to 10 candles".into());
    }
    Ok(())
}

pub fn bars_needed(lookback: u32, pivot: usize) -> usize {
    (lookback as usize * 3 + 4 * pivot + 60).min(5_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(i: usize, o: f64, h: f64, l: f64, c: f64) -> Bar {
        Bar {
            time: i as i64 * 3600,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: 1.0,
        }
    }

    /// Up to 110, down to 100, up to 110 again, then down: an M with its line at 100.
    fn m(after: &[(f64, f64, f64, f64)]) -> Vec<Bar> {
        let mut p = vec![
            (95.0, 97.0, 94.0, 96.0),
            (96.0, 99.0, 95.0, 98.0),
            (98.0, 103.0, 97.0, 102.0),
            (102.0, 106.0, 101.0, 105.0),
            (105.0, 110.0, 104.0, 108.0), // first top 110
            (108.0, 109.0, 104.0, 105.0),
            (105.0, 106.0, 101.0, 102.0),
            (102.0, 103.0, 100.0, 101.0), // line 100
            (101.0, 105.0, 100.5, 104.0),
            (104.0, 108.0, 103.0, 107.0),
            (107.0, 110.2, 106.0, 108.0), // second top 110.2
            (108.0, 109.0, 105.0, 106.0),
            (106.0, 107.0, 103.0, 104.0),
            (104.0, 105.0, 101.0, 102.0),
        ];
        p.extend_from_slice(after);
        p.iter()
            .enumerate()
            .map(|(i, &(o, h, l, c))| bar(i, o, h, l, c))
            .collect()
    }

    #[test]
    fn the_break_of_the_middle_line_sells_with_the_stop_above_the_second_top() {
        let bars = m(&[(102.0, 102.5, 98.0, 98.5)]);
        let s = signal(&bars, Way::Break, 0.3, 1.0, 60, 2, 2.0).expect("broke the line");
        assert_eq!(s.side, Side::Sell);
        assert_eq!(s.stop_anchor, 110.2);
        assert!(
            (s.target.unwrap() - 89.8).abs() < 1e-9,
            "the M's height below the line: {:?}",
            s.target
        );
        // Only the first close through it.
        let later = m(&[(102.0, 102.5, 98.0, 98.5), (98.5, 99.0, 96.0, 96.5)]);
        assert!(signal(&later, Way::Break, 0.3, 1.0, 60, 2, 2.0).is_none());
    }

    #[test]
    fn the_retest_sells_the_return_to_the_line() {
        let bars = m(&[
            (102.0, 102.5, 98.0, 98.5),
            (98.5, 99.0, 96.0, 96.5),
            (99.5, 100.2, 97.0, 97.5),
        ]);
        let s = signal(&bars, Way::Retest, 0.3, 1.0, 60, 2, 2.0).expect("retest rejected");
        assert_eq!(s.side, Side::Sell);
        assert!(s.stop_anchor >= 100.2);
        assert!(s.reason.contains("retested"));
        // A close back above the line is no retest: the break failed.
        let failed = m(&[
            (102.0, 102.5, 98.0, 98.5),
            (98.5, 101.5, 98.0, 101.0),
            (101.0, 101.2, 98.0, 98.4),
        ]);
        assert!(signal(&failed, Way::Retest, 0.3, 1.0, 60, 2, 2.0).is_none());
    }

    #[test]
    fn the_second_top_sells_the_rejection_and_aims_at_the_line() {
        let mut bars = m(&[]);
        bars.truncate(10); // up to just before the second top
        bars.push(bar(10, 109.0, 110.1, 106.0, 107.5));
        let s = signal(&bars, Way::SecondTop, 0.3, 1.0, 60, 2, 2.0).expect("second top rejected");
        assert_eq!(s.side, Side::Sell);
        assert_eq!(s.target, Some(100.0));
        assert!(s.stop_anchor >= 110.1);
        assert!(validate(0.3, 1.0, 60, 3).is_ok() && validate(0.0, 1.0, 60, 3).is_err());
    }

    #[test]
    fn the_w_is_the_mirror_and_buys() {
        let flip = |b: &Bar| Bar {
            open: 200.0 - b.open,
            high: 200.0 - b.low,
            low: 200.0 - b.high,
            close: 200.0 - b.close,
            ..*b
        };
        let bars: Vec<Bar> = m(&[(102.0, 102.5, 98.0, 98.5)]).iter().map(flip).collect();
        let s = signal(&bars, Way::Break, 0.3, 1.0, 60, 2, 2.0).expect("W broke up");
        assert_eq!(s.side, Side::Buy);
        assert!((s.stop_anchor - 89.8).abs() < 1e-9);
    }
}
