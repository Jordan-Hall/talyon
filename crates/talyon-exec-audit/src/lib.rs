//! Pure execution latency, signed slippage, and per-broker fill-quality scorecard.

pub mod flight_recorder;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionSample {
    pub broker: String,
    pub symbol: String,
    pub is_buy: bool,
    pub volume: f64,
    pub intent_ms: i64,
    pub send_ms: i64,
    pub ack_ms: Option<i64>,
    pub fill_ms: Option<i64>,
    /// 0 when no price was known at the moment of sending.
    pub requested_price: f64,
    /// None when the broker did not say.
    pub fill_price: Option<f64>,
    pub pip_size: f64,
    pub pip_value_per_lot: f64,
    pub rejected: bool,
    /// The quote at the moment of sending. Missing from samples saved before it was kept.
    #[serde(default)]
    pub bid: Option<f64>,
    #[serde(default)]
    pub ask: Option<f64>,
    #[serde(default)]
    pub quote_age_ms: Option<i64>,
}

impl ExecutionSample {
    /// Slippage in pips, when both the price asked for and the price given are known.
    pub fn slippage_pips(&self) -> Option<f64> {
        let known = |p: f64| p.is_finite() && p > 0.0;
        let fill = self.fill_price.filter(|p| known(*p))?;
        (!self.rejected && known(self.requested_price) && self.pip_size > 0.0)
            .then(|| signed_slippage_pips(self.is_buy, self.requested_price, fill, self.pip_size))
    }
}

/// How an order left with the broker was filled: a waiting order, or a stop or target on a trade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedFill {
    /// "pending", "stop" or "target".
    pub kind: String,
    /// The trade a waiting order became, or the deal that closed one. A fill is kept once.
    pub ticket: i64,
    pub broker: String,
    pub symbol: String,
    /// The side of the fill itself: a buy's stop sells.
    pub is_buy: bool,
    pub volume: f64,
    /// The price it was set at, and the price it got.
    pub asked: f64,
    pub filled: f64,
    pub at: i64,
}

impl PlannedFill {
    /// In price: positive is better than asked.
    pub fn better_by(&self) -> f64 {
        if self.is_buy {
            self.asked - self.filled
        } else {
            self.filled - self.asked
        }
    }
}

