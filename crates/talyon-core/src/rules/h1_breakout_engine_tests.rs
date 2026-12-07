//! The phone engine running the built-in H1 breakout on the sim broker.
use super::*;
use crate::rules::h1_breakout::{self, BTC_ID};
use crate::rules::strategy::Strategy;
use crate::signals::{ChannelConfig, Mode};
use crate::transport::sim::SimTransport;

fn hour_bars(end_open: i64) -> Vec<Bar> {
    // 560 H1 bars climbing (H4 bullish), 13 quiet, then a close above the quiet range.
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

async fn ready(enabled: bool) -> (SimTransport, Arc<Engine>, Vec<Bar>) {
    let sim = SimTransport::new(10_000.0);
    let end_open = now_ms() / 1000 / 3600 * 3600 - 3600;
    let bars = hour_bars(end_open);
    let close = bars.last().unwrap().close;
    sim.push_tick("BTCUSD", close - 2.0, close + 2.0, now_ms());
    let mut settings = Settings::default();
    settings.transport = crate::settings::TransportConfig::Sim;
    settings.strategies.push(Strategy {
        enabled,
        ..h1_breakout::preset(BTC_ID, "BTCUSD").unwrap()
    });
    let mut channel = ChannelConfig::risk_sized(-1001234567890, "BTC calls");
    channel.mode = Mode::Auto;
    channel.default_symbol = "BTCUSD".into();
    settings.signal_channels.push(channel);
    let e = Engine::new(
        "h1-breakout-test",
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
    e.bars.upsert("BTCUSD", Timeframe::H1, &bars).unwrap();
    (sim, e, bars)
}

#[tokio::test]
async fn the_closed_h1_bar_places_one_protected_trade_tagged_for_the_strategy() {
    let (sim, e, bars) = ready(true).await;
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    let positions = sim.snapshot().await.unwrap().positions;
    assert_eq!(
        positions.len(),
        1,
        "max one position; the repeat is refused, not doubled"
    );
    let p = &positions[0];
    assert_eq!(p.side, Side::Buy);
    assert!(p.comment.starts_with("st:h1_breakout"), "{}", p.comment);
    assert!(
        p.sl > 0.0 && p.sl < p.price_open && p.tp > p.price_open,
        "SL/TP at the broker: {} {} {}",
        p.sl,
        p.price_open,
        p.tp
    );
    // Target is 3R of the stop distance, measured from the ask.
    assert!(((p.tp - p.price_open) / (p.price_open - p.sl) - 3.0).abs() < 0.01);
}

#[tokio::test]
async fn a_hole_in_the_phones_own_history_is_re_read_from_the_broker() {
    let (sim, e, mut bars) = ready(true).await;
    let missing = bars[bars.len() - 5].time;
    let fresh = BarStore::open_memory().unwrap();
    bars.retain(|b| b.time != missing);
    fresh.upsert("BTCUSD", Timeframe::H1, &bars).unwrap();
    let e = Engine::new(
        "h1-gap",
        e.settings(),
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(fresh),
        Arc::new(sim.clone()),
    );
    e.refresh_snapshot().await.unwrap();
    e.arm(&ArmAck {
        warning_read: true,
        real_account: false,
    })
    .unwrap();
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    let stored = e
        .bars
        .latest(
            "BTCUSD",
            Timeframe::H1,
            600,
            Some(bars.last().unwrap().time + 1),
        )
        .unwrap();
    assert!(
        stored.iter().any(|b| b.time == missing),
        "the missing hour was fetched from the broker before deciding"
    );
}

#[tokio::test]
async fn switched_off_it_places_nothing() {
    let (sim, e, bars) = ready(false).await;
    e.run_strategies("BTCUSD", Timeframe::H1, bars.last().unwrap())
        .await;
    assert!(sim.snapshot().await.unwrap().positions.is_empty());
}
