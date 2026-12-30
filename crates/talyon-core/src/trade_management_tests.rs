use super::*;
use crate::rules::trailing::{TradeTrailing, TrailStart};
use crate::transport::sim::SimTransport;

fn engine_on(sim: &SimTransport, ledger: Arc<Ledger>, settings: Settings) -> Arc<Engine> {
    let _ = ledger.activate_account(1, "Sim");
    Engine::new(
        "trade-management",
        settings,
        ledger,
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    )
}

async fn ready(sim: &SimTransport, ledger: Arc<Ledger>, settings: Settings) -> Arc<Engine> {
    let e = engine_on(sim, ledger, settings);
    e.refresh_snapshot().await.unwrap();
    e.arm(&ArmAck {
        warning_read: true,
        real_account: false,
    })
    .unwrap();
    e
}

fn sim_settings() -> Settings {
    let mut s = Settings::default();
    s.transport = crate::settings::TransportConfig::Sim;
    s
}

async fn buy(e: &Engine, id: &str, symbol: &str, sl: f64, tp: f64, comment: &str) -> i64 {
    let r = e
        .mutate_inner(
            MutateRequest {
                client_mutation_id: id.into(),
                risk_cash: None,
                command: BrokerCommand::Market {
                    symbol: symbol.into(),
                    side: Side::Buy,
                    volume: 0.01,
                    sl,
                    tp,
                    comment: comment.into(),
                },
            },
            true,
            false,
        )
        .await
        .unwrap();
    assert!(r.ok, "{r:?}");
    e.refresh_snapshot().await.unwrap();
    e.snapshot()
        .unwrap()
        .positions
        .iter()
        .map(|p| p.ticket)
        .max()
        .unwrap()
}

fn sl_of(sim: &SimTransport, ticket: i64) -> f64 {
    sim.snapshot_sync()
        .positions
        .iter()
        .find(|p| p.ticket == ticket)
        .map(|p| p.sl)
        .unwrap()
}

fn tick(symbol: &str, bid: f64, ask: f64, time_ms: i64) -> Tick {
    Tick {
        symbol: symbol.into(),
        time_ms,
        bid,
        ask,
    }
}

#[tokio::test]
async fn a_trades_own_trailing_moves_only_that_trade_and_survives_a_restart() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let e = ready(&sim, ledger.clone(), sim_settings()).await;
    let mine = buy(&e, "a", "XAUUSD", 1990.0, 2050.0, "").await;
    let other = buy(&e, "b", "XAUUSD", 1990.0, 2050.0, "").await;
    let rule = TradeTrailing {
        enabled: true,
        start: TrailStart::Pips(10.0),
        distance_pips: 5.0,
        step_pips: 1.0,
        ..TradeTrailing::default()
    };
    let status = e.set_trade_trailing(mine, rule.clone()).await.unwrap();
    assert_eq!(
        (status.rule.as_ref(), status.locked_channel.as_deref()),
        (Some(&rule), None)
    );

    // 18 pips up: only the trade with its own trail moves, to 5 pips behind the bid.
    let t = tick("XAUUSD", 2002.0, 2002.2, now_ms());
    sim.push_tick("XAUUSD", t.bid, t.ask, t.time_ms);
    e.refresh_snapshot().await.unwrap();
    e.run_rules(&t).await;
    assert_eq!(sl_of(&sim, mine), 2001.5, "at the broker");
    assert_eq!(
        sl_of(&sim, other),
        1990.0,
        "the general setting is off and applies to the other trade"
    );

    // A restarted engine on the same ledger has it back.
    let again = ready(&sim, ledger.clone(), sim_settings()).await;
    assert_eq!(again.trade_trailing_status(mine).rule, Some(rule.clone()));
    assert_eq!(again.trade_trailing_status(other).rule, None);

    // Closed, it is forgotten -- in memory and in storage.
    assert!(
        again
            .mutate(MutateRequest {
                client_mutation_id: "close".into(),
                risk_cash: None,
                command: BrokerCommand::ClosePosition {
                    ticket: mine,
                    volume: None
                }
            })
            .await
            .unwrap()
            .ok
    );
    again.refresh_snapshot().await.unwrap();
    assert_eq!(again.trade_trailing_status(mine).rule, None);
    let third = ready(&sim, ledger, sim_settings()).await;
    assert_eq!(third.trade_trailing_status(mine).rule, None);

    // An R start measures from the trade's own initial risk (10.2 here).
    let r = TradeTrailing {
        start: TrailStart::R(1.0),
        ..rule.clone()
    };
    let t = tick("XAUUSD", 2009.0, 2009.2, now_ms());
    let p = third
        .snapshot()
        .unwrap()
        .positions
        .into_iter()
        .find(|p| p.ticket == other)
        .unwrap();
    let spec = SymbolSpec::xauusd();
    assert_eq!(
        crate::rules::trailing::trade_trailing_stop(&spec, &p, &t, &r, 10.2),
        None,
        "not yet 1R"
    );
    let t = tick("XAUUSD", 2010.5, 2010.7, now_ms());
    assert_eq!(
        crate::rules::trailing::trade_trailing_stop(&spec, &p, &t, &r, 10.2),
        Some(2010.0)
    );
    // Back to the general setting on request.
    third.set_trade_trailing(other, r).await.unwrap();
    assert_eq!(third.clear_trade_trailing(other).await.unwrap().rule, None);
    assert!(
        matches!(third.set_trade_trailing(424242, TradeTrailing::default()).await, Err(EngineError::Invalid(m)) if m == "no_such_position")
    );
}

