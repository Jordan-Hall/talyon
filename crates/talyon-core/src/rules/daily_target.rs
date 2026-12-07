//! Daily target: once the day is up by the configured amount, stop giving it
//! back.
//!
//! The latch itself lives in the engine, which owns the account snapshot and
//! the broker clock. What arrives here is the decision plus the cash each
//! position is expected to hold on to, and this turns that into stops.
//!
//! For each open position the stop goes to whichever is **tighter**:
//!
//! * a close trail, `trail_pct` of the price behind the current price; or
//! * the price at which that position's locked profit covers its share of the
//!   target.
//!
//! A position can only lock what it already has, so the share is allocated out
//! of positions that are actually in profit, and a position never gets a stop
//! the broker would refuse. As everywhere else, stops only ever tighten.

use super::{RuleContext, exit_price, stop_allowed};
use crate::model::{BrokerCommand, Position, Side, SymbolSpec};
use std::collections::HashMap;

/// The engine's verdict for this tick, shared by every symbol's rule pass.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DailyTarget {
    pub hit: bool,
    /// Cash each open position is asked to hold on to, by ticket. A position
    /// that cannot contribute — nothing in profit yet — is simply absent.
    pub floors: HashMap<i64, f64>,
}

/// Net open profit on a position, as the broker accounts for it.
pub fn net_open(p: &Position) -> f64 {
    p.profit + p.swap + p.commission
}

/// Split `required` cash across the positions that are in profit, in
/// proportion to what each is holding, never asking one for more than it has.
/// Positions not in profit are left out: a stop beyond the current price is
/// not a stop, it is a rejection.
pub fn allocate(required: f64, positions: &[Position]) -> HashMap<i64, f64> {
    let mut out = HashMap::new();
    if required <= 0.0 {
        return out;
    }
    let total: f64 = positions.iter().map(net_open).filter(|v| *v > 0.0).sum();
    if total <= 0.0 {
        return out;
    }
    for p in positions {
        let net = net_open(p);
        if net <= 0.0 {
            continue;
        }
        out.insert(p.ticket, (required * net / total).min(net));
    }
    out
}

/// The price at which this position's locked profit is `cash`.
fn price_for(spec: &SymbolSpec, p: &Position, cash: f64) -> Option<f64> {
    let per_pip = spec.pip_value(p.volume);
    if per_pip <= 0.0 {
        return None;
    }
    Some(spec.round_price(p.price_open + p.side.sign() * (cash / per_pip) * spec.pip_size()))
}

pub fn daily_target(ctx: &RuleContext) -> Vec<BrokerCommand> {
    let Some(target) = ctx.daily else {
        return vec![];
    };
    if !target.hit {
        return vec![];
    }
    let rule = &ctx.daily_rule;
    if rule.trail_pct <= 0.0 {
        return vec![];
    }
    let spec = ctx.spec;
    let pip = spec.pip_size();
    let mut out = Vec::new();
    for p in ctx.positions.iter().filter(|p| p.symbol == ctx.tick.symbol) {
        let px = exit_price(p, ctx.tick);
        // The distance is read off the price itself, so it means the same on
        // BTC at 76,000 as on gold at 4,300.
        let trail = spec.round_price(px - p.side.sign() * px * rule.trail_pct / 100.0);
        let floor = if rule.lock_target {
            target
                .floors
                .get(&p.ticket)
                .and_then(|c| price_for(spec, p, *c))
        } else {
            None
        };
        // Whichever locks more: furthest in the direction of profit.
        let desired = match floor {
            Some(f) if (f - trail) * p.side.sign() > 0.0 => f,
            _ => trail,
        };
        let step_pips = px * rule.step_pct / 100.0 / pip;
        if !improves(p, desired, pip, step_pips) || !stop_allowed(spec, p, ctx.tick, desired) {
            continue;
        }
        out.push(BrokerCommand::ModifyPosition {
            ticket: p.ticket,
            sl: desired,
            tp: p.tp,
        });
    }
    out
}

/// True when `desired` is tighter than the current stop by at least a step.
fn improves(p: &Position, desired: f64, pip: f64, step_pips: f64) -> bool {
    if p.sl <= 0.0 {
        return true;
    }
    let gained = (desired - p.sl) * p.side.sign() / pip;
    gained > 0.0 && gained >= step_pips.max(0.0)
}

