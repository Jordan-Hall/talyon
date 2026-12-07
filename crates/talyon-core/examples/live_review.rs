//! Read-only review of an account through the web terminal: the account's
//! currency, balance, equity and credit, each open position with its stop and
//! target, the tick value the engine sizes with, and every deal in the last
//! DAYS days (default 14), newest last. It never sends anything.
//!
//!     MT5_LOGIN=.. MT5_PASSWORD=.. MT5_SERVER=.. DAYS=14
//!     cargo run -p gd-core --example live_review
//!
//! Prints no login or password.

use talyon_core::transport::{Transport, webterm::WebTermTransport};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[tokio::main]
async fn main() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
    let login: u64 = env("MT5_LOGIN").parse().expect("MT5_LOGIN is a number");
    let days: i64 = std::env::var("DAYS")
        .ok()
        .and_then(|d| d.parse().ok())
        .unwrap_or(14);
    let web = WebTermTransport::new(login, env("MT5_PASSWORD"), env("MT5_SERVER"));
    let first = web.snapshot().await.expect("snapshot");
    let symbols: Vec<String> = first
        .positions
        .iter()
        .map(|p| p.symbol.clone())
        .chain(["XAUUSD".to_string(), "BTCUSD".to_string()])
        .collect();
    web.resubscribe(&symbols).await.expect("subscribe");
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    let s = web.snapshot().await.expect("snapshot");
    println!(
        "currency {} balance {:.2} equity {:.2} margin {:.2} utc offset {:?} s",
        s.currency, s.balance, s.equity, s.margin, s.server_utc_offset_seconds
    );
    println!("open positions: {}", s.positions.len());
    for p in &s.positions {
        let spec = s.specs.get(&p.symbol);
        println!(
            "  #{} {} {:?} {} @ {} sl {} tp {} profit {:.2} swap {:.2} opened {} s ago tick value {:?} comment {:?}",
            p.ticket,
            p.symbol,
            p.side,
            p.volume,
            p.price_open,
            p.sl,
            p.tp,
            p.profit,
            p.swap,
            now() - p.time_open,
            spec.map(|x| x.tick_value),
            p.comment
        );
    }
    for sym in &symbols {
        if let Some(x) = s.specs.get(sym) {
            println!(
                "spec {sym}: tick size {} tick value {} contract {} digits {}",
                x.tick_size, x.tick_value, x.contract_size, x.digits
            );
        }
    }
    let mut deals = web
        .deals(now() - days * 86_400, now() + 60)
        .await
        .expect("deals");
    deals.sort_by_key(|d| d.time);
    println!("deals in {days} days: {}", deals.len());
    let mut total = 0.0;
    for d in &deals {
        total += d.net();
        println!(
            "  {} {:<7} {:?} {:?} {} @ {} profit {:.2} swap {:.2} comm {:.2} pos {} {:?}",
            d.time,
            d.symbol,
            d.side,
            d.entry,
            d.volume,
            d.price,
            d.profit,
            d.swap,
            d.commission,
            d.position_id,
            d.comment
        );
    }
    println!("net of those deals: {total:.2} {}", s.currency);
}
