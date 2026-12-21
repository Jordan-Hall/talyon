//! Entry guards a strategy can turn on, each off by default:
//!
//! - a spread guard: no entry while the spread is above `k` times the median
//!   spread seen at that hour of the day ([`SpreadProfile`]);
//! - a rollover guard: no entry 16:55-17:10 New York time, when FX and index
//!   books thin out and spreads jump (US clock changes included);
//! - an open guard and a gap guard: no entry in the first minutes after the
//!   market reopens from the weekend (or a holiday), and none for a while
//!   after a reopening gap wider than a number of ATRs;
//! - volatility targeting: lots sized so the position's annualised
//!   volatility is a set share of equity, with a leverage cap;
//! - tick volatility: the last 30 minutes of ticks measure how much the
//!   market is moving now. Sizing reads the larger of it and the candles'
//!   volatility, so a sudden burst cuts size and never raises it, and a
//!   tick-spike guard can skip entries while the burst lasts. The tick
//!   experiment (tools/tick_experiment.py) found tick volatility predicts the
//!   next 5-30 minutes well across markets and years, while direction from
//!   ticks earned nothing after the spread.
//!
//! Everything here reads only prices it is given: no spread, candle or rate
//! is assumed. Without enough real samples a guard lets the entry through
//! rather than invent a median.

use crate::model::{Bar, SymbolSpec};

/// Fewest spread samples an hour needs before its median is used.
pub const MIN_SPREAD_SAMPLES: usize = 20;
/// Most samples kept per hour (oldest dropped first).
pub const MAX_SPREAD_SAMPLES: usize = 2_000;

/// Real spreads seen, kept per hour of the UTC day, for "that hour's median".
/// Saved in the engine's ledger, so a restart keeps what was seen.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SpreadProfile {
    hours: Vec<std::collections::VecDeque<f64>>,
}

impl Default for SpreadProfile {
    fn default() -> Self {
        Self {
            hours: vec![std::collections::VecDeque::new(); 24],
        }
    }
}

impl SpreadProfile {
    /// The UTC hour of a moment.
    pub fn hour_of(utc_seconds: i64) -> usize {
        (utc_seconds.rem_euclid(86_400) / 3_600) as usize
    }

    /// Keeps one real spread (ask minus bid) seen at `utc_seconds`.
    pub fn record(&mut self, utc_seconds: i64, spread: f64) {
        if !spread.is_finite() || spread < 0.0 {
            return;
        }
        let h = &mut self.hours[Self::hour_of(utc_seconds)];
        if h.len() >= MAX_SPREAD_SAMPLES {
            h.pop_front();
        }
        h.push_back(spread);
    }

    /// The median spread of that hour, once it has enough samples.
    pub fn median(&self, utc_seconds: i64) -> Option<f64> {
        let h = &self.hours[Self::hour_of(utc_seconds)];
        if h.len() < MIN_SPREAD_SAMPLES {
            return None;
        }
        let mut v: Vec<f64> = h.iter().copied().collect();
        v.sort_by(|a, b| a.total_cmp(b));
        let n = v.len();
        Some(if n % 2 == 1 {
            v[n / 2]
        } else {
            (v[n / 2 - 1] + v[n / 2]) / 2.0
        })
    }

    pub fn samples(&self, utc_seconds: i64) -> usize {
        self.hours[Self::hour_of(utc_seconds)].len()
    }

    /// A saved profile made whole again: 24 hours, only real spreads, at most
    /// MAX_SPREAD_SAMPLES each (the newest kept). None when it is not a profile.
    pub fn checked(mut self) -> Option<Self> {
        if self.hours.len() != 24 {
            return None;
        }
        for h in &mut self.hours {
            h.retain(|s| s.is_finite() && *s >= 0.0);
            while h.len() > MAX_SPREAD_SAMPLES {
                h.pop_front();
            }
        }
        Some(self)
    }
}

/// True when `spread` is wider than `k` times `median`. `k <= 0`, or no
/// spread or median known, never blocks.
pub fn spread_too_wide(k: f64, spread: Option<f64>, median: Option<f64>) -> bool {
    match (spread, median) {
        (Some(s), Some(m)) if k > 0.0 && m > 0.0 && s.is_finite() => s > k * m,
        _ => false,
    }
}

