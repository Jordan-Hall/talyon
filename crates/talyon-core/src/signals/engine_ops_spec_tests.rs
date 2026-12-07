use super::*;
use crate::model::{Bar, SymbolSpec};
use crate::signals::parse::Draft;
use crate::signals::{ChannelConfig, plan};

fn spec() -> SymbolSpec {
    SymbolSpec::xauusd()
}
fn draft() -> Draft {
    Draft {
        symbol: "XAUUSD".into(),
        side: Some(Side::Buy),
        entries: vec![3013.0],
        stop: Some(3003.0),
        size_multiple: 1.0,
        ..Default::default()
    }
}
#[test]
fn a_wider_stop_buys_a_smaller_position_not_a_bigger_loss() {
    let cfg = ChannelConfig::new(-1, "t");
    let tight = plan(&draft(), &cfg, &spec(), 50_000.0, 3013.0, false).unwrap();
    let mut wide = draft();
    wide.stop = Some(2973.0);
    let wide = plan(&wide, &cfg, &spec(), 50_000.0, 3013.0, false).unwrap();
    let lots = |p: &Plan| p.legs.iter().map(|l| l.volume).sum::<f64>();
    assert!(lots(&wide) < lots(&tight));
    assert!((wide.risk_cash - tight.risk_cash).abs() < tight.risk_cash * 0.25);
}
#[test]
fn an_edit_cannot_outrun_the_channels_own_limit() {
    let mut cfg = ChannelConfig::new(-1, "t");
    cfg.max_stop_pips = 100.0;
    let mut silly = draft();
    silly.stop = Some(1713.0);
    assert!(plan(&silly, &cfg, &spec(), 50_000.0, 3013.0, false).is_err());
}
#[test]
fn names_the_channel_and_fits_the_terminal() {
    for (channel, want) in [
        ("Alpha Desks & Rooms 2:0", "Alpha Desks Rooms 41"),
        ("ALPHA FORUM", "ALPHA FORUM 41"),
        ("Zone Trader", "Zone Trader 41"),
        ("A&Z East Sessions 2:0", "AZ East Sessions 41"),
    ] {
        let got = order_comment(channel, 41);
        assert_eq!(got, want);
        assert!(got.len() <= 24);
    }
}
#[test]
fn a_long_name_loses_the_name_not_the_number() {
    let got = order_comment("Alpha Desks & Rooms Premium 2:0", 1234567);
    assert!(got.ends_with(" 1234567"));
    assert!(got.len() <= 24);
}
fn bar(high: f64, low: f64) -> Bar {
    Bar {
        time: 0,
        open: (high + low) / 2.0,
        high,
        low,
        close: high,
        volume: 1.0,
    }
}
#[test]
fn a_report_about_someone_elses_trade_leaves_our_legs_alone() {
    let quiet = [bar(3014.0, 3012.0)];
    assert!(!been_there(
        1.0,
        Some(3033.0),
        2993.0,
        &quiet,
        Some(3013.0),
        None
    ));
    assert!(!been_there(
        -1.0,
        Some(2993.0),
        3033.0,
        &quiet,
        Some(3013.0),
        None
    ));
}
#[test]
fn a_move_that_really_happened_pulls_the_legs() {
    let ran_up = [bar(3014.0, 3012.0), bar(3038.0, 3013.0)];
    assert!(been_there(
        1.0,
        Some(3033.0),
        2993.0,
        &ran_up,
        Some(3035.0),
        None
    ));
    assert!(been_there(
        -1.0,
        Some(2993.0),
        3033.0,
        &ran_up,
        Some(3035.0),
        None
    ));
}
#[test]
fn a_sell_reaching_its_target_is_price_falling() {
    let fell = [bar(3013.0, 2988.0)];
    assert!(been_there(
        -1.0,
        Some(2993.0),
        3033.0,
        &fell,
        Some(2989.0),
        None
    ));
    assert!(!been_there(
        1.0,
        Some(3033.0),
        2983.0,
        &fell,
        Some(2989.0),
        None
    ));
}
#[test]
fn knowing_nothing_is_not_evidence() {
    assert!(!been_there(1.0, Some(3033.0), 2993.0, &[], None, None));
}
#[test]
fn half_a_minimum_lot_is_retained_not_fully_closed() {
    assert!(
        partial_allocations(&[(1, 0.01)], 0.5, &spec())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        partial_allocations(&[(1, 0.02)], 0.5, &spec()).unwrap(),
        vec![(1, 0.01)]
    );
}
#[test]
fn partial_is_allocated_across_the_basket_not_per_minimum_leg() {
    assert_eq!(
        partial_allocations(&[(1, 0.01), (2, 0.01)], 0.5, &spec()).unwrap(),
        vec![(1, 0.01)]
    );
    assert_eq!(
        partial_allocations(&[(1, 0.01), (2, 0.01), (3, 0.01)], 0.5, &spec()).unwrap(),
        vec![(1, 0.01)]
    );
    assert_eq!(
        partial_allocations(&[(1, 0.01), (2, 0.01)], 1.0, &spec()).unwrap(),
        vec![(1, 0.01), (2, 0.01)]
    );
}
#[test]
fn partial_respects_fractional_lot_steps() {
    let spec = SymbolSpec {
        volume_min: 0.001,
        volume_step: 0.001,
        ..SymbolSpec::btcusd()
    };
    let allocations = partial_allocations(&[(1, 0.007)], 0.5, &spec).unwrap();
    assert!((allocations[0].1 - 0.003).abs() < 1e-10);
}
#[test]
fn malformed_partial_is_rejected() {
    for fraction in [f64::NAN, f64::INFINITY, -1.0, 0.0, 1.1] {
        assert!(partial_allocations(&[(1, 0.1)], fraction, &spec()).is_err());
    }
    assert!(partial_allocations(&[(1, f64::INFINITY)], 0.5, &spec()).is_err());
}

