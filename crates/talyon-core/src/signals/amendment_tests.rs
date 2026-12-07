use super::*;
use crate::candles::BarStore;
use crate::engine::{ArmAck, now_ms};
use crate::ledger::Ledger;
use crate::settings::{Settings, TransportConfig};
use crate::signals::{ChannelConfig, Mode};
use crate::transport::{Transport, sim::SimTransport};
use std::sync::Arc;

#[tokio::test]
async fn native_layers_inherit_the_parent_and_duplicate_delivery_cannot_add_again() {
    let (sim, engine, _, _) = setup(false).await;
    engine.signals.lock().unwrap().baskets[0].id = "bkt-1-1".into();
    let mut settings = engine.settings();
    let mut c = ChannelConfig::risk_sized(-1, "provider");
    c.mode = Mode::Auto;
    settings.signal_channels.push(c);
    engine.update_settings(settings).unwrap();
    let message = Inbound {
        channel_id: -1,
        channel: "provider".into(),
        message_id: 2,
        reply_to: Some(1),
        text: "Relayer 1995".into(),
        ..Default::default()
    };
    assert!(
        matches!(engine.on_signal(message.clone()).await,Handled::Placed{ref id,..} if id=="bkt-1-1")
    );
    let count = sim.snapshot().await.unwrap().orders.len();
    assert_eq!(count, 1);
    assert!(matches!(
        engine.on_signal(message).await,
        Handled::Placed { .. }
    ));
    assert_eq!(sim.snapshot().await.unwrap().orders.len(), count);
    let child = Inbound {
        channel_id: -1,
        channel: "provider".into(),
        message_id: 3,
        reply_to: Some(2),
        text: "Move SL to 1991".into(),
        ..Default::default()
    };
    assert!(matches!(engine.on_signal(child).await,Handled::Managed{ref id,..} if id=="bkt-1-1"));
    assert_eq!(sim.snapshot().await.unwrap().orders[0].sl, 1991.0);
}

#[tokio::test]
async fn native_notify_layers_wait_for_approval_and_keep_their_basket() {
    let (sim, engine, _, _) = setup(false).await;
    let mut settings = engine.settings();
    let mut c = ChannelConfig::risk_sized(-1, "provider");
    c.mode = Mode::Notify;
    settings.signal_channels.push(c);
    engine.update_settings(settings).unwrap();
    let message = Inbound {
        channel_id: -1,
        channel: "provider".into(),
        message_id: 2,
        reply_to: Some(1),
        text: "Relayer 1995".into(),
        ..Default::default()
    };
    let Handled::Queued { id, .. } = engine.on_signal(message).await else {
        panic!("layer must require approval");
    };
    assert!(sim.snapshot().await.unwrap().orders.is_empty());
    assert_eq!(
        engine.approve_signal(&id, None).await.unwrap().basket,
        "basket"
    );
    assert_eq!(engine.signals.lock().unwrap().baskets.len(), 1);
    assert_eq!(sim.snapshot().await.unwrap().orders.len(), 1);
}

/// A channel set not to add relayer layers: the relayer places nothing and
/// does not open a trade of its own, and one queued before the change cannot
/// be approved into a layer after it.
#[tokio::test]
async fn a_channel_that_takes_no_relayers_adds_no_layer() {
    let (sim, engine, _, _) = setup(false).await;
    let mut settings = engine.settings();
    let mut c = ChannelConfig::risk_sized(-1, "provider");
    c.mode = Mode::Notify;
    settings.signal_channels.push(c.clone());
    engine.update_settings(settings).unwrap();
    let queued = Inbound {
        channel_id: -1,
        channel: "provider".into(),
        message_id: 2,
        reply_to: Some(1),
        text: "Relayer 1995".into(),
        ..Default::default()
    };
    let Handled::Queued { id, .. } = engine.on_signal(queued).await else {
        panic!("layer must require approval");
    };
    c.mode = Mode::Auto;
    c.accept_relayers = false;
    let mut settings = engine.settings();
    settings.signal_channels = vec![c];
    engine.update_settings(settings).unwrap();
    let message = Inbound {
        channel_id: -1,
        channel: "provider".into(),
        message_id: 3,
        reply_to: Some(1),
        text: "Relayer 1994".into(),
        ..Default::default()
    };
    let handled = engine.on_signal(message).await;
    assert!(
        matches!(handled,Handled::Ignored{ref reason} if reason.contains("relayer")),
        "{handled:?}"
    );
    assert!(
        engine.approve_signal(&id, None).await.is_err(),
        "a queued relayer became a layer"
    );
    assert!(sim.snapshot().await.unwrap().orders.is_empty());
    assert_eq!(engine.signals.lock().unwrap().baskets.len(), 1);
}

