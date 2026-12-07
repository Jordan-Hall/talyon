//! Smart Reversal Protection (`ReversalGuard`) for open trades.
//!
//! Watches closed candles (`M5`, `M15`, `M30`, `H1`) once an open trade is in
//! profit (`current_r >= min_profit_r`). When a clear opposite reversal candle
//! closes (opposite Engulfing, Pin Bar / rejection wick, or strong opposite
//! displacement close), it either:
//! - alerts the trader with exact profit-lock copy (`Alert` — safe default),
//! - tightens the stop behind the reversal candle (`TightenSl`),
//! - takes a partial close + breakeven (`TakePartial`), or
//! - closes the position at market (`AutoClose`, only when armed).
//!
//! Works uniformly across Strategies, Signal Channels, and Manual trades, and
//! can be toggled ON/OFF or customized live per single open trade at any time.

use serde::{Deserialize, Serialize};

use crate::model::{Bar, Position, Side};
use crate::timeframe::Timeframe;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReversalAction {
    /// Push a rich take-profit alert with exact R and market price (no auto-close).
    #[default]
    Alert,
    /// Move stop loss just behind the reversal candle to lock in profit.
    TightenSl,
    /// Close `partial_fraction` of the position and protect the rest.
    TakePartial,
    /// Close the full position at market automatically (only while armed).
    AutoClose,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReversalGuardRule {
    pub enabled: bool,
    /// Minimum open profit in R before reversal protection arms (default 1.0R).
    pub min_profit_r: f64,
    /// Closed-candle timeframe watched: "M5", "M15", "M30", or "H1".
    pub timeframe: String,
    /// Detect opposite engulfing candle (bearish engulfing on Buy, bullish on Sell).
    pub engulfing: bool,
    /// Detect opposite rejection pin bar (shooting star on Buy, hammer on Sell).
    pub pin_bar: bool,
    /// Detect strong opposite displacement close (body >= 70% of range).
    pub strong_close: bool,
    /// What happens when triggered.
    pub action: ReversalAction,
    /// Share to close when `action == TakePartial` (0.1..=0.9, default 0.5).
    pub partial_fraction: f64,
}

impl Default for ReversalGuardRule {
    fn default() -> Self {
        Self {
            enabled: false,
            min_profit_r: 1.0,
            timeframe: "M15".into(),
            engulfing: true,
            pin_bar: true,
            strong_close: false,
            action: ReversalAction::Alert,
            partial_fraction: 0.5,
        }
    }
}

impl ReversalGuardRule {
    pub fn validate(&self) -> Result<(), String> {
        if !self.min_profit_r.is_finite() || self.min_profit_r < 0.0 || self.min_profit_r > 20.0 {
            return Err("min_profit_r must be between 0 and 20".into());
        }
        let tf = self.timeframe.trim().to_ascii_uppercase();
        if !matches!(tf.as_str(), "M5" | "M15" | "M30" | "H1") {
            return Err("timeframe must be M5, M15, M30, or H1".into());
        }
        if !self.partial_fraction.is_finite()
            || self.partial_fraction < 0.1
            || self.partial_fraction > 0.9
        {
            return Err("partial_fraction must be between 0.1 and 0.9".into());
        }
        Ok(())
    }

    pub fn parsed_tf(&self) -> Timeframe {
        match self.timeframe.trim().to_ascii_uppercase().as_str() {
            "M5" => Timeframe::M5,
            "M30" => Timeframe::M30,
            "H1" => Timeframe::H1,
            _ => Timeframe::M15,
        }
    }

    pub fn tf_label(&self) -> &'static str {
        match self.parsed_tf() {
            Timeframe::M5 => "5M",
            Timeframe::M30 => "30M",
            Timeframe::H1 => "1H",
            _ => "15M",
        }
    }
}

/// Persisted per-ticket override so a single trade can toggle ReversalGuard ON/OFF
/// or change its settings at any point while open, surviving restarts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReversalRecord {
    pub ticket: i64,
    pub symbol: String,
    pub side: Side,
    pub entry: f64,
    pub risk: f64,
    pub rule: ReversalGuardRule,
}

impl ReversalRecord {
    pub fn matches(&self, p: &Position) -> bool {
        self.ticket == p.ticket
            && self.symbol == p.symbol
            && self.side == p.side
            && (self.entry - p.price_open).abs() < 1e-9
    }
}

