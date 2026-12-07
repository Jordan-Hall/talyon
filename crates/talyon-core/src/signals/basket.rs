//! A basket of layers, managed as one trade.
//!
//! The existing rules decide each position's stop on its own merits, which is
//! right for a trade you opened yourself. A layered signal is not that: the
//! legs share an idea, a risk budget and an exit, and "risk-free at +20 pips"
//! means the basket is twenty pips up overall — not that some leg is.
//!
//! So this computes one number for the whole basket and hands out the stop
//! each leg needs to express it. It returns desired stops and nothing else:
//! the engine still resolves them against every other rule by taking whichever
//! is tightest, so nothing here can loosen a stop another rule has set.

use serde::{Deserialize, Serialize};

use crate::model::{Side, SymbolSpec};

use super::{AfterBreakeven, ChannelConfig};

/// One filled leg of a basket, as the broker holds it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Leg {
    pub ticket: i64,
    pub entry: f64,
    pub volume: f64,
    /// The stop the broker currently holds for this leg. Zero means none.
    pub stop: f64,
}

/// What the basket wants doing, in the only terms the engine acts on.
#[derive(Debug, Clone, PartialEq)]
pub struct Intent {
    /// The stop each leg should hold, for the legs that need a change.
    pub stops: Vec<(i64, f64)>,
    /// True once the basket has reached the point where it is risk-free, so
    /// the caller can record it and say so once rather than every tick.
    pub risk_free: bool,
    /// Volume-weighted average entry: the price at which the basket as a whole
    /// breaks even.
    pub breakeven: f64,
    /// Where the basket is now, in pips, weighted by leg size.
    pub net_pips: f64,
}

/// The price at which the basket, taken together, is level.
///
/// Weighted by volume because that is what "together" means: two lots at 4300
/// and one at 4280 break even at 4293.33, not at 4290.
pub fn breakeven(legs: &[Leg]) -> f64 {
    let vol: f64 = legs.iter().map(|l| l.volume).sum();
    if vol <= 0.0 {
        return 0.0;
    }
    legs.iter().map(|l| l.entry * l.volume).sum::<f64>() / vol
}

/// How far the basket is onside, in pips of its own instrument.
///
/// Pips, not points, and per instrument: a pip is 0.1 on gold and 1.0 on
/// bitcoin, so one threshold in pips means the same distance on both, and one
/// threshold in points would not.
pub fn net_pips(legs: &[Leg], price: f64, side: Side, spec: &SymbolSpec) -> f64 {
    let pip = spec.pip_size();
    let vol: f64 = legs.iter().map(|l| l.volume).sum();
    if pip <= 0.0 || vol <= 0.0 {
        return 0.0;
    }
    legs.iter()
        .map(|l| (price - l.entry) * side.sign() / pip * l.volume)
        .sum::<f64>()
        / vol
}

