//! Pure deterministic live position management:
//! - 5-mode trailing stops (Fixed Pips, ATR Multiple, Candle High/Low, Swing Structure, Step Ratchet)
//! - Smart breakeven with cushion & broker stop-distance safety
//! - Safe reverse / flip planner checked against `gd-propguard`
//! - Explicit `LayerScope` guard so manual trades are never unexpectedly auto-layered

use serde::{Deserialize, Serialize};
use talyon_propguard::{AccountHealth, PropRuleSet};
use talyon_sizing::{Quote, Side, SymbolTerms};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerScope {
    SignalsOnly,
    StrategiesOnly,
    SignalsAndStrategies,
    ManualAndAuto,
}

impl Default for LayerScope {
    fn default() -> Self {
        Self::SignalsAndStrategies
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeSourceKind {
    Manual,
    Signal,
    Strategy,
}

/// Returns whether auto-layering (`WithTrade`) is permitted for a position's origin.
pub fn may_auto_layer(scope: LayerScope, source: TradeSourceKind) -> bool {
    match scope {
        LayerScope::SignalsOnly => source == TradeSourceKind::Signal,
        LayerScope::StrategiesOnly => source == TradeSourceKind::Strategy,
        LayerScope::SignalsAndStrategies => {
            matches!(source, TradeSourceKind::Signal | TradeSourceKind::Strategy)
        }
        LayerScope::ManualAndAuto => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum TrailMode {
    FixedPips {
        distance_pips: f64,
        activate_after_pips: f64,
    },
    AtrMultiple {
        atr: f64,
        multiplier: f64,
    },
    CandleHighLow {
        recent_high: f64,
        recent_low: f64,
        buffer_pips: f64,
    },
    StructureSwing {
        swing_high: f64,
        swing_low: f64,
        buffer_pips: f64,
    },
    StepRatchet {
        initial_risk_price: f64,
        step_r: f64,
        lock_r: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PositionState {
    pub ticket: i64,
    pub side: Side,
    pub entry: f64,
    pub sl: f64,
    pub tp: f64,
    pub volume: f64,
}

/// Compute a strictly-tightening trailing stop price (`None` if no tightening move is due).
pub fn next_trailing_stop(
    pos: &PositionState,
    mode: TrailMode,
    quote: Quote,
    terms: &SymbolTerms,
) -> Option<f64> {
    let pip = terms.pip_size().max(1e-6);
    let sign = pos.side.sign();
    let exit = match pos.side {
        Side::Buy => quote.bid,
        Side::Sell => quote.ask,
    };
    let min_stop_dist = (terms.stops_level_points.max(0) as f64 * terms.point).max(terms.tick_size);

    let candidate = match mode {
        TrailMode::FixedPips {
            distance_pips,
            activate_after_pips,
        } => {
            if distance_pips <= 0.0 {
                return None;
            }
            let profit_pips = (exit - pos.entry) * sign / pip;
            if profit_pips < activate_after_pips {
                return None;
            }
            exit - sign * distance_pips * pip
        }
        TrailMode::AtrMultiple { atr, multiplier } => {
            if !(atr > 0.0 && multiplier > 0.0) {
                return None;
            }
            exit - sign * atr * multiplier
        }
        TrailMode::CandleHighLow {
            recent_high,
            recent_low,
            buffer_pips,
        } => {
            let anchor = match pos.side {
                Side::Buy => recent_low,
                Side::Sell => recent_high,
            };
            if !(anchor > 0.0) {
                return None;
            }
            anchor - sign * buffer_pips.max(0.0) * pip
        }
        TrailMode::StructureSwing {
            swing_high,
            swing_low,
            buffer_pips,
        } => {
            let anchor = match pos.side {
                Side::Buy => swing_low,
                Side::Sell => swing_high,
            };
            if !(anchor > 0.0) {
                return None;
            }
            anchor - sign * buffer_pips.max(0.0) * pip
        }
        TrailMode::StepRatchet {
            initial_risk_price,
            step_r,
            lock_r,
        } => {
            if !(initial_risk_price > 0.0 && step_r > 0.0) {
                return None;
            }
            let r_now = (exit - pos.entry) * sign / initial_risk_price;
            if r_now < step_r {
                return None;
            }
            let steps = (r_now / step_r).floor();
            pos.entry + sign * ((steps - 1.0) * step_r + lock_r) * initial_risk_price
        }
    };

    let rounded = terms.round_price(candidate);
    if !rounded.is_finite() || rounded <= 0.0 {
        return None;
    }
    // Must stay behind current exit price by broker's min stop room
    if (exit - rounded) * sign < min_stop_dist {
        return None;
    }
    // Never loosen an existing stop
    if pos.sl > 0.0 && (rounded - pos.sl) * sign <= terms.tick_size * 0.5 {
        return None;
    }
    Some(rounded)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlipPlan {
    pub close_ticket: i64,
    pub new_side: Side,
    pub new_entry: f64,
    pub new_volume: f64,
    pub new_sl: f64,
    pub new_tp: f64,
    pub new_risk_cash: f64,
}

/// Plan a safe 1-tap Reverse/Flip preserving SL distance (or fallback) and checking `gd-propguard`.
pub fn plan_safe_flip(
    pos: &PositionState,
    quote: Quote,
    terms: &SymbolTerms,
    rr_multiple: f64,
    prop_rules: &PropRuleSet,
    health: &AccountHealth,
) -> Result<FlipPlan, String> {
    let new_side = pos.side.opposite();
    let new_entry = terms.round_price(match new_side {
        Side::Buy => quote.ask,
        Side::Sell => quote.bid,
    });
    let prev_dist = if pos.sl > 0.0 {
        (pos.entry - pos.sl).abs()
    } else {
        0.0
    };
    let dist = if prev_dist > terms.tick_size * 2.0 {
        prev_dist
    } else {
        terms.pip_size() * 20.0
    };
    let new_sl = terms.round_price(new_entry - new_side.sign() * dist);
    let new_tp =
        terms.round_price(new_entry + new_side.sign() * dist * rr_multiple.clamp(0.5, 10.0));
    let new_risk_cash = terms.cash_for_distance(dist, pos.volume);

    let verdict = talyon_propguard::evaluate_pre_trade(prop_rules, health, new_risk_cash);
    if !verdict.allowed {
        return Err(verdict.reasons.join(" "));
    }
    Ok(FlipPlan {
        close_ticket: pos.ticket,
        new_side,
        new_entry,
        new_volume: pos.volume,
        new_sl,
        new_tp,
        new_risk_cash,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xau() -> SymbolTerms {
        SymbolTerms {
            digits: 2,
            point: 0.01,
            tick_size: 0.01,
            tick_value: 1.0,
            volume_min: 0.01,
            volume_max: 50.0,
            volume_step: 0.01,
            stops_level_points: 10,
            margin_per_lot: 1800.0,
        }
    }

    #[test]
    fn default_layer_scope_never_adds_to_manual_trades() {
        assert!(!may_auto_layer(
            LayerScope::default(),
            TradeSourceKind::Manual
        ));
        assert!(may_auto_layer(
            LayerScope::default(),
            TradeSourceKind::Signal
        ));
        assert!(may_auto_layer(
            LayerScope::ManualAndAuto,
            TradeSourceKind::Manual
        ));
    }

    #[test]
    fn trailing_modes_only_tighten_never_loosen() {
        let pos = PositionState {
            ticket: 1,
            side: Side::Buy,
            entry: 3600.0,
            sl: 3595.0,
            tp: 3620.0,
            volume: 0.1,
        };
        let q = Quote {
            bid: 3610.0,
            ask: 3610.2,
        };
        let sl = next_trailing_stop(
            &pos,
            TrailMode::FixedPips {
                distance_pips: 40.0,
                activate_after_pips: 50.0,
            },
            q,
            &xau(),
        )
        .unwrap();
        assert!((sl - 3606.0).abs() < 1e-6);
        let tighter = PositionState { sl: 3607.0, ..pos };
        assert!(
            next_trailing_stop(
                &tighter,
                TrailMode::FixedPips {
                    distance_pips: 40.0,
                    activate_after_pips: 50.0
                },
                q,
                &xau()
            )
            .is_none()
        );
    }
}
