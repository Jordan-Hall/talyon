//! Pure deterministic prop-firm challenge & account protection guardrails.
//! Evaluates live headroom gauges AND hard pre-trade blocks before any order
//! is dispatched to a broker.

mod days;
pub use days::{BestDay, DayReset, GuardDays, best_day};

use serde::{Deserialize, Serialize};

/// An account's own limits, in money: for a firm with no preset here. They stand in for the
/// percentages and the drawdown kind of the rule set they are in.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomLimits {
    /// The most that may be lost in a day (0 = no limit).
    pub daily_loss: f64,
    /// How far the account may fall in total (0 = no limit).
    pub total_loss: f64,
    /// The lowest the account may go moves up with the highest balance a day has ended on,
    /// and never back down.
    pub trail_day_end: bool,
    /// It stops moving up once it gets here. Firms often use the starting balance.
    pub lock_at: Option<f64>,
    /// The highest balance a day had ended on before these limits were set here (0 = not
    /// above the starting balance).
    pub highest_day_end: f64,
}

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
    /// When the firm's day starts over.
    #[serde(default)]
    pub day_reset: DayReset,
    /// Limits typed in by the trader, in money.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<CustomLimits>,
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
            day_reset: DayReset::Utc,
            custom: None,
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
            day_reset: DayReset::Prague,
            custom: None,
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
            day_reset: DayReset::Broker,
            custom: None,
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
            day_reset: DayReset::Broker,
            custom: None,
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
            day_reset: DayReset::Broker,
            custom: None,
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
            day_reset: DayReset::Utc,
            custom: None,
        },
        _ => PropRuleSet {
            initial_balance,
            ..PropRuleSet::default()
        },
    }
}