/// What to do with the basket at this price.
///
/// Below the trigger it asks for nothing: a signal's own stop is the provider's
/// business until the trade has paid for the right to be protected. At or above
/// it, every leg goes to the basket's breakeven price, and then — depending on
/// the channel — a single trailing stop follows price for the basket as a
/// whole.
pub fn manage(
    legs: &[Leg],
    price: f64,
    side: Side,
    spec: &SymbolSpec,
    cfg: &ChannelConfig,
) -> Intent {
    let pip = spec.pip_size();
    let be = breakeven(legs);
    let net = net_pips(legs, price, side, spec);
    let mut intent = Intent {
        stops: Vec::new(),
        risk_free: false,
        breakeven: be,
        net_pips: net,
    };
    // How far this trade is actually risking, in its own pips. Once a stop has
    // been tightened this shrinks, but by then the trigger below has already
    // been passed, so the protection never un-triggers.
    let risk_pips = legs
        .iter()
        .filter(|l| l.stop > 0.0)
        .map(|l| (l.entry - l.stop).abs() / pip)
        .fold(0.0, f64::max);
    let trigger = if cfg.breakeven_at_r > 0.0 && risk_pips > 0.0 {
        cfg.breakeven_at_r * risk_pips
    } else {
        cfg.breakeven_at_pips
    };
    let measured = if cfg.breakeven_on_total && pip > 0.0 {
        legs.iter()
            .map(|l| (price - l.entry) * side.sign() / pip)
            .sum::<f64>()
    } else {
        net
    };
    if legs.is_empty() || pip <= 0.0 || measured < trigger {
        return intent;
    }
    intent.risk_free = true;

    let sign = side.sign();
    // Breakeven first, then the trail, and whichever is further in our favour
    // wins — the basket never gives back protection it has already taken.
    let mut want = be;
    if cfg.trailing_allowed
        && matches!(
            cfg.after_breakeven,
            AfterBreakeven::Trail | AfterBreakeven::BankHalfThenTrail
        )
    {
        let distance = if cfg.trail_r > 0.0 && risk_pips > 0.0 {
            cfg.trail_r * risk_pips
        } else {
            cfg.trail_pips
        };
        let trailed = price - sign * distance * pip;
        if (trailed - want) * sign > 0.0 {
            want = trailed;
        }
    }

    for leg in legs {
        // Only tighten, and only by a step worth an order: every modify is a
        // round trip to the broker, and a stop that creeps by a tenth of a pip
        // costs more in requests than it saves in risk.
        let improvement = if leg.stop == 0.0 {
            f64::INFINITY
        } else {
            (want - leg.stop) * sign / pip
        };
        if improvement >= cfg.trail_step_pips.max(0.0)
            || (leg.stop == 0.0 && (want - leg.entry) * sign >= 0.0)
        {
            intent.stops.push((leg.ticket, want));
        }
    }
    intent
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(symbol: &str, digits: u32, point: f64, reference: f64) -> SymbolSpec {
        SymbolSpec {
            reference_price: reference,
            symbol: symbol.to_string(),
            digits,
            point,
            tick_size: point,
            tick_value: 1.0,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 100.0,
            contract_size: 100.0,
            ..Default::default()
        }
    }

    fn gold() -> SymbolSpec {
        // Two digits, so a point is 0.01 and a pip is 0.1.
        spec("XAUUSD", 2, 0.01, 4300.0)
    }

    fn btc() -> SymbolSpec {
        // Two digits but priced in the tens of thousands, so a pip is 1.0.
        spec("BTCUSD", 2, 0.01, 76_000.0)
    }

    fn cfg() -> ChannelConfig {
        let mut c = ChannelConfig::new(-100, "test");
        c.breakeven_at_pips = 20.0;
        c.trail_pips = 30.0;
        c.trail_step_pips = 5.0;
        c
    }

    /// Gold with a channel's $10 stop: entry 4300, stop 4290, so 100 pips of
    /// risk at a $0.10 pip.
    fn ten_dollar_stop() -> Vec<Leg> {
        vec![Leg {
            ticket: 1,
            entry: 4300.0,
            volume: 0.01,
            stop: 4290.0,
        }]
    }

    #[test]
    fn a_fixed_pip_trigger_protects_far_too_early_on_a_wide_stop() {
        // 20 pips is $2.00 — a fifth of what the trade is risking. This is the
        // behaviour the R trigger exists to replace, pinned so the difference
        // is visible rather than asserted.
        let legs = ten_dollar_stop();
        let got = manage(&legs, 4302.0, Side::Buy, &gold(), &cfg());
        assert!(got.risk_free, "protected at 0.2R");
    }

    #[test]
    fn an_r_trigger_waits_until_the_trade_has_made_what_it_risked() {
        let mut c = cfg();
        c.breakeven_at_r = 1.0;
        let legs = ten_dollar_stop();
        // $2 up: a fifth of the risk. Leave it alone.
        assert!(!manage(&legs, 4302.0, Side::Buy, &gold(), &c).risk_free);
        // $9.90 up: still short of 1R.
        assert!(!manage(&legs, 4309.9, Side::Buy, &gold(), &c).risk_free);
        // $10 up: it has made what it was risking. Protect now.
        assert!(manage(&legs, 4310.0, Side::Buy, &gold(), &c).risk_free);
    }

    #[test]
    fn an_r_trail_scales_its_leash_to_the_stop() {
        let mut c = cfg();
        c.breakeven_at_r = 1.0;
        c.trail_r = 0.5;
        // 100 pips of risk, so the trail sits 50 pips ($5) behind price.
        let got = manage(&ten_dollar_stop(), 4330.0, Side::Buy, &gold(), &c);
        assert!(got.risk_free);
        assert_eq!(got.stops, vec![(1, 4325.0)]);
    }

    #[test]
    fn without_a_stop_to_measure_it_falls_back_to_pips() {
        let mut c = cfg();
        c.breakeven_at_r = 1.0;
        c.trail_r = 0.5;
        // No stop on the leg: there is no R, so the pip trigger still applies
        // rather than the trade going unprotected forever.
        let legs = vec![Leg {
            ticket: 1,
            entry: 4300.0,
            volume: 0.01,
            stop: 0.0,
        }];
        assert!(manage(&legs, 4302.0, Side::Buy, &gold(), &c).risk_free);
    }

    #[test]
    fn the_r_settings_are_off_unless_asked_for() {
        let c = ChannelConfig::new(-100, "test");
        assert_eq!((c.breakeven_at_r, c.trail_r), (0.0, 0.0));
    }

    #[test]
    fn breakeven_is_weighted_by_size() {
        let legs = vec![
            Leg {
                ticket: 1,
                entry: 4300.0,
                volume: 0.02,
                stop: 0.0,
            },
            Leg {
                ticket: 2,
                entry: 4280.0,
                volume: 0.01,
                stop: 0.0,
            },
        ];
        assert!((breakeven(&legs) - 4293.333).abs() < 0.01);
    }

    #[test]
    fn one_leg_in_profit_does_not_make_the_basket_risk_free() {
        // The near leg is 30 pips up, the far leg 30 down: overall, nothing.
        let legs = vec![
            Leg {
                ticket: 1,
                entry: 4290.0,
                volume: 0.01,
                stop: 0.0,
            },
            Leg {
                ticket: 2,
                entry: 4296.0,
                volume: 0.01,
                stop: 0.0,
            },
        ];
        let intent = manage(&legs, 4293.0, Side::Buy, &gold(), &cfg());
        assert!(!intent.risk_free);
        assert!(intent.stops.is_empty());
    }

    #[test]
    fn the_whole_basket_goes_to_its_own_breakeven() {
        let legs = vec![
            Leg {
                ticket: 1,
                entry: 4290.0,
                volume: 0.01,
                stop: 0.0,
            },
            Leg {
                ticket: 2,
                entry: 4292.0,
                volume: 0.01,
                stop: 0.0,
            },
        ];
        // Breakeven is 4291.0; +20 pips is 4293.0.
        let intent = manage(&legs, 4293.0, Side::Buy, &gold(), &cfg());
        assert!(intent.risk_free);
        assert_eq!(intent.stops.len(), 2);
        // 20 pips onside with a 30-pip trail would be behind breakeven, so
        // breakeven wins and both legs get the same price.
        for (_, stop) in &intent.stops {
            assert!((stop - 4291.0).abs() < 1e-9, "{stop}");
        }
    }

    #[test]
    fn the_trail_takes_over_once_it_is_ahead_of_breakeven() {
        let legs = vec![Leg {
            ticket: 1,
            entry: 4290.0,
            volume: 0.01,
            stop: 4290.0,
        }];
        // 50 pips up: price 4295.0, a 30-pip trail sits at 4292.0, which is
        // ahead of the 4290.0 breakeven.
        let intent = manage(&legs, 4295.0, Side::Buy, &gold(), &cfg());
        assert_eq!(intent.stops, vec![(1, 4292.0)]);
    }

    #[test]
    fn a_stop_never_loosens_and_never_creeps() {
        let mut c = cfg();
        c.trail_step_pips = 5.0;
        let legs = vec![Leg {
            ticket: 1,
            entry: 4290.0,
            volume: 0.01,
            stop: 4292.0,
        }];
        // The trail would come out at 4292.3 — three tenths of a pip better,
        // which is not worth an order.
        let intent = manage(&legs, 4295.3, Side::Buy, &gold(), &c);
        assert!(intent.stops.is_empty());
        // A hundred pips up it is worth one.
        let intent = manage(&legs, 4300.0, Side::Buy, &gold(), &c);
        assert_eq!(intent.stops, vec![(1, 4297.0)]);
    }

    #[test]
    fn a_sell_basket_is_the_mirror_of_a_buy() {
        let legs = vec![
            Leg {
                ticket: 1,
                entry: 4300.0,
                volume: 0.01,
                stop: 0.0,
            },
            Leg {
                ticket: 2,
                entry: 4302.0,
                volume: 0.01,
                stop: 0.0,
            },
        ];
        // Breakeven 4301.0, and a sell is onside when price falls: 20 pips is
        // 4299.0.
        let intent = manage(&legs, 4299.0, Side::Sell, &gold(), &cfg());
        assert!(intent.risk_free);
        for (_, stop) in &intent.stops {
            assert!((stop - 4301.0).abs() < 1e-9, "{stop}");
        }
    }

    #[test]
    fn twenty_pips_is_the_same_distance_on_gold_and_on_bitcoin() {
        // The point of expressing the trigger in pips: one setting, two
        // instruments, and the same fraction of a normal day's range on each.
        let g = vec![Leg {
            ticket: 1,
            entry: 4290.0,
            volume: 0.01,
            stop: 0.0,
        }];
        let b = vec![Leg {
            ticket: 2,
            entry: 76_000.0,
            volume: 0.01,
            stop: 0.0,
        }];
        // Gold: 20 pips is 2.00. Bitcoin: 20 pips is 20.00.
        assert!(manage(&g, 4292.0, Side::Buy, &gold(), &cfg()).risk_free);
        assert!(!manage(&g, 4291.9, Side::Buy, &gold(), &cfg()).risk_free);
        assert!(manage(&b, 76_020.0, Side::Buy, &btc(), &cfg()).risk_free);
        assert!(!manage(&b, 76_019.0, Side::Buy, &btc(), &cfg()).risk_free);
    }

    #[test]
    fn holding_after_breakeven_stays_at_breakeven() {
        let mut c = cfg();
        c.after_breakeven = AfterBreakeven::Hold;
        let legs = vec![Leg {
            ticket: 1,
            entry: 4290.0,
            volume: 0.01,
            stop: 0.0,
        }];
        // A long way up, and it still only asks for breakeven.
        let intent = manage(&legs, 4310.0, Side::Buy, &gold(), &c);
        assert_eq!(intent.stops, vec![(1, 4290.0)]);
    }
}

