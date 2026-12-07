//! Trades the owner merged to act as one. A label over tickets only: nothing
//! here sends an order, and every action still goes out ticket by ticket.
use super::*;
use std::collections::HashMap as Map;

/// Each open ticket's market and side (true is buy).
fn sides(s: &AccountSnapshot) -> Map<i64, (String, bool)> {
    s.positions
        .iter()
        .map(|p| (p.ticket, (p.symbol.clone(), p.side == Side::Buy)))
        .chain(
            s.orders
                .iter()
                .map(|o| (o.ticket, (o.symbol.clone(), o.kind.side() == Side::Buy))),
        )
        .collect()
}
/// What is still open of each saved group, on one market and side. Anything else is left out.
fn live(groups: &[Vec<i64>], open: &Map<i64, (String, bool)>) -> Vec<Vec<i64>> {
    groups
        .iter()
        .filter_map(|g| {
            let first = g.iter().find_map(|t| open.get(t))?;
            let kept: Vec<i64> = g
                .iter()
                .copied()
                .filter(|t| open.get(t) == Some(first))
                .collect();
            (kept.len() >= 2).then_some(kept)
        })
        .collect()
}

impl Engine {
    pub fn trade_groups(&self) -> Vec<Vec<i64>> {
        let saved = self.settings.read().unwrap().trade_groups.clone();
        if saved.is_empty() {
            return saved;
        }
        self.snapshot()
            .map(|s| live(&saved, &sides(&s)))
            .unwrap_or_default()
    }

    /// Merge these tickets, with the rest of any group they are already in.
    pub fn merge_trades(&self, tickets: &[i64]) -> Result<Vec<Vec<i64>>, EngineError> {
        let open = self.group_sides()?;
        let mut asked = tickets.to_vec();
        asked.sort_unstable();
        asked.dedup();
        if asked.len() < 2 || asked.len() > 100 {
            return Err(EngineError::Invalid("choose_at_least_two_trades".into()));
        }
        let Some(first) = open.get(&asked[0]) else {
            return Err(EngineError::Invalid("trade_no_longer_open".into()));
        };
        for t in &asked {
            let Some(o) = open.get(t) else {
                return Err(EngineError::Invalid("trade_no_longer_open".into()));
            };
            if o != first {
                return Err(EngineError::Invalid(
                    "merge_one_market_and_direction".into(),
                ));
            }
        }
        self.save_groups(&open, |groups| {
            let mut merged = asked.clone();
            groups.retain(|g| {
                let touched = g.iter().any(|t| asked.contains(t));
                if touched {
                    merged.extend(g);
                }
                !touched
            });
            merged.sort_unstable();
            merged.dedup();
            groups.push(merged);
        })
    }

    /// Every group holding one of these tickets becomes separate trades again.
    pub fn split_trades(&self, tickets: &[i64]) -> Result<Vec<Vec<i64>>, EngineError> {
        let open = self.group_sides()?;
        self.save_groups(&open, |groups| {
            groups.retain(|g| !g.iter().any(|t| tickets.contains(t)))
        })
    }

    fn group_sides(&self) -> Result<Map<i64, (String, bool)>, EngineError> {
        Ok(sides(&self.snapshot().ok_or(EngineError::Stale(-1))?))
    }

