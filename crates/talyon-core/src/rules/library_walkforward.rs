//! A walk-forward check on a library replay: the closed trades split by when
//! they closed into a training span (the first 70% of the tested candles) and
//! a holdout (the last 30%), judged by the research admission gate
//! (`research::evidence::admits` with walk-forward required): enough holdout
//! trades, holdout profit factor above 1.1, the holdout no more than half as
//! good as training, a deflated Sharpe confident at 0.95 after every cell
//! that was tried, and a Monte Carlo drawdown check: the 95th-percentile worst
//! drawdown of the resampled holdout trades within 25 R (a 25% drawdown at 1%
//! risk a trade), which is the same as under 5% of orderings going deeper.
//!
//! It reads the trades the engine's own replay closed (`backtest_with`), not
//! the research portfolio replay, because that replay knows neither the
//! "stop behind the last N candles" exit nor whole daily candles. The rules
//! are fixed in advance (no fitting on the training span), so training only
//! has to show the idea worked there before the holdout is asked.

use super::strategy::Backtest;
use crate::research::evidence::{AdmissionPolicy, admits, evidence_from_trades};
use serde::{Deserialize, Serialize};

/// The share of the tested span that is training; the rest is the holdout.
pub const TRAINING_SHARE: f64 = 0.7;
/// Equity in R the Monte Carlo starts from: 1% risk a trade is 100 R. Ruin
/// alone (losing all of it) can never fail on a replay, so it is not the test.
pub const EQUITY_R: f64 = 100.0;
/// The deepest drawdown the library accepts, in R: 25% of equity at 1% risk.
/// 23 Nov review: the check was ruin at 200 R, which no replay reaches.
pub const MAX_DRAWDOWN_R: f64 = 25.0;

/// What the walk-forward found on one market and timeframe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WalkForward {
    /// True when the gate admitted it.
    pub passed: bool,
    /// Why it failed, in the gate's words; empty when it passed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Unix seconds where the holdout starts.
    pub holdout_from: i64,
    pub training_trades: usize,
    pub training_r: f64,
    pub holdout_trades: usize,
    pub holdout_r: f64,
    /// 0 with no losing holdout trade.
    pub holdout_profit_factor: f64,
    /// The holdout's per-trade Sharpe (mean R over its spread).
    pub holdout_sharpe: f64,
    /// The deflated Sharpe confidence after `trials` cells (0 to 1).
    pub deflated_sharpe: f64,
    /// How many cells (strategy, market, timeframe) were tried.
    pub trials: usize,
}

/// Each closed trade as (closing time, R), oldest first, or `None` when the
/// replay did not keep enough to say. The times come from `exit_times` (every
/// closed trade); a result without them falls back to the money pass (one
/// point a sized trade) or the listed trades.
pub fn closed_trades(b: &Backtest) -> Option<Vec<(i64, f64)>> {
    if b.curve.is_empty() {
        return Some(Vec::new());
    }
    let times: Vec<i64> = if b.exit_times.len() == b.curve.len() {
        b.exit_times.clone()
    } else if b.money.equity.len() == b.curve.len() {
        b.money.equity.iter().map(|p| p.time).collect()
    } else {
        let closed: Vec<i64> = b
            .sample
            .iter()
            .filter(|t| t.outcome != "open")
            .map(|t| t.exit_time)
            .collect();
        if closed.len() != b.curve.len() {
            return None;
        }
        closed
    };
    let mut last = 0.0;
    Some(
        times
            .into_iter()
            .zip(&b.curve)
            .map(|(t, total)| {
                let r = total - last;
                last = *total;
                (t, r)
            })
            .collect(),
    )
}

/// The trades' R in training and in the holdout of the span `from..to`.
pub fn split(trades: &[(i64, f64)], from: i64, to: i64) -> (i64, Vec<f64>, Vec<f64>) {
    split_embargoed(trades, from, to, 0)
}

