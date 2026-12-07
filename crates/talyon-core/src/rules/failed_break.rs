//! Failed break of a previous day, week or month high or low.
//!
//! A candle trades beyond the previous period's high (or low) for the first
//! time in the period now running. The next candle fails to continue: it makes
//! no new extreme and closes back inside the previous range. The trade goes
//! the other way at that close, with the stop beyond the failed extreme and
//! the target back at the previous range's middle or its opposite end.
//!
//! Levels are always the previous calendar period (see `markup::periods`):
//! never a rolling window, never the period still running.
//!
//! Research (docs/research/failed-break-to-mid.md): the daily level to the
//! middle loses on every market tested; the weekly level to the opposite end
//! held on GER40 and gold. The library ships the weekly one.

use super::strategy::Signal;
use crate::markup::periods::{Period, PeriodLevel, previous_only};
use crate::model::{Bar, Side};
use serde::{Deserialize, Serialize};

/// Where a failed-break trade aims, inside the previous period's range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RangeTarget {
    /// The previous range's middle (50%).
    Mid,
    /// The other end of the previous range.
    #[default]
    Opposite,
}

pub fn default_periods() -> Vec<Period> {
    vec![Period::Week]
}

/// The level a failed break on the last bar of `bars` turned from, with the
/// trade's side: the previous period (of `periods`) whose high (or low) the
/// bar before broke for the first time since that period closed, while the
/// last bar made no new extreme and closed back inside. The longest period
/// wins when several match.
pub fn find<'a>(
    bars: &[Bar],
    levels: &'a [PeriodLevel],
    periods: &[Period],
) -> Option<(Side, &'a PeriodLevel)> {
    let n = bars.len();
    if n < 3 {
        return None;
    }
    let (brk, last) = (&bars[n - 2], &bars[n - 1]);
    let mut best: Option<(Side, &PeriodLevel)> = None;
    for l in previous_only(levels).filter(|l| periods.contains(&l.period)) {
        // Both candles sit in the period after the level's, so the level is
        // the one they were trading against.
        if brk.time < l.end {
            continue;
        }
        // The bars before the break, back to the start of the running period,
        // must all be in the history, or a first break cannot be told apart.
        let since: Vec<&Bar> = bars[..n - 2].iter().filter(|b| b.time >= l.end).collect();
        if bars[0].time > l.end {
            continue;
        }
        let short = brk.high > l.high
            && last.high <= brk.high
            && last.close < l.high
            && since.iter().all(|b| b.high <= l.high);
        let long = brk.low < l.low
            && last.low >= brk.low
            && last.close > l.low
            && since.iter().all(|b| b.low >= l.low);
        let side = match (short, long) {
            (true, false) => Side::Sell,
            (false, true) => Side::Buy,
            _ => continue,
        };
        let rank = |p: Period| match p {
            Period::Day => 0,
            Period::Week => 1,
            Period::Month => 2,
        };
        if best.map_or(true, |(_, b)| rank(l.period) > rank(b.period)) {
            best = Some((side, l));
        }
    }
    best
}

/// The entry's signal: the side, why, and the failed extreme as the stop anchor.
pub fn signal(bars: &[Bar], levels: &[PeriodLevel], periods: &[Period]) -> Option<Signal> {
    let (side, l) = find(bars, levels, periods)?;
    let n = bars.len();
    let (brk, last) = (&bars[n - 2], &bars[n - 1]);
    let (which, anchor) = match side {
        Side::Sell => ('H', brk.high.max(last.high)),
        Side::Buy => ('L', brk.low.min(last.low)),
    };
    Some(Signal {
        side,
        reason: format!("failed break of {}", l.label(which)),
        stop_anchor: anchor,
        target: None,
    })
}

/// The target for a failed break: the middle or the opposite end of the
/// range of the level the trade turned from, found again from the stop
/// anchor (beyond the level) and the entry (back inside it).
pub fn target(
    levels: &[PeriodLevel],
    periods: &[Period],
    side: Side,
    entry: f64,
    anchor: f64,
    to: RangeTarget,
) -> Option<f64> {
    let rank = |p: Period| match p {
        Period::Day => 0,
        Period::Week => 1,
        Period::Month => 2,
    };
    let l = previous_only(levels)
        .filter(|l| periods.contains(&l.period))
        .filter(|l| match side {
            Side::Sell => l.high > entry && l.high < anchor,
            Side::Buy => l.low < entry && l.low > anchor,
        })
        .max_by_key(|l| rank(l.period))?;
    let t = match (to, side) {
        (RangeTarget::Mid, _) => l.mid,
        (RangeTarget::Opposite, Side::Sell) => l.low,
        (RangeTarget::Opposite, Side::Buy) => l.high,
    };
    // Only a target in the trade's direction.
    ((t - entry) * side.sign() > 0.0).then_some(t)
}

