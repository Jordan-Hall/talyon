//! Trailing stop: once a position is `activate_after` in profit, keep the stop
//! `distance_pips` behind price, moving it only when the improvement is at
//! least `step_pips`. It only ever tightens.

use super::{RuleContext, cash_in_profit, exit_price, pips_in_profit, stop_allowed};
use crate::model::{BrokerCommand, Position, Side, SymbolSpec, Tick};
use crate::settings::Trigger;
use serde::{Deserialize, Serialize};

/// When a per-trade trail starts: pips in profit, or multiples of the
/// trade's initial risk.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "unit", content = "value", rename_all = "snake_case")]
pub enum TrailStart {
    Pips(f64),
    R(f64),
}
impl Default for TrailStart {
    fn default() -> Self {
        TrailStart::Pips(30.0)
    }
}

/// Trailing algorithm mode for per-trade live trailing (maps 1:1 to `talyon_positions::TrailMode`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TradeTrailMode {
    FixedPips,
    AtrMultiple {
        period: usize,
        multiplier: f64,
    },
    CandleHighLow {
        lookback_bars: usize,
        buffer_pips: f64,
    },
    StructureSwing {
        pivot_len: usize,
        buffer_pips: f64,
    },
    StepRatchet {
        step_r: f64,
        lock_r: f64,
    },
}

impl Default for TradeTrailMode {
    fn default() -> Self {
        Self::FixedPips
    }
}

/// One position's own trailing stop, set from its manage panel. It replaces
/// the general and the channel trailing for that position only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TradeTrailing {
    /// Off: this position is never trailed.
    pub enabled: bool,
    pub start: TrailStart,
    pub distance_pips: f64,
    /// Minimum improvement before the stop moves again.
    pub step_pips: f64,
    /// Optional 5-mode trailing engine (`FixedPips` by default for full backwards compatibility).
    #[serde(default)]
    pub mode: TradeTrailMode,
}
impl Default for TradeTrailing {
    fn default() -> Self {
        Self {
            enabled: true,
            start: TrailStart::default(),
            distance_pips: 20.0,
            step_pips: 5.0,
            mode: TradeTrailMode::FixedPips,
        }
    }
}
impl TradeTrailing {
    pub fn validate(&self) -> Result<(), String> {
        let start = match self.start {
            TrailStart::Pips(v) | TrailStart::R(v) => v,
        };
        if !start.is_finite()
            || start < 0.0
            || !self.step_pips.is_finite()
            || self.step_pips < 0.0
            || !self.distance_pips.is_finite()
            || (self.enabled && self.distance_pips <= 0.0)
        {
            return Err("trailing: start and step must be >= 0 and distance > 0".into());
        }
        match self.mode {
            TradeTrailMode::FixedPips => {}
            TradeTrailMode::AtrMultiple { period, multiplier } => {
                if period < 2 || period > 200 || !multiplier.is_finite() || multiplier <= 0.0 {
                    return Err("trailing: ATR period must be 2..=200 and multiplier > 0".into());
                }
            }
            TradeTrailMode::CandleHighLow {
                lookback_bars,
                buffer_pips,
            } => {
                if lookback_bars == 0
                    || lookback_bars > 50
                    || !buffer_pips.is_finite()
                    || buffer_pips < 0.0
                {
                    return Err("trailing: lookback_bars must be 1..=50 and buffer >= 0".into());
                }
            }
            TradeTrailMode::StructureSwing {
                pivot_len,
                buffer_pips,
            } => {
                if pivot_len == 0 || pivot_len > 20 || !buffer_pips.is_finite() || buffer_pips < 0.0
                {
                    return Err("trailing: pivot_len must be 1..=20 and buffer >= 0".into());
                }
            }
            TradeTrailMode::StepRatchet { step_r, lock_r } => {
                if !step_r.is_finite() || step_r <= 0.0 || !lock_r.is_finite() || lock_r < 0.0 {
                    return Err("trailing: step_r must be > 0 and lock_r >= 0".into());
                }
            }
        }
        Ok(())
    }
}

/// A per-trade trail as stored: which position (ticket, symbol, side and
/// entry, so a reused ticket number never inherits it) and its initial risk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrailingRecord {
    pub ticket: i64,
    pub symbol: String,
    pub side: Side,
    pub entry: f64,
    /// Initial risk in price when the setting was made; 0 when there was no stop.
    pub risk: f64,
    pub rule: TradeTrailing,
}
impl TrailingRecord {
    pub fn matches(&self, p: &Position) -> bool {
        self.ticket == p.ticket
            && self.symbol == p.symbol
            && self.side == p.side
            && self.entry == p.price_open
    }
}

