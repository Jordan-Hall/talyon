//! The smart tape: trades from one venue, same aggressor, arriving within a
//! few milliseconds of each other, joined into one print. One market order
//! that fills against ten resting orders shows as one line, with how many
//! fills and how many price levels it took.
use serde::{Deserialize, Serialize};

use alloc::collections::VecDeque;

use crate::types::{Aggressor, Trade, VenueId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Print {
    pub venue: VenueId,
    pub start_ms: i64,
    pub end_ms: i64,
    pub aggressor: Aggressor,
    pub qty: i64,
    /// Size-weighted price (rounded down).
    pub vwap: i64,
    pub first: i64,
    pub last: i64,
    pub low: i64,
    pub high: i64,
    pub fills: u32,
    /// Distinct prices the print traded at, counted as price changes (a
    /// sweep walks the book in one direction).
    pub levels: u32,
}

impl Print {
    fn start(t: &Trade) -> Self {
        Print {
            venue: t.venue,
            start_ms: t.recv_ms,
            end_ms: t.recv_ms,
            aggressor: t.aggressor,
            qty: t.qty,
            vwap: t.price,
            first: t.price,
            last: t.price,
            low: t.price,
            high: t.price,
            fills: 1,
            levels: 1,
        }
    }
}

/// Joins one venue's trades. Feed trades in arrival order; a finished print
/// comes back when the next trade cannot join it, or from [`Joiner::flush`].
#[derive(Debug, Clone)]
pub struct Joiner {
    pub gap_ms: i64,
    open: Option<(Print, i128)>,
}

impl Joiner {
    pub fn new(gap_ms: i64) -> Self {
        Joiner { gap_ms, open: None }
    }

    pub fn push(&mut self, t: &Trade) -> Option<Print> {
        if let Some((p, notional)) = &mut self.open
            && p.aggressor == t.aggressor
            && t.recv_ms - p.end_ms <= self.gap_ms
        {
            *notional += t.price as i128 * t.qty as i128;
            p.qty += t.qty;
            p.vwap = if p.qty > 0 {
                (*notional / p.qty as i128) as i64
            } else {
                t.price
            };
            if t.price != p.last {
                p.levels += 1;
            }
            p.last = t.price;
            p.low = p.low.min(t.price);
            p.high = p.high.max(t.price);
            p.end_ms = t.recv_ms;
            p.fills += 1;
            return None;
        }
        let done = self.open.take().map(|x| x.0);
        self.open = Some((Print::start(t), t.price as i128 * t.qty as i128));
        done
    }

    /// Close the open print if no trade can join it any more.
    pub fn flush(&mut self, now_ms: i64) -> Option<Print> {
        match &self.open {
            Some((p, _)) if now_ms - p.end_ms > self.gap_ms => self.open.take().map(|x| x.0),
            _ => None,
        }
    }
}

/// How fast trades are arriving now, compared with the recent past.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    /// The short window is well below the long window.
    Slow,
    /// The two windows are close, or there is no recent flow to compare.
    Normal,
    /// The short window is well above the long window.
    Fast,
}

/// The most trades a gauge keeps. Beyond this the oldest go first, so memory
/// stays bounded on a busy tape.
pub const MAX_TRADES: usize = 100_000;
/// The default short window: the last ten seconds.
pub const DEFAULT_SHORT_MS: i64 = 10_000;
/// The default long window: the last thirty minutes.
pub const DEFAULT_LONG_MS: i64 = 1_800_000;

/// Counts trades per second over a short and a long window, so the host can
/// show whether the tape is running faster or slower than usual. Keeps the
/// (time, size) of each trade for the last `long_ms` only. There is no clock:
/// every call takes `now_ms`.
#[derive(Debug, Clone)]
pub struct SpeedGauge {
    short_ms: i64,
    long_ms: i64,
    /// The newest trade time seen so far.
    newest_ms: i64,
    /// (time ms, size), oldest first.
    trades: VecDeque<(i64, i64)>,
}

impl Default for SpeedGauge {
    /// A gauge with a ten-second short window and a thirty-minute long window.
    fn default() -> Self {
        Self::new(DEFAULT_SHORT_MS, DEFAULT_LONG_MS)
    }
}

impl SpeedGauge {
    /// A gauge with the given short and long windows, in milliseconds.
    pub fn new(short_ms: i64, long_ms: i64) -> Self {
        SpeedGauge {
            short_ms,
            long_ms,
            newest_ms: i64::MIN,
            trades: VecDeque::new(),
        }
    }

    /// Record one trade at `time_ms` with `size`. Trades older than `long_ms`
    /// before the newest trade are dropped, and so are the oldest trades
    /// beyond `MAX_TRADES`.
    pub fn push(&mut self, time_ms: i64, size: i64) {
        self.newest_ms = self.newest_ms.max(time_ms);
        let cutoff = self.newest_ms.saturating_sub(self.long_ms);
        if time_ms >= cutoff {
            self.trades.push_back((time_ms, size));
        }
        while let Some(&(t, _)) = self.trades.front() {
            if t >= cutoff && self.trades.len() <= MAX_TRADES {
                break;
            }
            self.trades.pop_front();
        }
    }

