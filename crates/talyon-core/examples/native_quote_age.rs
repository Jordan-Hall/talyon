//! Read-only: how old prices are when they reach the desk over the native
//! transport. Streams quotes for SECONDS and reports, per symbol, how far each
//! tick's broker time is behind the clock. A transport that reads the socket
//! more slowly than the broker writes shows ages that keep growing.
//!
//!   MT5_ADDRESS MT5_LOGIN MT5_PASSWORD MT5_LOGIN_PROFILE MT5_SERVER
//!   [SYMBOLS=XAUUSD,USDX,EURUSD,GBPUSD,BTCUSD] [SECONDS=180]
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use futures::StreamExt;
use talyon_core::transport::{Transport, mt5_native::Mt5NativeTransport};

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((p / 100.0) * v.len() as f64) as usize].min(*v.last().unwrap())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let symbols: Vec<String> = std::env::var("SYMBOLS")
        .unwrap_or_else(|_| "XAUUSD,USDX,EURUSD,GBPUSD,BTCUSD".into())
        .split(',')
        .map(str::to_string)
        .collect();
    let seconds: u64 = std::env::var("SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(180);
    let t = Mt5NativeTransport::new(
        std::env::var("MT5_ADDRESS")?,
        std::env::var("MT5_LOGIN")?.parse()?,
        std::env::var("MT5_PASSWORD")?,
        6182,
        std::env::var("MT5_LOGIN_PROFILE")?,
        std::env::var("MT5_SERVER")?,
    );
    let mut ticks = t.ticks(&symbols).await?;
    let started = Instant::now();
    let mut ages: BTreeMap<String, Vec<(f64, f64)>> = BTreeMap::new();
    while started.elapsed() < Duration::from_secs(seconds) {
        let Ok(Some(tick)) = tokio::time::timeout(Duration::from_secs(5), ticks.next()).await
        else {
            continue;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as i64;
        ages.entry(tick.symbol).or_default().push((
            started.elapsed().as_secs_f64(),
            (now - tick.time_ms) as f64 / 1000.0,
        ));
    }
    for (symbol, rows) in &ages {
        let all: Vec<f64> = rows.iter().map(|r| r.1).collect();
        let last_minute: Vec<f64> = rows
            .iter()
            .filter(|r| r.0 > seconds as f64 - 60.0)
            .map(|r| r.1)
            .collect();
        let late = if last_minute.is_empty() {
            f64::NAN
        } else {
            last_minute.iter().sum::<f64>() / last_minute.len() as f64
        };
        println!(
            "{symbol:8} ticks {:5} ({:.1}/s)  age p50 {:.2}s p99 {:.2}s max {:.2}s  mean in last minute {:.2}s",
            rows.len(),
            rows.len() as f64 / seconds as f64,
            pct(&mut all.clone(), 50.0),
            pct(&mut all.clone(), 99.0),
            all.iter().cloned().fold(0.0, f64::max),
            late
        );
    }
    Ok(())
}