/// The take-profit the broker should hold for these posted targets.
pub fn broker_target(targets: &[f64], policy: &super::ExitPolicy) -> f64 {
    if targets.is_empty() || (policy.broker_target == 0 && !policy.to_last_target) {
        return 0.0;
    }
    if policy.to_last_target {
        return targets[targets.len() - 1];
    }
    targets[(policy.broker_target - 1).min(targets.len() - 1)]
}

/// The basket's pips added across its legs, each leg counted in units of the
/// first leg's lots: 0.01 at +20 and 0.02 at -10 is +20 - 20 = 0.
pub fn total_units_pips(legs: &[Leg], price: f64, side: Side, pip: f64) -> f64 {
    let Some(first) = legs.iter().min_by_key(|l| l.ticket) else {
        return 0.0;
    };
    if pip <= 0.0 || first.volume <= 0.0 {
        return 0.0;
    }
    legs.iter()
        .map(|l| (price - l.entry) * side.sign() / pip * l.volume / first.volume)
        .sum()
}

/// Each entry's place from the best: the deepest buy (lowest) or deepest
/// sell (highest) is 0. Ties keep their order.
pub fn depth_ranks(entries: &[f64], side: Side) -> Vec<usize> {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by(|a, b| {
        ((entries[*a] - entries[*b]) * side.sign())
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cmp(b))
    });
    let mut ranks = vec![0; entries.len()];
    for (rank, i) in order.into_iter().enumerate() {
        ranks[i] = rank;
    }
    ranks
}

