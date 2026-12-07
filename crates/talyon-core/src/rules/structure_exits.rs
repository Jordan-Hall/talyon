//! Stops and targets placed at market structure, then left alone.
//!
//! An ATR stop sits a fixed number of average ranges from the entry,
//! wherever the market's own structure is. These modes put the stop just
//! beyond the swing or level whose break would mean the idea was wrong, and
//! the target just short of the next level price is likely to reach.
//!
//! Two rules keep them honest:
//! - **No quiet fallback.** A structural stop tighter than `min_stop_atr` or
//!   wider than `max_stop_atr` refuses the trade; the engine never turns it
//!   back into an ATR stop. A structural target with no level refuses the
//!   trade too, unless the owner set `fallback_r`.
//! - **Trusted.** A strategy using these owns its management
//!   (`Strategy::owns_management`): no house breakeven, trailing, layering or
//!   hourly exit touches the trade unless the owner sets `exits` on it.
//!
//! Every price is read from the markup of the signal bar (its swings, S/R
//! zones, day/week/month levels, sessions and fair value gaps), so the live
//! engine and the replays decide the same way and nothing after the signal
//! bar is used.
use crate::markup::Markup;
use crate::model::Side;
use serde::{Deserialize, Serialize};

/// The kinds of level a stop or target may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelKind {
    /// Support/resistance zones from clustered swings (`markup.levels`):
    /// a stop goes beyond the zone's far edge, a target short of its near one.
    Sr,
    /// Previous day/week/month high, low and middle, and the current
    /// period's high and low.
    Period,
    /// The high and low of today's trading sessions (UTC windows).
    Session,
    /// Confirmed swing highs and lows.
    Swing,
    /// Active fair value gaps: a stop beyond the gap, a target at its near edge.
    Fvg,
}

pub fn default_stop_kinds() -> Vec<LevelKind> {
    vec![LevelKind::Sr, LevelKind::Period, LevelKind::Session]
}
pub fn default_target_kinds() -> Vec<LevelKind> {
    vec![
        LevelKind::Sr,
        LevelKind::Period,
        LevelKind::Session,
        LevelKind::Swing,
    ]
}
pub fn d_pad_atr() -> f64 {
    0.1
}
pub fn d_min_stop_atr() -> f64 {
    0.25
}
pub fn d_max_stop_atr() -> f64 {
    6.0
}
pub fn d_swing_lookback() -> u32 {
    48
}
pub fn d_break_lookback() -> u32 {
    120
}
pub fn d_min_r() -> f64 {
    1.0
}
pub fn d_buffer_atr() -> f64 {
    0.1
}
pub fn d_r() -> f64 {
    2.0
}

/// Longest lookback, in bars of the strategy's timeframe.
pub const MAX_LOOKBACK: u32 = 1_000;

/// Where the target goes. `None` on the strategy (the default, and every
/// older file) is today's behaviour: `tp_r` times the stop distance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum TargetMode {
    /// `r` times the stop distance (what `tp_r` does), named explicitly.
    RMultiple {
        #[serde(default = "d_r")]
        r: f64,
    },
    /// Just short of the first level in the trade's direction whose target
    /// is at least `min_r` times the stop distance away.
    NextLevel {
        #[serde(default = "default_target_kinds")]
        kinds: Vec<LevelKind>,
        /// The smallest reward, in R, measured to the target after the buffer.
        #[serde(default = "d_min_r")]
        min_r: f64,
        /// How far short of the level the target sits, in ATRs and pips (added).
        #[serde(default = "d_buffer_atr")]
        buffer_atr: f64,
        #[serde(default)]
        buffer_pips: f64,
        /// When no level qualifies: 0 (the default) skips the trade; more
        /// than 0 places the target at this many R instead.
        #[serde(default)]
        fallback_r: f64,
    },
}