#[tokio::test]
async fn a_channel_whose_brand_forbids_trailing_is_never_trailed() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let mut settings = sim_settings();
    // The house trail is on for everything...
    settings.default_rules.trailing = crate::settings::TrailingRule {
        enabled: true,
        activate_after: crate::settings::Trigger::Pips(10.0),
        distance_pips: 5.0,
        step_pips: 1.0,
    };
    let mut locked = crate::signals::ChannelConfig::new(-555, "Pro Signals");
    locked.trailing_allowed = false;
    settings.signal_channels.push(locked);
    let e = ready(&sim, Arc::new(Ledger::open_memory().unwrap()), settings).await;
    let from_channel = buy(&e, "a", "XAUUSD", 1990.0, 2050.0, "").await;
    let by_hand = buy(&e, "b", "XAUUSD", 1990.0, 2050.0, "").await;
    let basket: crate::signals::store::Basket = serde_json::from_value(serde_json::json!({
        "id": "bkt--555-1", "channel_id": -555, "channel": "Pro Signals", "message_id": 1, "symbol": "XAUUSD",
        "side": Side::Buy, "opened_ms": now_ms(), "tickets": [from_channel], "stop": 1990.0 })).unwrap();
    e.signals.lock().unwrap().baskets.push(basket);

    // ...but the locked channel's trade refuses a per-trade trail and says why.
    assert_eq!(
        e.trade_trailing_status(from_channel)
            .locked_channel
            .as_deref(),
        Some("Pro Signals")
    );
    assert!(
        matches!(e.set_trade_trailing(from_channel, TradeTrailing::default()).await,
        Err(EngineError::Invalid(m)) if m.starts_with("trailing_not_allowed"))
    );
    assert_eq!(e.trade_trailing_status(by_hand).locked_channel, None);

    let t = tick("XAUUSD", 2002.0, 2002.2, now_ms());
    sim.push_tick("XAUUSD", t.bid, t.ask, t.time_ms);
    e.refresh_snapshot().await.unwrap();
    e.run_rules(&t).await;
    assert_eq!(
        sl_of(&sim, from_channel),
        1990.0,
        "the house trail leaves the locked channel's trade alone"
    );
    assert_eq!(sl_of(&sim, by_hand), 2001.5, "and trails the rest");
}

