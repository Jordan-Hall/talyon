//! A strategy's own exit plan, measured in R (the trade's initial risk:
//! entry to the stop it was placed with), instead of the house breakeven and
//! trailing, which use fixed pips whatever the stop.
//!
//! The 11 Nov loss review found the house rules moved ATR-sized stops to
//! breakeven after about 0.37R and trailed winners out near 0.75R. A plan in
//! R scales with the stop. Everything is off until the owner sets it, and a
//! strategy without a plan behaves exactly as before.
//!
//! The same functions run live (engine, per tick) and in the replays
//! (`strategy::backtest`, `research::portfolio`), so a walk-forward measures
//! what live does.
use crate::markup::periods::{PeriodLevel, first_between};
use crate::model::{Side, SymbolSpec};
use serde::{Deserialize, Serialize};

/// The trail moves only when it gains at least this many ATRs, so a
/// trailing stop does not send a modify on every tick.
pub const TRAIL_STEP_ATR: f64 = 0.1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StrategyExits {
    /// Move the stop to entry + `lock_r`·R once price is this many R in
    /// profit. 0 = off.
    pub breakeven_r: f64,
    /// Where breakeven puts the stop, in R beyond the entry.
    pub lock_r: f64,
    /// Start trailing once price is this many R in profit. 0 = off.
    pub trail_after_r: f64,
    /// Trail distance in ATRs of the strategy's timeframe, measured when the
    /// trade was planned.
    pub trail_atr: f64,
    /// Cap the target at the first previous day/week/month high, low or
    /// middle between entry and target that is at least `level_min_r`·R from
    /// the entry, `level_buffer_atr`·ATR short of it.
    pub target_at_level: bool,
    pub level_min_r: f64,
    pub level_buffer_atr: f64,
    /// "Add with the trade": add to a winning trade each `step_r` R beyond
    /// the last fill, keeping the whole basket's worst case within the first
    /// trade's risk. `None` (the default) adds nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pyramid: Option<super::layering::WithTrade>,
    /// "Take partials": close part of the trade at set profits in R, nearest
    /// first, each once. Empty (the default) takes none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub partials: Vec<Partial>,
    /// "Trail behind the candles": keep the stop at the lowest low (highest
    /// high for a sell) of the last this many closed candles of the
    /// strategy's timeframe, only ever tighter. The Turtle exit. 0 = off.
    #[serde(skip_serializing_if = "is_zero")]
    pub trail_bars: u32,
    /// "Close past the average": close the trade when a candle closes past
    /// the average of the last this many closes in the trade's favour (above
    /// it for a buy). The Connors exit. 0 = off.
    #[serde(skip_serializing_if = "is_zero")]
    pub close_past_average: u32,
    /// "Close after a number of candles": close the trade at the close of
    /// the this-many-th candle after the fill (a time exit). 0 = off.
    #[serde(skip_serializing_if = "is_zero")]
    pub exit_after_bars: u32,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}
/// Most candles "trail behind the candles", "close past the average" and
/// "close after a number of candles" read.
pub const MAX_EXIT_BARS: u32 = 250;

/// One "take partials" step: close `close_pct` % of the lots the trade
/// opened with once price is `at_r` R in profit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Partial {
    pub at_r: f64,
    pub close_pct: f64,
}

/// Most "take partials" steps a plan may have.
pub const MAX_PARTIALS: usize = 4;

/// What a plan's next partial step does now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PartialStep {
    /// Close `lots` (all that is left when `all`) for step `step`.
    Close { step: usize, lots: f64, all: bool },
    /// Step `step` is reached but its share is under the broker's smallest
    /// lot, or would leave less than that running: it is passed over quietly.
    Skip(usize),
}

/// The next partial step of `plan` once `taken` steps are done, if price
/// (the side's exit price) has reached it. `base_volume` is the lots the
/// trade opened with and `volume` what is open now. Live and both replays
/// call this, so a backtest takes the same shares at the same prices.
#[allow(clippy::too_many_arguments)]
pub fn partial_due(
    plan: &StrategyExits,
    taken: usize,
    spec: &SymbolSpec,
    side: Side,
    entry: f64,
    risk: f64,
    base_volume: f64,
    volume: f64,
    price: f64,
) -> Option<PartialStep> {
    let step = plan.partials.get(taken)?;
    if !(risk > 0.0) || !price.is_finite() || !entry.is_finite() || !(volume > 0.0) {
        return None;
    }
    if (price - entry) * side.sign() < step.at_r * risk - 1e-12 {
        return None;
    }
    // The step that brings the total to 100% closes whatever is left.
    let total: f64 = plan.partials[..=taken].iter().map(|p| p.close_pct).sum();
    if total >= 100.0 - 1e-9 {
        return Some(PartialStep::Close {
            step: taken,
            lots: volume,
            all: true,
        });
    }
    let raw = base_volume.max(0.0) * step.close_pct / 100.0;
    let room = volume - spec.volume_min;
    if raw < spec.volume_min - 1e-12 || room < spec.volume_min - 1e-12 {
        return Some(PartialStep::Skip(taken));
    }
    // round_volume floors to the step (and never goes under the minimum).
    let lots = spec.round_volume(raw.min(room));
    Some(PartialStep::Close {
        step: taken,
        lots,
        all: false,
    })
}