/// History a failed break needs on `tf_seconds` candles: back to the start of
/// the longest period it reads plus that period itself.
pub fn bars_needed(periods: &[Period], tf_seconds: i64) -> usize {
    let days = periods
        .iter()
        .map(|p| match p {
            Period::Day => 4,
            Period::Week => 16,
            Period::Month => 64,
        })
        .max()
        .unwrap_or(16);
    ((days * 86_400 / tf_seconds.max(60)) as usize + 60).min(5_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(t: i64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            time: t,
            open: close,
            high,
            low,
            close,
            volume: 1.0,
        }
    }
    fn week(high: f64, low: f64, end: i64) -> PeriodLevel {
        PeriodLevel {
            period: Period::Week,
            current: false,
            start: end - 5 * 86_400,
            end,
            high,
            low,
            mid: (high + low) / 2.0,
            high_taken: false,
            low_taken: false,
        }
    }

    #[test]
    fn a_failed_break_of_last_weeks_high_sells_back_to_its_low() {
        let lv = [week(2100.0, 2000.0, 1_000)];
        let bars = vec![
            bar(900, 2050.0, 2040.0, 2045.0),
            bar(1_000, 2090.0, 2070.0, 2080.0),
            bar(4_600, 2105.0, 2085.0, 2098.0),
            bar(8_200, 2104.0, 2090.0, 2095.0),
        ];
        let s = signal(&bars, &lv, &[Period::Week]).unwrap();
        assert_eq!(s.side, Side::Sell);
        assert_eq!(s.stop_anchor, 2105.0);
        assert_eq!(s.reason, "failed break of PWH");
        assert_eq!(
            target(
                &lv,
                &[Period::Week],
                Side::Sell,
                2095.0,
                2105.0,
                RangeTarget::Opposite
            ),
            Some(2000.0)
        );
        assert_eq!(
            target(
                &lv,
                &[Period::Week],
                Side::Sell,
                2095.0,
                2105.0,
                RangeTarget::Mid
            ),
            Some(2050.0)
        );
    }

    #[test]
    fn a_break_that_continues_or_closes_beyond_is_no_signal() {
        let lv = [week(2100.0, 2000.0, 1_000)];
        let base = vec![
            bar(900, 2050.0, 2040.0, 2045.0),
            bar(1_000, 2090.0, 2070.0, 2080.0),
            bar(4_600, 2105.0, 2085.0, 2098.0),
        ];
        let mut higher = base.clone();
        higher.push(bar(8_200, 2110.0, 2090.0, 2095.0));
        assert!(
            signal(&higher, &lv, &[Period::Week]).is_none(),
            "a new high continues the break"
        );
        let mut above = base.clone();
        above.push(bar(8_200, 2104.0, 2099.0, 2101.0));
        assert!(
            signal(&above, &lv, &[Period::Week]).is_none(),
            "closed beyond the level"
        );
    }

    #[test]
    fn only_the_first_break_in_the_period_counts() {
        let lv = [week(2100.0, 2000.0, 1_000)];
        let bars = vec![
            bar(900, 2050.0, 2040.0, 2045.0),
            bar(1_000, 2101.0, 2070.0, 2080.0),
            bar(4_600, 2105.0, 2085.0, 2098.0),
            bar(8_200, 2104.0, 2090.0, 2095.0),
        ];
        assert!(signal(&bars, &lv, &[Period::Week]).is_none());
    }

    #[test]
    fn a_running_period_or_an_unasked_period_is_never_used() {
        let mut cur = week(2100.0, 2000.0, 1_000);
        cur.current = true;
        let bars = vec![
            bar(900, 2050.0, 2040.0, 2045.0),
            bar(1_000, 2090.0, 2070.0, 2080.0),
            bar(4_600, 2105.0, 2085.0, 2098.0),
            bar(8_200, 2104.0, 2090.0, 2095.0),
        ];
        assert!(signal(&bars, &[cur], &[Period::Week]).is_none());
        assert!(signal(&bars, &[week(2100.0, 2000.0, 1_000)], &[Period::Day]).is_none());
    }

    #[test]
    fn history_short_of_the_running_period_gives_no_signal() {
        let lv = [week(2100.0, 2000.0, 1_000)];
        let bars = vec![
            bar(1_100, 2090.0, 2070.0, 2080.0),
            bar(4_600, 2105.0, 2085.0, 2098.0),
            bar(8_200, 2104.0, 2090.0, 2095.0),
        ];
        assert!(signal(&bars, &lv, &[Period::Week]).is_none());
    }

    #[test]
    fn the_long_side_mirrors_it() {
        let lv = [week(2100.0, 2000.0, 1_000)];
        let bars = vec![
            bar(900, 2050.0, 2040.0, 2045.0),
            bar(1_000, 2030.0, 2010.0, 2020.0),
            bar(4_600, 2015.0, 1995.0, 2002.0),
            bar(8_200, 2010.0, 1996.0, 2005.0),
        ];
        let s = signal(&bars, &lv, &[Period::Week]).unwrap();
        assert_eq!((s.side, s.stop_anchor), (Side::Buy, 1995.0));
        assert_eq!(
            target(
                &lv,
                &[Period::Week],
                Side::Buy,
                2005.0,
                1995.0,
                RangeTarget::Opposite
            ),
            Some(2100.0)
        );
    }

    #[test]
    fn history_needed_covers_the_period() {
        assert!(bars_needed(&[Period::Week], 3600) >= 16 * 24);
        assert_eq!(bars_needed(&[Period::Month], 60), 5_000);
    }
}
