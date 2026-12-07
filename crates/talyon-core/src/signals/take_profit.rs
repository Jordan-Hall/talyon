//! Taking a trade off in pieces at the channel's own targets.
//!
//! "Half at TP1, twenty per cent at TP2, let the rest run" is decided per
//! channel before the trade, and carried out by the desk as each target
//! prints: a share of the position is closed at the market, the stop may move,
//! and what is left runs on the ladder and the trail as it always has.
//!
//! Every share is a share of the WHOLE position — everything the trade held
//! when TP1 printed, plus every leg that fills after that (a relayer the
//! channel adds on the pull-back) — and the plan is followed cumulatively: by
//! the time TP2 has printed, 70% of it should be gone. That is what makes a
//! share too small to close safe to skip. A 0.03-lot trade cannot close 50%
//! (0.015) at TP1, so it closes 0.01 and owes 0.005; at TP2 it owes 70% of
//! 0.03 less the 0.01 already gone, 0.011, so it closes 0.01 more. Nothing is
//! dropped, and nothing more than is open is ever closed — what cannot be
//! closed by the last step simply stays with the runner.
//!
//! Why a later fill joins the basis rather than riding outside the plan: the
//! plan reads what it has closed from the position (basis less open), so it
//! has to know the basis grew or it would take a new 0.10 relayer for 0.10
//! of its own shares NOT yet closed, and close too much at the next step.
//! Counting the fill in keeps "by TPn, this share of the trade is gone" true
//! for everything the trade held, which is what the channel's "half at TP1"
//! means to someone who added on the dip. Anything else that shrinks the
//! position — a stop on some legs, the channel's own "close half" — counts as
//! closed, so the plan owes that much less.
//!
//! One definition, used by the live desk and by the replay, so a backtest of
//! a plan measures the plan that runs.

use serde::{Deserialize, Serialize};

use crate::model::{Side, SymbolSpec};

use super::ChannelConfig;
use super::basket::{self, Leg};

/// One step of a plan: at this target, close this share of the original
/// position, and then do this with the stop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// The posted target, counting from 1.
    pub target: usize,
    /// Per cent of the original position to close there, 0 to 100. Zero is a
    /// step that only moves the stop.
    pub close_pct: f64,
    #[serde(default)]
    pub stop_after: StopAfter,
}

/// Where the stop goes once a step has been taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopAfter {
    /// Nothing extra: the exit policy's ladder moves it as it does today.
    #[default]
    Keep,
    /// Two pips past what is still open's average entry, as the channel's own
    /// "BE" is carried out, so costs do not turn it into a small loss.
    Breakeven,
    /// The target before this one; after TP1, breakeven.
    PreviousTarget,
}

/// How far one basket has got through its plan. Kept by basket id, across
/// restarts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    /// What every share is a share of: the lots the basket held when its
    /// first target printed, plus each leg that filled after that.
    pub basis: f64,
    /// How many steps have been carried out, in order.
    pub done: usize,
    /// The legs (by ticket) already in `basis`, so a leg that fills later is
    /// added once, and a leg a share was taken from is not added again.
    #[serde(default)]
    pub counted: Vec<i64>,
}

impl Progress {
    /// Bring the basis up to date with the legs open now: the first time, it
    /// is what is open; after that, each leg not seen before adds its lots.
    /// A basis kept before legs were counted takes today's legs as already in
    /// it, so a restart cannot count the same lots twice.
    pub fn count(&mut self, legs: &[Leg]) {
        if !(self.basis > 0.0) {
            self.basis = legs.iter().map(|l| l.volume).sum();
            self.counted = legs.iter().map(|l| l.ticket).collect();
            return;
        }
        if self.counted.is_empty() {
            self.counted = legs.iter().map(|l| l.ticket).collect();
            return;
        }
        for l in legs {
            if !self.counted.contains(&l.ticket) {
                self.basis += l.volume;
                self.counted.push(l.ticket);
            }
        }
    }
}

/// What is owed now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Due {
    /// Steps carried out once this is done.
    pub done: usize,
    /// Lots to close now, on the broker's volume step.
    pub close: f64,
    /// Lots owed that are too small to close, left for the next step or the
    /// runner.
    pub carried: f64,
}