impl TargetMode {
    pub fn validate(&self) -> Result<(), String> {
        match self {
            TargetMode::RMultiple { r } => {
                if !(r.is_finite() && *r > 0.0 && *r <= 20.0) {
                    return Err("target: r must be more than 0 and at most 20".into());
                }
            }
            TargetMode::NextLevel {
                kinds,
                min_r,
                buffer_atr,
                buffer_pips,
                fallback_r,
            } => {
                if kinds.is_empty() {
                    return Err("target: choose at least one kind of level".into());
                }
                if [*min_r, *buffer_atr, *buffer_pips, *fallback_r]
                    .iter()
                    .any(|v| !v.is_finite() || *v < 0.0)
                {
                    return Err("target: every number must be finite and 0 or more".into());
                }
                if *min_r > 20.0 || *fallback_r > 20.0 {
                    return Err("target: min_r and fallback_r are at most 20".into());
                }
                if *buffer_atr > 5.0 {
                    return Err("target: buffer_atr is at most 5".into());
                }
            }
        }
        Ok(())
    }
}

/// Why a structural stop or target could not be placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// No swing, level or structure break of the asked kind on the right side.
    NoStructure,
    /// The structural stop is tighter than `min_stop_atr` or wider than `max_stop_atr`.
    OutsideBand,
    /// No level far enough in the trade's direction, and no fallback.
    NoTarget,
}

/// What the structural modes read.
pub struct Ctx<'a> {
    pub markup: &'a Markup,
    pub side: Side,
    /// Where the order fills (ask for a buy, bid for a sell).
    pub entry: f64,
    pub atr: f64,
    pub pip: f64,
    /// Open time of the signal bar and the timeframe's length, for lookbacks.
    pub bar_time: i64,
    pub tf_seconds: i64,
}

impl Ctx<'_> {
    fn sign(&self) -> f64 {
        self.side.sign()
    }
    /// True when `price` is on the stop's side of the entry.
    fn below(&self, price: f64) -> bool {
        (self.entry - price) * self.sign() > 0.0
    }
    fn since(&self, lookback: u32) -> i64 {
        self.bar_time - lookback as i64 * self.tf_seconds.max(1)
    }
}

/// Prices of the asked kinds. For a buy each zone gives its lower edge and
/// for a sell its upper one: the far edge of a zone the stop sits beyond is
/// the near edge of a zone a target stops short of, so one list serves both.
fn prices(c: &Ctx, kinds: &[LevelKind]) -> Vec<f64> {
    let buy = c.side == Side::Buy;
    let m = c.markup;
    let mut out = Vec::new();
    for k in kinds {
        match k {
            LevelKind::Sr => out.extend(m.levels.iter().map(|l| if buy { l.lo } else { l.hi })),
            // Previous day, week and month only: the period still running is
            // never a level (an older engine's JSON may still carry it).
            LevelKind::Period => {
                for p in crate::markup::periods::previous_only(&m.periods) {
                    out.push(p.high);
                    out.push(p.low);
                    out.push(p.mid);
                }
            }
            LevelKind::Session => {
                for s in &m.sessions {
                    out.push(s.high);
                    out.push(s.low);
                }
            }
            LevelKind::Swing => out.extend(m.swings.iter().map(|s| s.price)),
            LevelKind::Fvg => out.extend(m.gaps.iter().map(|g| if buy { g.lo } else { g.hi })),
        }
    }
    out.retain(|p| p.is_finite() && *p > 0.0);
    out
}

/// Levels on the stop's side of the entry.
fn protective(c: &Ctx, kinds: &[LevelKind]) -> Vec<f64> {
    prices(c, kinds)
        .into_iter()
        .filter(|p| c.below(*p))
        .collect()
}

/// Levels in the trade's direction.
fn ahead(c: &Ctx, kinds: &[LevelKind]) -> Vec<f64> {
    prices(c, kinds)
        .into_iter()
        .filter(|p| (p - c.entry) * c.sign() > 0.0)
        .collect()
}

fn pad(c: &Ctx, pad_atr: f64, pad_pips: f64) -> f64 {
    pad_atr * c.atr + pad_pips * c.pip
}

/// The stop distance must sit inside the band, measured in ATRs.
fn banded(c: &Ctx, stop: f64, min_atr: f64, max_atr: f64) -> Result<f64, Refusal> {
    let d = (c.entry - stop) * c.sign();
    if !(d > 0.0) || !stop.is_finite() {
        return Err(Refusal::NoStructure);
    }
    if d + 1e-12 < min_atr * c.atr || d > max_atr * c.atr + 1e-12 {
        return Err(Refusal::OutsideBand);
    }
    Ok(stop)
}