impl Default for StrategyExits {
    fn default() -> Self {
        Self {
            breakeven_r: 0.0,
            lock_r: 0.05,
            trail_after_r: 0.0,
            trail_atr: 1.0,
            target_at_level: false,
            level_min_r: 0.5,
            level_buffer_atr: 0.1,
            pyramid: None,
            partials: Vec::new(),
            trail_bars: 0,
            close_past_average: 0,
            exit_after_bars: 0,
        }
    }
}

impl StrategyExits {
    pub fn validate(&self) -> Result<(), String> {
        let all = [
            self.breakeven_r,
            self.lock_r,
            self.trail_after_r,
            self.trail_atr,
            self.level_min_r,
            self.level_buffer_atr,
        ];
        if all.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err("exits: every number must be finite and 0 or more".into());
        }
        if self.breakeven_r > 20.0 || self.trail_after_r > 20.0 || self.level_min_r > 20.0 {
            return Err("exits: breakeven_r, trail_after_r and level_min_r are at most 20".into());
        }
        if self.breakeven_r > 0.0 && self.lock_r >= self.breakeven_r {
            return Err(
                "exits: lock_r must be below breakeven_r, or the stop would sit above the price"
                    .into(),
            );
        }
        if self.trail_after_r > 0.0 && !(self.trail_atr > 0.0 && self.trail_atr <= 20.0) {
            return Err(
                "exits: trail_atr must be more than 0 and at most 20 when trailing is on".into(),
            );
        }
        if self.level_buffer_atr > 5.0 {
            return Err("exits: level_buffer_atr is at most 5".into());
        }
        if self.trail_bars > MAX_EXIT_BARS || self.trail_bars == 1 {
            return Err(format!("exits: trail behind 2 to {MAX_EXIT_BARS} candles"));
        }
        if self.close_past_average > MAX_EXIT_BARS || self.close_past_average == 1 {
            return Err(format!(
                "exits: the average to close past is 2 to {MAX_EXIT_BARS} candles"
            ));
        }
        if self.exit_after_bars > MAX_EXIT_BARS {
            return Err(format!("exits: close after 1 to {MAX_EXIT_BARS} candles"));
        }
        if let Some(p) = &self.pyramid {
            p.validate()?;
        }
        if self.partials.len() > MAX_PARTIALS {
            return Err(format!("partials: at most {MAX_PARTIALS} steps"));
        }
        let mut last = 0.0;
        for p in &self.partials {
            if !p.at_r.is_finite() || p.at_r <= 0.0 || p.at_r > 20.0 {
                return Err("partials: each step's R is more than 0 and at most 20".into());
            }
            if p.at_r <= last {
                return Err("partials: each step is further in profit than the one before".into());
            }
            if !p.close_pct.is_finite() || p.close_pct <= 0.0 || p.close_pct > 100.0 {
                return Err("partials: close more than 0% and at most 100% at each step".into());
            }
            last = p.at_r;
        }
        if self.partials.iter().map(|p| p.close_pct).sum::<f64>() > 100.0 + 1e-9 {
            return Err("partials: the steps close at most 100% of the trade in all".into());
        }
        Ok(())
    }

    /// The target capped at the first previous period level between `entry`
    /// and `tp`, at least `level_min_r`·`risk` from the entry, less the
    /// buffer. `None` leaves the target as it is (off, no target, no level,
    /// or the buffer would put it on the wrong side of the entry).
    pub fn level_target(
        &self,
        periods: &[PeriodLevel],
        side: Side,
        entry: f64,
        tp: f64,
        risk: f64,
        atr: f64,
    ) -> Option<(String, f64)> {
        if !self.target_at_level || !(tp > 0.0) || !(risk > 0.0) || !entry.is_finite() {
            return None;
        }
        // first_between takes previous periods only: the running day, week
        // or month is never a level.
        let (label, level) = first_between(periods, entry, tp, self.level_min_r * risk)?;
        let capped = level - side.sign() * self.level_buffer_atr * atr.max(0.0);
        let gain = (capped - entry) * side.sign();
        (gain > 0.0 && gain < (tp - entry) * side.sign()).then_some((label, capped))
    }

    /// Markup-aware version of [`Self::level_target`]: inspects surrounding S/R zones,
    /// previous day/week/month levels, session highs/lows, and confirmed opposing swings
    /// so a strategy's TP sits realistically just short of nearby market structure instead
    /// of projecting blindly into space.
    pub fn level_target_markup(
        &self,
        markup: &crate::markup::Markup,
        side: Side,
        entry: f64,
        tp: f64,
        risk: f64,
        atr: f64,
    ) -> Option<(String, f64)> {
        if !self.target_at_level || !(tp > 0.0) || !(risk > 0.0) || !entry.is_finite() {
            return None;
        }
        let sign = side.sign();
        let buy = side == Side::Buy;
        let max_gain = (tp - entry) * sign;
        if !(max_gain > 0.0) {
            return None;
        }
        let min_gain = self.level_min_r * risk;
        let buf = self.level_buffer_atr * atr.max(0.0);
        let mut best: Option<(f64, String, f64)> = None;
        let mut consider = |label: String, level: f64| {
            if !level.is_finite() || level <= 0.0 {
                return;
            }
            let capped = level - sign * buf;
            let gain = (capped - entry) * sign;
            if gain + 1e-12 >= min_gain && gain < max_gain - 1e-12 {
                if best.as_ref().is_none_or(|(g, _, _)| gain < *g) {
                    best = Some((gain, label, capped));
                }
            }
        };
        for p in crate::markup::periods::previous_only(&markup.periods) {
            consider(p.label('H'), p.high);
            consider(p.label('L'), p.low);
            consider(p.label('M'), p.mid);
        }
        for l in &markup.levels {
            consider("S/R zone".into(), if buy { l.lo } else { l.hi });
        }
        for s in &markup.sessions {
            consider(format!("{} high", s.name), s.high);
            consider(format!("{} low", s.name), s.low);
        }
        for sw in &markup.swings {
            if sw.high == buy {
                consider(
                    if buy {
                        "swing high".into()
                    } else {
                        "swing low".into()
                    },
                    sw.price,
                );
            }
        }
        best.map(|(_, label, price)| (label, price))
    }

    /// True when the plan moves stops at all (breakeven or trail).
    pub fn manages_stop(&self) -> bool {
        self.breakeven_r > 0.0 || self.trail_after_r > 0.0 || self.trail_bars > 0
    }
    /// True when the plan does anything after the fill (stops, closes or adds).
    pub fn manages_after_fill(&self) -> bool {
        self.manages_stop()
            || self.close_past_average > 0
            || self.exit_after_bars > 0
            || self.pyramid.is_some()
            || !self.partials.is_empty()
    }
    /// True when the plan reads closed candles after the fill.
    pub fn reads_candles(&self) -> bool {
        self.trail_bars > 0 || self.close_past_average > 0 || self.exit_after_bars > 0
    }
    /// Closed candles the candle rules read.
    pub fn candles_needed(&self) -> usize {
        self.trail_bars
            .max(self.close_past_average)
            .max(self.exit_after_bars) as usize
    }
}

