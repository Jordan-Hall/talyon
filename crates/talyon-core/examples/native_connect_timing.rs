//! Read-only: how long the native session takes to show an account and a
//! price, phase by phase, and how long the desk's transport takes to give its
//! first snapshot while the history session starts beside it (as the engine
//! does). Places nothing.
//!
//!   MT5_ADDRESS MT5_LOGIN MT5_PASSWORD MT5_SERVER MT5_LOGIN_PROFILE [SYMBOL=XAUUSD] [ROUNDS=1]
//!   [KBPS=n]: route every session through a local proxy that counts the
//!   bytes and limits the broker's side to n kilobytes a second, as a slow
//!   phone link would.
use broker_wire_session::{LoginProfile, client::Client, client::Config, endpoints::EndpointPool};
use std::net::ToSocketAddrs;
use std::time::{Duration, Instant};
use talyon_core::{candles::Timeframe, host::build_transport, settings::TransportConfig};

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_default()
}

/// A local relay to the first broker address: counts what the broker sends
/// and, with KBPS, paces it. Returns the address to use instead.
static LINK: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

fn throttled(address: &str) -> String {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    let kbps: u64 = env("KBPS").parse().unwrap_or(0);
    let upstream = address
        .split(',')
        .next()
        .unwrap()
        .trim()
        .to_socket_addrs()
        .unwrap()
        .next()
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let local = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let Ok(broker) = TcpStream::connect_timeout(&upstream, Duration::from_secs(15))
                else {
                    return;
                };
                let (mut c_r, mut b_w) = (client.try_clone().unwrap(), broker.try_clone().unwrap());
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut c_r, &mut b_w);
                    let _ = b_w.shutdown(Shutdown::Both);
                });
                let (mut b_r, mut c_w) = (broker, client);
                let mut buf = [0u8; 4096];
                let (start, mut total) = (Instant::now(), 0u64);
                loop {
                    let n = match b_r.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    total += n as u64;
                    if kbps > 0 {
                        // One link shared by every session, as on a phone.
                        let wait = {
                            let mut link = LINK.lock().unwrap();
                            let now = Instant::now();
                            let free = link.unwrap_or(now).max(now);
                            let next =
                                free + Duration::from_micros(n as u64 * 1_000_000 / (kbps * 1024));
                            *link = Some(next);
                            next - now
                        };
                        std::thread::sleep(wait);
                    }
                    if c_w.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                println!(
                    "relay: broker sent {} KB on one session in {} ms",
                    total / 1024,
                    start.elapsed().as_millis()
                );
                let _ = c_w.shutdown(Shutdown::Both);
            });
        }
    });
    local
}

fn ms(t: Instant) -> u128 {
    t.elapsed().as_millis()
}

