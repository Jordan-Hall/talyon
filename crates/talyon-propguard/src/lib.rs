//! Pure deterministic prop-firm challenge & account protection guardrails.
//! Evaluates live headroom gauges AND hard pre-trade blocks before any order
//! is dispatched to a broker.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawdownKind {
    StaticInitial,
    TrailingBalance,
    TrailingEquity,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropRuleSet {
    pub enabled: bool,
    pub preset_name: String,
    pub initial_balance: f64,
    /// Max daily loss % from day-start balance/equity (0 = off).
    pub max_daily_loss_pct: f64,
    /// Max total drawdown % (0 = off).
    pub max_total_drawdown_pct: f64,
    pub drawdown_kind: DrawdownKind,
    /// Max single-trade risk % of equity (0 = off).
    #[serde(default)]
    pub max_trade_risk_pct: f64,
    /// Max open combined risk % across all positions + new order (0 = off).
    #[serde(default)]
    pub max_open_risk_pct: f64,
    /// Max single-day share of total profit target % (consistency rule, 0 = off).
    #[serde(default)]
    pub consistency_cap_pct: f64,
    /// UTC hours (0..23) explicitly locked out by trader (e.g. losing sessions).
    #[serde(default)]
    pub blocked_utc_hours: Vec<u8>,
    /// Block entries within N minutes before/after high-impact news (0 = off).
    #[serde(default)]
    pub news_blackout_minutes: u32,
    /// If true, returns HardBlock; if false, returns Caution warning only.
    #[serde(default = "d_true")]
    pub hard_block: bool,
}

fn d_true() -> bool {
    true
}

impl Default for PropRuleSet {
    fn default() -> Self {
        Self {
            enabled: false,
            preset_name: "Off".into(),
            initial_balance: 0.0,
            max_daily_loss_pct: 5.0,
            max_total_drawdown_pct: 10.0,
            drawdown_kind: DrawdownKind::StaticInitial,
            max_trade_risk_pct: 1.5,
            max_open_risk_pct: 3.0,
            consistency_cap_pct: 0.0,
            blocked_utc_hours: Vec::new(),
            news_blackout_minutes: 0,
            hard_block: true,
        }
    }
}

/// Every preset the apps offer, "Off" first.
pub fn presets(initial_balance: f64) -> Vec<PropRuleSet> {
    [
        "off",
        "ftmo",
        "fundednext",
        "alphacapital",
        "the5ers",
        "trailing_eval",
    ]
    .map(|key| preset(key, initial_balance))
    .to_vec()
}