/// What the UI reads for one open position's reversal guard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeReversalGuardStatus {
    pub ticket: i64,
    /// Per-trade override if set; `None` means inheriting strategy/channel/account rule.
    #[serde(rename = "override")]
    pub rule_override: Option<ReversalGuardRule>,
    /// The effective rule currently active for this ticket.
    pub effective: ReversalGuardRule,
    /// Where `effective` came from: "trade", "strategy", "channel", or "account".
    pub source: String,
    /// Last closed candle timestamp (unix seconds) that triggered on this ticket.
    pub last_fired_bar_time: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReversalTrigger {
    pub pattern: &'static str,
    pub timeframe: &'static str,
    pub bar_time: i64,
    pub current_r: f64,
    pub market_price: f64,
    pub tighten_sl: f64,
    pub title: String,
    pub body: String,
}

/// Checks whether the newest closed candle (`last`, preceded by `prev`) forms a
/// reversal pattern *against* `side`.
pub fn detect_opposite_pattern(
    rule: &ReversalGuardRule,
    side: Side,
    prev: &Bar,
    last: &Bar,
) -> Option<&'static str> {
    let range = last.high - last.low;
    if !(range > 0.0) {
        return None;
    }
    let body = (last.close - last.open).abs();
    let prev_body = (prev.close - prev.open).abs();
    let against = match side {
        Side::Buy => last.close < last.open,
        Side::Sell => last.close > last.open,
    };
    if !against {
        return None;
    }

    // 1. Opposite Engulfing: last candle closes against the trade and its body
    //    fully engulfs the prior bar's body (with meaningful body size).
    if rule.engulfing && body >= range * 0.45 && prev_body > 0.0 {
        let last_hi = last.open.max(last.close);
        let last_lo = last.open.min(last.close);
        let prev_hi = prev.open.max(prev.close);
        let prev_lo = prev.open.min(prev.close);
        let prev_with_trend = match side {
            Side::Buy => prev.close >= prev.open,
            Side::Sell => prev.close <= prev.open,
        };
        if prev_with_trend && last_hi >= prev_hi && last_lo <= prev_lo && body > prev_body {
            return Some(if side == Side::Buy {
                "bearish engulfing"
            } else {
                "bullish engulfing"
            });
        }
    }

    // 2. Opposite Pin Bar / Rejection Wick: long wick pushing in trade direction
    //    and rejected sharply back against the trade.
    if rule.pin_bar {
        let reject_wick = match side {
            Side::Buy => last.high - last.open.max(last.close),
            Side::Sell => last.open.min(last.close) - last.low,
        };
        let tail_wick = match side {
            Side::Buy => last.open.min(last.close) - last.low,
            Side::Sell => last.high - last.open.max(last.close),
        };
        if reject_wick >= range * 0.55 && reject_wick >= body * 2.0 && tail_wick <= range * 0.25 {
            return Some(if side == Side::Buy {
                "bearish rejection pin bar"
            } else {
                "bullish rejection pin bar"
            });
        }
    }

    // 3. Strong Opposite Close: large decisive candle closing near its extreme against the trade.
    if rule.strong_close && body >= range * 0.72 {
        let close_near_extreme = match side {
            Side::Buy => (last.close - last.low) <= range * 0.15,
            Side::Sell => (last.high - last.close) <= range * 0.15,
        };
        if close_near_extreme {
            return Some(if side == Side::Buy {
                "strong bearish close"
            } else {
                "strong bullish close"
            });
        }
    }

    None
}

