use super::*;
use crate::transport::sim::SimTransport;

async fn ready() -> (SimTransport, Arc<Engine>, MobileTradeRequest) {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = Engine::new(
        "mobile",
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
    let receipt = e
        .mutate(MutateRequest {
            client_mutation_id: "seed".into(),
            risk_cash: None,
            command: BrokerCommand::Market {
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.02,
                sl: 1990.0,
                tp: 2030.0,
                comment: "manual".into(),
            },
        })
        .await
        .unwrap();
    assert!(receipt.ok);
    e.refresh_snapshot().await.unwrap();
    let s = e.snapshot().unwrap();
    let p = &s.positions[0];
    let request = MobileTradeRequest {
        mutation_id: format!("mobile:{}", uuid::Uuid::new_v4()),
        account: MobileAccount::from(&s),
        ticket: p.ticket,
        expected: TradeVersion::position(p),
        operation: MobileAction::Edit {
            sl: 1992.0,
            tp: 2030.0,
            entry: None,
        },
    };
    (sim, e, request)
}
#[tokio::test]
async fn edit_protects_the_complementary_target() {
    let (sim, e, r) = ready().await;
    assert!(e.mobile_trade_action(r.clone()).await.unwrap().ok);
    let s = sim.snapshot().await.unwrap();
    assert_eq!(s.position(r.ticket).unwrap().sl, 1992.0);
    assert_eq!(s.position(r.ticket).unwrap().tp, 2030.0);
}
#[tokio::test]
async fn a_stale_editor_cannot_undo_another_amendment() {
    let (sim, e, r) = ready().await;
    e.mobile_trade_action(r.clone()).await.unwrap();
    let mut stale = r.clone();
    stale.mutation_id = format!("mobile:{}", uuid::Uuid::new_v4());
    stale.operation = MobileAction::Edit {
        sl: 1990.0,
        tp: 2040.0,
        entry: None,
    };
    assert!(
        matches!(e.mobile_trade_action(stale).await, Err(EngineError::Invalid(s)) if s == "trade_changed_refresh_and_review")
    );
    assert_eq!(
        sim.snapshot().await.unwrap().position(r.ticket).unwrap().sl,
        1992.0
    );
}
#[tokio::test]
async fn partial_receipt_replays_without_closing_twice() {
    let (sim, e, mut r) = ready().await;
    r.operation = MobileAction::Partial { volume: 0.01 };
    let a = e.mobile_trade_action(r.clone()).await.unwrap();
    let b = e.mobile_trade_action(r.clone()).await.unwrap();
    assert_eq!(a, b);
    assert!(a.ok);
    assert_eq!(
        sim.snapshot()
            .await
            .unwrap()
            .position(r.ticket)
            .unwrap()
            .volume,
        0.01
    );
}
#[tokio::test]
async fn a_price_a_bit_off_after_json_is_still_the_reviewed_trade() {
    let (sim, e, mut r) = ready().await;
    r.expected.entry = f64::from_bits(r.expected.entry.to_bits() + 1);
    r.operation = MobileAction::Partial { volume: 0.01 };
    assert!(
        e.mobile_trade_action(r.clone()).await.unwrap().ok,
        "an unchanged trade was refused as changed"
    );
    assert_eq!(
        sim.snapshot()
            .await
            .unwrap()
            .position(r.ticket)
            .unwrap()
            .volume,
        0.01
    );
}
#[tokio::test]
async fn mutation_id_cannot_change_its_reviewed_intent() {
    let (_, e, r) = ready().await;
    e.mobile_trade_action(r.clone()).await.unwrap();
    let mut different = r;
    different.operation = MobileAction::Close;
    assert!(
        matches!(e.mobile_trade_action(different).await, Err(EngineError::Invalid(s)) if s == "mobile_mutation_payload_conflict")
    );
}
#[tokio::test]
async fn entry_of_a_filled_position_is_immutable() {
    let (_, e, mut r) = ready().await;
    r.operation = MobileAction::Edit {
        sl: 1990.0,
        tp: 2030.0,
        entry: Some(1995.0),
    };
    assert!(e.mobile_trade_action(r).await.is_err());
}
#[tokio::test]
async fn invalid_price_never_removes_a_stop() {
    let (_, e, mut r) = ready().await;
    r.operation = MobileAction::Edit {
        sl: f64::NAN,
        tp: 2030.0,
        entry: None,
    };
    assert!(e.mobile_trade_action(r).await.is_err());
}
#[tokio::test]
async fn a_zero_level_never_strips_a_filled_position() {
    // MT5 reads 0 as "remove"; the phone must not be able to leave a live
    // trade without its stop or target (SL/TP always at the broker).
    let (sim, e, mut r) = ready().await;
    r.operation = MobileAction::Edit {
        sl: 0.0,
        tp: 2030.0,
        entry: None,
    };
    assert!(
        matches!(e.mobile_trade_action(r.clone()).await, Err(EngineError::Invalid(s)) if s == "filled_position_keeps_stop_and_target")
    );
    r.operation = MobileAction::Edit {
        sl: 1990.0,
        tp: 0.0,
        entry: None,
    };
    assert!(e.mobile_trade_action(r).await.is_err());
    let p = &sim.snapshot().await.unwrap().positions[0];
    assert!(p.sl > 0.0 && p.tp > 0.0);
}
#[tokio::test]
async fn a_position_placed_with_neither_can_be_given_just_a_stop() {
    let (sim, e, mut r) = ready().await;
    let bare = BrokerCommand::ModifyPosition {
        ticket: r.ticket,
        sl: 0.0,
        tp: 0.0,
    };
    sim.send(&bare, "bare").await.unwrap();
    e.refresh_snapshot().await.unwrap();
    (r.expected.sl, r.expected.tp) = (0.0, 0.0);
    r.operation = MobileAction::Edit {
        sl: 1990.0,
        tp: 0.0,
        entry: None,
    };
    let done = e.mobile_trade_action(r).await.unwrap();
    assert!(done.ok, "{done:?}");
    let p = &sim.snapshot().await.unwrap().positions[0];
    assert_eq!((p.sl, p.tp), (1990.0, 0.0));
}
#[tokio::test]
async fn a_full_close_is_not_accepted_as_a_partial() {
    let (sim, e, mut r) = ready().await;
    r.operation = MobileAction::Partial { volume: 0.02 };
    assert!(e.mobile_trade_action(r).await.is_err());
    assert_eq!(sim.snapshot().await.unwrap().positions[0].volume, 0.02);
}
#[tokio::test]
async fn breakeven_preserves_tp_and_uses_the_entry() {
    let (sim, e, mut r) = ready().await;
    sim.push_tick("XAUUSD", 2005.0, 2005.2, now_ms());
    r.operation = MobileAction::Breakeven { price: 2000.2 };
    assert!(e.mobile_trade_action(r.clone()).await.unwrap().ok);
    let s = sim.snapshot().await.unwrap();
    assert_eq!(s.position(r.ticket).unwrap().sl, 2000.2);
    assert_eq!(s.position(r.ticket).unwrap().tp, 2030.0);
}
#[tokio::test]
async fn a_losing_position_cannot_move_its_stop_through_market() {
    let (sim, e, mut r) = ready().await;
    sim.push_tick("XAUUSD", 1999.0, 1999.2, now_ms());
    r.operation = MobileAction::Breakeven { price: 2000.2 };
    assert!(e.mobile_trade_action(r).await.is_err());
}
#[tokio::test]
async fn account_change_is_not_another_ticket_with_the_same_number() {
    let (sim, e, mut r) = ready().await;
    r.account.server = "other-server".into();
    r.operation = MobileAction::Close;
    assert!(e.mobile_trade_action(r).await.is_err());
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
}
#[tokio::test]
async fn unresolved_management_blocks_a_new_action_for_the_same_ticket() {
    let (sim, e, r) = ready().await;
    let cmd = BrokerCommand::ClosePosition {
        ticket: r.ticket,
        volume: Some(0.01),
    };
    e.ledger
        .begin_mutation("lost", &serde_json::to_string(&cmd).unwrap(), now_ms())
        .unwrap();
    e.ledger
        .mark_uncertain("lost", "timeout", now_ms())
        .unwrap();
    assert!(matches!(
        e.mobile_trade_action(r).await,
        Err(EngineError::Uncertain(_))
    ));
    assert_eq!(sim.snapshot().await.unwrap().positions[0].volume, 0.02);
}
#[tokio::test]
async fn ordinary_pending_entry_and_protection_can_change() {
    let (sim, e, _) = ready().await;
    let receipt = e
        .mutate(MutateRequest {
            client_mutation_id: "pending-seed".into(),
            risk_cash: None,
            command: BrokerCommand::Pending {
                symbol: "XAUUSD".into(),
                kind: OrderKind::BuyLimit,
                volume: 0.01,
                price: 1995.0,
                sl: 1985.0,
                tp: 2030.0,
                stop_limit: 0.0,
                expiry: 0,
                comment: String::new(),
            },
        })
        .await
        .unwrap();
    let s = sim.snapshot().await.unwrap();
    let o = s.order(receipt.order.unwrap()).unwrap();
    let request = MobileTradeRequest {
        mutation_id: format!("mobile:{}", uuid::Uuid::new_v4()),
        account: MobileAccount::from(&s),
        ticket: o.ticket,
        expected: TradeVersion::order(o),
        operation: MobileAction::Edit {
            sl: 1984.0,
            tp: 2040.0,
            entry: Some(1994.0),
        },
    };
    assert!(e.mobile_trade_action(request.clone()).await.unwrap().ok);
    assert_eq!(
        sim.snapshot()
            .await
            .unwrap()
            .order(request.ticket)
            .unwrap()
            .price,
        1994.0
    );
}

#[tokio::test]
async fn pending_edits_preserve_reviewed_expiry_and_stop_limit() {
    for (kind, entry, limit, revised) in [
        (OrderKind::BuyLimit, 1995.0, 0.0, 1994.0),
        (OrderKind::BuyStopLimit, 2005.0, 2004.0, 2006.0),
    ] {
        let (sim, e, _) = ready().await;
        let expiry = now_ms() / 1000 + 3600;
        let receipt = e
            .mutate(MutateRequest {
                client_mutation_id: "special-pending-seed".into(),
                risk_cash: None,
                command: BrokerCommand::Pending {
                    symbol: "XAUUSD".into(),
                    kind,
                    volume: 0.01,
                    price: entry,
                    sl: 1985.0,
                    tp: 2030.0,
                    stop_limit: limit,
                    expiry,
                    comment: String::new(),
                },
            })
            .await
            .unwrap();
        let snapshot = sim.snapshot().await.unwrap();
        let order = snapshot.order(receipt.order.unwrap()).unwrap();
        let request = MobileTradeRequest {
            mutation_id: format!("mobile:{}", uuid::Uuid::new_v4()),
            account: MobileAccount::from(&snapshot),
            ticket: order.ticket,
            expected: TradeVersion::order(order),
            operation: MobileAction::Edit {
                sl: 1984.0,
                tp: 2040.0,
                entry: Some(revised),
            },
        };
        if kind.needs_stop_limit() {
            let mut crossing = request.clone();
            crossing.mutation_id = format!("mobile:{}", uuid::Uuid::new_v4());
            crossing.operation = MobileAction::Edit {
                sl: 1984.0,
                tp: 2040.0,
                entry: Some(limit - 1.0),
            };
            assert!(e.mobile_trade_action(crossing).await.is_err());
            assert_eq!(
                sim.snapshot()
                    .await
                    .unwrap()
                    .order(request.ticket)
                    .unwrap()
                    .price,
                entry
            );
        }
        assert!(e.mobile_trade_action(request.clone()).await.unwrap().ok);
        let after = sim.snapshot().await.unwrap();
        let changed = after.order(request.ticket).unwrap();
        assert_eq!(changed.price, revised);
        assert_eq!(changed.stop_limit, limit);
        assert_eq!(changed.expiry, expiry);
        let mut stale = request;
        stale.mutation_id = format!("mobile:{}", uuid::Uuid::new_v4());
        assert!(e.mobile_trade_action(stale).await.is_err());
    }
}
#[tokio::test]
async fn the_override_changes_only_its_selection_not_strategy_or_account_caps() {
    let (_, e, _) = ready().await;
    let st = crate::rules::strategy::Strategy {
        id: "det1".into(),
        enabled: true,
        entry: Entry::Deterministic {
            model: Default::default(),
            small_account: SmallAccount::default(),
        },
        ..Default::default()
    };
    e.settings.write().unwrap().strategies.push(st);
    let before = e.settings();
    let status = e.low_account_override_status().unwrap();
    let result = e
        .set_low_account_override(OverrideRequest {
            account: status.account,
            strategy_id: "det1".into(),
            enabled: true,
            expected_enabled: false,
            acknowledge: true,
        })
        .await
        .unwrap();
    assert!(result.strategies[0].enabled);
    assert!(e.settings().strategies[0].enabled);
    assert_eq!(
        e.settings().account_risk_cap_pct,
        before.account_risk_cap_pct
    );
    assert_eq!(e.settings().signal_channels, before.signal_channels);
    assert!(e.armed());
    let saved: Settings =
        serde_json::from_str(&e.ledger.kv_get("settings").unwrap().unwrap()).unwrap();
    assert!(
        matches!(&saved.strategies[0].entry, Entry::Deterministic { small_account, .. } if small_account.enabled)
    );
}
#[tokio::test]
async fn crossing_the_threshold_does_not_write_the_switch_off() {
    let (_, e, _) = ready().await;
    e.settings
        .write()
        .unwrap()
        .strategies
        .push(crate::rules::strategy::Strategy {
            id: "det1".into(),
            enabled: true,
            entry: Entry::Deterministic {
                model: Default::default(),
                small_account: SmallAccount {
                    enabled: true,
                    ..Default::default()
                },
            },
            ..Default::default()
        });
    for equity in [100.0, 750.0, 749.0] {
        e.snapshot.write().unwrap().as_mut().unwrap().equity = equity;
        let s = e.low_account_override_status().unwrap();
        assert!(s.strategies[0].enabled);
        assert!(s.strategies[0].strategy_enabled);
        assert_eq!(s.strategies[0].eligible, equity < 750.0);
    }
}

#[test]
fn breakeven_does_not_add_a_tick_due_to_binary_rounding() {
    assert!((trade_change::breakeven_price(20.07, 0.01, Side::Buy) - 20.07).abs() < 1e-10);
    assert!((trade_change::breakeven_price(20.07, 0.01, Side::Sell) - 20.07).abs() < 1e-10);
    assert!((trade_change::breakeven_price(20.075, 0.01, Side::Buy) - 20.08).abs() < 1e-10);
    assert!((trade_change::breakeven_price(20.075, 0.01, Side::Sell) - 20.07).abs() < 1e-10);
}
use crate::deterministic::SmallAccount;

#[tokio::test]
async fn default_breakeven_schedules_only_the_reviewed_ticket_without_sending() {
    let (sim, e, mut r) = ready().await;
    r.operation = MobileAction::BreakevenDefault {
        trigger: crate::settings::Trigger::Pips(20.0),
        lock_pips: 0.0,
    };
    let before = sim.snapshot().await.unwrap().positions[0].clone();
    assert!(e.mobile_trade_action(r.clone()).await.unwrap().ok);
    assert_eq!(sim.snapshot().await.unwrap().positions[0], before);
    assert!(e.mobile_breakeven_status(r.ticket).is_some());
    let s = e.settings();
    assert!(
        !s.default_rules.breakeven.enabled,
        "per-ticket scheduling never enables the global rule"
    );
    sim.push_tick("XAUUSD", 2001.0, 2001.2, now_ms());
    e.refresh_snapshot().await.unwrap();
    e.run_mobile_breakeven(&Tick {
        symbol: "XAUUSD".into(),
        bid: 2001.0,
        ask: 2001.2,
        time_ms: now_ms(),
    })
    .await;
    assert_eq!(sim.snapshot().await.unwrap().positions[0].sl, before.sl);
    sim.push_tick("XAUUSD", 2003.0, 2003.2, now_ms());
    e.refresh_snapshot().await.unwrap();
    e.run_mobile_breakeven(&Tick {
        symbol: "XAUUSD".into(),
        bid: 2003.0,
        ask: 2003.2,
        time_ms: now_ms(),
    })
    .await;
    assert_eq!(
        sim.snapshot().await.unwrap().positions[0].sl,
        before.price_open
    );
    assert!(
        e.mobile_trade_action(r).await.unwrap().ok,
        "receipt replays even after the stop changed"
    );
}
#[tokio::test]
async fn default_breakeven_is_persistent_scoped_and_pruned() {
    let (_sim, e, mut r) = ready().await;
    r.operation = MobileAction::BreakevenDefault {
        trigger: crate::settings::Trigger::Pips(20.0),
        lock_pips: 0.0,
    };
    e.mobile_trade_action(r.clone()).await.unwrap();
    let original = e.snapshot().unwrap();
    e.rule_state.lock().unwrap().breakeven_overrides.clear();
    e.restore_mobile_breakeven(&original);
    assert!(
        e.mobile_breakeven_status(r.ticket).is_some(),
        "persisted schedule restores after memory is lost"
    );
    let mut other = original.clone();
    other.server = "OtherBroker".into();
    e.restore_mobile_breakeven(&other);
    assert!(
        e.mobile_breakeven_status(r.ticket).is_none(),
        "same login and ticket on another server is unrelated"
    );
    e.restore_mobile_breakeven(&original);
    assert!(
        e.mobile_breakeven_status(r.ticket).is_some(),
        "switching back restores the original account's schedule"
    );
    let mut disconnected = original.clone();
    disconnected.login = 0;
    disconnected.positions.clear();
    e.restore_mobile_breakeven(&disconnected);
    assert!(
        e.mobile_breakeven_status(r.ticket).is_some(),
        "disconnected placeholder does not prune schedules"
    );
    let mut reused = original.clone();
    reused.positions[0].price_open += 1.0;
    e.restore_mobile_breakeven(&reused);
    assert!(
        e.mobile_breakeven_status(r.ticket).is_none(),
        "ticket reuse cannot inherit a schedule"
    );
    e.restore_mobile_breakeven(&original);
    assert!(
        e.mobile_breakeven_status(r.ticket).is_none(),
        "the invalid schedule was removed from disk"
    );
}
#[tokio::test]
async fn scheduling_rejects_stale_defaults_account_and_trade() {
    let (_sim, e, mut r) = ready().await;
    r.operation = MobileAction::BreakevenDefault {
        trigger: crate::settings::Trigger::Pips(30.0),
        lock_pips: 0.0,
    };
    assert!(e.mobile_trade_action(r.clone()).await.is_err());
    r.operation = MobileAction::BreakevenDefault {
        trigger: crate::settings::Trigger::Pips(20.0),
        lock_pips: 0.0,
    };
    r.account.server = "Wrong".into();
    assert!(e.mobile_trade_action(r.clone()).await.is_err());
    r.account = MobileAccount::from(&e.snapshot().unwrap());
    r.expected.volume *= 2.0;
    assert!(e.mobile_trade_action(r).await.is_err());
}

#[tokio::test]
async fn an_explicit_provider_schedule_does_not_authorize_other_house_actions() {
    use crate::supervision::{Journal, transport::SupervisedTransport};
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let market = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.02,
        sl: 1990.0,
        tp: 2030.0,
        comment: "provider".into(),
    };
    sim.send(&market, "seed-1").await.unwrap();
    sim.send(&market, "seed-2").await.unwrap();
    let snap = sim.snapshot().await.unwrap();
    let ticket = snap.positions[0].ticket;
    let other = snap.positions[1].ticket;
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let mut store = crate::signals::store::Store::default();
    store.baskets.push(
        serde_json::from_value(serde_json::json!({"id":"basket", "channel_id":-1,
        "channel":"provider", "message_id":1, "symbol":"XAUUSD", "side":"buy", "opened_ms":now_ms(),
        "tickets":[ticket, other], "stop":1990.0, "targets":[2030.0]}))
        .unwrap(),
    );
    ledger
        .kv_set("signals", &serde_json::to_string(&store).unwrap())
        .unwrap();
    let transport = Arc::new(SupervisedTransport::new(
        Arc::new(sim.clone()),
        ledger.clone(),
        Arc::new(Journal::memory().unwrap()),
        Settings::default(),
    ));
    let e = Engine::new(
        "mobile",
        Settings::default(),
        ledger,
        Arc::new(BarStore::open_memory().unwrap()),
        transport.clone(),
    );
    transport.attach_engine(&e).unwrap();
    e.refresh_snapshot().await.unwrap();
    e.arm(&ArmAck {
        warning_read: true,
        real_account: false,
    })
    .unwrap();
    let request = MobileTradeRequest {
        mutation_id: format!("mobile:{}", uuid::Uuid::new_v4()),
        account: MobileAccount::from(&snap),
        ticket,
        expected: TradeVersion::position(&snap.positions[0]),
        operation: MobileAction::BreakevenDefault {
            trigger: crate::settings::Trigger::Pips(20.0),
            lock_pips: 0.0,
        },
    };
    e.mobile_trade_action(request).await.unwrap();
    sim.push_tick("XAUUSD", 2003.0, 2003.2, now_ms());
    e.refresh_snapshot().await.unwrap();
    e.run_mobile_breakeven(&Tick {
        symbol: "XAUUSD".into(),
        bid: 2003.0,
        ask: 2003.2,
        time_ms: now_ms(),
    })
    .await;
    let after = sim.snapshot().await.unwrap();
    assert_eq!(
        after.position(ticket).unwrap().sl,
        snap.positions[0].price_open
    );
    assert_eq!(after.position(other).unwrap().sl, 1990.0);
    assert!(matches!(
        transport
            .send(
                &BrokerCommand::ModifyPosition {
                    ticket,
                    sl: 2001.0,
                    tp: 2030.0
                },
                "auto:unrelated-house"
            )
            .await,
        Err(TransportError::Rejected { .. })
    ));
}