pub fn preset(key: &str, initial_balance: f64) -> PropRuleSet {
    match key.to_ascii_lowercase().as_str() {
        "ftmo" => PropRuleSet {
            enabled: true,
            preset_name: "FTMO".into(),
            initial_balance,
            max_daily_loss_pct: 5.0,
            max_total_drawdown_pct: 10.0,
            drawdown_kind: DrawdownKind::StaticInitial,
            max_trade_risk_pct: 1.5,
            max_open_risk_pct: 3.0,
            consistency_cap_pct: 0.0,
            blocked_utc_hours: vec![],
            news_blackout_minutes: 2,
            hard_block: true,
        },
        "fundednext" => PropRuleSet {
            enabled: true,
            preset_name: "FundedNext".into(),
            initial_balance,
            max_daily_loss_pct: 5.0,
            max_total_drawdown_pct: 10.0,
            drawdown_kind: DrawdownKind::StaticInitial,
            max_trade_risk_pct: 1.5,
            max_open_risk_pct: 3.0,
            consistency_cap_pct: 40.0,
            blocked_utc_hours: vec![],
            news_blackout_minutes: 5,
            hard_block: true,
        },
        "alphacapital" => PropRuleSet {
            enabled: true,
            preset_name: "Alpha Capital".into(),
            initial_balance,
            max_daily_loss_pct: 5.0,
            max_total_drawdown_pct: 10.0,
            drawdown_kind: DrawdownKind::StaticInitial,
            max_trade_risk_pct: 1.5,
            max_open_risk_pct: 3.0,
            consistency_cap_pct: 40.0,
            blocked_utc_hours: vec![],
            news_blackout_minutes: 2,
            hard_block: true,
        },
        "the5ers" => PropRuleSet {
            enabled: true,
            preset_name: "The5ers".into(),
            initial_balance,
            max_daily_loss_pct: 5.0,
            max_total_drawdown_pct: 10.0,
            drawdown_kind: DrawdownKind::StaticInitial,
            max_trade_risk_pct: 1.5,
            max_open_risk_pct: 3.0,
            consistency_cap_pct: 0.0,
            blocked_utc_hours: vec![],
            news_blackout_minutes: 2,
            hard_block: true,
        },
        "trailing_eval" => PropRuleSet {
            enabled: true,
            preset_name: "Trailing DD (4%/6%)".into(),
            initial_balance,
            max_daily_loss_pct: 4.0,
            max_total_drawdown_pct: 6.0,
            drawdown_kind: DrawdownKind::TrailingEquity,
            max_trade_risk_pct: 1.0,
            max_open_risk_pct: 2.0,
            consistency_cap_pct: 30.0,
            blocked_utc_hours: vec![],
            news_blackout_minutes: 5,
            hard_block: true,
        },
        _ => PropRuleSet {
            initial_balance,
            ..PropRuleSet::default()
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AccountHealth {
    pub balance: f64,
    pub equity: f64,
    pub day_start_equity: f64,
    pub high_water_mark: f64,
    pub open_risk_cash: f64,
    pub utc_hour: u8,
    /// Seconds to nearest high-impact news event for this symbol (`None` if none nearby).
    pub nearest_news_abs_secs: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardLevel {
    Off,
    Clear,
    Caution,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuardStatus {
    pub level: GuardLevel,
    pub daily_loss_used_pct: f64,
    pub daily_buffer_cash: f64,
    pub total_dd_used_pct: f64,
    pub total_buffer_cash: f64,
    pub blocked_reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreTradeVerdict {
    pub allowed: bool,
    pub level: GuardLevel,
    pub reasons: Vec<String>,
    /// Maximum additional cash risk permitted before hitting any active rule.
    pub max_safe_risk_cash: f64,
}

pub fn evaluate_status(rules: &PropRuleSet, health: &AccountHealth) -> GuardStatus {
    if !rules.enabled {
        return GuardStatus {
            level: GuardLevel::Off,
            daily_loss_used_pct: 0.0,
            daily_buffer_cash: f64::INFINITY,
            total_dd_used_pct: 0.0,
            total_buffer_cash: f64::INFINITY,
            blocked_reasons: vec![],
        };
    }
    let day_base = health.day_start_equity.max(1.0);
    let daily_limit_cash = if rules.max_daily_loss_pct > 0.0 {
        day_base * (rules.max_daily_loss_pct / 100.0)
    } else {
        f64::INFINITY
    };
    let daily_loss = (day_base - health.equity).max(0.0);
    let daily_loss_used_pct = if daily_limit_cash.is_finite() {
        (daily_loss / daily_limit_cash * 100.0).min(100.0)
    } else {
        0.0
    };
    let daily_buffer_cash = (daily_limit_cash - daily_loss).max(0.0);

    let dd_base = match rules.drawdown_kind {
        DrawdownKind::StaticInitial => rules.initial_balance.max(day_base),
        DrawdownKind::TrailingBalance => health.high_water_mark.max(health.balance).max(1.0),
        DrawdownKind::TrailingEquity => health.high_water_mark.max(health.equity).max(1.0),
    };
    let total_limit_cash = if rules.max_total_drawdown_pct > 0.0 {
        dd_base * (rules.max_total_drawdown_pct / 100.0)
    } else {
        f64::INFINITY
    };
    let total_loss = (dd_base - health.equity).max(0.0);
    let total_dd_used_pct = if total_limit_cash.is_finite() {
        (total_loss / total_limit_cash * 100.0).min(100.0)
    } else {
        0.0
    };
    let total_buffer_cash = (total_limit_cash - total_loss).max(0.0);

    let mut reasons = Vec::new();
    if daily_buffer_cash <= 0.0 {
        reasons.push(format!(
            "Daily loss limit reached ({:.1}%).",
            rules.max_daily_loss_pct
        ));
    }
    if total_buffer_cash <= 0.0 {
        reasons.push(format!(
            "Maximum drawdown limit reached ({:.1}%).",
            rules.max_total_drawdown_pct
        ));
    }
    if rules.blocked_utc_hours.contains(&health.utc_hour) {
        reasons.push(format!(
            "Hour {:02}:00 UTC is locked out in your session rules.",
            health.utc_hour
        ));
    }
    if rules.news_blackout_minutes > 0 {
        if let Some(secs) = health.nearest_news_abs_secs {
            if secs.abs() <= (rules.news_blackout_minutes as i64) * 60 {
                reasons.push(format!(
                    "High-impact news blackout ({} min window).",
                    rules.news_blackout_minutes
                ));
            }
        }
    }
    let level = if !reasons.is_empty() {
        if rules.hard_block {
            GuardLevel::Blocked
        } else {
            GuardLevel::Caution
        }
    } else if daily_loss_used_pct >= 75.0 || total_dd_used_pct >= 75.0 {
        GuardLevel::Caution
    } else {
        GuardLevel::Clear
    };
    GuardStatus {
        level,
        daily_loss_used_pct,
        daily_buffer_cash,
        total_dd_used_pct,
        total_buffer_cash,
        blocked_reasons: reasons,
    }
}

pub fn evaluate_pre_trade(
    rules: &PropRuleSet,
    health: &AccountHealth,
    new_risk_cash: f64,
) -> PreTradeVerdict {
    let status = evaluate_status(rules, health);
    if !rules.enabled {
        return PreTradeVerdict {
            allowed: true,
            level: GuardLevel::Off,
            reasons: vec![],
            max_safe_risk_cash: f64::INFINITY,
        };
    }
    let mut reasons = status.blocked_reasons;
    let eq = health.equity.max(1.0);
    let mut cap = status.daily_buffer_cash.min(status.total_buffer_cash);

    if rules.max_trade_risk_pct > 0.0 {
        let single_cap = eq * (rules.max_trade_risk_pct / 100.0);
        cap = cap.min(single_cap);
        if new_risk_cash > single_cap + 1e-6 {
            reasons.push(format!(
                "Trade risk ({:.2}) exceeds {:.1}% single-trade cap ({:.2}).",
                new_risk_cash, rules.max_trade_risk_pct, single_cap
            ));
        }
    }
    if rules.max_open_risk_pct > 0.0 {
        let open_cap = (eq * (rules.max_open_risk_pct / 100.0) - health.open_risk_cash).max(0.0);
        cap = cap.min(open_cap);
        if new_risk_cash > open_cap + 1e-6 {
            reasons.push(format!(
                "Combined open risk would exceed {:.1}% cap (remaining {:.2}).",
                rules.max_open_risk_pct, open_cap
            ));
        }
    }
    if new_risk_cash > status.daily_buffer_cash + 1e-6 {
        reasons.push(format!(
            "Trade risk ({:.2}) could breach daily loss buffer ({:.2}).",
            new_risk_cash, status.daily_buffer_cash
        ));
    }
    if new_risk_cash > status.total_buffer_cash + 1e-6 {
        reasons.push(format!(
            "Trade risk ({:.2}) could breach total drawdown buffer ({:.2}).",
            new_risk_cash, status.total_buffer_cash
        ));
    }

    let allowed = reasons.is_empty() || !rules.hard_block;
    let level = if !reasons.is_empty() {
        if rules.hard_block {
            GuardLevel::Blocked
        } else {
            GuardLevel::Caution
        }
    } else {
        status.level
    };
    PreTradeVerdict {
        allowed,
        level,
        reasons,
        max_safe_risk_cash: cap.max(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ftmo_blocks_oversized_trade_and_reports_safe_risk_budget() {
        let rules = preset("ftmo", 100_000.0);
        let health = AccountHealth {
            balance: 96_000.0,
            equity: 96_000.0,
            day_start_equity: 100_000.0,
            high_water_mark: 100_000.0,
            open_risk_cash: 0.0,
            utc_hour: 10,
            nearest_news_abs_secs: None,
        };
        // $4,000 lost today out of $5,000 daily limit => $1,000 buffer left
        let v = evaluate_pre_trade(&rules, &health, 1_200.0);
        assert!(!v.allowed);
        assert_eq!(v.level, GuardLevel::Blocked);
        assert!((v.max_safe_risk_cash - 1_000.0).abs() < 1e-6);
    }

    #[test]
    fn news_blackout_and_losing_hour_lockout_block_entries() {
        let mut rules = preset("fundednext", 50_000.0);
        rules.blocked_utc_hours = vec![19, 20];
        let health = AccountHealth {
            balance: 50_000.0,
            equity: 50_000.0,
            day_start_equity: 50_000.0,
            high_water_mark: 50_000.0,
            open_risk_cash: 0.0,
            utc_hour: 19,
            nearest_news_abs_secs: Some(120),
        };
        let v = evaluate_pre_trade(&rules, &health, 200.0);
        assert!(!v.allowed);
        assert_eq!(v.reasons.len(), 2);
    }
}