/// What the plan owes at `reached` targets, or None when no new step is due.
///
/// What has already been closed is read from the position itself — the basis
/// less what is open — not from a count kept beside it. A lost reply or a
/// restart cannot then close a share twice.
/// With `whole`, a share owed that is too small to close takes the whole
/// position instead (`ChannelConfig::close_all_when_too_small`).
pub fn due(
    plan: &[Step],
    reached: usize,
    progress: &Progress,
    open: f64,
    spec: &SymbolSpec,
    whole: bool,
) -> Option<Due> {
    let done = plan
        .iter()
        .take_while(|s| s.target >= 1 && s.target <= reached)
        .count();
    if done <= progress.done || !(progress.basis > 0.0) || !open.is_finite() || open <= 0.0 {
        return None;
    }
    let pct: f64 = plan[..done]
        .iter()
        .map(|s| s.close_pct.clamp(0.0, 100.0))
        .sum::<f64>()
        .min(100.0);
    let closed = (progress.basis - open).max(0.0);
    let owed = (progress.basis * pct / 100.0 - closed).max(0.0);
    let close = if pct >= 100.0 - 1e-9 {
        open
    } else {
        crate::execution::floor_volume(owed.min(open), spec)
    };
    let close = if close + 1e-9 < spec.volume_min {
        if whole && owed > 1e-9 { open } else { 0.0 }
    } else {
        close
    };
    Some(Due {
        done,
        close,
        carried: (owed - close).max(0.0),
    })
}

/// The legs to close `volume` from, as (ticket, lots), deepest entry first:
/// each leg's share is taken whole where it can be, and no leg is left with
/// less than the broker will close later. May come to less than asked; the
/// rest is carried.
///
/// Which leg a share comes from does not change what the basket makes — the
/// sum of every entry times its lots is the same whichever leg closes — so the
/// order only has to be the same live and in the replay. Tickets are not: a
/// resting layer's ticket is given when it is placed, not when it fills.
pub fn allocate(legs: &[Leg], side: Side, volume: f64, spec: &SymbolSpec) -> Vec<(i64, f64)> {
    let entries: Vec<f64> = legs.iter().map(|l| l.entry).collect();
    let mut order: Vec<(usize, &Leg)> = basket::depth_ranks(&entries, side)
        .into_iter()
        .zip(legs)
        .collect();
    order.sort_by_key(|(rank, _)| *rank);
    let by_depth: Vec<(i64, f64)> = order
        .into_iter()
        .map(|(_, l)| (l.ticket, l.volume))
        .collect();
    split(&by_depth, volume, spec)
}

/// `volume` taken from `legs` in the order given, each amount on the broker's
/// volume step, never leaving a leg with a remainder below its minimum.
pub(crate) fn split(legs: &[(i64, f64)], volume: f64, spec: &SymbolSpec) -> Vec<(i64, f64)> {
    let mut left = volume;
    let mut out = Vec::new();
    for (ticket, lots) in legs {
        if left < spec.volume_min - 1e-9 {
            break;
        }
        let amount = crate::execution::floor_volume(left.min(*lots), spec);
        if amount < spec.volume_min - 1e-9 {
            continue;
        }
        let remainder = lots - amount;
        if remainder > 1e-9 && remainder < spec.volume_min - 1e-9 {
            continue;
        }
        out.push((*ticket, amount));
        left = (left - amount).max(0.0);
    }
    out
}

/// The stop the steps from `from` up to `to` ask for, the best of them for
/// the trade, or None when they leave it to the ladder. `legs` is what is
/// still open after the steps' closes. The caller only ever moves a stop that
/// improves, and never through the market.
pub fn stop_after(
    plan: &[Step],
    from: usize,
    to: usize,
    targets: &[f64],
    legs: &[Leg],
    side: Side,
    pip: f64,
) -> Option<f64> {
    let breakeven =
        || (!legs.is_empty()).then(|| basket::breakeven(legs) + side.sign() * 2.0 * pip);
    plan.get(from..to.min(plan.len()))?
        .iter()
        .filter_map(|s| match s.stop_after {
            StopAfter::Keep => None,
            StopAfter::Breakeven => breakeven(),
            StopAfter::PreviousTarget if s.target >= 2 => targets.get(s.target - 2).copied(),
            StopAfter::PreviousTarget => breakeven(),
        })
        .reduce(|a, b| if (b - a) * side.sign() > 0.0 { b } else { a })
}

