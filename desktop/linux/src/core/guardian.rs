//! What the Guardian page says about a limit, and how it reads a starting balance.

use super::json::{flag, num, num_opt, text};
use serde_json::{json, Value};

pub const NO_LIMIT: &str = "No limit set";
pub const MOVES: &str = "Money paid in or out moves these limits by the same amount, because most firms measure from a fixed balance. Your own percentage rules keep their percentage instead.";
pub const START_HELP: &str =
    "The balance the firm gave you, not today’s. The limits are worked out from it.";

/// "40.0%, £600.00 left", or that there is no such limit: then the engine sends no amount.
pub fn used_words(status: &Value, used: &str, left: &str, money: impl Fn(f64) -> String) -> String {
    num_opt(status, left).map_or(NO_LIMIT.into(), |room| {
        format!("{:.1}%, {} left", num(status, used), money(room))
    })
}

/// A typed balance, with or without thousands commas; nothing unless it is above zero.
pub fn balance(typed: &str) -> Option<f64> {
    let t = typed.replace(',', "");
    let t = t.trim();
    t.chars()
        .all(|c| c.is_ascii_digit() || c == '.')
        .then(|| t.parse::<f64>().ok())
        .flatten()
        .filter(|v| v.is_finite() && *v > 0.0)
}

pub fn saved(rules: &Value) -> String {
    num_opt(rules, "initial_balance")
        .filter(|v| *v > 0.0)
        .map_or(String::new(), |v| format!("{v:.2}"))
}

/// When a firm's day starts, as the engine names it.
pub const RESETS: [(&str, &str); 4] = [
    ("utc", "Midnight UTC"),
    ("chicago", "5 pm in Chicago (US futures firms)"),
    ("broker", "Midnight on the MT5 server (5 pm in New York)"),
    ("prague", "Midnight in Prague"),
];

pub const START: &str = "Starting balance of the account";
pub const DAILY: &str = "Most you may lose in a day";
pub const TOTAL: &str = "Most the account may fall in total";
pub const LOCK: &str = "It stops moving up at (empty: never)";
pub const HIGH: &str = "Highest balance a day has ended on so far";
pub const BEST: &str = "Best day at most (% of the profit)";

/// A firm's limits typed in as money. Nothing is filled in for the trader.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnLimits {
    pub start: String,
    pub daily: String,
    pub total: String,
    pub trail: bool,
    pub lock: String,
    pub high: String,
    pub best: String,
    pub reset: String,
}

impl OwnLimits {
    pub fn of(rules: &Value) -> OwnLimits {
        let (on, old) = (flag(rules, "enabled"), &rules["custom"]);
        let own = on && old.is_object();
        let say = |yes: bool, v: &Value, key: &str| {
            num_opt(v, key)
                .filter(|v| yes && *v > 0.0)
                .map_or(String::new(), short)
        };
        OwnLimits {
            start: say(on, rules, "initial_balance"),
            daily: say(own, old, "daily_loss"),
            total: say(own, old, "total_loss"),
            trail: own && flag(old, "trail_day_end"),
            lock: say(own, old, "lock_at"),
            high: say(own, old, "highest_day_end"),
            best: say(own, rules, "consistency_cap_pct"),
            reset: Some(text(rules, "day_reset"))
                .filter(|r| own && !r.is_empty())
                .unwrap_or("utc".into()),
        }
    }

    /// What to send, or why not.
    pub fn build(&self, rules: &Value) -> Result<Value, String> {
        let n = |typed: &str, words: &str| match typed.trim() {
            "" => Ok(0.0),
            // A typed nought is "no limit" too.
            t if t.chars().all(|c| c == '0' || c == '.') && t.contains('0') => Ok(0.0),
            t => balance(t).ok_or(format!("{words}: use numbers only.")),
        };
        let start = n(&self.start, START)?;
        let (daily, total) = (n(&self.daily, DAILY)?, n(&self.total, TOTAL)?);
        let (lock, high) = if self.trail {
            (n(&self.lock, LOCK)?, n(&self.high, HIGH)?)
        } else {
            (0.0, 0.0)
        };
        let best = n(&self.best, BEST)?;
        if start <= 0.0 {
            return Err("Enter the starting balance of the account.".into());
        }
        let own = flag(rules, "enabled") && rules["custom"].is_object();
        let kept = |key: &str| if own { rules[key].clone() } else { json!(0) };
        Ok(json!({
            "enabled": true, "preset_name": "Custom", "initial_balance": start,
            // The engine works these out from the money, for older apps.
            "max_daily_loss_pct": 0.0, "max_total_drawdown_pct": 0.0, "drawdown_kind": "static_initial",
            "max_trade_risk_pct": kept("max_trade_risk_pct"), "max_open_risk_pct": kept("max_open_risk_pct"),
            "news_blackout_minutes": kept("news_blackout_minutes"),
            "consistency_cap_pct": best,
            "blocked_utc_hours": rules.get("blocked_utc_hours").filter(|v| v.is_array()).cloned().unwrap_or(json!([])),
            "hard_block": rules["hard_block"].as_bool().unwrap_or(true),
            "day_reset": self.reset,
            "custom": {
                "daily_loss": daily, "total_loss": total, "trail_day_end": self.trail,
                "lock_at": (lock > 0.0).then_some(lock), "highest_day_end": high,
            },
        }))
    }
}

