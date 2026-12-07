//! Auto-breakeven: once a position is `trigger` in profit (pips or cash), move
//! its stop to entry ± `lock_pips`. Fires once per position; never loosens a
//! stop that is already better.

use super::{RuleContext, cash_in_profit, pips_in_profit, stop_allowed};
use crate::model::{BrokerCommand, Side};
use crate::settings::Trigger;

pub fn breakeven(ctx: &RuleContext) -> Vec<BrokerCommand> {
    evaluate(ctx, false)
}

/// Only the per-ticket rule the user explicitly requested, including provider trades.
pub fn scheduled_breakeven(ctx: &RuleContext) -> Vec<BrokerCommand> {
    evaluate(ctx, true)
}

fn evaluate(ctx: &RuleContext, scheduled: bool) -> Vec<BrokerCommand> {
    let spec = ctx.spec;
    let pip = spec.pip_size();
    let mut out = Vec::new();
    for p in ctx.positions.iter().filter(|p| p.symbol == ctx.tick.symbol) {
        let explicit = ctx.state.breakeven_overrides.get(&p.ticket);
        if scheduled != explicit.is_some() {
            continue;
        }
        let rule = explicit.unwrap_or(&ctx.rules.breakeven);
        if !rule.enabled {
            continue;
        }
        if ctx.state.be_done.contains(&p.ticket)
            && !ctx.state.breakeven_overrides.contains_key(&p.ticket)
        {
            continue;
        }
        let reached = match rule.trigger {
            Trigger::Pips(v) => pips_in_profit(spec, p, ctx.tick) >= v,
            Trigger::Cash(v) => cash_in_profit(spec, p, ctx.tick) >= v,
        };
        if !reached {
            continue;
        }
        let target = spec.round_price(p.price_open + p.side.sign() * rule.lock_pips * pip);
        let already_better = p.sl > 0.0
            && match p.side {
                Side::Buy => p.sl >= target,
                Side::Sell => p.sl <= target,
            };
        if already_better || !stop_allowed(spec, p, ctx.tick, target) {
            continue;
        }
        out.push(BrokerCommand::ModifyPosition {
            ticket: p.ticket,
            sl: target,
            tp: p.tp,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use crate::rules::RuleState;
    use crate::rules::testutil::*;
    use crate::settings::SymbolRules;

    fn rules(trigger: Trigger, lock: f64) -> SymbolRules {
        let mut r = SymbolRules::default();
        r.breakeven.enabled = true;
        r.breakeven.trigger = trigger;
        r.breakeven.lock_pips = lock;
        r
    }

    fn run(
        rules: &SymbolRules,
        positions: &[Position],
        tick: &Tick,
        state: &RuleState,
    ) -> Vec<BrokerCommand> {
        let spec = SymbolSpec::xauusd();
        breakeven(&RuleContext {
            spec: &spec,
            rules,
            tick,
            positions,
            orders: &[],
            levels: &[],
            state,
            daily: None,
            daily_rule: Default::default(),
        })
    }

    #[test]
    fn fires_at_pip_trigger_with_lock() {
        let r = rules(Trigger::Pips(20.0), 2.0);
        let p = [pos(1, Side::Buy, 2000.0, 1990.0, 2030.0, 0.1)];
        assert!(run(&r, &p, &tick(2001.9), &RuleState::default()).is_empty());
        let cmds = run(&r, &p, &tick(2002.0), &RuleState::default());
        assert_eq!(
            cmds,
            vec![BrokerCommand::ModifyPosition {
                ticket: 1,
                sl: 2000.2,
                tp: 2030.0
            }]
        );
    }

    #[test]
    fn fires_at_cash_trigger_for_short() {
        let r = rules(Trigger::Cash(15.0), 0.0);
        let p = [pos(2, Side::Sell, 2000.0, 0.0, 0.0, 0.1)];
        // short exit at ask = bid + 0.2; need 15 pips (1.0/pip at 0.1 lot) → ask <= 1998.5 → bid 1998.3
        assert!(run(&r, &p, &tick(1998.4), &RuleState::default()).is_empty());
        let cmds = run(&r, &p, &tick(1998.3), &RuleState::default());
        assert_eq!(
            cmds,
            vec![BrokerCommand::ModifyPosition {
                ticket: 2,
                sl: 2000.0,
                tp: 0.0
            }]
        );
    }

    #[test]
    fn skips_done_disabled_and_already_better() {
        let r = rules(Trigger::Pips(10.0), 0.0);
        let p = [pos(1, Side::Buy, 2000.0, 2001.0, 0.0, 0.1)];
        assert!(
            run(&r, &p, &tick(2005.0), &RuleState::default()).is_empty(),
            "SL already above entry"
        );
        let p = [pos(1, Side::Buy, 2000.0, 1990.0, 0.0, 0.1)];
        let mut st = RuleState::default();
        st.be_done.insert(1);
        assert!(run(&r, &p, &tick(2005.0), &st).is_empty());
        let mut off = r.clone();
        off.breakeven.enabled = false;
        assert!(run(&off, &p, &tick(2005.0), &RuleState::default()).is_empty());
    }

    #[test]
    fn respects_stops_level() {
        let r = rules(Trigger::Pips(1.0), 0.0);
        let mut spec = SymbolSpec::xauusd();
        spec.stops_level_points = 100; // 1.00
        let p = [pos(1, Side::Buy, 2000.0, 0.0, 0.0, 0.1)];
        let t = tick(2000.5); // bid only 0.5 above entry → stop at entry violates 1.00 distance
        let cmds = breakeven(&RuleContext {
            spec: &spec,
            rules: &r,
            tick: &t,
            positions: &p,
            orders: &[],
            levels: &[],
            state: &RuleState::default(),
            daily: None,
            daily_rule: Default::default(),
        });
        assert!(cmds.is_empty());
    }
}