/// Whether this channel is taking its trades off by a plan. Staggered targets
/// already close a layer per target, and the two cannot both own the volume,
/// so a channel with both set follows the stagger (and settings refuse it).
pub fn active(cfg: &ChannelConfig) -> bool {
    !cfg.take_profit_plan.is_empty() && !cfg.exit.stagger_targets
}

/// The take-profit the broker should hold, for every leg that shares one.
///
/// Without a plan this is the exit policy's choice. With one, a broker target
/// at or before the plan's last step would close the whole position there and
/// the runner would never run, so the broker holds the first posted target
/// beyond the last step, or none: "the rest runs" then means it runs on the
/// ladder and the trail. A broker target of 0 stays none.
pub fn broker_target(targets: &[f64], cfg: &ChannelConfig) -> f64 {
    let exit = &cfg.exit;
    let last = cfg
        .take_profit_plan
        .iter()
        .map(|s| s.target)
        .max()
        .unwrap_or(0);
    // When the plan closes 100% by its final step (e.g. 100% at TP1), there is
    // no runner past that step: place the broker TP right on that posted target
    // so the broker fills it directly without overshooting to TP2.
    let closes_all = cfg
        .take_profit_plan
        .iter()
        .map(|s| s.close_pct)
        .sum::<f64>()
        >= 100.0 - 1e-6;
    if active(cfg) && closes_all && last >= 1 {
        return targets.get(last - 1).copied().unwrap_or(0.0);
    }
    if active(cfg) && exit.to_last_target {
        // The rest rides to the call's furthest target, if it gave one past
        // the plan; otherwise it runs on its stop.
        return if targets.len() > last {
            targets[targets.len() - 1]
        } else {
            0.0
        };
    }
    if !active(cfg) || exit.broker_target == 0 {
        return basket::broker_target(targets, exit);
    }
    let n = exit.broker_target.max(last + 1);
    targets.get(n - 1).copied().unwrap_or(0.0)
}