#[test]
fn a_locked_channel_keeps_breakeven_but_never_trails_its_basket() {
    use crate::signals::basket::{Leg, manage};
    let spec = SymbolSpec::xauusd();
    let mut cfg = crate::signals::ChannelConfig::new(-1, "c");
    cfg.breakeven_at_pips = 20.0;
    cfg.trail_pips = 30.0;
    let legs = vec![Leg {
        ticket: 1,
        entry: 2000.0,
        stop: 1990.0,
        volume: 0.01,
    }];
    // 100 pips up: the trail (30 pips behind) beats breakeven.
    let trailed = manage(&legs, 2010.0, Side::Buy, &spec, &cfg);
    assert!(
        (trailed.stops[0].1 - 2007.0).abs() < 1e-9,
        "{:?}",
        trailed.stops
    );
    cfg.trailing_allowed = false;
    let held = manage(&legs, 2010.0, Side::Buy, &spec, &cfg);
    assert!(
        held.stops[0].1 <= 2000.5,
        "breakeven only: {:?}",
        held.stops
    );
}

#[tokio::test]
async fn the_btc_breakout_closes_when_an_hourly_close_turns_against_it() {
    let sim = SimTransport::new(100_000.0);
    let now = now_ms();
    sim.push_tick("BTCUSD", 60_000.0, 60_002.0, now);
    let mut settings = sim_settings();
    settings.symbols = vec!["BTCUSD".into()];
    let mut st =
        crate::rules::h1_breakout::preset(crate::rules::h1_breakout::BTC_ID, "BTCUSD").unwrap();
    st.enabled = true;
    assert!(
        st.h1_against_exit(),
        "on by default for BTC, as the live desk"
    );
    settings.strategies.push(st);
    let e = ready(&sim, Arc::new(Ledger::open_memory().unwrap()), settings).await;
    let ticket = buy(
        &e,
        "st:h1_breakout:BTCUSD:H1:1",
        "BTCUSD",
        59_902.0,
        60_302.0,
        "st:h1_breakout",
    )
    .await;
    let opened = e
        .snapshot()
        .unwrap()
        .positions
        .iter()
        .find(|p| p.ticket == ticket)
        .unwrap()
        .time_open;
    let entry = 60_002.0; // risk 100
    let hour = opened / 3600 * 3600;
    let bar = |time: i64, close: f64| Bar {
        time,
        open: close,
        high: close + 1.0,
        low: close - 1.0,
        close,
        volume: 1.0,
    };

    // +0.3R, the hour after the fill closed above the entry: it stays.
    e.bars
        .upsert("BTCUSD", Timeframe::H1, &[bar(hour, entry + 20.0)])
        .unwrap();
    e.run_rules(&tick(
        "BTCUSD",
        entry + 30.0,
        entry + 32.0,
        (hour + 3_660) * 1000,
    ))
    .await;
    assert!(
        sim.snapshot_sync()
            .positions
            .iter()
            .any(|p| p.ticket == ticket)
    );
    // The next hour closes back below the entry: out, though still +0.1R.
    e.bars
        .upsert("BTCUSD", Timeframe::H1, &[bar(hour + 3_600, entry - 5.0)])
        .unwrap();
    e.run_rules(&tick(
        "BTCUSD",
        entry + 10.0,
        entry + 12.0,
        (hour + 7_260) * 1000,
    ))
    .await;
    assert!(
        !sim.snapshot_sync()
            .positions
            .iter()
            .any(|p| p.ticket == ticket),
        "closed by the hourly exit"
    );

    // Switched off by the owner, the same prices leave it alone.
    let sim = SimTransport::new(100_000.0);
    sim.push_tick("BTCUSD", 60_000.0, 60_002.0, now);
    let mut settings = e.settings();
    settings.strategies[0].exit_h1_against = Some(false);
    let e = ready(&sim, Arc::new(Ledger::open_memory().unwrap()), settings).await;
    let ticket = buy(
        &e,
        "st:h1_breakout:BTCUSD:H1:2",
        "BTCUSD",
        59_902.0,
        60_302.0,
        "st:h1_breakout",
    )
    .await;
    e.bars
        .upsert(
            "BTCUSD",
            Timeframe::H1,
            &[bar(hour, entry + 20.0), bar(hour + 3_600, entry - 5.0)],
        )
        .unwrap();
    e.run_rules(&tick(
        "BTCUSD",
        entry + 30.0,
        entry + 32.0,
        (hour + 7_260) * 1000,
    ))
    .await;
    assert!(
        sim.snapshot_sync()
            .positions
            .iter()
            .any(|p| p.ticket == ticket)
    );
}