async fn basket_engine(
    pending: bool,
) -> (
    crate::transport::sim::SimTransport,
    std::sync::Arc<Engine>,
    i64,
) {
    use crate::candles::BarStore;
    use crate::engine::{ArmAck, now_ms};
    use crate::ledger::Ledger;
    use crate::settings::{Settings, TransportConfig};
    use crate::transport::{Transport, sim::SimTransport};
    use std::sync::Arc;
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    settings
        .signal_channels
        .push(ChannelConfig::new(-1, "provider"));
    let engine = Engine::new(
        "signal-test",
        settings,
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    engine.refresh_snapshot().await.unwrap();
    engine
        .arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
    let command = if pending {
        BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyLimit,
            volume: 0.02,
            price: 1995.0,
            sl: 1990.0,
            tp: 2010.0,
            stop_limit: 0.0,
            expiry: 0,
            comment: "provider".into(),
        }
    } else {
        BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.02,
            sl: 1990.0,
            tp: 2010.0,
            comment: "provider".into(),
        }
    };
    let r = engine
        .mutate_signal(MutateRequest {
            client_mutation_id: "setup".into(),
            command,
            risk_cash: None,
        })
        .await
        .unwrap();
    assert!(r.ok);
    let ticket = r.position.or(r.order).unwrap();
    engine.signals.lock().unwrap().baskets.push(Basket {
        id: "test-basket".into(),
        channel_id: -1,
        channel: "provider".into(),
        message_id: 1,
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        opened_ms: now_ms() - 1000,
        tickets: vec![ticket],
        stop: 1990.0,
        targets: vec![2010.0],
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
    });
    engine.refresh_snapshot().await.unwrap();
    assert!(sim.snapshot().await.is_ok());
    (sim, engine, ticket)
}
#[tokio::test]
async fn provider_half_close_leaves_half_open_at_the_broker() {
    use crate::transport::Transport;
    let (sim, engine, ticket) = basket_engine(false).await;
    engine
        .manage_basket_with_key(
            "test-basket",
            &[Action::PartialClose { fraction: 0.5 }],
            "message-2",
        )
        .await
        .unwrap();
    let snap = sim.snapshot().await.unwrap();
    assert!((snap.position(ticket).unwrap().volume - 0.01).abs() < 1e-9);
    assert_eq!(engine.signals.lock().unwrap().baskets[0].closed_ms, 0);
}
#[tokio::test]
async fn set_targets_amends_the_broker_and_preserves_the_stop() {
    use crate::transport::Transport;
    let (sim, engine, ticket) = basket_engine(false).await;
    engine
        .manage_basket("test-basket", &[Action::SetTargets(vec![2020.0])])
        .await
        .unwrap();
    let snap = sim.snapshot().await.unwrap();
    let p = snap.position(ticket).unwrap();
    assert_eq!(p.tp, 2020.0);
    assert_eq!(p.sl, 1990.0);
}
#[tokio::test]
async fn a_pending_entry_is_pulled_once_tp1_prints_without_it() {
    use crate::transport::Transport;
    // The buy limit waited below while price ran through
    // TP1, TP2 and TP3; left resting it would have opened a finished call.
    let (sim, engine, ticket) = basket_engine(true).await;
    sim.push_tick("XAUUSD", 2011.0, 2011.2, crate::engine::now_ms());
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    assert!(
        sim.snapshot().await.unwrap().order(ticket).is_none(),
        "the stale limit is still resting"
    );
}
#[tokio::test]
async fn pending_only_baskets_are_not_retired() {
    let (_, engine, _) = basket_engine(true).await;
    engine.manage_signal_baskets().await;
    assert_eq!(engine.signals.lock().unwrap().baskets[0].closed_ms, 0);
}