/// The stop a per-trade trail wants now, or `None` to leave it. `risk` is
/// the trade's initial risk in price (for an R start). Only ever tightens.
pub fn trade_trailing_stop(
    spec: &SymbolSpec,
    p: &Position,
    tick: &Tick,
    rule: &TradeTrailing,
    risk: f64,
) -> Option<f64> {
    trade_trailing_stop_with_bars(spec, p, tick, rule, risk, &[])
}

/// 5-mode live per-trade trailing stop evaluator backed by `talyon_positions::next_trailing_stop`.
pub fn trade_trailing_stop_with_bars(
    spec: &SymbolSpec,
    p: &Position,
    tick: &Tick,
    rule: &TradeTrailing,
    risk: f64,
    bars: &[crate::model::Bar],
) -> Option<f64> {
    if !rule.enabled || p.symbol != tick.symbol {
        return None;
    }
    let pip = spec.pip_size();
    let active = match rule.start {
        TrailStart::Pips(v) => pips_in_profit(spec, p, tick) >= v,
        TrailStart::R(v) => {
            risk > 0.0 && (exit_price(p, tick) - p.price_open) * p.side.sign() >= v * risk
        }
    };
    if !active {
        return None;
    }

    let desired = match rule.mode {
        TradeTrailMode::FixedPips => {
            if rule.distance_pips <= 0.0 {
                return None;
            }
            spec.round_price(exit_price(p, tick) - p.side.sign() * rule.distance_pips * pip)
        }
        mode => {
            let terms = crate::modular::to_sizing_terms(spec);
            let pos = talyon_positions::PositionState {
                ticket: p.ticket,
                side: crate::modular::to_sizing_side(p.side),
                entry: p.price_open,
                sl: p.sl,
                tp: p.tp,
                volume: p.volume,
            };
            let quote = talyon_sizing::Quote {
                bid: tick.bid,
                ask: tick.ask,
            };
            let resolved = match mode {
                TradeTrailMode::FixedPips => unreachable!(),
                TradeTrailMode::AtrMultiple { period, multiplier } => {
                    let sbars = crate::modular::to_study_bars(bars);
                    let atr_series = talyon_studies::volatility::atr(&sbars, period);
                    let atr = atr_series
                        .into_iter()
                        .rev()
                        .find(|v| v.is_finite() && *v > 0.0)?;
                    talyon_positions::TrailMode::AtrMultiple { atr, multiplier }
                }
                TradeTrailMode::CandleHighLow {
                    lookback_bars,
                    buffer_pips,
                } => {
                    let tail = if bars.len() > lookback_bars {
                        &bars[bars.len() - lookback_bars..]
                    } else {
                        bars
                    };
                    if tail.is_empty() {
                        return None;
                    }
                    let recent_high = tail
                        .iter()
                        .map(|b| b.high)
                        .fold(f64::NEG_INFINITY, f64::max);
                    let recent_low = tail.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
                    talyon_positions::TrailMode::CandleHighLow {
                        recent_high,
                        recent_low,
                        buffer_pips,
                    }
                }
                TradeTrailMode::StructureSwing {
                    pivot_len,
                    buffer_pips,
                } => {
                    if bars.len() < pivot_len * 2 + 1 {
                        return None;
                    }
                    let mut swing_high = 0.0_f64;
                    let mut swing_low = 0.0_f64;
                    for i in pivot_len..(bars.len() - pivot_len) {
                        let hi = bars[i].high;
                        let lo = bars[i].low;
                        if (1..=pivot_len).all(|k| bars[i - k].high <= hi && bars[i + k].high <= hi)
                        {
                            swing_high = hi;
                        }
                        if (1..=pivot_len).all(|k| bars[i - k].low >= lo && bars[i + k].low >= lo) {
                            swing_low = lo;
                        }
                    }
                    talyon_positions::TrailMode::StructureSwing {
                        swing_high,
                        swing_low,
                        buffer_pips,
                    }
                }
                TradeTrailMode::StepRatchet { step_r, lock_r } => {
                    let r_price = if risk > 0.0 {
                        risk
                    } else if p.sl > 0.0 {
                        (p.price_open - p.sl).abs()
                    } else {
                        0.0
                    };
                    talyon_positions::TrailMode::StepRatchet {
                        initial_risk_price: r_price,
                        step_r,
                        lock_r,
                    }
                }
            };
            talyon_positions::next_trailing_stop(&pos, resolved, quote, &terms)?
        }
    };

    let improvement = if p.sl > 0.0 {
        (desired - p.sl) * p.side.sign() / pip
    } else {
        f64::INFINITY
    };
    if improvement < rule.step_pips.max(0.0) || improvement <= 0.0 {
        return None;
    }
    stop_allowed(spec, p, tick, desired).then_some(desired)
}

