//! Close all when in profit: an account-wide protection, off by default.
//!
//! Once the combined net open profit (profit + swap + commission, as the
//! broker accounts for it) of the positions in scope reaches the target, every
//! one of those positions is closed. The target is cash in the account
//! currency, a percentage of equity, or both (whichever is reached first).
//! The engine owns the latch so a trigger closes the basket once.

use super::daily_target::net_open;
use crate::model::{BrokerCommand, Position};
use crate::settings::CloseInProfitRule;

/// Positions the rule covers: one symbol, or every position when empty.
pub fn in_scope<'a>(rule: &CloseInProfitRule, positions: &'a [Position]) -> Vec<&'a Position> {
    let symbol = rule.symbol.trim();
    positions
        .iter()
        .filter(|p| symbol.is_empty() || p.symbol.eq_ignore_ascii_case(symbol))
        .collect()
}

/// The cash the basket must reach, or `None` when no target is set.
pub fn target_cash(rule: &CloseInProfitRule, equity: f64) -> Option<f64> {
    let cash = (rule.target_cash > 0.0).then_some(rule.target_cash);
    let pct = (rule.target_pct > 0.0 && equity > 0.0).then(|| equity * rule.target_pct / 100.0);
    match (cash, pct) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The closes to send now, empty when the rule is off or the target is not reached.
pub fn close_in_profit(
    rule: &CloseInProfitRule,
    positions: &[Position],
    equity: f64,
) -> Vec<BrokerCommand> {
    if !rule.enabled {
        return vec![];
    }
    let Some(target) = target_cash(rule, equity) else {
        return vec![];
    };
    let scoped = in_scope(rule, positions);
    if scoped.is_empty() {
        return vec![];
    }
    let net: f64 = scoped.iter().map(|p| net_open(p)).sum();
    if net < target {
        return vec![];
    }
    scoped
        .iter()
        .map(|p| BrokerCommand::ClosePosition {
            ticket: p.ticket,
            volume: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Side;

    fn pos(ticket: i64, symbol: &str, profit: f64) -> Position {
        Position {
            ticket,
            symbol: symbol.into(),
            side: Side::Buy,
            volume: 0.01,
            price_open: 1.0,
            profit,
            swap: -1.0,
            commission: -1.0,
            ..Default::default()
        }
    }
    fn rule(cash: f64, pct: f64, symbol: &str) -> CloseInProfitRule {
        CloseInProfitRule {
            enabled: true,
            target_cash: cash,
            target_pct: pct,
            symbol: symbol.into(),
        }
    }
    fn tickets(c: &[BrokerCommand]) -> Vec<i64> {
        c.iter()
            .filter_map(|c| match c {
                BrokerCommand::ClosePosition { ticket, .. } => Some(*ticket),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn default_is_off() {
        let r = CloseInProfitRule::default();
        assert!(!r.enabled);
        assert!(close_in_profit(&r, &[pos(1, "XAUUSD", 500.0)], 1000.0).is_empty());
    }

    #[test]
    fn triggers_at_target_net_of_costs() {
        // 52 profit - 2 costs = 50 net, exactly the target.
        let ps = [pos(1, "XAUUSD", 30.0), pos(2, "BTCUSD", 22.0)];
        assert_eq!(
            tickets(&close_in_profit(&rule(48.0, 0.0, ""), &ps, 1000.0)),
            vec![1, 2]
        );
        assert_eq!(
            tickets(&close_in_profit(&rule(46.0, 0.0, ""), &ps, 1000.0)),
            vec![1, 2]
        );
    }

    #[test]
    fn does_not_trigger_below() {
        let ps = [pos(1, "XAUUSD", 30.0), pos(2, "BTCUSD", 20.0)];
        // net = 50 - 4 = 46
        assert!(close_in_profit(&rule(47.0, 0.0, ""), &ps, 1000.0).is_empty());
    }

    #[test]
    fn disabled_does_nothing() {
        let mut r = rule(1.0, 0.0, "");
        r.enabled = false;
        assert!(close_in_profit(&r, &[pos(1, "XAUUSD", 500.0)], 1000.0).is_empty());
    }

    #[test]
    fn no_target_does_nothing() {
        assert!(
            close_in_profit(&rule(0.0, 0.0, ""), &[pos(1, "XAUUSD", 500.0)], 1000.0).is_empty()
        );
    }

    #[test]
    fn symbol_scope_respected() {
        let ps = [pos(1, "XAUUSD", 60.0), pos(2, "BTCUSD", -100.0)];
        assert_eq!(
            tickets(&close_in_profit(&rule(50.0, 0.0, "xauusd"), &ps, 1000.0)),
            vec![1]
        );
        // Across all symbols the basket is in loss.
        assert!(close_in_profit(&rule(50.0, 0.0, ""), &ps, 1000.0).is_empty());
        assert!(close_in_profit(&rule(50.0, 0.0, "EURUSD"), &ps, 1000.0).is_empty());
    }

    #[test]
    fn pct_of_equity() {
        let ps = [pos(1, "XAUUSD", 22.0)]; // net 20
        assert_eq!(
            tickets(&close_in_profit(&rule(0.0, 2.0, ""), &ps, 1000.0)),
            vec![1]
        );
        assert!(close_in_profit(&rule(0.0, 2.5, ""), &ps, 1000.0).is_empty());
        // No equity read: a percentage target cannot be judged.
        assert!(close_in_profit(&rule(0.0, 2.0, ""), &ps, 0.0).is_empty());
    }

    #[test]
    fn cash_and_pct_whichever_first() {
        assert_eq!(target_cash(&rule(30.0, 2.0, ""), 1000.0), Some(20.0));
        assert_eq!(target_cash(&rule(10.0, 2.0, ""), 1000.0), Some(10.0));
        assert_eq!(target_cash(&rule(10.0, 0.0, ""), 1000.0), Some(10.0));
        assert_eq!(target_cash(&rule(0.0, 0.0, ""), 1000.0), None);
    }
}