/// A basket whose placement put nothing at the broker used to stay open for
/// good, holding one of the channel's slots: a channel at its two-basket limit
/// with one real basket and one of these had every signal after it refused as
/// TooManyOpen. A basket that placed nothing is
/// retired once it is old enough that its tickets cannot still be on the way.
#[tokio::test]
async fn a_basket_that_placed_nothing_is_retired_and_frees_its_slot() {
    let (_, engine, _) = basket_engine(false).await;
    engine.signals.lock().unwrap().baskets.push(Basket {
        id: "unplaced".into(),
        channel_id: -1,
        channel: "provider".into(),
        message_id: 2,
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        opened_ms: crate::engine::now_ms() - 10 * 60_000,
        tickets: vec![],
        stop: 1990.0,
        targets: vec![2010.0],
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
    });
    engine.manage_signal_baskets().await;
    let store = engine.signals.lock().unwrap();
    let unplaced = store.baskets.iter().find(|b| b.id == "unplaced").unwrap();
    assert_ne!(
        unplaced.closed_ms, 0,
        "a basket with nothing at the broker was left holding a slot"
    );
    let real = store
        .baskets
        .iter()
        .find(|b| b.id == "test-basket")
        .unwrap();
    assert_eq!(
        real.closed_ms, 0,
        "the basket with a live position must stay open"
    );
}

/// But one created a moment ago may simply not have its tickets recorded yet.
#[tokio::test]
async fn a_brand_new_empty_basket_is_given_time_to_record_its_tickets() {
    let (_, engine, _) = basket_engine(false).await;
    engine.signals.lock().unwrap().baskets.push(Basket {
        id: "just-made".into(),
        channel_id: -1,
        channel: "provider".into(),
        message_id: 3,
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        opened_ms: crate::engine::now_ms() - 2_000,
        tickets: vec![],
        stop: 1990.0,
        targets: vec![2010.0],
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
    });
    engine.manage_signal_baskets().await;
    let store = engine.signals.lock().unwrap();
    assert_eq!(
        store
            .baskets
            .iter()
            .find(|b| b.id == "just-made")
            .unwrap()
            .closed_ms,
        0
    );
}

/// An entry whose reply was lost has no ticket on its basket, and the basket
/// was retired as having placed nothing. Its order is at the broker with the
/// basket's tag in the comment; the heartbeat must find it and manage it.
#[tokio::test]
async fn a_lost_reply_is_found_at_the_broker_by_its_comment_tag() {
    let (_, engine, _) = basket_engine(false).await;
    let command = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.01,
        sl: 1990.0,
        tp: 0.0,
        comment: "provider 9".into(),
    };
    let r = engine
        .mutate_signal(MutateRequest {
            client_mutation_id: "orphan-leg0".into(),
            command,
            risk_cash: None,
        })
        .await
        .unwrap();
    let ticket = r.position.or(r.order).unwrap();
    engine.signals.lock().unwrap().baskets.push(Basket {
        id: "orphan".into(),
        channel_id: -1,
        channel: "provider".into(),
        message_id: 9,
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        opened_ms: crate::engine::now_ms() - 10 * 60_000,
        tickets: vec![],
        stop: 1990.0,
        targets: vec![2010.0],
        risk_free: false,
        closed_ms: crate::engine::now_ms() - 5 * 60_000,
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
    });
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    let store = engine.signals.lock().unwrap();
    let orphan = store.baskets.iter().find(|b| b.id == "orphan").unwrap();
    assert_eq!(orphan.tickets, vec![ticket], "the position was not adopted");
    assert_eq!(orphan.closed_ms, 0, "an adopted basket is open again");
}
/// TP1 prints and the ladder locks the stop at the first entry plus 20 pips;
/// in the same pass the basket's breakeven comes due at a lower level. The
/// breakeven must not undo the lock, as the replay already never let it.
#[tokio::test]
async fn the_breakeven_does_not_undo_the_ladder_lock_in_the_same_pass() {
    use crate::transport::Transport;
    let (sim, engine, ticket) = basket_engine(false).await;
    engine.signals.lock().unwrap().baskets[0].targets = vec![2003.0, 2010.0];
    sim.push_tick("XAUUSD", 2003.0, 2003.2, crate::engine::now_ms());
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    let sl = sim.snapshot().await.unwrap().position(ticket).unwrap().sl;
    assert!(sl >= 2002.2 - 1e-9, "the stop went back to {sl}");
}