/// The target a layer at `rank` from the deepest closes at, when layers
/// carry one target each; the furthest target once there are more layers.
pub fn staggered_target(targets: &[f64], rank: usize) -> f64 {
    if targets.is_empty() {
        0.0
    } else {
        targets[rank.min(targets.len() - 1)]
    }
}

/// How many of the posted targets price has reached.
pub fn targets_reached(targets: &[f64], price: f64, side: Side) -> usize {
    targets
        .iter()
        .filter(|t| (price - **t) * side.sign() >= 0.0)
        .count()
}

/// Where the stops belong once `reached` targets have printed, or None when the
/// policy leaves them alone. The caller only ever moves a stop that improves.
pub fn ladder_stop(
    targets: &[f64],
    reached: usize,
    first_entry: f64,
    side: Side,
    pip: f64,
    policy: &super::ExitPolicy,
) -> Option<f64> {
    let locked = policy
        .lock_at_first_pips
        .map(|p| first_entry + side.sign() * p * pip);
    match reached {
        0 => None,
        1 => locked,
        n if policy.ladder => {
            let behind = policy.ladder_behind.max(1);
            if n > behind {
                targets.get(n - 1 - behind).copied()
            } else {
                locked
            }
        }
        _ => locked,
    }
}

/// What this channel does with its entries at TP1. A channel that manages
/// its own trade keeps its way: one holding its stop after breakeven (Forum's
/// "hold"), and one closing at its targets by a take-profit plan or one target
/// per entry.
pub fn at_first_target(cfg: &super::ChannelConfig) -> super::AtFirstTarget {
    if cfg.after_breakeven == super::AfterBreakeven::Hold
        || cfg.exit.stagger_targets
        || super::take_profit::active(cfg)
    {
        super::AtFirstTarget::LockOnly
    } else {
        cfg.exit.at_first_target
    }
}

