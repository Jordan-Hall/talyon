//! Read-only checks of the web-terminal transport over time.
//!
//! With `POSITIONS_ONLY=1` it compares each open position's opening time on
//! the web terminal with the native transport's, both converted to UTC.
//! Otherwise it holds a tick stream open across the session's ten-minute
//! redial, taking a snapshot every 15 s, and counts this process's TLS
//! connections before and after the redial and after the transport is
//! dropped (Windows: Get-NetTCPConnection).
//!
//!     MT5_ADDRESS=.. MT5_LOGIN=.. MT5_PASSWORD=.. MT5_SERVER=.. MT5_LOGIN_PROFILE=..
//!     SOAK_SECONDS=780 cargo run -p gd-core --features mt5-native-transport --example webterm_redial
//!
//! Prints counts and times only.

use futures::StreamExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use talyon_core::transport::{
    Transport, mt5_native::Mt5NativeTransport, webterm::WebTermTransport,
};

fn tls_connections() -> String {
    let script = format!(
        "@(Get-NetTCPConnection -OwningProcess {} -RemotePort 443 -State Established -ErrorAction SilentlyContinue).Count",
        std::process::id()
    );
    std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "n/a".into())
}

#[tokio::main]
async fn main() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
    let login: u64 = std::env::var("MT5_LOGIN")
        .or_else(|_| std::env::var("MT5_ACCOUNT"))
        .expect("set MT5_LOGIN")
        .parse()
        .unwrap();
    let web = WebTermTransport::new(login, env("MT5_PASSWORD"), env("MT5_SERVER"));

    if std::env::var("POSITIONS_ONLY").is_ok() {
        let profile = env("MT5_LOGIN_PROFILE");
        let build =
            serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&profile).unwrap())
                .unwrap()["client_build"]
                .as_u64()
                .unwrap() as u16;
        let native = Mt5NativeTransport::new(
            env("MT5_ADDRESS"),
            login,
            env("MT5_PASSWORD"),
            build,
            profile,
            env("MT5_SERVER"),
        );
        let n = native.snapshot().await.expect("native snapshot");
        let w = web.snapshot().await.expect("web-terminal snapshot");
        println!(
            "open positions: web {} native {}",
            w.positions.len(),
            n.positions.len()
        );
        for p in &w.positions {
            match n.positions.iter().find(|x| x.ticket == p.ticket) {
                Some(x) => println!(
                    "  {} opened: web {} native {} UTC; difference {} s",
                    p.symbol,
                    p.time_open,
                    x.time_open,
                    p.time_open - x.time_open
                ),
                None => println!("  a web-terminal position is missing natively"),
            }
        }
        drop(web);
        drop(native);
        tokio::time::sleep(Duration::from_secs(1)).await;
        return;
    }

    tracing_subscriber::fmt()
        .with_env_filter("talyon_core::webterm=info")
        .without_time()
        .init();
    let seconds: u64 = std::env::var("SOAK_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(780);
    let symbols = vec!["BTCUSD".to_string(), "ETHUSD".to_string()];
    let web = Arc::new(web);
    web.snapshot().await.expect("first snapshot");
    println!(
        "[    0s] first snapshot ok; TLS connections {}",
        tls_connections()
    );
    let per_minute = Arc::new(Mutex::new(vec![0usize; (seconds / 60 + 2) as usize]));
    let start = Instant::now();
    let stream_task = {
        let (web, per_minute) = (web.clone(), per_minute.clone());
        let symbols = symbols.clone();
        tokio::spawn(async move {
            let mut stream = web.ticks(&symbols).await.expect("tick stream");
            while let Some(_q) = stream.next().await {
                let m = (start.elapsed().as_secs() / 60) as usize;
                if let Some(slot) = per_minute.lock().unwrap().get_mut(m) {
                    *slot += 1;
                }
            }
            println!("tick stream ended");
        })
    };
    let mut failures = 0;
    let (mut before, mut after) = (false, false);
    while start.elapsed() < Duration::from_secs(seconds) {
        tokio::time::sleep(Duration::from_secs(15)).await;
        let t = start.elapsed().as_secs();
        // The session is redialled on the first snapshot ten minutes after it opened.
        if !before && t >= 570 {
            before = true;
            println!(
                "[{t:>5}s] before the redial: TLS connections {}",
                tls_connections()
            );
        }
        if let Err(e) = web.snapshot().await {
            failures += 1;
            println!("[{t:>5}s] snapshot failed: {e}");
        }
        if !after && t >= 660 {
            after = true;
            println!(
                "[{t:>5}s] after the redial: TLS connections {}",
                tls_connections()
            );
        }
    }
    let minutes = per_minute.lock().unwrap().clone();
    println!(
        "ticks per minute: {:?}",
        &minutes[..(seconds / 60) as usize]
    );
    println!("snapshot failures: {failures}");
    // The stream holds the transport too; a host stops it before dropping.
    stream_task.abort();
    let _ = stream_task.await;
    drop(web);
    tokio::time::sleep(Duration::from_secs(3)).await;
    println!("after drop: TLS connections {}", tls_connections());
}