/// Embargoed walk-forward split (B4): drops any trade closing inside `[cut, cut + embargo_secs)`
/// so overlapping multi-bar positions cannot leak information across the training/holdout boundary.
pub fn split_embargoed(
    trades: &[(i64, f64)],
    from: i64,
    to: i64,
    embargo_secs: i64,
) -> (i64, Vec<f64>, Vec<f64>) {
    let cut = from + ((to - from) as f64 * TRAINING_SHARE) as i64;
    let holdout_start = cut + embargo_secs.max(0);
    let training = trades
        .iter()
        .filter(|(t, _)| *t < cut)
        .map(|(_, r)| *r)
        .collect();
    let holdout = trades
        .iter()
        .filter(|(t, _)| *t >= holdout_start)
        .map(|(_, r)| *r)
        .collect();
    (holdout_start, training, holdout)
}

/// Deterministic splitmix64 PRNG for reproducible bootstrap and null-shuffle evaluation.
fn next_u64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Circular block bootstrap 95th-percentile max drawdown in R (B9): preserves losing-streak
/// autocorrelation instead of treating every trade as i.i.d.
pub fn block_bootstrap_p95_drawdown(
    holdout_r: &[f64],
    block_len: usize,
    runs: usize,
    seed: u64,
) -> f64 {
    if holdout_r.is_empty() || runs == 0 {
        return 0.0;
    }
    let n = holdout_r.len();
    let b = block_len.max(1).min(n);
    let mut rng = seed.max(1);
    let mut dds = Vec::with_capacity(runs);
    for _ in 0..runs {
        let mut eq = 0.0_f64;
        let mut peak = 0.0_f64;
        let mut max_dd = 0.0_f64;
        let mut drawn = 0usize;
        while drawn < n {
            let start = (next_u64(&mut rng) as usize) % n;
            for k in 0..b {
                if drawn >= n {
                    break;
                }
                eq += holdout_r[(start + k) % n];
                if eq > peak {
                    peak = eq;
                }
                let dd = peak - eq;
                if dd > max_dd {
                    max_dd = dd;
                }
                drawn += 1;
            }
        }
        dds.push(max_dd);
    }
    dds.sort_by(|a, b| a.total_cmp(b));
    let idx = ((runs as f64) * 0.95).floor() as usize;
    dds[idx.min(dds.len() - 1)]
}

/// Sign-shuffled null Sharpe spread (B10): estimates the standard deviation of Sharpe
/// ratios under a zero-edge null (randomising trade signs) so Deflated Sharpe measures
/// genuine family-level selection luck rather than noisy small-sample cells.
pub fn shuffled_null_sharpe_sd(holdout_r: &[f64], runs: usize, seed: u64) -> f64 {
    if holdout_r.len() < 4 || runs < 10 {
        return 0.0;
    }
    let mut rng = seed.max(1);
    let mut sharpes = Vec::with_capacity(runs);
    let mut buf = vec![0.0_f64; holdout_r.len()];
    for _ in 0..runs {
        for (dst, &val) in buf.iter_mut().zip(holdout_r.iter()) {
            let sign = if (next_u64(&mut rng) & 1) == 0 {
                1.0
            } else {
                -1.0
            };
            *dst = val.abs() * sign;
        }
        sharpes.push(sharpe(&buf));
    }
    trial_sharpe_sd(&sharpes)
}

/// Judge a strategy cell using family-level trial count, sign-shuffled null spread (B10),
/// and block-bootstrap drawdown limit (B9).
pub fn judge_with_null(
    holdout_from: i64,
    training: &[f64],
    holdout: &[f64],
    family_trials: usize,
    block_len: usize,
    seed: u64,
) -> WalkForward {
    let null_sd = shuffled_null_sharpe_sd(holdout, 200, seed);
    let mut wf = judge(
        holdout_from,
        training,
        holdout,
        family_trials.max(1),
        null_sd,
    );
    if wf.passed {
        let block_dd = block_bootstrap_p95_drawdown(holdout, block_len.max(3), 300, seed ^ 0x55AA);
        if block_dd > MAX_DRAWDOWN_R {
            wf.passed = false;
            wf.reason = format!(
                "block-bootstrap p95 drawdown of {block_dd:.1} R exceeds {MAX_DRAWDOWN_R} R limit"
            );
        }
    }
    wf
}