/// The open legs to close when TP1 prints: none, every one, or every one but
/// the first entry (the lowest ticket, placed first, nearest the call).
pub fn first_target_closes(legs: &[Leg], at_first: super::AtFirstTarget) -> Vec<i64> {
    use super::AtFirstTarget::*;
    let first = legs.iter().map(|l| l.ticket).min();
    match at_first {
        LockOnly => Vec::new(),
        CloseAll => legs.iter().map(|l| l.ticket).collect(),
        CloseAllButFirst => legs
            .iter()
            .map(|l| l.ticket)
            .filter(|t| Some(*t) != first)
            .collect(),
    }
}

#[cfg(test)]
mod first_target_tests {
    use super::*;
    use crate::signals::{
        AfterBreakeven, AtFirstTarget, ChannelConfig, ExitPolicy, take_profit::Step,
    };

    fn legs() -> Vec<Leg> {
        vec![
            Leg {
                ticket: 12,
                entry: 4334.0,
                volume: 0.01,
                stop: 4330.0,
            },
            Leg {
                ticket: 10,
                entry: 4340.0,
                volume: 0.01,
                stop: 4330.0,
            },
            Leg {
                ticket: 11,
                entry: 4337.0,
                volume: 0.01,
                stop: 4330.0,
            },
        ]
    }

    #[test]
    fn at_tp1_the_entries_after_the_first_close_by_default() {
        assert_eq!(AtFirstTarget::default(), AtFirstTarget::CloseAllButFirst);
        assert_eq!(
            first_target_closes(&legs(), AtFirstTarget::CloseAllButFirst),
            vec![12, 11]
        );
        assert_eq!(
            first_target_closes(&legs()[1..2], AtFirstTarget::CloseAllButFirst),
            Vec::<i64>::new(),
            "a lone entry runs on"
        );
        assert_eq!(
            first_target_closes(&legs(), AtFirstTarget::CloseAll),
            vec![12, 10, 11]
        );
        assert!(first_target_closes(&legs(), AtFirstTarget::LockOnly).is_empty());
    }

    #[test]
    fn a_channel_that_manages_its_own_trade_keeps_its_way() {
        let desk = ChannelConfig::new(1, "desk");
        assert_eq!(at_first_target(&desk), AtFirstTarget::CloseAllButFirst);
        let hold = ChannelConfig {
            after_breakeven: AfterBreakeven::Hold,
            ..desk.clone()
        };
        assert_eq!(at_first_target(&hold), AtFirstTarget::LockOnly);
        let stagger = ChannelConfig {
            exit: ExitPolicy {
                stagger_targets: true,
                ..Default::default()
            },
            ..desk.clone()
        };
        assert_eq!(at_first_target(&stagger), AtFirstTarget::LockOnly);
        let plan = ChannelConfig {
            take_profit_plan: vec![Step {
                target: 1,
                close_pct: 50.0,
                stop_after: Default::default(),
            }],
            ..desk.clone()
        };
        assert_eq!(at_first_target(&plan), AtFirstTarget::LockOnly);
        let chosen = ChannelConfig {
            exit: ExitPolicy {
                at_first_target: AtFirstTarget::LockOnly,
                ..Default::default()
            },
            ..desk
        };
        assert_eq!(at_first_target(&chosen), AtFirstTarget::LockOnly);
    }

