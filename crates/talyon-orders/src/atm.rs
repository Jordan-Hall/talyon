//! Reusable NinjaTrader-grade ATM (Advanced Trade Management) Strategy Templates.
//!
//! Combines position sizing, multi-target scale-out legs (TP1/TP2/TP3),
//! auto-breakeven triggers, 5-mode trailing stops, and prop-firm risk headroom
//! verification in one deterministic planner shared across Web, Android, and Desktop.

use serde::{Deserialize, Serialize};
use talyon_propguard::{AccountHealth, PropRuleSet, evaluate_pre_trade};
use talyon_sizing::{Side, SymbolTerms};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtmSizingMode {
    RiskPct,
    FixedCash,
    FixedLots,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakeProfitLeg {
    pub label: String,
    /// Percentage of total volume allocated to this leg (1..=100; legs sum to 100).
    pub share_pct: u8,
    /// Target distance in multiples of initial stop risk (e.g. 1.5, 2.0, 3.0).
    pub rr_multiple: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AtmTrailingSpec {
    None,
    FixedPips {
        distance_pips: f64,
        activate_after_r: f64,
    },
    AtrMultiple {
        multiplier: f64,
        activate_after_r: f64,
    },
    StructureSwing {
        buffer_pips: f64,
        activate_after_r: f64,
    },
    StepRatchet {
        step_r: f64,
        lock_r: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtmTemplate {
    pub id: String,
    pub name: String,
    pub sizing_mode: AtmSizingMode,
    /// Percentage (e.g. 0.5), cash amount, or fixed lots depending on `sizing_mode`.
    pub sizing_value: f64,
    /// Auto-breakeven trigger in R multiples (`None` = off).
    #[serde(default)]
    pub breakeven_trigger_r: Option<f64>,
    /// Extra lock-in cushion beyond entry when BE triggers (in pips).
    #[serde(default)]
    pub breakeven_cushion_pips: f64,
    /// Take-profit scale-out legs (sum of `share_pct` normalized to 100%).
    pub legs: Vec<TakeProfitLeg>,
    #[serde(default = "default_trail_none")]
    pub trailing: AtmTrailingSpec,
    /// Cancel unfilled pending orders if TP1 is touched before fill.
    #[serde(default)]
    pub cancel_if_tp1_hit: bool,
    /// Optional auto-expiry for pending orders in minutes (`0` = GTC).
    #[serde(default)]
    pub pending_expiry_min: u32,
}

fn default_trail_none() -> AtmTrailingSpec {
    AtmTrailingSpec::None
}

/// The three built-in ATM Strategy presets shipped out of the box across all platforms.
pub fn default_atm_templates() -> Vec<AtmTemplate> {
    vec![
        AtmTemplate {
            id: "atm-scalp-05".into(),
            name: "Scalp 0.5% · 1:2 + BE@1R".into(),
            sizing_mode: AtmSizingMode::RiskPct,
            sizing_value: 0.5,
            breakeven_trigger_r: Some(1.0),
            breakeven_cushion_pips: 1.0,
            legs: vec![TakeProfitLeg {
                label: "TP1".into(),
                share_pct: 100,
                rr_multiple: 2.0,
            }],
            trailing: AtmTrailingSpec::None,
            cancel_if_tp1_hit: true,
            pending_expiry_min: 120,
        },
        AtmTemplate {
            id: "atm-intraday-10".into(),
            name: "Intraday 1% · 50% TP1@1.5R + Trail TP2@3R".into(),
            sizing_mode: AtmSizingMode::RiskPct,
            sizing_value: 1.0,
            breakeven_trigger_r: Some(1.5),
            breakeven_cushion_pips: 2.0,
            legs: vec![
                TakeProfitLeg {
                    label: "TP1".into(),
                    share_pct: 50,
                    rr_multiple: 1.5,
                },
                TakeProfitLeg {
                    label: "TP2 Runner".into(),
                    share_pct: 50,
                    rr_multiple: 3.0,
                },
            ],
            trailing: AtmTrailingSpec::AtrMultiple {
                multiplier: 1.5,
                activate_after_r: 1.5,
            },
            cancel_if_tp1_hit: true,
            pending_expiry_min: 240,
        },
        AtmTemplate {
            id: "atm-prop-safe-025".into(),
            name: "Prop Safe 0.25% · Auto-BE@0.8R".into(),
            sizing_mode: AtmSizingMode::RiskPct,
            sizing_value: 0.25,
            breakeven_trigger_r: Some(0.8),
            breakeven_cushion_pips: 1.0,
            legs: vec![
                TakeProfitLeg {
                    label: "TP1".into(),
                    share_pct: 60,
                    rr_multiple: 1.5,
                },
                TakeProfitLeg {
                    label: "TP2".into(),
                    share_pct: 40,
                    rr_multiple: 2.5,
                },
            ],
            trailing: AtmTrailingSpec::StepRatchet {
                step_r: 0.8,
                lock_r: 0.4,
            },
            cancel_if_tp1_hit: true,
            pending_expiry_min: 180,
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtmLegOrder {
    pub label: String,
    pub share_pct: u8,
    pub volume: f64,
    pub tp_price: f64,
    pub rr_multiple: f64,
    pub reward_cash: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtmExecutionPlan {
    pub template_id: String,
    pub side: Side,
    pub entry: f64,
    pub sl: f64,
    pub total_volume: f64,
    pub risk_cash: f64,
    pub risk_pct: f64,
    pub total_reward_cash: f64,
    pub blended_rr: f64,
    pub breakeven_price: Option<f64>,
    pub invalidate_at: Option<f64>,
    pub legs: Vec<AtmLegOrder>,
    pub prop_blocked: bool,
    pub prop_reasons: Vec<String>,
}

/// Deterministically expand an `AtmTemplate` into broker-rounded order legs,
/// exact risk/reward cash, breakeven price, and optional prop-firm safety check.
pub fn plan_atm_execution(
    template: &AtmTemplate,
    side: Side,
    entry: f64,
    sl: f64,
    equity: f64,
    terms: &SymbolTerms,
    prop_check: Option<(&AccountHealth, &PropRuleSet)>,
) -> Result<AtmExecutionPlan, &'static str> {
    if !(entry.is_finite() && sl.is_finite() && entry > 0.0 && sl > 0.0) {
        return Err("entry and stop loss must be positive finite prices");
    }
    let sign = side.sign();
    let stop_dist = (entry - sl) * sign;
    if stop_dist <= terms.tick_size * 0.5 {
        return Err("stop loss must sit on the protective side of entry");
    }
    if !(terms.tick_size > 0.0 && terms.tick_value > 0.0) {
        return Err("symbol tick_size and tick_value must be positive");
    }

    let cash_per_lot = (stop_dist / terms.tick_size) * terms.tick_value;
    let raw_volume = match template.sizing_mode {
        AtmSizingMode::RiskPct => {
            if !(equity > 0.0 && template.sizing_value > 0.0) {
                return Err("equity and risk_pct must be positive");
            }
            let target_risk = equity * (template.sizing_value / 100.0);
            target_risk / cash_per_lot
        }
        AtmSizingMode::FixedCash => {
            if !(template.sizing_value > 0.0) {
                return Err("fixed cash risk must be positive");
            }
            template.sizing_value / cash_per_lot
        }
        AtmSizingMode::FixedLots => template.sizing_value,
    };

    if raw_volume > terms.volume_max + 1e-9 {
        return Err("calculated volume is above broker maximum");
    }
    let total_volume = terms.floor_volume(raw_volume);
    if total_volume < terms.volume_min {
        return Err("calculated volume is below broker minimum");
    }

    let legs_src = if template.legs.is_empty() {
        vec![TakeProfitLeg {
            label: "TP1".into(),
            share_pct: 100,
            rr_multiple: 2.0,
        }]
    } else {
        template.legs.clone()
    };

    let pct_sum: f64 = legs_src
        .iter()
        .map(|l| l.share_pct as f64)
        .sum::<f64>()
        .max(1.0);
    let mut legs = Vec::new();
    let mut remaining = total_volume;

    for (idx, leg) in legs_src.iter().enumerate() {
        let is_last = idx + 1 == legs_src.len();
        let vol = if is_last {
            terms.floor_volume(remaining)
        } else {
            let wanted = total_volume * (leg.share_pct as f64 / pct_sum);
            let rounded = terms.floor_volume(wanted);
            if remaining - rounded < terms.volume_min {
                terms.floor_volume(remaining)
            } else {
                rounded
            }
        };
        if vol < terms.volume_min {
            continue;
        }
        remaining = (remaining - vol).max(0.0);
        let tp_price = terms.round_price(entry + sign * stop_dist * leg.rr_multiple.max(0.1));
        let tp_dist = ((tp_price - entry) * sign).max(0.0);
        let reward_cash = (tp_dist / terms.tick_size) * terms.tick_value * vol;
        legs.push(AtmLegOrder {
            label: leg.label.clone(),
            share_pct: leg.share_pct,
            volume: vol,
            tp_price,
            rr_multiple: leg.rr_multiple,
            reward_cash,
        });
        if remaining < terms.volume_min {
            break;
        }
    }

    if legs.is_empty() {
        return Err("could not allocate any leg above broker minimum volume");
    }

    let actual_volume: f64 = legs.iter().map(|l| l.volume).sum();
    let risk_cash = actual_volume * cash_per_lot;
    let risk_pct = if equity > 0.0 {
        (risk_cash / equity) * 100.0
    } else {
        0.0
    };
    let total_reward_cash: f64 = legs.iter().map(|l| l.reward_cash).sum();
    let blended_rr = if risk_cash > 1e-9 {
        total_reward_cash / risk_cash
    } else {
        0.0
    };

    let pip = terms.pip_size().max(terms.tick_size);
    let breakeven_price = template
        .breakeven_trigger_r
        .filter(|r| *r > 0.0)
        .map(|_| terms.round_price(entry + sign * template.breakeven_cushion_pips.max(0.0) * pip));

    let invalidate_at = if template.cancel_if_tp1_hit {
        legs.first().map(|l| l.tp_price)
    } else {
        None
    };

    let (prop_blocked, prop_reasons) = match prop_check {
        Some((health, rules)) => {
            let verdict = evaluate_pre_trade(rules, health, risk_cash);
            (!verdict.allowed, verdict.reasons)
        }
        None => (false, Vec::new()),
    };

    Ok(AtmExecutionPlan {
        template_id: template.id.clone(),
        side,
        entry: terms.round_price(entry),
        sl: terms.round_price(sl),
        total_volume: actual_volume,
        risk_cash,
        risk_pct,
        total_reward_cash,
        blended_rr,
        breakeven_price,
        invalidate_at,
        legs,
        prop_blocked,
        prop_reasons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gold_terms() -> SymbolTerms {
        SymbolTerms {
            digits: 2,
            point: 0.01,
            tick_size: 0.01,
            tick_value: 1.0,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 50.0,
            stops_level_points: 0,
            margin_per_lot: 1500.0,
        }
    }

    #[test]
    fn defaults_contain_three_approved_presets_and_split_multi_target_legs() {
        let presets = default_atm_templates();
        assert_eq!(presets.len(), 3);
        let intraday = &presets[1];
        assert_eq!(intraday.legs.len(), 2);

        // Equity 10,000, 1% risk = 100. Entry 3650, SL 3640 (10.00 = 1000 ticks -> $1000/lot -> 0.10 lots)
        let plan = plan_atm_execution(
            intraday,
            Side::Buy,
            3650.0,
            3640.0,
            10_000.0,
            &gold_terms(),
            None,
        )
        .unwrap();
        assert!((plan.total_volume - 0.10).abs() < 1e-6);
        assert_eq!(plan.legs.len(), 2);
        assert!((plan.legs[0].volume - 0.05).abs() < 1e-6);
        assert!((plan.legs[0].tp_price - 3665.0).abs() < 1e-6);
        assert!((plan.legs[1].volume - 0.05).abs() < 1e-6);
        assert!((plan.legs[1].tp_price - 3680.0).abs() < 1e-6);
        assert!((plan.blended_rr - 2.25).abs() < 1e-6);
        assert_eq!(plan.invalidate_at, Some(3665.0));
        assert!(plan.breakeven_price.unwrap() > 3650.0);
    }

    #[test]
    fn prop_guard_blocks_oversized_atm_risk() {
        let presets = default_atm_templates();
        let health = AccountHealth {
            balance: 10_000.0,
            equity: 9_650.0,
            day_start_equity: 10_000.0,
            high_water_mark: 10_000.0,
            open_risk_cash: 0.0,
            utc_hour: 12,
            nearest_news_abs_secs: None,
            day_end_high: 0.0,
        };
        let mut rules = talyon_propguard::preset("trailing_eval", 10_000.0);
        rules.max_daily_loss_pct = 4.0; // $400 limit -> only $50 headroom left
        // Intraday 1% ($96.50 risk) exceeds $50 remaining daily drawdown
        let plan = plan_atm_execution(
            &presets[1],
            Side::Buy,
            3650.0,
            3640.0,
            9_650.0,
            &gold_terms(),
            Some((&health, &rules)),
        )
        .unwrap();
        assert!(plan.prop_blocked);
        assert!(!plan.prop_reasons.is_empty());
    }
}
