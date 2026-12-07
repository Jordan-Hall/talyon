//! The correction that separates a real edge from the luckiest of many tries.
//!
//! Search twenty parameter sets and keep the best one, and its result is
//! flattering even if every one of them was worthless: the maximum of twenty
//! random draws is not zero. A backtest that reports the winner's Sharpe without
//! saying how many candidates it beat is reporting a number that cannot be
//! interpreted. This is the single most common way a backtest lies, and it lies
//! most loudly exactly when you have optimised hardest.
//!
//! The correction here is the institutional one: the **Deflated Sharpe Ratio**
//! (Bailey & López de Prado). It asks a precise question -- given that we tried
//! `n` configurations, and given how long and how skewed the track record is,
//! what is the probability this strategy's true Sharpe is above zero? A number
//! below ~0.95 means the winner is not distinguishable from the best of a pile
//! of noise.
//!
//! Two properties are deliberate:
//!
//! - **Trials must be declared.** `trials` is an input, not an estimate. If a
//!   caller searched 500 configurations and says 1, the maths cannot save them;
//!   the honesty has to come from the search that produced the number.
//! - **Short track records are punished.** The deflation scales with `sqrt(T-1)`,
//!   so a brilliant Sharpe over 12 trades stays unconvincing, which is correct.
//!
//! Pure statistics: nothing here runs a backtest or touches a market.

use serde::{Deserialize, Serialize};

/// Euler–Mascheroni constant, used for the expected maximum of `n` draws.
const EULER_MASCHERONI: f64 = 0.577_215_664_901_532_9;

/// Standard normal CDF, via the Abramowitz & Stegun 7.1.26 error function.
pub fn norm_cdf(x: f64) -> f64 {
    0.5 * (1.0 + erf(x / std::f64::consts::SQRT_2))
}

fn erf(x: f64) -> f64 {
    // Max absolute error ~1.5e-7, ample for a decision threshold.
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let y = 1.0
        - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t
            + 0.254_829_592)
            * t
            * (-x * x).exp();
    sign * y
}