/// Evaluates whether an open position should trigger Smart Reversal Protection
/// on the latest *closed* bar of `rule.timeframe`.
pub fn evaluate(
    rule: &ReversalGuardRule,
    symbol: &str,
    side: Side,
    entry: f64,
    risk: f64,
    opened_s: i64,
    last_fired_bar_time: i64,
    bid: f64,
    ask: f64,
    digits: u32,
    bars: &[Bar],
    now_s: i64,
) -> Option<ReversalTrigger> {
    if !rule.enabled || !(risk > 0.0) || !(entry > 0.0) {
        return None;
    }
    let market_price = if side == Side::Buy { bid } else { ask };
    if !(market_price > 0.0) {
        return None;
    }
    let favourable = if side == Side::Buy {
        market_price - entry
    } else {
        entry - market_price
    };
    let current_r = favourable / risk;
    if current_r < rule.min_profit_r {
        return None;
    }

    let tf_secs = rule.parsed_tf().seconds();
    // Pick the two newest fully closed bars (`bar.time + tf_secs <= now_s`).
    let mut closed = bars.iter().rev().filter(|b| b.time + tf_secs <= now_s);
    let last = closed.next()?;
    let prev = closed.next()?;
    // Only evaluate candles that closed *after* the trade opened and have not already fired.
    if last.time + tf_secs <= opened_s || last.time <= last_fired_bar_time {
        return None;
    }

    let pattern = detect_opposite_pattern(rule, side, prev, last)?;
    let tf_lbl = rule.tf_label();
    let side_word = if side == Side::Buy { "buy" } else { "sell" };
    let dp = digits.min(6) as usize;
    let tighten_sl = match side {
        Side::Buy => last.low.max(entry),
        Side::Sell => last.high.min(entry),
    };
    let title = format!("Take profit · {symbol} {side_word}");
    let body = format!(
        "The trade is +{current_r:.2}R in profit, but a {pattern} {tf_lbl} candle just closed, a common sign the move is reversing. Close at the market (about {market_price:.dp$}) to lock in +{current_r:.2}R.",
    );
    Some(ReversalTrigger {
        pattern,
        timeframe: tf_lbl,
        bar_time: last.time,
        current_r,
        market_price,
        tighten_sl,
        title,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(time: i64, open: f64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            time,
            open,
            high,
            low,
            close,
            volume: 100.0,
        }
    }

    #[test]
    fn bearish_engulfing_in_profit_fires_once_with_clear_copy() {
        let rule = ReversalGuardRule {
            enabled: true,
            min_profit_r: 1.5,
            timeframe: "M15".into(),
            engulfing: true,
            pin_bar: true,
            strong_close: false,
            action: ReversalAction::Alert,
            partial_fraction: 0.5,
        };
        // Buy XAUUSD at 3629.0, SL 3619.0 (risk = 10.0), bid now 3643.99 (+1.499R -> let's use 3644.1 = +1.51R)
        let bars = vec![
            bar(1_700_000_000, 3642.0, 3646.0, 3641.5, 3645.5), // bullish prior candle
            bar(1_700_000_900, 3645.8, 3646.2, 3640.5, 3641.0), // bearish engulfing candle
        ];
        let trig = evaluate(
            &rule,
            "XAUUSD",
            Side::Buy,
            3629.0,
            10.0,
            1_699_999_000,
            0,
            3644.10,
            3644.30,
            2,
            &bars,
            1_700_001_800,
        )
        .expect("should trigger");
        assert_eq!(trig.pattern, "bearish engulfing");
        assert_eq!(trig.timeframe, "15M");
        assert!(trig.title.contains("XAUUSD buy"));
        assert!(trig.body.contains("bearish engulfing 15M"));
        assert!(trig.body.contains("3644.10"));

        // Same bar must not fire twice.
        let again = evaluate(
            &rule,
            "XAUUSD",
            Side::Buy,
            3629.0,
            10.0,
            1_699_999_000,
            trig.bar_time,
            3644.10,
            3644.30,
            2,
            &bars,
            1_700_002_000,
        );
        assert!(again.is_none());

        // Below min_profit_r must not fire.
        let early = evaluate(
            &rule,
            "XAUUSD",
            Side::Buy,
            3629.0,
            10.0,
            1_699_999_000,
            0,
            3635.0,
            3635.2,
            2,
            &bars,
            1_700_001_800,
        );
        assert!(early.is_none());
    }

    #[test]
    fn bullish_pin_bar_triggers_on_profitable_sell() {
        let rule = ReversalGuardRule {
            enabled: true,
            min_profit_r: 1.0,
            timeframe: "M15".into(),
            ..Default::default()
        };
        let bars = vec![
            bar(1_700_000_000, 3620.0, 3621.0, 3614.0, 3615.0),
            bar(1_700_000_900, 3614.5, 3616.5, 3606.0, 3616.0), // long lower rejection wick -> bullish pin bar
        ];
        let trig = evaluate(
            &rule,
            "XAUUSD",
            Side::Sell,
            3630.0,
            10.0,
            1_699_999_000,
            0,
            3615.8,
            3616.0,
            2,
            &bars,
            1_700_001_800,
        )
        .expect("should trigger");
        assert_eq!(trig.pattern, "bullish rejection pin bar");
    }
}
