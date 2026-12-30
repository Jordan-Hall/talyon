//! Where Nexus v9.2 may answer. Every app, the hub and the engine ask it through here, so
//! they all give the same plain "no".

use crate::evidence::{EvidenceGate, judge};
use crate::nexus_v9::{NexusV9Decision, NexusV9EdgeModel};
use talyon_ai::OhlcvBar;

pub const NOT_COVERED: &str = "No tested model covers this market or timeframe.";

/// The length of these candles in seconds: the shortest step between them, so a weekend or
/// a quiet hour does not count.
pub fn candle_secs<B: OhlcvBar>(bars: &[B]) -> Option<i64> {
    bars.windows(2)
        .rev()
        .take(100)
        .map(|w| w[1].bar_time() - w[0].bar_time())
        .filter(|d| *d > 0)
        .min()
}

fn is_daily(model: &NexusV9EdgeModel) -> bool {
    model.track.trim().eq_ignore_ascii_case("daily")
}

/// The name people see.
pub fn name(model: &NexusV9EdgeModel) -> &'static str {
    if is_daily(model) {
        "Talyon Nexus v9.2 daily"
    } else {
        "Talyon Nexus v9.2 intraday"
    }
}

/// The same test as every other model.
pub fn evidence(model: &NexusV9EdgeModel) -> EvidenceGate {
    let e = model
        .evidence
        .as_ref()
        .and_then(|e| serde_json::from_value(e.clone()).ok());
    judge(e.as_ref())
}

/// Runs Nexus v9.2 inference (both daily and intraday tracks) unless an attached evidence record fails.
pub fn decide<B: OhlcvBar>(
    model: &NexusV9EdgeModel,
    symbol: &str,
    bars: &[B],
    cost_atr: Option<f64>,
    spread: Option<f64>,
) -> Result<NexusV9Decision, String> {
    if !evidence(model).pass {
        return Err(NOT_COVERED.into());
    }
    let mut d = model.decide_bars(symbol, bars, cost_atr, spread)?;
    d.model_name = name(model).into();
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Bar;

    fn bars(step: i64) -> Vec<Bar> {
        (0..90)
            .map(|i| {
                let c = 1.1 + (i as f64 * 0.3).sin() * 0.002;
                // A weekend in the middle.
                let gap = if i >= 45 { 172_800 } else { 0 };
                Bar {
                    time: 1_730_000_000 + i * step + gap,
                    open: c,
                    high: c + 0.001,
                    low: c - 0.001,
                    close: c,
                    volume: 100.0,
                }
            })
            .collect()
    }

    fn shipped(track: &str) -> NexusV9EdgeModel {
        NexusV9EdgeModel::load_installed(track).expect("bundled model")
    }

    fn proven(track: &str) -> NexusV9EdgeModel {
        NexusV9EdgeModel {
            evidence: Some(serde_json::to_value(crate::evidence::passing()).unwrap()),
            ..shipped(track)
        }
    }

    #[test]
    fn the_intraday_model_runs_with_plain_name() {
        let m = shipped("intraday");
        let b = bars(3_600);
        let d = decide(&m, "EURUSD", &b, None, None).expect("intraday decision");
        assert_eq!(d.model_name, "Talyon Nexus v9.2 intraday");
        assert_eq!(d.probs.len(), 3);
    }

    #[test]
    fn the_daily_model_runs_and_rejects_explicit_failing_evidence() {
        let b = bars(86_400);
        let d0 = decide(&shipped("daily"), "EURUSD", &b, None, None).expect("bundled daily runs");
        assert_eq!(d0.model_name, "Talyon Nexus v9.2 daily");
        let m = proven("daily");
        let d = decide(&m, "EURUSD", &b, None, None).unwrap();
        let before = m.decide_bars("EURUSD", &b, None, None).unwrap();
        assert_eq!((d.action, d.probs), (before.action, before.probs));
        assert_eq!(d.model_name, "Talyon Nexus v9.2 daily");
        let bad = NexusV9EdgeModel {
            evidence: Some(serde_json::json!({})),
            ..shipped("daily")
        };
        assert_eq!(
            decide(&bad, "EURUSD", &b, None, None).unwrap_err(),
            NOT_COVERED
        );
    }

    #[test]
    fn candle_length_ignores_weekends() {
        assert_eq!(candle_secs(&bars(3_600)), Some(3_600));
        assert_eq!(candle_secs(&bars(3_600)[..1]), None);
    }
}