    /// Forget every trade.
    pub fn reset(&mut self) {
        self.trades.clear();
        self.newest_ms = i64::MIN;
    }

    /// Trades per second over the short window and over the long window, as
    /// `(short, long)`, both measured back from `now_ms`.
    pub fn rates(&self, now_ms: i64) -> (f64, f64) {
        (
            self.rate_over(now_ms, self.short_ms),
            self.rate_over(now_ms, self.long_ms),
        )
    }

    /// Whether trades are arriving fast or slow right now. Fast when the short
    /// rate is at least twice the long rate, slow when it is at most half of
    /// it, otherwise normal. Normal when the long rate is zero.
    pub fn pace(&self, now_ms: i64) -> Pace {
        let (short, long) = self.rates(now_ms);
        if long <= 0.0 {
            Pace::Normal
        } else if short >= 2.0 * long {
            Pace::Fast
        } else if short <= 0.5 * long {
            Pace::Slow
        } else {
            Pace::Normal
        }
    }

    /// Trades per second in the `window_ms` ending at `now_ms`.
    fn rate_over(&self, now_ms: i64, window_ms: i64) -> f64 {
        if window_ms <= 0 {
            return 0.0;
        }
        let from = now_ms.saturating_sub(window_ms);
        let count = self
            .trades
            .iter()
            .filter(|&&(t, _)| t >= from && t <= now_ms)
            .count();
        count as f64 * 1000.0 / window_ms as f64
    }
}

#[cfg(test)]
mod speed_tests {
    use super::*;

    #[test]
    fn default_windows_are_ten_seconds_and_thirty_minutes() {
        let g = SpeedGauge::default();
        assert_eq!((g.short_ms, g.long_ms), (10_000, 1_800_000));
    }

    #[test]
    fn steady_trades_are_normal() {
        let mut g = SpeedGauge::default();
        for k in 0..1800 {
            g.push(k * 1000, 1);
        }
        assert_eq!(g.pace(1_799_000), Pace::Normal);
    }

    #[test]
    fn a_burst_in_the_last_ten_seconds_is_fast() {
        let mut g = SpeedGauge::default();
        for k in 0..1790 {
            g.push(k * 1000, 1);
        }
        for k in 0..50 {
            g.push(1_790_000 + k * 200, 1);
        }
        assert_eq!(g.pace(1_799_800), Pace::Fast);
    }

    #[test]
    fn a_quiet_last_ten_seconds_after_a_busy_half_hour_is_slow() {
        let mut g = SpeedGauge::default();
        for k in 0..9000 {
            g.push(k * 200, 1);
        }
        assert_eq!(g.pace(1_810_000), Pace::Slow);
    }

    #[test]
    fn reset_empties_the_gauge() {
        let mut g = SpeedGauge::default();
        for k in 0..100 {
            g.push(k * 100, 1);
        }
        assert!(g.rates(10_000).1 > 0.0);
        g.reset();
        assert_eq!(g.rates(10_000), (0.0, 0.0));
        assert_eq!(g.pace(10_000), Pace::Normal);
    }

    #[test]
    fn trades_older_than_the_long_window_fall_out() {
        let mut g = SpeedGauge::new(1_000, 10_000);
        g.push(0, 1);
        g.push(20_000, 1);
        assert_eq!(g.trades.len(), 1);
        assert_eq!(g.rates(20_000), (1.0, 0.1));
    }

    #[test]
    fn the_cap_drops_the_oldest_trades() {
        let mut g = SpeedGauge::new(10_000, 1_000_000_000);
        for k in 0..(MAX_TRADES as i64 + 1) {
            g.push(k, 1);
        }
        assert_eq!(g.trades.len(), MAX_TRADES);
        assert_eq!(g.trades.front().map(|x| x.0), Some(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(ms: i64, price: i64, qty: i64, a: Aggressor) -> Trade {
        Trade {
            venue: VenueId(0),
            recv_ms: ms,
            venue_ms: ms,
            price,
            qty,
            aggressor: a,
        }
    }
    #[test]
    fn joins_a_burst_and_splits_on_side_or_pause() {
        let mut j = Joiner::new(5);
        assert_eq!(j.push(&t(0, 100, 2, Aggressor::Buy)), None);
        assert_eq!(j.push(&t(3, 101, 2, Aggressor::Buy)), None);
        assert_eq!(j.push(&t(4, 102, 4, Aggressor::Buy)), None);
        let p = j.push(&t(5, 102, 1, Aggressor::Sell)).unwrap();
        assert_eq!(
            (
                p.qty, p.fills, p.levels, p.low, p.high, p.vwap, p.first, p.last
            ),
            (8, 3, 3, 100, 102, 101, 100, 102)
        );
        assert_eq!(j.flush(9), None);
        let p = j.flush(11).unwrap();
        assert_eq!((p.qty, p.aggressor), (1, Aggressor::Sell));
        assert_eq!(j.push(&t(20, 1, 1, Aggressor::Buy)), None);
        assert_eq!(
            j.push(&t(30, 1, 1, Aggressor::Buy)).map(|p| p.qty),
            Some(1),
            "a pause splits"
        );
    }
}
