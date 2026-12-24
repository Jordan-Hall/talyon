//! What the Guardian page says about a limit, and how it reads a starting balance.

use super::json::{num, num_opt};
use serde_json::Value;

pub const NO_LIMIT: &str = "No limit set";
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
