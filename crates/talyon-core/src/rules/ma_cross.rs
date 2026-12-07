//! Moving averages cross: a fast and a slow average of the close on the
//! strategy's own timeframe. It buys the closed candle on which the fast
//! average crosses above the slow one, and sells the one on which it crosses
//! below; each side can be switched off. A cross is Pine's `ta.crossover`:
//! above now, and at or below on the candle before, so nothing repeats while
//! the averages stay crossed.
//!
//! The averages are read over the last [`bars_needed`] closed candles only,
//! whatever the caller passes, so the live desk (which reads that many) and
//! the replays (which pass all their history) get the same numbers. An
//! exponential average starts from the simple average of its first candles in
//! that window and then runs over at least three times its length, so the
//! starting point weighs well under 1%.
use super::strategy::Signal;
use crate::model::{Bar, Side};
use serde::{Deserialize, Serialize};

/// Which moving average a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Average {
    Sma,
    #[default]
    Ema,
}
impl Average {
    pub fn short(&self) -> &'static str {
        match self {
            Average::Sma => "SMA",
            Average::Ema => "EMA",
        }
    }
}

pub fn d_fast() -> u32 {
    9
}
pub fn d_slow() -> u32 {
    21
}
pub fn yes() -> bool {
    true
}
/// The longest average a line may use, in candles.
pub const MAX_LENGTH: u32 = 500;

/// Why these settings cannot run, in words the owner can act on.
pub fn validate(fast: u32, slow: u32, buy: bool, sell: bool) -> Result<(), String> {
    if !(1..=MAX_LENGTH).contains(&fast) || !(1..=MAX_LENGTH).contains(&slow) {
        return Err(format!(
            "moving averages cross: each average is 1 to {MAX_LENGTH} candles"
        ));
    }
    if fast >= slow {
        return Err(
            "moving averages cross: the slow average needs more candles than the fast one".into(),
        );
    }
    if !buy && !sell {
        return Err("moving averages cross: choose buys, sells or both".into());
    }
    Ok(())
}

fn line_needs(kind: Average, len: u32) -> usize {
    let n = len.max(1) as usize;
    match kind {
        Average::Sma => n + 1,
        Average::Ema => 4 * n + 2,
    }
}

/// Closed candles a decision reads: both lines on the signal candle and the one before.
pub fn bars_needed(fast_ma: Average, fast: u32, slow_ma: Average, slow: u32) -> usize {
    line_needs(fast_ma, fast).max(line_needs(slow_ma, slow))
}

/// The average on the candle before the last and on the last of `closes`.
fn last_two(closes: &[f64], kind: Average, len: usize) -> Option<(f64, f64)> {
    let n = closes.len();
    if len == 0 || n < len + 1 {
        return None;
    }
    let (prev, now) = match kind {
        Average::Sma => {
            let mean = |s: &[f64]| s.iter().sum::<f64>() / len as f64;
            (mean(&closes[n - 1 - len..n - 1]), mean(&closes[n - len..]))
        }
        Average::Ema => {
            let k = 2.0 / (len as f64 + 1.0);
            let mut e = closes[..len].iter().sum::<f64>() / len as f64;
            let mut prev = e;
            for c in &closes[len..] {
                prev = e;
                e += k * (c - e);
            }
            (prev, e)
        }
    };
    (prev.is_finite() && now.is_finite()).then_some((prev, now))
}

/// The two averages (fast, slow) on the candle before the last and on the
/// last of `bars`, over the window every caller shares; `None` with too
/// little history.
pub fn lines(
    bars: &[Bar],
    fast_ma: Average,
    fast: u32,
    slow_ma: Average,
    slow: u32,
) -> Option<((f64, f64), (f64, f64))> {
    let w = bars_needed(fast_ma, fast, slow_ma, slow);
    if bars.len() < w {
        return None;
    }
    let closes: Vec<f64> = bars[bars.len() - w..].iter().map(|b| b.close).collect();
    Some((
        last_two(&closes, fast_ma, fast as usize)?,
        last_two(&closes, slow_ma, slow as usize)?,
    ))
}