/// Minutes of the New York day of a UTC moment, US daylight saving included.
pub fn new_york_minute(utc_seconds: i64) -> u32 {
    let day_utc = utc_seconds.div_euclid(86_400);
    let minute_utc = (utc_seconds.rem_euclid(86_400) / 60) as u32;
    let offset = crate::rulebook::zone_offset_min(
        crate::rulebook::Zone::NewYork,
        -300,
        day_utc.max(1),
        minute_utc,
    ) as i64;
    let local = utc_seconds + offset * 60;
    (local.rem_euclid(86_400) / 60) as u32
}

/// The daily rollover window, 16:55 to 17:10 New York time.
pub const ROLLOVER_START_NY: u32 = 16 * 60 + 55;
pub const ROLLOVER_END_NY: u32 = 17 * 60 + 10;

/// True inside 16:55-17:10 New York time.
pub fn in_rollover(utc_seconds: i64) -> bool {
    let m = new_york_minute(utc_seconds);
    (ROLLOVER_START_NY..ROLLOVER_END_NY).contains(&m)
}

/// A break in the candles: where the market reopened and how far it gapped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reopen {
    /// UTC seconds of the first candle after the break.
    pub at: i64,
    /// How long the market was shut, in seconds.
    pub shut_seconds: i64,
    /// The reopening candle's open minus the close before the break (absolute).
    pub gap: f64,
}

/// A break this long is a weekend or holiday, not a daily pause.
pub const WEEKEND_SHUT_SECONDS: i64 = 24 * 3_600;

/// The latest break in `bars` (oldest first): a jump between candle times
/// longer than one and a half candles and at least 30 minutes. Looks back
/// no further than `lookback_seconds` from the last candle.
pub fn last_reopen(bars: &[Bar], tf_seconds: i64, lookback_seconds: i64) -> Option<Reopen> {
    let last = bars.last()?.time;
    let min_jump = (tf_seconds * 3 / 2).max(1_800);
    for k in (1..bars.len()).rev() {
        if last - bars[k].time > lookback_seconds {
            break;
        }
        let jump = bars[k].time - bars[k - 1].time;
        if jump > min_jump {
            return Some(Reopen {
                at: bars[k].time,
                shut_seconds: jump - tf_seconds.max(0),
                gap: (bars[k].open - bars[k - 1].close).abs(),
            });
        }
    }
    None
}

/// Why the open/gap guard refuses, or `None`.
/// - `open_minutes > 0`: no entry in the first `open_minutes` after a
///   weekend or holiday reopen.
/// - `gap_atr > 0`: no entry within `open_minutes` (60 when that is 0) of any
///   reopen whose gap was wider than `gap_atr` ATRs.
pub fn reopen_blocks(
    reopen: Option<Reopen>,
    now_utc: i64,
    atr: f64,
    open_minutes: u32,
    gap_atr: f64,
) -> bool {
    let Some(r) = reopen else { return false };
    let since = now_utc - r.at;
    if since < 0 {
        return false;
    }
    if open_minutes > 0
        && r.shut_seconds >= WEEKEND_SHUT_SECONDS
        && since < open_minutes as i64 * 60
    {
        return true;
    }
    if gap_atr > 0.0 && atr.is_finite() && atr > 0.0 && r.gap > gap_atr * atr {
        let window = if open_minutes > 0 {
            open_minutes as i64
        } else {
            60
        } * 60;
        if since < window {
            return true;
        }
    }
    false
}

/// Annualised volatility of the market from the log returns of the last
/// `window` closes, scaled by how many candles a calendar year actually holds
/// (weekends and breaks counted, as the candles show them). `None` with
/// fewer than 20 returns.
pub fn realised_vol(bars: &[Bar], window: usize) -> Option<f64> {
    let start = bars.len().saturating_sub(window.max(21));
    let w = &bars[start..];
    let rets: Vec<f64> = w
        .windows(2)
        .filter(|p| p[0].close > 0.0 && p[1].close > 0.0)
        .map(|p| (p[1].close / p[0].close).ln())
        .collect();
    if rets.len() < 20 {
        return None;
    }
    let span = (w.last()?.time - w.first()?.time) as f64;
    if span <= 0.0 {
        return None;
    }
    let per_year = rets.len() as f64 / (span / (365.25 * 86_400.0));
    let mean = rets.iter().sum::<f64>() / rets.len() as f64;
    let var = rets.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (rets.len() - 1) as f64;
    let vol = (var * per_year).sqrt();
    (vol.is_finite() && vol > 0.0).then_some(vol)
}

