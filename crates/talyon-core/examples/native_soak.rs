//! Soak the native MT5 transport through a local fault-injecting proxy.
//!
//! Read-only: it takes snapshots, streams quotes and asks for history; it
//! never sends a trade. The desk's own transport, `Mt5NativeTransport`, is
//! what is measured, so reconnection, resubscription and error wording are
//! the ones the engine and the app see.
//!
//! The proxy sits between the transport and the broker. At scheduled times
//! it cuts the connection (both sockets closed) or blackholes it (stops
//! forwarding but keeps both sockets open, as a vanished peer does). It reads
//! the plaintext frame headers the client sends, so it can count
//! subscriptions and trade requests per connection without decrypting.
//!
//!     MT5_ADDRESS=host:port MT5_LOGIN=.. MT5_PASSWORD=.. MT5_SERVER=..
//!     MT5_LOGIN_PROFILE=profile.json SOAK_SECONDS=1860 SYMBOLS=BTCUSD,ETHUSD
//!     FAULTS=300:cut,720:blackhole,1200:cut
//!     cargo run -p gd-core --features mt5-native-transport --example native_soak
//!
//! Prints counts only: no account number, password or profile content.

use futures::StreamExt;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use talyon_core::candles::Timeframe;
use talyon_core::transport::{Transport, mt5_native::Mt5NativeTransport};

const NORMAL: u8 = 0;
const BLACKHOLE: u8 = 1;

#[derive(Default)]
struct Wire {
    /// Per accepted connection: frames the client sent, by command byte.
    connections: Mutex<Vec<BTreeMap<u8, usize>>>,
    open: Mutex<Vec<(TcpStream, TcpStream)>>,
}

fn pump_client(
    mut from: TcpStream,
    mut to: TcpStream,
    mode: Arc<AtomicU8>,
    wire: Arc<Wire>,
    index: usize,
) {
    let mut buf = vec![0u8; 64 * 1024];
    let mut pending: Vec<u8> = Vec::new();
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if mode.load(Ordering::Relaxed) == BLACKHOLE {
            continue;
        }
        pending.extend_from_slice(&buf[..n]);
        // Frame header: command u8, size i32, sequence u16, flags u16.
        while pending.len() >= 9 {
            let size = i32::from_le_bytes(pending[1..5].try_into().unwrap()).max(0) as usize;
            if pending.len() < 9 + size {
                break;
            }
            *wire.connections.lock().unwrap()[index]
                .entry(pending[0])
                .or_insert(0) += 1;
            pending.drain(..9 + size);
        }
        if to.write_all(&buf[..n]).is_err() {
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Both);
}

fn pump_server(mut from: TcpStream, mut to: TcpStream, mode: Arc<AtomicU8>) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if mode.load(Ordering::Relaxed) == BLACKHOLE {
            continue;
        }
        if to.write_all(&buf[..n]).is_err() {
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Both);
}