/// A number as it would be typed: no more than two decimals, none that say nothing.
fn short(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// How much of the profit came from the best day. A warning only: it never stops a trade.
pub fn best_day_words(b: &Value, money: impl Fn(f64) -> String) -> Option<String> {
    if !b.is_object() {
        return None;
    }
    let cap = short(num(b, "cap_pct"));
    let Some(share) = num_opt(b, "share_pct") else {
        return Some(format!(
            "Best day: no profit to compare it with yet. The most allowed is {cap}% of the profit."
        ));
    };
    let said = format!(
        "Best day: {}, {share:.0}% of the {} profit",
        money(num(b, "best")),
        money(num(b, "total"))
    );
    Some(if flag(b, "within") {
        format!("✓ {said}. The most allowed is {cap}%.")
    } else {
        format!("▲ {said}, above the {cap}% allowed. {} more profit on other days would bring it within.", money(num(b, "needed")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_firms_limits_are_sent_as_typed_with_nothing_filled_in() {
        let off = json!({"enabled": false, "blocked_utc_hours": [3], "hard_block": false});
        let empty = OwnLimits::of(&off);
        assert_eq!(
            (empty.start.as_str(), empty.best.as_str(), empty.trail),
            ("", "", false)
        );
        assert!(empty.build(&off).is_err());
        let mine = OwnLimits {
            start: "50,000".into(),
            daily: "1000".into(),
            total: "2000".into(),
            trail: true,
            lock: "50000".into(),
            reset: "chicago".into(),
            ..empty.clone()
        };
        let sent = mine.build(&off).unwrap();
        assert_eq!(
            sent["custom"],
            json!({"daily_loss": 1000.0, "total_loss": 2000.0, "trail_day_end": true, "lock_at": 50000.0, "highest_day_end": 0.0})
        );
        assert_eq!(
            (&sent["blocked_utc_hours"], &sent["hard_block"]),
            (&json!([3]), &json!(false))
        );
        assert_eq!(
            (
                num(&sent, "max_trade_risk_pct"),
                num(&sent, "consistency_cap_pct")
            ),
            (0.0, 0.0)
        );
        assert_eq!(
            OwnLimits::of(&sent),
            OwnLimits {
                start: "50000".into(),
                ..mine.clone()
            }
        );
        // A floor that does not move has nowhere to stop.
        let still = OwnLimits {
            trail: false,
            ..mine.clone()
        }
        .build(&off)
        .unwrap();
        assert_eq!(still["custom"]["lock_at"], Value::Null);
        assert!(OwnLimits {
            daily: "0".into(),
            ..mine.clone()
        }
        .build(&off)
        .is_ok());
        for bad in ["ten", "-5", "1e9", "."] {
            assert!(
                OwnLimits {
                    daily: bad.into(),
                    ..mine.clone()
                }
                .build(&off)
                .is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_best_day_is_said_plainly() {
        let pounds = |v: f64| format!("£{v:.0}");
        assert_eq!(best_day_words(&Value::Null, pounds), None);
        assert_eq!(
            best_day_words(&json!({"cap_pct": 40, "share_pct": null}), pounds).unwrap(),
            "Best day: no profit to compare it with yet. The most allowed is 40% of the profit."
        );
        assert_eq!(best_day_words(&json!({"best": 600, "total": 1000, "share_pct": 60, "cap_pct": 40, "within": false, "needed": 500}), pounds).unwrap(),
            "▲ Best day: £600, 60% of the £1000 profit, above the 40% allowed. £500 more profit on other days would bring it within.");
    }

    #[test]
    fn a_limit_that_is_off_says_so_instead_of_an_amount() {
        let s = json!({"d": 40, "dl": 600, "t": 0, "tl": null, "f": 100, "fl": 0});
        let pounds = |v: f64| format!("£{v:.0}");
        assert_eq!(used_words(&s, "d", "dl", pounds), "40.0%, £600 left");
        assert_eq!(used_words(&s, "t", "tl", pounds), NO_LIMIT);
        assert_eq!(used_words(&s, "f", "fl", pounds), "100.0%, £0 left");
    }

    #[test]
    fn a_starting_balance_is_a_number_above_zero() {
        assert_eq!(balance("100,000"), Some(100_000.0));
        assert_eq!(balance(" 5000.50 "), Some(5_000.5));
        for bad in ["0", "-5", "", "ten", "1e9", "inf", "."] {
            assert_eq!(balance(bad), None, "{bad}");
        }
        assert_eq!(saved(&json!({"initial_balance": 0})), "");
        assert_eq!(saved(&json!({"initial_balance": 100_000})), "100000.00");
    }
}