/// Account-currency notional of one lot at `price`, from the broker's tick
/// value (already in the account currency).
pub fn notional_per_lot(spec: &SymbolSpec, price: f64) -> Option<f64> {
    let n = price * spec.tick_value / spec.tick_size;
    (n.is_finite() && n > 0.0).then_some(n)
}

/// Lots after volatility targeting and the leverage cap.
/// - `target_pct > 0` with a known `vol`: lots = target% x equity / (vol x notional).
///   Without a vol the base lots stand (nothing is guessed).
/// - `max_leverage > 0`: lots at most max_leverage x equity / notional.
///
/// Rounded down to the step. `None` when the result is below the minimum lot.
pub fn vol_target_lots(
    base: f64,
    spec: &SymbolSpec,
    price: f64,
    equity: f64,
    vol: Option<f64>,
    target_pct: f64,
    max_leverage: f64,
) -> Option<f64> {
    if target_pct <= 0.0 && max_leverage <= 0.0 {
        return Some(base);
    }
    let Some(notional) = notional_per_lot(spec, price) else {
        return Some(base);
    };
    let mut lots = base;
    if let (true, Some(v)) = (target_pct > 0.0, vol) {
        lots = target_pct / 100.0 * equity / (v * notional);
    }
    if max_leverage > 0.0 {
        lots = lots.min(max_leverage * equity / notional);
    }
    lots = lots.min(spec.volume_max.max(spec.volume_min));
    let step = if spec.volume_step > 0.0 {
        spec.volume_step
    } else {
        0.01
    };
    let rounded = ((lots / step) + 1e-9).floor() * step;
    (rounded.is_finite() && rounded + 1e-9 >= spec.volume_min)
        .then_some((rounded * 1e8).round() / 1e8)
}

/// Seconds of ticks the tick volatility reads (the experiment's half hour).
pub const TICK_VOL_WINDOW_S: i64 = 1800;
/// The mid is sampled on this grid, so bid-ask bounce between ticks does not
/// count as movement.
const TICK_VOL_STEP_MS: i64 = 5_000;
/// Fewest 5-second returns (10 minutes) before a tick volatility is given.
const TICK_VOL_MIN_RETURNS: usize = 120;
/// Ticks are measured in trading time; candle volatility runs over the
/// calendar with the weekend gap inside it. A 24/5 market trades 5 days of 7.
const TRADING_SHARE: f64 = 5.0 / 7.0;

/// Annualised realised volatility of the mid over the ticks in the half hour
/// up to `now_ms`, comparable with [`realised_vol`]. `None` with less than
/// ten minutes of ticks.
pub fn tick_realised_vol(ticks: &[super::ticks::Tick], now_ms: i64) -> Option<f64> {
    let start = now_ms - TICK_VOL_WINDOW_S * 1000;
    let first = ticks.partition_point(|t| t.time_ms <= start);
    let mut idx = first;
    let mut prev: Option<f64> = (first > 0).then(|| mid(&ticks[first - 1])).flatten();
    let (mut sum, mut n) = (0.0, 0usize);
    let mut g = start + TICK_VOL_STEP_MS;
    while g <= now_ms {
        let mut cur = None;
        while idx < ticks.len() && ticks[idx].time_ms <= g {
            if let Some(m) = mid(&ticks[idx]) {
                cur = Some(m);
            }
            idx += 1;
        }
        let at = cur.or(prev);
        if let (Some(a), Some(b)) = (prev, at) {
            let r = (b / a).ln();
            sum += r * r;
            n += 1;
        }
        prev = at;
        g += TICK_VOL_STEP_MS;
    }
    if n < TICK_VOL_MIN_RETURNS {
        return None;
    }
    let per_second = sum / (n as f64 * TICK_VOL_STEP_MS as f64 / 1000.0);
    let vol = (per_second * 365.25 * 86_400.0 * TRADING_SHARE).sqrt();
    (vol.is_finite() && vol > 0.0).then_some(vol)
}

fn mid(t: &super::ticks::Tick) -> Option<f64> {
    let m = (t.bid + t.ask) / 2.0;
    (m.is_finite() && m > 0.0 && t.ask >= t.bid).then_some(m)
}

