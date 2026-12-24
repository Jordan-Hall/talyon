//! Read-only: log in to a broker the way an app does for a broker nobody has
//! set up. Finds the server in the directory, uses the built-in profile, then
//! reads the account, a price and some bars. Places nothing.
//!
//!   MT5_LOGIN MT5_PASSWORD MT5_SERVER [SYMBOL=XAUUSD] [ALLOW_REAL=1]
use std::time::{Duration, Instant};
use talyon_core::{candles::Timeframe, host::build_transport, settings::TransportConfig};
use talyon_hub::{mt5_directory::Directory, profiles::Template};

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_default()
}

#[tokio::main]
async fn main() -> Result<(), String> {
    #[allow(deprecated)] // As main() does.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let login: i64 = env("MT5_LOGIN").parse().map_err(|_| "MT5_LOGIN")?;
    let symbol = std::env::var("SYMBOL").unwrap_or_else(|_| "XAUUSD".into());

    let t = Instant::now();
    let server = Directory::default()
        .find(&env("MT5_SERVER"))
        .await
        .ok_or("the directory does not list this server")?;
    println!(
        "found {} ({}, {}) with {} addresses in {} ms",
        server.name,
        server.company,
        server.mode,
        server.addresses.len(),
        t.elapsed().as_millis()
    );
    if server.mode != "demo" && env("ALLOW_REAL").is_empty() {
        return Err("not a demo server; set ALLOW_REAL=1 to log in anyway".into());
    }

    println!("addresses: {}", server.addresses.join(","));
    let template = Template::builtin();
    let address = server.addresses.join(",");
    let bundle = template.bundle(&address, login, &server.name, server.mode);
    let path = std::env::temp_dir().join(format!("mt5-login-{}.json", std::process::id()));
    std::fs::write(&path, bundle["profile"].to_string()).map_err(|e| e.to_string())?;
    let result = read(
        TransportConfig::Mt5Native {
            address,
            login: login.try_into().map_err(|_| "MT5_LOGIN")?,
            password: env("MT5_PASSWORD"),
            client_build: template
                .client_build
                .try_into()
                .map_err(|_| "client build")?,
            login_profile_path: path.to_string_lossy().into_owned(),
            server: server.name,
        },
        &symbol,
    )
    .await;
    let _ = std::fs::remove_file(&path);
    result
}

async fn read(config: TransportConfig, symbol: &str) -> Result<(), String> {
    let t = Instant::now();
    let transport = build_transport(&config, &[])?;
    let limit = Duration::from_secs(60);
    let account = tokio::time::timeout(limit, transport.snapshot())
        .await
        .map_err(|_| "no account within 60 s")?
        .map_err(|e| format!("login: {e}"))?;
    println!(
        "logged in within {} ms: currency={} balance_read={} symbols={} positions={}",
        t.elapsed().as_millis(),
        account.currency,
        account.balance.is_finite(),
        account.specs.len(),
        account.positions.len()
    );
    let _ = transport.resubscribe(&[symbol.to_string()]).await;
    let priced = tokio::time::timeout(limit, async {
        loop {
            if let Ok(s) = transport.snapshot().await {
                if s.quotes.get(symbol).is_some_and(|q| q.bid > 0.0) {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    match priced {
        Ok(()) => println!(
            "first {symbol} price {} ms from start",
            t.elapsed().as_millis()
        ),
        Err(_) => return Err(format!("no {symbol} price in 60 s")),
    }
    let bars = tokio::time::timeout(
        limit,
        transport.history_latest(symbol, Timeframe::M15, 500, None),
    )
    .await
    .map_err(|_| "no bars within 60 s")?
    .map_err(|e| format!("bars: {e}"))?;
    println!(
        "{} bars {} ms from start",
        bars.len(),
        t.elapsed().as_millis()
    );
    Ok(())
}
