//! Chronological selection with a separately reserved final holdout.
use super::portfolio::{self, Request, ResultSet};
use crate::rules::strategy::Strategy;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub id: String,
    pub strategies: Vec<Strategy>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Window {
    pub train_start_ms: i64,
    pub train_end_ms: i64,
    pub test_end_ms: i64,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct CompareRequest {
    pub portfolio: Request,
    pub candidates: Vec<Candidate>,
    pub folds: Vec<Window>,
    pub holdout_start_ms: i64,
    pub minimum_closed_trades: usize,
    pub stress_multiplier: f64,
}
#[derive(Serialize)]
pub struct Trial {
    pub candidate: String,
    pub train_net: f64,
    pub trades: usize,
    pub eligible: bool,
    /// This candidate's in-sample Sharpe. The spread of these across candidates
    /// is what sets the bar the winner has to clear: searching widely makes the
    /// best result flattering even when nothing works.
    #[serde(default)]
    pub sharpe: Option<f64>,
}
#[derive(Serialize)]
pub struct Fold {
    pub window: Window,
    pub trials: Vec<Trial>,
    pub selected: Option<String>,
    pub test: Option<ResultSet>,
}
#[derive(Serialize)]
pub struct Comparison {
    pub version: String,
    pub candidates: Vec<Candidate>,
    pub folds: Vec<Fold>,
    pub final_trials: Vec<Trial>,
    pub selected: Option<String>,
    pub holdout: Option<ResultSet>,
    pub stressed_holdout: Option<ResultSet>,
    pub initial_balance: f64,
    pub walk_forward_balance: f64,
    pub final_balance: f64,
    /// Gate-ready evidence for the selected candidate: what the walk-forward
    /// produced, in the form the live admission gate reads. This is what closes
    /// the loop between a backtest and permission to trade.
    #[serde(default)]
    pub evidence: Option<super::evidence::WalkForwardEvidence>,
    pub limitations: Vec<String>,
}
fn slice(
    base: &Request,
    start: i64,
    end: i64,
    trade_from: i64,
    balance: f64,
    candidate: &Candidate,
) -> Request {
    let mut r = base.clone();
    r.initial_balance = balance;
    r.trade_from_ms = trade_from;
    r.strategies = candidate.strategies.clone();
    r.ticks.retain(|t| t.time_ms >= start && t.time_ms < end);
    r
}
fn select(
    req: &CompareRequest,
    start: i64,
    end: i64,
) -> Result<(Vec<Trial>, Option<usize>), String> {
    let mut trials = vec![];
    let mut best: Option<(usize, f64)> = None;
    for (i, candidate) in req.candidates.iter().enumerate() {
        let r = portfolio::run(&slice(
            &req.portfolio,
            start,
            end,
            start,
            req.portfolio.initial_balance,
            candidate,
        ))?;
        let eligible = r.trades.len() >= req.minimum_closed_trades && r.net > 0.0;
        if eligible
            && best.is_none_or(|(previous, net)| {
                r.net > net || (r.net == net && candidate.id < req.candidates[previous].id)
            })
        {
            best = Some((i, r.net));
        }
        let nets: Vec<f64> = r.trades.iter().map(|t| t.net).collect();
        trials.push(Trial {
            candidate: candidate.id.clone(),
            train_net: r.net,
            trades: r.trades.len(),
            eligible,
            sharpe: super::selection::track_record(&nets).map(|tr| tr.sharpe),
        });
    }
    Ok((trials, best.map(|b| b.0)))
}
pub fn run(req: &CompareRequest) -> Result<Comparison, String> {
    if req.candidates.is_empty()
        || req.candidates.len() > 50
        || req.folds.is_empty()
        || req.folds.len() > 30
        || req.minimum_closed_trades == 0
        || !req.stress_multiplier.is_finite()
        || !(1.0..=10.0).contains(&req.stress_multiplier)
    {
        return Err("invalid candidate, fold, sample or stress configuration".into());
    }
    let mut ids = std::collections::HashSet::new();
    if req.candidates.iter().any(|c| {
        c.id.is_empty()
            || !ids.insert(&c.id)
            || c.strategies.is_empty()
            || c.strategies.iter().any(|s| !s.enabled)
    }) {
        return Err(
            "candidates require unique IDs and explicitly enabled research strategies".into(),
        );
    }
    let start = req.portfolio.ticks.first().ok_or("no ticks")?.time_ms;
    let end = req
        .portfolio
        .ticks
        .last()
        .ok_or("no ticks")?
        .time_ms
        .checked_add(1)
        .ok_or("invalid final timestamp")?;
    let mut last_test_end = start;
    for w in &req.folds {
        if w.train_start_ms < start
            || w.train_start_ms >= w.train_end_ms
            || w.train_end_ms >= w.test_end_ms
            || w.train_end_ms < last_test_end
            || w.test_end_ms > req.holdout_start_ms
        {
            return Err("folds must be chronological, non-overlapping out of sample and strictly before the final holdout".into());
        }
        last_test_end = w.test_end_ms;
    }
    if req.holdout_start_ms <= start || req.holdout_start_ms >= end {
        return Err("holdout must reserve a nonempty final interval".into());
    }
    let mut balance = req.portfolio.initial_balance;
    let mut folds = vec![];
    for window in &req.folds {
        let (trials, best) = select(req, window.train_start_ms, window.train_end_ms)?;
        let selected = best.map(|i| req.candidates[i].id.clone());
        let test = if let Some(i) = best.filter(|_| balance > 0.0) {
            let result = portfolio::run(&slice(
                &req.portfolio,
                window.train_start_ms,
                window.test_end_ms,
                window.train_end_ms,
                balance,
                &req.candidates[i],
            ))?;
            balance = result.final_balance;
            Some(result)
        } else {
            None
        };
        folds.push(Fold {
            window: window.clone(),
            trials,
            selected,
            test,
        });
    }
    // The final choice observes development data only, never holdout outcomes.
    let (final_trials, best) = select(req, start, req.holdout_start_ms)?;
    let mut out=Comparison{version:"native-validation-v1".into(),candidates:req.candidates.clone(),folds,final_trials,
        selected:best.map(|i|req.candidates[i].id.clone()),holdout:None,stressed_holdout:None,initial_balance:req.portfolio.initial_balance,
        walk_forward_balance:balance,final_balance:balance,evidence:None,limitations:vec![
            "Selection ranks net training cash subject to the configured minimum sample; all supplied trials are retained.".into(),
            "Out-of-sample folds compound cash but liquidate at each fold boundary; positions do not carry between folds.".into(),
            "No eligible training candidate means staying in cash. This is not evidence that the next period will be profitable.".into(),
            "Do not change candidates after inspecting this holdout and continue calling it unseen data. Separate invocations are not a global experiment registry.".into(),
        ]};
    if let Some(i) = best.filter(|_| balance > 0.0) {
        let request = slice(
            &req.portfolio,
            start,
            end,
            req.holdout_start_ms,
            balance,
            &req.candidates[i],
        );
        let holdout = portfolio::run(&request)?;
        out.final_balance = holdout.final_balance;
        out.holdout = Some(holdout);
        let mut stress = request;
        for q in &mut stress.ticks {
            q.ask = q.bid + (q.ask - q.bid) * req.stress_multiplier;
        }
        for c in &mut stress.contracts {
            c.commission_per_lot_per_side *= req.stress_multiplier;
            c.slippage_ticks =
                c.slippage_ticks * req.stress_multiplier + (req.stress_multiplier - 1.0);
            for carry in [&mut c.carry_long_per_day, &mut c.carry_short_per_day] {
                *carry = if *carry < 0.0 {
                    *carry * req.stress_multiplier
                } else {
                    *carry / req.stress_multiplier
                };
            }
        }
        out.stressed_holdout = Some(portfolio::run(&stress)?);
    }
    out.evidence = build_evidence(req, &out);
    Ok(out)
}

/// Turn a finished walk-forward into the evidence the live admission gate reads.
///
/// Two choices worth stating. The **training** side is the walk-forward path --
/// every fold's out-of-sample result concatenated -- because that is what the
/// selection actually saw and what the holdout should be compared against. The
/// **holdout** is the reserved final window nothing was chosen on.
///
/// `trials` is the number of candidates searched, taken straight from the
/// request rather than asserted by the caller: the count that makes the deflated
/// Sharpe honest is the one the search really used.
fn build_evidence(
    req: &CompareRequest,
    out: &Comparison,
) -> Option<super::evidence::WalkForwardEvidence> {
    let holdout = out.holdout.as_ref()?;
    let holdout_nets: Vec<f64> = holdout.trades.iter().map(|t| t.net).collect();
    let training_nets: Vec<f64> = out
        .folds
        .iter()
        .filter_map(|f| f.test.as_ref())
        .flat_map(|r| r.trades.iter().map(|t| t.net))
        .collect();

    // The spread of Sharpes across everything that was tried. A search whose
    // candidates all performed alike sets a low bar; a scattered one sets a high
    // one, which is exactly right.
    let sharpes: Vec<f64> = out.final_trials.iter().filter_map(|t| t.sharpe).collect();
    let trial_sharpe_sd = if sharpes.len() > 1 {
        let mean = sharpes.iter().sum::<f64>() / sharpes.len() as f64;
        (sharpes.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / (sharpes.len() - 1) as f64)
            .sqrt()
    } else {
        0.0
    };

    Some(super::evidence::evidence_from_trades(
        &training_nets,
        &holdout_nets,
        req.candidates.len(),
        trial_sharpe_sd,
        req.portfolio.initial_balance,
        crate::engine::now_ms(),
    ))
}