/// The session's own phases, on a bare client.
fn phases(symbol: &str) -> Result<(), String> {
    let address = std::env::var("RELAY").unwrap_or_else(|_| env("MT5_ADDRESS"));
    let login: u64 = env("MT5_LOGIN").parse().map_err(|_| "MT5_LOGIN")?;
    let profile = LoginProfile::from_json(
        &std::fs::read_to_string(env("MT5_LOGIN_PROFILE")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let t = Instant::now();
    for seed in address.split(',') {
        let r = Instant::now();
        let n = seed
            .trim()
            .to_socket_addrs()
            .map(|a| a.count())
            .unwrap_or(0);
        println!("phase dns {seed} -> {n} addresses in {} ms", ms(r));
    }
    let mut pool = EndpointPool::new(&address).map_err(|e| e.to_string())?;
    let config = Config {
        address: address.clone(),
        login,
        password: env("MT5_PASSWORD"),
        client_build: profile.client_build,
        profile,
    };
    let c0 = Instant::now();
    let mut client = Client::connect_with_endpoints(&config, &mut pool)
        .map_err(|e| format!("connect after {} ms: {e}", ms(c0)))?;
    println!(
        "phase connect+auth+sync {} ms (symbols={}, positions={})",
        ms(c0),
        client.state.symbols.len(),
        client.state.positions.len()
    );
    let s0 = Instant::now();
    client
        .subscribe(&[symbol.to_string()])
        .map_err(|e| e.to_string())?;
    while s0.elapsed() < Duration::from_secs(30) {
        client
            .poll(Duration::from_millis(200))
            .map_err(|e| e.to_string())?;
        if client.quotes.get(symbol).is_some_and(|q| q.bid > 0.0) {
            println!("phase first {symbol} quote {} ms after subscribe", ms(s0));
            break;
        }
    }
    println!("phase total to price {} ms", ms(t));
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let symbol = std::env::var("SYMBOL").unwrap_or_else(|_| "XAUUSD".into());
    if !env("MT5_LIVE_LOGIN").is_empty() && env("MT5_LOGIN") == env("MT5_LIVE_LOGIN") {
        return Err("refusing the live account".into());
    }
    let rounds: usize = env("ROUNDS").parse().unwrap_or(1);
    if !env("KBPS").is_empty() {
        let relay = throttled(&env("MT5_ADDRESS"));
        // SAFETY: set once, before any other thread reads the environment.
        unsafe {
            std::env::set_var("RELAY", &relay);
        }
        println!("relay {relay} at {} KB/s", env("KBPS"));
    }
    let address = std::env::var("RELAY").unwrap_or_else(|_| env("MT5_ADDRESS"));
    for round in 0..rounds {
        println!("== round {round}");
        if env("SKIP_PHASES").is_empty() {
            if let Err(e) = tokio::task::spawn_blocking({
                let s = symbol.clone();
                move || phases(&s)
            })
            .await
            .unwrap()
            {
                println!("phase error: {e}");
            }
        }
        // The transport as the engine builds it: the deal cache warms (history
        // session) the moment it exists, and the engine's first snapshot and a
        // chart's first history request follow at once.
        let cfg = TransportConfig::Mt5Native {
            address: address.clone(),
            login: env("MT5_LOGIN").parse().unwrap_or(0),
            password: env("MT5_PASSWORD"),
            client_build: env("MT5_BUILD").parse().unwrap_or(6182),
            login_profile_path: env("MT5_LOGIN_PROFILE"),
            server: env("MT5_SERVER"),
        };
        let t0 = Instant::now();
        let t = build_transport(&cfg, &[]).map_err(|e| e)?;
        let chart = {
            let t = t.clone();
            let symbol = symbol.clone();
            tokio::spawn(async move {
                let c = Instant::now();
                let r = t.history_latest(&symbol, Timeframe::M15, 500, None).await;
                (
                    c.elapsed().as_millis(),
                    r.map(|b| b.len()).map_err(|e| e.to_string()),
                )
            })
        };
        let mut attempts = 0;
        loop {
            attempts += 1;
            let a = Instant::now();
            match t.snapshot().await {
                Ok(s) => {
                    println!(
                        "transport first snapshot {} ms (attempt {attempts}, last {} ms) login={} positions={} specs={}",
                        ms(t0),
                        ms(a),
                        s.login,
                        s.positions.len(),
                        s.specs.len()
                    );
                    break;
                }
                Err(e) => println!(
                    "transport snapshot attempt {attempts} failed after {} ms: {e}",
                    ms(a)
                ),
            }
            if t0.elapsed() > Duration::from_secs(180) {
                println!("gave up");
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let q = Instant::now();
        let _ = t.resubscribe(&[symbol.clone()]).await;
        loop {
            if let Ok(s) = t.snapshot().await {
                if s.quotes.get(&symbol).is_some_and(|q| q.bid > 0.0) {
                    println!("transport first {symbol} price {} ms from start", ms(t0));
                    break;
                }
            }
            if q.elapsed() > Duration::from_secs(60) {
                println!("no price in 60 s");
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (chart_ms, bars) = chart.await.unwrap();
        println!("transport chart history {chart_ms} ms: {bars:?}");
        drop(t);
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Ok(())
}