/// What a position's plan needs after the fill. Stored per ticket live, so
/// a restart keeps the initial risk and ATR.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExitRecord {
    pub ticket: i64,
    pub symbol: String,
    pub side: Side,
    pub entry: f64,
    /// Initial risk in price: |entry - stop| when the position was first seen.
    pub risk: f64,
    /// ATR of the strategy's timeframe used when the trade was planned.
    pub atr: f64,
    pub strategy_id: String,
    pub plan: StrategyExits,
    /// The lots the position had when first seen: partial shares are of this.
    /// 0 in a record written before partials, filled in when next seen.
    #[serde(default)]
    pub base_volume: f64,
    /// How many of the plan's partial steps are done (taken or passed over).
    #[serde(default)]
    pub partials_taken: usize,
}

impl ExitRecord {
    pub fn matches(&self, p: &crate::model::Position) -> bool {
        self.ticket == p.ticket
            && self.symbol == p.symbol
            && self.side == p.side
            && self.entry == p.price_open
    }
}

/// The stop the plan wants now, or `None` to leave it. `price` is where the
/// position would close (bid for a long, ask for a short); `current_sl` 0
/// means no stop. Only ever tightens, and never to or past the price.
#[allow(clippy::too_many_arguments)]
pub fn managed_stop(
    plan: &StrategyExits,
    spec: &SymbolSpec,
    side: Side,
    entry: f64,
    risk: f64,
    atr: f64,
    current_sl: f64,
    price: f64,
) -> Option<f64> {
    if !(risk > 0.0) || !price.is_finite() || !entry.is_finite() {
        return None;
    }
    let sign = side.sign();
    let gain = (price - entry) * sign;
    let tighter = |a: f64, b: f64| {
        if side == Side::Buy {
            a.max(b)
        } else {
            a.min(b)
        }
    };
    let better = |candidate: f64, than: f64| than <= 0.0 || (candidate - than) * sign > 0.0;
    let mut want: Option<f64> = None;
    if plan.breakeven_r > 0.0 && gain >= plan.breakeven_r * risk {
        want = Some(spec.round_price(entry + sign * plan.lock_r * risk));
    }
    if plan.trail_after_r > 0.0
        && plan.trail_atr > 0.0
        && atr > 0.0
        && gain >= plan.trail_after_r * risk
    {
        let trail = spec.round_price(price - sign * plan.trail_atr * atr);
        // The trail moves in steps; the breakeven lock never waits for one.
        let stepped = current_sl <= 0.0 || (trail - current_sl) * sign >= TRAIL_STEP_ATR * atr;
        if stepped {
            want = Some(want.map_or(trail, |w| tighter(w, trail)));
        }
    }
    let sl = want?;
    (better(sl, current_sl) && (price - sl) * sign > 0.0).then_some(sl)
}