/// The volatility sizing uses: the larger of the candles' and the ticks'.
/// Ticks only ever make a position smaller.
pub fn sizing_vol(bars: Option<f64>, ticks: Option<f64>) -> Option<f64> {
    match (bars, ticks) {
        (Some(b), Some(t)) => Some(b.max(t)),
        (b, t) => b.or(t),
    }
}

/// Tick-spike guard: skip an entry while tick volatility is above `k` times
/// the candles' (`k` 0 = off; either one unknown lets the entry through).
pub fn tick_spike(k: f64, bars: Option<f64>, ticks: Option<f64>) -> bool {
    match (k > 0.0, bars, ticks) {
        (true, Some(b), Some(t)) => b > 0.0 && t > k * b,
        _ => false,
    }
}

/// The last half hour of live ticks for each market, for [`tick_realised_vol`].
#[derive(Debug, Default)]
pub struct TickWindow {
    by_symbol: std::collections::HashMap<String, std::collections::VecDeque<super::ticks::Tick>>,
}

impl TickWindow {
    /// Keeps a tick; older ones than the window, and any out of order, go.
    pub fn record(&mut self, symbol: &str, tick: super::ticks::Tick) {
        let q = match self.by_symbol.get_mut(symbol) {
            Some(q) => q,
            None => self.by_symbol.entry(symbol.to_string()).or_default(),
        };
        if q.back().is_some_and(|b| tick.time_ms < b.time_ms) {
            return;
        }
        q.push_back(tick);
        let cut = tick.time_ms - TICK_VOL_WINDOW_S * 1000 - TICK_VOL_STEP_MS;
        while q.front().is_some_and(|f| f.time_ms < cut) {
            q.pop_front();
        }
    }

