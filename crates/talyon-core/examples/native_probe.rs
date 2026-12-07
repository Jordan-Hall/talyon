//! Read-only end-to-end validation of the desk's direct native adapter.
use futures::StreamExt;
use talyon_core::{
    candles::Timeframe,
    host::{HostConfig, build_transport},
    settings::TransportConfig,
};
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = HostConfig::from_env();
    let transport = config
        .transport
        .ok_or("native transport configuration missing")?;
    if !matches!(transport, TransportConfig::Mt5Native { .. }) {
        return Err("set CORE_TRANSPORT=mt5-native".into());
    }
    let t = build_transport(&transport, &[])?;
    let mut ticks = t
        .ticks(&["EURUSD".into(), "XAUUSD".into(), "BTCUSD".into()])
        .await?;
    for _ in 0..6 {
        let tick = tokio::time::timeout(std::time::Duration::from_secs(20), ticks.next())
            .await?
            .ok_or("tick stream closed")?;
        println!("tick={tick:?}");
    }
    let snapshot = t.snapshot().await?;
    println!(
        "native adapter: currency={} balance={} positions={} orders={} symbols={} quotes={}",
        snapshot.currency,
        snapshot.balance,
        snapshot.positions.len(),
        snapshot.orders.len(),
        snapshot.specs.len(),
        snapshot.quotes.len()
    );
    for name in ["EURUSD", "XAUUSD", "BTCUSD"] {
        println!("spec={:?}", snapshot.specs.get(name));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    let bars = t
        .history_latest("EURUSD", Timeframe::M5, 200, Some(now))
        .await?;
    let deals = t.deals(now - 7 * 86400, now).await?;
    println!("bars={} deals={}", bars.len(), deals.len());
    let path = std::env::var("MT5_PROBE_OUTPUT")?;
    std::fs::write(
        std::path::Path::new(&path).join("adapter.json"),
        serde_json::to_vec(&serde_json::json!({"snapshot":snapshot,"bars":bars,"deals":deals}))?,
    )?;
    Ok(())
}
