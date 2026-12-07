//! B7: how far a backtest's result can be trusted, from its own trade list.
//!
//! Nothing here is new statistics. The trades (read from M1 candles or real
//! ticks when the replay had them) go through the research code that already
//! exists:
//!
//! - the walk-forward split and the Quality gate (`research::evidence`): the
//!   last 30% of the tested span is the held-out part, judged as the gate
//!   judges a walk-forward;
//! - the deflated Sharpe (`research::selection`), with the number of settings
//!   tried declared (1 for a plain test, the grid's cells for a sweep);
//! - Monte Carlo (`research::montecarlo`): the trades reshuffled 5,000 times.
//!
//! What is new is the chance of overfitting (CSCV, [`pbo`]), for a sweep:
//! how often the best settings on one half of the time are below the middle
//! on the other half.
//!
//! None of this is written to `Strategy::evidence`: the gate reads that, and
//! only the walk-forward test writes it.

use super::strategy::BacktestTrade;
use crate::research::{evidence, montecarlo, selection};
use serde::{Deserialize, Serialize};

/// The share of the tested span, from its end, held out as the walk-forward's
/// judged part.
pub const HOLDOUT_SHARE: f64 = 0.3;
/// Resampled orderings in the Monte Carlo.
pub const MONTE_CARLO_SAMPLES: usize = 5_000;
/// Fewest closed trades before any of this is worth showing.
pub const MIN_TRADES: usize = 10;

/// What [`robustness`] found, with each finding in a plain sentence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Robustness {
    /// Closed trades judged.
    pub trades: usize,
    /// Where the held-out part starts (UTC seconds; signal candle opens).
    pub holdout_from: i64,
    /// The walk-forward split as the Quality gate reads it (nets in money at
    /// the strategy's risk % of the start balance, not compounded).
    pub evidence: evidence::WalkForwardEvidence,
    /// Whether the Quality gate would accept this evidence, and why not.
    pub passes_gate: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate_reason: Option<String>,
    /// Settings tried before this one (1: a single test).
    pub trials: usize,
    /// The chance the true result per trade is above what the best of
    /// `trials` worthless tries would show (the deflated Sharpe), 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deflated_sharpe: Option<f64>,
    /// Every closed trade reshuffled: how deep the drop can get.
    pub monte_carlo: montecarlo::DrawdownStats,
    pub start_balance: f64,
    /// The findings, one sentence each, for the app.
    pub words: Vec<String>,
}

fn pct(v: f64) -> String {
    format!("{:.0}%", (v * 100.0).clamp(0.0, 100.0))
}

/// The robustness of a result from its closed trades (the `sample` of a
/// result listing every trade; open trades are skipped). `from`/`to` is the
/// tested span; `trials` and `trial_sharpe_sd` are the settings tried and
/// the spread of their per-trade Sharpe (1 and 0 for a single test). `None`
/// with fewer than [`MIN_TRADES`] closed trades.
pub fn robustness(
    trades: &[BacktestTrade],
    from: i64,
    to: i64,
    start_balance: f64,
    risk_pct: f64,
    trials: usize,
    trial_sharpe_sd: f64,
    now_ms: i64,
) -> Option<Robustness> {
    let closed: Vec<&BacktestTrade> = trades.iter().filter(|t| t.outcome != "open").collect();
    if closed.len() < MIN_TRADES {
        return None;
    }
    let start = if start_balance > 0.0 {
        start_balance
    } else {
        10_000.0
    };
    let per_r = start * risk_pct.max(0.0) / 100.0;
    let per_r = if per_r > 0.0 { per_r } else { start * 0.005 };
    let holdout_from = to - ((to - from) as f64 * HOLDOUT_SHARE) as i64;
    let (mut train, mut hold) = (Vec::new(), Vec::new());
    for t in &closed {
        if t.time < holdout_from {
            train.push(t.r * per_r)
        } else {
            hold.push(t.r * per_r)
        }
    }
    let trials = trials.max(1);
    let ev = evidence::evidence_from_trades(&train, &hold, trials, trial_sharpe_sd, start, now_ms);
    let policy = evidence::AdmissionPolicy {
        require_walkforward: true,
        ..Default::default()
    };
    let verdict = evidence::admits(Some(&ev), &policy, now_ms);
    let all_r: Vec<f64> = closed.iter().map(|t| t.r).collect();
    let deflated = selection::track_record(&all_r)
        .and_then(|rec| selection::deflated_sharpe(&rec, trials, trial_sharpe_sd));
    let nets: Vec<f64> = closed.iter().map(|t| t.r * per_r).collect();
    let mc = montecarlo::bootstrap_drawdowns(&nets, start, MONTE_CARLO_SAMPLES, 0x5EED_5EED);
    let r_of = |m: f64| m / per_r;
    let mut words = vec![format!(
        "Held-out test: the last {} of the time, which nothing was chosen on, made {:+.1}R over {} trades; the first {} made {:+.1}R over {}.",
        pct(HOLDOUT_SHARE),
        r_of(ev.holdout.net),
        ev.holdout.closed,
        pct(1.0 - HOLDOUT_SHARE),
        r_of(ev.training.net),
        ev.training.closed
    )];
    words.push(match verdict.reason() {
        None => "It passes the Quality gate.".into(),
        Some(why) => format!("It would not pass the Quality gate: {why}."),
    });
    if let Some(p) = deflated {
        words.push(if trials > 1 {
            format!(
                "Chance the edge is real, allowing for the {trials} settings tried: {}.",
                pct(p)
            )
        } else {
            format!("Chance the edge is real: {}.", pct(p))
        });
    }
    words.push(format!("Shuffled {} times, a bad-case drop is {:.0} ({:.1}% of the start) and {} of the orders lost the whole account.",
        mc.samples, mc.p95_max_drawdown, mc.p95_max_drawdown / start * 100.0, pct(mc.probability_of_ruin)));
    Some(Robustness {
        trades: closed.len(),
        holdout_from,
        passes_gate: verdict.is_admitted(),
        gate_reason: verdict.reason().map(str::to_string),
        evidence: ev,
        trials,
        deflated_sharpe: deflated,
        monte_carlo: mc,
        start_balance: start,
        words,
    })
}

