//! Demo-only: how long orders take over the native MT5 transport, from send to
//! the broker's answer. Opens and closes the smallest market position and
//! places and cancels a far-away limit order, a few rounds, on an EMPTY demo
//! account named twice (MT5_LOGIN and MT5_DEMO_TEST_LOGIN). Prints timings only.
//!
//!   MT5_ADDRESS MT5_LOGIN MT5_PASSWORD MT5_LOGIN_PROFILE MT5_SERVER
//!   MT5_DEMO_TEST_LOGIN  [SYMBOL=BTCUSD] [ROUNDS=3]
use std::time::Instant;

use futures::StreamExt;
use talyon_core::{
    model::*,
    transport::{Transport, mt5_native::Mt5NativeTransport},
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

async fn timed(
    t: &Mt5NativeTransport,
    command: BrokerCommand,
    id: &str,
) -> Res<(BrokerResult, f64)> {
    let started = Instant::now();
    let result = t.send(&command, id).await?;
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    if !result.ok {
        return Err(format!("{id}: {} (retcode {:?})", result.error, result.retcode).into());
    }
    Ok((result, ms))
}

fn summary(name: &str, ms: &[f64]) {
    let mut v = ms.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
    println!(
        "{name:14} n={} min {:.0} ms  mean {:.0} ms  max {:.0} ms",
        v.len(),
        v[0],
        mean,
        v[v.len() - 1]
    );
}

#[tokio::main]
async fn main() -> Res<()> {
    let login: u64 = std::env::var("MT5_LOGIN")?.parse()?;
    if std::env::var("MT5_DEMO_TEST_LOGIN")?.parse::<u64>()? != login {
        return Err("explicit demo opt-in required".into());
    }
    let symbol = std::env::var("SYMBOL").unwrap_or_else(|_| "BTCUSD".into());
    let rounds: usize = std::env::var("ROUNDS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(3)
        .clamp(1, 10);
    let connecting = Instant::now();
    let t = Mt5NativeTransport::new(
        std::env::var("MT5_ADDRESS")?,
        login,
        std::env::var("MT5_PASSWORD")?,
        6182,
        std::env::var("MT5_LOGIN_PROFILE")?,
        std::env::var("MT5_SERVER")?,
    );
    let mut ticks = t.ticks(&[symbol.clone()]).await?;
    let first = tokio::time::timeout(std::time::Duration::from_secs(30), ticks.next())
        .await?
        .ok_or("no quotes")?;
    println!(
        "connect to first quote: {:.0} ms",
        connecting.elapsed().as_secs_f64() * 1000.0
    );

    let start = t.snapshot().await?;
    if start.account_mode.as_deref() != Some("demo")
        || !start.positions.is_empty()
        || !start.orders.is_empty()
    {
        return Err("requires an empty demo account".into());
    }

    let (mut open, mut close, mut place, mut cancel) = (vec![], vec![], vec![], vec![]);
    let far = ((first.bid * 0.5) * 100.0).round() / 100.0;
    for round in 0..rounds {
        let (r, ms) = timed(
            &t,
            BrokerCommand::Market {
                symbol: symbol.clone(),
                side: Side::Buy,
                volume: 0.01,
                sl: 0.0,
                tp: 0.0,
                comment: "timing-check".into(),
            },
            &format!("timing-open-{round}"),
        )
        .await?;
        open.push(ms);
        let ticket = r.position.ok_or("missing position ticket")?;
        let closed = timed(
            &t,
            BrokerCommand::ClosePosition {
                ticket,
                volume: None,
            },
            &format!("timing-close-{round}"),
        )
        .await;
        match closed {
            Ok((_, ms)) => close.push(ms),
            Err(e) => {
                return Err(format!(
                    "could not close test position {ticket}: {e}; close it by hand"
                )
                .into());
            }
        }
        let (r, ms) = timed(
            &t,
            BrokerCommand::Pending {
                symbol: symbol.clone(),
                kind: OrderKind::BuyLimit,
                volume: 0.01,
                price: far,
                sl: 0.0,
                tp: 0.0,
                stop_limit: 0.0,
                expiry: 0,
                comment: "timing-check".into(),
            },
            &format!("timing-place-{round}"),
        )
        .await?;
        place.push(ms);
        let order = r.order.ok_or("missing order ticket")?;
        let (_, ms) = timed(
            &t,
            BrokerCommand::CancelOrder { ticket: order },
            &format!("timing-cancel-{round}"),
        )
        .await?;
        cancel.push(ms);
    }
    let end = t.snapshot().await?;
    if !end.positions.is_empty() || !end.orders.is_empty() {
        return Err("test exposure remains on the demo account; check it".into());
    }
    summary("market open", &open);
    summary("close", &close);
    summary("limit place", &place);
    summary("limit cancel", &cancel);
    println!("PASS: account left empty");
    Ok(())
}