pub fn trailing(ctx: &RuleContext) -> Vec<BrokerCommand> {
    let rule = &ctx.rules.trailing;
    if !rule.enabled || rule.distance_pips <= 0.0 {
        return vec![];
    }
    let spec = ctx.spec;
    let pip = spec.pip_size();
    let mut out = Vec::new();
    for p in ctx.positions.iter().filter(|p| p.symbol == ctx.tick.symbol) {
        // Switched off for this trade, its own trail runs instead, or its
        // channel's brand does not allow trailing.
        if ctx.state.trailing_off.contains(&p.ticket)
            || ctx.state.trailing_overrides.contains_key(&p.ticket)
            || ctx.state.trailing_locked.contains(&p.ticket)
        {
            continue;
        }
        let active = match rule.activate_after {
            Trigger::Pips(v) => pips_in_profit(spec, p, ctx.tick) >= v,
            Trigger::Cash(v) => cash_in_profit(spec, p, ctx.tick) >= v,
        };
        if !active {
            continue;
        }
        let px = exit_price(p, ctx.tick);
        let desired = spec.round_price(px - p.side.sign() * rule.distance_pips * pip);
        let improvement = if p.sl > 0.0 {
            (desired - p.sl) * p.side.sign() / pip
        } else {
            f64::INFINITY
        };
        if improvement < rule.step_pips.max(0.0) || improvement <= 0.0 {
            continue;
        }
        // Never loosen: a desired stop worse than the current one is skipped.
        let loosens = p.sl > 0.0
            && match p.side {
                Side::Buy => desired < p.sl,
                Side::Sell => desired > p.sl,
            };
        if loosens || !stop_allowed(spec, p, ctx.tick, desired) {
            continue;
        }
        out.push(BrokerCommand::ModifyPosition {
            ticket: p.ticket,
            sl: desired,
            tp: p.tp,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use crate::rules::RuleState;
    use crate::rules::testutil::*;
    use crate::settings::SymbolRules;

    fn rules(activate: Trigger, distance: f64, step: f64) -> SymbolRules {
        let mut r = SymbolRules::default();
        r.trailing.enabled = true;
        r.trailing.activate_after = activate;
        r.trailing.distance_pips = distance;
        r.trailing.step_pips = step;
        r
    }

    fn run(
        rules: &SymbolRules,
        positions: &[Position],
        tick: &Tick,
        state: &RuleState,
    ) -> Vec<BrokerCommand> {
        let spec = SymbolSpec::xauusd();
        trailing(&RuleContext {
            spec: &spec,
            rules,
            tick,
            positions,
            orders: &[],
            levels: &[],
            state,
            daily: None,
            daily_rule: Default::default(),
        })
    }

    #[test]
    fn trails_long_after_activation_in_steps() {
        let r = rules(Trigger::Pips(30.0), 20.0, 5.0);
        let st = RuleState::default();
        let p = [pos(1, Side::Buy, 2000.0, 1990.0, 0.0, 0.1)];
        assert!(run(&r, &p, &tick(2002.9), &st).is_empty(), "not active yet");
        // bid 2003.0 → 30 pips → desired 2003 - 2.0 = 2001.0
        assert_eq!(
            run(&r, &p, &tick(2003.0), &st),
            vec![BrokerCommand::ModifyPosition {
                ticket: 1,
                sl: 2001.0,
                tp: 0.0
            }]
        );
        // now SL at 2001.0: bid 2003.4 → desired 2001.4, improvement 4 pips < step 5 → no move
        let p = [pos(1, Side::Buy, 2000.0, 2001.0, 0.0, 0.1)];
        assert!(run(&r, &p, &tick(2003.4), &st).is_empty());
        assert_eq!(
            run(&r, &p, &tick(2003.5), &st),
            vec![BrokerCommand::ModifyPosition {
                ticket: 1,
                sl: 2001.5,
                tp: 0.0
            }]
        );
        // price falls back: never loosens
        assert!(run(&r, &p, &tick(2002.0), &st).is_empty());
    }

    #[test]
    fn trails_short_and_honours_per_position_off() {
        let r = rules(Trigger::Pips(10.0), 10.0, 1.0);
        let p = [pos(5, Side::Sell, 2000.0, 2010.0, 1980.0, 0.1)];
        // ask = bid + 0.2; need ask <= 1999.0 → bid 1998.8; desired = ask + 1.0
        let cmds = run(&r, &p, &tick(1998.8), &RuleState::default());
        assert_eq!(
            cmds,
            vec![BrokerCommand::ModifyPosition {
                ticket: 5,
                sl: 2000.0,
                tp: 1980.0
            }]
        );
        let mut st = RuleState::default();
        st.trailing_off.insert(5);
        assert!(run(&r, &p, &tick(1998.8), &st).is_empty());
    }

    #[test]
    fn cash_activation_and_stops_level() {
        let r = rules(Trigger::Cash(20.0), 5.0, 1.0);
        let p = [pos(1, Side::Buy, 2000.0, 0.0, 0.0, 0.1)];
        // 0.1 lot → 1.0 per pip → need 20 pips → bid 2002.0; desired 2001.5
        assert!(run(&r, &p, &tick(2001.9), &RuleState::default()).is_empty());
        assert_eq!(
            run(&r, &p, &tick(2002.0), &RuleState::default()),
            vec![BrokerCommand::ModifyPosition {
                ticket: 1,
                sl: 2001.5,
                tp: 0.0
            }]
        );
        let mut spec = SymbolSpec::xauusd();
        spec.stops_level_points = 100; // needs 1.00 distance; trailing distance is only 0.5
        let t = tick(2002.0);
        let cmds = trailing(&RuleContext {
            spec: &spec,
            rules: &r,
            tick: &t,
            positions: &p,
            orders: &[],
            levels: &[],
            state: &RuleState::default(),
            daily: None,
            daily_rule: Default::default(),
        });
        assert!(cmds.is_empty());
    }

    #[test]
    fn live_five_mode_trailing_tightens_cleanly() {
        let spec = SymbolSpec::xauusd();
        let p = pos(9, Side::Buy, 2000.0, 1995.0, 2040.0, 0.1);
        let t = tick(2012.0);
        let bars: Vec<crate::model::Bar> = (0..25)
            .map(|i| crate::model::Bar {
                time: 1_700_000_000 + i * 900,
                open: 2000.0 + i as f64 * 0.4,
                high: 2002.0 + i as f64 * 0.4,
                low: 1998.5 + i as f64 * 0.4,
                close: 2001.0 + i as f64 * 0.4,
                volume: 100.0,
            })
            .collect();

        // ATR Multiple mode
        let atr_rule = TradeTrailing {
            enabled: true,
            start: TrailStart::Pips(10.0),
            distance_pips: 10.0,
            step_pips: 1.0,
            mode: TradeTrailMode::AtrMultiple {
                period: 14,
                multiplier: 1.5,
            },
        };
        let atr_sl = trade_trailing_stop_with_bars(&spec, &p, &t, &atr_rule, 5.0, &bars).unwrap();
        assert!(atr_sl > p.sl && atr_sl < t.bid);

        // Candle High/Low mode
        let candle_rule = TradeTrailing {
            mode: TradeTrailMode::CandleHighLow {
                lookback_bars: 3,
                buffer_pips: 2.0,
            },
            ..atr_rule.clone()
        };
        let candle_sl =
            trade_trailing_stop_with_bars(&spec, &p, &t, &candle_rule, 5.0, &bars).unwrap();
        assert!(candle_sl > p.sl && candle_sl < t.bid);

        // Step Ratchet mode (+2.4R with step 1R, lock 0.5R -> entry + 1.5R = 2007.5)
        let ratchet_rule = TradeTrailing {
            mode: TradeTrailMode::StepRatchet {
                step_r: 1.0,
                lock_r: 0.5,
            },
            ..atr_rule
        };
        let ratchet_sl =
            trade_trailing_stop_with_bars(&spec, &p, &t, &ratchet_rule, 5.0, &bars).unwrap();
        assert!((ratchet_sl - 2007.5).abs() < 1e-6);
    }
}
