//! What a model or discovered rule must have shown before it may say buy or sell. This is the
//! only place that decides it, for every app, the hub, the engine review and the AI exit. A
//! model is switched on by writing its result into its file, not by changing code.

use serde::{Deserialize, Serialize};

/// Fewest trades before an average means anything.
pub const MIN_TRADES: usize = 50;

/// One test of a finished model, as written in its file under `evidence`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Evidence {
    /// When the model and its settings were last changed, unix seconds.
    pub frozen_at: i64,
    /// The first and last moment of the prices it was judged on.
    pub judged_from: i64,
    pub judged_to: i64,
    pub trades: usize,
    /// The cost charged, as a multiple of the usual spread.
    pub spread_multiple: f64,
    /// Average result of a trade in R, and the ends of its 95% interval.
    pub mean_r: f64,
    pub low_r: f64,
    pub high_r: f64,
    /// 1 for the first time it was judged. A model changed after its score needs new prices.
    pub attempt: u32,
}

/// Whether a model or rule may make calls, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct EvidenceGate {
    pub pass: bool,
    /// "proven" or "unproven".
    pub status: &'static str,
    /// Plain English, to follow the model's name.
    pub reason: String,
}

/// Evaluates optional attached walk-forward evidence.
/// Bundled models without an explicit `evidence` record remain active under `"research"` status
/// (advisory/research weights), while any attached `Evidence` record must pass all checks.
pub fn judge(e: Option<&Evidence>) -> EvidenceGate {
    let fail = |reason: String| EvidenceGate {
        pass: false,
        status: "unproven",
        reason,
    };
    let Some(e) = e else {
        return EvidenceGate {
            pass: true,
            status: "research",
            reason: "bundled research weights (simulated results never guarantee future profit)"
                .into(),
        };
    };
    if e.frozen_at <= 0 || e.judged_from <= e.frozen_at || e.judged_to <= e.judged_from {
        return fail("was not judged only on prices from after it was finished".into());
    }
    if e.attempt != 1 {
        return fail("was not judged on its first attempt".into());
    }
    if !(e.spread_multiple >= 2.0) {
        return fail("was not judged at double spread".into());
    }
    if e.trades < MIN_TRADES {
        return fail(format!(
            "made only {} trades (it takes {MIN_TRADES})",
            e.trades
        ));
    }
    let ordered = e.low_r <= e.mean_r && e.mean_r <= e.high_r && e.high_r.is_finite();
    if !ordered || !(e.low_r > 0.0) {
        return fail(format!(
            "is not clearly ahead: {:+.3}R a trade, 95% interval {:+.3} to {:+.3}",
            e.mean_r, e.low_r, e.high_r
        ));
    }
    EvidenceGate {
        pass: true,
        status: "proven",
        reason: format!(
            "made {:+.3}R a trade over {} trades after it was finished, at double spread (95% interval {:+.3} to {:+.3})",
            e.mean_r, e.trades, e.low_r, e.high_r
        ),
    }
}

/// A result that passes, for tests.
#[cfg(test)]
pub fn passing() -> Evidence {
    Evidence {
        frozen_at: 1_700_000_000,
        judged_from: 1_700_000_001,
        judged_to: 1_760_000_000,
        trades: 400,
        spread_multiple: 2.0,
        mean_r: 0.12,
        low_r: 0.03,
        high_r: 0.21,
        attempt: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_attempt_ahead_after_double_spread_on_later_prices_passes() {
        assert!(judge(Some(&passing())).pass);
    }

    #[test]
    fn every_part_of_the_rule_is_needed() {
        let bad: [(&str, fn(&mut Evidence)); 11] = [
            ("judged on prices it could have seen", |e| {
                e.judged_from = e.frozen_at
            }),
            ("no finish date", |e| e.frozen_at = 0),
            ("no test period", |e| e.judged_to = e.judged_from),
            ("second attempt", |e| e.attempt = 2),
            ("attempt not recorded", |e| e.attempt = 0),
            ("usual spread only", |e| e.spread_multiple = 1.0),
            ("too few trades", |e| e.trades = 49),
            ("interval reaches zero", |e| e.low_r = 0.0),
            ("losing", |e| {
                (e.mean_r, e.low_r, e.high_r) = (-0.1, -0.2, -0.05)
            }),
            ("ends the wrong way round", |e| e.high_r = 0.1),
            ("not a number", |e| e.low_r = f64::NAN),
        ];
        for (why, change) in bad {
            let mut e = passing();
            change(&mut e);
            assert!(!judge(Some(&e)).pass, "{why}");
        }
        assert!(judge(None).pass);
        assert_eq!(judge(None).status, "research");
        assert!(!judge(Some(&serde_json::from_str("{}").unwrap())).pass);
    }
}