/// A strategy's profit-locked adds, live: the add goes in carrying the stop
/// at which the whole basket still breaks even (no breakeven move first),
/// and the root's stop moves there too.
#[tokio::test]
async fn a_strategys_profit_locked_add_locks_the_basket_at_the_broker() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let mut settings = sim_settings();
    settings.strategies.push(crate::rules::strategy::Strategy {
        id: "lock".into(),
        symbols: vec!["XAUUSD".into()],
        exits: Some(crate::rules::exits::StrategyExits {
            lock_r: 0.0,
            pyramid: Some(crate::rules::layering::WithTrade {
                lock_r: Some(0.0),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    });
    let e = ready(&sim, ledger, settings).await;
    let root = buy(&e, "root", "XAUUSD", 1990.2, 2050.0, "st:lock").await;
    // 1R (10.0) beyond the 2000.2 fill: one add.
    let t = tick("XAUUSD", 2010.4, 2010.6, now_ms());
    sim.push_tick("XAUUSD", t.bid, t.ask, t.time_ms);
    e.refresh_snapshot().await.unwrap();
    e.run_rules(&t).await;
    e.refresh_snapshot().await.unwrap();
    let snap = sim.snapshot_sync();
    assert_eq!(snap.positions.len(), 2, "{:?}", snap.positions);
    let legs: Vec<crate::rules::layering::Leg> = snap
        .positions
        .iter()
        .map(|p| crate::rules::layering::Leg {
            entry: p.price_open,
            volume: p.volume,
        })
        .collect();
    let stop = sl_of(&sim, root);
    assert!(
        snap.positions.iter().all(|p| p.sl == stop),
        "every leg on one stop: {:?}",
        snap.positions
    );
    assert!(
        crate::rules::layering::basket_net(Side::Buy, &legs, stop - 0.2) >= -1e-9,
        "breakeven a spread worse: {:?}",
        snap.positions
    );
}

#[test]
fn resolve_models_dir_finds_bundled_verified_models() {
    let dir = crate::market_models::resolve_models_dir();
    assert!(
        dir.join("manifest.json").is_file(),
        "expected manifest.json in resolved models dir: {}",
        dir.display()
    );
    assert!(dir.join("nexus_router.json").is_file());
    assert!(dir.join("trade_lm.json").is_file());
    assert!(dir.join("markets").join("BTCUSD.json").is_file());
}

#[test]
fn ai_management_defaults_off_and_validates() {
    let s = Settings::default();
    assert!(!s.ai_management.enabled);
    assert!(!s.ai_management.allow_broker_mutations);
    assert!(!s.ai_management.enforce_portfolio_heat_cap);
    assert!(s.validate().is_ok());

    let mut bad = Settings::default();
    bad.ai_management.min_timeframe = "M7".into();
    assert!(bad.validate().is_err());

    let mut bad_heat = Settings::default();
    bad_heat.ai_management.max_portfolio_heat_pct = 150.0;
    assert!(bad_heat.validate().is_err());
}

#[tokio::test]
async fn portfolio_heat_guard_blocks_stacked_correlated_entry_when_opted_in() {
    let sim = SimTransport::new(1_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let mut settings = sim_settings();
    settings.ai_management.enforce_portfolio_heat_cap = true;
    settings.ai_management.max_portfolio_heat_pct = 2.0;
    let e = ready(&sim, ledger, settings).await;

    // First trade: 0.01 lot on XAUUSD with $15 stop (~1.5% of $1,000 equity) -> allowed!
    let _first = buy(&e, "heat-1", "XAUUSD", 1985.2, 2040.0, "").await;

    // Second same-symbol trade adds another 1.5% (100% correlated -> 3.0% > 2.0% heat cap) -> blocked!
    let blocked = e
        .mutate_inner(
            MutateRequest {
                client_mutation_id: "heat-2".into(),
                risk_cash: None,
                command: BrokerCommand::Market {
                    symbol: "XAUUSD".into(),
                    side: Side::Buy,
                    volume: 0.01,
                    sl: 1985.2,
                    tp: 2040.0,
                    comment: "".into(),
                },
            },
            true,
            false,
        )
        .await;
    match blocked {
        Err(EngineError::Invalid(msg)) => {
            assert!(
                msg.contains("portfolio heat guard"),
                "unexpected error: {msg}"
            );
        }
        other => panic!("expected portfolio heat guard rejection, got {other:?}"),
    }
}

#[tokio::test]
async fn ai_dynamic_exit_is_gated_by_setting_and_drift_breaker() {
    let sim = SimTransport::new(10_000.0);
    let now_s = now_ms() / 1000;
    sim.push_tick("BTCUSD", 91_000.0, 91_010.0, now_ms());
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let mut settings = sim_settings();
    settings.symbols.push("BTCUSD".into());
    // Default off: run_ai_dynamic_exit must not touch anything.
    let e = ready(&sim, ledger.clone(), settings.clone()).await;
    let ticket = buy(&e, "ai-exit-off", "BTCUSD", 90_000.0, 94_000.0, "").await;
    let bar = Bar {
        time: now_s,
        open: 90_900.0,
        high: 91_100.0,
        low: 90_800.0,
        close: 91_000.0,
        volume: 500.0,
    };
    e.run_ai_dynamic_exit("BTCUSD", Timeframe::H1, &bar).await;
    assert!(
        !e.rule_state
            .lock()
            .unwrap()
            .ai_exit_fired
            .contains_key(&ticket),
        "disabled ai_management must not evaluate open trades"
    );

    // Wrong timeframe (M15 for an H1 model) is still blocked by candle matching.
    settings.ai_management.enabled = true;
    settings.ai_management.allow_broker_mutations = true;
    e.update_settings(settings.clone()).unwrap();
    e.run_ai_dynamic_exit("BTCUSD", Timeframe::M15, &bar).await;
    assert!(
        !e.rule_state
            .lock()
            .unwrap()
            .ai_exit_fired
            .contains_key(&ticket),
        "M15 must not fire H1 model"
    );

    // Enable AI management, but trip LiveDriftGuard to DemotedWait -> still gated!
    settings.ai_management.enabled = true;
    e.update_settings(settings).unwrap();
    for _ in 0..40 {
        e.record_drift_outcome("BTCUSD", -1.0);
    }
    assert_eq!(
        e.drift_report_for("BTCUSD").status,
        crate::portfolio_risk::DriftStatus::DemotedWait
    );
    e.run_ai_dynamic_exit("BTCUSD", Timeframe::H1, &bar).await;
    assert!(
        !e.rule_state
            .lock()
            .unwrap()
            .ai_exit_fired
            .contains_key(&ticket),
        "DemotedWait drift guard must block AI dynamic exit evaluation"
    );
}

#[test]
fn the_ai_exit_needs_valid_evidence_and_the_models_own_candle() {
    let dir = crate::market_models::resolve_models_dir();
    let raw = std::fs::read_to_string(dir.join("markets/BTCUSD.json")).unwrap();
    let mut m: crate::market_models::PerMarketModel = serde_json::from_str(&raw).unwrap();
    assert!(super::ai_exit_allowed(&m, Timeframe::H1));
    m.evidence = Some(crate::evidence::Evidence::default());
    assert!(!super::ai_exit_allowed(&m, Timeframe::H1));
    m.evidence = Some(crate::evidence::passing());
    assert!(super::ai_exit_allowed(&m, Timeframe::H1));
    for tf in [Timeframe::M15, Timeframe::H4, Timeframe::D1] {
        assert!(!super::ai_exit_allowed(&m, tf), "{tf:?}");
    }
}