/// A buy zone with TP1 just above it, gold already past TP1: it waits for a
/// pull-back into the zone. Price already past TP1 when it was posted is not
/// the move happening without it; only the stop ends it then.
#[test]
fn a_call_posted_past_its_first_target_waits_for_the_pull_back() {
    let posted_above = [bar(2999.0, 2997.5), bar(3000.0, 2998.0)];
    assert!(!been_there(
        1.0,
        Some(2997.0),
        2987.0,
        &posted_above,
        Some(2999.0),
        None
    ));
    let then_stopped = [bar(2999.0, 2997.5), bar(2998.0, 2986.0)];
    assert!(been_there(
        1.0,
        Some(2997.0),
        2987.0,
        &then_stopped,
        Some(2986.5),
        None
    ));
}
/// A sell with its TP1 just below, posted with gold between the two. A
/// dip to 2994.7 is not the move going without it: it filled and won.
#[test]
fn a_call_posted_almost_on_its_target_is_not_missed_by_a_dip() {
    let dipped = [bar(2996.6, 2996.2), bar(2996.4, 2994.7)];
    assert!(!been_there(
        -1.0,
        Some(2995.0),
        3010.0,
        &dipped,
        Some(2995.5),
        Some(2998.0)
    ));
    let from_the_entry = [bar(2998.2, 2997.8), bar(2997.8, 2994.5)];
    assert!(been_there(
        -1.0,
        Some(2995.0),
        3010.0,
        &from_the_entry,
        Some(2994.6),
        Some(2998.0)
    ));
}

#[tokio::test]
async fn a_channel_part_close_also_pulls_the_unfilled_layers() {
    use crate::transport::Transport;
    let (sim, engine, ticket) = basket_engine(false).await;
    // A deeper layer still resting for the same basket.
    let r = engine
        .mutate_signal(MutateRequest {
            client_mutation_id: "layer".into(),
            command: BrokerCommand::Pending {
                symbol: "XAUUSD".into(),
                kind: OrderKind::BuyLimit,
                volume: 0.02,
                price: 1995.0,
                sl: 1990.0,
                tp: 2010.0,
                stop_limit: 0.0,
                expiry: 0,
                comment: "provider".into(),
            },
            risk_cash: None,
        })
        .await
        .unwrap();
    let order = r.order.unwrap();
    engine.signals.lock().unwrap().baskets[0]
        .tickets
        .push(order);
    engine.refresh_snapshot().await.unwrap();
    engine
        .manage_basket_with_key(
            "test-basket",
            &[Action::PartialClose { fraction: 0.5 }],
            "message-3",
        )
        .await
        .unwrap();
    let snap = sim.snapshot().await.unwrap();
    assert!(
        snap.orders.iter().all(|o| o.ticket != order),
        "the unfilled layer is cancelled"
    );
    assert!(
        (snap.position(ticket).unwrap().volume - 0.01).abs() < 1e-9,
        "and half the open leg is banked"
    );
}

#[tokio::test]
async fn a_target_once_reached_stays_reached_until_the_targets_change() {
    let (_sim, engine, _ticket) = basket_engine(false).await;
    let b = engine.signals.lock().unwrap().baskets[0].clone();
    assert_eq!(engine.targets_hit(&b, 0), 0);
    assert_eq!(engine.targets_hit(&b, 1), 1);
    // Price pulled back under TP1: still reached.
    assert_eq!(engine.targets_hit(&b, 0), 1);
    let mut moved = b.clone();
    moved.targets = vec![2020.0];
    assert_eq!(engine.targets_hit(&moved, 0), 0, "new targets start again");
}

