//! Confirmations a strategy's signal must pass on its signal bar, and the
//! higher-timeframe helpers they use. Every check reads only the closed bars
//! it is given and the broker clock offset, so live and replay agree.
//!
//! A check that cannot be measured (too little history for its averages)
//! does not pass: a confirmation that cannot confirm refuses the trade.
use crate::candles::Timeframe;
use crate::markup::Markup;
use crate::model::{Bar, Side, SymbolSpec};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Confirmation {
    /// Trade only the way the EMAs are ordered: fast above slow for a buy,
    /// below for a sell. `timeframe` may be higher than the strategy's (its
    /// bars are built from the strategy's own, on the broker's clock); empty
    /// is the strategy's timeframe.
    EmaTrend {
        fast: usize,
        slow: usize,
        #[serde(default)]
        timeframe: String,
    },
    /// RSI of the signal bar within [min, max]. With `mirror` (the default)
    /// a sell checks the mirror band [100 - max, 100 - min].
    Rsi {
        #[serde(default = "fourteen")]
        period: usize,
        min: f64,
        max: f64,
        #[serde(default = "yes")]
        mirror: bool,
    },
    /// ATR in pips within [min_pips, max_pips]; max 0 = no upper limit.
    AtrBand {
        #[serde(default = "fourteen")]
        period: usize,
        #[serde(default)]
        min_pips: f64,
        #[serde(default)]
        max_pips: f64,
    },
    /// The chart's markup bias on a higher timeframe agrees with the trade.
    HtfBias { timeframe: String },
    /// The signal bar is within `max_atr` ATRs of a level of this kind.
    NearLevel { levels: LevelKind, max_atr: f64 },
    /// No previous day/week/month level within `max_atr` ATRs ahead of the
    /// entry in the trade's direction: room to run.
    AwayFromLevel { max_atr: f64 },
    /// The signal bar makes this candle pattern in the trade's direction.
    Candle { pattern: CandlePattern },
    /// The signal bar closes on the trade's side of VWAP: above it for a buy.
    VwapSide {
        #[serde(default)]
        anchor: super::flow::VwapAnchor,
    },
    /// Order flow agrees: the estimated delta of the last `bars` candles is
    /// buying for a buy and selling for a sell (see `super::flow`).
    Flow {
        #[serde(default = "super::flow::d_flow_bars")]
        bars: usize,
    },
    /// The signal bar's volume is at least `min` times the average of the
    /// `lookback` candles before it.
    Volume {
        #[serde(default = "super::flow::d_volume_lookback")]
        lookback: usize,
        #[serde(default = "super::flow::d_volume_min")]
        min: f64,
    },
    /// The signal bar sits in an unbroken order block on the trade's side:
    /// a bullish block for a buy.
    InOrderBlock {
        #[serde(default = "super::flow::d_pivot")]
        pivot: usize,
        #[serde(default = "super::flow::d_max_age")]
        max_age: u32,
    },
    /// RSI divergence: for a sell, the latest high (within the last `recent`
    /// candles) is level with or above an earlier high in the `lookback`
    /// window, while RSI there is lower: the buying is fading. A buy mirrors
    /// it on the lows.
    RsiDivergence {
        #[serde(default = "fourteen")]
        period: usize,
        #[serde(default = "forty")]
        lookback: usize,
        #[serde(default = "ten")]
        recent: usize,
    },
    /// Conditional confirmation: when price is within `max_atr` ATRs of any
    /// selected zone (FVG, day/week/month high/low/mid, S/R, or session),
    /// `require` must pass. Outside those zones, the trade passes freely.
    WhenNear {
        #[serde(default = "default_when_zones")]
        zones: Vec<LevelKind>,
        #[serde(default = "default_when_atr")]
        max_atr: f64,
        require: Box<Confirmation>,
    },
    /// Flexible OR-group: passes when at least `min_pass` of `checks` agree
    /// (for example: Strong Close OR Engulfing OR Pin Bar, or 2 of 3 checks).
    AnyOf {
        #[serde(default = "one_pass")]
        min_pass: usize,
        checks: Vec<Confirmation>,
    },
    /// No unmitigated opposing Fair Value Gap within `max_atr` ATRs ahead of
    /// the entry in the trade's direction (current timeframe, and optionally
    /// also on a higher `timeframe`).
    AwayFromOpposingFvg {
        max_atr: f64,
        #[serde(default)]
        timeframe: String,
    },
    /// Candle-based FVG order flow agrees with the trade: recent FVGs on
    /// `timeframe` (empty = strategy timeframe) are respected in the trade's
    /// direction and/or opposing FVGs are disrespected (closed through).
    FvgOrderFlow {
        #[serde(default)]
        timeframe: String,
        #[serde(default = "thirty")]
        lookback: usize,
    },
    /// Candle Science higher-timeframe bias on `timeframe` (e.g. D1 or H4):
    /// bullish if the last closed HTF candle swept the prior low and closed
    /// back above it, or closed above the prior high; bearish mirrors; double
    /// sweeps resolve by dominant rejection wick, else neutral (refuse).
    DailyCandleBias {
        #[serde(default = "d_d1")]
        timeframe: String,
    },
}
fn forty() -> usize {
    40
}
fn thirty() -> usize {
    30
}
fn ten() -> usize {
    10
}
fn fourteen() -> usize {
    14
}
fn yes() -> bool {
    true
}
fn one_pass() -> usize {
    1
}
fn d_d1() -> String {
    "D1".into()
}
fn default_when_atr() -> f64 {
    0.75
}
fn default_when_zones() -> Vec<LevelKind> {
    vec![LevelKind::PeriodLevels, LevelKind::Fvg]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelKind {
    /// Previous day, week and month high, low and middle.
    PeriodLevels,
    /// The markup's support and resistance zones.
    SrLevels,
    /// Recent trading sessions' highs and lows.
    Session,
    /// Active Fair Value Gaps (imbalance zones).
    Fvg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandlePattern {
    /// The signal bar's body covers the previous bar's body, closing the trade's way.
    Engulfing,
    /// A long wick against the trade (at least twice the body and 60% of the range).
    PinBar,
    /// The previous bar sat inside the one before; the signal bar closes beyond it.
    InsideBarBreak,
    /// A decisive displacement candle in the trade's direction: body at least
    /// 55% of the range and closing in the outer 25% of the candle.
    StrongClose,
    /// Strict full-range engulfing: closes strictly beyond the previous
    /// opposite-colour candle's full high (for a buy) or low (for a sell),
    /// engulfing both body and wick.
    FullEngulfing,
}

/// Longest averages and windows a confirmation may ask for.
pub const MAX_PERIOD: usize = 500;

impl Confirmation {
    pub fn validate(&self, strategy_tf: Timeframe) -> Result<(), String> {
        self.validate_depth(strategy_tf, 0)
    }

    fn validate_depth(&self, strategy_tf: Timeframe, depth: usize) -> Result<(), String> {
        if depth > 2 {
            return Err("confirmations: nested rules may be at most 2 levels deep".into());
        }
        let higher = |tf: &str, what: &str| -> Result<(), String> {
            if tf.is_empty() {
                return Ok(());
            }
            let t =
                Timeframe::parse(tf).ok_or_else(|| format!("{what}: unknown timeframe {tf}"))?;
            if t.seconds() < strategy_tf.seconds() || t.seconds() % strategy_tf.seconds() != 0 {
                return Err(format!(
                    "{what}: {tf} must be the strategy's timeframe or a higher one it divides into"
                ));
            }
            Ok(())
        };
        match self {
            Confirmation::EmaTrend {
                fast,
                slow,
                timeframe,
            } => {
                if *fast == 0 || slow <= fast || *slow > MAX_PERIOD {
                    return Err(format!("ema_trend: 1 <= fast < slow <= {MAX_PERIOD}"));
                }
                higher(timeframe, "ema_trend")
            }
            Confirmation::Rsi {
                period, min, max, ..
            } => {
                if !(2..=200).contains(period)
                    || !min.is_finite()
                    || !max.is_finite()
                    || *min < 0.0
                    || *max > 100.0
                    || min >= max
                {
                    return Err("rsi: period 2 to 200 and 0 <= min < max <= 100".into());
                }
                Ok(())
            }
            Confirmation::AtrBand {
                period,
                min_pips,
                max_pips,
            } => {
                if !(1..=200).contains(period)
                    || !min_pips.is_finite()
                    || !max_pips.is_finite()
                    || *min_pips < 0.0
                    || *max_pips < 0.0
                    || (*max_pips > 0.0 && max_pips <= min_pips)
                {
                    return Err("atr_band: period 1 to 200, pips 0 or more, max_pips 0 (none) or above min_pips".into());
                }
                Ok(())
            }
            Confirmation::HtfBias { timeframe } => {
                if timeframe.is_empty() {
                    return Err("htf_bias: a timeframe is required".into());
                }
                higher(timeframe, "htf_bias")
            }
            Confirmation::NearLevel { max_atr, .. } | Confirmation::AwayFromLevel { max_atr } => {
                if !max_atr.is_finite() || *max_atr <= 0.0 || *max_atr > 20.0 {
                    return Err("max_atr must be more than 0 and at most 20".into());
                }
                Ok(())
            }
            Confirmation::Candle { .. } | Confirmation::VwapSide { .. } => Ok(()),
            Confirmation::Flow { bars } => {
                if (1..=50).contains(bars) {
                    Ok(())
                } else {
                    Err("flow: 1 to 50 candles".into())
                }
            }
            Confirmation::Volume { lookback, min } => {
                if !(5..=200).contains(lookback) || !min.is_finite() || *min < 1.0 || *min > 10.0 {
                    return Err(
                        "volume: average of 5 to 200 candles, at least 1 to 10 times it".into(),
                    );
                }
                Ok(())
            }
            Confirmation::InOrderBlock { pivot, max_age } => {
                super::flow::validate_block(*pivot, *max_age)
            }
            Confirmation::RsiDivergence {
                period,
                lookback,
                recent,
            } => {
                if !(2..=100).contains(period)
                    || !(10..=300).contains(lookback)
                    || *recent < 1
                    || recent + 3 >= *lookback
                {
                    return Err("rsi_divergence: RSI 2 to 100 candles, look back 10 to 300, recent shorter than the look back".into());
                }
                Ok(())
            }
            Confirmation::WhenNear {
                zones,
                max_atr,
                require,
            } => {
                if zones.is_empty() || zones.len() > 4 {
                    return Err("when_near: choose 1 to 4 zone types".into());
                }
                if !max_atr.is_finite() || *max_atr <= 0.0 || *max_atr > 20.0 {
                    return Err("when_near: max_atr must be more than 0 and at most 20".into());
                }
                require.validate_depth(strategy_tf, depth + 1)
            }
            Confirmation::AnyOf { min_pass, checks } => {
                if checks.len() < 2 || checks.len() > 6 {
                    return Err("any_of: choose 2 to 6 confirmations".into());
                }
                if *min_pass == 0 || *min_pass > checks.len() {
                    return Err(
                        "any_of: min_pass must be between 1 and the number of checks".into(),
                    );
                }
                for c in checks {
                    c.validate_depth(strategy_tf, depth + 1)?;
                }
                Ok(())
            }
            Confirmation::AwayFromOpposingFvg { max_atr, timeframe } => {
                if !max_atr.is_finite() || *max_atr <= 0.0 || *max_atr > 20.0 {
                    return Err(
                        "away_from_opposing_fvg: max_atr must be more than 0 and at most 20".into(),
                    );
                }
                higher(timeframe, "away_from_opposing_fvg")
            }
            Confirmation::FvgOrderFlow {
                timeframe,
                lookback,
            } => {
                if !(5..=200).contains(lookback) {
                    return Err("fvg_order_flow: lookback 5 to 200 candles".into());
                }
                higher(timeframe, "fvg_order_flow")
            }
            Confirmation::DailyCandleBias { timeframe } => {
                if timeframe.is_empty() {
                    return Err("daily_candle_bias: a timeframe is required".into());
                }
                higher(timeframe, "daily_candle_bias")
            }
        }
    }

    /// Bars of the strategy's timeframe this check needs to be measurable.
    pub fn bars_needed(&self, strategy_tf: Timeframe) -> usize {
        let factor = |tf: &str| {
            Timeframe::parse(tf)
                .map(|t| (t.seconds() / strategy_tf.seconds()).max(1) as usize)
                .unwrap_or(1)
        };
        match self {
            // EMA settles over about three times its length.
            Confirmation::EmaTrend {
                slow, timeframe, ..
            } => (slow * 3 + 2) * factor(timeframe),
            Confirmation::Rsi { period, .. } => period * 4 + 2,
            Confirmation::AtrBand { period, .. } => period + 2,
            Confirmation::HtfBias { timeframe } => 150 * factor(timeframe),
            Confirmation::VwapSide { anchor } => {
                super::flow::vwap_bars_needed(*anchor, strategy_tf.seconds())
            }
            Confirmation::Flow { bars } => bars + 1,
            Confirmation::Volume { lookback, .. } => lookback + 2,
            Confirmation::InOrderBlock { pivot, max_age } => {
                super::flow::block_bars_needed(*pivot, *max_age)
            }
            Confirmation::RsiDivergence {
                period, lookback, ..
            } => lookback + period * 4 + 2,
            Confirmation::WhenNear { require, .. } => require.bars_needed(strategy_tf).max(3),
            Confirmation::AnyOf { checks, .. } => checks
                .iter()
                .map(|c| c.bars_needed(strategy_tf))
                .max()
                .unwrap_or(3),
            Confirmation::AwayFromOpposingFvg { timeframe, .. } => 40 * factor(timeframe),
            Confirmation::FvgOrderFlow {
                timeframe,
                lookback,
            } => (lookback + 20) * factor(timeframe),
            Confirmation::DailyCandleBias { timeframe } => 4 * factor(timeframe),
            _ => 3,
        }
        .min(5_000)
    }
}

/// What a confirmation is checked against.
pub struct Inputs<'a> {
    /// Closed bars of the strategy's timeframe; the last is the signal bar.
    pub bars: &'a [Bar],
    pub markup: &'a Markup,
    pub spec: &'a SymbolSpec,
    pub timeframe: Timeframe,
    /// Broker clock, seconds ahead of UTC: higher timeframes are cut on it.
    pub server_offset: i64,
    /// Markup on other bars (a higher timeframe), with the same settings.
    pub markup_at: &'a dyn Fn(&[Bar]) -> Markup,
}

/// Closed bars of `to`, built from `bars` on the broker's clock. A last
/// bucket that the given bars do not finish is dropped.
pub fn resample(bars: &[Bar], from: Timeframe, to: Timeframe, server_offset: i64) -> Vec<Bar> {
    if to.seconds() <= from.seconds() {
        return bars.to_vec();
    }
    let size = to.seconds();
    let mut out: Vec<Bar> = Vec::new();
    for b in bars {
        let open = (b.time + server_offset).div_euclid(size) * size - server_offset;
        match out.last_mut() {
            Some(x) if x.time == open => {
                x.high = x.high.max(b.high);
                x.low = x.low.min(b.low);
                x.close = b.close;
                x.volume += b.volume;
            }
            _ => out.push(Bar { time: open, ..*b }),
        }
    }
    if let (Some(last), Some(x)) = (bars.last(), out.last()) {
        if last.time + from.seconds() < x.time + size {
            out.pop();
        }
    }
    out
}

pub fn ema(closes: &[f64], period: usize) -> Option<f64> {
    if period == 0 || closes.len() < period {
        return None;
    }
    let k = 2.0 / (period as f64 + 1.0);
    let mut e = closes[..period].iter().sum::<f64>() / period as f64;
    for c in &closes[period..] {
        e = c * k + e * (1.0 - k);
    }
    e.is_finite().then_some(e)
}

/// Wilder's RSI of the last close.
pub fn rsi(closes: &[f64], period: usize) -> Option<f64> {
    if period == 0 || closes.len() <= period {
        return None;
    }
    let (mut up, mut down) = (0.0, 0.0);
    for w in closes[..=period].windows(2) {
        let d = w[1] - w[0];
        if d > 0.0 { up += d } else { down -= d }
    }
    up /= period as f64;
    down /= period as f64;
    for w in closes[period..].windows(2) {
        let d = w[1] - w[0];
        up = (up * (period as f64 - 1.0) + d.max(0.0)) / period as f64;
        down = (down * (period as f64 - 1.0) + (-d).max(0.0)) / period as f64;
    }
    if down == 0.0 {
        return Some(if up == 0.0 { 50.0 } else { 100.0 });
    }
    Some(100.0 - 100.0 / (1.0 + up / down))
}

/// RSI at every candle where it can be measured, the same values as [rsi] gives on each prefix.
pub fn rsi_series(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; closes.len()];
    if period == 0 || closes.len() <= period {
        return out;
    }
    let (mut up, mut down) = (0.0, 0.0);
    for w in closes[..=period].windows(2) {
        let d = w[1] - w[0];
        if d > 0.0 { up += d } else { down -= d }
    }
    up /= period as f64;
    down /= period as f64;
    let value = |u: f64, d: f64| {
        if d == 0.0 {
            if u == 0.0 { 50.0 } else { 100.0 }
        } else {
            100.0 - 100.0 / (1.0 + u / d)
        }
    };
    out[period] = Some(value(up, down));
    for i in period + 1..closes.len() {
        let d = closes[i] - closes[i - 1];
        up = (up * (period as f64 - 1.0) + d.max(0.0)) / period as f64;
        down = (down * (period as f64 - 1.0) + (-d).max(0.0)) / period as f64;
        out[i] = Some(value(up, down));
    }
    out
}

