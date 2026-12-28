//! Pure multi-account trade copier: translates master trade events into
//! risk-scaled, symbol-mapped, prop-guarded follower orders.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use talyon_propguard::{AccountHealth, PropRuleSet};
use talyon_sizing::{Quote, Side, SymbolTerms};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "value", rename_all = "snake_case")]
pub enum CopyScaleMode {
    /// Scale follower lots so follower risks the exact same % of equity as master.
    RiskPctMatch,
    /// Scale by `follower_equity / master_equity`.
    EquityRatio,
    LotMultiplier(f64),
    FixedLot(f64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowerRule {
    pub account_id: String,
    pub enabled: bool,
    pub scale_mode: CopyScaleMode,
    #[serde(default)]
    pub invert: bool,
    #[serde(default = "d_true")]
    pub copy_sl_tp: bool,
    #[serde(default = "d_slip")]
    pub max_slippage_pips: f64,
    #[serde(default)]
    pub symbol_overrides: HashMap<String, String>,
    #[serde(default)]
    pub prop_rules: PropRuleSet,
}

fn d_true() -> bool {
    true
}
fn d_slip() -> f64 {
    15.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasterFill {
    pub symbol: String,
    pub side: Side,
    pub volume: f64,
    pub entry_price: f64,
    pub sl: f64,
    pub tp: f64,
    pub master_equity: f64,
    pub master_risk_cash: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowerOrderPlan {
    pub account_id: String,
    pub symbol: String,
    pub side: Side,
    pub volume: f64,
    pub sl: f64,
    pub tp: f64,
    pub risk_cash: f64,
}

/// Canonical instrument family key for cross-broker symbol translation.
pub fn canonical_symbol(raw: &str) -> String {
    fn known(s: &str) -> Option<&'static str> {
        match s {
            "GOLD" | "XAUUSD" | "XAU" => Some("XAUUSD"),
            "SILVER" | "XAGUSD" => Some("XAGUSD"),
            "GER30" | "GER40" | "DE30" | "DE40" | "DAX" | "DAX40" => Some("GER40"),
            "NAS100" | "US100" | "USTEC" | "NDX" | "NDX100" => Some("NAS100"),
            "US30" | "DJ30" | "WS30" => Some("US30"),
            "US500" | "SPX500" | "SP500" => Some("SP500"),
            "BTCUSD" | "XBTUSD" | "BTCUSDT" => Some("BTCUSD"),
            _ => None,
        }
    }
    let up = raw.trim().to_ascii_uppercase();
    if let Some(k) = known(&up) {
        return k.into();
    }
    let base = up.split(['.', '_', '-', '+', '#']).next().unwrap_or(&up);
    if let Some(k) = known(base) {
        return k.into();
    }
    if base.len() > 4 {
        let trimmed = base.trim_end_matches(['M', 'I', 'C', 'E', 'P']);
        if let Some(k) = known(trimmed) {
            return k.into();
        }
    }
    base.into()
}

/// Map a master symbol into the follower broker's matching symbol name.
pub fn map_symbol(
    master_symbol: &str,
    overrides: &HashMap<String, String>,
    available: &[String],
) -> Option<String> {
    if let Some(ov) = overrides.get(master_symbol) {
        return Some(ov.clone());
    }
    if let Some(exact) = available
        .iter()
        .find(|s| s.eq_ignore_ascii_case(master_symbol))
    {
        return Some(exact.clone());
    }
    let want = canonical_symbol(master_symbol);
    available
        .iter()
        .find(|s| canonical_symbol(s) == want)
        .cloned()
}

/// Build a validated follower order plan for one master fill.
pub fn plan_copy(
    master: &MasterFill,
    rule: &FollowerRule,
    follower_symbol: &str,
    follower_terms: &SymbolTerms,
    follower_quote: Quote,
    follower_health: &AccountHealth,
) -> Result<FollowerOrderPlan, String> {
    if !rule.enabled {
        return Err("follower disabled".into());
    }
    if !follower_terms.valid() {
        return Err("invalid follower symbol terms".into());
    }
    let side = if rule.invert {
        master.side.opposite()
    } else {
        master.side
    };
    let live = match side {
        Side::Buy => follower_quote.ask,
        Side::Sell => follower_quote.bid,
    };
    let pip = follower_terms.pip_size().max(1e-6);
    if rule.max_slippage_pips > 0.0
        && (live - master.entry_price).abs() / pip > rule.max_slippage_pips
    {
        return Err(format!(
            "price drifted {:.1} pips beyond copier slippage cap ({:.1})",
            (live - master.entry_price).abs() / pip,
            rule.max_slippage_pips
        ));
    }

    let (sl, tp) = if rule.copy_sl_tp {
        if rule.invert {
            (master.tp, master.sl)
        } else {
            (master.sl, master.tp)
        }
    } else {
        (0.0, 0.0)
    };
    let sl_dist = if sl > 0.0 { (live - sl).abs() } else { 0.0 };
    let raw_lots = match rule.scale_mode {
        CopyScaleMode::FixedLot(v) => v,
        CopyScaleMode::LotMultiplier(m) => master.volume * m,
        CopyScaleMode::EquityRatio => {
            if master.master_equity > 0.0 {
                master.volume * (follower_health.equity / master.master_equity)
            } else {
                master.volume
            }
        }
        CopyScaleMode::RiskPctMatch => {
            let master_pct = if master.master_equity > 0.0 {
                master.master_risk_cash / master.master_equity
            } else {
                0.0
            };
            let target_cash = follower_health.equity * master_pct;
            let per_lot = if sl_dist > 0.0 {
                follower_terms.cash_for_distance(sl_dist, 1.0)
            } else {
                0.0
            };
            if target_cash > 0.0 && per_lot > 0.0 {
                target_cash / per_lot
            } else {
                master.volume
            }
        }
    };
    let volume = follower_terms.lots_for_risk(raw_lots)?;
    if volume < follower_terms.volume_min - 1e-9 {
        return Err("scaled lot size below follower broker minimum".into());
    }
    let risk_cash = if sl_dist > 0.0 {
        follower_terms.cash_for_distance(sl_dist, volume)
    } else {
        0.0
    };
    let verdict =
        talyon_propguard::evaluate_pre_trade(&rule.prop_rules, follower_health, risk_cash);
    if !verdict.allowed {
        return Err(format!(
            "follower prop-guard blocked: {}",
            verdict.reasons.join(" ")
        ));
    }
    Ok(FollowerOrderPlan {
        account_id: rule.account_id.clone(),
        symbol: follower_symbol.into(),
        side,
        volume,
        sl: if sl > 0.0 {
            follower_terms.round_price(sl)
        } else {
            0.0
        },
        tp: if tp > 0.0 {
            follower_terms.round_price(tp)
        } else {
            0.0
        },
        risk_cash,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_cross_broker_gold_and_dax_aliases() {
        let avail = vec!["GOLD.i".into(), "DE40".into(), "USTEC".into()];
        assert_eq!(
            map_symbol("XAUUSD", &HashMap::new(), &avail).as_deref(),
            Some("GOLD.i")
        );
        assert_eq!(
            map_symbol("GER30", &HashMap::new(), &avail).as_deref(),
            Some("DE40")
        );
        assert_eq!(
            map_symbol("NAS100", &HashMap::new(), &avail).as_deref(),
            Some("USTEC")
        );
    }
}
