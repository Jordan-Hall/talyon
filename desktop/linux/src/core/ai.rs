//! What the brand's AI said about a market, and the limits it is asked to
//! keep to. It never places anything.

use serde_json::{json, Value};

use super::json::{flag, num, text};
use super::money::{plain, typed};

/// Asked at a press.
pub const QUICK: [&str; 5] = [
    "What is XAUUSD doing right now?",
    "Mark support and resistance on NAS100",
    "What size fits a $1,000 account?",
    "I lost three trades in a row. What should I do?",
    "How do I test a strategy properly?",
];
pub const MODES: [(&str, &str); 3] = [
    ("auto", "Auto (15 minutes)"),
    ("scalp", "Scalp (5 minutes)"),
    ("swing", "Swing (1 hour)"),
];

/// Its view of one market.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub raw: Value,
    pub symbol: String,
    /// None: it says wait.
    pub buy: Option<bool>,
    pub entry: f64,
    pub stop: f64,
    pub target: f64,
    pub rr: f64,
}

impl View {
    pub fn read(v: &Value) -> Option<Self> {
        let symbol = text(v, "symbol");
        (!symbol.is_empty()).then(|| Self {
            symbol,
            buy: match text(v, "action").as_str() {
                "BUY" => Some(true),
                "SELL" => Some(false),
                _ => None,
            },
            entry: num(v, "entry"),
            stop: num(v, "stop_loss"),
            target: num(v, "take_profit"),
            rr: num(v, "rr"),
            raw: v.clone(),
        })
    }

    /// Its call in the app's own words: never colour alone.
    pub fn call(&self) -> &'static str {
        match self.buy {
            Some(true) => "▲ Buy",
            Some(false) => "▼ Sell",
            None => "No buy or sell call",
        }
    }

    pub fn chances(&self) -> String {
        ["p_buy", "p_sell", "p_flat"]
            .map(|k| format!("{:.0}%", num(&self.raw, k) * 100.0))
            .join(" / ")
    }

    /// Whether its own limits let the idea be offered as a trade.
    pub fn allowed(&self) -> bool {
        self.buy.is_some() && flag(&self.raw["discipline"], "allow_execution")
    }
}

pub fn price(v: f64) -> String {
    if !v.is_finite() || v == 0.0 {
        "—".into()
    } else {
        format!(
            "{v:.*}",
            if v >= 500.0 {
                2
            } else if v >= 20.0 {
                3
            } else {
                5
            }
        )
    }
}

/// "Stop: 4010.00. Below the last low": one step of where it would get out.
pub fn step(plan: &Value, label: &str, at: &str, rr: &str, why: &str) -> String {
    let more = if rr.is_empty() {
        String::new()
    } else {
        format!(" ({:.2} R)", num(plan, rr))
    };
    format!(
        "{label}: {}{more}. {}",
        price(num(plan, at)),
        text(plan, why)
    )
}

/// How a model or rule did in the test that lets it make calls.
pub fn tested(v: &Value) -> String {
    let t = text(v, "tested");
    if t.is_empty() {
        t
    } else {
        format!("It {t}.")
    }
}

/// What made a call, and whether it may still make them.
pub fn made_by(v: &Value) -> String {
    let by = match text(v, "made_by").as_str() {
        "rule" => "a rule".to_string(),
        m => m.to_string(),
    };
    if flag(v, "withdrawn") {
        format!("{by}, since withdrawn")
    } else {
        by
    }
}

pub fn way(v: &Value) -> &'static str {
    if matches!(text(v, "side").to_lowercase().as_str(), "buy" | "long") {
        "▲ Buy"
    } else {
        "▼ Sell"
    }
}

fn signed(v: f64, places: usize) -> String {
    let n = format!("{:.places$}", v.abs());
    if n.chars().all(|c| matches!(c, '0' | '.')) {
        n
    } else {
        format!("{}{n}", if v > 0.0 { "+" } else { "−" })
    }
}

/// How the AI's own calls turned out, in figures.
pub fn tally(t: &Value) -> Vec<(&'static str, String)> {
    let some = |key: &str, words: &dyn Fn(f64) -> String| match t[key].as_f64() {
        Some(v) => words(v),
        None => "—".into(),
    };
    vec![
        (
            "Finished",
            format!("{:.0} of {:.0}", num(t, "finished"), num(t, "calls")),
        ),
        (
            "Won / lost",
            format!("{:.0} / {:.0}", num(t, "won"), num(t, "lost")),
        ),
        ("Won", some("win_rate", &|v| format!("{:.0}%", v * 100.0))),
        ("Total", format!("{} R", signed(num(t, "net_r"), 1))),
        (
            "Average call",
            some("average_r", &|v| format!("{} R", signed(v, 2))),
        ),
        (
            "Profit factor",
            some("profit_factor", &|v| format!("{v:.2}")),
        ),
        ("Deepest fall", format!("{:.1} R", num(t, "max_drawdown_r"))),
        (
            "Most losses in a row",
            format!("{:.0}", num(t, "worst_losing_run")),
        ),
    ]
}

/// One of its calls: (what it called, how it ended).
pub fn called(c: &Value) -> (String, String) {
    let ended = match text(c, "state").as_str() {
        "open" => "Still open",
        "target" => "Reached its target",
        "stop" => "Hit its stop",
        "time" => "Ran out of time",
        _ => "Not known: the price feed stopped",
    };
    let result = c["r"]
        .as_f64()
        .map_or(String::new(), |r| format!(": {} R", signed(r, 1)));
    (
        format!("{} {}{result}", way(c), text(c, "symbol")),
        format!(
            "{}. In at {}, stop {}, target {}.{}",
            ended,
            price(num(c, "entry")),
            price(num(c, "stop")),
            price(num(c, "target")),
            if flag(c, "withdrawn") {
                format!(" Called by {}.", made_by(c))
            } else {
                String::new()
            }
        ),
    )
}

