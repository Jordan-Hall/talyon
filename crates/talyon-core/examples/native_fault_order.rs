//! Demo-only: an order whose answer never arrives. A local proxy forwards
//! the first trade request to the broker and then cuts the connection before
//! the reply, as a network drop at the worst moment would. The test then
//! reconnects and checks what the desk would rely on to reconcile: the order
//! is either there exactly once, found by the tag in its comment, or not at
//! all, and the send came back as a failure (never as a success or as a clean
//! "rejected"). Runs a far limit order (cannot fill) and a 0.01 market order,
//! cleans up both, and needs an EMPTY demo account named twice.
//!
//!   MT5_ADDRESS MT5_LOGIN MT5_PASSWORD MT5_LOGIN_PROFILE MT5_SERVER
//!   MT5_DEMO_TEST_LOGIN  [SYMBOL=BTCUSD]
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::StreamExt;
use talyon_core::{
    model::*,
    transport::{Transport, mt5_native::Mt5NativeTransport},
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;
const TRADE_REQUEST: u8 = 108;

/// Client to broker. With `cut` armed, the first trade request is sent on
/// and then both sockets are closed before anything comes back.
fn pump_client(mut from: TcpStream, mut to: TcpStream, back: TcpStream, cut: Arc<AtomicBool>) {
    let mut buf = vec![0u8; 64 * 1024];
    let mut pending: Vec<u8> = Vec::new();
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        pending.extend_from_slice(&buf[..n]);
        let mut trade = false;
        while pending.len() >= 9 {
            let size = i32::from_le_bytes(pending[1..5].try_into().unwrap()).max(0) as usize;
            if pending.len() < 9 + size {
                break;
            }
            trade |= pending[0] == TRADE_REQUEST;
            pending.drain(..9 + size);
        }
        if to.write_all(&buf[..n]).is_err() {
            break;
        }
        if trade && cut.swap(false, Ordering::SeqCst) {
            let _ = to.flush();
            for s in [&from, &to, &back] {
                let _ = s.shutdown(Shutdown::Both);
            }
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Both);
}

fn pump_server(mut from: TcpStream, mut to: TcpStream) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if to.write_all(&buf[..n]).is_err() {
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Both);
}

fn proxy(upstream: &str, cut: Arc<AtomicBool>) -> String {
    use std::net::ToSocketAddrs;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let targets: Vec<_> = upstream
        .split(',')
        .flat_map(|a| a.trim().to_socket_addrs().ok())
        .flatten()
        .collect();
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let Ok(client) = client else { continue };
            let Some(server) = targets
                .iter()
                .find_map(|t| TcpStream::connect_timeout(t, Duration::from_secs(3)).ok())
            else {
                let _ = client.shutdown(Shutdown::Both);
                continue;
            };
            let (c2, s2, c3) = (
                client.try_clone().unwrap(),
                server.try_clone().unwrap(),
                client.try_clone().unwrap(),
            );
            let cut = cut.clone();
            std::thread::spawn(move || pump_client(client, server, c3, cut));
            std::thread::spawn(move || pump_server(s2, c2));
        }
    });
    address
}

/// The test's orders and positions still at the broker, by their tag.
async fn tagged(t: &Mt5NativeTransport, tag: &str) -> Res<(Vec<i64>, Vec<i64>)> {
    let s = t.snapshot().await?;
    Ok((
        s.orders
            .iter()
            .filter(|o| o.comment.contains(tag))
            .map(|o| o.ticket)
            .collect(),
        s.positions
            .iter()
            .filter(|p| p.comment.contains(tag))
            .map(|p| p.ticket)
            .collect(),
    ))
}