/// Inverse standard normal CDF (Acklam's rational approximation).
pub fn norm_ppf(p: f64) -> f64 {
    if p <= 0.0 {
        return f64::NEG_INFINITY;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    const A: [f64; 6] = [
        -3.969_683_028_665_376e1,
        2.209_460_984_245_205e2,
        -2.759_285_104_469_687e2,
        1.383_577_518_672_69e2,
        -3.066_479_806_614_716e1,
        2.506_628_277_459_239,
    ];
    const B: [f64; 5] = [
        -5.447_609_879_822_406e1,
        1.615_858_368_580_409e2,
        -1.556_989_798_598_866e2,
        6.680_131_188_771_972e1,
        -1.328_068_155_288_572e1,
    ];
    const C: [f64; 6] = [
        -7.784_894_002_430_293e-3,
        -3.223_964_580_411_365e-1,
        -2.400_758_277_161_838,
        -2.549_732_539_343_734,
        4.374_664_141_464_968,
        2.938_163_982_698_783,
    ];
    const D: [f64; 4] = [
        7.784_695_709_041_462e-3,
        3.224_671_290_700_398e-1,
        2.445_134_137_142_996,
        3.754_408_661_907_416,
    ];
    const LOW: f64 = 0.024_25;
    if p < LOW {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= 1.0 - LOW {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    }
}

/// Per-observation Sharpe of a return series, plus the shape the deflation needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TrackRecord {
    pub observations: usize,
    pub sharpe: f64,
    pub skew: f64,
    /// Non-excess kurtosis (3.0 for a normal distribution).
    pub kurtosis: f64,
}

/// Summarise a series of per-trade returns into the record the deflation needs.
/// Returns `None` when there is nothing to measure or no variation to price.
pub fn track_record(returns: &[f64]) -> Option<TrackRecord> {
    let n = returns.len();
    if n < 2 {
        return None;
    }
    let mean = returns.iter().sum::<f64>() / n as f64;
    let variance = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
    let sd = variance.sqrt();
    if !sd.is_finite() || sd <= 0.0 {
        return None;
    }
    let m3 = returns
        .iter()
        .map(|r| ((r - mean) / sd).powi(3))
        .sum::<f64>()
        / n as f64;
    let m4 = returns
        .iter()
        .map(|r| ((r - mean) / sd).powi(4))
        .sum::<f64>()
        / n as f64;
    Some(TrackRecord {
        observations: n,
        sharpe: mean / sd,
        skew: m3,
        kurtosis: m4,
    })
}

/// The Sharpe you should *expect* the best of `trials` worthless strategies to
/// show, given how much the trial Sharpes varied. This is the bar a winner must
/// clear before it means anything.
pub fn expected_max_sharpe(trials: usize, trial_sharpe_sd: f64) -> f64 {
    if trials <= 1 || !(trial_sharpe_sd > 0.0) {
        return 0.0;
    }
    let n = trials as f64;
    let a = norm_ppf(1.0 - 1.0 / n);
    let b = norm_ppf(1.0 - 1.0 / (n * std::f64::consts::E));
    trial_sharpe_sd * ((1.0 - EULER_MASCHERONI) * a + EULER_MASCHERONI * b)
}

/// The probability the strategy's true Sharpe exceeds the bar set by having
/// tried `trials` configurations.
///
/// `trial_sharpe_sd` is the spread of Sharpes across the configurations that
/// were searched; pass `0.0` (with `trials = 1`) for a single, pre-registered
/// hypothesis, which needs no deflation.
///
/// Read it as a confidence: ~0.95 or better is the usual institutional bar.
pub fn deflated_sharpe(record: &TrackRecord, trials: usize, trial_sharpe_sd: f64) -> Option<f64> {
    if record.observations < 2 {
        return None;
    }
    let benchmark = expected_max_sharpe(trials, trial_sharpe_sd);
    let sr = record.sharpe;
    // Variance of the Sharpe estimator under non-normal returns.
    let denominator = 1.0 - record.skew * sr + ((record.kurtosis - 1.0) / 4.0) * sr * sr;
    if !(denominator > 0.0) {
        return None;
    }
    let z = (sr - benchmark) * ((record.observations - 1) as f64).sqrt() / denominator.sqrt();
    if !z.is_finite() {
        return None;
    }
    Some(norm_cdf(z))
}

/// A plain verdict for the arm-gate: did the winner survive the search that
/// produced it?
#[derive(Debug, Clone, PartialEq)]
pub enum Selection {
    Survives { confidence: f64 },
    NotDistinguishable { confidence: f64, reason: String },
}

impl Selection {
    pub fn survives(&self) -> bool {
        matches!(self, Selection::Survives { .. })
    }
}

/// Judge a winning configuration against the number of configurations tried.
pub fn judge(
    record: &TrackRecord,
    trials: usize,
    trial_sharpe_sd: f64,
    required_confidence: f64,
) -> Selection {
    match deflated_sharpe(record, trials, trial_sharpe_sd) {
        Some(c) if c >= required_confidence => Selection::Survives { confidence: c },
        Some(c) => Selection::NotDistinguishable {
            confidence: c,
            reason: format!(
                "deflated Sharpe confidence {:.2} is below {:.2} after {trials} trials; the winner is not separable from the best of noise",
                c, required_confidence
            ),
        },
        None => Selection::NotDistinguishable {
            confidence: 0.0,
            reason: "track record too short or degenerate to deflate".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_normal_functions_hit_known_values() {
        assert!((norm_cdf(0.0) - 0.5).abs() < 1e-6);
        assert!((norm_cdf(1.959_964) - 0.975).abs() < 1e-4);
        assert!((norm_ppf(0.975) - 1.959_964).abs() < 1e-4);
        assert!((norm_ppf(0.5)).abs() < 1e-6);
        // Round trip across the tails.
        for p in [0.001, 0.01, 0.2, 0.5, 0.8, 0.99, 0.999] {
            assert!(
                (norm_cdf(norm_ppf(p)) - p).abs() < 1e-4,
                "round trip failed at {p}"
            );
        }
    }

    #[test]
    fn a_track_record_needs_variation() {
        assert!(track_record(&[]).is_none());
        assert!(track_record(&[1.0]).is_none());
        assert!(
            track_record(&[2.0, 2.0, 2.0]).is_none(),
            "no variation cannot be priced"
        );
    }

    #[test]
    fn a_steady_winner_has_a_positive_sharpe() {
        let r = track_record(&[1.0, 1.2, 0.8, 1.1, 0.9, 1.3]).unwrap();
        assert!(r.sharpe > 0.0);
        assert_eq!(r.observations, 6);
    }

    #[test]
    fn searching_more_configurations_raises_the_bar() {
        let one = expected_max_sharpe(1, 0.5);
        let ten = expected_max_sharpe(10, 0.5);
        let thousand = expected_max_sharpe(1000, 0.5);
        assert_eq!(one, 0.0, "a single hypothesis needs no deflation");
        assert!(ten > 0.0);
        assert!(thousand > ten, "more trials must demand more");
    }

    #[test]
    fn a_wider_search_spread_raises_the_bar() {
        assert!(expected_max_sharpe(20, 1.0) > expected_max_sharpe(20, 0.25));
    }

    #[test]
    fn one_pre_registered_hypothesis_is_judged_on_its_own_merit() {
        // Strong, long record, no search: should be convincing.
        let returns: Vec<f64> = (0..200)
            .map(|i| if i % 4 == 0 { -0.5 } else { 0.6 })
            .collect();
        let record = track_record(&returns).unwrap();
        let verdict = judge(&record, 1, 0.0, 0.95);
        assert!(verdict.survives(), "{verdict:?}");
    }

    #[test]
    fn the_same_record_can_fail_once_you_admit_how_much_you_searched() {
        // Identical performance, but now it is the winner of 500 tries whose
        // Sharpes varied widely. That is a different claim entirely.
        let returns: Vec<f64> = (0..200)
            .map(|i| if i % 4 == 0 { -0.5 } else { 0.6 })
            .collect();
        let record = track_record(&returns).unwrap();
        let honest = judge(&record, 500, 1.2, 0.95);
        assert!(
            !honest.survives(),
            "a heavily searched winner must not pass unexamined"
        );
        assert!(honest_reason(&honest).contains("500 trials"));
    }

    fn honest_reason(s: &Selection) -> String {
        match s {
            Selection::NotDistinguishable { reason, .. } => reason.clone(),
            Selection::Survives { .. } => String::new(),
        }
    }

    #[test]
    fn a_short_record_stays_unconvincing_however_pretty() {
        // Twelve trades, all winners bar one: a lovely Sharpe on no evidence.
        let returns: Vec<f64> = (0..12).map(|i| if i == 5 { -0.2 } else { 0.9 }).collect();
        let record = track_record(&returns).unwrap();
        let verdict = judge(&record, 50, 0.8, 0.95);
        assert!(
            !verdict.survives(),
            "twelve trades cannot clear a fifty-trial search"
        );
    }

    #[test]
    fn a_degenerate_record_is_refused_not_guessed() {
        let record = TrackRecord {
            observations: 1,
            sharpe: 5.0,
            skew: 0.0,
            kurtosis: 3.0,
        };
        assert!(deflated_sharpe(&record, 10, 0.5).is_none());
        assert!(!judge(&record, 10, 0.5, 0.95).survives());
    }

    #[test]
    fn confidence_falls_as_the_search_widens() {
        let returns: Vec<f64> = (0..300)
            .map(|i| if i % 3 == 0 { -0.4 } else { 0.5 })
            .collect();
        let record = track_record(&returns).unwrap();
        let few = deflated_sharpe(&record, 5, 0.6).unwrap();
        let many = deflated_sharpe(&record, 5000, 0.6).unwrap();
        assert!(
            many < few,
            "a wider search must reduce confidence, got {many} vs {few}"
        );
    }
}
