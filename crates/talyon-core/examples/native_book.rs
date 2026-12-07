//! Read-only: the open positions and pending orders on a native account, one
//! line each (ticket, symbol, side, volume, open time, comment, magic).
//!
//!   MT5_ADDRESS MT5_LOGIN MT5_PASSWORD MT5_LOGIN_PROFILE MT5_SERVER
use talyon_core::transport::{Transport, mt5_native::Mt5NativeTransport};

fn utc(secs: i64) -> String {
    format!("{secs} (unix s)")
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let profile = std::env::var("MT5_LOGIN_PROFILE")?;
    let build = serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&profile)?)?["client_build"].as_u64().unwrap_or(6182) as u16;
    let t = Mt5NativeTransport::new(
        std::env::var("MT5_ADDRESS")?,
        std::env::var("MT5_LOGIN")?.parse()?,
        std::env::var("MT5_PASSWORD")?,
        build,
        profile,
        std::env::var("MT5_SERVER")?,
    );
    let s = t.snapshot().await?;
    println!(
        "mode {:?}, balance {} {}, {} positions, {} orders",
        s.account_mode,
        s.balance,
        s.currency,
        s.positions.len(),
        s.orders.len()
    );
    for p in &s.positions {
        println!(
            "position {} {} {:?} {} at {} opened {} comment {:?} magic {}",
            p.ticket,
            p.symbol,
            p.side,
            p.volume,
            p.price_open,
            utc(p.time_open),
            p.comment,
            p.magic
        );
    }
    for o in &s.orders {
        println!(
            "order {} {} {:?} {} at {} set {} comment {:?}",
            o.ticket,
            o.symbol,
            o.kind,
            o.volume,
            o.price,
            utc(o.time_setup),
            o.comment
        );
    }
    Ok(())
}