/// The cross on the last closed candle of `bars`, if any.
pub fn signal(
    bars: &[Bar],
    fast_ma: Average,
    fast: u32,
    slow_ma: Average,
    slow: u32,
    buy: bool,
    sell: bool,
) -> Option<Signal> {
    if validate(fast, slow, buy, sell).is_err() {
        return None;
    }
    let last = bars.last()?;
    let ((f0, f1), (s0, s1)) = lines(bars, fast_ma, fast, slow_ma, slow)?;
    let names = format!("{} {fast}", fast_ma.short());
    let slow_name = format!("{} {slow}", slow_ma.short());
    if buy && f1 > s1 && f0 <= s0 {
        return Some(Signal {
            side: Side::Buy,
            reason: format!("{names} crossed above {slow_name}"),
            stop_anchor: last.low,
            target: None,
        });
    }
    if sell && f1 < s1 && f0 >= s0 {
        return Some(Signal {
            side: Side::Sell,
            reason: format!("{names} crossed below {slow_name}"),
            stop_anchor: last.high,
            target: None,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(closes: &[f64]) -> Vec<Bar> {
        closes
            .iter()
            .enumerate()
            .map(|(i, c)| Bar {
                time: i as i64 * 3600,
                open: *c,
                high: c + 1.0,
                low: c - 1.0,
                close: *c,
                volume: 1.0,
            })
            .collect()
    }
    /// Flat at 100 for 60 candles (indices 0-59), then falling 1 a candle for
    /// 20 (60-79), then rising 3 a candle (80 on).
    fn down_then_up() -> Vec<f64> {
        let mut c = vec![100.0; 60];
        for i in 1..=20 {
            c.push(100.0 - i as f64);
        }
        for i in 1..=30 {
            c.push(80.0 + 3.0 * i as f64);
        }
        c
    }
    /// The first index whose window crosses, scanning forward.
    fn first_cross(c: &[f64], fm: Average, f: u32, sm: Average, s: u32) -> Option<(usize, Side)> {
        let b = bars(c);
        (1..=b.len())
            .find_map(|n| signal(&b[..n], fm, f, sm, s, true, true).map(|g| (n - 1, g.side)))
    }

    #[test]
    fn a_simple_cross_fires_on_the_known_candle_only() {
        // SMA 2 and SMA 4 of 10, 10, 10, 10, 8, 8, 12, 14: on the 8s the fast
        // is below; at 12 the fast is 10 and the slow 9.5, so it crosses there.
        let c = [10.0, 10.0, 10.0, 10.0, 8.0, 8.0, 12.0, 14.0];
        let b = bars(&c);
        let at = |n: usize| signal(&b[..n], Average::Sma, 2, Average::Sma, 4, true, true);
        let down = at(5).expect("the drop to 8 crosses below");
        assert_eq!(down.side, Side::Sell);
        assert_eq!(down.reason, "SMA 2 crossed below SMA 4");
        assert!(at(6).is_none(), "still below: no second sell");
        let up = at(7).expect("12 crosses above");
        assert_eq!(up.side, Side::Buy);
        assert_eq!(up.stop_anchor, 11.0, "the signal candle's low");
        assert!(at(8).is_none(), "still above: no second buy");
    }

    #[test]
    fn exponential_averages_cross_once_each_way_and_never_repeat() {
        let c = down_then_up();
        let b = bars(&c);
        let fired: Vec<(usize, Side)> = (1..=b.len())
            .filter_map(|n| {
                signal(&b[..n], Average::Ema, 5, Average::Ema, 10, true, true)
                    .map(|g| (n - 1, g.side))
            })
            .collect();
        assert_eq!(fired.len(), 2, "{fired:?}");
        assert_eq!(fired[0], (60, Side::Sell), "the first lower close");
        assert_eq!(fired[1].1, Side::Buy);
        assert!(fired[1].0 > 80 && fired[1].0 < 90, "{fired:?}");
    }

    #[test]
    fn a_side_switched_off_is_never_taken() {
        let c = down_then_up();
        let b = bars(&c);
        let sides: Vec<Side> = (1..=b.len())
            .filter_map(|n| {
                signal(&b[..n], Average::Sma, 3, Average::Ema, 8, true, false).map(|g| g.side)
            })
            .collect();
        assert_eq!(sides, vec![Side::Buy]);
        let sides: Vec<Side> = (1..=b.len())
            .filter_map(|n| {
                signal(&b[..n], Average::Sma, 3, Average::Ema, 8, false, true).map(|g| g.side)
            })
            .collect();
        assert_eq!(sides, vec![Side::Sell]);
    }

    #[test]
    fn the_window_is_the_same_whatever_history_comes_before_it() {
        // A long run of other prices before the window changes nothing.
        let mut long = vec![500.0; 300];
        long.extend(down_then_up());
        let short = down_then_up();
        let w = bars_needed(Average::Ema, 5, Average::Ema, 10);
        let (a, b) = (bars(&long), bars(&short));
        let lead = long.len() - short.len();
        for n in w..=short.len() {
            assert_eq!(
                lines(&b[..n], Average::Ema, 5, Average::Ema, 10),
                lines(&a[..lead + n], Average::Ema, 5, Average::Ema, 10),
                "candle {n}"
            );
        }
        assert_eq!(
            first_cross(&short, Average::Ema, 5, Average::Ema, 10),
            Some((60, Side::Sell))
        );
    }

    #[test]
    fn too_little_history_or_bad_settings_give_nothing() {
        let b = bars(&down_then_up());
        assert!(
            signal(&b[..10], Average::Ema, 5, Average::Ema, 10, true, true).is_none(),
            "an EMA 10 needs 42 candles"
        );
        assert!(signal(&b, Average::Sma, 10, Average::Sma, 10, true, true).is_none());
        assert!(
            validate(10, 10, true, true)
                .unwrap_err()
                .contains("slow average needs more candles")
        );
        assert!(validate(20, 10, true, true).is_err());
        assert!(validate(0, 10, true, true).is_err());
        assert!(validate(9, 501, true, true).is_err());
        assert!(validate(9, 500, true, true).is_ok());
        assert!(
            validate(9, 21, false, false)
                .unwrap_err()
                .contains("buys, sells or both")
        );
        assert_eq!(bars_needed(Average::Sma, 9, Average::Sma, 21), 22);
        assert_eq!(bars_needed(Average::Ema, 9, Average::Sma, 21), 38);
        assert_eq!(bars_needed(Average::Sma, 9, Average::Ema, 500), 2002);
    }
}