/// True when RSI diverges from price the trade's way on the last candles (see `Confirmation::RsiDivergence`).
pub fn divergence(
    bars: &[Bar],
    side: Side,
    period: usize,
    lookback: usize,
    recent: usize,
    tolerance: f64,
) -> bool {
    let n = bars.len();
    if n < lookback + period + 2 || recent + 3 >= lookback {
        return false;
    }
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let rsi = rsi_series(&closes, period);
    let sell = side == Side::Sell;
    let extreme = |i: usize| if sell { bars[i].high } else { bars[i].low };
    let better = |a: f64, b: f64| if sell { a > b } else { a < b };
    let pick = |from: usize, to: usize| {
        (from..to).fold(None::<usize>, |best, i| match best {
            Some(b) if !better(extreme(i), extreme(b)) => Some(b),
            _ => Some(i),
        })
    };
    let (Some(now), Some(then)) = (pick(n - recent, n), pick(n - lookback, n - recent - 3)) else {
        return false;
    };
    let (Some(r_now), Some(r_then)) = (rsi[now], rsi[then]) else {
        return false;
    };
    // Price level with or beyond the earlier extreme; RSI clearly short of it, from a strong reading.
    let level = if sell {
        extreme(now) >= extreme(then) - tolerance
    } else {
        extreme(now) <= extreme(then) + tolerance
    };
    let fading = if sell {
        r_now < r_then - 3.0 && r_then >= 55.0
    } else {
        r_now > r_then + 3.0 && r_then <= 45.0
    };
    level && fading
}

