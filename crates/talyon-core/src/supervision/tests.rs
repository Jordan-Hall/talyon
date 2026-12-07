use super::transport::{SupervisedTransport, account_key, estimate};
use super::*;
use crate::candles::{BarStore, Timeframe};
use crate::engine::{ArmAck, Engine, MutateRequest, now_ms};
use crate::ledger::Ledger;
use crate::model::{AccountSnapshot, Bar, BrokerCommand, Deal, OrderKind, Side, SymbolSpec, Tick};
use crate::settings::Settings;
use crate::signals::store::{Basket, Store};
use crate::transport::{Capabilities, TickStream, Transport, TransportError, sim::SimTransport};
use async_trait::async_trait;
use std::sync::Arc;

fn market() -> BrokerCommand {
    BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.01,
        sl: 1990.0,
        tp: 2020.0,
        comment: "provider".into(),
    }
}
fn snapshot() -> AccountSnapshot {
    let mut s = AccountSnapshot {
        login: 1,
        server: "demo".into(),
        currency: "USD".into(),
        equity: 100.0,
        balance: 100.0,
        timestamp_ms: now_ms(),
        ..Default::default()
    };
    s.specs.insert("XAUUSD".into(), SymbolSpec::xauusd());
    s.quotes.insert(
        "XAUUSD".into(),
        Tick {
            symbol: "XAUUSD".into(),
            bid: 2000.0,
            ask: 2000.2,
            time_ms: now_ms(),
        },
    );
    s
}
fn cost() -> Estimate {
    Estimate {
        estimated_cost_cash: 0.5,
        risk_cash: 10.0,
        spread_ticks: 20.0,
        net_target_cash: Some(20.0),
        costs_calibrated: true,
    }
}
fn result(ok: bool) -> BrokerResult {
    BrokerResult {
        ok,
        ..Default::default()
    }
}
fn blocked(value: Prepared, expected: &str) {
    match value {
        Prepared::Blocked(reason) => assert_eq!(reason, expected),
        _ => panic!("expected {expected}"),
    }
}
fn configured() -> Journal {
    let j = Journal::memory().unwrap();
    j.observe("account", 100.0, 1000, 1000).unwrap();
    j
}

