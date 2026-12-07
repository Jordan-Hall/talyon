use crate::model::{Bar, Side};
use crate::rules::strategy::Signal;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Setup {
    #[default]
    TrendPullback,
    DonchianBreakout,
    RangeReversion,
    LiquiditySweep,
    SessionRetest,
    FvgRetest,
    IfvgRetest,
    /// Larry Connors' RSI(2) pullback: RSI(`rsi_period`) under `rsi_level`
    /// while the close is above the `slow` average buys (over 100 - level
    /// below it sells).
    RsiPullback,
    /// John Bollinger's squeeze: the bands (`lookback` candles, `band_sd`
    /// deviations) were at their narrowest of `squeeze_bars` candles within
    /// the last five, and this candle closes outside them.
    BollingerSqueeze,
    /// An inside candle (within the one before it, the mother), then a close
    /// beyond the mother's high (buy) or low (sell), with the `fast`/`slow`
    /// trend on these candles.
    InsideBarBreakout,
    /// Toby Crabel's opening range breakout: the first close beyond the
    /// session's opening range (`session_start_utc` for
    /// `session_range_minutes`, on `session_zone`'s clock) the same day.
    SessionBreakout,
    /// Three consecutive down closes while above the `slow` average buys
    /// (three consecutive up closes below it sells unless `long_only`).
    ConsecutivePullback,
    /// The turn of the month (Lakonishok & Smidt 1988; McConnell & Xu
    /// 2008): on daily candles, buys the close of the month's last trading
    /// day (a weekday whose next weekday falls in a new calendar month, by
    /// the candle's UTC date) while the close is above the `slow` average.
    /// Buys only.
    TurnOfMonth,
    /// Internal bar strength reversion: (close - low) / (high - low) under
    /// 0.2 while the close is above the `slow` average buys (over 0.8 below
    /// it sells unless `long_only`).
    IbsReversion,
    /// Carry with the trend: the `fast` average crossing the `slow` one
    /// gives the side, and the trade is taken only where the broker's live
    /// swap pays that side (checked when the order is planned; an unknown
    /// swap refuses). Off unless a strategy chooses it.
    Carry,
    /// The opening drive (Gao, Han, Li & Zhou 2018, "Market intraday
    /// momentum"): the move from the prior session's close (`session_start_utc`
    /// + 390 minutes, the day before) to the close of the session's first
    /// `session_range_minutes` gives the side, when it is at least
    /// `min_gap_atr` ATRs. The trade is taken at the close of the candle that
    /// ends `entry_after_minutes` after the session start (the drive's end
    /// when that is under the drive), so 30 trades the drive itself and 360
    /// the last half hour of a New York cash day. Pair it with an
    /// `exit_after_bars` time exit.
    OpeningDrive,
    /// A Silver Bullet style entry: inside the window (`session_start_utc` for
    /// `session_range_minutes`), price first takes the low (buy) or the high
    /// (sell) of the six hours before the window, then a fair value gap formed
    /// inside the window is retested and closed beyond with the candle's body.
    /// The side swept first decides; the stop is the sweep's extreme.
    SilverBullet,
    /// Balanced Price Range (BPR) retest: an existing FVG is closed through
    /// (disrespected) and overlapped by a fresh opposite-side FVG; enters on
    /// the first retest of the overlapping range that closes back out its way.
    BprRetest,
    /// Breaker Block retest: a failed Order Block whose polarity flipped after
    /// price closed cleanly beyond it; enters on its first retest.
    BreakerRetest,
    /// Unicorn Model: an active Breaker Block overlapped by a fresh same-side
    /// Fair Value Gap; enters on retest of the intersection.
    UnicornModel,
    /// Two-bar "Out-and-In" liquidity sweep: bar n-2 closes beyond the lookback
    /// extreme, and bar n-1 immediately closes back inside in the reversal side.
    OutAndInSweep,
    /// Candle Range Theory (CRT) anchored inside an active Fair Value Gap (IRL):
    /// the signal candle sweeps the prior candle's low/high and closes back
    /// inside while touching an active same-direction FVG.
    CrtInIrl,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
fn is_rsi_period_default(v: &usize) -> bool {
    *v == 2
}
fn is_rsi_level_default(v: &f64) -> bool {
    *v == 10.0
}
fn is_band_sd_default(v: &f64) -> bool {
    *v == 2.0
}
fn is_squeeze_bars_default(v: &usize) -> bool {
    *v == 120
}
/// The closes the RSI pullback reads, live and in a replay alike.
const RSI_CLOSES: usize = 100;
/// The squeeze counts when its narrowest candle is one of the last this many.
const SQUEEZE_RECENT: usize = 5;
/// Candles the opening drive and Silver Bullet read: a day and a half of M15.
const SESSION_BARS: usize = 150;
/// Minutes from a New York cash open to the prior close it is measured from.
const PRIOR_CLOSE_MIN: i64 = 1440 - 390;
/// Minutes before the Silver Bullet window whose high and low are the liquidity.
const SWEEP_RANGE_MIN: i64 = 360;
/// Closed candles the live desk hands a strategy (STRATEGY_BARS).
const MAX_BARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    pub setup: Setup,
    pub lookback: usize,
    pub fast: usize,
    pub slow: usize,
    pub atr_period: usize,
    pub range_max_efficiency: f64,
    pub min_gap_atr: f64,
    pub session_start_utc: u32,
    pub session_range_minutes: u32,
    pub higher_timeframe_trend: bool,
    pub higher_timeframe_factor: usize,
    // The settings below are left out of the JSON at their defaults, so a
    // strategy that does not use them is written exactly as before and an
    // older engine still reads it.
    /// RSI pullback: the RSI's candles and the level it must be under.
    #[serde(skip_serializing_if = "is_rsi_period_default")]
    pub rsi_period: usize,
    #[serde(skip_serializing_if = "is_rsi_level_default")]
    pub rsi_level: f64,
    /// Bollinger squeeze: the bands' width in standard deviations, and how
    /// many candles the narrowest width is looked for in.
    #[serde(skip_serializing_if = "is_band_sd_default")]
    pub band_sd: f64,
    #[serde(skip_serializing_if = "is_squeeze_bars_default")]
    pub squeeze_bars: usize,
    /// The clock `session_start_utc` is read on: Fixed is UTC; London and New
    /// York are their local time, summer time included.
    #[serde(skip_serializing_if = "is_default")]
    pub session_zone: crate::rulebook::Zone,
    /// When true, suppress short entries (used for structural bull-trend assets
    /// such as US equity indices and spot Bitcoin).
    #[serde(skip_serializing_if = "is_default")]
    pub long_only: bool,
    /// Opening drive: minutes after the session start whose candle close
    /// takes the trade (0 = the drive's own end).
    #[serde(skip_serializing_if = "is_default")]
    pub entry_after_minutes: u32,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            setup: Setup::TrendPullback,
            lookback: 20,
            fast: 12,
            slow: 48,
            atr_period: 14,
            range_max_efficiency: 0.25,
            min_gap_atr: 0.15,
            session_start_utc: 420,
            session_range_minutes: 60,
            higher_timeframe_trend: false,
            higher_timeframe_factor: 4,
            rsi_period: 2,
            rsi_level: 10.0,
            band_sd: 2.0,
            squeeze_bars: 120,
            session_zone: crate::rulebook::Zone::Fixed,
            long_only: false,
            entry_after_minutes: 0,
        }
    }
}
impl Model {
    pub fn validate(&self) -> Result<(), String> {
        if !(3..=200).contains(&self.lookback)
            || !(2..=100).contains(&self.fast)
            || self.slow <= self.fast
            || self.slow > 250
            || !(2..=100).contains(&self.atr_period)
            || !self.range_max_efficiency.is_finite()
            || !(0.0..=1.0).contains(&self.range_max_efficiency)
            || !self.min_gap_atr.is_finite()
            || self.min_gap_atr < 0.0
            || self.session_start_utc >= 1440
            || self.session_range_minutes == 0
            || self.session_range_minutes > 1440 - self.session_start_utc
        {
            return Err("invalid research setup parameters".into());
        }
        if !(2..=6).contains(&self.higher_timeframe_factor)
            || (self.higher_timeframe_trend && self.higher_timeframe_factor * self.slow > 300)
        {
            return Err("higher timeframe filter requires 2-6 base bars per candle and at most 300 base bars of warmup".into());
        }
        if !(2..=50).contains(&self.rsi_period)
            || !self.rsi_level.is_finite()
            || !(1.0..50.0).contains(&self.rsi_level)
            || !self.band_sd.is_finite()
            || !(0.5..=4.0).contains(&self.band_sd)
            || !(10..=250).contains(&self.squeeze_bars)
            || self.entry_after_minutes >= 1440
        {
            return Err("invalid research setup parameters".into());
        }
        if self.bars_needed() > MAX_BARS {
            return Err(format!("this setup reads more than {MAX_BARS} candles"));
        }
        Ok(())
    }
    /// Closed candles one decision reads.
    pub fn bars_needed(&self) -> usize {
        let base = self.slow.max(self.lookback + 1).max(self.atr_period + 1) + 1;
        let own = match self.setup {
            Setup::BollingerSqueeze => self.lookback + self.squeeze_bars + 2,
            Setup::RsiPullback => RSI_CLOSES + 1,
            Setup::OpeningDrive | Setup::SilverBullet => SESSION_BARS,
            _ => 0,
        };
        base.max(own)
    }
    /// UTC second the session range starts on the UTC day of `t`.
    fn session_start(&self, t: i64) -> i64 {
        let day = t.div_euclid(86_400);
        let offset =
            crate::rulebook::zone_offset_min(self.session_zone, 0, day, self.session_start_utc)
                as i64;
        day * 86_400 + (self.session_start_utc as i64 - offset) * 60
    }
    pub fn evaluate(&self, bars: &[Bar]) -> Option<Signal> {
        self.validate().ok()?;
        let need = self.bars_needed();
        if bars.len() < need
            || bars.windows(2).any(|b| b[1].time <= b[0].time)
            || bars.iter().any(|b| {
                ![b.open, b.high, b.low, b.close]
                    .iter()
                    .all(|p| p.is_finite() && *p > 0.0)
                    || b.low > b.open.min(b.close)
                    || b.high < b.open.max(b.close)
            })
        {
            return None;
        }
        let n = bars.len();
        let last = bars[n - 1];
        let prev = bars[n - 2];
        let history = &bars[n - 1 - self.lookback..n - 1];
        let hi = history
            .iter()
            .map(|b| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let lo = history.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
        let average = |end: usize, count: usize| {
            bars[end - count..end].iter().map(|b| b.close).sum::<f64>() / count as f64
        };
        let fast = average(n - 1, self.fast);
        let slow = average(n - 1, self.slow);
        let atr = atr(&bars[..n - 1], self.atr_period)?;
        let trend = if fast > slow { Side::Buy } else { Side::Sell };
        let found = match self.setup {
            Setup::TrendPullback => {
                if fast > slow
                    && prev.low <= fast
                    && prev.close <= fast
                    && last.close > fast
                    && last.close > last.open
                {
                    Some((Side::Buy, prev.low.min(last.low)))
                } else if fast < slow
                    && prev.high >= fast
                    && prev.close >= fast
                    && last.close < fast
                    && last.close < last.open
                {
                    Some((Side::Sell, prev.high.max(last.high)))
                } else {
                    None
                }
            }
            Setup::DonchianBreakout => {
                if last.close > hi {
                    Some((Side::Buy, lo))
                } else if last.close < lo {
                    Some((Side::Sell, hi))
                } else {
                    None
                }
            }
            Setup::RangeReversion => {
                let travel = history
                    .windows(2)
                    .map(|w| (w[1].close - w[0].close).abs())
                    .sum::<f64>();
                let efficiency = if travel > 0.0 {
                    (prev.close - history[0].close).abs() / travel
                } else {
                    0.0
                };
                if efficiency > self.range_max_efficiency {
                    None
                } else if last.low <= lo && last.close > lo && last.close > last.open {
                    Some((Side::Buy, last.low))
                } else if last.high >= hi && last.close < hi && last.close < last.open {
                    Some((Side::Sell, last.high))
                } else {
                    None
                }
            }
            Setup::LiquiditySweep => {
                if last.low < lo && last.close > lo && last.close > last.open && trend == Side::Buy
                {
                    Some((Side::Buy, last.low))
                } else if last.high > hi
                    && last.close < hi
                    && last.close < last.open
                    && trend == Side::Sell
                {
                    Some((Side::Sell, last.high))
                } else {
                    None
                }
            }
            Setup::SessionRetest => {
                let start = self.session_start(last.time);
                let end = start + self.session_range_minutes as i64 * 60;
                let range: Vec<&Bar> = bars[..n - 2]
                    .iter()
                    .filter(|b| b.time >= start && b.time < end)
                    .collect();
                let step = last.time - prev.time;
                // No inferred range from partial history or a candle crossing its end.
                if step <= 0
                    || range.first().map(|b| b.time) != Some(start)
                    || range.last().map(|b| b.time + step) != Some(end)
                    || range.windows(2).any(|w| w[1].time - w[0].time != step)
                    || prev.time < end
                {
                    None
                } else {
                    let top = range
                        .iter()
                        .map(|b| b.high)
                        .fold(f64::NEG_INFINITY, f64::max);
                    let bottom = range.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
                    if prev.close > top && last.low <= top && last.close > top {
                        Some((Side::Buy, last.low.min(top)))
                    } else if prev.close < bottom && last.high >= bottom && last.close < bottom {
                        Some((Side::Sell, last.high.max(bottom)))
                    } else {
                        None
                    }
                }
            }
            Setup::FvgRetest | Setup::IfvgRetest => self.gap(bars, atr, i64::MIN),
            Setup::BprRetest => self.bpr(bars),
            Setup::BreakerRetest => {
                let s = crate::rules::flow::breaker_block_signal(
                    bars,
                    2,
                    self.lookback.max(20) as u32,
                    false,
                )?;
                Some((s.side, s.stop_anchor))
            }
            Setup::UnicornModel => {
                let s = crate::rules::flow::breaker_block_signal(
                    bars,
                    2,
                    self.lookback.max(20) as u32,
                    true,
                )?;
                Some((s.side, s.stop_anchor))
            }
            Setup::OutAndInSweep => {
                let prior = &bars[n - 2 - self.lookback.min(n - 2)..n - 2];
                if prior.is_empty() {
                    None
                } else {
                    let p_hi = prior
                        .iter()
                        .map(|b| b.high)
                        .fold(f64::NEG_INFINITY, f64::max);
                    let p_lo = prior.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
                    if prev.close < p_lo && last.close > p_lo && last.close > last.open {
                        Some((Side::Buy, prev.low.min(last.low)))
                    } else if prev.close > p_hi && last.close < p_hi && last.close < last.open {
                        Some((Side::Sell, prev.high.max(last.high)))
                    } else {
                        None
                    }
                }
            }
            Setup::CrtInIrl => self.crt_in_irl(bars),
            Setup::OpeningDrive => self.opening_drive(bars, atr),
            Setup::SilverBullet => self.silver_bullet(bars, atr),
            Setup::RsiPullback => {
                // The same last closes live and in a replay: Wilder's RSI
                // settles well within them for the short periods it uses.
                let closes: Vec<f64> = bars[n.saturating_sub(RSI_CLOSES)..]
                    .iter()
                    .map(|b| b.close)
                    .collect();
                let r = crate::rules::confirm::rsi(&closes, self.rsi_period)?;
                let long_average = average(n, self.slow);
                if last.close > long_average && r < self.rsi_level {
                    Some((Side::Buy, last.low))
                } else if last.close < long_average && r > 100.0 - self.rsi_level {
                    Some((Side::Sell, last.high))
                } else {
                    None
                }
            }
            Setup::BollingerSqueeze => self.squeeze(bars),
            Setup::InsideBarBreakout => {
                let mother = bars[n - 3];
                let inside = prev.high <= mother.high && prev.low >= mother.low;
                if !inside {
                    None
                } else if last.close > mother.high && fast > slow {
                    Some((Side::Buy, mother.low))
                } else if last.close < mother.low && fast < slow {
                    Some((Side::Sell, mother.high))
                } else {
                    None
                }
            }
            Setup::SessionBreakout => {
                let start = self.session_start(last.time);
                let end = start + self.session_range_minutes as i64 * 60;
                let step = last.time - prev.time;
                let range: Vec<&Bar> = bars[..n - 1]
                    .iter()
                    .filter(|b| b.time >= start && b.time < end)
                    .collect();
                // The whole range on these candles, none crossing its end,
                // and no close beyond it since: this is the first break.
                if step <= 0
                    || last.time < end
                    || last.time >= start + 86_400
                    || range.first().map(|b| b.time) != Some(start)
                    || range.last().map(|b| b.time + step) != Some(end)
                    || range.windows(2).any(|w| w[1].time - w[0].time != step)
                {
                    None
                } else {
                    let top = range
                        .iter()
                        .map(|b| b.high)
                        .fold(f64::NEG_INFINITY, f64::max);
                    let bottom = range.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
                    let broken_before = bars[..n - 1]
                        .iter()
                        .any(|b| b.time >= end && (b.close > top || b.close < bottom));
                    if broken_before {
                        None
                    } else if last.close > top {
                        Some((Side::Buy, bottom))
                    } else if last.close < bottom {
                        Some((Side::Sell, top))
                    } else {
                        None
                    }
                }
            }
            Setup::ConsecutivePullback => {
                if n < 4 {
                    None
                } else {
                    let long_average = average(n, self.slow);
                    let c0 = bars[n - 1].close;
                    let c1 = bars[n - 2].close;
                    let c2 = bars[n - 3].close;
                    let c3 = bars[n - 4].close;
                    if c0 > long_average && c0 < c1 && c1 < c2 && c2 < c3 {
                        Some((Side::Buy, last.low))
                    } else if c0 < long_average && c0 > c1 && c1 > c2 && c2 > c3 {
                        Some((Side::Sell, last.high))
                    } else {
                        None
                    }
                }
            }
            Setup::TurnOfMonth => {
                let long_average = average(n, self.slow);
                (last.close > long_average && last_trading_day_of_month(last.time))
                    .then_some((Side::Buy, last.low))
            }
            Setup::Carry => {
                let (fast_now, slow_now) = (average(n, self.fast), average(n, self.slow));
                if fast <= slow && fast_now > slow_now {
                    Some((Side::Buy, lo))
                } else if fast >= slow && fast_now < slow_now {
                    Some((Side::Sell, hi))
                } else {
                    None
                }
            }
            Setup::IbsReversion => {
                let long_average = average(n, self.slow);
                let range = last.high - last.low;
                if range <= 0.0 {
                    None
                } else {
                    let ibs = (last.close - last.low) / range;
                    if last.close > long_average && ibs < IBS_LOW {
                        Some((Side::Buy, last.low))
                    } else if last.close < long_average && ibs > 1.0 - IBS_LOW {
                        Some((Side::Sell, last.high))
                    } else {
                        None
                    }
                }
            }
        }?;
        if self.long_only && found.0 == Side::Sell {
            return None;
        }
        if self.higher_timeframe_trend && self.higher_trend(bars)? != found.0 {
            return None;
        }
        Some(Signal {
            side: found.0,
            stop_anchor: found.1,
            target: None,
            reason: format!("native-research-v1:{:?}", self.setup),
        })
    }
    fn higher_trend(&self, bars: &[Bar]) -> Option<Side> {
        let step = bars.last()?.time - bars.get(bars.len().checked_sub(2)?)?.time;
        if step <= 0 {
            return None;
        }
        let width = step * self.higher_timeframe_factor as i64;
        let mut grouped: std::collections::BTreeMap<i64, Vec<&Bar>> =
            std::collections::BTreeMap::new();
        for b in bars {
            grouped
                .entry(b.time.div_euclid(width) * width)
                .or_default()
                .push(b);
        }
        let closes: Vec<f64> = grouped
            .into_iter()
            .filter_map(|(bucket, group)| {
                if group.len() != self.higher_timeframe_factor
                    || group.first()?.time != bucket
                    || group.last()?.time + step != bucket + width
                    || group.windows(2).any(|w| w[1].time - w[0].time != step)
                {
                    return None;
                }
                Some(group.last()?.close)
            })
            .collect();
        if closes.len() < self.slow {
            return None;
        }
        let mean = |count: usize| closes[closes.len() - count..].iter().sum::<f64>() / count as f64;
        let fast = mean(self.fast);
        let slow = mean(self.slow);
        if fast > slow {
            Some(Side::Buy)
        } else if fast < slow {
            Some(Side::Sell)
        } else {
            None
        }
    }
    /// Bollinger bands of the `lookback` closes ending before `end`:
    /// (middle, half-width).
    fn bands(&self, bars: &[Bar], end: usize) -> Option<(f64, f64)> {
        let k = self.lookback;
        if end < k || end > bars.len() {
            return None;
        }
        let window = &bars[end - k..end];
        let mean = window.iter().map(|b| b.close).sum::<f64>() / k as f64;
        let var = window.iter().map(|b| (b.close - mean).powi(2)).sum::<f64>() / k as f64;
        let half = self.band_sd * var.sqrt();
        (mean.is_finite() && half.is_finite() && mean > 0.0).then_some((mean, half))
    }
    fn squeeze(&self, bars: &[Bar]) -> Option<(Side, f64)> {
        let n = bars.len();
        if n < self.lookback + self.squeeze_bars + 2 {
            return None;
        }
        let last = bars[n - 1];
        let prev = bars[n - 2];
        // Band widths (against the middle) at each of the candles before this one.
        let widths: Vec<f64> = (n - self.squeeze_bars..n)
            .map(|end| self.bands(bars, end).map(|(m, h)| 2.0 * h / m))
            .collect::<Option<_>>()?;
        let narrowest = widths
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))?
            .0;
        if narrowest + SQUEEZE_RECENT < widths.len() {
            return None;
        }
        let (mid_before, half_before) = self.bands(bars, n - 1)?;
        if prev.close > mid_before + half_before || prev.close < mid_before - half_before {
            return None;
        }
        let (mid, half) = self.bands(bars, n)?;
        if last.close > mid + half {
            Some((Side::Buy, mid))
        } else if last.close < mid - half {
            Some((Side::Sell, mid))
        } else {
            None
        }
    }
    fn opening_drive(&self, bars: &[Bar], atr: f64) -> Option<(Side, f64)> {
        let n = bars.len();
        let (last, prev) = (bars[n - 1], bars[n - 2]);
        let step = last.time - prev.time;
        if step <= 0 {
            return None;
        }
        // The session this candle belongs to started at most a day before it.
        let mut start = self.session_start(last.time);
        if start > last.time {
            start = self.session_start(last.time - 86_400);
        }
        let drive_end = start + self.session_range_minutes as i64 * 60;
        let entry_at = start + self.entry_after_minutes.max(self.session_range_minutes) as i64 * 60;
        if last.time + step != entry_at {
            return None;
        }
        let ends = |b: &Bar| b.time + step;
        let drive = bars.iter().rev().find(|b| ends(b) == drive_end)?;
        let reference_end = start - PRIOR_CLOSE_MIN * 60;
        let reference = bars.iter().rev().find(|b| ends(b) <= reference_end)?;
        // A weekend is the most a prior close may lie behind.
        if reference_end - ends(reference) > 3 * 86_400 {
            return None;
        }
        let session: Vec<&Bar> = bars.iter().filter(|b| b.time >= start).collect();
        if session.first().map(|b| b.time) != Some(start) {
            return None;
        }
        let moved = drive.close - reference.close;
        if moved.abs() < self.min_gap_atr * atr {
            return None;
        }
        if moved > 0.0 {
            Some((
                Side::Buy,
                session.iter().map(|b| b.low).fold(f64::INFINITY, f64::min),
            ))
        } else {
            Some((
                Side::Sell,
                session
                    .iter()
                    .map(|b| b.high)
                    .fold(f64::NEG_INFINITY, f64::max),
            ))
        }
    }
    fn silver_bullet(&self, bars: &[Bar], atr: f64) -> Option<(Side, f64)> {
        let n = bars.len();
        let last = bars[n - 1];
        let start = self.session_start(last.time);
        let end = start + self.session_range_minutes as i64 * 60;
        if last.time < start || last.time >= end {
            return None;
        }
        let before: Vec<&Bar> = bars
            .iter()
            .filter(|b| b.time >= start - SWEEP_RANGE_MIN * 60 && b.time < start)
            .collect();
        // The whole six hours must be there, or the liquidity is a guess.
        if before.first().map(|b| b.time) != Some(start - SWEEP_RANGE_MIN * 60) {
            return None;
        }
        let high = before
            .iter()
            .map(|b| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let low = before.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
        let window = &bars[..n - 1];
        let window: Vec<&Bar> = window.iter().filter(|b| b.time >= start).collect();
        // The side taken first decides; one candle taking both refuses.
        let side = match window.iter().find(|b| b.low < low || b.high > high) {
            Some(b) if b.low < low && b.high > high => return None,
            Some(b) if b.low < low => Side::Buy,
            Some(_) => Side::Sell,
            None => return None,
        };
        let swept_low = window.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
        let swept_high = window
            .iter()
            .map(|b| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let (found, _) = self.gap(bars, atr, start)?;
        if found != side {
            return None;
        }
        Some((
            side,
            if side == Side::Buy {
                swept_low
            } else {
                swept_high
            },
        ))
    }
    /// A gap retest; `formed_from` keeps only gaps whose third candle opens
    /// at or after that time.
    fn gap(&self, bars: &[Bar], atr: f64, formed_from: i64) -> Option<(Side, f64)> {
        let n = bars.len();
        let last = bars[n - 1];
        for end in (2.max(n.saturating_sub(self.lookback))..n - 1).rev() {
            if bars[end - 2].time < formed_from {
                continue;
            }
            let (lo, hi, bull) = if bars[end].low > bars[end - 2].high {
                (bars[end - 2].high, bars[end].low, true)
            } else if bars[end].high < bars[end - 2].low {
                (bars[end].high, bars[end - 2].low, false)
            } else {
                continue;
            };
            if hi - lo < self.min_gap_atr * atr {
                continue;
            }
            let after = &bars[end + 1..n - 1];
            let broken = after
                .iter()
                .position(|b| if bull { b.close < lo } else { b.close > hi });
            let buy = if self.setup != Setup::IfvgRetest {
                if broken.is_some() || after.iter().any(|b| b.low <= hi && b.high >= lo) {
                    continue;
                }
                bull
            } else {
                let Some(at) = broken else {
                    continue;
                };
                // Inversion must predate the trigger; only the first retest is eligible.
                if after[at + 1..].iter().any(|b| {
                    (b.low <= hi && b.high >= lo) || if bull { b.close > hi } else { b.close < lo }
                }) {
                    continue;
                }
                !bull
            };
            if last.low > hi || last.high < lo {
                continue;
            }
            if buy && last.close > hi && last.close > last.open {
                return Some((Side::Buy, last.low.min(lo)));
            }
            if !buy && last.close < lo && last.close < last.open {
                return Some((Side::Sell, last.high.max(hi)));
            }
        }
        None
    }
    fn bpr(&self, bars: &[Bar]) -> Option<(Side, f64)> {
        let n = bars.len();
        if n < 6 {
            return None;
        }
        let last = bars[n - 1];
        let step = last.time - bars[n - 2].time;
        if step <= 0 {
            return None;
        }
        let bprs = crate::markup::gaps::balanced_price_ranges(&bars[..n - 1], step, 0.0, 0);
        for b in bprs {
            // Require the BPR to have formed within the lookback window.
            let max_age_sec = self.lookback.max(10) as i64 * step;
            if last.time - b.formed_at > max_age_sec || b.formed_at >= last.time {
                continue;
            }
            if last.low > b.hi || last.high < b.lo {
                continue;
            }
            if b.bullish && last.close > b.hi && last.close > last.open {
                return Some((Side::Buy, last.low.min(b.lo)));
            }
            if !b.bullish && last.close < b.lo && last.close < last.open {
                return Some((Side::Sell, last.high.max(b.hi)));
            }
        }
        None
    }
    fn crt_in_irl(&self, bars: &[Bar]) -> Option<(Side, f64)> {
        let n = bars.len();
        if n < 6 {
            return None;
        }
        let last = bars[n - 1];
        let prev = bars[n - 2];
        let step = last.time - prev.time;
        if step <= 0 {
            return None;
        }
        let bull_crt = last.low < prev.low && last.close > prev.low && last.close > last.open;
        let bear_crt = last.high > prev.high && last.close < prev.high && last.close < last.open;
        if !bull_crt && !bear_crt {
            return None;
        }
        let fvgs = crate::markup::gaps::gaps(&bars[..n - 1], step, 0.0, 0);
        if bull_crt {
            let in_bull_irl = fvgs
                .iter()
                .any(|g| g.bullish && !g.inverted && last.low <= g.hi && last.high >= g.lo);
            if in_bull_irl {
                return Some((Side::Buy, last.low));
            }
        }
        if bear_crt {
            let in_bear_irl = fvgs
                .iter()
                .any(|g| !g.bullish && !g.inverted && last.low <= g.hi && last.high >= g.lo);
            if in_bear_irl {
                return Some((Side::Sell, last.high));
            }
        }
        None
    }
}
/// Internal bar strength under this buys (over 1 - this sells).
const IBS_LOW: f64 = 0.2;

/// True when the UTC day of `t` is a weekday whose next weekday is in a new
/// calendar month (a Friday counts when the Monday after is).
fn last_trading_day_of_month(t: i64) -> bool {
    // Day 0 (1 Jan 1970) was a Thursday: 0 = Sunday .. 6 = Saturday.
    let weekday = |d: i64| (d + 4).rem_euclid(7);
    let day = t.div_euclid(86_400);
    if matches!(weekday(day), 0 | 6) {
        return false;
    }
    let mut next = day + 1;
    while matches!(weekday(next), 0 | 6) {
        next += 1;
    }
    let (_, month, _) = crate::chart_frame::civil_from_days(day);
    let (_, next_month, _) = crate::chart_frame::civil_from_days(next);
    month != next_month
}

pub fn atr(bars: &[Bar], period: usize) -> Option<f64> {
    if period == 0 || bars.len() <= period {
        return None;
    }
    let value = bars[bars.len() - period - 1..]
        .windows(2)
        .map(|w| {
            (w[1].high - w[1].low)
                .max((w[1].high - w[0].close).abs())
                .max((w[1].low - w[0].close).abs())
        })
        .sum::<f64>()
        / period as f64;
    (value.is_finite() && value > 0.0).then_some(value)
}
