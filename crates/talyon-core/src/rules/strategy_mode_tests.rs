//! Auto / Alert / Off, per strategy, on the phone's own engine.
use super::*;
use crate::rules::h1_breakout::{self, BTC_ID};
use crate::rules::strategy::{RunMode, Strategy};
use crate::transport::sim::SimTransport;

fn hour_bars(end_open: i64) -> Vec<Bar> {
    let n = 560usize;
    let mut out = Vec::new();
    let mut price = 60_000.0;
    for i in 0..n {
        let t = end_open - (n - 1 - i) as i64 * 3600;
        let b = if i + 14 >= n && i + 1 < n {
            Bar {
                time: t,
                open: price,
                high: price + 40.0,
                low: price - 40.0,
                close: price,
                volume: 1.0,
            }
        } else if i + 1 == n {
            Bar {
                time: t,
                open: price,
                high: price + 160.0,
                low: price - 10.0,
                close: price + 150.0,
                volume: 1.0,
            }
        } else {
            let b = Bar {
                time: t,
                open: price,
                high: price + 60.0,
                low: price - 20.0,
                close: price + 40.0,
                volume: 1.0,
            };
            price += 40.0;
            b
        };
        out.push(b);
    }
    out
}

async fn ready(mode: RunMode, armed: bool) -> (SimTransport, Arc<Engine>, Vec<Bar>) {
    let sim = SimTransport::new(10_000.0);
    let end_open = now_ms() / 1000 / 3600 * 3600 - 3600;
    let bars = hour_bars(end_open);
    let close = bars.last().unwrap().close;
    sim.push_tick("BTCUSD", close - 2.0, close + 2.0, now_ms());
    let mut settings = Settings::default();
    settings.transport = crate::settings::TransportConfig::Sim;
    let mut st = h1_breakout::preset(BTC_ID, "BTCUSD").unwrap();
    st.set_mode(mode);
    settings.strategies.push(st);
    let e = Engine::new(
        "mode-test",
        settings,
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    e.refresh_snapshot().await.unwrap();
    if armed {
        e.arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
    }
    e.bars.upsert("BTCUSD", Timeframe::H1, &bars).unwrap();
    (sim, e, bars)
}

#[test]
fn an_older_settings_file_reads_as_auto_or_off_and_the_mode_round_trips() {
    let on: Strategy =
        serde_json::from_value(serde_json::json!({"id": "a", "enabled": true})).unwrap();
    assert_eq!(on.mode(), RunMode::Auto);
    let off: Strategy =
        serde_json::from_value(serde_json::json!({"id": "b", "enabled": false})).unwrap();
    assert_eq!(off.mode(), RunMode::Off);
    let mut alert = on.clone();
    alert.set_mode(RunMode::Alert);
    assert!(alert.enabled, "older readers still see it as running");
    let back: Strategy = serde_json::from_str(&serde_json::to_string(&alert).unwrap()).unwrap();
    assert_eq!(back.mode(), RunMode::Alert);
    let mut again = back;
    again.set_mode(RunMode::Off);
    assert_eq!(again.mode(), RunMode::Off);
    assert!(!again.alert);
}

#[tokio::test]
async fn off_places_nothing_and_raises_nothing() {
    let (sim, e, bars) = ready(RunMode::Off, true).await;
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    assert!(sim.snapshot().await.unwrap().positions.is_empty());
    assert!(e.strategy_alerts().is_empty());
}

#[tokio::test]
async fn auto_places_by_itself() {
    let (sim, e, bars) = ready(RunMode::Auto, true).await;
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
    assert!(e.strategy_alerts().is_empty(), "Auto never asks");
}

#[tokio::test]
async fn alert_tells_the_phone_and_places_nothing_even_while_disarmed() {
    let (sim, e, bars) = ready(RunMode::Alert, false).await;
    let mut events = e.subscribe();
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    assert!(
        sim.snapshot().await.unwrap().positions.is_empty(),
        "an alert places nothing"
    );
    let alerts = e.strategy_alerts();
    assert_eq!(alerts.len(), 1);
    assert!(alerts[0].decided.is_none());
    let mut saw = false;
    while let Ok(ev) = events.try_recv() {
        if let Event::StrategyAlert { title, body, .. } = ev {
            assert!(title.contains("Buy BTCUSD"), "{title}");
            assert!(body.contains("Nothing was placed"), "{body}");
            saw = true;
        }
    }
    assert!(saw, "the phone is told");
    // The same bar again raises no second alert.
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    assert_eq!(e.strategy_alerts().len(), 1);
    // Placing needs trading on; refused before sending, it stays open to place.
    assert!(matches!(
        e.place_strategy_alert(&alerts[0].id).await,
        Err(EngineError::NotArmed)
    ));
    assert!(e.strategy_alerts()[0].decided.is_none());
}

#[tokio::test]
async fn placing_an_alert_is_one_trade_however_often_it_is_tapped() {
    let (sim, e, bars) = ready(RunMode::Alert, true).await;
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    let id = e.strategy_alerts()[0].id.clone();
    let first = e.place_strategy_alert(&id).await.unwrap();
    assert!(first.ok, "{first:?}");
    let second = e.place_strategy_alert(&id).await.unwrap();
    assert!(second.ok);
    let positions = sim.snapshot().await.unwrap().positions;
    assert_eq!(positions.len(), 1, "the second tap replays the first");
    let p = &positions[0];
    assert!(
        p.sl > 0.0 && p.sl < p.price_open && p.tp > p.price_open,
        "SL/TP at the broker"
    );
    assert!(
        e.strategy_alerts()[0]
            .decided
            .as_deref()
            .is_some_and(|d| d.starts_with("placed"))
    );
}

#[tokio::test]
async fn a_dismissed_alert_cannot_be_placed() {
    let (sim, e, bars) = ready(RunMode::Alert, true).await;
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    let id = e.strategy_alerts()[0].id.clone();
    assert!(e.dismiss_strategy_alert(&id));
    assert!(e.place_strategy_alert(&id).await.is_err());
    assert!(sim.snapshot().await.unwrap().positions.is_empty());
}

#[test]
fn every_skip_reason_is_a_sentence() {
    use crate::rules::strategy::{Blocked, Guards};
    let st = h1_breakout::preset(BTC_ID, "BTCUSD").unwrap();
    let g = Guards {
        server_seconds: 0,
        open_positions: 1,
        bars_since_entry: None,
        realised_today: 0.0,
        equity: 1000.0,
        after_target: None,
        reduced_risk_pct: 0.0,
        minimum_overrisk: false,
        position_ceiling: None,
        auto_blocked: false,
        quote: Some((1.0, 5.2)),
        utc_seconds: None,
        ..Default::default()
    };
    for b in [
        Blocked::Disabled,
        Blocked::OutOfSession,
        Blocked::MaxPositions,
        Blocked::Cooldown,
        Blocked::DailyLossStop,
        Blocked::DailyTargetReached,
        Blocked::NoStop,
        Blocked::Unaffordable,
        Blocked::Unproven,
        Blocked::SpreadTooWide,
    ] {
        let w = b.words(&st, &g);
        assert!(w.len() > 8 && !w.contains("Blocked"), "{b:?}: {w}");
    }
    let unproven = Blocked::Unproven.words(&st, &g);
    assert!(
        unproven.contains("walk-forward")
            && unproven.contains("Quality gate")
            && unproven.contains("tap Walk-forward test")
            && !unproven.contains("cannot run one yet"),
        "{unproven}"
    );
    assert_eq!(
        Blocked::MaxPositions.words(&st, &g),
        "its limit of 1 open trade is reached (1 open)"
    );
    // Money in a skip reason is said in the account's currency, never assumed.
    let lossy = crate::rules::strategy::Strategy {
        daily_loss_stop: 50.0,
        ..st.clone()
    };
    assert_eq!(
        Blocked::DailyLossStop.words_in(&lossy, &g, "GBP"),
        "today's loss reached its daily stop of 50.00 GBP"
    );
    assert_eq!(
        Blocked::DailyLossStop.words(&lossy, &g),
        "today's loss reached its daily stop of 50.00"
    );
}

#[tokio::test]
async fn the_watch_shows_an_alert_setup_first_and_places_nothing() {
    let (sim, e, bars) = ready(RunMode::Alert, false).await;
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    let alert = e
        .strategy_alerts()
        .pop()
        .expect("the setup raised an alert");
    let rows = e.strategy_watch();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "setup");
    assert_eq!(rows[0].alert_id.as_deref(), Some(alert.id.as_str()));
    assert_eq!(rows[0].symbol, "BTCUSD");
    assert!(
        sim.snapshot().await.unwrap().positions.is_empty(),
        "watching places nothing"
    );
}

#[tokio::test]
async fn the_watch_marks_auto_off_while_disarmed_and_skips_off() {
    let (_sim, e, _bars) = ready(RunMode::Auto, false).await;
    let rows = e.strategy_watch();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "off");
    assert_eq!(rows[0].mode, "auto");
    let (_sim, off, _bars) = ready(RunMode::Off, true).await;
    assert!(off.strategy_watch().is_empty());
}