#[test]
fn an_unprepared_receipt_is_not_silently_accepted() {
    let j = configured();
    assert!(
        j.finish(
            "account",
            "missing",
            "accepted",
            Some(&result(true)),
            "",
            1000
        )
        .is_err()
    );
}
#[test]
fn policy_defaults_do_not_change_provider_economics() {
    let p: Policy = serde_json::from_str("{}").unwrap();
    assert!(!p.enabled);
    assert!(!p.enforce_providers);
    p.validate().unwrap();
}
#[test]
fn invalid_or_uncalibrated_policies_are_refused() {
    for v in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
        assert!(
            Policy {
                max_cost_total: Some(v),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
    assert!(
        Policy {
            enabled: true,
            max_cost_hour: Some(1.0),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        Policy {
            min_net_target: Some(0.0),
            ..Default::default()
        }
        .validate()
        .is_ok()
    );
    assert!(serde_json::from_str::<Policy>(r#"{"enabledd":true}"#).is_err());
}
#[test]
fn zero_target_floor_still_requires_calibration_when_enabled() {
    assert!(
        Policy {
            enabled: true,
            min_net_target: Some(0.0),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}
#[test]
fn gold_costs_use_the_broker_grid_and_do_not_double_charge_spread() {
    let p = Policy {
        commission_round_trip_per_lot: 7.0,
        slippage_ticks_per_side: 2.0,
        costs_calibrated: true,
        ..Default::default()
    };
    let e = estimate(&market(), &snapshot(), &p).unwrap();
    assert!((e.spread_ticks - 20.0).abs() < 1e-8);
    assert!((e.estimated_cost_cash - 0.31).abs() < 1e-8);
    assert!((e.risk_cash - 10.2).abs() < 1e-8);
    assert!((e.net_target_cash.unwrap() - 19.69).abs() < 1e-8);
}
#[test]
fn exact_symbol_cost_models_override_the_default() {
    let mut p = Policy::default();
    p.instrument_costs.insert(
        "XAUUSD".into(),
        CostModel {
            commission_round_trip_per_lot: 8.0,
            slippage_ticks_per_side: 1.0,
            calibrated: true,
        },
    );
    let e = estimate(&market(), &snapshot(), &p).unwrap();
    assert!((e.estimated_cost_cash - 0.30).abs() < 1e-8);
    assert!(e.costs_calibrated);
    assert!(!p.cost_model("BTCUSD").calibrated);
}
#[test]
fn account_keys_include_server_login_and_currency() {
    let s = snapshot();
    assert_ne!(
        account_key(&s),
        account_key(&AccountSnapshot {
            server: "other".into(),
            ..s.clone()
        })
    );
    assert_ne!(
        account_key(&s),
        account_key(&AccountSnapshot {
            login: 2,
            ..s.clone()
        })
    );
    assert_ne!(
        account_key(&s),
        account_key(&AccountSnapshot {
            currency: "GBP".into(),
            ..s.clone()
        })
    );
}
#[test]
fn payload_conflict_never_becomes_a_second_send() {
    let j = configured();
    assert!(matches!(
        j.prepare("account", "one", r#"{"a":1,"b":2}"#, "house", &cost(), 1000)
            .unwrap(),
        Prepared::Fresh
    ));
    j.finish("account", "one", "accepted", Some(&result(true)), "", 1001)
        .unwrap();
    assert!(matches!(
        j.prepare("account", "one", r#"{"b":2,"a":1}"#, "house", &cost(), 1002)
            .unwrap(),
        Prepared::Replay(_)
    ));
    blocked(
        j.prepare("account", "one", r#"{"a":2,"b":2}"#, "house", &cost(), 1003)
            .unwrap(),
        "mutation_id_payload_conflict",
    );
}
#[test]
fn manual_resume_does_not_clear_the_rolling_budget() {
    let j = configured();
    let p = Policy {
        enabled: true,
        max_cost_hour: Some(0.5),
        costs_calibrated: true,
        ..Default::default()
    };
    j.set_policy("account", &p).unwrap();
    assert!(matches!(
        j.prepare("account", "one", "{}", "house", &cost(), 1000)
            .unwrap(),
        Prepared::Fresh
    ));
    j.finish("account", "one", "accepted", Some(&result(true)), "", 1001)
        .unwrap();
    j.pause("account", "operator").unwrap();
    j.resume("account").unwrap();
    blocked(
        j.prepare("account", "two", "{}", "house", &cost(), 2000)
            .unwrap(),
        "hourly_cost_budget",
    );
    assert!(matches!(
        j.prepare("account", "three", "{}", "house", &cost(), 3_601_000)
            .unwrap(),
        Prepared::Fresh
    ));
}
#[test]
fn prepared_and_unknown_costs_never_expire_as_free_money() {
    let j = configured();
    j.prepare("account", "one", "{}", "house", &cost(), 1000)
        .unwrap();
    j.finish("account", "one", "unknown", None, "timeout", 1001)
        .unwrap();
    j.resume("account").unwrap();
    blocked(
        j.prepare("account", "two", "{}", "provider", &cost(), 90_000_000)
            .unwrap(),
        "unresolved_entry",
    );
    let s = j.status("account", 90_000_000).unwrap();
    assert_eq!(s.metrics.estimated_unconfirmed_cost, 0.5);
    assert_eq!(s.metrics.estimated_committed_hour, 0.5);
}
#[test]
fn corrupted_policy_is_not_reset_to_permissive_defaults() {
    let j = configured();
    j.lock()
        .unwrap()
        .execute("UPDATE supervision_accounts SET policy_json='not json'", [])
        .unwrap();
    assert!(j.account("account").is_err());
    assert!(
        j.prepare("account", "one", "{}", "provider", &cost(), 1000)
            .is_err()
    );
}
#[test]
fn terminal_receipts_cannot_regress_to_unknown() {
    let j = configured();
    j.prepare("account", "one", "{}", "house", &cost(), 1000)
        .unwrap();
    j.finish("account", "one", "accepted", Some(&result(true)), "", 1001)
        .unwrap();
    j.finish("account", "one", "unknown", None, "late timeout", 1002)
        .unwrap();
    assert_eq!(j.status("account", 1003).unwrap().metrics.unresolved, 0);
    assert!(
        j.finish("account", "one", "accepted", Some(&result(false)), "", 1003)
            .is_err()
    );
}
#[test]
fn provider_exemption_does_not_bypass_unknown_send_or_manual_pause() {
    let j = configured();
    j.set_policy(
        "account",
        &Policy {
            enabled: true,
            max_cost_hour: Some(0.1),
            costs_calibrated: true,
            ..Default::default()
        },
    )
    .unwrap();
    blocked(
        j.prepare("account", "house", "{}", "house", &cost(), 1000)
            .unwrap(),
        "hourly_cost_budget",
    );
    assert!(matches!(
        j.prepare("account", "provider", "{}", "provider", &cost(), 1000)
            .unwrap(),
        Prepared::Fresh
    ));
    j.finish(
        "account",
        "provider",
        "accepted",
        Some(&result(true)),
        "",
        1001,
    )
    .unwrap();
    j.pause("account", "operator").unwrap();
    blocked(
        j.prepare("account", "another", "{}", "provider", &cost(), 1002)
            .unwrap(),
        "manual_pause",
    );
}
#[test]
fn restart_preserves_manual_pause_and_commitments() {
    let path = std::env::temp_dir().join(format!("gd-supervision-{}.db", uuid::Uuid::new_v4()));
    {
        let j = Journal::open(&path).unwrap();
        j.observe("account", 100.0, 1000, 1000).unwrap();
        j.prepare("account", "one", "{}", "house", &cost(), 1000)
            .unwrap();
        j.pause("account", "operator").unwrap();
    }
    {
        let j = Journal::open(&path).unwrap();
        let s = j.status("account", 5000).unwrap();
        assert!(s.account.paused);
        assert_eq!(s.metrics.unresolved, 1);
        assert_eq!(s.metrics.estimated_committed_total, 0.5);
    }
    std::fs::remove_file(&path).unwrap();
}

fn stored_basket(tickets: Vec<i64>) -> Basket {
    Basket {
        id: "basket".into(),
        channel_id: -1,
        channel: "provider".into(),
        message_id: 1,
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        opened_ms: now_ms(),
        tickets,
        stop: 1990.0,
        targets: vec![2020.0],
        risk_free: false,
        closed_ms: 0,
        closure_stop: None,
        trail_pips: None,
        bare: false,
        close_at_ms: 0,
        pending_until_ms: 0,
        pair: None,
        unsent: None,
        topic_id: None,
        answers: None,
        source: None,
        last_pnl: None,
        first_entry: None,
        zone: None,
        limit_breakeven_ms: 0,
    }
}
fn supervised(sim: &SimTransport) -> (Arc<SupervisedTransport>, Arc<Ledger>) {
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let transport = Arc::new(SupervisedTransport::new(
        Arc::new(sim.clone()),
        ledger.clone(),
        Arc::new(Journal::memory().unwrap()),
        Settings::default(),
    ));
    (transport, ledger)
}
#[tokio::test]
async fn registered_provider_bypasses_cost_filter_but_not_a_manual_pause() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let (t, ledger) = supervised(&sim);
    let snap = t.snapshot().await.unwrap();
    let key = account_key(&snap);
    t.journal
        .set_policy(
            &key,
            &Policy {
                enabled: true,
                costs_calibrated: true,
                max_cost_total: Some(0.1),
                ..Default::default()
            },
        )
        .unwrap();
    let mut store = Store::default();
    store.baskets.push(stored_basket(vec![]));
    ledger
        .kv_set("signals", &serde_json::to_string(&store).unwrap())
        .unwrap();
    assert!(matches!(
        t.send(&market(), "st:house").await,
        Err(TransportError::Rejected { .. })
    ));
    assert!(t.send(&market(), "basket-leg0").await.unwrap().ok);
    t.journal.pause(&key, "operator").unwrap();
    assert!(matches!(
        t.send(&market(), "basket-leg1").await,
        Err(TransportError::Rejected { .. })
    ));
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
}
#[tokio::test]
async fn house_rules_cannot_modify_provider_positions_but_explicit_management_can() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let receipt = sim.send(&market(), "seed").await.unwrap();
    let ticket = receipt.position.or(receipt.order).unwrap();
    let (t, ledger) = supervised(&sim);
    let snap = t.snapshot().await.unwrap();
    let mut store = Store::default();
    store.baskets.push(stored_basket(vec![ticket]));
    ledger
        .kv_set("signals", &serde_json::to_string(&store).unwrap())
        .unwrap();
    let amend = BrokerCommand::ModifyPosition {
        ticket,
        sl: 1992.0,
        tp: 2020.0,
    };
    assert!(matches!(
        t.send(&amend, "auto:house").await,
        Err(TransportError::Rejected { .. })
    ));
    assert_eq!(
        sim.snapshot().await.unwrap().position(ticket).unwrap().sl,
        1990.0
    );
    t.journal
        .pause(&account_key(&snap), "pause entries, not protection")
        .unwrap();
    assert!(t.send(&amend, "basket-sl-amendment").await.unwrap().ok);
    assert!(
        t.send(
            &BrokerCommand::ClosePosition {
                ticket,
                volume: None
            },
            "manual-close"
        )
        .await
        .unwrap()
        .ok
    );
    assert!(sim.snapshot().await.unwrap().positions.is_empty());
}

#[derive(Clone)]
struct LostReceipt {
    sim: SimTransport,
}
#[async_trait]
impl Transport for LostReceipt {
    fn name(&self) -> &'static str {
        "lost-receipt-test"
    }
    fn capabilities(&self) -> Capabilities {
        self.sim.capabilities()
    }
    async fn snapshot(&self) -> std::result::Result<AccountSnapshot, TransportError> {
        self.sim.snapshot().await
    }
    async fn history(
        &self,
        s: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> std::result::Result<Vec<Bar>, TransportError> {
        self.sim.history(s, tf, from, to).await
    }
    async fn history_latest(
        &self,
        s: &str,
        tf: Timeframe,
        n: usize,
        before: Option<i64>,
    ) -> std::result::Result<Vec<Bar>, TransportError> {
        self.sim.history_latest(s, tf, n, before).await
    }
    async fn deals(&self, from: i64, to: i64) -> std::result::Result<Vec<Deal>, TransportError> {
        self.sim.deals(from, to).await
    }
    async fn ticks(&self, symbols: &[String]) -> std::result::Result<TickStream, TransportError> {
        self.sim.ticks(symbols).await
    }
    async fn send(
        &self,
        cmd: &BrokerCommand,
        id: &str,
    ) -> std::result::Result<BrokerResult, TransportError> {
        self.sim.send(cmd, id).await?;
        Err(TransportError::Timeout)
    }
}
#[tokio::test]
async fn broker_acceptance_with_lost_receipt_reconciles_without_duplicate_entry() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let t = Arc::new(SupervisedTransport::new(
        Arc::new(LostReceipt { sim: sim.clone() }),
        ledger.clone(),
        Arc::new(Journal::memory().unwrap()),
        Settings::default(),
    ));
    let engine = Engine::new(
        "test",
        Settings::default(),
        ledger.clone(),
        Arc::new(BarStore::open_memory().unwrap()),
        t.clone(),
    );
    t.attach_engine(&engine).unwrap();
    engine.refresh_snapshot().await.unwrap();
    engine
        .arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
    let req = MutateRequest {
        client_mutation_id: "lost-entry".into(),
        command: market(),
        risk_cash: None,
    };
    assert!(engine.mutate(req.clone()).await.is_err());
    let key = account_key(&engine.snapshot().unwrap());
    assert_eq!(
        t.journal.status(&key, now_ms()).unwrap().metrics.unresolved,
        1
    );
    t.journal.resume(&key).unwrap();
    assert!(engine.mutate(req.clone()).await.is_err());
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
    assert_eq!(engine.reconcile_uncertain().await.unwrap(), 1);
    // The ledger can answer this one, so no snapshot is needed.
    t.reconcile_journal(&key, None).unwrap();
    assert!(engine.mutate(req).await.unwrap().ok);
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
    assert_eq!(
        t.journal.status(&key, now_ms()).unwrap().metrics.unresolved,
        0
    );
}
#[tokio::test]
async fn pending_order_costs_use_the_broker_spec_without_a_maker_rebate_assumption() {
    let mut s = snapshot();
    s.specs.get_mut("XAUUSD").unwrap().volume_step = 0.001;
    s.specs.get_mut("XAUUSD").unwrap().volume_min = 0.001;
    let cmd = BrokerCommand::Pending {
        symbol: "XAUUSD".into(),
        kind: OrderKind::BuyLimit,
        volume: 0.003,
        price: 1998.0,
        sl: 1990.0,
        tp: 2020.0,
        stop_limit: 0.0,
        expiry: 0,
        comment: String::new(),
    };
    let c = estimate(&cmd, &s, &Policy::default()).unwrap();
    assert!((c.estimated_cost_cash - 0.06).abs() < 1e-8);
    assert!((c.risk_cash - 2.4).abs() < 1e-8);
}

#[test]
fn a_half_observed_account_is_not_an_account_change() {
    // 19 Sep: a bridge reconnect published a snapshot with a blank server, the
    // supervision saw an "account change", disarmed as "user" and wiped the
    // stored arm intent - the desk stopped coming back armed after restarts.
    let full = snapshot();
    assert!(super::transport::complete(&full));
    assert!(!super::transport::complete(&AccountSnapshot {
        server: String::new(),
        ..full.clone()
    }));
    assert!(!super::transport::complete(&AccountSnapshot {
        currency: " ".into(),
        ..full.clone()
    }));
    assert!(!super::transport::complete(&AccountSnapshot {
        login: 0,
        ..full.clone()
    }));
}

/// A lost response used to lock the account out for good: the journal kept a
/// `prepared` attempt the ledger knew nothing about, and ONE unresolved entry
/// refuses every later entry on the account. The broker's own book settles it.
#[tokio::test]
async fn an_attempt_the_ledger_cannot_explain_is_settled_from_the_broker() {
    use crate::model::Order;

    let sim = SimTransport::new(1_000.0);
    let (t, _ledger) = supervised(&sim);
    let key = account_key(&sim.snapshot().await.unwrap());
    let payload = serde_json::json!({
        "type": "pending", "symbol": "XAUUSD", "kind": "sell_limit",
        "volume": 0.01, "price": 4350.0, "comment": "Omegas Pulses Zones 41#f8bcea04"
    })
    .to_string();

    // Prepared, then nothing: the reply was lost, so no receipt was written.
    let long_ago = now_ms() - 600_000;
    let est = Estimate {
        estimated_cost_cash: 0.16,
        risk_cash: 3.7,
        spread_ticks: 2.0,
        net_target_cash: None,
        costs_calibrated: true,
    };
    // The account has to be known before an attempt can be recorded against
    // it, which a real snapshot does on the way past.
    let seen = sim.snapshot().await.unwrap();
    t.journal
        .observe(&key, seen.equity, seen.timestamp_ms, long_ago)
        .unwrap();
    t.journal
        .prepare(&key, "bkt-1-leg2", &payload, "provider", &est, long_ago)
        .unwrap();
    assert_eq!(
        t.journal.unresolved(&key).unwrap().len(),
        1,
        "one attempt is unresolved"
    );

    // The broker holds an order carrying this mutation's tag, so it happened.
    let mut snap = sim.snapshot().await.unwrap();
    snap.orders.push(Order {
        ticket: 2069772921,
        symbol: "XAUUSD".into(),
        kind: OrderKind::SellLimit,
        volume: 0.01,
        price: 4350.0,
        sl: 4355.0,
        tp: 4337.0,
        time_setup: 0,
        comment: "Omegas Pulses Zon#f8bcea04".into(),
        stop_limit: 0.0,
        expiry: 0,
    });
    assert_eq!(t.reconcile_journal(&key, Some(&snap)).unwrap(), 1);
    assert!(
        t.journal.unresolved(&key).unwrap().is_empty(),
        "the account is no longer locked out"
    );
}

#[tokio::test]
async fn absence_from_the_book_never_proves_a_dealer_rejection() {
    let sim = SimTransport::new(1_000.0);
    let (transport, _) = supervised(&sim);
    let snap = sim.snapshot().await.unwrap();
    let key = account_key(&snap);
    let sent = now_ms() - 20 * 60_000;
    transport
        .journal
        .observe(&key, snap.equity, snap.timestamp_ms, sent)
        .unwrap();
    let payload = serde_json::to_string(&BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.01,
        sl: 1990.0,
        tp: 2020.0,
        comment: "late#12345678".into(),
    })
    .unwrap();
    transport
        .journal
        .prepare(&key, "delayed", &payload, "manual", &cost(), sent)
        .unwrap();
    assert_eq!(transport.reconcile_journal(&key, Some(&snap)).unwrap(), 0);
    assert_eq!(transport.journal.unresolved(&key).unwrap().len(), 1);
}

#[tokio::test]
async fn a_terminal_receipt_cannot_settle_another_account_before_engine_activation() {
    let sim = SimTransport::new(1_000.0);
    let (transport, ledger) = supervised(&sim);
    let incoming = sim.snapshot().await.unwrap();
    let previous = AccountSnapshot {
        server: "previous-broker".into(),
        ..incoming.clone()
    };
    let previous_key = account_key(&previous);
    let incoming_key = account_key(&incoming);
    let payload = serde_json::to_string(&market()).unwrap();
    ledger
        .activate_account(previous.login, &previous.server)
        .unwrap();
    ledger
        .begin_mutation("same-id", &payload, now_ms())
        .unwrap();
    ledger
        .finish_mutation(
            "same-id",
            &BrokerResult {
                ok: true,
                order: Some(42),
                ..Default::default()
            },
            now_ms(),
        )
        .unwrap();
    for (key, snapshot) in [(&previous_key, &previous), (&incoming_key, &incoming)] {
        transport
            .journal
            .observe(key, snapshot.equity, snapshot.timestamp_ms, now_ms())
            .unwrap();
        assert!(matches!(
            transport
                .journal
                .prepare(key, "same-id", &payload, "manual", &cost(), now_ms())
                .unwrap(),
            Prepared::Fresh
        ));
    }
    // snapshot() reconciles the incoming journal before Engine activates it.
    transport.snapshot().await.unwrap();
    assert_eq!(
        transport.journal.unresolved(&incoming_key).unwrap().len(),
        1
    );
    assert!(
        ledger
            .mutation_receipt("same-id", &payload)
            .unwrap()
            .is_some(),
        "A is still the active ledger account"
    );
    assert_eq!(transport.reconcile_journal(&incoming_key, None).unwrap(), 0);
    assert_eq!(transport.reconcile_journal(&previous_key, None).unwrap(), 1);
    assert!(
        transport
            .journal
            .unresolved(&previous_key)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        transport.journal.unresolved(&incoming_key).unwrap().len(),
        1
    );
}

struct AccountSwitch {
    sim: SimTransport,
    identity: std::sync::Mutex<Option<(i64, String, String)>>,
    sent: std::sync::atomic::AtomicUsize,
}
#[async_trait]
impl Transport for AccountSwitch {
    fn name(&self) -> &'static str {
        "account-switch-test"
    }
    fn capabilities(&self) -> Capabilities {
        self.sim.capabilities()
    }
    async fn snapshot(&self) -> std::result::Result<AccountSnapshot, TransportError> {
        let mut snapshot = self.sim.snapshot().await?;
        if let Some((login, server, currency)) = self.identity.lock().unwrap().clone() {
            snapshot.login = login;
            snapshot.server = server;
            snapshot.currency = currency;
        }
        Ok(snapshot)
    }
    async fn history(
        &self,
        s: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> std::result::Result<Vec<Bar>, TransportError> {
        self.sim.history(s, tf, from, to).await
    }
    async fn history_latest(
        &self,
        s: &str,
        tf: Timeframe,
        n: usize,
        before: Option<i64>,
    ) -> std::result::Result<Vec<Bar>, TransportError> {
        self.sim.history_latest(s, tf, n, before).await
    }
    async fn deals(&self, from: i64, to: i64) -> std::result::Result<Vec<Deal>, TransportError> {
        self.sim.deals(from, to).await
    }
    async fn ticks(&self, symbols: &[String]) -> std::result::Result<TickStream, TransportError> {
        self.sim.ticks(symbols).await
    }
    async fn send(
        &self,
        command: &BrokerCommand,
        id: &str,
    ) -> std::result::Result<BrokerResult, TransportError> {
        self.sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.sim.send(command, id).await
    }
}

#[tokio::test]
async fn management_mutations_cannot_follow_same_numbered_tickets_to_another_account() {
    for origin in ["manual:", "auto:"] {
        for operation in 0..5 {
            let sim = SimTransport::new(10_000.0);
            sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
            let position = sim
                .send(
                    &BrokerCommand::Market {
                        symbol: "XAUUSD".into(),
                        side: Side::Buy,
                        volume: 0.02,
                        sl: 1990.0,
                        tp: 2020.0,
                        comment: "seed-position".into(),
                    },
                    "seed-position",
                )
                .await
                .unwrap()
                .position
                .unwrap();
            let order = sim
                .send(
                    &BrokerCommand::Pending {
                        symbol: "XAUUSD".into(),
                        kind: OrderKind::BuyLimit,
                        volume: 0.01,
                        price: 1995.0,
                        sl: 1985.0,
                        tp: 2020.0,
                        stop_limit: 0.0,
                        expiry: 0,
                        comment: "seed-order".into(),
                    },
                    "seed-order",
                )
                .await
                .unwrap()
                .order
                .unwrap();
            let inner = Arc::new(AccountSwitch {
                sim: sim.clone(),
                identity: std::sync::Mutex::new(None),
                sent: std::sync::atomic::AtomicUsize::new(0),
            });
            let ledger = Arc::new(Ledger::open_memory().unwrap());
            let supervised = Arc::new(SupervisedTransport::new(
                inner.clone(),
                ledger.clone(),
                Arc::new(Journal::memory().unwrap()),
                Settings::default(),
            ));
            let engine = Engine::new(
                "identity-test",
                Settings::default(),
                ledger.clone(),
                Arc::new(BarStore::open_memory().unwrap()),
                supervised.clone(),
            );
            supervised.attach_engine(&engine).unwrap();
            engine.refresh_snapshot().await.unwrap();
            engine
                .arm(&ArmAck {
                    warning_read: true,
                    real_account: false,
                })
                .unwrap();
            let before = engine.snapshot().unwrap();
            *inner.identity.lock().unwrap() = Some((
                before.login,
                "another-broker".into(),
                before.currency.clone(),
            ));
            let command = match operation {
                0 => BrokerCommand::ModifyPosition {
                    ticket: position,
                    sl: 1992.0,
                    tp: 2020.0,
                },
                1 => BrokerCommand::ClosePosition {
                    ticket: position,
                    volume: Some(0.01),
                },
                2 => BrokerCommand::ClosePosition {
                    ticket: position,
                    volume: None,
                },
                3 => BrokerCommand::ModifyOrder {
                    ticket: order,
                    price: 1996.0,
                    sl: 1986.0,
                    tp: 2020.0,
                },
                _ => BrokerCommand::CancelOrder { ticket: order },
            };
            let id = format!("{origin}management-{operation}");
            let result = engine
                .mutate(MutateRequest {
                    client_mutation_id: id.clone(),
                    command,
                    risk_cash: None,
                })
                .await;
            match result {
                Ok(receipt) => assert!(
                    !receipt.ok && receipt.error.contains("broker_account_changed"),
                    "{id}: {receipt:?}"
                ),
                Err(error) => assert!(
                    error.to_string().contains("broker_account_changed"),
                    "{id}: {error}"
                ),
            }
            assert_eq!(
                inner.sent.load(std::sync::atomic::Ordering::SeqCst),
                0,
                "{id} reached the wrong broker account"
            );
            assert!(!engine.armed());
            let after = sim.snapshot().await.unwrap();
            assert_eq!(after.positions, before.positions);
            assert_eq!(after.orders, before.orders);
            assert_eq!(
                ledger.mutation_status(&id).unwrap().as_deref(),
                Some("rejected"),
                "the command was definitively refused before send"
            );
        }
    }
}

#[tokio::test]
async fn management_requires_a_complete_fresh_account_even_without_an_attached_engine() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let inner = Arc::new(AccountSwitch {
        sim,
        identity: std::sync::Mutex::new(Some((0, String::new(), "USD".into()))),
        sent: std::sync::atomic::AtomicUsize::new(0),
    });
    let transport = SupervisedTransport::new(
        inner.clone(),
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(Journal::memory().unwrap()),
        Settings::default(),
    );
    let result = transport
        .send(
            &BrokerCommand::CancelOrder { ticket: 42 },
            "manual:incomplete",
        )
        .await;
    assert!(
        matches!(result, Err(TransportError::Rejected { msg, .. }) if msg.contains("account_not_fully_observed"))
    );
    assert_eq!(inner.sent.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// 11 Nov, native app: "1 command not confirmed", then every entry refused
/// with `supervision:unresolved_entry`. The send never reached the broker,
/// so nothing could ever settle it. Ten minutes on, with fresh history and
/// the whole book showing nothing with its tag, the engine settles it as
/// rejected, supervision copies that on the next account read, and new
/// entries go through again.
#[tokio::test]
async fn an_entry_that_never_reached_the_broker_stops_pausing_new_entries_after_ten_minutes() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let t = Arc::new(SupervisedTransport::new(
        Arc::new(sim.clone()),
        ledger.clone(),
        Arc::new(Journal::memory().unwrap()),
        Settings::default(),
    ));
    let engine = Engine::new(
        "test",
        Settings::default(),
        ledger.clone(),
        Arc::new(BarStore::open_memory().unwrap()),
        t.clone(),
    );
    t.attach_engine(&engine).unwrap();
    engine.refresh_snapshot().await.unwrap();
    engine
        .arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
    let key = account_key(&engine.snapshot().unwrap());

    // What the lost send left behind: a journal attempt with no outcome and
    // a ledger command in doubt, both from eleven minutes ago.
    let sent = now_ms() - crate::engine::ABSENT_ENTRY_SETTLES_AFTER_MS - 60_000;
    // On another market, as on the owner's phone: the same market's entries
    // already wait in the engine for the one in doubt.
    let lost = BrokerCommand::Market {
        symbol: "BTCUSD".into(),
        side: Side::Sell,
        volume: 0.01,
        sl: 90_500.0,
        tp: 89_000.0,
        comment: format!("manual#{}", crate::engine::short_id("lost-sell")),
    };
    let payload = serde_json::to_string(&lost).unwrap();
    ledger.begin_mutation("lost-sell", &payload, sent).unwrap();
    ledger
        .mark_uncertain("lost-sell", "timeout", sent + 35_000)
        .unwrap();
    assert!(matches!(
        t.journal
            .prepare(&key, "lost-sell", &payload, "manual", &cost(), sent)
            .unwrap(),
        Prepared::Fresh
    ));
    t.journal
        .finish(&key, "lost-sell", "unknown", None, "timeout", sent + 35_000)
        .unwrap();

    let next = MutateRequest {
        client_mutation_id: "next-sell".into(),
        command: market(),
        risk_cash: None,
    };
    let refused = engine.mutate(next.clone()).await;
    assert!(
        format!("{refused:?}").contains("unresolved_entry"),
        "{refused:?}"
    );

    assert_eq!(engine.reconcile_uncertain().await.unwrap(), 1);
    assert_eq!(
        ledger.mutation_status("lost-sell").unwrap().as_deref(),
        Some("rejected")
    );
    // Settled in the same pass: no waiting for the next poll.
    assert_eq!(
        t.journal.status(&key, now_ms()).unwrap().metrics.unresolved,
        0
    );
    assert!(engine.status().uncertain.is_empty());
    let placed = engine
        .mutate(MutateRequest {
            client_mutation_id: "after-sell".into(),
            command: market(),
            risk_cash: None,
        })
        .await
        .unwrap();
    assert!(placed.ok, "{placed:?}");
    assert_eq!(
        sim.snapshot().await.unwrap().positions.len(),
        1,
        "only the new trade; the lost one was never sent again"
    );
}
