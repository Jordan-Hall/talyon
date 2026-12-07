use super::*;
use crate::deterministic::{Model, SmallAccount};
use crate::rules::strategy::{Blocked, Entry, Guards, Session, Signal, Strategy};
use crate::transport::sim::SimTransport;

fn strategy() -> Strategy {
    Strategy {
        id: "det1".into(),
        enabled: true,
        with_bias_only: false,
        cooldown_bars: 0,
        session: Session {
            start_minute: 0,
            end_minute: 0,
            days: [true; 7],
            uk_hours: None,
        },
        entry: Entry::Deterministic {
            model: Model {
                stop_distance: 10.0,
                ..Default::default()
            },
            small_account: SmallAccount {
                enabled: true,
                ..Default::default()
            },
        },
        ..Default::default()
    }
}
async fn ready(balance: f64) -> (SimTransport, Arc<Engine>) {
    let sim = SimTransport::new(balance);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let mut settings = Settings::default();
    settings.transport = crate::settings::TransportConfig::Sim;
    // These tests are about the small-account exception to the cap, so the cap is on.
    settings.account_risk_cap_pct = 10.0;
    settings.symbols = vec!["XAUUSD".into()];
    settings.strategies.push(strategy());
    let e = Engine::new(
        "deterministic-test",
        settings,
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
    (sim, e)
}
fn request(volume: f64, stop: f64) -> MutateRequest {
    MutateRequest {
        client_mutation_id: "st:det1:XAUUSD:M15:900".into(),
        risk_cash: None,
        command: BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume,
            sl: stop,
            tp: 2020.0,
            comment: "st:det1".into(),
        },
    }
}

#[tokio::test]
async fn hundred_dollar_native_minimum_is_not_rejected_by_three_percent_cap() {
    let (sim, e) = ready(100.0).await;
    assert!(
        e.mutate_inner(request(0.01, 1990.0), true, false)
            .await
            .unwrap()
            .ok
    );
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
    assert!((e.ledger.reserved_total().unwrap() - 10.2).abs() < 1e-8);
    assert_eq!(
        e.settings().account_risk_cap_pct,
        10.0,
        "the exception never rewrites the cap"
    );
}
#[tokio::test]
async fn public_api_cannot_forge_a_native_minimum_exception() {
    let (sim, e) = ready(100.0).await;
    assert!(matches!(
        e.mutate(request(0.01, 1990.0)).await,
        Err(EngineError::RiskCap)
    ));
    assert!(sim.snapshot().await.unwrap().positions.is_empty());
}
#[tokio::test]
async fn above_minimum_volume_does_not_receive_an_exception() {
    let (_, e) = ready(100.0).await;
    assert!(matches!(
        e.mutate_inner(request(0.02, 1990.0), true, false).await,
        Err(EngineError::RiskCap)
    ));
}
#[tokio::test]
async fn threshold_dispatch_boundary_is_750_not_750_inclusive() {
    for (equity, admitted) in [(749.99, true), (750.0, false)] {
        let (_, e) = ready(equity).await;
        let result = e.mutate_inner(request(0.01, 1890.0), true, false).await;
        assert_eq!(result.is_ok_and(|r| r.ok), admitted);
    }
}
#[tokio::test]
async fn an_overrisk_flag_does_not_make_stale_quotes_tradeable() {
    let (_, e) = ready(100.0).await;
    e.snapshot
        .write()
        .unwrap()
        .as_mut()
        .unwrap()
        .quotes
        .get_mut("XAUUSD")
        .unwrap()
        .time_ms = now_ms() - 120_000;
    assert!(matches!(
        e.mutate_inner(request(0.01, 1990.0), true, false).await,
        Err(EngineError::StaleQuote(_))
    ));
}
#[test]
fn native_planning_never_promotes_minimum_at_or_above_threshold() {
    let st = strategy();
    let sig = Signal {
        side: Side::Buy,
        reason: "test".into(),
        stop_anchor: 1990.0,
        target: None,
    };
    let bar = Bar {
        time: 900,
        open: 1999.0,
        high: 2001.0,
        low: 1998.0,
        close: 2000.0,
        volume: 1.0,
    };
    let base = Guards {
        equity: 100.0,
        minimum_overrisk: true,
        ..Default::default()
    };
    let plan = rules::strategy::plan(&st, &sig, &bar, &SymbolSpec::xauusd(), 2.0, &base).unwrap();
    assert!(
        matches!(plan, BrokerCommand::Market { volume, sl, .. } if volume == 0.01 && sl == 1990.0)
    );
    let normal = Guards {
        equity: 750.0,
        minimum_overrisk: false,
        ..base
    };
    assert_eq!(
        rules::strategy::plan(&st, &sig, &bar, &SymbolSpec::xauusd(), 2.0, &normal),
        Err(Blocked::Unaffordable)
    );
}
#[test]
fn explicit_small_account_policy_does_not_claim_an_equity_loss_floor() {
    let st = strategy();
    let sig = Signal {
        side: Side::Buy,
        reason: "wide stop".into(),
        stop_anchor: 1850.0,
        target: None,
    };
    let bar = Bar {
        time: 900,
        open: 1999.0,
        high: 2001.0,
        low: 1998.0,
        close: 2000.0,
        volume: 1.0,
    };
    let g = Guards {
        equity: 100.0,
        minimum_overrisk: true,
        ..Default::default()
    };
    assert!(rules::strategy::plan(&st, &sig, &bar, &SymbolSpec::xauusd(), 2.0, &g).is_ok());
    // Margin and actual execution are separate broker conditions, not proved by planning.
}
#[tokio::test]
async fn the_closed_bar_engine_reaches_the_native_model_and_submits_once() {
    let (sim, e) = ready(100.0).await;
    let latest = now_ms() / 1000 / 900 * 900 - 900;
    let bars: Vec<Bar> = (0..300)
        .map(|i| {
            let price = 1701.0 + i as f64;
            Bar {
                time: latest - (299 - i) * 900,
                open: price - 0.1,
                high: price + 0.2,
                low: price - 0.2,
                close: price,
                volume: 1.0,
            }
        })
        .collect();
    e.bars.upsert("XAUUSD", Timeframe::M15, &bars).unwrap();
    e.run_strategies("XAUUSD", Timeframe::M15, bars.last().unwrap())
        .await;
    e.run_strategies("XAUUSD", Timeframe::M15, bars.last().unwrap())
        .await;
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
}