fn bars_on(inp: &Inputs, tf: &str) -> Option<Vec<Bar>> {
    if tf.is_empty() {
        return Some(inp.bars.to_vec());
    }
    let to = Timeframe::parse(tf)?;
    Some(resample(inp.bars, inp.timeframe, to, inp.server_offset))
}

/// Distance from a price to the bar's range (0 inside it).
fn to_bar(b: &Bar, p: f64) -> f64 {
    if p < b.low {
        b.low - p
    } else if p > b.high {
        p - b.high
    } else {
        0.0
    }
}

fn previous_period_prices(m: &Markup) -> Vec<f64> {
    crate::markup::periods::previous_only(&m.periods)
        .flat_map(|l| [l.high, l.low, l.mid])
        .collect()
}

fn near_zone(kind: LevelKind, last: &Bar, m: &Markup, reach: f64) -> bool {
    match kind {
        LevelKind::PeriodLevels => previous_period_prices(m)
            .iter()
            .any(|p| to_bar(last, *p) <= reach),
        LevelKind::SrLevels => m.levels.iter().any(|l| {
            let gap = if l.hi < last.low {
                last.low - l.hi
            } else if l.lo > last.high {
                l.lo - last.high
            } else {
                0.0
            };
            gap <= reach
        }),
        LevelKind::Session => m
            .sessions
            .iter()
            .filter(|s| !s.open)
            .any(|s| to_bar(last, s.high) <= reach || to_bar(last, s.low) <= reach),
        LevelKind::Fvg => m.gaps.iter().any(|g| {
            let gap = if g.hi < last.low {
                last.low - g.hi
            } else if g.lo > last.high {
                g.lo - last.high
            } else {
                0.0
            };
            gap <= reach
        }),
    }
}

