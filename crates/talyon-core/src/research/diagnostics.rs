use super::portfolio::Trade;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub closed: usize,
    pub wins: usize,
    pub losses: usize,
    pub gross: f64,
    pub commission: f64,
    pub financing: f64,
    pub net: f64,
    pub expectancy: Option<f64>,
    pub profit_factor: Option<f64>,
    pub max_loss_streak: usize,
    pub closed_trade_drawdown: f64,
    pub net_without_best_win: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    pub strategy: String,
    pub symbol: String,
    pub summary: Summary,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Diagnostics {
    pub total: Summary,
    pub by_strategy_symbol: Vec<Group>,
}

fn summarize(trades: &[&Trade]) -> Summary {
    let mut ordered = trades.to_vec();
    ordered.sort_by_key(|t| t.closed_ms);
    let mut result = Summary::default();
    let (mut wins, mut losses, mut best, mut peak) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    let mut streak = 0;
    for trade in ordered {
        result.closed += 1;
        result.gross += trade.gross;
        result.commission += trade.commission;
        result.financing += trade.financing;
        result.net += trade.net;
        if trade.net > 0.0 {
            result.wins += 1;
            wins += trade.net;
            best = best.max(trade.net);
        } else if trade.net < 0.0 {
            result.losses += 1;
            losses -= trade.net;
        }
        streak = if trade.net < 0.0 { streak + 1 } else { 0 };
        result.max_loss_streak = result.max_loss_streak.max(streak);
        peak = peak.max(result.net);
        result.closed_trade_drawdown = result.closed_trade_drawdown.max(peak - result.net);
    }
    result.expectancy = (result.closed > 0).then(|| result.net / result.closed as f64);
    result.profit_factor = (losses > 0.0).then(|| wins / losses);
    result.net_without_best_win = (best > 0.0).then(|| result.net - best);
    result
}

pub fn analyze(trades: &[Trade]) -> Diagnostics {
    let mut groups: BTreeMap<(&str, &str), Vec<&Trade>> = BTreeMap::new();
    for trade in trades {
        groups
            .entry((&trade.strategy, &trade.symbol))
            .or_default()
            .push(trade);
    }
    Diagnostics {
        total: summarize(&trades.iter().collect::<Vec<_>>()),
        by_strategy_symbol: groups
            .into_iter()
            .map(|((strategy, symbol), trades)| Group {
                strategy: strategy.into(),
                symbol: symbol.into(),
                summary: summarize(&trades),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Side;

    fn trade(strategy: &str, symbol: &str, at: i64, net: f64) -> Trade {
        Trade {
            strategy: strategy.into(),
            symbol: symbol.into(),
            side: Side::Buy,
            opened_ms: at - 1,
            closed_ms: at,
            volume: 0.01,
            entry: 100.0,
            exit: 100.0,
            stop: 90.0,
            target: 110.0,
            initial_stop: 90.0,
            gross: net + 3.0,
            commission: -2.0,
            financing: -1.0,
            net,
            reason: "fixture".into(),
        }
    }

    #[test]
    fn attribution_reconciles_and_exposes_outlier_dependence() {
        let report = analyze(&[
            trade("a", "GOLD", 5, -4.0),
            trade("b", "GOLD", 1, 20.0),
            trade("a", "BTC", 2, -3.0),
            trade("a", "GOLD", 3, -2.0),
            trade("a", "GOLD", 4, 0.0),
        ]);
        let total = &report.total;
        assert_eq!((total.closed, total.wins, total.losses), (5, 1, 3));
        assert_eq!(total.net, 11.0);
        assert_eq!(total.net, total.gross + total.commission + total.financing);
        assert_eq!(total.expectancy, Some(2.2));
        assert_eq!(total.max_loss_streak, 2);
        assert_eq!(total.closed_trade_drawdown, 9.0);
        assert_eq!(total.net_without_best_win, Some(-9.0));
        assert_eq!(report.by_strategy_symbol.len(), 3);
        assert_eq!(
            report
                .by_strategy_symbol
                .iter()
                .map(|g| g.summary.net)
                .sum::<f64>(),
            total.net
        );
        assert_eq!(report.by_strategy_symbol[0].symbol, "BTC");
    }

    #[test]
    fn empty_and_no_loss_samples_do_not_invent_ratios() {
        let empty = analyze(&[]).total;
        assert_eq!(empty.closed, 0);
        assert_eq!(empty.expectancy, None);
        assert_eq!(empty.profit_factor, None);
        assert_eq!(empty.net_without_best_win, None);
        let win = analyze(&[trade("a", "GOLD", 1, 5.0)]).total;
        assert_eq!(win.profit_factor, None);
        assert_eq!(win.net_without_best_win, Some(0.0));
        let loss = analyze(&[trade("a", "GOLD", 1, -5.0)]).total;
        assert_eq!(loss.profit_factor, Some(0.0));
        assert_eq!(loss.closed_trade_drawdown, 5.0);
        assert!(serde_json::to_value(loss).is_ok());
    }
}
