//! Live vs backtest drift monitor (plan 2026-12-03, section 4 item 9).
//!
//! A strategy is armed on the strength of its out-of-sample backtest. Once it
//! trades live, its closed trades are a second sample of the same edge. This
//! asks one question of them: if the edge were still what the backtest
//! measured, how likely is a live record this poor? When the answer is "less
//! likely than the chosen confidence allows", the strategy is flagged and, on
//! auto, stepped down to Alert with the reason in plain words.
//!
//! The comparison is per-trade Sharpe (mean over spread of R per trade), which
//! has no units: a backtest kept in R and one kept in account money compare
//! the same way, and so does a live record whatever the account's size. The
//! band is the usual standard error of a Sharpe estimate,
//! `sqrt((1 + S^2 / 2) / n)`. Only the low side pauses: doing better than the
//! backtest is not a reason to stop.
//!
//! Off by default, like every other protection.

use serde::{Deserialize, Serialize};

/// Account-wide drift monitor settings (synced with the rest of Settings).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriftPolicy {
    /// Off unless the owner turns it on.
    pub enabled: bool,
    /// Live closed trades needed before any judgement.
    pub min_trades: usize,
    /// One-sided confidence of the band, 0.5..0.999 (0.95 = pause when a
    /// record this poor would happen less than 5% of the time).
    pub confidence: f64,
}

impl Default for DriftPolicy {
    fn default() -> Self {
        DriftPolicy {
            enabled: false,
            min_trades: 20,
            confidence: 0.95,
        }
    }
}

/// The monitor's reading of one strategy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DriftVerdict {
    pub strategy_id: String,
    /// Live closed trades judged.
    pub trades: usize,
    /// Live average R per trade.
    pub live_mean_r: f64,
    /// Live per-trade Sharpe.
    pub live_sharpe: f64,
    /// Backtest (out-of-sample) per-trade Sharpe.
    pub expected_sharpe: f64,
    /// Lowest live Sharpe still inside the band.
    pub floor: f64,
    /// True when the live record is below the band.
    pub outside: bool,
    /// One plain sentence for the app.
    pub words: String,
}

/// The backtest's per-trade Sharpe, from the strategy's stored walk-forward.
pub fn expected_sharpe(
    evidence: Option<&crate::research::evidence::WalkForwardEvidence>,
) -> Option<f64> {
    let ev = evidence?;
    ev.holdout_record
        .as_ref()
        .map(|r| r.sharpe)
        .filter(|s| s.is_finite())
}

fn mean_sd(xs: &[f64]) -> (f64, f64) {
    let n = xs.len() as f64;
    let mean = xs.iter().sum::<f64>() / n;
    let var = if xs.len() > 1 {
        xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)
    } else {
        0.0
    };
    (mean, var.sqrt())
}

/// Judge `live_r` (closed trades in R, oldest first) against `expected`.
/// `None` when there is no backtest to compare with or too few trades yet.
pub fn assess(
    strategy_id: &str,
    expected: Option<f64>,
    live_r: &[f64],
    policy: &DriftPolicy,
) -> Option<DriftVerdict> {
    let s = expected?;
    let min = policy.min_trades.max(5);
    if live_r.len() < min {
        return None;
    }
    let n = live_r.len();
    let (mean, sd) = mean_sd(live_r);
    // Every trade the same: a run of identical losses is plainly below any
    // positive edge; identical wins plainly above.
    let live_sharpe = if sd > 1e-12 {
        mean / sd
    } else if mean < 0.0 {
        f64::NEG_INFINITY
    } else if mean > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    let conf = policy.confidence.clamp(0.5, 0.999);
    let z = crate::research::selection::norm_ppf(conf);
    let se = ((1.0 + s * s / 2.0) / n as f64).sqrt();
    let floor = s - z * se;
    let outside = live_sharpe < floor;
    let pct = ((1.0 - conf) * 100.0).round();
    let words = if outside {
        format!(
            "Live results have drifted from the backtest: {n} closed trades averaging {mean:+.2}R. \
                 If the backtested edge still held, results this poor would happen less than {pct:.0}% of the time."
        )
    } else {
        format!(
            "Live results are in line with the backtest ({n} closed trades averaging {mean:+.2}R)."
        )
    };
    let finite = |v: f64| {
        if v.is_finite() {
            v
        } else if v > 0.0 {
            99.0
        } else {
            -99.0
        }
    };
    Some(DriftVerdict {
        strategy_id: strategy_id.into(),
        trades: n,
        live_mean_r: mean,
        live_sharpe: finite(live_sharpe),
        expected_sharpe: s,
        floor,
        outside,
        words,
    })
}