/// True when the check passes for a trade of `side` on the last bar.
/// [`passes`], with the order-flow check reading live exchange delta when
/// `live` is given: the window is the check's candles, open of the first to
/// close of the last. Without live cover the check fails.
pub fn passes_live(
    c: &Confirmation,
    side: Side,
    inp: &Inputs,
    live: Option<super::live_flow::LiveDelta>,
) -> bool {
    match (c, live) {
        (Confirmation::Flow { bars }, Some(delta)) => {
            let Some(last) = inp.bars.last() else {
                return false;
            };
            let tf = inp.timeframe.seconds();
            let from = last.time - (*bars as i64 - 1) * tf;
            match delta(from, last.time + tf) {
                Some(d) => {
                    if side == Side::Buy {
                        d > 0.0
                    } else {
                        d < 0.0
                    }
                }
                None => false,
            }
        }
        (
            Confirmation::WhenNear {
                zones,
                max_atr,
                require,
            },
            _,
        ) => {
            let Some(last) = inp.bars.last() else {
                return false;
            };
            let atr = inp.markup.atr;
            if !(atr > 0.0) {
                return false;
            }
            let reach = max_atr * atr;
            let in_zone = zones.iter().any(|&z| near_zone(z, last, inp.markup, reach));
            if in_zone {
                passes_live(require, side, inp, live)
            } else {
                true
            }
        }
        (Confirmation::AnyOf { min_pass, checks }, _) => {
            checks
                .iter()
                .filter(|sub| passes_live(sub, side, inp, live))
                .count()
                >= *min_pass
        }
        _ => passes(c, side, inp),
    }
}