/// Which of two stops locks more for this side. Reconciles the daily target
/// against breakeven and the ordinary trail.
pub fn tighter(side: Side, a: f64, b: f64) -> f64 {
    if a <= 0.0 {
        return b;
    }
    if b <= 0.0 {
        return a;
    }
    match side {
        Side::Buy => a.max(b),
        Side::Sell => a.min(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use crate::rules::RuleState;
    use crate::rules::testutil::*;
    use crate::settings::{DailyTargetRule, SymbolRules};

    fn run_with(
        spec: SymbolSpec,
        rule: &DailyTargetRule,
        target: &DailyTarget,
        positions: &[Position],
        tick: &Tick,
    ) -> Vec<BrokerCommand> {
        let rules = SymbolRules::default();
        let st = RuleState::default();
        daily_target(&RuleContext {
            spec: &spec,
            rules: &rules,
            tick,
            positions,
            orders: &[],
            levels: &[],
            state: &st,
            daily: Some(target),
            daily_rule: rule.clone(),
        })
    }

    fn run(
        rule: &DailyTargetRule,
        target: &DailyTarget,
        positions: &[Position],
        tick: &Tick,
    ) -> Vec<BrokerCommand> {
        run_with(SymbolSpec::xauusd(), rule, target, positions, tick)
    }

    /// `trail` is a percentage of the price, which is what makes one setting
    /// mean the same thing on gold and on BTC.
    fn rule(trail: f64) -> DailyTargetRule {
        DailyTargetRule {
            enabled: true,
            trail_pct: trail,
            step_pct: 0.0,
            ..Default::default()
        }
    }

    fn with_profit(mut p: Position, profit: f64) -> Position {
        p.profit = profit;
        p
    }

    #[test]
    fn does_nothing_until_the_target_latches() {
        let p = [with_profit(
            pos(1, Side::Buy, 2000.0, 1990.0, 0.0, 0.1),
            200.0,
        )];
        let target = DailyTarget {
            hit: false,
            floors: HashMap::new(),
        };
        assert!(run(&rule(0.5), &target, &p, &tick(2020.0)).is_empty());
    }

    #[test]
    fn trails_close_behind_price_once_hit() {
        // Bid 2020, so a 0.5% trail is 10.10 behind it.
        let p = [with_profit(
            pos(1, Side::Buy, 2000.0, 1990.0, 0.0, 0.1),
            200.0,
        )];
        let target = DailyTarget {
            hit: true,
            floors: HashMap::new(),
        };
        assert_eq!(
            run(&rule(0.5), &target, &p, &tick(2020.0)),
            vec![BrokerCommand::ModifyPosition {
                ticket: 1,
                sl: 2009.9,
                tp: 0.0
            }],
        );
    }

    #[test]
    fn the_floor_wins_when_the_trail_is_looser() {
        // Short from 2500, ask 2485.2, holding 148 cash at 0.1 lot (1.0/pip).
        let p = with_profit(pos(9, Side::Sell, 2500.0, 2550.0, 0.0, 0.1), 148.0);
        let t = Tick {
            symbol: "XAUUSD".into(),
            time_ms: 1,
            bid: 2485.0,
            ask: 2485.2,
        };
        // Lock 100 cash = 100 pips from entry = 2500 - 10.00 = 2490.0.
        let target = DailyTarget {
            hit: true,
            floors: HashMap::from([(9, 100.0)]),
        };
        // A 1.5% trail sits at 2522.48, far looser than the floor.
        assert_eq!(
            run(&rule(1.5), &target, std::slice::from_ref(&p), &t),
            vec![BrokerCommand::ModifyPosition {
                ticket: 9,
                sl: 2490.0,
                tp: 0.0
            }],
        );
        // A 0.02% trail sits at 2485.7, tighter than the floor, so it wins.
        assert_eq!(
            run(&rule(0.02), &target, &[p], &t),
            vec![BrokerCommand::ModifyPosition {
                ticket: 9,
                sl: 2485.7,
                tp: 0.0
            }],
        );
    }

    #[test]
    fn never_loosens_an_existing_stop() {
        // Stop already at 2019.0; a 1% trail would want 1999.8.
        let p = [with_profit(
            pos(1, Side::Buy, 1990.0, 2019.0, 0.0, 0.1),
            300.0,
        )];
        let target = DailyTarget {
            hit: true,
            floors: HashMap::new(),
        };
        assert!(run(&rule(1.0), &target, &p, &tick(2020.0)).is_empty());
    }

    #[test]
    fn respects_the_step_and_the_brokers_stops_level() {
        let mut stepped = rule(0.05);
        stepped.step_pct = 0.1;
        let p = [with_profit(
            pos(1, Side::Buy, 2000.0, 2018.0, 0.0, 0.1),
            200.0,
        )];
        let target = DailyTarget {
            hit: true,
            floors: HashMap::new(),
        };
        // A 0.05% trail wants 2018.99, only 9.9 pips better than 2018.00 —
        // under the 0.1% (20.2 pip) step.
        assert!(run(&stepped, &target, &p, &tick(2020.0)).is_empty());

        let mut spec = SymbolSpec::xauusd();
        spec.stops_level_points = 200; // 2.00, wider than the 1.01 trail
        assert!(run_with(spec, &rule(0.05), &target, &p, &tick(2020.0)).is_empty());
    }

    #[test]
    fn allocation_splits_by_what_each_position_holds() {
        let a = with_profit(pos(1, Side::Buy, 2000.0, 0.0, 0.0, 0.1), 90.0);
        let b = with_profit(pos(2, Side::Buy, 2000.0, 0.0, 0.0, 0.1), 10.0);
        let f = allocate(50.0, &[a, b]);
        assert!((f[&1] - 45.0).abs() < 1e-9, "{f:?}");
        assert!((f[&2] - 5.0).abs() < 1e-9, "{f:?}");
    }

    #[test]
    fn a_position_is_never_asked_for_more_than_it_holds() {
        let a = with_profit(pos(1, Side::Buy, 2000.0, 0.0, 0.0, 0.1), 90.0);
        let b = with_profit(pos(2, Side::Buy, 2000.0, 0.0, 0.0, 0.1), 10.0);
        let f = allocate(500.0, &[a, b]);
        assert!((f[&1] - 90.0).abs() < 1e-9, "{f:?}");
        assert!((f[&2] - 10.0).abs() < 1e-9, "{f:?}");
    }

    #[test]
    fn losing_positions_get_no_floor_at_all() {
        let a = with_profit(pos(1, Side::Buy, 2000.0, 0.0, 0.0, 0.1), 100.0);
        let b = with_profit(pos(2, Side::Buy, 2000.0, 0.0, 0.0, 0.1), -40.0);
        let f = allocate(50.0, &[a, b]);
        assert!((f[&1] - 50.0).abs() < 1e-9, "{f:?}");
        assert!(
            !f.contains_key(&2),
            "a losing position cannot lock anything: {f:?}"
        );
        let under_water = [with_profit(pos(3, Side::Buy, 2000.0, 0.0, 0.0, 0.1), -5.0)];
        assert!(allocate(50.0, &under_water).is_empty());
    }

    #[test]
    fn a_losing_position_still_gets_the_trail() {
        // No floor for it, but the day is banked, so it is still pulled in.
        let p = [with_profit(pos(4, Side::Buy, 2000.0, 0.0, 0.0, 0.1), -5.0)];
        let target = DailyTarget {
            hit: true,
            floors: HashMap::new(),
        };
        assert_eq!(
            run(&rule(0.5), &target, &p, &tick(2020.0)),
            vec![BrokerCommand::ModifyPosition {
                ticket: 4,
                sl: 2009.9,
                tp: 0.0
            }],
        );
    }

    /// The reason the trail is a percentage. A pip is 1.0 on BTC at 76,000 and
    /// 0.1 on gold at 4,300, so one shared pip count meant a $10 stop on one
    /// and a $1 stop on the other — both inside the noise, and BTC's broker
    /// reports no minimum stop distance, so nothing would have refused it.
    #[test]
    fn one_setting_means_the_same_distance_on_every_instrument() {
        let target = DailyTarget {
            hit: true,
            floors: HashMap::new(),
        };
        let r = rule(0.25);

        let gold = [with_profit(pos(1, Side::Buy, 4200.0, 0.0, 0.0, 0.1), 50.0)];
        let t = Tick {
            symbol: "XAUUSD".into(),
            time_ms: 1,
            bid: 4300.0,
            ask: 4300.2,
        };
        let sl = match &run_with(SymbolSpec::xauusd(), &r, &target, &gold, &t)[0] {
            BrokerCommand::ModifyPosition { sl, .. } => *sl,
            other => panic!("{other:?}"),
        };
        assert!(
            ((4300.0 - sl) - 10.75).abs() < 0.05,
            "gold trail {} away",
            4300.0 - sl
        );

        let mut btc = SymbolSpec::xauusd();
        btc.symbol = "BTCUSD".into();
        btc.stops_level_points = 0;
        let pos_btc = [with_profit(
            Position {
                symbol: "BTCUSD".into(),
                ..pos(2, Side::Buy, 75_000.0, 0.0, 0.0, 0.1)
            },
            500.0,
        )];
        let tb = Tick {
            symbol: "BTCUSD".into(),
            time_ms: 1,
            bid: 76_000.0,
            ask: 76_000.2,
        };
        let sl = match &run_with(btc, &r, &target, &pos_btc, &tb)[0] {
            BrokerCommand::ModifyPosition { sl, .. } => *sl,
            other => panic!("{other:?}"),
        };
        assert!(
            ((76_000.0 - sl) - 190.0).abs() < 0.5,
            "btc trail {} away",
            76_000.0 - sl
        );
    }

    #[test]
    fn tighter_prefers_the_stop_that_locks_more() {
        assert_eq!(tighter(Side::Buy, 2010.0, 2015.0), 2015.0);
        assert_eq!(tighter(Side::Sell, 2010.0, 2015.0), 2010.0);
        assert_eq!(tighter(Side::Buy, 0.0, 2015.0), 2015.0);
        assert_eq!(tighter(Side::Sell, 2010.0, 0.0), 2010.0);
    }
}
