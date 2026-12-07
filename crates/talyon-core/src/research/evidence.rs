//! What a backtest has to prove before a strategy is allowed to trade money.
//!
//! A backtest number on its own is not evidence -- an in-sample fit will always
//! look good, because the parameters were chosen to make it look good. Evidence
//! is what survives out of sample. This module turns a walk-forward result (a
//! fit window and a held-out window the fit never saw) into a single verdict the
//! live engine can gate on, and it is deliberately hard to please:
//!
//! - **Out of sample or it does not count.** Only the holdout window is judged.
//!   The training window is kept solely to measure how much the edge decayed
//!   between them -- a fit that is wonderful in training and mediocre out of it
//!   is the signature of overfitting, and that gap is a first-class check here.
//! - **Enough trades to mean something.** A profit factor over three trades is
//!   noise wearing a suit.
//! - **It must clear costs, not just break even.** Profit factor 1.0 pays the
//!   spread to make nothing.
//!
//! Nothing here runs a backtest; it judges one. The replay engine produces the
//! two summaries, this decides whether they amount to permission.

use super::diagnostics::Summary;
use serde::{Deserialize, Serialize};

/// A walk-forward result: the fit window and the window the fit never saw.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WalkForwardEvidence {
    /// In-sample, where the parameters were chosen. Not judged, only compared.
    pub training: Summary,
    /// Out-of-sample. This is what is judged.
    pub holdout: Summary,
    /// When the walk-forward was produced, unix ms. Stale evidence is suspect.
    #[serde(default)]
    pub produced_ms: i64,
    /// How many configurations the search tried before keeping this one. `1`
    /// means a single pre-registered hypothesis. Declaring this honestly is what
    /// makes the deflation below meaningful.
    #[serde(default = "one_trial")]
    pub trials: usize,
    /// Spread of Sharpe ratios across the configurations tried. Feeds the bar
    /// the winner has to clear; `0.0` disables the deflation.
    #[serde(default)]
    pub trial_sharpe_sd: f64,
    /// The out-of-sample per-trade return series, summarised. Required for the
    /// deflated-Sharpe check; without it that check is skipped.
    #[serde(default)]
    pub holdout_record: Option<super::selection::TrackRecord>,
    /// The resampled drawdown distribution of the holdout, and the equity it was
    /// measured against. This is what answers "could this have ruined the
    /// account", which no single equity curve can.
    #[serde(default)]
    pub holdout_drawdown: Option<super::montecarlo::DrawdownStats>,
    /// The starting equity `holdout_drawdown` assumes. Ruin is only meaningful
    /// relative to a balance.
    #[serde(default)]
    pub equity_assumed: f64,
}

fn one_trial() -> usize {
    1
}

/// When a backtest result is enough to let a strategy trade on its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdmissionPolicy {
    /// Off by default: turning it on refuses to auto-run anything unproven, so
    /// it is opted into deliberately.
    #[serde(default)]
    pub require_walkforward: bool,
    /// Closed holdout trades required to judge at all.
    #[serde(default = "d_min_trades")]
    pub min_holdout_trades: usize,
    /// Holdout profit factor must exceed this.
    #[serde(default = "d_min_pf")]
    pub min_holdout_profit_factor: f64,
    /// Holdout expectancy (net per trade) must exceed this.
    #[serde(default = "d_min_expectancy")]
    pub min_holdout_expectancy: f64,
    /// How much the holdout profit factor may fall short of the training one,
    /// as a fraction. 0.5 means the holdout may be up to 50% worse before the
    /// gap itself is treated as overfitting. `None` disables the gap check.
    #[serde(default = "d_max_decay")]
    pub max_decay: Option<f64>,
    /// Evidence older than this many days is treated as absent. `0` never expires.
    #[serde(default = "d_max_age_days")]
    pub max_age_days: i64,
    /// Confidence the deflated Sharpe must reach, given how many configurations
    /// were searched. `None` skips the check. 0.95 is the usual institutional
    /// bar and is what stops the best-of-many-tries winner arming itself.
    #[serde(default = "d_min_selection")]
    pub min_selection_confidence: Option<f64>,
    /// The share of resampled orderings that may ruin the account. `None` skips
    /// the check. On a small balance this is the test that actually decides
    /// survival: an edge can be real and still be too big to carry.
    #[serde(default = "d_max_ruin")]
    pub max_probability_of_ruin: Option<f64>,
}