pub fn passes(c: &Confirmation, side: Side, inp: &Inputs) -> bool {
    let Some(last) = inp.bars.last() else {
        return false;
    };
    let buy = side == Side::Buy;
    let atr = inp.markup.atr;
    match c {
        Confirmation::EmaTrend {
            fast,
            slow,
            timeframe,
        } => {
            let Some(bars) = bars_on(inp, timeframe) else {
                return false;
            };
            let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
            if closes.len() < slow * 2 {
                return false;
            }
            match (ema(&closes, *fast), ema(&closes, *slow)) {
                (Some(f), Some(s)) => {
                    if buy {
                        f > s
                    } else {
                        f < s
                    }
                }
                _ => false,
            }
        }
        Confirmation::Rsi {
            period,
            min,
            max,
            mirror,
        } => {
            let closes: Vec<f64> = inp.bars.iter().map(|b| b.close).collect();
            let Some(v) = rsi(&closes, *period) else {
                return false;
            };
            let (lo, hi) = if !buy && *mirror {
                (100.0 - max, 100.0 - min)
            } else {
                (*min, *max)
            };
            v >= lo && v <= hi
        }
        Confirmation::AtrBand {
            period,
            min_pips,
            max_pips,
        } => {
            let Some(a) = crate::research::setups::atr(inp.bars, *period) else {
                return false;
            };
            let pips = a / inp.spec.pip_size();
            pips >= *min_pips && (*max_pips <= 0.0 || pips <= *max_pips)
        }
        Confirmation::HtfBias { timeframe } => {
            let Some(bars) = bars_on(inp, timeframe) else {
                return false;
            };
            if bars.len() < 30 {
                return false;
            }
            let m = (inp.markup_at)(&bars);
            m.bias.direction == if buy { "bullish" } else { "bearish" }
        }
        Confirmation::NearLevel { levels, max_atr } => {
            if !(atr > 0.0) {
                return false;
            }
            near_zone(*levels, last, inp.markup, max_atr * atr)
        }
        Confirmation::WhenNear {
            zones,
            max_atr,
            require,
        } => {
            if !(atr > 0.0) {
                return false;
            }
            let reach = max_atr * atr;
            let in_zone = zones.iter().any(|&z| near_zone(z, last, inp.markup, reach));
            if in_zone {
                passes(require, side, inp)
            } else {
                true
            }
        }
        Confirmation::AnyOf { min_pass, checks } => {
            checks.iter().filter(|sub| passes(sub, side, inp)).count() >= *min_pass
        }
        Confirmation::AwayFromLevel { max_atr } => {
            if !(atr > 0.0) {
                return false;
            }
            let room = max_atr * atr;
            let sign = side.sign();
            !previous_period_prices(inp.markup).iter().any(|p| {
                let ahead = (p - last.close) * sign;
                ahead > 0.0 && ahead <= room
            })
        }
        Confirmation::AwayFromOpposingFvg { max_atr, timeframe } => {
            if !(atr > 0.0) {
                return false;
            }
            let room = max_atr * atr;
            let sign = side.sign();
            let blocked_by = |gaps: &[crate::markup::gaps::FairValueGap]| {
                gaps.iter().any(|g| {
                    // Only unmitigated opposing FVGs act as roadblocks.
                    if g.inverted || g.bullish == buy || g.fill_fraction >= 1.0 {
                        return false;
                    }
                    let near_edge = if buy { g.lo } else { g.hi };
                    let ahead = (near_edge - last.close) * sign;
                    ahead > 0.0 && ahead <= room
                })
            };
            if blocked_by(&inp.markup.gaps) {
                return false;
            }
            if !timeframe.is_empty() {
                if let (Some(bars), Some(tf)) =
                    (bars_on(inp, timeframe), Timeframe::parse(timeframe))
                {
                    let htf_gaps =
                        crate::markup::gaps::gaps(&bars, tf.seconds(), inp.spec.point, 0);
                    if blocked_by(&htf_gaps) {
                        return false;
                    }
                }
            }
            true
        }
        Confirmation::FvgOrderFlow {
            timeframe,
            lookback,
        } => {
            let (bars, tf_sec) = if timeframe.is_empty() {
                (inp.bars.to_vec(), inp.timeframe.seconds())
            } else {
                let (Some(b), Some(tf)) = (bars_on(inp, timeframe), Timeframe::parse(timeframe))
                else {
                    return false;
                };
                (b, tf.seconds())
            };
            let score =
                crate::markup::gaps::fvg_order_flow(&bars, tf_sec, inp.spec.point, *lookback);
            if buy { score > 0 } else { score < 0 }
        }
        Confirmation::DailyCandleBias { timeframe } => {
            let Some(bars) = bars_on(inp, timeframe) else {
                return false;
            };
            if bars.len() < 2 {
                return false;
            }
            let prev = bars[bars.len() - 2];
            let curr = bars[bars.len() - 1];
            match candle_science_bias(&prev, &curr) {
                Some(b) => b == side,
                None => false,
            }
        }
        Confirmation::VwapSide { anchor } => match super::flow::vwap(
            super::flow::recent(inp.bars, *anchor),
            *anchor,
            inp.server_offset,
        )
        .last()
        .copied()
        .flatten()
        {
            Some(v) => {
                if buy {
                    last.close > v.vwap
                } else {
                    last.close < v.vwap
                }
            }
            None => false,
        },
        Confirmation::Flow { bars } => {
            if inp.bars.len() < *bars {
                return false;
            }
            let d = super::flow::delta_sum(inp.bars, *bars);
            if buy { d > 0.0 } else { d < 0.0 }
        }
        Confirmation::Volume { lookback, min } => {
            super::flow::relative_volume(inp.bars, *lookback).is_some_and(|r| r >= *min)
        }
        Confirmation::InOrderBlock { pivot, max_age } => {
            super::flow::in_order_block(inp.bars, side, *pivot, *max_age)
        }
        Confirmation::RsiDivergence {
            period,
            lookback,
            recent,
        } => divergence(inp.bars, side, *period, *lookback, *recent, 0.3 * atr),
        Confirmation::Candle { pattern } => {
            let n = inp.bars.len();
            let body = |b: &Bar| (b.close - b.open).abs();
            match pattern {
                CandlePattern::Engulfing => {
                    let Some(prev) = n.checked_sub(2).map(|i| inp.bars[i]) else {
                        return false;
                    };
                    let up = last.close > last.open;
                    up == buy
                        && body(last) > 0.0
                        && last.close.max(last.open) >= prev.close.max(prev.open)
                        && last.close.min(last.open) <= prev.close.min(prev.open)
                        && body(last) > body(&prev)
                }
                CandlePattern::PinBar => {
                    let range = last.high - last.low;
                    if !(range > 0.0) {
                        return false;
                    }
                    let wick = if buy {
                        last.close.min(last.open) - last.low
                    } else {
                        last.high - last.close.max(last.open)
                    };
                    wick >= 2.0 * body(last) && wick >= 0.6 * range
                }
                CandlePattern::InsideBarBreak => {
                    if n < 3 {
                        return false;
                    }
                    let (mother, inside) = (inp.bars[n - 3], inp.bars[n - 2]);
                    inside.high <= mother.high
                        && inside.low >= mother.low
                        && if buy {
                            last.close > inside.high
                        } else {
                            last.close < inside.low
                        }
                }
                CandlePattern::StrongClose => {
                    let range = last.high - last.low;
                    if !(range > 0.0) {
                        return false;
                    }
                    let up = last.close > last.open;
                    let outer = if buy {
                        last.close - last.low
                    } else {
                        last.high - last.close
                    };
                    up == buy && body(last) >= 0.55 * range && outer >= 0.75 * range
                }
                CandlePattern::FullEngulfing => {
                    let Some(prev) = n.checked_sub(2).map(|i| inp.bars[i]) else {
                        return false;
                    };
                    if buy {
                        prev.close < prev.open && last.close > last.open && last.close > prev.high
                    } else {
                        prev.close > prev.open && last.close < last.open && last.close < prev.low
                    }
                }
            }
        }
    }
}

/// Candle Science bias from two consecutive closed HTF candles (`prev`, `curr`):
/// - Sweep low & close back above, or close above prior high -> Buy
/// - Sweep high & close back below, or close below prior low -> Sell
/// - Double sweep (both high and low swept) -> dominant wick (1.5x), else neutral
pub fn candle_science_bias(prev: &Bar, curr: &Bar) -> Option<Side> {
    let swept_low = curr.low < prev.low;
    let swept_high = curr.high > prev.high;
    if swept_low && swept_high {
        let upper_wick = curr.high - curr.open.max(curr.close);
        let lower_wick = curr.open.min(curr.close) - curr.low;
        if lower_wick > 1.5 * upper_wick && lower_wick > 0.0 {
            return Some(Side::Buy);
        }
        if upper_wick > 1.5 * lower_wick && upper_wick > 0.0 {
            return Some(Side::Sell);
        }
        return None;
    }
    if curr.close > prev.high || (swept_low && curr.close > prev.low) {
        return Some(Side::Buy);
    }
    if curr.close < prev.low || (swept_high && curr.close < prev.high) {
        return Some(Side::Sell);
    }
    None
}

#[cfg(test)]
#[path = "confirm_tests.rs"]
mod tests;