impl PropRuleSet {
    /// Why these rules cannot be used, or nothing.
    pub fn check(&self) -> Result<(), String> {
        let Some(c) = self.custom.as_ref().filter(|_| self.enabled) else {
            return Ok(());
        };
        let start = self.initial_balance;
        if !(start.is_finite() && start > 0.0) {
            return Err("Enter the starting balance of the account.".into());
        }
        let sums = [
            c.daily_loss,
            c.total_loss,
            c.highest_day_end,
            c.lock_at.unwrap_or(0.0),
        ];
        if sums.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err("A limit has to be an amount of money, or empty.".into());
        }
        if c.daily_loss >= start || c.total_loss >= start {
            return Err("A limit has to be smaller than the starting balance.".into());
        }
        if c.daily_loss == 0.0 && c.total_loss == 0.0 && self.consistency_cap_pct <= 0.0 {
            return Err("Enter at least one limit.".into());
        }
        if c.trail_day_end && c.total_loss == 0.0 {
            return Err("Enter the most the account may lose in total for it to move up.".into());
        }
        if c.trail_day_end
            && c.lock_at
                .is_some_and(|at| at > 0.0 && at < start - c.total_loss)
        {
            return Err("It cannot stop moving below where it starts.".into());
        }
        if !(0.0..=100.0).contains(&self.consistency_cap_pct) {
            return Err("The best day's share is a percentage, 0 to 100.".into());
        }
        Ok(())
    }

    /// The nearest percentages to limits in money, for an app from before these: it reads
    /// only those, and should hold the account to about the same.
    pub fn settle(&mut self) {
        let start = self.initial_balance;
        if let Some(c) = self.custom.as_mut().filter(|_| start > 0.0) {
            c.lock_at = c.lock_at.filter(|at| *at > 0.0);
            self.max_daily_loss_pct = c.daily_loss / start * 100.0;
            self.max_total_drawdown_pct = c.total_loss / start * 100.0;
            self.drawdown_kind = if c.trail_day_end {
                DrawdownKind::TrailingBalance
            } else {
                DrawdownKind::StaticInitial
            };
        }
    }

    /// `sent` laid over what is saved. An app from before the limits in money sends the
    /// rules without them: they stay, unless it chose another set or changed a percentage,
    /// which is it asking for other limits.
    pub fn merged(
        saved: &PropRuleSet,
        sent: &serde_json::Value,
    ) -> Result<PropRuleSet, serde_json::Error> {
        let mut out: PropRuleSet = serde_json::from_value(sent.clone())?;
        let same = out.preset_name == saved.preset_name;
        if same && sent.get("day_reset").is_none() {
            out.day_reset = saved.day_reset;
        }
        let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
        if same
            && sent.get("custom").is_none()
            && close(out.max_daily_loss_pct, saved.max_daily_loss_pct)
            && close(out.max_total_drawdown_pct, saved.max_total_drawdown_pct)
        {
            out.custom = saved.custom.clone();
        }
        out.settle();
        Ok(out)
    }

    /// The lowest the account may go, None with no limit on the total.
    fn floor(&self, health: &AccountHealth) -> Option<f64> {
        let day_base = health.day_start_equity.max(1.0);
        // A fixed drawdown is worked out from the starting balance, so it does not grow
        // with profit. Without one, today's start stands in for it.
        let fixed = if self.initial_balance > 0.0 {
            self.initial_balance
        } else {
            day_base
        };
        if let Some(c) = &self.custom {
            if c.total_loss <= 0.0 {
                return None;
            }
            if !c.trail_day_end {
                return Some(fixed - c.total_loss);
            }
            let high = fixed.max(c.highest_day_end).max(health.day_end_high);
            let floor = high - c.total_loss;
            return Some(c.lock_at.map_or(floor, |at| floor.min(at)));
        }
        if self.max_total_drawdown_pct <= 0.0 {
            return None;
        }
        let base = self.drawdown_base(health, fixed);
        Some(base * (1.0 - self.max_total_drawdown_pct / 100.0))
    }

    fn drawdown_base(&self, health: &AccountHealth, fixed: f64) -> f64 {
        match self.drawdown_kind {
            DrawdownKind::StaticInitial => fixed,
            DrawdownKind::TrailingBalance => health.high_water_mark.max(health.balance).max(1.0),
            DrawdownKind::TrailingEquity => health.high_water_mark.max(health.equity).max(1.0),
        }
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
    /// The highest balance a day has ended on, as far as this app has seen (0 = none yet).
    #[serde(default)]
    pub day_end_high: f64,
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
    /// The lowest the account may go today, whichever limit it comes from.
    #[serde(default)]
    pub floor: Option<f64>,
    /// This engine keeps limits in money. An app must not offer them on one that does not.
    #[serde(default)]
    pub custom_limits: bool,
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
            floor: None,
            custom_limits: true,
        };
    }
    let day_base = health.day_start_equity.max(1.0);
    // A fixed drawdown is worked out from the starting balance, so it does not grow with
    // profit. Without one, today's start stands in for it.
    let fixed_base = if rules.initial_balance > 0.0 {
        rules.initial_balance
    } else {
        day_base
    };
    let daily_base = match rules.drawdown_kind {
        // Some firms take the daily limit from the starting balance (FTMO, FundedNext),
        // others from the day's start (The5ers). The smaller never allows more than either.
        DrawdownKind::StaticInitial => fixed_base.min(day_base),
        DrawdownKind::TrailingBalance | DrawdownKind::TrailingEquity => day_base,
    };
    let daily_limit_cash = match &rules.custom {
        Some(c) if c.daily_loss > 0.0 => c.daily_loss,
        None if rules.max_daily_loss_pct > 0.0 => daily_base * (rules.max_daily_loss_pct / 100.0),
        _ => f64::INFINITY,
    };
    let daily_loss = (day_base - health.equity).max(0.0);
    let daily_loss_used_pct = if daily_limit_cash.is_finite() {
        (daily_loss / daily_limit_cash * 100.0).min(100.0)
    } else {
        0.0
    };
    let daily_buffer_cash = (daily_limit_cash - daily_loss).max(0.0);

    let floor = rules.floor(health);
    // Down to the floor itself: profit above a fixed start is room too.
    let total_buffer_cash = floor.map_or(f64::INFINITY, |f| (health.equity - f).max(0.0));
    // How much of the whole fall allowed is used, from where the floor was set.
    let total_limit_cash = match &rules.custom {
        Some(c) => c.total_loss,
        None => rules.drawdown_base(health, fixed_base) * (rules.max_total_drawdown_pct / 100.0),
    };
    let total_dd_used_pct = if floor.is_some() {
        ((1.0 - total_buffer_cash / total_limit_cash) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    let mut reasons = Vec::new();
    if daily_buffer_cash <= 0.0 {
        reasons.push(match &rules.custom {
            Some(c) => format!("Daily loss limit reached ({:.2}).", c.daily_loss),
            None => format!(
                "Daily loss limit reached ({:.1}%).",
                rules.max_daily_loss_pct
            ),
        });
    }
    if total_buffer_cash <= 0.0 {
        reasons.push(match (&rules.custom, floor) {
            (Some(_), Some(f)) => {
                format!("The account is at or below the lowest it may go ({f:.2}).")
            }
            _ => format!(
                "Maximum drawdown limit reached ({:.1}%).",
                rules.max_total_drawdown_pct
            ),
        });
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
        floor: match (floor, daily_limit_cash.is_finite()) {
            (Some(f), true) => Some(f.max(day_base - daily_limit_cash)),
            (None, true) => Some(day_base - daily_limit_cash),
            (f, false) => f,
        },
        custom_limits: true,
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
    // What the open trades can still lose. Equity already carries their floating loss,
    // so that part of their risk is spent and is not taken off a second time.
    let floating_loss = (health.balance - health.equity).max(0.0);
    let still_at_risk = (health.open_risk_cash - floating_loss).max(0.0);
    let daily_room = (status.daily_buffer_cash - still_at_risk).max(0.0);
    let total_room = (status.total_buffer_cash - still_at_risk).max(0.0);
    let mut cap = daily_room.min(total_room);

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
    if new_risk_cash > daily_room + 1e-6 {
        reasons.push(format!(
            "Trade risk ({:.2}) could breach daily loss buffer ({:.2} left after open trades).",
            new_risk_cash, daily_room
        ));
    }
    if new_risk_cash > total_room + 1e-6 {
        reasons.push(format!(
            "Trade risk ({:.2}) could breach total drawdown buffer ({:.2} left after open trades).",
            new_risk_cash, total_room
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
            day_end_high: 0.0,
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
            day_end_high: 0.0,
        };
        let v = evaluate_pre_trade(&rules, &health, 200.0);
        assert!(!v.allowed);
        assert_eq!(v.reasons.len(), 2);
    }

    fn at(balance: f64, equity: f64, day_start: f64) -> AccountHealth {
        AccountHealth {
            balance,
            equity,
            day_start_equity: day_start,
            high_water_mark: balance.max(equity).max(day_start),
            open_risk_cash: 0.0,
            utc_hour: 10,
            nearest_news_abs_secs: None,
            day_end_high: 0.0,
        }
    }

    #[test]
    fn a_fixed_drawdown_floor_does_not_rise_with_profit() {
        // 10% of a 100,000 start: the floor stays at 90,000 after the account grows to 112,000.
        let rules = preset("ftmo", 100_000.0);
        let s = evaluate_status(&rules, &at(112_000.0, 112_000.0, 112_000.0));
        assert!((s.total_buffer_cash - 22_000.0).abs() < 1e-6, "{s:?}");
        assert_eq!(s.total_dd_used_pct, 0.0);
        let s = evaluate_status(&rules, &at(96_000.0, 96_000.0, 96_000.0));
        assert!((s.total_buffer_cash - 6_000.0).abs() < 1e-6, "{s:?}");
        assert!((s.total_dd_used_pct - 40.0).abs() < 1e-6, "{s:?}");
    }

    #[test]
    fn the_daily_limit_is_a_share_of_the_starting_balance() {
        // 5% of 100,000 is 5,000 a day, however much the account has grown.
        let rules = preset("ftmo", 100_000.0);
        let s = evaluate_status(&rules, &at(112_000.0, 107_500.0, 112_000.0));
        assert!((s.daily_buffer_cash - 500.0).abs() < 1e-6, "{s:?}");
        assert!((s.daily_loss_used_pct - 90.0).abs() < 1e-6, "{s:?}");
    }

    #[test]
    fn below_the_starting_balance_the_daily_limit_uses_the_day_start() {
        let rules = preset("the5ers", 100_000.0);
        let s = evaluate_status(&rules, &at(92_000.0, 92_000.0, 92_000.0));
        assert!((s.daily_buffer_cash - 4_600.0).abs() < 1e-6, "{s:?}");
    }

    #[test]
    fn a_trailing_drawdown_still_follows_the_peak() {
        let rules = preset("trailing_eval", 100_000.0);
        let mut health = at(105_000.0, 105_000.0, 105_000.0);
        health.high_water_mark = 110_000.0;
        let s = evaluate_status(&rules, &health);
        assert!((s.total_buffer_cash - 1_600.0).abs() < 1e-6, "{s:?}");
    }

    #[test]
    fn a_fixed_drawdown_with_no_starting_balance_uses_the_day_start() {
        let rules = preset("ftmo", 0.0);
        let s = evaluate_status(&rules, &at(50_000.0, 50_000.0, 50_000.0));
        assert!((s.total_buffer_cash - 5_000.0).abs() < 1e-6, "{s:?}");
    }

    #[test]
    fn risk_already_open_uses_up_the_room_left() {
        let mut rules = preset("ftmo", 100_000.0);
        rules.max_open_risk_pct = 0.0;
        // 1,000 of daily room is left and an open trade can still lose 900 of it.
        let mut health = at(96_000.0, 96_000.0, 100_000.0);
        health.open_risk_cash = 900.0;
        let v = evaluate_pre_trade(&rules, &health, 500.0);
        assert!(!v.allowed);
        assert!((v.max_safe_risk_cash - 100.0).abs() < 1e-6, "{v:?}");
        assert!(evaluate_pre_trade(&rules, &health, 100.0).allowed);
    }

    #[test]
    fn a_floating_loss_is_not_counted_twice() {
        let mut rules = preset("ftmo", 100_000.0);
        rules.max_open_risk_pct = 0.0;
        // The open trade risked 900 and is already 600 down, so it can lose 300 more.
        let mut health = at(96_600.0, 96_000.0, 100_000.0);
        health.open_risk_cash = 900.0;
        let v = evaluate_pre_trade(&rules, &health, 650.0);
        assert!(v.allowed, "{v:?}");
        assert!((v.max_safe_risk_cash - 700.0).abs() < 1e-6, "{v:?}");
    }

    /// The usual futures evaluation: 50,000, 2,000 behind the best day's end, locking at the start.
    fn futures() -> PropRuleSet {
        let mut r = PropRuleSet {
            enabled: true,
            preset_name: "Custom".into(),
            initial_balance: 50_000.0,
            max_trade_risk_pct: 0.0,
            max_open_risk_pct: 0.0,
            custom: Some(CustomLimits {
                daily_loss: 1_000.0,
                total_loss: 2_000.0,
                trail_day_end: true,
                lock_at: Some(50_000.0),
                highest_day_end: 0.0,
            }),
            ..PropRuleSet::default()
        };
        r.settle();
        r
    }

    #[test]
    fn the_floor_moves_up_with_a_days_end_and_then_locks() {
        let r = futures();
        let mut h = at(50_000.0, 50_000.0, 50_000.0);
        let room = |h: &AccountHealth| evaluate_status(&r, h).total_buffer_cash;
        assert_eq!(room(&h), 2_000.0);
        // Up 1,500 during the day: the floor waits for the day to end.
        (h.balance, h.equity, h.high_water_mark) = (51_500.0, 51_500.0, 52_300.0);
        assert_eq!(room(&h), 3_500.0);
        h.day_end_high = 51_500.0;
        assert_eq!(room(&h), 2_000.0);
        // It never moves back down.
        (h.balance, h.equity) = (50_200.0, 50_200.0);
        assert_eq!(room(&h), 700.0);
        // Past 52,000 it has reached the starting balance and stays there.
        h.day_end_high = 56_000.0;
        h.equity = 56_000.0;
        assert_eq!(room(&h), 6_000.0);
        h.equity = 50_000.0;
        let s = evaluate_status(&r, &h);
        assert_eq!((s.level, s.total_dd_used_pct), (GuardLevel::Blocked, 100.0));
        assert!(
            s.blocked_reasons
                .iter()
                .any(|r| r.contains("lowest it may go (50000.00)")),
            "{s:?}"
        );
    }

    #[test]
    fn a_floating_loss_counts_against_a_limit_in_money() {
        let r = futures();
        let h = at(50_000.0, 49_100.0, 50_000.0);
        let s = evaluate_status(&r, &h);
        assert_eq!((s.daily_buffer_cash, s.total_buffer_cash), (100.0, 1_100.0));
        assert_eq!(s.floor, Some(49_000.0));
        assert_eq!(s.daily_loss_used_pct, 90.0);
        assert!(!evaluate_pre_trade(&r, &h, 150.0).allowed);
        assert!(evaluate_pre_trade(&r, &h, 90.0).allowed);
    }

    #[test]
    fn a_highest_day_typed_in_counts_before_the_app_has_seen_one() {
        let mut r = futures();
        r.custom.as_mut().unwrap().highest_day_end = 51_000.0;
        let h = at(50_500.0, 50_500.0, 50_500.0);
        assert_eq!(evaluate_status(&r, &h).total_buffer_cash, 1_500.0);
        r.custom.as_mut().unwrap().trail_day_end = false;
        assert_eq!(evaluate_status(&r, &h).total_buffer_cash, 2_500.0);
    }

    #[test]
    fn a_limit_left_empty_is_no_limit() {
        let mut r = futures();
        r.custom = Some(CustomLimits {
            total_loss: 2_000.0,
            ..CustomLimits::default()
        });
        r.settle();
        let s = evaluate_status(&r, &at(48_500.0, 48_500.0, 50_000.0));
        assert!(s.daily_buffer_cash.is_infinite());
        assert_eq!((s.total_buffer_cash, s.level), (500.0, GuardLevel::Caution));
        assert_eq!(r.max_daily_loss_pct, 0.0);
    }

    #[test]
    fn limits_that_make_no_sense_are_refused() {
        assert_eq!(futures().check(), Ok(()));
        let bad = |change: fn(&mut PropRuleSet)| {
            let mut r = futures();
            change(&mut r);
            r.check().is_err()
        };
        assert!(bad(|r| r.initial_balance = 0.0));
        assert!(bad(|r| r.custom.as_mut().unwrap().daily_loss = -1.0));
        assert!(bad(|r| r.custom.as_mut().unwrap().total_loss = 60_000.0));
        assert!(bad(|r| r.custom.as_mut().unwrap().total_loss = 0.0));
        assert!(bad(|r| r.custom.as_mut().unwrap().lock_at = Some(100.0)));
        assert!(bad(|r| r.custom = Some(CustomLimits::default())));
        assert!(!bad(|r| {
            r.custom = None;
            r.initial_balance = 0.0;
        }));
    }

    #[test]
    fn an_older_app_keeps_the_limits_it_cannot_see_and_can_still_change_firm() {
        let saved = futures();
        let mut sent = serde_json::to_value(&saved).unwrap();
        for new in ["custom", "day_reset"] {
            sent.as_object_mut().unwrap().remove(new);
        }
        // What it falls back on is about the same.
        assert_eq!(sent["max_daily_loss_pct"], 2.0);
        assert_eq!(sent["max_total_drawdown_pct"], 4.0);
        assert_eq!(sent["drawdown_kind"], "trailing_balance");
        sent["news_blackout_minutes"] = 5.into();
        let kept = PropRuleSet::merged(&saved, &sent).unwrap();
        assert_eq!(
            (kept.custom, kept.news_blackout_minutes),
            (saved.custom.clone(), 5)
        );
        // It typed another percentage: that is the limit it asked for.
        sent["max_daily_loss_pct"] = 1.0.into();
        assert_eq!(PropRuleSet::merged(&saved, &sent).unwrap().custom, None);
        let ftmo = serde_json::to_value(preset("ftmo", 50_000.0)).unwrap();
        let ftmo = PropRuleSet::merged(&saved, &ftmo).unwrap();
        assert_eq!((ftmo.custom, ftmo.max_daily_loss_pct), (None, 5.0));
    }

    #[test]
    fn rules_saved_before_limits_in_money_read_as_they_were() {
        let old = r#"{"enabled":true,"preset_name":"FTMO","initial_balance":100000.0,"max_daily_loss_pct":5.0,"max_total_drawdown_pct":10.0,"drawdown_kind":"static_initial"}"#;
        let r: PropRuleSet = serde_json::from_str(old).unwrap();
        assert_eq!((r.custom.clone(), r.day_reset), (None, DayReset::Utc));
        assert_eq!(r.check(), Ok(()));
        assert!(!serde_json::to_string(&r).unwrap().contains("custom"));
    }
}