/// Waits until the transport answers again after the cut, then until the
/// broker's view of `tag` has settled (the same twice running).
async fn settled(t: &Mt5NativeTransport, tag: &str) -> Res<((Vec<i64>, Vec<i64>), f64)> {
    let started = Instant::now();
    let mut last = None;
    while started.elapsed() < Duration::from_secs(90) {
        if let Ok(now) = tagged(t, tag).await {
            if last.as_ref() == Some(&now) {
                return Ok((now, started.elapsed().as_secs_f64()));
            }
            last = Some(now);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Err("the broker's view never settled after the cut".into())
}

#[tokio::main]
async fn main() -> Res<()> {
    let login: u64 = std::env::var("MT5_LOGIN")?.parse()?;
    if std::env::var("MT5_DEMO_TEST_LOGIN")?.parse::<u64>()? != login {
        return Err("explicit demo opt-in required".into());
    }
    let symbol = std::env::var("SYMBOL").unwrap_or_else(|_| "BTCUSD".into());
    let cut = Arc::new(AtomicBool::new(false));
    let t = Mt5NativeTransport::new(
        proxy(&std::env::var("MT5_ADDRESS")?, cut.clone()),
        login,
        std::env::var("MT5_PASSWORD")?,
        6182,
        std::env::var("MT5_LOGIN_PROFILE")?,
        std::env::var("MT5_SERVER")?,
    );
    let mut ticks = t.ticks(&[symbol.clone()]).await?;
    let price = tokio::time::timeout(Duration::from_secs(30), ticks.next())
        .await?
        .ok_or("no quotes")?
        .bid;
    let start = t.snapshot().await?;
    if start.account_mode.as_deref() != Some("demo")
        || !start.positions.is_empty()
        || !start.orders.is_empty()
    {
        return Err("requires an empty demo account".into());
    }

    let cases = [
        (
            "limit",
            "fault-limit",
            BrokerCommand::Pending {
                symbol: symbol.clone(),
                kind: OrderKind::BuyLimit,
                volume: 0.01,
                price: ((price * 0.5) * 100.0).round() / 100.0,
                sl: 0.0,
                tp: 0.0,
                stop_limit: 0.0,
                expiry: 0,
                comment: "fault-limit".into(),
            },
        ),
        (
            "market",
            "fault-market",
            BrokerCommand::Market {
                symbol: symbol.clone(),
                side: Side::Buy,
                volume: 0.01,
                sl: 0.0,
                tp: 0.0,
                comment: "fault-market".into(),
            },
        ),
    ];
    let mut failed = false;
    for (name, tag, command) in cases {
        cut.store(true, Ordering::SeqCst);
        let sent = t.send(&command, &format!("fault-{name}")).await;
        let answer = match &sent {
            Ok(r) if r.ok => "SUCCESS (wrong: the reply was cut)".to_string(),
            Ok(r) => format!("rejected, retcode {:?}: {}", r.retcode, r.error),
            Err(e) => format!("failed: {e}"),
        };
        let ((orders, positions), after) = settled(&t, tag).await?;
        let found = orders.len() + positions.len();
        println!("{name:6} send answered: {answer}");
        println!(
            "{name:6} after the cut: {} order(s), {} position(s) with its tag, settled in {after:.1} s",
            orders.len(),
            positions.len()
        );
        if found > 1
            || matches!(&sent, Ok(r) if r.ok)
            || (matches!(&sent, Ok(r) if !r.ok) && found == 1)
        {
            failed = true;
            println!(
                "{name:6} FAIL: a duplicate, a false success, or a false rejection of an order that exists"
            );
        }
        for ticket in orders {
            t.send(
                &BrokerCommand::CancelOrder { ticket },
                &format!("fault-clean-{ticket}"),
            )
            .await?;
        }
        for ticket in positions {
            t.send(
                &BrokerCommand::ClosePosition {
                    ticket,
                    volume: None,
                },
                &format!("fault-clean-{ticket}"),
            )
            .await?;
        }
    }
    let end = t.snapshot().await?;
    if !end.positions.is_empty() || !end.orders.is_empty() {
        return Err("test exposure remains on the demo account; check it".into());
    }
    println!(
        "{}",
        if failed {
            "FAIL"
        } else {
            "PASS: no duplicate, no false answer, account left empty"
        }
    );
    Ok(())
}