#[tokio::test]
async fn house_breakeven_does_not_rewrite_the_native_models_stop() {
    let (sim, e) = ready(100.0).await;
    e.settings.write().unwrap().default_rules.breakeven.enabled = true;
    e.settings.write().unwrap().default_rules.breakeven.trigger =
        crate::settings::Trigger::Pips(1.0);
    assert!(
        e.mutate_inner(request(0.01, 1990.0), true, false)
            .await
            .unwrap()
            .ok
    );
    sim.push_tick("XAUUSD", 2005.0, 2005.2, now_ms());
    e.refresh_snapshot().await.unwrap();
    let tick = Tick {
        symbol: "XAUUSD".into(),
        time_ms: now_ms(),
        bid: 2005.0,
        ask: 2005.2,
    };
    e.run_rules(&tick).await;
    assert_eq!(sim.snapshot().await.unwrap().positions[0].sl, 1990.0);
}

#[test]
fn native_position_ownership_is_not_a_prefix_match() {
    let st = strategy();
    let positions = vec![
        Position {
            ticket: 1,
            comment: "st:det1#abcdefgh".into(),
            ..Default::default()
        },
        Position {
            ticket: 2,
            comment: "st:det123#abcdefgh".into(),
            ..Default::default()
        },
    ];
    let own = rules::strategy::own_positions(&st, &positions);
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].ticket, 1);
    assert!(
        crate::deterministic::validate_strategy(&Strategy {
            id: "x".repeat(20),
            ..st
        })
        .is_err()
    );
}

#[tokio::test]
async fn strategy_ownership_survives_a_blank_comment_after_partial_close() {
    let (sim, e) = ready(100.0).await;
    e.settings.write().unwrap().default_rules.breakeven.enabled = true;
    e.settings.write().unwrap().default_rules.breakeven.trigger =
        crate::settings::Trigger::Pips(1.0);
    assert!(
        e.mutate_inner(request(0.01, 1990.0), true, false)
            .await
            .unwrap()
            .ok
    );
    sim.push_tick("XAUUSD", 2005.0, 2005.2, now_ms());
    e.refresh_snapshot().await.unwrap();
    // A broker partial close clears the comment but preserves its ticket.
    e.snapshot.write().unwrap().as_mut().unwrap().positions[0]
        .comment
        .clear();
    let stats = e.strategy_stats(1).await;
    assert_eq!(stats[0].open, 1);
    let tick = Tick {
        symbol: "XAUUSD".into(),
        time_ms: now_ms(),
        bid: 2005.0,
        ask: 2005.2,
    };
    e.run_rules(&tick).await;
    assert_eq!(sim.snapshot().await.unwrap().positions[0].sl, 1990.0);
    assert!(
        e.snapshot().unwrap().positions[0].comment.is_empty(),
        "broker snapshots retain the broker's actual comment"
    );
}

#[test]
fn strategy_ticket_identity_survives_restart_and_never_crosses_accounts() {
    let path = std::env::temp_dir().join(format!("gd-strategy-{}.db", uuid::Uuid::new_v4()));
    let p = Position {
        ticket: 71,
        comment: "st:det1#abcdefgh".into(),
        ..Default::default()
    };
    {
        let ledger = Ledger::open(&path).unwrap();
        ledger
            .strategy_positions(100, "Demo-A", &[p.clone()])
            .unwrap();
        ledger.prune(i64::MAX).unwrap();
    }
    let ledger = Ledger::open(&path).unwrap();
    let blank = Position {
        comment: String::new(),
        ..p
    };
    assert_eq!(
        ledger
            .strategy_positions(100, "Demo-A", &[blank.clone()])
            .unwrap()[0]
            .comment,
        "st:det1"
    );
    assert!(
        ledger
            .strategy_positions(101, "Demo-A", &[blank.clone()])
            .unwrap()[0]
            .comment
            .is_empty()
    );
    assert!(
        ledger.strategy_positions(100, "Demo-B", &[blank]).unwrap()[0]
            .comment
            .is_empty()
    );
    drop(ledger);
    std::fs::remove_file(path).unwrap();
}