    #[test]
    fn the_option_is_left_out_of_the_json_at_its_default_and_read_back() {
        let json = serde_json::to_value(ExitPolicy::default()).unwrap();
        assert!(json.get("at_first_target").is_none());
        let old: ExitPolicy = serde_json::from_str(
            r#"{"broker_target": 2, "lock_at_first_pips": 20.0, "ladder": true}"#,
        )
        .unwrap();
        assert_eq!(old.at_first_target, AtFirstTarget::CloseAllButFirst);
        let set: ExitPolicy = serde_json::from_str(r#"{"at_first_target": "close_all"}"#).unwrap();
        assert_eq!(set.at_first_target, AtFirstTarget::CloseAll);
        assert_eq!(
            serde_json::to_value(ExitPolicy {
                at_first_target: AtFirstTarget::LockOnly,
                ..Default::default()
            })
            .unwrap()["at_first_target"],
            "lock_only"
        );
    }
}

#[cfg(test)]
mod exit_policy_tests {
    use super::*;
    use crate::signals::ExitPolicy;

    const T: [f64; 3] = [4350.0, 4352.0, 4360.0];

    #[test]
    fn the_broker_holds_the_chosen_target_or_the_furthest_there_is() {
        let at = |n| {
            broker_target(
                &T,
                &ExitPolicy {
                    broker_target: n,
                    ..Default::default()
                },
            )
        };
        assert_eq!(at(0), 0.0);
        assert_eq!(at(1), 4350.0);
        assert_eq!(at(2), 4352.0);
        assert_eq!(at(9), 4360.0);
        assert_eq!(broker_target(&[], &ExitPolicy::default()), 0.0);
    }

    #[test]
    fn the_ladder_locks_the_first_rung_then_trails_one_target_behind() {
        let p = ExitPolicy {
            lock_at_first_pips: Some(5.0),
            ..Default::default()
        };
        assert_eq!(targets_reached(&T, 4353.0, Side::Buy), 2);
        assert_eq!(ladder_stop(&T, 0, 4345.0, Side::Buy, 0.1, &p), None);
        assert!((ladder_stop(&T, 1, 4345.0, Side::Buy, 0.1, &p).unwrap() - 4345.5).abs() < 1e-9);
        assert_eq!(ladder_stop(&T, 3, 4345.0, Side::Buy, 0.1, &p), Some(4352.0));
        let flat = ExitPolicy {
            ladder: false,
            lock_at_first_pips: None,
            ..p
        };
        assert_eq!(ladder_stop(&T, 3, 4345.0, Side::Buy, 0.1, &flat), None);
        // Two behind: nothing new at TP2, TP1 at TP3.
        let two = ExitPolicy {
            ladder_behind: 2,
            lock_at_first_pips: None,
            ..p
        };
        assert_eq!(ladder_stop(&T, 2, 4345.0, Side::Buy, 0.1, &two), None);
        assert_eq!(ladder_stop(&T, 3, 4345.0, Side::Buy, 0.1, &two), Some(T[0]));
    }
}

#[cfg(test)]
mod total_breakeven_tests {
    use super::*;
    use crate::signals::ChannelConfig;

    #[test]
    fn forty_overall_moves_every_layer_to_the_basket_breakeven() {
        let legs = [
            Leg {
                ticket: 1,
                entry: 4340.0,
                volume: 0.01,
                stop: 4330.0,
            },
            Leg {
                ticket: 2,
                entry: 4337.0,
                volume: 0.01,
                stop: 4330.0,
            },
            Leg {
                ticket: 3,
                entry: 4334.0,
                volume: 0.01,
                stop: 4330.0,
            },
        ];
        let mut cfg = ChannelConfig::new(1, "t");
        cfg.breakeven_at_pips = 40.0;
        cfg.after_breakeven = crate::signals::AfterBreakeven::Hold;
        // 4338.4: legs are -16, +14, +44 pips, +42 overall, +14 per leg.
        let price = 4338.4;
        assert!(
            manage(&legs, price, Side::Buy, &SymbolSpec::xauusd(), &cfg)
                .stops
                .is_empty(),
            "per leg it waits"
        );
        cfg.breakeven_on_total = true;
        let intent = manage(&legs, price, Side::Buy, &SymbolSpec::xauusd(), &cfg);
        assert_eq!(intent.stops.len(), 3, "every layer moves");
        assert!(
            intent.stops.iter().all(|(_, s)| (s - 4337.0).abs() < 1e-9),
            "to the combined breakeven: {:?}",
            intent.stops
        );
    }
}