fn d_max_ruin() -> Option<f64> {
    Some(0.05)
}

fn d_min_selection() -> Option<f64> {
    Some(0.95)
}

fn d_min_trades() -> usize {
    10
}
fn d_min_pf() -> f64 {
    1.1
}
fn d_min_expectancy() -> f64 {
    0.0
}
fn d_max_decay() -> Option<f64> {
    Some(0.5)
}
fn d_max_age_days() -> i64 {
    45
}

impl Default for AdmissionPolicy {
    fn default() -> Self {
        AdmissionPolicy {
            require_walkforward: false,
            min_holdout_trades: d_min_trades(),
            min_holdout_profit_factor: d_min_pf(),
            min_holdout_expectancy: d_min_expectancy(),
            max_decay: d_max_decay(),
            max_age_days: d_max_age_days(),
            min_selection_confidence: d_min_selection(),
            max_probability_of_ruin: d_max_ruin(),
        }
    }
}

/// The verdict on one strategy's evidence.
#[derive(Debug, Clone, PartialEq)]
pub enum Admission {
    /// May trade on its own.
    Admitted,
    /// May not auto-trade, with the reason. It is never silenced beyond auto --
    /// a refused strategy can still be run by hand.
    Refused(String),
}

impl Admission {
    pub fn is_admitted(&self) -> bool {
        matches!(self, Admission::Admitted)
    }
    pub fn reason(&self) -> Option<&str> {
        match self {
            Admission::Admitted => None,
            Admission::Refused(why) => Some(why),
        }
    }
}

/// Summarise a window's per-trade net results into the shape the gate reads.
///
/// Only what the nets actually support is filled in: cost breakdowns are left at
/// zero because a net series cannot recover them, and inventing a split would be
/// a number nobody measured.
pub fn summarise_nets(nets: &[f64]) -> Summary {
    let mut s = Summary {
        closed: nets.len(),
        ..Default::default()
    };
    let (mut gross_win, mut gross_loss) = (0.0f64, 0.0f64);
    let (mut equity, mut peak, mut streak) = (0.0f64, 0.0f64, 0usize);
    for &n in nets {
        s.net += n;
        if n > 0.0 {
            s.wins += 1;
            gross_win += n;
            streak = 0;
        } else if n < 0.0 {
            s.losses += 1;
            gross_loss += -n;
            streak += 1;
            s.max_loss_streak = s.max_loss_streak.max(streak);
        }
        equity += n;
        peak = peak.max(equity);
        s.closed_trade_drawdown = s.closed_trade_drawdown.max(peak - equity);
    }
    s.expectancy = (!nets.is_empty()).then(|| s.net / nets.len() as f64);
    s.profit_factor = (gross_loss > 0.0).then(|| gross_win / gross_loss);
    s.net_without_best_win = nets
        .iter()
        .cloned()
        .fold(None::<f64>, |best, n| {
            Some(best.map_or(n, |b: f64| b.max(n)))
        })
        .map(|best| s.net - best.max(0.0));
    s
}

/// Build gate-ready evidence from a walk-forward's two windows.
///
/// This is the bridge between any replay engine and the admission gate: hand it
/// the per-trade nets from the fit window and the held-out window, say honestly
/// how many configurations were searched, and the result is something the live
/// engine can refuse or accept.
pub fn evidence_from_trades(
    training_nets: &[f64],
    holdout_nets: &[f64],
    trials: usize,
    trial_sharpe_sd: f64,
    starting_equity: f64,
    produced_ms: i64,
) -> WalkForwardEvidence {
    // A fixed seed: the same replay must always produce the same verdict.
    const SEED: u64 = 0x5EED_5EED;
    let drawdown = (!holdout_nets.is_empty()).then(|| {
        super::montecarlo::bootstrap_drawdowns(holdout_nets, starting_equity, 5_000, SEED)
    });
    WalkForwardEvidence {
        training: summarise_nets(training_nets),
        holdout: summarise_nets(holdout_nets),
        produced_ms,
        trials: trials.max(1),
        trial_sharpe_sd,
        holdout_record: super::selection::track_record(holdout_nets),
        holdout_drawdown: drawdown,
        equity_assumed: starting_equity,
    }
}