/// A broker that blanks every position's comment, as MT5 does after a
/// partial close (3.11).
struct BlankComments(SimTransport);

#[async_trait::async_trait]
impl crate::transport::Transport for BlankComments {
    fn name(&self) -> &'static str {
        "blank-comments"
    }
    fn capabilities(&self) -> crate::transport::Capabilities {
        self.0.capabilities()
    }
    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
        let mut s = self.0.snapshot().await?;
        for p in &mut s.positions {
            p.comment.clear();
        }
        Ok(s)
    }
    async fn history(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        self.0.history(symbol, tf, from, to).await
    }
    async fn history_latest(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        self.0.history_latest(symbol, tf, count, before).await
    }
    async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError> {
        self.0.deals(from, to).await
    }
    async fn ticks(
        &self,
        symbols: &[String],
    ) -> Result<crate::transport::TickStream, TransportError> {
        self.0.ticks(symbols).await
    }
    async fn send(
        &self,
        cmd: &BrokerCommand,
        mutation_id: &str,
    ) -> Result<BrokerResult, TransportError> {
        self.0.send(cmd, mutation_id).await
    }
}

#[tokio::test]
async fn a_strategy_position_keeps_its_owner_when_the_broker_blanks_the_comment() {
    use crate::rules::strategy::{Entry, Session, Strategy};
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let mut settings = Settings::default();
    settings.transport = crate::settings::TransportConfig::Sim;
    settings.strategies.push(Strategy {
        id: "det1".into(),
        enabled: true,
        cooldown_bars: 0,
        session: Session {
            start_minute: 0,
            end_minute: 0,
            days: [true; 7],
            uk_hours: None,
        },
        entry: Entry::Deterministic {
            model: crate::deterministic::Model {
                stop_distance: 10.0,
                ..Default::default()
            },
            small_account: SmallAccount {
                enabled: true,
                ..Default::default()
            },
        },
        ..Default::default()
    });
    let e = Engine::new(
        "mobile",
        settings,
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(BlankComments(sim.clone())),
    );
    e.refresh_snapshot().await.unwrap();
    e.arm(&ArmAck {
        warning_read: true,
        real_account: false,
    })
    .unwrap();
    let entry = MutateRequest {
        client_mutation_id: "st:det1:XAUUSD:M15:900".into(),
        risk_cash: None,
        command: BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.01,
            sl: 1990.0,
            tp: 2020.0,
            comment: "st:det1".into(),
        },
    };
    assert!(e.mutate_inner(entry, true, false).await.unwrap().ok);
    e.refresh_snapshot().await.unwrap();
    let s = e.snapshot().unwrap();
    let p = &s.positions[0];
    assert!(p.comment.is_empty(), "the broker shows no comment at all");
    let request = MobileTradeRequest {
        mutation_id: format!("mobile:{}", uuid::Uuid::new_v4()),
        account: MobileAccount::from(&s),
        ticket: p.ticket,
        expected: TradeVersion::position(p),
        operation: MobileAction::BreakevenDefault {
            trigger: crate::settings::Trigger::Pips(20.0),
            lock_pips: 0.0,
        },
    };
    assert!(
        matches!(e.mobile_trade_action(request).await, Err(EngineError::Invalid(m)) if m == "strategy_owns_position_management"),
        "the strategy still owns its exits by ticket"
    );
    assert_eq!(e.strategy_stats(1).await[0].open, 1);
}
