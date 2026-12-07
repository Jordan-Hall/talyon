//! Demo-only verification of the desk adapter's command and snapshot contract.
use futures::StreamExt;
use talyon_core::{
    model::*,
    transport::{Transport, mt5_native::Mt5NativeTransport},
};

async fn checkpoint(
    t: &Mt5NativeTransport,
    name: &str,
) -> Result<AccountSnapshot, Box<dyn std::error::Error>> {
    let snapshot = t.snapshot().await?;
    let dir = std::env::var("MT5_PROBE_OUTPUT")?;
    std::fs::write(
        std::path::Path::new(&dir).join(format!("lifecycle-{name}.json")),
        serde_json::to_vec(&snapshot)?,
    )?;
    println!("CHECKPOINT {name}");
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    Ok(snapshot)
}

async fn send(
    t: &Mt5NativeTransport,
    command: BrokerCommand,
    id: &str,
) -> Result<BrokerResult, Box<dyn std::error::Error>> {
    let result = t.send(&command, id).await?;
    if !result.ok {
        return Err(format!("command {id}: {}", result.error).into());
    }
    Ok(result)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let login: u64 = std::env::var("MT5_LOGIN")?.parse()?;
    if std::env::var("MT5_DEMO_TEST_LOGIN")?.parse::<u64>()? != login {
        return Err("explicit demo opt-in required".into());
    }
    let t = Mt5NativeTransport::new(
        std::env::var("MT5_ADDRESS")?,
        login,
        std::env::var("MT5_PASSWORD")?,
        6182,
        std::env::var("MT5_LOGIN_PROFILE")?,
        "VantageMarkets-Demo".into(),
    );
    let mut ticks = t
        .ticks(&["EURUSD".into(), "XAUUSD".into(), "BTCUSD".into()])
        .await?;
    for _ in 0..6 {
        tokio::time::timeout(std::time::Duration::from_secs(20), ticks.next())
            .await?
            .ok_or("no quotes")?;
    }
    let initial = checkpoint(&t, "initial").await?;
    if initial.account_mode.as_deref() != Some("demo")
        || !initial.positions.is_empty()
        || !initial.orders.is_empty()
    {
        return Err("requires verified empty demo account".into());
    }
    let result = send(
        &t,
        BrokerCommand::Pending {
            symbol: "EURUSD".into(),
            kind: OrderKind::BuyLimit,
            volume: 0.01,
            price: 0.9,
            sl: 0.0,
            tp: 0.0,
            stop_limit: 0.0,
            expiry: 0,
            comment: "native-adapter-check".into(),
        },
        "native-test-pending",
    )
    .await?;
    let ticket = result.order.ok_or("missing pending ticket")?;
    checkpoint(&t, "pending").await?;
    send(
        &t,
        BrokerCommand::ModifyOrder {
            ticket,
            price: 0.89,
            sl: 0.0,
            tp: 0.0,
        },
        "native-test-modify-order",
    )
    .await?;
    let modified = checkpoint(&t, "pending-modified").await?;
    let order_changed = modified
        .orders
        .iter()
        .any(|o| o.ticket == ticket && o.price == 0.89);
    send(
        &t,
        BrokerCommand::CancelOrder { ticket },
        "native-test-cancel",
    )
    .await?;
    if !order_changed {
        return Err("order modification absent from snapshot".into());
    }
    let result = send(
        &t,
        BrokerCommand::Market {
            symbol: "EURUSD".into(),
            side: Side::Buy,
            volume: 0.02,
            sl: 0.0,
            tp: 0.0,
            comment: "native-adapter-check".into(),
        },
        "native-test-open",
    )
    .await?;
    let ticket = result.position.ok_or("missing position ticket")?;
    std::fs::write(
        std::path::Path::new(&std::env::var("MT5_PROBE_OUTPUT")?).join("adapter-test-position.txt"),
        ticket.to_string(),
    )?;
    checkpoint(&t, "open").await?;
    send(
        &t,
        BrokerCommand::ModifyPosition {
            ticket,
            sl: 0.8,
            tp: 1.5,
        },
        "native-test-modify-position",
    )
    .await?;
    checkpoint(&t, "modified").await?;
    send(
        &t,
        BrokerCommand::ClosePosition {
            ticket,
            volume: Some(0.01),
        },
        "native-test-partial-close",
    )
    .await?;
    checkpoint(&t, "partial").await?;
    send(
        &t,
        BrokerCommand::ClosePosition {
            ticket,
            volume: None,
        },
        "native-test-close",
    )
    .await?;
    let final_state = checkpoint(&t, "closed").await?;
    if !final_state.positions.is_empty() || !final_state.orders.is_empty() {
        return Err("test exposure remains".into());
    }
    println!("PASS: complete native adapter lifecycle");
    Ok(())
}