/// Live closed trades in R: cash nets over the cash a 1R loss costs now.
pub fn to_r(nets: &[f64], equity: f64, risk_pct: f64) -> Vec<f64> {
    let unit = if equity > 0.0 && risk_pct > 0.0 {
        equity * risk_pct / 100.0
    } else {
        1.0
    };
    nets.iter().map(|n| n / unit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> DriftPolicy {
        DriftPolicy {
            enabled: true,
            min_trades: 20,
            confidence: 0.95,
        }
    }

    fn series(n: usize, win: f64, loss: f64, every: usize) -> Vec<f64> {
        (0..n)
            .map(|i| if i % every == 0 { win } else { loss })
            .collect()
    }

    #[test]
    fn off_by_default() {
        assert!(!DriftPolicy::default().enabled);
    }

    #[test]
    fn too_few_trades_or_no_backtest_is_no_verdict() {
        let r = series(10, 2.0, -1.0, 2);
        assert!(assess("a", Some(0.3), &r, &on()).is_none());
        let r = series(30, 2.0, -1.0, 2);
        assert!(assess("a", None, &r, &on()).is_none());
    }

    #[test]
    fn in_line_with_backtest_is_not_flagged() {
        // Win 2R one in two: mean +0.5R, Sharpe ~0.33, as the backtest said.
        let r = series(40, 2.0, -1.0, 2);
        let v = assess("a", Some(0.33), &r, &on()).unwrap();
        assert!(!v.outside, "{v:?}");
        assert!(v.words.contains("in line"));
    }

    #[test]
    fn losing_record_against_a_winning_backtest_is_flagged_in_plain_words() {
        // Win 1R one in four: mean -0.5R against a backtest Sharpe of 0.3.
        let r = series(30, 1.0, -1.0, 4);
        let v = assess("a", Some(0.3), &r, &on()).unwrap();
        assert!(v.outside, "{v:?}");
        assert!(v.words.contains("30 closed trades"));
        assert!(v.words.contains("less than 5%"));
    }

    #[test]
    fn better_than_backtest_never_pauses() {
        let r = series(30, 3.0, -1.0, 2);
        assert!(!assess("a", Some(0.1), &r, &on()).unwrap().outside);
    }

    #[test]
    fn units_do_not_matter() {
        let r = series(30, 1.0, -1.0, 4);
        let cash: Vec<f64> = r.iter().map(|x| x * 37.5).collect();
        let a = assess("a", Some(0.3), &r, &on()).unwrap();
        let b = assess("a", Some(0.3), &cash, &on()).unwrap();
        assert_eq!(a.outside, b.outside);
        assert!((a.live_sharpe - b.live_sharpe).abs() < 1e-9);
    }

    #[test]
    fn expected_sharpe_reads_the_holdout_record() {
        let ev = crate::research::evidence::evidence_from_trades(
            &[1.0, -1.0, 2.0],
            &[2.0, -1.0, 2.0, -1.0],
            1,
            0.0,
            100.0,
            0,
        );
        assert!(expected_sharpe(Some(&ev)).unwrap() > 0.0);
        assert!(expected_sharpe(None).is_none());
    }
}
