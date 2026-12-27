//! Where Nexus v9.2 may answer. Every app, the hub and the engine ask it through here, so
//! they all give the same plain "no".

use crate::market_models::{EvidenceGate, evidence_gate};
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

/// The same test as every other model. A file with no unseen results does not pass.
pub fn evidence(model: &NexusV9EdgeModel) -> EvidenceGate {
    if model.unseen_calls == 0 {
        return EvidenceGate {
            pass: false,
            status: "research",
            reason: "has no recorded results on unseen data".into(),
        };
    }
    evidence_gate(
        model.unseen_calls,
        model.unseen_pf,
        model.unseen_net_r,
        &model.unseen_months_pos,
        None,
    )
}

/// The daily model's answer. The intraday one has none on any market or timeframe: on every
/// hourly candle from 2021 to 2026 it lost 468R on the four currency pairs it learned from.
pub fn decide<B: OhlcvBar>(
    model: &NexusV9EdgeModel,
    symbol: &str,
    bars: &[B],
    cost_atr: Option<f64>,
    spread: Option<f64>,
) -> Result<NexusV9Decision, String> {
    if !is_daily(model) {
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
                Bar { time: 1_730_000_000 + i * step + gap, open: c, high: c + 0.001, low: c - 0.001, close: c, volume: 100.0 }
            })
            .collect()
    }

    fn shipped(track: &str) -> NexusV9EdgeModel {
        NexusV9EdgeModel::load_installed(track).expect("bundled model")
    }

    #[test]
    fn the_intraday_model_makes_no_call_anywhere() {
        // Not even with good results written in its file.
        let m = NexusV9EdgeModel { unseen_calls: 200, unseen_pf: 1.3, unseen_net_r: 20.0, ..shipped("intraday") };
        for s in ["EURUSD", "GBPUSD", "USDJPY", "AUDUSD", "BTCUSD", "XAUUSD", "SPX500"] {
            for step in [60, 300, 900, 1_800, 3_600, 14_400, 86_400] {
                assert_eq!(decide(&m, s, &bars(step), None, None).unwrap_err(), NOT_COVERED, "{s} {step}");
            }
        }
    }

    #[test]
    fn the_daily_model_answers_as_before_under_a_plain_name() {
        let m = shipped("daily");
        let (b, d) = (bars(86_400), decide(&m, "EURUSD", &bars(86_400), None, None).unwrap());
        let before = m.decide_bars("EURUSD", &b, None, None).unwrap();
        assert_eq!((d.action, d.probs), (before.action, before.probs));
        assert_eq!(d.model_name, "Talyon Nexus v9.2 daily");
    }

    #[test]
    fn a_file_with_no_unseen_results_has_not_passed() {
        assert!(!evidence(&shipped("daily")).pass);
        assert!(evidence(&NexusV9EdgeModel { unseen_calls: 200, unseen_pf: 1.3, unseen_net_r: 20.0, ..shipped("daily") }).pass);
    }

    #[test]
    fn candle_length_ignores_weekends() {
        assert_eq!(candle_secs(&bars(3_600)), Some(3_600));
        assert_eq!(candle_secs(&bars(3_600)[..1]), None);
    }
}