/// Check a plan as the owner typed it. The engine trusts what passes.
pub fn validate(plan: &[Step]) -> Result<(), String> {
    let mut total = 0.0;
    let mut previous = 0;
    for (i, s) in plan.iter().enumerate() {
        let n = i + 1;
        if s.target < 1 {
            return Err(format!("step {n}: target must be 1 or more (TP1 is 1)"));
        }
        if s.target <= previous {
            return Err(format!(
                "step {n}: targets must go up, one step per target (TP{} after TP{previous})",
                s.target
            ));
        }
        if !s.close_pct.is_finite() || !(0.0..=100.0).contains(&s.close_pct) {
            return Err(format!("step {n}: close_pct must be between 0 and 100"));
        }
        total += s.close_pct;
        previous = s.target;
    }
    if total > 100.0 + 1e-9 {
        return Err(format!(
            "the steps close {total:.0}% in all; they can close at most 100%"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gold() -> SymbolSpec {
        SymbolSpec::xauusd()
    }
    fn step(target: usize, close_pct: f64) -> Step {
        Step {
            target,
            close_pct,
            stop_after: StopAfter::Keep,
        }
    }
    fn at(basis: f64, done: usize) -> Progress {
        Progress {
            basis,
            done,
            counted: Vec::new(),
        }
    }

    #[test]
    fn a_leg_that_fills_after_tp1_joins_the_basis_once() {
        let leg = |ticket, volume| Leg {
            ticket,
            entry: 4300.0,
            volume,
            stop: 0.0,
        };
        let mut p = Progress::default();
        p.count(&[leg(1, 0.10)]);
        assert_eq!((p.basis, p.counted.clone()), (0.10, vec![1]));
        // Half closed at TP1, then a 0.10 relayer fills: 0.20 in all.
        p.count(&[leg(1, 0.05), leg(2, 0.10)]);
        assert!((p.basis - 0.20).abs() < 1e-12);
        p.count(&[leg(1, 0.05), leg(2, 0.10)]);
        assert!((p.basis - 0.20).abs() < 1e-12, "seen once");
        // At TP2 (70%): 0.14 owed, 0.05 gone, 0.09 closes -- not 0.07 of
        // an original that no longer describes the trade, and not 0.14.
        let d = due(
            &[step(1, 50.0), step(2, 20.0)],
            2,
            &Progress { done: 1, ..p },
            0.15,
            &gold(),
            false,
        )
        .unwrap();
        assert!((d.close - 0.09).abs() < 1e-9, "{d:?}");
    }

    #[test]
    fn a_basis_kept_before_legs_were_counted_is_not_counted_twice() {
        let mut p = at(0.10, 1);
        p.count(&[Leg {
            ticket: 7,
            entry: 4300.0,
            volume: 0.05,
            stop: 0.0,
        }]);
        assert_eq!((p.basis, p.counted), (0.10, vec![7]));
    }

    #[test]
    fn half_at_tp1_and_a_fifth_at_tp2_leaves_the_rest_running() {
        let plan = [step(1, 50.0), step(2, 20.0)];
        let first = due(&plan, 1, &at(0.10, 0), 0.10, &gold(), false).unwrap();
        assert_eq!(first.done, 1);
        assert!((first.close - 0.05).abs() < 1e-9);
        let second = due(&plan, 2, &at(0.10, 1), 0.05, &gold(), false).unwrap();
        assert!((second.close - 0.02).abs() < 1e-9, "{second:?}");
        assert!(
            due(&plan, 3, &at(0.10, 2), 0.03, &gold(), false).is_none(),
            "the runner is not a step"
        );
    }

    #[test]
    fn a_share_too_small_to_close_is_carried_to_the_next_step() {
        let plan = [step(1, 20.0), step(2, 30.0)];
        let first = due(&plan, 1, &at(0.03, 0), 0.03, &gold(), false).unwrap();
        assert_eq!(first.close, 0.0);
        assert!((first.carried - 0.006).abs() < 1e-9);
        // 50% of 0.03 is 0.015, nothing closed yet: 0.01 closes.
        let second = due(&plan, 2, &at(0.03, 1), 0.03, &gold(), false).unwrap();
        assert!((second.close - 0.01).abs() < 1e-9);
        assert!((second.carried - 0.005).abs() < 1e-9);
    }

    #[test]
    fn a_minimum_lot_trade_keeps_its_whole_position_as_the_runner() {
        let plan = [step(1, 50.0), step(2, 20.0)];
        let d = due(&plan, 2, &at(0.01, 0), 0.01, &gold(), false).unwrap();
        assert_eq!((d.done, d.close), (2, 0.0));
        assert!((d.carried - 0.007).abs() < 1e-9);
    }

    #[test]
    fn a_small_account_closes_its_whole_minimum_lot_at_tp1_when_asked() {
        let plan = [step(1, 50.0)];
        let d = due(&plan, 1, &at(0.01, 0), 0.01, &gold(), true).unwrap();
        assert_eq!((d.done, d.close), (1, 0.01));
        // Bigger trades still take their share only.
        let d = due(&plan, 1, &at(0.04, 0), 0.04, &gold(), true).unwrap();
        assert_eq!(d.close, 0.02);
        // A step that closes nothing closes nothing.
        let d = due(&[step(1, 0.0)], 1, &at(0.01, 0), 0.01, &gold(), true).unwrap();
        assert_eq!(d.close, 0.0);
    }

    #[test]
    fn it_never_closes_more_than_is_open() {
        // The stop took half of it out before TP1: the plan cannot close what
        // is already gone.
        let d = due(&[step(1, 80.0)], 1, &at(0.10, 0), 0.03, &gold(), false).unwrap();
        assert!(d.close <= 0.03 + 1e-9);
        // A plan that sums to 100% closes whatever is left, exactly.
        let d = due(
            &[step(1, 60.0), step(2, 40.0)],
            2,
            &at(0.10, 1),
            0.037,
            &gold(),
            false,
        )
        .unwrap();
        assert!((d.close - 0.037).abs() < 1e-12);
    }

    #[test]
    fn a_gap_through_two_targets_takes_both_shares_at_once() {
        let plan = [step(1, 50.0), step(2, 20.0)];
        let d = due(&plan, 3, &at(0.10, 0), 0.10, &gold(), false).unwrap();
        assert_eq!(d.done, 2);
        assert!((d.close - 0.07).abs() < 1e-9);
    }

    #[test]
    fn a_closed_share_is_never_closed_twice() {
        // The reply to the close was lost and the step is asked again: what is
        // open says it is done.
        let plan = [step(1, 50.0)];
        let d = due(&plan, 1, &at(0.10, 0), 0.05, &gold(), false).unwrap();
        assert_eq!(d.close, 0.0);
    }

    #[test]
    fn the_deepest_layer_is_closed_first_and_no_leg_is_left_below_the_minimum() {
        let legs = [
            Leg {
                ticket: 1,
                entry: 4345.0,
                volume: 0.02,
                stop: 0.0,
            },
            Leg {
                ticket: 2,
                entry: 4335.0,
                volume: 0.02,
                stop: 0.0,
            },
        ];
        assert_eq!(
            allocate(&legs, Side::Buy, 0.03, &gold()),
            vec![(2, 0.02), (1, 0.01)]
        );
        let odd = SymbolSpec {
            volume_min: 0.02,
            ..gold()
        };
        // 0.03 of a 0.04 leg would leave 0.01, under this broker's minimum.
        assert!(
            allocate(
                &[Leg {
                    ticket: 1,
                    entry: 1.0,
                    volume: 0.04,
                    stop: 0.0
                }],
                Side::Buy,
                0.03,
                &odd
            )
            .is_empty()
        );
    }

    #[test]
    fn the_stop_goes_where_the_step_says() {
        let legs = [Leg {
            ticket: 1,
            entry: 4300.0,
            volume: 0.02,
            stop: 4290.0,
        }];
        let t = [4310.0, 4320.0, 4330.0];
        let with = |stop_after, target| {
            [Step {
                target,
                close_pct: 50.0,
                stop_after,
            }]
        };
        assert_eq!(
            stop_after(&with(StopAfter::Keep, 1), 0, 1, &t, &legs, Side::Buy, 0.1),
            None
        );
        assert!(
            (stop_after(
                &with(StopAfter::Breakeven, 1),
                0,
                1,
                &t,
                &legs,
                Side::Buy,
                0.1
            )
            .unwrap()
                - 4300.2)
                .abs()
                < 1e-9
        );
        assert!(
            (stop_after(
                &with(StopAfter::PreviousTarget, 1),
                0,
                1,
                &t,
                &legs,
                Side::Buy,
                0.1
            )
            .unwrap()
                - 4300.2)
                .abs()
                < 1e-9
        );
        assert_eq!(
            stop_after(
                &with(StopAfter::PreviousTarget, 3),
                0,
                1,
                &t,
                &legs,
                Side::Buy,
                0.1
            ),
            Some(4320.0)
        );
    }

    #[test]
    fn the_broker_target_moves_past_the_plan() {
        let t = [4310.0, 4320.0, 4330.0];
        let mut cfg = ChannelConfig::new(1, "t");
        assert_eq!(
            broker_target(&t, &cfg),
            4320.0,
            "no plan: the policy's own TP2"
        );
        cfg.take_profit_plan = vec![step(1, 50.0), step(2, 20.0)];
        assert_eq!(broker_target(&t, &cfg), 4330.0, "the rest runs to TP3");
        assert_eq!(
            broker_target(&t[..2], &cfg),
            0.0,
            "and with no TP3 it runs on the stop"
        );
        cfg.exit.broker_target = 0;
        assert_eq!(broker_target(&t, &cfg), 0.0);
    }

    #[test]
    fn a_full_close_plan_sets_the_broker_target_to_its_last_step() {
        let t = [3505.0, 3500.0, 3495.0, 3480.0];
        let mut cfg = ChannelConfig::new(1, "garnet");
        cfg.take_profit_plan = vec![step(1, 100.0)];
        assert_eq!(
            broker_target(&t, &cfg),
            3505.0,
            "100% at TP1 puts broker TP on TP1"
        );
        cfg.take_profit_plan = vec![step(1, 50.0), step(2, 50.0)];
        assert_eq!(
            broker_target(&t, &cfg),
            3500.0,
            "50% TP1 + 50% TP2 puts broker TP on TP2"
        );
    }

    #[test]
    fn a_plan_is_checked_before_it_is_kept() {
        assert!(validate(&[]).is_ok());
        assert!(validate(&[step(1, 50.0), step(2, 20.0)]).is_ok());
        assert!(validate(&[step(0, 50.0)]).unwrap_err().contains("target"));
        assert!(
            validate(&[step(2, 50.0), step(1, 20.0)])
                .unwrap_err()
                .contains("go up")
        );
        assert!(
            validate(&[step(1, 120.0)])
                .unwrap_err()
                .contains("between 0 and 100")
        );
        assert!(validate(&[step(1, -5.0)]).is_err());
        assert!(validate(&[step(1, f64::NAN)]).is_err());
        assert!(
            validate(&[step(1, 60.0), step(2, 50.0)])
                .unwrap_err()
                .contains("at most 100%")
        );
    }
}