/// Mean over standard deviation of `r`; 0 with fewer than two or no spread.
pub fn sharpe(r: &[f64]) -> f64 {
    if r.len() < 2 {
        return 0.0;
    }
    let n = r.len() as f64;
    let mean = r.iter().sum::<f64>() / n;
    let sd = (r.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
    if sd > 0.0 { mean / sd } else { 0.0 }
}

/// The holdout Sharpes of the cells the gate can judge, from (holdout trades,
/// Sharpe): a cell with fewer than the gate's minimum (2 or 3 trades of
/// nearly the same R) has a Sharpe of +-100 that says nothing, and would
/// widen the spread until no cell could ever pass.
pub fn judged_sharpes(cells: &[(usize, f64)]) -> Vec<f64> {
    let min = crate::research::evidence::AdmissionPolicy::default().min_holdout_trades;
    cells
        .iter()
        .filter(|(n, _)| *n >= min)
        .map(|(_, s)| *s)
        .collect()
}

/// The spread of the holdout Sharpes across the cells tried, the
/// deflated Sharpe's measure of how far luck alone moves the best one.
pub fn trial_sharpe_sd(holdout_sharpes: &[f64]) -> f64 {
    let n = holdout_sharpes.len();
    if n < 2 {
        return 0.0;
    }
    let mean = holdout_sharpes.iter().sum::<f64>() / n as f64;
    (holdout_sharpes
        .iter()
        .map(|x| (x - mean).powi(2))
        .sum::<f64>()
        / (n as f64 - 1.0))
        .sqrt()
}

/// Judges one cell's training and holdout trades, after `trials` cells whose
/// holdout Sharpes spread by `sd`.
pub fn judge(
    holdout_from: i64,
    training: &[f64],
    holdout: &[f64],
    trials: usize,
    sd: f64,
) -> WalkForward {
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let ev = evidence_from_trades(training, holdout, trials, sd, EQUITY_R, 0);
    let policy = AdmissionPolicy {
        require_walkforward: true,
        max_age_days: 0,
        ..AdmissionPolicy::default()
    };
    let training_r: f64 = training.iter().sum();
    let verdict = admits(Some(&ev), &policy, 0);
    let mut reason = verdict.reason().unwrap_or("").to_string();
    let deep = ev
        .holdout_drawdown
        .as_ref()
        .map(|d| d.p95_max_drawdown)
        .filter(|d| *d > MAX_DRAWDOWN_R);
    if let (true, Some(deep)) = (verdict.is_admitted(), deep) {
        reason = format!(
            "a bad-case drawdown of {deep:.1} R in the holdout, past the {MAX_DRAWDOWN_R} R limit (25% at 1% risk)"
        );
    } else if verdict.is_admitted() && training.len() < 5 {
        reason = format!("only {} trades in training, need 5", training.len());
    } else if verdict.is_admitted() && training_r <= 0.0 {
        reason = "lost money in training".into();
    }
    let deflated = ev
        .holdout_record
        .as_ref()
        .and_then(|r| crate::research::selection::deflated_sharpe(r, ev.trials, sd))
        .unwrap_or(0.0);
    WalkForward {
        passed: reason.is_empty(),
        reason,
        holdout_from,
        training_trades: training.len(),
        training_r: round(training_r),
        holdout_trades: holdout.len(),
        holdout_r: round(holdout.iter().sum()),
        holdout_profit_factor: round(ev.holdout.profit_factor.unwrap_or(0.0)),
        holdout_sharpe: round(sharpe(holdout)),
        deflated_sharpe: round(deflated),
        trials: ev.trials,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trades_split_at_seventy_percent_of_the_span() {
        let trades: Vec<(i64, f64)> = (0..10).map(|i| (i * 10, 1.0)).collect();
        let (cut, training, holdout) = split(&trades, 0, 100);
        assert_eq!((cut, training.len(), holdout.len()), (70, 7, 3));
    }

    #[test]
    fn closed_trades_are_the_curve_steps_at_the_money_times() {
        let mut b = Backtest {
            curve: vec![1.0, 0.5, 2.5],
            ..Default::default()
        };
        b.money.equity = (1..=3)
            .map(|t| crate::rules::backtest_money::EquityPoint {
                time: t * 100,
                ..Default::default()
            })
            .collect();
        assert_eq!(
            closed_trades(&b).unwrap(),
            vec![(100, 1.0), (200, -0.5), (300, 2.0)]
        );
        b.money.equity.pop();
        assert!(
            closed_trades(&b).is_none(),
            "times it cannot place: no walk-forward"
        );
        // Every closed trade's exit time, when the replay kept them, whatever the money pass sized.
        b.exit_times = vec![110, 210, 310];
        assert_eq!(
            closed_trades(&b).unwrap(),
            vec![(110, 1.0), (210, -0.5), (310, 2.0)]
        );
    }

    #[test]
    fn a_thin_cells_wild_sharpe_does_not_widen_the_spread() {
        let cells = [(30, 0.1), (40, -0.1), (25, 0.2), (3, -143.8), (2, 40.9)];
        let s = judged_sharpes(&cells);
        assert_eq!(s, vec![0.1, -0.1, 0.2]);
        assert!(trial_sharpe_sd(&s) < 0.2);
    }

    #[test]
    fn a_profitable_run_with_a_bad_case_drawdown_past_25_r_fails() {
        // 60 wins of +20 R among 540 losses of -1.5 R: profit factor 1.5, a real edge
        // on paper, but resampled orderings routinely sink far past 25 R first.
        let wild: Vec<f64> = (0..600)
            .map(|i| if i % 10 == 0 { 20.0 } else { -1.5 })
            .collect();
        let wf = judge(0, &wild, &wild, 1, 0.0);
        assert!(!wf.passed, "{wf:?}");
        assert!(
            wf.reason.contains("drawdown") && wf.reason.contains("25"),
            "{}",
            wf.reason
        );
    }

    #[test]
    fn noise_fails_and_a_steady_edge_passes_the_gate() {
        let noise: Vec<f64> = (0..60)
            .map(|i| if i % 2 == 0 { 1.0 } else { -1.05 })
            .collect();
        let wf = judge(0, &noise, &noise, 16, 0.1);
        assert!(!wf.passed && !wf.reason.is_empty());
        let edge: Vec<f64> = (0..200)
            .map(|i| if i % 5 < 3 { 1.5 } else { -1.0 })
            .collect();
        let wf = judge(0, &edge, &edge, 16, 0.05);
        assert!(wf.passed, "{wf:?}");
        assert_eq!(wf.holdout_trades, 200);
        let lost_training = judge(0, &[-1.0; 20], &edge, 16, 0.05);
        assert_eq!(lost_training.reason, "lost money in training");
    }

    #[test]
    fn embargoed_split_and_shuffled_null_gate_work_deterministically() {
        let trades: Vec<(i64, f64)> = (0..20).map(|i| (i * 100, 1.0)).collect();
        // span 0..2000 -> cut at 1400; embargo 200 drops [1400, 1600) -> trades 14, 15 excluded
        let (h_start, tr, ho) = split_embargoed(&trades, 0, 2000, 200);
        assert_eq!(h_start, 1600);
        assert_eq!(tr.len(), 14);
        assert_eq!(ho.len(), 4);

        let edge: Vec<f64> = (0..180)
            .map(|i| if i % 5 < 3 { 1.6 } else { -1.0 })
            .collect();
        let null_sd = shuffled_null_sharpe_sd(&edge, 100, 42);
        assert!(null_sd > 0.01 && null_sd < 0.5, "null_sd={null_sd}");
        let wf = judge_with_null(1600, &edge, &edge, 8, 5, 42);
        assert!(wf.passed, "{wf:?}");
    }
}