    /// The market's tick volatility, measured up to its latest tick.
    pub fn vol(&self, symbol: &str) -> Option<f64> {
        let q = self.by_symbol.get(symbol)?;
        let now = q.back()?.time_ms;
        let (a, b) = q.as_slices();
        if b.is_empty() {
            tick_realised_vol(a, now)
        } else {
            tick_realised_vol(&q.iter().copied().collect::<Vec<_>>(), now)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(time: i64, open: f64, close: f64) -> Bar {
        Bar {
            time,
            open,
            high: open.max(close),
            low: open.min(close),
            close,
            ..Default::default()
        }
    }

    #[test]
    fn spread_guard_needs_real_samples_and_blocks_above_k_times_the_hour_median() {
        let mut p = SpreadProfile::default();
        let t = 1_700_000_000; // some hour
        for _ in 0..(MIN_SPREAD_SAMPLES - 1) {
            p.record(t, 1.0);
        }
        assert_eq!(p.median(t), None, "too few samples: no median");
        assert!(!spread_too_wide(2.0, Some(10.0), p.median(t)));
        p.record(t + 60, 1.0);
        assert_eq!(p.median(t), Some(1.0));
        assert!(spread_too_wide(2.0, Some(2.5), p.median(t)));
        assert!(!spread_too_wide(2.0, Some(1.9), p.median(t)));
        assert!(
            !spread_too_wide(0.0, Some(99.0), p.median(t)),
            "off by default"
        );
        assert_eq!(
            p.median(t + 3_600),
            None,
            "another hour has its own samples"
        );
    }

    #[test]
    fn rollover_is_new_york_time_through_the_clock_change() {
        // 2026-01-15 (EST, UTC-5): 17:00 NY is 22:00 UTC.
        let jan = 1_768_435_200 + 22 * 3_600; // 2026-01-15 00:00 UTC + 22h
        assert!(in_rollover(jan));
        assert!(in_rollover(jan - 5 * 60));
        assert!(!in_rollover(jan - 6 * 60));
        assert!(!in_rollover(jan + 10 * 60));
        // 2026-07-15 (EDT, UTC-4): 17:00 NY is 21:00 UTC.
        let jul = 1_784_073_600 + 21 * 3_600;
        assert!(in_rollover(jul));
        assert!(!in_rollover(jul + 3_600), "22:00 UTC in summer is 18:00 NY");
    }

    #[test]
    fn open_guard_after_the_weekend_and_gap_guard_after_a_wide_gap() {
        let h = 3_600;
        // Friday close, then Sunday 22:00 reopen 2 days later with a 30-point gap.
        let mut bars = vec![bar(0, 100.0, 101.0), bar(h, 101.0, 102.0)];
        let reopen_at = h + 2 * 86_400;
        bars.push(bar(reopen_at, 132.0, 131.0));
        bars.push(bar(reopen_at + h, 131.0, 130.0));
        let r = last_reopen(&bars, h, 7 * 86_400).expect("break found");
        assert_eq!(r.at, reopen_at);
        assert!((r.gap - 30.0).abs() < 1e-9);
        assert!(r.shut_seconds >= WEEKEND_SHUT_SECONDS);
        assert!(reopen_blocks(Some(r), reopen_at + 10 * 60, 5.0, 30, 0.0));
        assert!(!reopen_blocks(Some(r), reopen_at + 31 * 60, 5.0, 30, 0.0));
        assert!(
            !reopen_blocks(Some(r), reopen_at + 10 * 60, 5.0, 0, 0.0),
            "off by default"
        );
        // Gap of 30 = 6 ATR: refused within 60 min at 3 ATR, allowed at 10 ATR.
        assert!(reopen_blocks(Some(r), reopen_at + 50 * 60, 5.0, 0, 3.0));
        assert!(!reopen_blocks(Some(r), reopen_at + 61 * 60, 5.0, 0, 3.0));
        assert!(!reopen_blocks(Some(r), reopen_at + 10 * 60, 5.0, 0, 10.0));
        // No break in continuous candles.
        let flat: Vec<Bar> = (0..10).map(|i| bar(i * h, 1.0, 1.0)).collect();
        assert_eq!(last_reopen(&flat, h, 86_400), None);
    }

    #[test]
    fn vol_target_sizes_to_target_and_leverage_caps() {
        let spec = SymbolSpec {
            symbol: "EURUSD".into(),
            digits: 5,
            point: 0.00001,
            tick_size: 0.00001,
            tick_value: 1.0,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 100.0,
            contract_size: 100_000.0,
            ..Default::default()
        };
        // 1 lot at 1.10 = 110,000 USD notional.
        assert!((notional_per_lot(&spec, 1.10).unwrap() - 110_000.0).abs() < 1e-6);
        // Target 10% of 10,000 = 1,000 vol; at 8% vol: 1,000 / (0.08 x 110,000) = 0.1136 -> 0.11.
        assert_eq!(
            vol_target_lots(0.5, &spec, 1.10, 10_000.0, Some(0.08), 10.0, 0.0),
            Some(0.11)
        );
        // Leverage 5x: 50,000 / 110,000 = 0.4545 -> 0.45 caps 0.5.
        assert_eq!(
            vol_target_lots(0.5, &spec, 1.10, 10_000.0, None, 0.0, 5.0),
            Some(0.45)
        );
        assert_eq!(
            vol_target_lots(0.5, &spec, 1.10, 10_000.0, Some(0.08), 0.0, 0.0),
            Some(0.5),
            "off: unchanged"
        );
        assert_eq!(
            vol_target_lots(0.5, &spec, 1.10, 10.0, Some(0.08), 10.0, 0.0),
            None,
            "below the minimum lot"
        );
    }

    #[test]
    fn realised_vol_annualises_by_calendar_time() {
        // Alternating +-1% daily closes, one candle a day.
        let bars: Vec<Bar> = (0..60)
            .map(|i| bar(i * 86_400, 100.0, if i % 2 == 0 { 100.0 } else { 101.0 }))
            .collect();
        let v = realised_vol(&bars, 50).unwrap();
        // daily stdev ~1%, x sqrt(365.25) ~ 0.19
        assert!(v > 0.15 && v < 0.25, "{v}");
        assert_eq!(realised_vol(&bars[..10], 50), None);
    }

    fn ticks_with_moves(step: f64, every_ms: i64, minutes: i64) -> Vec<super::super::ticks::Tick> {
        let n = minutes * 60_000 / every_ms;
        (0..n)
            .map(|i| {
                let m = 1.1 + if i % 2 == 0 { 0.0 } else { step };
                super::super::ticks::Tick {
                    time_ms: i * every_ms,
                    bid: m - 0.00005,
                    ask: m + 0.00005,
                }
            })
            .collect()
    }

    #[test]
    fn tick_vol_needs_ten_minutes_and_grows_with_the_moves() {
        let short = ticks_with_moves(0.0001, 5_000, 8);
        assert_eq!(
            tick_realised_vol(&short, short.last().unwrap().time_ms),
            None
        );
        let calm = ticks_with_moves(0.0001, 5_000, 30);
        let wild = ticks_with_moves(0.0004, 5_000, 30);
        let now = calm.last().unwrap().time_ms;
        let (c, w) = (
            tick_realised_vol(&calm, now).unwrap(),
            tick_realised_vol(&wild, now).unwrap(),
        );
        assert!(
            (w / c - 4.0).abs() < 0.05,
            "vol scales with the move: {c} {w}"
        );
        // A flat half hour has no volatility to give.
        let flat = ticks_with_moves(0.0, 5_000, 30);
        assert_eq!(tick_realised_vol(&flat, now), None);
    }

    #[test]
    fn tick_vol_ignores_bounce_inside_the_five_second_grid() {
        // Bouncing every second but back where it was at each 5-second mark.
        let bounce: Vec<_> = (0..1800)
            .map(|i| {
                let m = 1.1 + if i % 5 == 0 { 0.0 } else { 0.001 };
                super::super::ticks::Tick {
                    time_ms: i * 1000,
                    bid: m,
                    ask: m,
                }
            })
            .collect();
        assert_eq!(tick_realised_vol(&bounce, 1_799_000), None);
    }

    #[test]
    fn sizing_reads_the_larger_vol_and_the_spike_guard_compares_them() {
        assert_eq!(sizing_vol(Some(0.08), Some(0.2)), Some(0.2));
        assert_eq!(sizing_vol(Some(0.08), Some(0.05)), Some(0.08));
        assert_eq!(sizing_vol(None, Some(0.05)), Some(0.05));
        assert_eq!(sizing_vol(None, None), None);
        assert!(tick_spike(2.0, Some(0.1), Some(0.25)));
        assert!(!tick_spike(2.0, Some(0.1), Some(0.15)));
        assert!(!tick_spike(0.0, Some(0.1), Some(0.9)), "off");
        assert!(!tick_spike(2.0, None, Some(0.9)), "nothing to compare with");
    }

    #[test]
    fn tick_window_keeps_half_an_hour_and_reads_like_the_slice() {
        let mut w = TickWindow::default();
        let ticks = ticks_with_moves(0.0002, 1_000, 50);
        for t in &ticks {
            w.record("EURUSD", *t);
        }
        let now = ticks.last().unwrap().time_ms;
        assert_eq!(w.vol("EURUSD"), tick_realised_vol(&ticks, now));
        assert!(w.by_symbol["EURUSD"].len() <= 1_806);
        assert_eq!(w.vol("GBPUSD"), None);
    }
}

/// Gross notional of open positions plus `volume` lots of `symbol`, against
/// `max_leverage` times equity. Positions whose spec or price is unknown
/// count nothing (no notional is guessed).
pub fn account_leverage_ok(
    snap: &crate::model::AccountSnapshot,
    symbol: &str,
    volume: f64,
    max_leverage: f64,
) -> Result<(), String> {
    if max_leverage <= 0.0 || snap.equity <= 0.0 {
        return Ok(());
    }
    let notional = |sym: &str, price: f64, lots: f64| {
        snap.specs
            .get(sym)
            .and_then(|s| notional_per_lot(s, price))
            .map_or(0.0, |n| n * lots.abs())
    };
    let open: f64 = snap
        .positions
        .iter()
        .map(|p| {
            notional(
                &p.symbol,
                snap.quotes
                    .get(&p.symbol)
                    .map_or(p.price_open, |q| (q.bid + q.ask) / 2.0),
                p.volume,
            )
        })
        .sum();
    let price = snap
        .quotes
        .get(symbol)
        .map(|q| (q.bid + q.ask) / 2.0)
        .unwrap_or(0.0);
    let total = open + notional(symbol, price, volume);
    let lev = total / snap.equity;
    if lev > max_leverage + 1e-9 {
        return Err(format!(
            "Account leverage cap ({max_leverage:.1}x) exceeded: {lev:.1}x of equity after this entry"
        ));
    }
    Ok(())
}