/// The stop or target a broker names in a closing deal's comment: "[sl 2625.00]", "[tp 2640.00]".
pub fn named_in(comment: &str) -> Option<(&'static str, f64)> {
    let c = comment.to_ascii_lowercase();
    [("sl", "stop"), ("tp", "target")]
        .into_iter()
        .find_map(|(tag, kind)| {
            let after = c.split_once(&format!("[{tag} "))?.1;
            let price: f64 = after.split(']').next()?.trim().parse().ok()?;
            (price.is_finite() && price > 0.0).then_some((kind, price))
        })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrokerScorecard {
    pub broker: String,
    pub symbol: String,
    pub total_orders: usize,
    pub filled_orders: usize,
    /// The filled orders whose slippage is known. The slippage figures cover only these,
    /// and mean nothing when it is 0.
    pub priced_fills: usize,
    pub reject_rate_pct: f64,
    pub median_fill_ms: f64,
    pub p95_fill_ms: f64,
    /// Positive = favourable price improvement, Negative = adverse slippage.
    pub avg_slippage_pips: f64,
    pub total_slippage_cash: f64,
    pub positive_slippage_pct: f64,
}

/// Signed slippage in pips: positive means filled BETTER than requested.
pub fn signed_slippage_pips(is_buy: bool, requested: f64, filled: f64, pip_size: f64) -> f64 {
    if !requested.is_finite() || !filled.is_finite() || pip_size <= 0.0 {
        return 0.0;
    }
    let diff = if is_buy {
        requested - filled
    } else {
        filled - requested
    };
    diff / pip_size
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p.clamp(0.0, 1.0)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

pub fn scorecards(samples: &[ExecutionSample]) -> Vec<BrokerScorecard> {
    let mut groups: BTreeMap<(String, String), Vec<&ExecutionSample>> = BTreeMap::new();
    for s in samples {
        groups
            .entry((s.broker.clone(), s.symbol.clone()))
            .or_default()
            .push(s);
    }
    groups
        .into_iter()
        .map(|((broker, symbol), rows)| {
            let total = rows.len();
            let rejected = rows.iter().filter(|r| r.rejected).count();
            let mut latencies = Vec::new();
            let mut slip_pips = Vec::new();
            let mut slip_cash = 0.0;
            let mut pos_slip = 0usize;
            for r in &rows {
                if r.rejected {
                    continue;
                }
                if let Some(fms) = r.fill_ms {
                    latencies.push((fms - r.intent_ms).max(0) as f64);
                }
                if let Some(sp) = r.slippage_pips() {
                    slip_pips.push(sp);
                    slip_cash += sp * r.pip_value_per_lot * r.volume;
                    if sp > 1e-6 {
                        pos_slip += 1;
                    }
                }
            }
            latencies.sort_by(f64::total_cmp);
            let priced = slip_pips.len();
            BrokerScorecard {
                broker,
                symbol,
                total_orders: total,
                filled_orders: total - rejected,
                priced_fills: priced,
                reject_rate_pct: if total > 0 {
                    rejected as f64 / total as f64 * 100.0
                } else {
                    0.0
                },
                median_fill_ms: percentile(&latencies, 0.50),
                p95_fill_ms: percentile(&latencies, 0.95),
                avg_slippage_pips: if priced > 0 {
                    slip_pips.iter().sum::<f64>() / priced as f64
                } else {
                    0.0
                },
                total_slippage_cash: slip_cash,
                positive_slippage_pct: if priced > 0 {
                    pos_slip as f64 / priced as f64 * 100.0
                } else {
                    0.0
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_slippage_distinguishes_improvement_from_adverse_fill() {
        // Buy requested 3600.00, filled 3600.30 => -3.0 pips adverse
        assert!((signed_slippage_pips(true, 3600.0, 3600.3, 0.1) - (-3.0)).abs() < 1e-9);
        // Sell requested 3600.00, filled 3600.20 => +2.0 pips improvement
        assert!((signed_slippage_pips(false, 3600.0, 3600.2, 0.1) - 2.0).abs() < 1e-9);
    }

    /// Saved before the quote was kept: a buy at 3,600.0 filled at 3,600.3.
    const OLD: &str = r#"{"broker":"B","symbol":"XAUUSD","is_buy":true,"volume":1.0,"intent_ms":0,"send_ms":0,"ack_ms":40,"fill_ms":40,"requested_price":3600.0,"fill_price":3600.3,"pip_size":0.1,"pip_value_per_lot":10.0,"rejected":false}"#;

    #[test]
    fn unknown_prices_are_left_out_of_slippage_and_still_count_as_filled() {
        let known: ExecutionSample = serde_json::from_str(OLD).unwrap();
        assert_eq!(
            (known.bid, known.ask, known.quote_age_ms),
            (None, None, None)
        );
        let no_fill_price = ExecutionSample {
            fill_price: None,
            ..known.clone()
        };
        let no_tick = ExecutionSample {
            requested_price: 0.0,
            ..known.clone()
        };
        let refused = ExecutionSample {
            rejected: true,
            fill_price: None,
            fill_ms: None,
            ..known.clone()
        };
        let card = &scorecards(&[known, no_fill_price.clone(), no_tick, refused])[0];
        assert_eq!(
            (card.total_orders, card.filled_orders, card.priced_fills),
            (4, 3, 1)
        );
        assert!(
            (card.avg_slippage_pips + 3.0).abs() < 1e-9
                && (card.total_slippage_cash + 30.0).abs() < 1e-9,
            "{card:?}"
        );
        let card = &scorecards(&[no_fill_price])[0];
        assert_eq!(
            (
                card.filled_orders,
                card.priced_fills,
                card.avg_slippage_pips
            ),
            (1, 0, 0.0)
        );
    }

    #[test]
    fn a_stop_is_read_from_the_brokers_own_words() {
        assert_eq!(named_in("[sl 2625.00]"), Some(("stop", 2625.0)));
        assert_eq!(named_in("London [TP 1.08250]"), Some(("target", 1.0825)));
        for no in ["", "sl 2625", "[sl ]", "[sl x]", "[so 50%]", "closed"] {
            assert_eq!(named_in(no), None, "{no}");
        }
        let sold = PlannedFill {
            kind: "stop".into(),
            ticket: 1,
            broker: String::new(),
            symbol: "XAUUSD".into(),
            is_buy: false,
            volume: 0.1,
            asked: 2625.0,
            filled: 2624.4,
            at: 0,
        };
        assert!((sold.better_by() + 0.6).abs() < 1e-9);
    }
}