/// The chance of backtest overfitting (Bailey, Borwein, López de Prado and
/// Zhu): combinatorially symmetric cross-validation over `blocks`, a row per
/// stretch of time and a column per setting tried, each the R that setting
/// made in that stretch.
///
/// Every way of choosing half the stretches is one split: the chosen half is
/// where the best setting is picked (the highest total; a tie goes to the
/// first), the other half is where it is judged. Its place among the
/// settings on the judged half is ω = rank / (N + 1), rank 1 the lowest and
/// ties sharing the average rank. The chance is the share of splits where
/// ω ≤ 0.5: the pick did no better than the middle on time it was not picked
/// on. `None` with fewer than 2 settings, or fewer than 2 stretches, or an
/// odd number of stretches.
pub fn pbo(blocks: &[Vec<f64>]) -> Option<f64> {
    let s = blocks.len();
    let n = blocks.first().map_or(0, |b| b.len());
    if n < 2 || s < 2 || s % 2 != 0 || s > 16 || blocks.iter().any(|b| b.len() != n) {
        return None;
    }
    let (mut splits, mut overfit) = (0usize, 0usize);
    for mask in 0u32..(1 << s) {
        if mask.count_ones() as usize != s / 2 {
            continue;
        }
        let sum = |inside: bool, k: usize| -> f64 {
            (0..s)
                .filter(|b| ((mask >> b) & 1 == 1) == inside)
                .map(|b| blocks[b][k])
                .sum()
        };
        let chosen: Vec<f64> = (0..n).map(|k| sum(true, k)).collect();
        let best = (0..n).fold(0, |b, k| if chosen[k] > chosen[b] { k } else { b });
        let judged: Vec<f64> = (0..n).map(|k| sum(false, k)).collect();
        let below = judged.iter().filter(|v| **v < judged[best]).count() as f64;
        let level = judged
            .iter()
            .enumerate()
            .filter(|(k, v)| *k != best && **v == judged[best])
            .count() as f64;
        let omega = (1.0 + below + 0.5 * level) / (n as f64 + 1.0);
        splits += 1;
        if omega <= 0.5 {
            overfit += 1;
        }
    }
    Some(overfit as f64 / splits as f64)
}

/// Each setting's R per stretch of time: `[from, to)` cut into `stretches`
/// equal parts, each closed trade counted in the part its signal candle
/// opened in. Row per stretch, column per setting (`per_setting[k]`).
pub fn r_by_stretch(
    per_setting: &[&[BacktestTrade]],
    from: i64,
    to: i64,
    stretches: usize,
) -> Vec<Vec<f64>> {
    let mut out = vec![vec![0.0; per_setting.len()]; stretches];
    if stretches == 0 || to <= from {
        return out;
    }
    let span = (to - from) as f64;
    for (k, trades) in per_setting.iter().enumerate() {
        for t in trades.iter().filter(|t| t.outcome != "open") {
            let at = (((t.time - from) as f64 / span) * stretches as f64)
                .floor()
                .clamp(0.0, (stretches - 1) as f64) as usize;
            out[at][k] += t.r;
        }
    }
    out
}