/// Beyond the most recent confirmed opposing swing (a swing low for a buy,
/// a swing high for a sell) on the stop's side of the entry, within the
/// last `lookback` bars.
pub fn swing_stop(
    c: &Ctx,
    pad_atr: f64,
    pad_pips: f64,
    lookback: u32,
    min_atr: f64,
    max_atr: f64,
) -> Result<f64, Refusal> {
    let want_high = c.side == Side::Sell;
    let since = c.since(lookback);
    let s = c
        .markup
        .swings
        .iter()
        .filter(|s| s.high == want_high && s.time >= since && c.below(s.price))
        .max_by_key(|s| (s.index, s.time))
        .ok_or(Refusal::NoStructure)?;
    banded(
        c,
        s.price - c.sign() * pad(c, pad_atr, pad_pips),
        min_atr,
        max_atr,
    )
}

/// Beyond the nearest protective level of the asked kinds. A level so close
/// that its stop would sit inside `min_stop_atr` is noise, not protection,
/// so the nearest one at least that far is used; one past `max_stop_atr`
/// refuses the trade.
pub fn level_stop(
    c: &Ctx,
    kinds: &[LevelKind],
    pad_atr: f64,
    pad_pips: f64,
    min_atr: f64,
    max_atr: f64,
) -> Result<f64, Refusal> {
    let p = pad(c, pad_atr, pad_pips);
    let floor = min_atr * c.atr;
    let stops: Vec<f64> = protective(c, kinds)
        .into_iter()
        .map(|l| l - c.sign() * p)
        .collect();
    if stops.is_empty() {
        return Err(Refusal::NoStructure);
    }
    let nearest = stops
        .iter()
        .copied()
        .filter(|s| (c.entry - s) * c.sign() + 1e-12 >= floor)
        .min_by(|a, b| ((c.entry - a) * c.sign()).total_cmp(&((c.entry - b) * c.sign())))
        .ok_or(Refusal::OutsideBand)?;
    banded(c, nearest, min_atr, max_atr)
}

/// Beyond the swing whose break would flip structure: for a buy, the last
/// swing low before the most recent bullish break (BOS, CHoCH or MSS)
/// within `lookback` bars, the low the breaking move started from. A sell
/// mirrors it. No break in the trade's direction refuses the trade.
pub fn structure_break_stop(
    c: &Ctx,
    pad_atr: f64,
    pad_pips: f64,
    lookback: u32,
    min_atr: f64,
    max_atr: f64,
) -> Result<f64, Refusal> {
    let bullish = c.side == Side::Buy;
    let since = c.since(lookback);
    let e = c
        .markup
        .structure
        .iter()
        .rev()
        .find(|e| e.bullish == bullish && e.time >= since)
        .ok_or(Refusal::NoStructure)?;
    let s = c
        .markup
        .swings
        .iter()
        .filter(|s| s.high != bullish && s.index < e.index)
        .max_by_key(|s| s.index)
        .ok_or(Refusal::NoStructure)?;
    if !c.below(s.price) {
        return Err(Refusal::NoStructure);
    }
    banded(
        c,
        s.price - c.sign() * pad(c, pad_atr, pad_pips),
        min_atr,
        max_atr,
    )
}

/// The target `buffer` short of the first level ahead whose target is at
/// least `min_r`·risk from the entry, else `fallback_r`·risk, else refused.
pub fn next_level_target(
    c: &Ctx,
    risk: f64,
    kinds: &[LevelKind],
    min_r: f64,
    buffer_atr: f64,
    buffer_pips: f64,
    fallback_r: f64,
) -> Result<f64, Refusal> {
    if !(risk > 0.0) {
        return Err(Refusal::NoTarget);
    }
    let b = buffer_atr * c.atr.max(0.0) + buffer_pips * c.pip;
    let want = min_r * risk;
    let best = ahead(c, kinds)
        .into_iter()
        .map(|l| l - c.sign() * b)
        .filter(|t| (t - c.entry) * c.sign() > 0.0 && (t - c.entry) * c.sign() + 1e-12 >= want)
        .min_by(|a, b| ((a - c.entry) * c.sign()).total_cmp(&((b - c.entry) * c.sign())));
    match best {
        Some(t) => Ok(t),
        None if fallback_r > 0.0 => Ok(c.entry + c.sign() * fallback_r * risk),
        None => Err(Refusal::NoTarget),
    }
}

#[cfg(test)]
#[path = "structure_exits_tests.rs"]
mod tests;
