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
    pub requested_price: f64,
    pub fill_price: Option<f64>,
    pub pip_size: f64,
    pub pip_value_per_lot: f64,
    pub rejected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrokerScorecard {
    pub broker: String,
    pub symbol: String,
    pub total_orders: usize,
    pub filled_orders: usize,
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
                if let Some(fp) = r.fill_price {
                    let sp = signed_slippage_pips(r.is_buy, r.requested_price, fp, r.pip_size);
                    slip_pips.push(sp);
                    slip_cash += sp * r.pip_value_per_lot * r.volume;
                    if sp > 1e-6 {
                        pos_slip += 1;
                    }
                }
            }
            latencies.sort_by(f64::total_cmp);
            let filled = slip_pips.len();
            BrokerScorecard {
                broker,
                symbol,
                total_orders: total,
                filled_orders: filled,
                reject_rate_pct: if total > 0 {
                    rejected as f64 / total as f64 * 100.0
                } else {
                    0.0
                },
                median_fill_ms: percentile(&latencies, 0.50),
                p95_fill_ms: percentile(&latencies, 0.95),
                avg_slippage_pips: if filled > 0 {
                    slip_pips.iter().sum::<f64>() / filled as f64
                } else {
                    0.0
                },
                total_slippage_cash: slip_cash,
                positive_slippage_pct: if filled > 0 {
                    pos_slip as f64 / filled as f64 * 100.0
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
}