/// Decide whether a strategy's evidence permits auto-trading, as of `now_ms`.
pub fn admits(
    evidence: Option<&WalkForwardEvidence>,
    policy: &AdmissionPolicy,
    now_ms: i64,
) -> Admission {
    if !policy.require_walkforward {
        return Admission::Admitted;
    }
    let Some(ev) = evidence else {
        return Admission::Refused(
            "no walk-forward evidence; run a backtest before arming this strategy".into(),
        );
    };
    if policy.max_age_days > 0 && ev.produced_ms > 0 {
        let age_days = (now_ms - ev.produced_ms) / 86_400_000;
        if age_days > policy.max_age_days {
            return Admission::Refused(format!(
                "walk-forward evidence is {age_days} days old, past the {}-day limit; re-run it",
                policy.max_age_days
            ));
        }
    }
    let h = &ev.holdout;
    if h.closed < policy.min_holdout_trades {
        return Admission::Refused(format!(
            "only {} out-of-sample trades, need {}",
            h.closed, policy.min_holdout_trades
        ));
    }
    match h.profit_factor {
        Some(pf) if pf > policy.min_holdout_profit_factor => {}
        Some(pf) => {
            return Admission::Refused(format!(
                "out-of-sample profit factor {pf:.2} does not clear {:.2}",
                policy.min_holdout_profit_factor
            ));
        }
        None => {
            return Admission::Refused("out-of-sample result has no losing trades to price risk against; too thin to trust".into());
        }
    }
    match h.expectancy {
        Some(e) if e > policy.min_holdout_expectancy => {}
        _ => {
            return Admission::Refused(format!(
                "out-of-sample expectancy does not clear {:.2} per trade",
                policy.min_holdout_expectancy
            ));
        }
    }
    // Overfitting: a big drop from training to holdout means the fit found the
    // sample, not the market. Only penalise decay, never reward a holdout that
    // beat training (that is luck, not a fault).
    if let (Some(max_decay), Some(train_pf), Some(hold_pf)) =
        (policy.max_decay, ev.training.profit_factor, h.profit_factor)
        && train_pf > 0.0
    {
        let decay = (train_pf - hold_pf) / train_pf;
        if decay > max_decay {
            return Admission::Refused(format!(
                "profit factor decayed {:.0}% from training ({train_pf:.2}) to holdout ({hold_pf:.2}); likely overfit",
                decay * 100.0
            ));
        }
    }
    // Multiple testing: a winner drawn from a wide search has to clear the bar
    // that search itself creates, or it is not separable from the best of noise.
    if let (Some(required), Some(record)) =
        (policy.min_selection_confidence, ev.holdout_record.as_ref())
    {
        let verdict =
            super::selection::judge(record, ev.trials.max(1), ev.trial_sharpe_sd, required);
        if let super::selection::Selection::NotDistinguishable { reason, .. } = verdict {
            return Admission::Refused(reason);
        }
    }
    // Survivability. A real edge carried at the wrong size still ends the
    // account, and one equity curve cannot show that -- the resampled
    // orderings can.
    if let (Some(ceiling), Some(dd)) =
        (policy.max_probability_of_ruin, ev.holdout_drawdown.as_ref())
        && dd.probability_of_ruin > ceiling
    {
        return Admission::Refused(format!(
            "{:.1}% of resampled orderings would have ruined a {:.2} account, above the {:.1}% ceiling; the edge may be real but the size is not survivable",
            dd.probability_of_ruin * 100.0,
            ev.equity_assumed,
            ceiling * 100.0
        ));
    }
    Admission::Admitted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(closed: usize, pf: Option<f64>, expectancy: Option<f64>) -> Summary {
        Summary {
            closed,
            profit_factor: pf,
            expectancy,
            ..Default::default()
        }
    }

    fn evidence(
        train_pf: f64,
        hold_closed: usize,
        hold_pf: f64,
        hold_exp: f64,
    ) -> WalkForwardEvidence {
        WalkForwardEvidence {
            training: summary(100, Some(train_pf), Some(1.0)),
            holdout: summary(hold_closed, Some(hold_pf), Some(hold_exp)),
            produced_ms: 1_000_000_000_000,
            trials: 1,
            trial_sharpe_sd: 0.0,
            holdout_record: None,
            holdout_drawdown: None,
            equity_assumed: 0.0,
        }
    }

    fn on() -> AdmissionPolicy {
        AdmissionPolicy {
            require_walkforward: true,
            ..Default::default()
        }
    }

    const NOW: i64 = 1_000_000_100_000; // ~a minute after produced_ms

    #[test]
    fn a_disabled_gate_admits_anything() {
        assert!(admits(None, &AdmissionPolicy::default(), NOW).is_admitted());
    }

    #[test]
    fn no_evidence_is_refused_when_required() {
        let a = admits(None, &on(), NOW);
        assert!(!a.is_admitted());
        assert!(a.reason().unwrap().contains("no walk-forward evidence"));
    }

    #[test]
    fn a_convincing_holdout_is_admitted() {
        let ev = evidence(1.6, 25, 1.5, 1.2);
        assert!(admits(Some(&ev), &on(), NOW).is_admitted());
    }

    #[test]
    fn the_live_btc_breakout_would_be_refused() {
        // profit factor 0.71 over 16 out-of-sample trades -- the real result.
        let ev = evidence(1.3, 16, 0.71, -0.60);
        let a = admits(Some(&ev), &on(), NOW);
        assert!(a.reason().unwrap().contains("profit factor 0.71"));
    }

    #[test]
    fn too_few_out_of_sample_trades_is_refused() {
        let ev = evidence(2.0, 4, 3.0, 5.0);
        assert!(
            admits(Some(&ev), &on(), NOW)
                .reason()
                .unwrap()
                .contains("out-of-sample trades")
        );
    }

    #[test]
    fn breaking_even_out_of_sample_is_not_enough() {
        let ev = evidence(1.2, 20, 1.05, 0.1); // pf below the 1.1 floor
        assert!(!admits(Some(&ev), &on(), NOW).is_admitted());
    }

    #[test]
    fn a_big_train_to_holdout_drop_reads_as_overfit() {
        // Holdout clears the absolute floors, but fell 60% from training.
        let ev = evidence(4.0, 30, 1.4, 0.8);
        let a = admits(Some(&ev), &on(), NOW);
        assert!(a.reason().unwrap().contains("overfit"), "got {a:?}");
    }

    #[test]
    fn a_holdout_that_beats_training_is_not_punished() {
        // Decay is negative; that is luck, not a fault.
        let ev = evidence(1.2, 30, 1.8, 1.0);
        assert!(admits(Some(&ev), &on(), NOW).is_admitted());
    }

    #[test]
    fn stale_evidence_is_refused() {
        let ev = evidence(1.6, 25, 1.5, 1.2); // produced at 1_000_000_000_000
        let much_later = 1_000_000_000_000 + 60 * 86_400_000; // 60 days on
        assert!(
            admits(Some(&ev), &on(), much_later)
                .reason()
                .unwrap()
                .contains("days old")
        );
    }

    #[test]
    fn a_winner_of_a_wide_search_is_refused_even_with_a_good_holdout() {
        // Clears every absolute bar -- trades, profit factor, expectancy, no
        // decay -- but it is the best of 400 configurations whose Sharpes varied
        // widely. That is the claim the deflation exists to reject.
        let returns: Vec<f64> = (0..60)
            .map(|i| if i % 4 == 0 { -0.5 } else { 0.6 })
            .collect();
        let record = super::super::selection::track_record(&returns).unwrap();
        let ev = WalkForwardEvidence {
            training: summary(200, Some(1.5), Some(1.0)),
            holdout: summary(60, Some(1.45), Some(0.33)),
            produced_ms: 1_000_000_000_000,
            trials: 400,
            trial_sharpe_sd: 1.1,
            holdout_record: Some(record.clone()),
            holdout_drawdown: None,
            equity_assumed: 0.0,
        };
        let refused = admits(Some(&ev), &on(), NOW);
        assert!(
            !refused.is_admitted(),
            "a 400-trial winner must not arm itself"
        );
        assert!(refused.reason().unwrap().contains("400 trials"));

        // The identical record, declared as the single hypothesis it would have
        // been if nobody searched, is admitted.
        let honest = WalkForwardEvidence {
            trials: 1,
            trial_sharpe_sd: 0.0,
            ..ev
        };
        assert!(admits(Some(&honest), &on(), NOW).is_admitted());
    }

    #[test]
    fn summarising_nets_counts_what_the_nets_support() {
        let s = summarise_nets(&[2.0, -1.0, -1.0, 3.0, -0.5]);
        assert_eq!(s.closed, 5);
        assert_eq!(s.wins, 2);
        assert_eq!(s.losses, 3);
        assert!((s.net - 2.5).abs() < 1e-9);
        assert!((s.expectancy.unwrap() - 0.5).abs() < 1e-9);
        assert!((s.profit_factor.unwrap() - (5.0 / 2.5)).abs() < 1e-9);
        assert_eq!(s.max_loss_streak, 2);
        // Peak 2.0 then down to 0.0 before recovering: worst closed drawdown 2.0.
        assert!((s.closed_trade_drawdown - 2.0).abs() < 1e-9);
        // Strip the best win (3.0) and the rest is barely positive.
        assert!((s.net_without_best_win.unwrap() - (-0.5)).abs() < 1e-9);
    }

    #[test]
    fn an_empty_window_summarises_to_nothing_rather_than_a_guess() {
        let s = summarise_nets(&[]);
        assert_eq!(s.closed, 0);
        assert!(s.expectancy.is_none());
        assert!(s.profit_factor.is_none());
    }

    #[test]
    fn the_loop_closes_from_replay_output_to_a_verdict() {
        // A real edge, pre-registered: 80 out-of-sample trades, mostly winners.
        let training: Vec<f64> = (0..200)
            .map(|i| if i % 4 == 0 { -0.5 } else { 0.6 })
            .collect();
        let holdout: Vec<f64> = (0..80)
            .map(|i| if i % 4 == 0 { -0.5 } else { 0.55 })
            .collect();
        let ev = evidence_from_trades(&training, &holdout, 1, 0.0, 1_000.0, 1_000_000_000_000);
        assert_eq!(ev.holdout.closed, 80);
        assert!(
            ev.holdout_record.is_some(),
            "the record must be built for the deflation"
        );
        assert!(
            admits(Some(&ev), &on(), NOW).is_admitted(),
            "a genuine pre-registered edge should arm"
        );

        // The same replay output, honestly declared as the winner of a wide
        // search, no longer arms itself.
        let searched =
            evidence_from_trades(&training, &holdout, 400, 1.1, 1_000.0, 1_000_000_000_000);
        assert!(!admits(Some(&searched), &on(), NOW).is_admitted());
    }

    #[test]
    fn a_real_edge_carried_too_big_is_refused_as_unsurvivable() {
        // A genuine positive edge: wins outnumber losses and the expectancy is
        // clearly positive. But each loss is a quarter of a 100-unit account, so
        // a plausible run of them ends it. One equity curve that happened to end
        // green would never show this; the resampled orderings do.
        let training: Vec<f64> = (0..200)
            .map(|i| if i % 3 == 0 { -25.0 } else { 20.0 })
            .collect();
        let holdout: Vec<f64> = (0..60)
            .map(|i| if i % 3 == 0 { -25.0 } else { 20.0 })
            .collect();

        let too_big = evidence_from_trades(&training, &holdout, 1, 0.0, 100.0, 1_000_000_000_000);
        let verdict = admits(Some(&too_big), &on(), NOW);
        assert!(
            !verdict.is_admitted(),
            "an unsurvivable size must be refused: {verdict:?}"
        );
        assert!(verdict.reason().unwrap().contains("ruined"), "{verdict:?}");

        // The identical edge against an account big enough to carry it.
        let carried = evidence_from_trades(&training, &holdout, 1, 0.0, 5_000.0, 1_000_000_000_000);
        assert!(admits(Some(&carried), &on(), NOW).is_admitted());
    }

    #[test]
    fn a_losing_holdout_from_replay_is_refused() {
        // The shape of the live BTC breakout: more losers than winners.
        let training: Vec<f64> = (0..100)
            .map(|i| if i % 3 == 0 { 2.0 } else { -0.8 })
            .collect();
        let holdout: Vec<f64> = (0..16)
            .map(|i| if i % 4 == 0 { 3.0 } else { -1.4 })
            .collect();
        let ev = evidence_from_trades(&training, &holdout, 1, 0.0, 1_000.0, 1_000_000_000_000);
        assert!(!admits(Some(&ev), &on(), NOW).is_admitted());
    }

    #[test]
    fn a_thin_holdout_with_no_losses_is_too_thin_to_trust() {
        let ev = WalkForwardEvidence {
            training: summary(100, Some(1.5), Some(1.0)),
            holdout: summary(12, None, Some(2.0)),
            produced_ms: 1_000_000_000_000,
            ..Default::default()
        };
        assert!(
            admits(Some(&ev), &on(), NOW)
                .reason()
                .unwrap()
                .contains("no losing trades")
        );
    }
}