/// "Chance this result is luck: 34%", or why it cannot be told.
pub fn pbo_words(p: Option<f64>) -> String {
    match p {
        Some(p) => format!("Chance this result is luck: {}.", pct(p)),
        None => "Chance this result is luck: not enough trades to tell.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Side;

    /// Two settings over four stretches, worked by hand. A = [3, 0.1, 0, 0.2],
    /// B = [1, 1, 1, -1]. The six ways to choose two stretches:
    ///
    /// | picked on | A    | B | pick | judged on | A    | B | ω   |
    /// |-----------|------|---|------|-----------|------|---|-----|
    /// | 0,1       | 3.1  | 2 | A    | 2,3       | 0.2  | 0 | 2/3 |
    /// | 0,2       | 3.0  | 2 | A    | 1,3       | 0.3  | 0 | 2/3 |
    /// | 0,3       | 3.2  | 0 | A    | 1,2       | 0.1  | 2 | 1/3 |
    /// | 1,2       | 0.1  | 2 | B    | 0,3       | 3.2  | 0 | 1/3 |
    /// | 1,3       | 0.3  | 0 | A    | 0,2       | 3.0  | 2 | 2/3 |
    /// | 2,3       | 0.2  | 0 | A    | 0,1       | 3.1  | 2 | 2/3 |
    ///
    /// Two of six at or below a half: 1/3.
    #[test]
    fn the_chance_of_overfitting_matches_a_hand_worked_case() {
        let blocks = vec![
            vec![3.0, 1.0],
            vec![0.1, 1.0],
            vec![0.0, 1.0],
            vec![0.2, -1.0],
        ];
        let p = pbo(&blocks).unwrap();
        assert!((p - 1.0 / 3.0).abs() < 1e-12, "{p}");
        assert_eq!(pbo_words(Some(p)), "Chance this result is luck: 33%.");
    }

    #[test]
    fn a_setting_best_everywhere_is_never_luck_and_one_best_by_turns_always_is() {
        // C beats A beats B in every stretch: the pick always ranks top.
        let steady = vec![vec![1.0, 0.0, 2.0]; 4];
        assert_eq!(pbo(&steady), Some(0.0));
        // Each setting wins only its own stretch: the pick never holds.
        let turns = vec![
            vec![5.0, 0.0, 1.0],
            vec![0.0, 5.0, 1.0],
            vec![0.0, 0.0, 1.0],
            vec![0.0, 0.0, 1.0],
        ];
        assert_eq!(pbo(&turns), Some(1.0));
    }

    #[test]
    fn too_little_to_judge_says_so() {
        assert_eq!(pbo(&[vec![1.0], vec![2.0]]), None);
        assert_eq!(pbo(&[vec![1.0, 2.0], vec![2.0, 1.0], vec![0.0, 0.0]]), None);
        assert_eq!(
            pbo_words(None),
            "Chance this result is luck: not enough trades to tell."
        );
    }

    fn trade(time: i64, r: f64) -> BacktestTrade {
        BacktestTrade {
            time,
            side: Side::Buy,
            entry: 1.0,
            exit: 1.0,
            stop: 0.0,
            target: 0.0,
            r,
            reason: String::new(),
            outcome: "target".into(),
            entry_time: time,
            exit_time: time + 60,
            lots: 0.0,
            profit: 0.0,
            mae_r: 0.0,
            mfe_r: 0.0,
            strategy: String::new(),
            risk: 0.0,
        }
    }

    #[test]
    fn trades_fall_in_the_stretch_their_candle_opened_in() {
        let a = [
            trade(0, 1.0),
            trade(49, 2.0),
            trade(50, -1.0),
            trade(99, 0.5),
            BacktestTrade {
                outcome: "open".into(),
                ..trade(10, 9.0)
            },
        ];
        let b = [trade(75, 3.0)];
        let m = r_by_stretch(&[&a, &b], 0, 100, 2);
        assert_eq!(m, vec![vec![3.0, 0.0], vec![-0.5, 3.0]]);
    }

    #[test]
    fn robustness_splits_the_last_thirty_percent_and_reuses_the_gate() {
        // 20 trades over 0..1000: the last 30% starts at 700.
        let trades: Vec<BacktestTrade> = (0..20)
            .map(|i| trade(i * 50, if i % 3 == 0 { -1.0 } else { 1.5 }))
            .collect();
        let r = robustness(&trades, 0, 1000, 10_000.0, 1.0, 1, 0.0, 0).unwrap();
        assert_eq!(r.trades, 20);
        assert_eq!(r.holdout_from, 700);
        assert_eq!(r.evidence.holdout.closed, 6);
        assert_eq!(r.evidence.training.closed, 14);
        // Nets are R at 1% of 10,000.
        assert!(
            (r.evidence.training.net + r.evidence.holdout.net
                - trades.iter().map(|t| t.r * 100.0).sum::<f64>())
            .abs()
                < 1e-9
        );
        assert_eq!(r.monte_carlo.trades, 20);
        assert!(r.words.iter().any(|w| w.starts_with("Held-out test:")));
        assert!(r.deflated_sharpe.is_some());
        // Too few trades: nothing.
        assert!(robustness(&trades[..5], 0, 1000, 10_000.0, 1.0, 1, 0.0, 0).is_none());
    }
}