/// "Trail behind the candles": the stop at the lowest low (highest high for a
/// sell) of the last `plan.trail_bars` of `closed` (closed candles, oldest
/// first), or `None` to leave it. Only ever tightens, never to or past
/// `price`, and needs the full count of candles.
pub fn channel_stop(
    plan: &StrategyExits,
    spec: &SymbolSpec,
    side: Side,
    closed: &[crate::model::Bar],
    current_sl: f64,
    price: f64,
) -> Option<f64> {
    let k = plan.trail_bars as usize;
    if k == 0 || closed.len() < k || !price.is_finite() {
        return None;
    }
    let window = &closed[closed.len() - k..];
    let level = match side {
        Side::Buy => window.iter().map(|b| b.low).fold(f64::INFINITY, f64::min),
        Side::Sell => window
            .iter()
            .map(|b| b.high)
            .fold(f64::NEG_INFINITY, f64::max),
    };
    if !level.is_finite() || level <= 0.0 {
        return None;
    }
    let sl = spec.round_price(level);
    let sign = side.sign();
    let better = current_sl <= 0.0 || (sl - current_sl) * sign > 0.0;
    (better && (price - sl) * sign > 0.0).then_some(sl)
}

/// "Close past the average": true when the last of `closed` (closed candles,
/// oldest first) closed past the average of the last
/// `plan.close_past_average` closes in the trade's favour.
pub fn close_due(plan: &StrategyExits, side: Side, closed: &[crate::model::Bar]) -> bool {
    let k = plan.close_past_average as usize;
    if k == 0 || closed.len() < k {
        return false;
    }
    let window = &closed[closed.len() - k..];
    let average = window.iter().map(|b| b.close).sum::<f64>() / k as f64;
    let last = window[k - 1].close;
    average.is_finite() && (last - average) * side.sign() > 0.0
}