fn proxy(upstream: String, mode: Arc<AtomicU8>, wire: Arc<Wire>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    use std::net::ToSocketAddrs;
    // A name can resolve to an address that never answers; a plain connect
    // would sit on it for twenty seconds and fail the client's handshake.
    let targets: Vec<_> = upstream.to_socket_addrs().unwrap().collect();
    let dial = move || {
        targets
            .iter()
            .find_map(|t| TcpStream::connect_timeout(t, Duration::from_secs(3)).ok())
    };
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let Ok(client) = client else { continue };
            let Some(server) = dial() else {
                let _ = client.shutdown(Shutdown::Both);
                continue;
            };
            // A new connection arrives normal even while an old one is blackholed.
            mode.store(NORMAL, Ordering::Relaxed);
            let index = {
                let mut c = wire.connections.lock().unwrap();
                c.push(BTreeMap::new());
                c.len() - 1
            };
            wire.open
                .lock()
                .unwrap()
                .push((client.try_clone().unwrap(), server.try_clone().unwrap()));
            let (m1, m2, w) = (mode.clone(), mode.clone(), wire.clone());
            let (c2, s2) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            std::thread::spawn(move || pump_client(client, server, m1, w, index));
            std::thread::spawn(move || pump_server(s2, c2, m2));
        }
    });
    address
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "talyon_core::native=info".into()),
        )
        .without_time()
        .init();
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
    let upstream = env("MT5_ADDRESS")
        .split(',')
        .next()
        .unwrap()
        .trim()
        .to_string();
    let login: u64 = std::env::var("MT5_LOGIN")
        .or_else(|_| std::env::var("MT5_ACCOUNT"))
        .expect("set MT5_LOGIN")
        .parse()
        .unwrap();
    let seconds: u64 = std::env::var("SOAK_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1860);
    let symbols: Vec<String> = std::env::var("SYMBOLS")
        .unwrap_or_else(|_| "BTCUSD,ETHUSD".into())
        .split(',')
        .map(str::to_string)
        .collect();
    let faults: Vec<(u64, String)> = std::env::var("FAULTS")
        .unwrap_or_else(|_| "300:cut,720:blackhole,1200:cut".into())
        .split(',')
        .filter_map(|f| {
            f.split_once(':')
                .map(|(t, k)| (t.parse().unwrap(), k.to_string()))
        })
        .collect();

    let mode = Arc::new(AtomicU8::new(NORMAL));
    let wire = Arc::new(Wire::default());
    let local = proxy(upstream, mode.clone(), wire.clone());
    let profile = env("MT5_LOGIN_PROFILE");
    let build =
        serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&profile).unwrap())
            .unwrap()["client_build"]
            .as_u64()
            .unwrap() as u16;
    let transport = Arc::new(Mt5NativeTransport::new(
        local,
        login,
        env("MT5_PASSWORD"),
        build,
        profile,
        env("MT5_SERVER"),
    ));

    let start = Instant::now();
    let snap = transport.snapshot().await;
    println!(
        "[{:>5.0}s] first snapshot: {}",
        start.elapsed().as_secs_f64(),
        match &snap {
            Ok(s) => format!(
                "ok, {} symbols specified, server offset {:?} s",
                s.specs.len(),
                s.server_utc_offset_seconds
            ),
            Err(e) => format!("FAILED {e}"),
        }
    );

    let ticks = Arc::new(Mutex::new(BTreeMap::<String, usize>::new()));
    let last_tick = Arc::new(Mutex::new(Instant::now()));
    let gaps = Arc::new(Mutex::new(Vec::<(u64, f64)>::new()));
    let streams = Arc::new(AtomicUsize::new(0));
    {
        let (t, ticks, last_tick, gaps, symbols, streams) = (
            transport.clone(),
            ticks.clone(),
            last_tick.clone(),
            gaps.clone(),
            symbols.clone(),
            streams.clone(),
        );
        tokio::spawn(async move {
            // The engine opens the stream once and keeps it; so does this.
            let mut stream = loop {
                match t.ticks(&symbols).await {
                    Ok(s) => break s,
                    Err(e) => {
                        println!("ticks open failed: {e}");
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                }
            };
            streams.fetch_add(1, Ordering::Relaxed);
            while let Some(q) = stream.next().await {
                let mut last = last_tick.lock().unwrap();
                let gap = last.elapsed().as_secs_f64();
                if gap > 5.0 {
                    gaps.lock().unwrap().push((start.elapsed().as_secs(), gap));
                }
                *last = Instant::now();
                *ticks.lock().unwrap().entry(q.symbol).or_insert(0) += 1;
            }
            println!("tick stream ended");
        });
    }

    let (mut snapshots_ok, mut snapshots_failed, mut history_ok, mut history_failed) = (0, 0, 0, 0);
    let mut errors: BTreeMap<String, usize> = BTreeMap::new();
    let mut fault = faults.into_iter().peekable();
    let mut blackhole_since: Option<u64> = None;
    let mut next_report = 60;
    while start.elapsed() < Duration::from_secs(seconds) {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let now = start.elapsed().as_secs();
        if let Some((at, kind)) = fault.peek().cloned() {
            if now >= at {
                fault.next();
                match kind.as_str() {
                    "cut" => {
                        for (c, s) in wire.open.lock().unwrap().drain(..) {
                            let _ = c.shutdown(Shutdown::Both);
                            let _ = s.shutdown(Shutdown::Both);
                        }
                        println!("[{now:>5}s] FAULT cut: both sockets closed");
                    }
                    _ => {
                        mode.store(BLACKHOLE, Ordering::Relaxed);
                        blackhole_since = Some(now);
                        println!(
                            "[{now:>5}s] FAULT blackhole: forwarding stopped, sockets left open"
                        );
                    }
                }
            }
        }
        if let Some(since) = blackhole_since {
            if mode.load(Ordering::Relaxed) == 0 {
                println!(
                    "[{now:>5}s] a new connection replaced the blackholed one after {} s",
                    now - since
                );
                blackhole_since = None;
            }
        }
        // The engine re-asks every second for a symbol gone quiet.
        let _ = transport.resubscribe(&symbols).await;
        if now % 15 == 0 {
            match transport.snapshot().await {
                Ok(_) => snapshots_ok += 1,
                Err(e) => {
                    snapshots_failed += 1;
                    *errors.entry(e.to_string()).or_insert(0) += 1;
                }
            }
        }
        if now % 300 == 150 {
            let to = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64;
            match transport
                .history(&symbols[0], Timeframe::M5, to - 6 * 3600, to)
                .await
            {
                Ok(b) if !b.is_empty() => history_ok += 1,
                Ok(_) => history_failed += 1,
                Err(e) => {
                    history_failed += 1;
                    *errors.entry(e.to_string()).or_insert(0) += 1;
                }
            }
        }
        if now >= next_report {
            next_report += 60;
            let c = wire.connections.lock().unwrap();
            println!(
                "[{now:>5}s] ticks {:?}; connections {}; snapshots ok {snapshots_ok} failed {snapshots_failed}",
                ticks.lock().unwrap(),
                c.len()
            );
        }
    }
    let c = wire.connections.lock().unwrap();
    println!(
        "---- soak summary after {} s ----",
        start.elapsed().as_secs()
    );
    println!("ticks by symbol: {:?}", ticks.lock().unwrap());
    println!("tick streams opened: {}", streams.load(Ordering::Relaxed));
    println!(
        "gaps over 5 s in the tick stream: {:?}",
        gaps.lock().unwrap()
    );
    println!(
        "proxy connections (1 + reconnects through the proxy): {}",
        c.len()
    );
    for (i, frames) in c.iter().enumerate() {
        println!(
            "  connection {i}: subscribe frames {}, keepalives {}, trade requests {}, all {:?}",
            frames.get(&105).unwrap_or(&0),
            frames.get(&10).unwrap_or(&0),
            frames.get(&108).unwrap_or(&0),
            frames
        );
    }
    println!(
        "snapshots ok {snapshots_ok}, failed {snapshots_failed}; history ok {history_ok}, failed {history_failed}"
    );
    println!("errors seen by callers: {errors:?}");
    drop(c);
    drop(transport);
    tokio::time::sleep(Duration::from_millis(500)).await;
}