/// (key, words, least, most, usual)
pub const LIMITS: [(&str, &str, f64, f64, f64); 7] = [
    ("risk_per_trade_pct", "Risk per trade (%)", 0.1, 3.0, 0.5),
    ("max_daily_loss_pct", "Daily loss cap (%)", 0.5, 10.0, 2.0),
    (
        "max_consecutive_losses",
        "Most losses in a row",
        1.0,
        10.0,
        3.0,
    ),
    ("max_spread_r", "Widest spread (R)", 0.05, 0.5, 0.25),
    ("min_rr", "Least reward for the risk (R)", 1.0, 4.0, 1.25),
    ("current_daily_loss_pct", "Lost today (%)", 0.0, 20.0, 0.0),
    (
        "current_consecutive_losses",
        "Losses in a row now",
        0.0,
        10.0,
        0.0,
    ),
];

/// The limits the AI is asked to keep to. They bind its ideas, not the
/// member's orders.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits([f64; 7]);

impl Default for Limits {
    fn default() -> Self {
        Self(LIMITS.map(|l| l.4))
    }
}

impl Limits {
    pub fn get(&self, key: &str) -> f64 {
        LIMITS
            .iter()
            .position(|l| l.0 == key)
            .map_or(0.0, |i| self.0[i])
    }

    /// An error is why it was not taken.
    pub fn set(&mut self, key: &str, said: &str) -> Result<(), String> {
        let Some(i) = LIMITS.iter().position(|l| l.0 == key) else {
            return Ok(());
        };
        let (_, words, least, most, _) = LIMITS[i];
        let v = typed(said)
            .filter(|v| (least..=most).contains(v))
            .ok_or_else(|| format!("{words}: {} to {}.", plain(least), plain(most)))?;
        if key.contains("consecutive") && v.fract() != 0.0 {
            return Err(format!("{words}: a whole number."));
        }
        self.0[i] = v;
        Ok(())
    }

    pub fn body(&self) -> Value {
        LIMITS
            .iter()
            .zip(self.0)
            .map(|(l, v)| {
                (
                    l.0.to_string(),
                    if l.0.contains("consecutive") {
                        json!(v as i64)
                    } else {
                        json!(v)
                    },
                )
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_unless_it_says_buy_or_sell_and_may() {
        let v = |action: &str, may: bool| {
            View::read(&json!({"symbol": "XAUUSD", "action": action, "p_buy": 0.62, "p_sell": 0.2, "p_flat": 0.18, "discipline": {"allow_execution": may}})).unwrap()
        };
        assert!(
            v("BUY", true).allowed() && !v("BUY", false).allowed() && !v("WAIT", true).allowed()
        );
        assert_eq!(
            (v("SELL", true).call(), v("odd", true).call()),
            ("▼ Sell", "No buy or sell call")
        );
        assert_eq!(v("BUY", true).chances(), "62% / 20% / 18%");
        assert!(View::read(&Value::Null).is_none());
        assert_eq!(
            (price(0.0), price(1.085), price(4010.0)),
            ("—".into(), "1.08500".into(), "4010.00".into())
        );
        assert_eq!(tested(&json!({"unseen_pf": 1.4, "unseen_net_r": 3.21})), "", "old figures are not shown");
        assert_eq!(tested(&json!({"tested": "made +0.1R a trade"})), "It made +0.1R a trade.");
        assert_eq!(made_by(&json!({"made_by": "rule", "withdrawn": true})), "a rule, since withdrawn");
        assert_eq!(
            step(
                &json!({"tp1": 30.0, "tp1_rr": 1.5, "why": "At the high"}),
                "First target",
                "tp1",
                "tp1_rr",
                "why"
            ),
            "First target: 30.000 (1.50 R). At the high"
        );
    }

    #[test]
    fn its_track_record_shows_losses_and_leaves_out_what_is_not_known() {
        let t = tally(
            &json!({"finished": 2, "calls": 3, "won": 0, "lost": 2, "win_rate": 0.0, "net_r": -2.2, "average_r": -1.1, "profit_factor": null, "max_drawdown_r": 2.2, "worst_losing_run": 2}),
        );
        assert_eq!(t[0].1, "2 of 3");
        assert_eq!(
            (t[2].1.as_str(), t[3].1.as_str(), t[5].1.as_str()),
            ("0%", "−2.2 R", "—")
        );
        let (what, how) = called(
            &json!({"side": "sell", "symbol": "GER40", "state": "stop", "r": -1.2, "entry": 20000.0, "stop": 20010.0, "target": 19980.0}),
        );
        assert_eq!(what, "▼ Sell GER40: −1.2 R");
        assert!(how.starts_with("Hit its stop. In at 20000.00"), "{how}");
    }

    #[test]
    fn its_limits_stay_in_range() {
        let mut l = Limits::default();
        assert!(
            l.set("risk_per_trade_pct", "9").is_err()
                && l.set("max_consecutive_losses", "2.5").is_err()
        );
        assert!(l.set("risk_per_trade_pct", "1").is_ok());
        assert_eq!(
            (
                l.get("risk_per_trade_pct"),
                l.body()["risk_per_trade_pct"].as_f64()
            ),
            (1.0, Some(1.0))
        );
        assert_eq!(l.body()["max_consecutive_losses"], json!(3));
    }
}