/// A basket of two filled entries with TP1 at 2005: the second entry is
/// added through the sim so it gets the higher ticket.
async fn two_legs_at_tp1(
    hold: bool,
) -> (
    crate::transport::sim::SimTransport,
    std::sync::Arc<Engine>,
    i64,
    i64,
) {
    let (sim, engine, first) = basket_engine(false).await;
    if hold {
        let mut s = engine.settings();
        s.signal_channels
            .iter_mut()
            .find(|c| c.id == -1)
            .unwrap()
            .after_breakeven = crate::signals::AfterBreakeven::Hold;
        engine.update_settings(s).unwrap();
    }
    let r = engine
        .mutate_signal(MutateRequest {
            client_mutation_id: "second".into(),
            command: BrokerCommand::Market {
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.02,
                sl: 1990.0,
                tp: 2010.0,
                comment: "provider".into(),
            },
            risk_cash: None,
        })
        .await
        .unwrap();
    let second = r.position.unwrap();
    assert!(second > first);
    {
        let mut store = engine.signals.lock().unwrap();
        let b = &mut store.baskets[0];
        b.tickets.push(second);
        b.targets = vec![2005.0, 2010.0];
    }
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    sim.push_tick("XAUUSD", 2006.0, 2006.2, crate::engine::now_ms());
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    (sim, engine, first, second)
}

#[tokio::test]
async fn at_tp1_the_added_entry_closes_and_the_first_runs_on_the_lock() {
    use crate::transport::Transport;
    let (sim, engine, first, second) = two_legs_at_tp1(false).await;
    let snap = sim.snapshot().await.unwrap();
    assert!(
        snap.position(second).is_none(),
        "the entry added after the first is closed at TP1"
    );
    let kept = snap.position(first).expect("the first entry runs on");
    assert!(
        kept.sl >= 2000.2 + 2.0 - 1e-6,
        "its stop is locked at the first entry +20 pips, got {}",
        kept.sl
    );
    assert_eq!(
        engine.signals.lock().unwrap().baskets[0].first_entry,
        Some(2000.2)
    );
    // Once per basket: a later pass closes nothing more.
    engine.manage_signal_baskets().await;
    assert!(sim.snapshot().await.unwrap().position(first).is_some());
}

#[tokio::test]
async fn a_channel_holding_its_own_stop_keeps_every_entry_at_tp1() {
    use crate::transport::Transport;
    let (sim, _engine, first, second) = two_legs_at_tp1(true).await;
    let snap = sim.snapshot().await.unwrap();
    assert!(
        snap.position(first).is_some() && snap.position(second).is_some(),
        "hold: the channel's own way stands"
    );
}

#[tokio::test]
async fn the_lock_is_measured_from_the_first_entry_after_its_leg_has_gone() {
    let (_sim, engine, _first) = basket_engine(false).await;
    engine.manage_signal_baskets().await;
    let b = engine.signals.lock().unwrap().baskets[0].clone();
    assert_eq!(b.first_entry, Some(2000.2), "noted while the leg is open");
    // Kept with the basket, so a restart has it too.
    assert!(
        engine
            .ledger
            .kv_get("signals")
            .unwrap()
            .unwrap()
            .contains("\"first_entry\":2000.2")
    );
}

/// "Risk free" cancels the unfilled entry; the stop in the same message must
/// not then be sent to it (30 Nov: "order not found" failed the instruction).
#[tokio::test]
async fn an_order_just_cancelled_is_not_sent_a_stop_or_targets() {
    let (_sim, engine, ticket) = basket_engine(true).await;
    engine
        .ledger
        .kv_set(&format!("test-basket-cancel-{ticket}-done"), "1")
        .unwrap();
    let b = engine.signals.lock().unwrap().baskets[0].clone();
    assert!(!engine.set_basket_stop(&b, 1992.0, true).await.unwrap());
    assert!(!engine.set_basket_targets(&b, &[2020.0]).await.unwrap());
    let o = engine
        .snapshot()
        .unwrap()
        .orders
        .iter()
        .find(|o| o.ticket == ticket)
        .cloned()
        .unwrap();
    assert_eq!((o.sl, o.tp), (1990.0, 2010.0));
}
