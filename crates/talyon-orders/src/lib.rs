//! Pure OCO (One-Cancels-the-Other), Pending Auto-Invalidation (cancel if TP1
//! hit before filling), Session Auto-Expiry, ATM Strategy Templates, and Atomic Batch / Kill-Switch planners.

pub mod atm;

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use talyon_sizing::{Quote, Side};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OcoGroup {
    pub id: String,
    pub symbol: String,
    pub leg_a_ticket: i64,
    pub leg_b_ticket: i64,
    #[serde(default)]
    pub completed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingGuard {
    pub order_ticket: i64,
    pub symbol: String,
    pub side: Side,
    pub entry_price: f64,
    /// If price reaches this level before the pending order fills, cancel the order.
    pub invalidate_at: Option<f64>,
    /// Unix ms deadline after which an unfilled order is automatically cancelled.
    pub expire_at_ms: Option<i64>,
    #[serde(default)]
    pub reason_label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum OrderAction {
    CancelOrder {
        ticket: i64,
        reason: String,
    },
    ClosePosition {
        ticket: i64,
        reason: String,
    },
    MoveStop {
        ticket: i64,
        new_sl: f64,
        reason: String,
    },
    DisarmEngine {
        reason: String,
    },
}

/// Evaluate OCO groups against current open position & pending order tickets.
/// When one leg becomes an open position (or disappears while sibling still rests),
/// emits an immediate CancelOrder for the sibling.
pub fn evaluate_oco(
    groups: &mut [OcoGroup],
    open_positions: &HashSet<i64>,
    pending_orders: &HashSet<i64>,
) -> Vec<OrderAction> {
    let mut actions = Vec::new();
    for g in groups.iter_mut() {
        if g.completed {
            continue;
        }
        let a_filled = open_positions.contains(&g.leg_a_ticket);
        let b_filled = open_positions.contains(&g.leg_b_ticket);
        let a_pending = pending_orders.contains(&g.leg_a_ticket);
        let b_pending = pending_orders.contains(&g.leg_b_ticket);

        if a_filled && b_pending {
            actions.push(OrderAction::CancelOrder {
                ticket: g.leg_b_ticket,
                reason: format!("OCO {} leg #{} filled", g.id, g.leg_a_ticket),
            });
            g.completed = true;
        } else if b_filled && a_pending {
            actions.push(OrderAction::CancelOrder {
                ticket: g.leg_a_ticket,
                reason: format!("OCO {} leg #{} filled", g.id, g.leg_b_ticket),
            });
            g.completed = true;
        } else if !a_pending && !b_pending {
            g.completed = true;
        }
    }
    actions
}

/// Evaluate pending-order guards (TP1 touched before fill, or time expiry).
pub fn evaluate_pending_guards(
    guards: &[PendingGuard],
    pending_orders: &HashSet<i64>,
    quote_of: impl Fn(&str) -> Option<Quote>,
    now_ms: i64,
) -> Vec<OrderAction> {
    let mut actions = Vec::new();
    for g in guards {
        if !pending_orders.contains(&g.order_ticket) {
            continue;
        }
        if let Some(exp) = g.expire_at_ms {
            if now_ms >= exp {
                actions.push(OrderAction::CancelOrder {
                    ticket: g.order_ticket,
                    reason: if g.reason_label.is_empty() {
                        "Pending order expired".into()
                    } else {
                        g.reason_label.clone()
                    },
                });
                continue;
            }
        }
        if let (Some(inv), Some(q)) = (g.invalidate_at, quote_of(&g.symbol)) {
            let live = match g.side {
                Side::Buy => q.bid,
                Side::Sell => q.ask,
            };
            let hit = (live - inv) * g.side.sign() >= 0.0;
            if hit {
                actions.push(OrderAction::CancelOrder {
                    ticket: g.order_ticket,
                    reason: format!(
                        "Price reached invalidation/TP ({:.2}) before entry filled",
                        inv
                    ),
                });
            }
        }
    }
    actions
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LivePositionSummary {
    pub ticket: i64,
    pub side: Side,
    pub entry: f64,
    pub sl: f64,
    pub net_pnl: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BatchRequest {
    CancelAllPending { symbol: Option<String> },
    CloseWinners { symbol: Option<String> },
    CloseLosers { symbol: Option<String> },
    CloseAll { symbol: Option<String> },
    MoveWinnersToBe { cushion_price: f64 },
    EmergencyFlattenAndDisarm,
}

pub fn plan_batch(
    req: &BatchRequest,
    positions: &[(String, LivePositionSummary)],
    pending: &[(String, i64)],
) -> Vec<OrderAction> {
    let mut out = Vec::new();
    match req {
        BatchRequest::CancelAllPending { symbol } => {
            for (sym, ticket) in pending {
                if symbol
                    .as_deref()
                    .is_none_or(|s| s.eq_ignore_ascii_case(sym))
                {
                    out.push(OrderAction::CancelOrder {
                        ticket: *ticket,
                        reason: "Batch cancel pending".into(),
                    });
                }
            }
        }
        BatchRequest::CloseWinners { symbol } => {
            for (sym, p) in positions {
                if p.net_pnl > 0.0
                    && symbol
                        .as_deref()
                        .is_none_or(|s| s.eq_ignore_ascii_case(sym))
                {
                    out.push(OrderAction::ClosePosition {
                        ticket: p.ticket,
                        reason: "Close winning positions".into(),
                    });
                }
            }
        }
        BatchRequest::CloseLosers { symbol } => {
            for (sym, p) in positions {
                if p.net_pnl < 0.0
                    && symbol
                        .as_deref()
                        .is_none_or(|s| s.eq_ignore_ascii_case(sym))
                {
                    out.push(OrderAction::ClosePosition {
                        ticket: p.ticket,
                        reason: "Close losing positions".into(),
                    });
                }
            }
        }
        BatchRequest::CloseAll { symbol } => {
            for (sym, p) in positions {
                if symbol
                    .as_deref()
                    .is_none_or(|s| s.eq_ignore_ascii_case(sym))
                {
                    out.push(OrderAction::ClosePosition {
                        ticket: p.ticket,
                        reason: "Close all positions".into(),
                    });
                }
            }
        }
        BatchRequest::MoveWinnersToBe { cushion_price } => {
            for (_, p) in positions {
                if p.net_pnl <= 0.0 {
                    continue;
                }
                let target = p.entry + p.side.sign() * cushion_price.max(0.0);
                let tighter = p.sl <= 0.0 || (target - p.sl) * p.side.sign() > 1e-9;
                if tighter {
                    out.push(OrderAction::MoveStop {
                        ticket: p.ticket,
                        new_sl: target,
                        reason: "Move winners to breakeven".into(),
                    });
                }
            }
        }
        BatchRequest::EmergencyFlattenAndDisarm => {
            for (_, ticket) in pending {
                out.push(OrderAction::CancelOrder {
                    ticket: *ticket,
                    reason: "Emergency kill-switch".into(),
                });
            }
            for (_, p) in positions {
                out.push(OrderAction::ClosePosition {
                    ticket: p.ticket,
                    reason: "Emergency kill-switch".into(),
                });
            }
            // Last: a disarmed engine refuses every order, these closes included.
            out.push(OrderAction::DisarmEngine {
                reason: "Emergency flatten kill-switch".into(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oco_cancels_sibling_when_one_leg_fills() {
        let mut groups = vec![OcoGroup {
            id: "brk1".into(),
            symbol: "XAUUSD".into(),
            leg_a_ticket: 101,
            leg_b_ticket: 102,
            completed: false,
        }];
        let open = HashSet::from([101]);
        let pending = HashSet::from([102]);
        let acts = evaluate_oco(&mut groups, &open, &pending);
        assert_eq!(acts.len(), 1);
        assert!(matches!(
            acts[0],
            OrderAction::CancelOrder { ticket: 102, .. }
        ));
        assert!(groups[0].completed);
    }

    #[test]
    fn pending_guard_cancels_limit_when_tp1_touched_first() {
        let g = PendingGuard {
            order_ticket: 55,
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            entry_price: 3600.0,
            invalidate_at: Some(3615.0),
            expire_at_ms: None,
            reason_label: String::new(),
        };
        let pending = HashSet::from([55]);
        let acts = evaluate_pending_guards(
            &[g],
            &pending,
            |_| {
                Some(Quote {
                    bid: 3615.5,
                    ask: 3615.8,
                })
            },
            1_000,
        );
        assert_eq!(acts.len(), 1);
        assert!(matches!(
            acts[0],
            OrderAction::CancelOrder { ticket: 55, .. }
        ));
    }
}