/// "Close after a number of candles": true once `plan.exit_after_bars`
/// candles of `closed` (closed candles of `tf_seconds`, oldest first) have
/// closed since the fill at `entered`.
pub fn time_exit_due(
    plan: &StrategyExits,
    entered: i64,
    tf_seconds: i64,
    closed: &[crate::model::Bar],
) -> bool {
    let n = plan.exit_after_bars as usize;
    if n == 0 || closed.len() < n {
        return false;
    }
    closed[closed.len() - n].time + tf_seconds.max(1) > entered
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::periods::Period;

    fn spec() -> SymbolSpec {
        SymbolSpec::xauusd()
    }
    fn be(r: f64) -> StrategyExits {
        StrategyExits {
            breakeven_r: r,
            ..Default::default()
        }
    }

    #[test]
    fn breakeven_fires_at_the_r_trigger_not_before() {
        // long 2000, stop 1990 (risk 10): 0.8R is 2008
        let p = be(0.8);
        assert_eq!(
            managed_stop(&p, &spec(), Side::Buy, 2000.0, 10.0, 5.0, 1990.0, 2007.99),
            None
        );
        assert_eq!(
            managed_stop(&p, &spec(), Side::Buy, 2000.0, 10.0, 5.0, 1990.0, 2008.0),
            Some(2000.5)
        );
        // once there it does not fire again
        assert_eq!(
            managed_stop(&p, &spec(), Side::Buy, 2000.0, 10.0, 5.0, 2000.5, 2012.0),
            None
        );
        // a short mirrors it
        assert_eq!(
            managed_stop(&p, &spec(), Side::Sell, 2000.0, 10.0, 5.0, 2010.0, 1992.0),
            Some(1999.5)
        );
        assert_eq!(
            managed_stop(&p, &spec(), Side::Sell, 2000.0, 10.0, 5.0, 2010.0, 1992.1),
            None
        );
    }

    #[test]
    fn trail_starts_only_after_trail_after_r_and_moves_in_steps() {
        let p = StrategyExits {
            trail_after_r: 1.0,
            trail_atr: 1.0,
            ..Default::default()
        };
        // risk 10, ATR 4: not before +10
        assert_eq!(
            managed_stop(&p, &spec(), Side::Buy, 2000.0, 10.0, 4.0, 1990.0, 2009.9),
            None
        );
        assert_eq!(
            managed_stop(&p, &spec(), Side::Buy, 2000.0, 10.0, 4.0, 1990.0, 2010.0),
            Some(2006.0)
        );
        // a gain under 0.1 ATR (0.4) waits
        assert_eq!(
            managed_stop(&p, &spec(), Side::Buy, 2000.0, 10.0, 4.0, 2006.0, 2010.3),
            None
        );
        assert_eq!(
            managed_stop(&p, &spec(), Side::Buy, 2000.0, 10.0, 4.0, 2006.0, 2010.5),
            Some(2006.5)
        );
        // never loosens
        assert_eq!(
            managed_stop(&p, &spec(), Side::Buy, 2000.0, 10.0, 4.0, 2006.5, 2010.0),
            None
        );
    }

    #[test]
    fn breakeven_and_trail_together_take_the_tighter() {
        let p = StrategyExits {
            breakeven_r: 1.0,
            trail_after_r: 1.0,
            trail_atr: 1.0,
            ..Default::default()
        };
        // at +1R the trail (2010-8=2002) is tighter than the lock (2000.5)
        assert_eq!(
            managed_stop(&p, &spec(), Side::Buy, 2000.0, 10.0, 8.0, 1990.0, 2010.0),
            Some(2002.0)
        );
        // with a wide ATR the lock is tighter
        assert_eq!(
            managed_stop(&p, &spec(), Side::Buy, 2000.0, 10.0, 20.0, 1990.0, 2010.0),
            Some(2000.5)
        );
    }

    #[test]
    fn nothing_happens_without_a_plan_or_a_risk() {
        let off = StrategyExits::default();
        assert!(!off.manages_stop());
        assert_eq!(
            managed_stop(&off, &spec(), Side::Buy, 2000.0, 10.0, 4.0, 1990.0, 2100.0),
            None
        );
        assert_eq!(
            managed_stop(&be(0.8), &spec(), Side::Buy, 2000.0, 0.0, 4.0, 0.0, 2100.0),
            None
        );
    }

    fn candle(t: i64, high: f64, low: f64, close: f64) -> crate::model::Bar {
        crate::model::Bar {
            time: t,
            open: close,
            high,
            low,
            close,
            volume: 0.0,
        }
    }

    #[test]
    fn trail_behind_candles_follows_the_channel_and_only_tightens() {
        let p = StrategyExits {
            trail_bars: 3,
            ..Default::default()
        };
        assert!(p.manages_stop() && p.reads_candles() && p.validate().is_ok());
        let bars = [
            candle(0, 2010.0, 1995.0, 2005.0),
            candle(1, 2012.0, 1998.0, 2010.0),
            candle(2, 2015.0, 2001.0, 2012.0),
            candle(3, 2018.0, 2004.0, 2016.0),
        ];
        // the last three lows are 1998, 2001, 2004: the stop goes to 1998
        assert_eq!(
            channel_stop(&p, &spec(), Side::Buy, &bars, 1990.0, 2016.0),
            Some(1998.0)
        );
        // never looser than where it is
        assert_eq!(
            channel_stop(&p, &spec(), Side::Buy, &bars, 1999.0, 2016.0),
            None
        );
        // never at or past the price
        assert_eq!(
            channel_stop(&p, &spec(), Side::Buy, &bars, 1990.0, 1997.0),
            None
        );
        // a sell uses the highest high: 2018
        assert_eq!(
            channel_stop(&p, &spec(), Side::Sell, &bars, 2030.0, 2010.0),
            Some(2018.0)
        );
        // too few candles: nothing
        assert_eq!(
            channel_stop(&p, &spec(), Side::Buy, &bars[..2], 1990.0, 2016.0),
            None
        );
        assert_eq!(
            channel_stop(
                &StrategyExits::default(),
                &spec(),
                Side::Buy,
                &bars,
                1990.0,
                2016.0
            ),
            None
        );
    }

    #[test]
    fn close_past_the_average_needs_a_close_in_the_trades_favour() {
        let p = StrategyExits {
            close_past_average: 3,
            ..Default::default()
        };
        assert!(!p.manages_stop() && p.manages_after_fill() && p.validate().is_ok());
        // closes 100, 101, 105: average 102, last above it: a buy closes, a sell does not
        let up = [
            candle(0, 101.0, 99.0, 100.0),
            candle(1, 102.0, 100.0, 101.0),
            candle(2, 106.0, 101.0, 105.0),
        ];
        assert!(close_due(&p, Side::Buy, &up));
        assert!(!close_due(&p, Side::Sell, &up));
        // closes 105, 101, 100: a sell closes
        let down = [
            candle(0, 106.0, 104.0, 105.0),
            candle(1, 102.0, 100.0, 101.0),
            candle(2, 101.0, 99.0, 100.0),
        ];
        assert!(close_due(&p, Side::Sell, &down) && !close_due(&p, Side::Buy, &down));
        assert!(!close_due(&p, Side::Buy, &up[..2]), "too few candles");
        assert!(!close_due(&StrategyExits::default(), Side::Buy, &up));
    }

    #[test]
    fn close_after_n_candles_counts_the_candles_closed_since_the_fill() {
        let p = StrategyExits {
            exit_after_bars: 2,
            ..Default::default()
        };
        assert!(
            !p.manages_stop()
                && p.manages_after_fill()
                && p.reads_candles()
                && p.validate().is_ok()
        );
        assert!(p.candles_needed() >= 2);
        // H1 candles at 0, 3600, 7200; filled at 3600 (the second candle's open)
        let bars = [
            candle(0, 101.0, 99.0, 100.0),
            candle(1, 102.0, 100.0, 101.0),
            candle(2, 106.0, 101.0, 105.0),
        ];
        let (t0, t1, t2) = (bars[0].time, bars[1].time, bars[2].time);
        assert!(
            !time_exit_due(&p, t1, t1 - t0, &bars[..2]),
            "one candle since the fill"
        );
        assert!(
            time_exit_due(&p, t1, t1 - t0, &bars),
            "the second candle since the fill has closed"
        );
        assert!(
            !time_exit_due(&p, t2, t1 - t0, &bars),
            "filled on the last candle"
        );
        assert!(
            !time_exit_due(&StrategyExits::default(), 0, t1 - t0, &bars),
            "off"
        );
        assert!(
            !time_exit_due(&p, t1, t1 - t0, &bars[..1]),
            "too few candles"
        );
        // Validated, and left out of older JSON.
        assert!(
            StrategyExits {
                exit_after_bars: MAX_EXIT_BARS + 1,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            StrategyExits {
                exit_after_bars: 1,
                ..Default::default()
            }
            .validate()
            .is_ok(),
            "out at the next close"
        );
        assert!(
            !serde_json::to_string(&StrategyExits::default())
                .unwrap()
                .contains("exit_after_bars")
        );
        let p: StrategyExits = serde_json::from_str(r#"{"exit_after_bars":4}"#).unwrap();
        assert_eq!(p.exit_after_bars, 4);
    }

    #[test]
    fn candle_rules_are_checked_and_left_out_of_old_json() {
        assert!(
            StrategyExits {
                trail_bars: 1,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            StrategyExits {
                trail_bars: 251,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            StrategyExits {
                close_past_average: 1,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        let json = serde_json::to_string(&StrategyExits::default()).unwrap();
        assert!(
            !json.contains("trail_bars") && !json.contains("close_past_average"),
            "{json}"
        );
        let p: StrategyExits =
            serde_json::from_str(r#"{"trail_bars":20,"close_past_average":5}"#).unwrap();
        assert_eq!((p.trail_bars, p.close_past_average), (20, 5));
    }

    fn level(period: Period, current: bool, high: f64, low: f64) -> PeriodLevel {
        PeriodLevel {
            period,
            current,
            start: 0,
            end: 0,
            high,
            low,
            mid: (high + low) / 2.0,
            high_taken: false,
            low_taken: false,
        }
    }

    #[test]
    fn level_cap_picks_the_first_previous_level_past_the_minimum() {
        let p = StrategyExits {
            target_at_level: true,
            ..Default::default()
        };
        // long 2000, risk 10, target 2020. PDH 2003 is only 0.3R away; PWH 2012 is 1.2R.
        let periods = vec![
            level(Period::Day, false, 2003.0, 1980.0),
            level(Period::Week, false, 2012.0, 1900.0),
            level(Period::Day, true, 2001.0, 1995.0),
        ];
        let (label, tp) = p
            .level_target(&periods, Side::Buy, 2000.0, 2020.0, 10.0, 2.0)
            .unwrap();
        assert_eq!(label, "PWH");
        assert!(
            (tp - 2011.8).abs() < 1e-9,
            "0.1 ATR short of the level: {tp}"
        );
        // the current day's high (2001) is never used, even with no minimum
        let any = StrategyExits {
            level_min_r: 0.0,
            ..p.clone()
        };
        assert_eq!(
            any.level_target(&periods, Side::Buy, 2000.0, 2020.0, 10.0, 0.0)
                .unwrap()
                .0,
            "PDH"
        );
        assert_eq!(
            any.level_target(
                &[level(Period::Day, true, 2001.0, 1995.0)],
                Side::Buy,
                2000.0,
                2020.0,
                10.0,
                0.0
            ),
            None
        );
        // with a 1.5R minimum nothing qualifies before 2020 (PWM 1956 is the other way)
        let strict = StrategyExits {
            level_min_r: 1.5,
            ..p.clone()
        };
        assert_eq!(
            strict.level_target(&periods, Side::Buy, 2000.0, 2020.0, 10.0, 2.0),
            None
        );
        // a short finds levels below: PDM 1991.5 (0.85R) comes before PDL 1980
        let (label, tp) = p
            .level_target(&periods, Side::Sell, 2000.0, 1975.0, 10.0, 2.0)
            .unwrap();
        assert_eq!(label, "PDM");
        assert!((tp - 1991.7).abs() < 1e-9, "{tp}");
        // off, or no target: unchanged
        assert_eq!(
            StrategyExits::default().level_target(&periods, Side::Buy, 2000.0, 2020.0, 10.0, 2.0),
            None
        );
        assert_eq!(
            p.level_target(&periods, Side::Buy, 2000.0, 0.0, 10.0, 2.0),
            None
        );
    }

    #[test]
    fn validation_refuses_nonsense() {
        assert!(StrategyExits::default().validate().is_ok());
        assert!(be(0.8).validate().is_ok());
        assert!(
            StrategyExits {
                breakeven_r: 0.04,
                ..Default::default()
            }
            .validate()
            .is_err(),
            "lock 0.05 above trigger"
        );
        assert!(
            StrategyExits {
                breakeven_r: f64::NAN,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            StrategyExits {
                trail_after_r: 1.0,
                trail_atr: 0.0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            StrategyExits {
                level_min_r: -1.0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            StrategyExits {
                breakeven_r: 25.0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn old_json_reads_with_defaults() {
        let p: StrategyExits = serde_json::from_str(r#"{"breakeven_r":0.8}"#).unwrap();
        assert_eq!(p, be(0.8));
        assert!(p.partials.is_empty(), "an older plan takes no partials");
        assert!(
            !serde_json::to_string(&p).unwrap().contains("partials"),
            "and is written as before"
        );
        let old: ExitRecord = serde_json::from_str(r#"{"ticket":1,"symbol":"XAUUSD","side":"buy","entry":2000.0,"risk":5.0,"atr":2.0,"strategy_id":"a","plan":{}}"#).unwrap();
        assert_eq!((old.base_volume, old.partials_taken), (0.0, 0));
    }

    fn parts(steps: &[(f64, f64)]) -> StrategyExits {
        StrategyExits {
            partials: steps
                .iter()
                .map(|&(at_r, close_pct)| Partial { at_r, close_pct })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn partials_round_trip_and_are_checked() {
        let p = parts(&[(1.0, 50.0), (2.0, 25.0)]);
        let json = serde_json::to_string(&p).unwrap();
        assert!(
            json.contains(
                r#""partials":[{"at_r":1.0,"close_pct":50.0},{"at_r":2.0,"close_pct":25.0}]"#
            ),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<StrategyExits>(&json).unwrap(), p);
        assert!(p.validate().is_ok() && p.manages_after_fill());
        assert!(
            parts(&[(1.0, 50.0), (2.0, 50.0)]).validate().is_ok(),
            "100% in all is allowed"
        );
        assert!(
            parts(&[(1.0, 60.0), (2.0, 50.0)]).validate().is_err(),
            "over 100%"
        );
        assert!(
            parts(&[(2.0, 20.0), (1.0, 20.0)]).validate().is_err(),
            "not ascending"
        );
        assert!(
            parts(&[(1.0, 20.0), (1.0, 20.0)]).validate().is_err(),
            "the same R twice"
        );
        assert!(parts(&[(0.0, 20.0)]).validate().is_err(), "at 0 R");
        assert!(parts(&[(1.0, 0.0)]).validate().is_err(), "closing nothing");
        assert!(
            parts(&[
                (1.0, 10.0),
                (2.0, 10.0),
                (3.0, 10.0),
                (4.0, 10.0),
                (5.0, 10.0)
            ])
            .validate()
            .is_err(),
            "five steps"
        );
        assert!(parts(&[(1.0, f64::NAN)]).validate().is_err());
    }

    #[test]
    fn a_partial_step_fires_at_its_r_with_the_rounded_share() {
        let s = spec();
        let p = parts(&[(1.0, 50.0), (2.0, 30.0), (3.0, 20.0)]);
        // Buy at 2000, risk 5: step 1 at 2005.
        assert_eq!(
            partial_due(&p, 0, &s, Side::Buy, 2000.0, 5.0, 0.10, 0.10, 2004.9),
            None
        );
        assert_eq!(
            partial_due(&p, 0, &s, Side::Buy, 2000.0, 5.0, 0.10, 0.10, 2005.0),
            Some(PartialStep::Close {
                step: 0,
                lots: 0.05,
                all: false
            })
        );
        // Step 2 is of the opening lots: 30% of 0.10 is 0.03, not 30% of what is left.
        assert_eq!(
            partial_due(&p, 1, &s, Side::Buy, 2000.0, 5.0, 0.10, 0.05, 2010.0),
            Some(PartialStep::Close {
                step: 1,
                lots: 0.03,
                all: false
            })
        );
        // The step that makes 100% closes what is left.
        assert_eq!(
            partial_due(&p, 2, &s, Side::Buy, 2000.0, 5.0, 0.10, 0.02, 2015.0),
            Some(PartialStep::Close {
                step: 2,
                lots: 0.02,
                all: true
            })
        );
        assert_eq!(
            partial_due(&p, 3, &s, Side::Buy, 2000.0, 5.0, 0.10, 0.02, 2050.0),
            None,
            "every step done"
        );
        // A sell measures profit downwards.
        assert_eq!(
            partial_due(&p, 0, &s, Side::Sell, 2000.0, 5.0, 0.10, 0.10, 1995.0),
            Some(PartialStep::Close {
                step: 0,
                lots: 0.05,
                all: false
            })
        );
        assert_eq!(
            partial_due(&p, 0, &s, Side::Sell, 2000.0, 5.0, 0.10, 0.10, 2005.0),
            None
        );
        // Under the broker's smallest lot: passed over quietly, never rounded up.
        assert_eq!(
            partial_due(&p, 0, &s, Side::Buy, 2000.0, 5.0, 0.01, 0.01, 2005.0),
            Some(PartialStep::Skip(0))
        );
        assert_eq!(
            partial_due(
                &parts(&[(1.0, 30.0)]),
                0,
                &s,
                Side::Buy,
                2000.0,
                5.0,
                0.02,
                0.02,
                2005.0
            ),
            Some(PartialStep::Skip(0))
        );
        // Never leaves less than the smallest lot running.
        assert_eq!(
            partial_due(
                &parts(&[(1.0, 90.0)]),
                0,
                &s,
                Side::Buy,
                2000.0,
                5.0,
                0.10,
                0.10,
                2005.0
            ),
            Some(PartialStep::Close {
                step: 0,
                lots: 0.09,
                all: false
            })
        );
        assert_eq!(
            partial_due(
                &parts(&[(1.0, 90.0)]),
                0,
                &s,
                Side::Buy,
                2000.0,
                5.0,
                0.10,
                0.05,
                2005.0
            ),
            Some(PartialStep::Close {
                step: 0,
                lots: 0.04,
                all: false
            })
        );
        assert_eq!(
            partial_due(&p, 0, &s, Side::Buy, 2000.0, 0.0, 0.10, 0.10, 2005.0),
            None,
            "no risk to measure"
        );
    }

    #[test]
    fn level_target_markup_caps_tp_short_of_nearby_sr_and_session_levels() {
        use crate::markup::{Level, Markup, SessionRange};
        let plan = StrategyExits {
            target_at_level: true,
            level_min_r: 1.2,
            level_buffer_atr: 0.1,
            ..Default::default()
        };
        let m = Markup {
            levels: vec![Level {
                price: 2017.0,
                lo: 2016.0,
                hi: 2018.0,
                touches: 3,
                last_index: 0,
                first_time: 0,
                last_time: 100,
                kind: String::new(),
                score: 3.0,
            }],
            sessions: vec![SessionRange {
                name: "London".into(),
                start: 0,
                end: 100,
                high: 2022.0,
                low: 1992.0,
                high_time: 0,
                low_time: 0,
                open: false,
                high_taken: false,
                low_taken: false,
            }],
            ..Default::default()
        };
        // Buy at 2000, risk 10, raw 4R TP = 2040, ATR = 10 -> S/R lo 2016 - 1.0 buffer = 2015 (1.5R >= 1.2R).
        let (lbl, capped) = plan
            .level_target_markup(&m, Side::Buy, 2000.0, 2040.0, 10.0, 10.0)
            .unwrap();
        assert_eq!(lbl, "S/R zone");
        assert!((capped - 2015.0).abs() < 1e-6, "got {capped}");
    }
}
