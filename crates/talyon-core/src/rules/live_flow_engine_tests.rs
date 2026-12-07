//! Strategies with an order-flow check run only on live exchange order flow.
use super::*;
use crate::rules::confirm::Confirmation;
use crate::rules::h1_breakout::{self, BTC_ID};
use crate::rules::live_flow::{self, Report, STALE_MS};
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

fn with_flow(mut st: Strategy) -> Strategy {
    st.confirmations.push(Confirmation::Flow { bars: 3 });
    st
}

/// The h1 breakout on Bitcoin with an order-flow check, in Alert mode (an
/// alert needs no arming), and the candles whose last one breaks up.
async fn ready(on: bool) -> (Arc<Engine>, Vec<Bar>) {
    let sim = SimTransport::new(10_000.0);
    let end_open = now_ms() / 1000 / 3600 * 3600 - 3600;
    let bars = hour_bars(end_open);
    let close = bars.last().unwrap().close;
    sim.push_tick("BTCUSD", close - 2.0, close + 2.0, now_ms());
    let mut settings = Settings::default();
    settings.transport = crate::settings::TransportConfig::Sim;
    let mut st = with_flow(h1_breakout::preset(BTC_ID, "BTCUSD").unwrap());
    st.set_mode(if on { RunMode::Alert } else { RunMode::Off });
    settings.strategies.push(st);
    let e = Engine::new(
        "flow-test",
        settings,
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    e.refresh_snapshot().await.unwrap();
    e.bars.upsert("BTCUSD", Timeframe::H1, &bars).unwrap();
    (e, bars)
}

/// Live minutes over the last `hours` before `to_s`, each with `per_min` delta.
fn live(to_s: i64, hours: i64, per_min: f64) -> Report {
    let minutes = ((to_s - hours * 3600) / 60..to_s / 60)
        .map(|m| {
            (
                m * 60_000,
                per_min.max(0.0) + 5.0,
                (-per_min).max(0.0) + 5.0,
            )
        })
        .collect();
    Report {
        symbol: "BTCUSD".into(),
        live: true,
        reason: String::new(),
        minutes,
    }
}

fn strategy(e: &Engine) -> Strategy {
    e.settings().strategies[0].clone()
}

#[test]
fn a_flow_strategy_on_gold_is_refused_and_an_old_one_loads_switched_off() {
    let mut s = Settings::default();
    let mut st = with_flow(h1_breakout::preset(BTC_ID, "BTCUSD").unwrap());
    st.symbols = vec!["XAUUSD".into()];
    st.name = "Gold flow".into();
    st.set_mode(RunMode::Auto);
    s.strategies.push(st.clone());
    let why = s.validate().unwrap_err();
    assert!(why.contains("Only Bitcoin has it"), "{why}");
    // Every market (no symbols) includes gold: refused too.
    s.strategies[0].symbols.clear();
    assert!(s.validate().unwrap_err().contains("Only Bitcoin"));
    // Off, it may be kept (the builder can still change it).
    s.strategies[0].set_mode(RunMode::Off);
    assert!(s.validate().is_ok());
    // Saved on by an older app: it loads switched off with a notice.
    s.strategies[0] = st;
    let off = live_flow::switch_off_unsupported(&mut s);
    assert_eq!(s.strategies[0].mode(), RunMode::Off);
    assert!(s.validate().is_ok());
    assert_eq!(off.len(), 1);
    assert!(
        off[0].1.text.starts_with(
            "Gold flow was switched off: its order-flow check needs live exchange order flow"
        ),
        "{}",
        off[0].1.text
    );
}

#[test]
fn other_volume_rules_are_not_order_flow_and_run_anywhere() {
    let mut s = Settings::default();
    let mut st = h1_breakout::preset(BTC_ID, "BTCUSD").unwrap();
    st.symbols = vec!["XAUUSD".into()];
    st.confirmations = vec![
        Confirmation::VwapSide {
            anchor: Default::default(),
        },
        Confirmation::Volume {
            lookback: 20,
            min: 1.5,
        },
    ];
    st.set_mode(RunMode::Auto);
    s.strategies.push(st);
    assert!(s.validate().is_ok());
}

#[tokio::test]
async fn on_bitcoin_with_a_fresh_feed_the_check_reads_the_live_delta() {
    // The candles alone read as buying (the last closes at its high), so the
    // estimate would agree with the buy. Live selling must stop it.
    let (e, bars) = ready(true).await;
    let last = *bars.last().unwrap();
    e.accept_live_flow(&live(last.time + 3600, 4, -3.0));
    e.run_strategies("BTCUSD", Timeframe::H1, &last).await;
    assert!(
        e.strategy_alerts().is_empty(),
        "live selling disagrees with the buy"
    );
    assert_eq!(
        strategy(&e).mode(),
        RunMode::Alert,
        "a live feed leaves it on"
    );

    let (e, bars) = ready(true).await;
    let last = *bars.last().unwrap();
    e.accept_live_flow(&live(last.time + 3600, 4, 3.0));
    e.run_strategies("BTCUSD", Timeframe::H1, &last).await;
    assert_eq!(
        e.strategy_alerts().len(),
        1,
        "live buying agrees with the buy"
    );
}

#[tokio::test]
async fn without_enough_live_minutes_it_waits_rather_than_estimating() {
    let (e, bars) = ready(true).await;
    let last = *bars.last().unwrap();
    // One hour of a three-hour check.
    e.accept_live_flow(&live(last.time + 3600, 1, 3.0));
    e.run_strategies("BTCUSD", Timeframe::H1, &last).await;
    assert!(e.strategy_alerts().is_empty());
    let stats = e.strategy_stats(1).await;
    assert_eq!(stats[0].blocked.as_deref(), Some(live_flow::WAITING_TEXT));
    assert_eq!(stats[0].live_flow.as_deref(), Some("live"));
}

#[tokio::test]
async fn a_stale_feed_switches_it_off_with_a_notice_and_it_stays_off_until_switched_on() {
    let (e, bars) = ready(true).await;
    let last = *bars.last().unwrap();
    let mut events = e.subscribe();
    e.live_flow
        .accept(&live(last.time + 3600, 4, 3.0), now_ms() - 3 * STALE_MS);
    e.run_strategies("BTCUSD", Timeframe::H1, &last).await;
    assert_eq!(strategy(&e).mode(), RunMode::Off, "switched off");
    assert!(e.strategy_alerts().is_empty());
    let name = strategy(&e).name;
    let said = loop {
        match events.try_recv() {
            Ok(Event::Warning { message }) if message.contains("switched off") => break message,
            Ok(_) => continue,
            Err(_) => panic!("no notice was sent"),
        }
    };
    assert_eq!(
        said,
        format!(
            "{name} was switched off: it reads live order flow, and the live Bitcoin order flow has stopped. You can switch it on again when it is back."
        )
    );
    let stats = e.strategy_stats(1).await;
    assert_eq!(stats[0].notice.as_deref(), Some(said.as_str()));
    assert_eq!(stats[0].live_flow.as_deref(), Some("down"));
    // The notice is kept for the next start.
    assert!(
        e.ledger
            .kv_get(live_flow::NOTICES_KEY)
            .unwrap()
            .unwrap()
            .contains("switched off")
    );

    // Switching it on is refused until the feed is back.
    let mut s = e.settings();
    s.strategies[0].set_mode(RunMode::Alert);
    let why = format!("{:?}", e.update_settings(s.clone()).unwrap_err());
    assert!(why.contains(&format!("{name} reads live order flow, and the live Bitcoin order flow has stopped. You can switch it on when it is back.")), "{why}");

    // Back: the notice says so, and the strategy stays off until switched on.
    e.accept_live_flow(&live(last.time + 3600, 4, 3.0));
    assert_eq!(
        strategy(&e).mode(),
        RunMode::Off,
        "it does not switch itself on"
    );
    let stats = e.strategy_stats(1).await;
    assert_eq!(
        stats[0].notice.as_deref(),
        Some(
            format!("Live order flow for Bitcoin is back. You can switch {name} on again now.")
                .as_str()
        )
    );
    assert_eq!(
        e.live_flow_wanted(),
        vec!["BTCUSD".to_string()],
        "still fetched while its notice waits"
    );
    e.update_settings(s).unwrap();
    assert_eq!(strategy(&e).mode(), RunMode::Alert);
    assert!(
        e.strategy_stats(1).await[0].notice.is_none(),
        "switched on, the notice goes"
    );
}

#[tokio::test]
async fn switching_on_needs_the_feed_and_the_brand_switch() {
    let (e, _) = ready(false).await;
    e.accept_live_flow(&Report {
        symbol: "BTCUSD".into(),
        live: false,
        reason: "off".into(),
        minutes: vec![],
    });
    let mut s = e.settings();
    s.strategies[0].set_mode(RunMode::Auto);
    let why = format!("{:?}", e.update_settings(s.clone()).unwrap_err());
    assert!(
        why.contains("live order flow is not available to your account"),
        "{why}"
    );
    e.accept_live_flow(&live(now_ms() / 1000, 1, 1.0));
    e.update_settings(s).unwrap();
}

#[test]
fn backtests_say_order_flow_is_estimated_from_volume() {
    let st = with_flow(h1_breakout::preset(BTC_ID, "BTCUSD").unwrap());
    let spec = crate::model::SymbolSpec::btcusd();
    let b = crate::rules::strategy::backtest(
        &st,
        "BTCUSD",
        "H1",
        &[],
        &spec,
        |_| Default::default(),
        0,
        60,
    );
    assert_eq!(
        b.flow_note,
        "Order flow in this test is estimated from volume: the live exchange feed is not replayed."
    );
    let plain = h1_breakout::preset(BTC_ID, "BTCUSD").unwrap();
    assert!(
        crate::rules::strategy::backtest(
            &plain,
            "BTCUSD",
            "H1",
            &[],
            &spec,
            |_| Default::default(),
            0,
            60
        )
        .flow_note
        .is_empty()
    );
}