async fn setup(with_pending: bool) -> (SimTransport, Arc<Engine>, i64, Option<i64>) {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    let engine = Engine::new(
        "amendments",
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
    let fill = engine
        .mutate(MutateRequest {
            client_mutation_id: "filled".into(),
            risk_cash: None,
            command: BrokerCommand::Market {
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.02,
                sl: 1990.0,
                tp: 2020.0,
                comment: "provider".into(),
            },
        })
        .await
        .unwrap();
    assert!(fill.ok);
    let ticket = fill.position.or(fill.order).unwrap();
    let pending = if with_pending {
        let receipt = engine
            .mutate(MutateRequest {
                client_mutation_id: "pending".into(),
                risk_cash: None,
                command: BrokerCommand::Pending {
                    symbol: "XAUUSD".into(),
                    kind: OrderKind::BuyLimit,
                    volume: 0.02,
                    price: 1995.0,
                    sl: 1990.0,
                    tp: 2020.0,
                    stop_limit: 0.0,
                    expiry: 0,
                    comment: "provider".into(),
                },
            })
            .await
            .unwrap();
        assert!(receipt.ok);
        Some(receipt.order.unwrap())
    } else {
        None
    };
    let mut tickets = vec![ticket];
    tickets.extend(pending);
    engine.signals.lock().unwrap().baskets.push(Basket {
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
    });
    engine.refresh_snapshot().await.unwrap();
    (sim, engine, ticket, pending)
}

#[tokio::test]
async fn target_change_does_not_undo_the_previous_stop_change() {
    let (sim, engine, ticket, _) = setup(false).await;
    engine
        .manage_basket(
            "basket",
            &[Action::SetStop(1992.0), Action::SetTargets(vec![2030.0])],
        )
        .await
        .unwrap();
    let snap = sim.snapshot().await.unwrap();
    let position = snap.position(ticket).unwrap();
    assert_eq!(position.sl, 1992.0);
    assert_eq!(position.tp, 2030.0);
}

#[tokio::test]
async fn stop_change_does_not_undo_the_previous_target_change() {
    let (sim, engine, ticket, _) = setup(false).await;
    engine
        .manage_basket(
            "basket",
            &[Action::SetTargets(vec![2030.0]), Action::SetStop(1992.0)],
        )
        .await
        .unwrap();
    let snap = sim.snapshot().await.unwrap();
    let position = snap.position(ticket).unwrap();
    assert_eq!(position.sl, 1992.0);
    assert_eq!(position.tp, 2030.0);
}

#[tokio::test]
async fn breakeven_cancels_unfilled_layers_and_lifts_filled_to_breakeven() {
    let (sim, engine, ticket, pending) = setup(true).await;
    sim.push_tick("XAUUSD", 2010.0, 2010.2, now_ms());
    engine.refresh_snapshot().await.unwrap();
    engine
        .manage_basket("basket", &[Action::Breakeven])
        .await
        .unwrap();
    let snap = sim.snapshot().await.unwrap();
    // The filled leg's stop is lifted to breakeven,
    assert!(snap.position(ticket).unwrap().sl >= 2000.2);
    // and the unfilled layer is pulled, so a later fill cannot put fresh risk
    // back on a trade the channel has just declared safe.
    assert!(
        snap.order(pending.unwrap()).is_none(),
        "breakeven should cancel the unfilled layer"
    );
}

/// Owner, 30 Nov: "when they say out at breakeven we move TP to breakeven".
/// A trade that is behind cannot take a stop at its entry (the price is on the
/// wrong side of it), so the way out at breakeven is the target.
#[tokio::test]
async fn breakeven_on_a_trade_that_is_behind_moves_the_target_to_entry_and_leaves_the_stop() {
    let (sim, engine, ticket, pending) = setup(true).await;
    // Bought at 2000.2; price is now below it.
    sim.push_tick("XAUUSD", 1996.0, 1996.2, now_ms());
    engine.refresh_snapshot().await.unwrap();
    engine
        .manage_basket("basket", &[Action::Breakeven])
        .await
        .unwrap();
    let snap = sim.snapshot().await.unwrap();
    let p = snap.position(ticket).unwrap();
    assert!(
        (p.sl - 1990.0).abs() < 1e-6,
        "the stop stays where the channel put it, got {}",
        p.sl
    );
    assert!(
        p.tp >= 2000.2 && p.tp <= 2000.6,
        "the target moves to entry, got {}",
        p.tp
    );
    // Unfilled layers still go: no fresh risk after the channel wants out.
    assert!(snap.order(pending.unwrap()).is_none());
    // Not "risk free": it can still lose to its stop.
    assert!(!engine.signals.lock().unwrap().baskets[0].risk_free);
}

#[tokio::test]
async fn rejected_signal_stays_rejected_when_the_provider_edits_it() {
    let (_, engine, _, _) = setup(false).await;
    let mut settings = engine.settings();
    let mut channel = ChannelConfig::risk_sized(-1, "provider");
    channel.default_symbol = "XAUUSD".into();
    channel.mode = Mode::Notify;
    settings.signal_channels.push(channel);
    engine.update_settings(settings).unwrap();
    // A genuinely new trade, not the setup basket again: a different stop and
    // target so the duplicate-repost guard does not (correctly) fold it in.
    let mut msg = Inbound {
        channel_id: -1,
        channel: "provider".into(),
        message_id: 200,
        text: "BUY XAUUSD 1999\nSL 1985\nTP 2025".into(),
        ..Default::default()
    };
    let first = engine.on_signal(msg.clone()).await;
    let id = match first {
        Handled::Queued { id, .. } => id,
        other => panic!("{other:?}"),
    };
    engine.reject_signal(&id).await;
    msg.edited = true;
    msg.text = "BUY XAUUSD 1998\nSL 1985\nTP 2025".into();
    assert!(
        matches!(engine.on_signal(msg).await, Handled::Ignored { reason } if reason == "signal_already_decided")
    );
    assert_eq!(
        engine
            .signals
            .lock()
            .unwrap()
            .pending
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .decided
            .as_deref(),
        Some("rejected")
    );
}

#[tokio::test]
async fn set_be_to_tp1_puts_the_stop_on_the_basket_s_own_first_target() {
    let (sim, engine, ticket, _) = setup(false).await;
    engine.signals.lock().unwrap().baskets[0].targets = vec![2005.0, 2020.0];
    sim.push_tick("XAUUSD", 2012.0, 2012.2, now_ms());
    engine.refresh_snapshot().await.unwrap();
    engine
        .manage_basket("basket", &[Action::StopToTarget(1)])
        .await
        .unwrap();
    assert_eq!(
        sim.snapshot().await.unwrap().position(ticket).unwrap().sl,
        2005.0
    );
    // A target the basket does not have moves nothing.
    engine
        .manage_basket("basket", &[Action::StopToTarget(4)])
        .await
        .unwrap();
    assert_eq!(
        sim.snapshot().await.unwrap().position(ticket).unwrap().sl,
        2005.0
    );
}

#[tokio::test]
async fn a_trail_instruction_is_kept_on_its_basket() {
    let (_, engine, _, _) = setup(false).await;
    engine
        .manage_basket("basket", &[Action::Trail { pips: 40.0 }])
        .await
        .unwrap();
    assert_eq!(
        engine.signals.lock().unwrap().baskets[0].trail_pips,
        Some(40.0)
    );
}

#[tokio::test]
async fn a_missed_entry_pulls_the_resting_layer_and_keeps_the_filled_leg() {
    let (sim, engine, ticket, pending) = setup(true).await;
    let said = engine
        .manage_basket_words("basket", &[Action::EntryMissed], "missed")
        .await
        .unwrap();
    // The notice gives the order's price and size, and does not claim nothing
    // was lost while a filled leg is still running.
    assert_eq!(said.title, "Pending gold order cancelled");
    assert_eq!(
        said.body,
        "The channel said the entry was missed, so your unfilled buy at 1995.00 (0.02 lots) was cancelled. Your filled trade is still open."
    );
    let snap = sim.snapshot().await.unwrap();
    assert!(
        snap.order(pending.unwrap()).is_none(),
        "the unfilled layer is still resting"
    );
    assert!(snap.position(ticket).is_some(), "the filled leg was closed");
}

/// An engine whose only channel is a scalp channel, on auto, gold at 2000.
async fn hc_engine() -> (SimTransport, Arc<Engine>) {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    let mut c = ChannelConfig::risk_sized(-1001234567890, "Alpha Desks 2:0");
    c.mode = Mode::Auto;
    settings.signal_channels.push(c);
    let engine = Engine::new(
        "bare-calls",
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
    (sim, engine)
}

fn hc(id: i64, text: &str) -> Inbound {
    Inbound {
        channel_id: -1001234567890,
        channel: "Alpha Desks 2:0".into(),
        message_id: id,
        text: text.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_bare_call_is_placed_and_its_full_block_completes_it() {
    let (sim, engine) = hc_engine().await;
    assert!(matches!(
        engine.on_signal(hc(1, "🔴98 SELL")).await,
        Handled::Placed { .. }
    ));
    assert!(engine.signals.lock().unwrap().baskets[0].bare);
    engine.refresh_snapshot().await.unwrap();
    let full = hc(2, "98 SELL now\nrelayer 01,04\nSL 2008\nTP1 1995\nTP2 1992");
    assert!(
        matches!(engine.on_signal(full).await, Handled::Managed { .. }),
        "the full block opened a second trade"
    );
    let baskets = engine.signals.lock().unwrap().baskets.clone();
    assert_eq!(baskets.len(), 1);
    assert_eq!(
        (
            baskets[0].stop,
            baskets[0].targets.first().copied(),
            baskets[0].bare
        ),
        (2008.0, Some(1995.0), false)
    );
    let orders = sim.snapshot().await.unwrap().orders;
    assert_eq!(orders.len(), 3, "{orders:?}");
    assert!(orders.iter().all(|o| o.sl == 2008.0), "{orders:?}");
}

/// A bare call is placed at the whole budget; its layers, posted after, must
/// not add a second trade's worth of risk on top.
#[tokio::test]
async fn layers_added_later_stay_within_the_trades_risk() {
    let (sim, engine) = hc_engine().await;
    assert!(matches!(
        engine.on_signal(hc(1, "🔴98 SELL")).await,
        Handled::Placed { .. }
    ));
    engine.refresh_snapshot().await.unwrap();
    engine
        .on_signal(hc(2, "Relayer 01,04 now\nSL 2008\nTP1 1995\nTP2 1992"))
        .await;
    let snap = sim.snapshot().await.unwrap();
    let spec = crate::model::SymbolSpec::xauusd();
    let risk: f64 = snap
        .orders
        .iter()
        .map(|o| (o.price, o.volume))
        .chain(snap.positions.iter().map(|p| (p.price_open, p.volume)))
        .map(|(e, v)| crate::execution::loss_to_stop(&spec, e, 2008.0, v).unwrap())
        .sum();
    // 0.5% of 10,000, with one minimum lot of slack for rounding.
    let one_min_lot =
        crate::execution::loss_to_stop(&spec, 2004.0, 2008.0, spec.volume_min).unwrap();
    assert!(
        risk <= 50.0 + one_min_lot,
        "risk {risk:.2} on {:?}",
        snap.orders
    );
}

#[tokio::test]
async fn a_close_at_a_time_closes_when_the_time_comes() {
    let (sim, engine, ticket, _) = setup(false).await;
    let mut settings = engine.settings();
    settings
        .signal_channels
        .push(ChannelConfig::risk_sized(-1, "provider"));
    engine.update_settings(settings).unwrap();
    engine
        .manage_basket(
            "basket",
            &[Action::CloseAt {
                hour: 21,
                minute: 50,
            }],
        )
        .await
        .unwrap();
    assert!(engine.signals.lock().unwrap().baskets[0].close_at_ms > now_ms());
    assert!(
        sim.snapshot().await.unwrap().position(ticket).is_some(),
        "closed before the time"
    );
    engine.signals.lock().unwrap().baskets[0].close_at_ms = now_ms() - 1;
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    assert!(
        sim.snapshot().await.unwrap().position(ticket).is_none(),
        "still open after the time"
    );
}

#[tokio::test]
async fn an_unfilled_layer_is_pulled_when_its_candle_closes() {
    let (sim, engine, ticket, pending) = setup(true).await;
    let mut settings = engine.settings();
    settings
        .signal_channels
        .push(ChannelConfig::risk_sized(-1, "provider"));
    engine.update_settings(settings).unwrap();
    engine
        .manage_basket("basket", &[Action::CancelAtCandleClose { minutes: 15 }])
        .await
        .unwrap();
    assert!(
        sim.snapshot()
            .await
            .unwrap()
            .order(pending.unwrap())
            .is_some(),
        "pulled before the candle closed"
    );
    engine.signals.lock().unwrap().baskets[0].pending_until_ms = now_ms() - 1;
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    let snap = sim.snapshot().await.unwrap();
    assert!(
        snap.order(pending.unwrap()).is_none(),
        "still resting after the candle closed"
    );
    assert!(snap.position(ticket).is_some(), "the filled leg was closed");
}

#[tokio::test]
async fn a_stop_moved_away_and_back_really_moves_back() {
    let (sim, engine, ticket, _) = setup(false).await;
    for stop in [1995.0, 1990.0, 1995.0] {
        engine
            .manage_basket("basket", &[Action::SetStop(stop)])
            .await
            .unwrap();
        engine.refresh_snapshot().await.unwrap();
        assert_eq!(
            sim.snapshot().await.unwrap().position(ticket).unwrap().sl,
            stop,
            "the stop did not move to {stop}"
        );
    }
}

#[tokio::test]
async fn an_edited_order_does_not_loosen_a_stop_the_desk_tightened() {
    let (sim, engine, ticket, _) = setup(false).await;
    let mut settings = engine.settings();
    let mut c = ChannelConfig::risk_sized(-1, "provider");
    c.mode = Mode::Auto;
    settings.signal_channels.push(c);
    engine.update_settings(settings).unwrap();
    engine
        .manage_basket("basket", &[Action::SetStop(1995.0)])
        .await
        .unwrap();
    engine.refresh_snapshot().await.unwrap();
    // The order message is edited to tick a target off; its stop is the one it was posted with.
    let edit = Inbound {
        channel_id: -1,
        channel: "provider".into(),
        message_id: 1,
        edited: true,
        text: "BUY XAUUSD 2000\nSL 1990\nTP 2020 ✅".into(),
        ..Default::default()
    };
    engine.on_signal(edit).await;
    assert_eq!(
        sim.snapshot().await.unwrap().position(ticket).unwrap().sl,
        1995.0,
        "the edit loosened the stop"
    );
}

/// A scalp channel, 28 Sep: the last quote the phone held was 20 seconds old
/// and below the call's TP1 when "Place it" was tapped. The engine read that
/// as the move having happened and cancelled all three orders a minute after
/// placing them.
#[tokio::test]
async fn a_quote_from_before_the_basket_was_placed_is_not_the_move_happening() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 1998.4, 1998.6, now_ms() - 20_000);
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    let mut c = ChannelConfig::risk_sized(-1001234567890, "Alpha Desks 2:0");
    c.mode = Mode::Auto;
    settings.signal_channels.push(c);
    let engine = Engine::new(
        "old-quote",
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
    assert!(matches!(
        engine
            .on_signal(hc(
                1,
                "🔴2004 SELL

SL 2010

TP1 1999"
            ))
            .await,
        Handled::Placed { .. }
    ));
    engine.refresh_snapshot().await.unwrap();
    assert_eq!(sim.snapshot().await.unwrap().orders.len(), 1);

    engine.manage_signal_baskets().await;
    assert_eq!(
        sim.snapshot().await.unwrap().orders.len(),
        1,
        "an old quote cancelled the resting order"
    );

    sim.push_tick("XAUUSD", 1998.4, 1998.6, now_ms() + 1_000);
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    assert!(
        sim.snapshot().await.unwrap().orders.is_empty(),
        "a live price through TP1 must still pull the order"
    );
}

#[tokio::test]
async fn a_cancel_that_failed_is_tried_again_on_the_next_pass() {
    let (sim, engine) = hc_engine().await;
    assert!(matches!(
        engine
            .on_signal(hc(1, "🔴2004 SELL\n\nSL 2010\n\nTP1 1995"))
            .await,
        Handled::Placed { .. }
    ));
    sim.push_tick("XAUUSD", 1994.4, 1994.6, now_ms() + 1_000);
    engine.refresh_snapshot().await.unwrap();

    sim.fail_next_with(Some((-1, "not sent: reconnecting".into())));
    engine.manage_signal_baskets().await;
    engine.refresh_snapshot().await.unwrap();
    assert_eq!(
        sim.snapshot().await.unwrap().orders.len(),
        1,
        "the failed cancel should have left the order"
    );

    engine.manage_signal_baskets().await;
    assert!(
        sim.snapshot().await.unwrap().orders.is_empty(),
        "the cancel was never tried again"
    );
}

#[tokio::test]
async fn a_cancel_still_in_doubt_is_not_sent_again_on_every_pass() {
    let (sim, engine) = hc_engine().await;
    assert!(matches!(
        engine
            .on_signal(hc(
                1,
                "🔴2004 SELL

SL 2010

TP1 1995"
            ))
            .await,
        Handled::Placed { .. }
    ));
    sim.push_tick("XAUUSD", 1994.4, 1994.6, now_ms() + 1_000);
    engine.refresh_snapshot().await.unwrap();
    sim.cancels_time_out(true);
    for _ in 0..3 {
        engine.manage_signal_baskets().await;
        engine.refresh_snapshot().await.unwrap();
    }
    assert_eq!(
        sim.cancels_sent(),
        1,
        "one cancel in doubt was sent again on later passes"
    );
}

#[tokio::test]
async fn a_signal_refused_while_disarmed_places_once_armed() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    let mut c = ChannelConfig::new(-1001234567890, "Alpha Desks 2:0");
    c.mode = Mode::Notify;
    settings.signal_channels.push(c);
    let engine = Engine::new(
        "disarmed",
        settings,
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    engine.refresh_snapshot().await.unwrap();
    engine
        .on_signal(hc(1, "🔴2004 SELL\n\nSL 2010\n\nTP1 1999"))
        .await;
    let id = engine.signals.lock().unwrap().pending[0].id.clone();
    assert!(matches!(
        engine.approve_signal(&id, None).await,
        Err(EngineError::NotArmed)
    ));
    assert!(sim.snapshot().await.unwrap().orders.is_empty());
    engine
        .arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
    engine
        .approve_signal(&id, None)
        .await
        .expect("placed once armed");
    assert_eq!(sim.snapshot().await.unwrap().orders.len(), 1);
}

fn forum_engine(name: &str, mode: Mode) -> (Arc<Engine>, SimTransport) {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    let mut c = ChannelConfig::risk_sized(-1001000000001, "SIGNAL FORUM");
    c.mode = mode;
    c.range_layers = 1;
    settings.signal_channels.push(c);
    let engine = Engine::new(
        name,
        settings,
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    (engine, sim)
}

const FORUM_CALL: &str = "GOLD BUY 1998-1995\nSL 1990\nTP1 2003\nTP2 2006";

/// A forum topic seen for the first time is added as its own channel in Mode::Off
/// inheriting its parent group's brand-configured settings: nothing trades until enabled.
#[tokio::test]
async fn a_new_forum_topic_is_added_as_its_own_channel_switched_off() {
    let (engine, _sim) = forum_engine("forum-new-topic", Mode::Auto);
    engine.refresh_snapshot().await.unwrap();
    engine
        .arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
    let key = crate::signals::topics::channel_key(-1001000000001, Some(17));
    let post = Inbound {
        channel_id: -1001000000001,
        channel: "SIGNAL FORUM".into(),
        message_id: 10,
        reply_to: Some(17),
        topic_id: Some(17),
        topic: Some("DESK A".into()),
        text: FORUM_CALL.into(),
        ..Default::default()
    };
    let handled = engine.on_signal(post).await;
    assert!(
        !matches!(handled, Handled::Placed { .. } | Handled::Queued { .. }),
        "{handled:?}"
    );
    let settings = engine.settings();
    let topic = settings
        .signal_channels
        .iter()
        .find(|c| c.id == key)
        .expect("the topic is a channel");
    assert_eq!(
        (topic.name.as_str(), topic.mode),
        ("DESK A — SIGNAL FORUM", Mode::Off)
    );
    assert_eq!(topic.range_layers, 1, "inherits parent group configuration");
    let group = settings
        .signal_channels
        .iter()
        .find(|c| c.id == -1001000000001)
        .unwrap();
    assert_eq!(
        (group.name.as_str(), group.mode),
        ("SIGNAL FORUM", Mode::Auto),
        "the group's own row is untouched"
    );
    assert!(engine.signals.lock().unwrap().baskets.is_empty());

    // Turned on, the next call trades on the topic's channel.
    let mut s = engine.settings();
    s.signal_channels
        .iter_mut()
        .find(|c| c.id == key)
        .unwrap()
        .mode = Mode::Auto;
    engine.update_settings(s).unwrap();
    let post = Inbound {
        channel_id: -1001000000001,
        channel: "SIGNAL FORUM".into(),
        message_id: 11,
        reply_to: Some(17),
        topic_id: Some(17),
        text: FORUM_CALL.into(),
        ..Default::default()
    };
    assert!(matches!(
        engine.on_signal(post).await,
        Handled::Placed { .. }
    ));
    let b = engine.signals.lock().unwrap().baskets[0].clone();
    assert_eq!(
        (b.channel_id, b.channel.as_str(), b.topic_id),
        (key, "DESK A — SIGNAL FORUM", Some(17))
    );
    // Its reply in the topic manages it.
    engine.refresh_snapshot().await.unwrap();
    let be = Inbound {
        channel_id: -1001000000001,
        channel: "SIGNAL FORUM".into(),
        message_id: 12,
        reply_to: Some(11),
        topic_id: Some(17),
        text: "Move Sl to 1993".into(),
        ..Default::default()
    };
    let managed = engine.on_signal(be).await;
    assert!(
        matches!(&managed, Handled::Managed { id, .. } if *id == b.id),
        "{managed:?}"
    );
}

/// A trade taken in a topic before topics were channels is kept under the
/// group's id: the topic's posts keep managing it there until it is over.
#[tokio::test]
async fn a_trade_taken_under_the_group_is_still_managed_by_its_topic() {
    let (engine, _sim) = forum_engine("forum-switchover", Mode::Auto);
    engine.refresh_snapshot().await.unwrap();
    engine
        .arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
    // As the earlier engine kept it: placed under the group's own id.
    let call = Inbound {
        channel_id: -1001000000001,
        channel: "SIGNAL FORUM".into(),
        message_id: 10,
        reply_to: Some(17),
        topic_id: Some(17),
        text: FORUM_CALL.into(),
        ..Default::default()
    };
    assert!(matches!(
        engine.handle_signal(call).await,
        Handled::Placed { .. }
    ));
    let b = engine.signals.lock().unwrap().baskets[0].clone();
    assert_eq!(b.channel_id, -1001000000001);
    engine.refresh_snapshot().await.unwrap();
    let be = Inbound {
        channel_id: -1001000000001,
        channel: "SIGNAL FORUM".into(),
        message_id: 12,
        reply_to: Some(10),
        topic_id: Some(17),
        text: "Move Sl to 1993".into(),
        ..Default::default()
    };
    let managed = engine.on_signal(be).await;
    assert!(
        matches!(&managed, Handled::Managed { id, .. } if *id == b.id),
        "{managed:?}"
    );
    // At the top of the topic, too, while its trade is on.
    let top = Inbound {
        channel_id: -1001000000001,
        channel: "SIGNAL FORUM".into(),
        message_id: 13,
        reply_to: Some(17),
        topic_id: Some(17),
        text: "Move Sl to 1994".into(),
        ..Default::default()
    };
    let managed = engine.on_signal(top).await;
    assert!(
        matches!(&managed, Handled::Managed { id, .. } if *id == b.id),
        "{managed:?}"
    );
    assert!(
        engine
            .settings()
            .signal_channels
            .iter()
            .all(|c| c.id == -1001000000001),
        "no topic row was needed"
    );
}

/// A channel that is not a forum, and General in a forum, are read exactly
/// as before: on the channel's own id, with no row added.
#[tokio::test]
async fn posts_outside_any_topic_stay_on_the_channel() {
    let (engine, _sim) = forum_engine("forum-general", Mode::Auto);
    engine.refresh_snapshot().await.unwrap();
    engine
        .arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
    for (id, topic) in [(10, None), (20, Some(1))] {
        let msg = Inbound {
            channel_id: -1001000000001,
            channel: "SIGNAL FORUM".into(),
            message_id: id,
            topic_id: topic,
            ..Default::default()
        };
        let routed = engine.route_topic(msg.clone());
        assert_eq!(
            (routed.channel_id, routed.channel),
            (msg.channel_id, msg.channel)
        );
    }
    assert_eq!(engine.settings().signal_channels.len(), 1);
}

#[tokio::test]
async fn pending_signal_auto_withdraws_when_tp1_or_sl_hits_before_approval() {
    let sim = SimTransport::new(10_000.0);
    let t0 = now_ms();
    sim.push_tick("XAUUSD", 2002.0, 2002.2, t0);
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    let mut c = ChannelConfig::risk_sized(-1001234567890, "Alpha Desks 2:0");
    c.mode = Mode::Notify;
    settings.signal_channels.push(c);
    let engine = Engine::new(
        "pending-hit",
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

    // Signal 1: Sell 2004, SL 2010, TP1 1999. Queued while gold is at 2002.1.
    assert!(matches!(
        engine
            .on_signal(hc(1, "🔴2004 SELL\n\nSL 2010\n\nTP1 1999"))
            .await,
        Handled::Queued { .. }
    ));
    assert_eq!(
        engine
            .signals
            .lock()
            .unwrap()
            .pending
            .iter()
            .filter(|p| p.decided.is_none())
            .count(),
        1
    );

    // Price drops through TP1 (1999) before approval: must auto-withdraw.
    sim.push_tick("XAUUSD", 1998.4, 1998.6, now_ms() + 1_000);
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    assert_eq!(
        engine
            .signals
            .lock()
            .unwrap()
            .pending
            .iter()
            .filter(|p| p.decided.is_none())
            .count(),
        0,
        "TP1 hit before entry must auto-withdraw pending offer"
    );

    // Signal 2: Buy 2000, SL 1995, TP1 2008. Queued while gold is at 2001.
    sim.push_tick("XAUUSD", 2000.9, 2001.1, now_ms() + 2_000);
    engine.refresh_snapshot().await.unwrap();
    assert!(matches!(
        engine
            .on_signal(hc(2, "🟢2000 BUY\n\nSL 1995\n\nTP1 2008"))
            .await,
        Handled::Queued { .. }
    ));
    assert_eq!(
        engine
            .signals
            .lock()
            .unwrap()
            .pending
            .iter()
            .filter(|p| p.decided.is_none())
            .count(),
        1
    );

    // Price drops through SL (1995) before approval: must auto-withdraw.
    sim.push_tick("XAUUSD", 1994.4, 1994.6, now_ms() + 3_000);
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    assert_eq!(
        engine
            .signals
            .lock()
            .unwrap()
            .pending
            .iter()
            .filter(|p| p.decided.is_none())
            .count(),
        0,
        "SL hit before entry must auto-withdraw pending offer"
    );
}

#[tokio::test]
async fn signal_already_past_tp1_or_sl_on_arrival_does_not_ask_for_approval() {
    let sim = SimTransport::new(10_000.0);
    let t0 = now_ms();
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    let mut c = ChannelConfig::risk_sized(-1001234567890, "Alpha Desks 2:0");
    c.mode = Mode::Notify;
    settings.signal_channels.push(c);
    let engine = Engine::new(
        "arrival-hit",
        settings,
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );

    // Arrives with gold already below TP1 (1999) and no bar since the post:
    // a sell at 2004 posted from there waits for the pull-back (as a buy limit
    // posted with gold already past its TP1 does), so it is offered.
    sim.push_tick("XAUUSD", 1998.4, 1998.6, t0);
    engine.refresh_snapshot().await.unwrap();
    engine
        .arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
    let mut msg_tp1 = hc(10, "🔴2004 SELL\n\nSL 2010\n\nTP1 1999");
    msg_tp1.at_ms = t0 - 5_000;
    assert!(
        matches!(engine.on_signal(msg_tp1).await, Handled::Queued { .. }),
        "a limit posted beyond its TP1 waits for the pull-back"
    );

    // Arrives when live price is already above SL (2010).
    sim.push_tick("XAUUSD", 2010.5, 2010.7, t0 + 1_000);
    engine.refresh_snapshot().await.unwrap();
    let mut msg_sl = hc(11, "🔴2004 SELL\n\nSL 2010\n\nTP1 1999");
    msg_sl.at_ms = t0 - 1_000;
    assert!(
        matches!(engine.on_signal(msg_sl).await, Handled::Ignored { .. }),
        "signal already past SL must not ask for approval"
    );

    assert_eq!(
        engine
            .signals
            .lock()
            .unwrap()
            .pending
            .iter()
            .filter(|p| p.decided.is_none())
            .count(),
        1,
        "only the limit waiting for its pull-back is offered"
    );
}

#[tokio::test]
async fn approve_signal_refuses_and_withdraws_once_tp1_or_sl_hit() {
    let sim = SimTransport::new(10_000.0);
    let t0 = now_ms();
    sim.push_tick("XAUUSD", 2002.0, 2002.2, t0);
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    let mut c = ChannelConfig::risk_sized(-1001234567890, "Alpha Desks 2:0");
    c.mode = Mode::Notify;
    settings.signal_channels.push(c);
    let engine = Engine::new(
        "approve-hit",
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

    assert!(matches!(
        engine
            .on_signal(hc(20, "🔴2004 SELL\n\nSL 2010\n\nTP1 1999"))
            .await,
        Handled::Queued { .. }
    ));
    let id = engine.signals.lock().unwrap().pending[0].id.clone();

    // Price hits TP1 before manage_signal_baskets runs, and owner taps Approve.
    sim.push_tick("XAUUSD", 1998.4, 1998.6, now_ms() + 1_000);
    engine.refresh_snapshot().await.unwrap();
    assert!(matches!(
        engine.approve_signal(&id, None).await,
        Err(EngineError::Invalid(_))
    ));
    assert!(
        sim.snapshot().await.unwrap().orders.is_empty(),
        "must not place order after TP1 hit"
    );
    assert_eq!(
        engine
            .signals
            .lock()
            .unwrap()
            .pending
            .iter()
            .filter(|p| p.decided.is_none())
            .count(),
        0
    );
}

#[tokio::test]
async fn limit_placed_with_live_price_already_beyond_tp1_is_not_cancelled_immediately() {
    // Regression: SELL LIMIT 2221 SL 2227 TP1 2217
    // placed on Auto while live gold is 2213.0 (already beyond TP1, waiting for a pullback).
    // Before the first M1 bar closes, manage_signal_baskets() must keep the limit resting!
    let sim = SimTransport::new(10_000.0);
    let t0 = now_ms();
    sim.push_tick("XAUUSD", 2212.9, 2213.1, t0);
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    let mut c =
        ChannelConfig::risk_sized(-1013011000000001, "GARNET (Limit trades) — SIGNAL FORUM");
    c.mode = Mode::Auto;
    settings.signal_channels.push(c);
    let engine = Engine::new(
        "garnet-limit-pullback",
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

    let msg = Inbound {
        channel_id: -1013011000000001,
        channel: "GARNET (Limit trades) — SIGNAL FORUM".into(),
        message_id: 9633,
        at_ms: t0 - 1_000,
        text: "Setup E\nXAUUSD SELL 2221\nStoploss: 2227\nTakeprofit 1: 2217\nTakeprofit 2: 2208"
            .into(),
        ..Default::default()
    };
    assert!(
        matches!(engine.on_signal(msg).await, Handled::Placed { .. }),
        "limit beyond TP1 must place on arrival"
    );
    engine.refresh_snapshot().await.unwrap();
    assert_eq!(sim.snapshot().await.unwrap().orders.len(), 1);

    // 300 ms later, a fresh tick still around 2213.0 arrives (no M1 bar closed yet).
    sim.push_tick("XAUUSD", 2212.8, 2213.0, now_ms() + 300);
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    assert_eq!(
        sim.snapshot().await.unwrap().orders.len(),
        1,
        "freshly placed limit posted beyond TP1 must stay resting waiting for pullback"
    );

    // If price actually breaches the STOP (2227), it must still cancel.
    sim.push_tick("XAUUSD", 2227.5, 2227.7, now_ms() + 1_000);
    engine.refresh_snapshot().await.unwrap();
    engine.manage_signal_baskets().await;
    assert!(
        sim.snapshot().await.unwrap().orders.is_empty(),
        "breaching the stop must still cancel the unfilled limit"
    );
}

/// Buy 2326-2321, "Now set BE at limit" and seconds later
/// "Risk free setup". The stop is the limit, not our entry.
#[tokio::test]
async fn breakeven_at_the_limit_puts_the_stop_at_the_far_price_of_the_range() {
    let (sim, engine, ticket, pending) = setup(true).await;
    engine
        .signals
        .lock()
        .unwrap()
        .basket_mut("basket")
        .unwrap()
        .zone = Some([1995.0, 2000.0]);
    sim.push_tick("XAUUSD", 2010.0, 2010.2, now_ms());
    engine
        .manage_basket("basket", &[Action::BreakevenAtLimit])
        .await
        .unwrap();
    let snap = sim.snapshot().await.unwrap();
    assert!((snap.position(ticket).unwrap().sl - 1995.0).abs() < 1e-6);
    assert!(
        snap.order(pending.unwrap()).is_none(),
        "no fresh risk after it"
    );
    assert!(
        !engine
            .signals
            .lock()
            .unwrap()
            .basket_mut("basket")
            .unwrap()
            .risk_free,
        "it can still lose"
    );
    engine
        .manage_basket("basket", &[Action::Breakeven])
        .await
        .unwrap();
    assert!(
        (sim.snapshot().await.unwrap().position(ticket).unwrap().sl - 1995.0).abs() < 1e-6,
        "said straight after"
    );
    // "Now set BE at entry" later is a new order, and the limit never loosens it.
    engine
        .signals
        .lock()
        .unwrap()
        .basket_mut("basket")
        .unwrap()
        .limit_breakeven_ms -= 600_000;
    engine
        .manage_basket("basket", &[Action::Breakeven])
        .await
        .unwrap();
    assert!(sim.snapshot().await.unwrap().position(ticket).unwrap().sl >= 2000.2);
    engine
        .manage_basket("basket", &[Action::BreakevenAtLimit])
        .await
        .unwrap();
    assert!(sim.snapshot().await.unwrap().position(ticket).unwrap().sl >= 2000.2);
}

/// Without a stated range it is breakeven at the entry, as before.
#[tokio::test]
async fn breakeven_at_the_limit_of_a_call_with_one_price_is_breakeven() {
    let (sim, engine, ticket, _) = setup(false).await;
    sim.push_tick("XAUUSD", 2010.0, 2010.2, now_ms());
    engine
        .manage_basket("basket", &[Action::BreakevenAtLimit])
        .await
        .unwrap();
    assert!(sim.snapshot().await.unwrap().position(ticket).unwrap().sl >= 2000.2);
}

/// A trade too small to split takes the stop the same post states.
#[tokio::test]
async fn a_part_close_that_cannot_be_split_does_not_replace_the_stated_stop() {
    for (zone, said) in [(Some([1995.0, 2000.0]), 1995.0), (None, 2000.4)] {
        let (sim, engine, ticket, _) = setup(false).await;
        engine
            .signals
            .lock()
            .unwrap()
            .basket_mut("basket")
            .unwrap()
            .zone = zone;
        let held = sim
            .snapshot()
            .await
            .unwrap()
            .position(ticket)
            .unwrap()
            .volume;
        if held > 0.011 {
            engine
                .mutate(MutateRequest {
                    client_mutation_id: format!("cut{said}"),
                    risk_cash: None,
                    command: BrokerCommand::ClosePosition {
                        ticket,
                        volume: Some(held - 0.01),
                    },
                })
                .await
                .unwrap();
        }
        sim.push_tick("XAUUSD", 2015.0, 2015.2, now_ms());
        engine
            .manage_basket(
                "basket",
                &[
                    Action::PartialClose { fraction: 0.5 },
                    Action::BreakevenAtLimit,
                ],
            )
            .await
            .unwrap();
        let sl = sim.snapshot().await.unwrap().position(ticket).unwrap().sl;
        assert!((sl - said).abs() < 0.3, "{sl} for {said}");
    }
}