    /// Change the list under the one lock every settings save takes, and drop closed tickets.
    fn save_groups(
        &self,
        open: &Map<i64, (String, bool)>,
        change: impl FnOnce(&mut Vec<Vec<i64>>),
    ) -> Result<Vec<Vec<i64>>, EngineError> {
        let mut held = self.settings.write().unwrap();
        let mut next = held.clone();
        next.trade_groups = live(&next.trade_groups, open);
        change(&mut next.trade_groups);
        next.validate().map_err(EngineError::Invalid)?;
        let raw = serde_json::to_string(&next).map_err(|e| EngineError::Invalid(e.to_string()))?;
        self.ledger.kv_set("settings", &raw)?;
        let groups = next.trade_groups.clone();
        *held = next;
        Ok(groups)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::sim::SimTransport;

    async fn book() -> (Arc<Engine>, SimTransport, Vec<i64>) {
        let sim = SimTransport::new(10_000.0);
        sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
        sim.push_tick("BTCUSD", 60000.0, 60010.0, now_ms());
        let e = Engine::new(
            "groups",
            Settings::default(),
            Arc::new(Ledger::open_memory().unwrap()),
            Arc::new(BarStore::open_memory().unwrap()),
            Arc::new(sim.clone()),
        );
        e.refresh_snapshot().await.unwrap();
        e.arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
        for (i, (symbol, side, sl, tp)) in [
            ("XAUUSD", Side::Buy, 1990.0, 2030.0),
            ("XAUUSD", Side::Buy, 1990.0, 2030.0),
            ("XAUUSD", Side::Buy, 1990.0, 2030.0),
            ("XAUUSD", Side::Sell, 2010.0, 1970.0),
            ("BTCUSD", Side::Buy, 59000.0, 63000.0),
        ]
        .into_iter()
        .enumerate()
        {
            let r = e
                .mutate(MutateRequest {
                    client_mutation_id: format!("seed{i}"),
                    risk_cash: None,
                    command: BrokerCommand::Market {
                        symbol: symbol.into(),
                        side,
                        volume: 0.01,
                        sl,
                        tp,
                        comment: "manual".into(),
                    },
                })
                .await
                .unwrap();
            assert!(r.ok, "{r:?}");
        }
        e.refresh_snapshot().await.unwrap();
        let mut p = e.snapshot().unwrap().positions;
        p.sort_by_key(|p| (p.symbol != "XAUUSD", p.side != Side::Buy, p.ticket));
        (e, sim, p.iter().map(|p| p.ticket).collect())
    }

    #[tokio::test]
    async fn merges_only_the_tickets_named_and_sends_nothing() {
        let (e, sim, t) = book().await;
        let before = sim.snapshot().await.unwrap();
        e.merge_trades(&[t[0], t[1]]).unwrap();
        assert_eq!(e.state().trade_groups, vec![vec![t[0], t[1]]]);
        assert_eq!(sim.snapshot().await.unwrap().positions, before.positions);
        assert_eq!(
            serde_json::to_value(e.state()).unwrap()["trade_groups"],
            serde_json::json!([[t[0], t[1]]])
        );
    }

    #[tokio::test]
    async fn refuses_the_other_side_another_market_and_a_closed_ticket() {
        let (e, _, t) = book().await;
        for bad in [
            vec![t[0], t[3]],
            vec![t[0], t[4]],
            vec![t[0], 999_999],
            vec![t[0]],
            vec![t[0], t[0]],
            vec![],
        ] {
            assert!(e.merge_trades(&bad).is_err(), "{bad:?}");
        }
        assert!(e.settings().trade_groups.is_empty());
    }

    #[tokio::test]
    async fn adding_to_a_group_keeps_it_whole_and_split_ends_it() {
        let (e, _, t) = book().await;
        e.merge_trades(&[t[0], t[1]]).unwrap();
        assert_eq!(
            e.merge_trades(&[t[1], t[2]]).unwrap(),
            vec![vec![t[0], t[1], t[2]]]
        );
        assert!(e.split_trades(&[t[2]]).unwrap().is_empty());
        assert!(e.state().trade_groups.is_empty());
    }

    #[tokio::test]
    async fn a_closed_leg_leaves_and_one_left_is_no_group() {
        let (e, _, t) = book().await;
        e.merge_trades(&[t[0], t[1]]).unwrap();
        let r = e
            .mutate(MutateRequest {
                client_mutation_id: "c".into(),
                risk_cash: None,
                command: BrokerCommand::ClosePosition {
                    ticket: t[0],
                    volume: None,
                },
            })
            .await
            .unwrap();
        assert!(r.ok, "{r:?}");
        e.refresh_snapshot().await.unwrap();
        assert!(e.state().trade_groups.is_empty());
    }

    #[tokio::test]
    async fn an_emptied_list_is_still_written_and_a_bad_one_refused() {
        let mut s = Settings::default();
        assert_eq!(
            serde_json::to_value(&s).unwrap()["trade_groups"],
            serde_json::json!([])
        );
        for bad in [
            vec![vec![1]],
            vec![vec![1, 1]],
            vec![vec![1, 2], vec![2, 3]],
            vec![vec![0, 1]],
        ] {
            s.trade_groups = bad;
            assert!(s.validate().is_err(), "{:?}", s.trade_groups);
        }
        s.trade_groups = vec![vec![1, 2], vec![3, 4]];
        s.validate().unwrap();
    }
}
