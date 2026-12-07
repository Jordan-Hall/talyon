//! Demo-only: drive a transport through every command the desk sends and check
//! each answer against the broker's own book. Built the way the engine builds
//! it (deal cache included), so what passes here is what the phone runs.
//!
//!   TRANSPORT=webterm|native MT5_LOGIN MT5_PASSWORD MT5_SERVER
//!   native also: MT5_ADDRESS MT5_LOGIN_PROFILE        [ROUNDS=2 SYMBOL=XAUUSD]
//!
//! Places 0.01 lots only, tags everything "gdchk", and removes whatever it
//! placed before it exits.
use std::time::{Duration, Instant};

use futures::StreamExt;
use talyon_core::{model::*, settings::TransportConfig, transport::Transport};

type Res<T> = Result<T, String>;

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_default()
}

async fn book<F: Fn(&AccountSnapshot) -> bool>(
    t: &dyn Transport,
    what: &str,
    ok: F,
) -> Res<AccountSnapshot> {
    let start = Instant::now();
    loop {
        let snap = t
            .snapshot()
            .await
            .map_err(|e| format!("{what}: snapshot: {e}"))?;
        if ok(&snap) {
            return Ok(snap);
        }
        if start.elapsed() > Duration::from_secs(8) {
            return Err(format!("{what}: the broker's book never showed it"));
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

async fn step<T>(
    log: &mut Vec<(String, bool, u128, String)>,
    name: &str,
    f: impl std::future::Future<Output = Res<T>>,
) -> Option<T> {
    let start = Instant::now();
    let out = f.await;
    let ms = start.elapsed().as_millis();
    match out {
        Ok(v) => {
            log.push((name.into(), true, ms, String::new()));
            Some(v)
        }
        Err(e) => {
            log.push((name.into(), false, ms, e));
            None
        }
    }
}

static ARRIVALS: std::sync::Mutex<Vec<i64>> = std::sync::Mutex::new(Vec::new());

async fn round(t: &dyn Transport, sym: &str, log: &mut Vec<(String, bool, u128, String)>) {
    step(log, "price stream (10 s)", async {
        ARRIVALS.lock().unwrap().clear();
        tokio::time::sleep(Duration::from_secs(10)).await;
        let a = ARRIVALS.lock().unwrap().clone();
        let gap = a.windows(2).map(|w| w[1] - w[0]).max().unwrap_or(10_000);
        println!("    {} ticks in 10 s, longest gap {gap} ms", a.len());
        if a.len() < 5 || gap > 5_000 {
            Err(format!("{} ticks, gap {gap} ms", a.len()))
        } else {
            Ok(())
        }
    })
    .await;
    let Some(snap) = step(
        log,
        "snapshot with a quote",
        book(t, "quote", |s| {
            s.quotes.get(sym).is_some_and(|q| q.bid > 0.0)
        }),
    )
    .await
    else {
        return;
    };
    let q = snap.quotes[sym].clone();
    let far = ((q.bid - 30.0) * 100.0).round() / 100.0;
    let pending = BrokerCommand::Pending {
        symbol: sym.into(),
        kind: OrderKind::BuyLimit,
        volume: 0.01,
        price: far,
        sl: far - 10.0,
        tp: far + 10.0,
        stop_limit: 0.0,
        expiry: 0,
        comment: "gdchk pending".into(),
    };
    let id = format!("gdchk-{}", talyon_core::engine::now_ms());
    if std::env::var("SKIP_PENDING").is_err() {
        let order = step(log, "place pending order: ticket returned", async {
        let r = t.send(&pending, &format!("{id}-p")).await.map_err(|e| e.to_string())?;
        match r.order.or(r.position) {
            Some(t) => Ok(t),
            None => {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let s = t.snapshot().await.map_err(|e| e.to_string())?;
                let ours: Vec<_> = s.orders.iter().filter(|o| o.comment.starts_with("gdchk")).map(|o| (o.ticket, o.price)).collect();
                Err(format!("accepted without a ticket (retcode {:?}); gdchk orders in the book 3 s later: {ours:?}; all orders {:?}", r.retcode, s.orders.iter().map(|o| (o.ticket, o.price, o.comment.clone(), o.time_setup)).collect::<Vec<_>>()))
            }
        }
    }).await;
        let Some(order) = order else { return };
        step(
            log,
            "pending order in the book",
            book(t, "order", |s| s.orders.iter().any(|o| o.ticket == order)),
        )
        .await;
        step(log, "modify pending order", async {
            t.send(
                &BrokerCommand::ModifyOrder {
                    ticket: order,
                    price: far - 1.0,
                    sl: far - 12.0,
                    tp: far + 12.0,
                },
                &format!("{id}-pm"),
            )
            .await
            .map_err(|e| e.to_string())?;
            book(t, "modified order", |s| {
                s.orders.iter().any(|o| {
                    o.ticket == order
                        && (o.price - (far - 1.0)).abs() < 0.01
                        && (o.sl - (far - 12.0)).abs() < 0.01
                })
            })
            .await
        })
        .await;
        step(log, "cancel pending order", async {
            t.send(
                &BrokerCommand::CancelOrder { ticket: order },
                &format!("{id}-pc"),
            )
            .await
            .map_err(|e| e.to_string())?;
            book(t, "cancelled order", |s| {
                s.orders.iter().all(|o| o.ticket != order)
            })
            .await
        })
        .await;
    }

    let market = BrokerCommand::Market {
        symbol: sym.into(),
        side: Side::Buy,
        volume: 0.02,
        sl: q.bid - 20.0,
        tp: q.ask + 20.0,
        comment: "gdchk market".into(),
    };
    let pos = step(log, "market order: ticket returned", async {
        let r = t
            .send(&market, &format!("{id}-m"))
            .await
            .map_err(|e| e.to_string())?;
        r.position
            .or(r.order)
            .ok_or_else(|| format!("accepted without a ticket (retcode {:?})", r.retcode))
    })
    .await;
    let Some(pos) = pos else { return };
    step(
        log,
        "position in the book with its stop",
        book(t, "position", |s| {
            s.positions.iter().any(|p| p.ticket == pos && p.sl > 0.0)
        }),
    )
    .await;
    step(log, "modify position stop and target", async {
        let (sl, tp) = (
            ((q.bid - 15.0) * 100.0).round() / 100.0,
            ((q.ask + 15.0) * 100.0).round() / 100.0,
        );
        t.send(
            &BrokerCommand::ModifyPosition {
                ticket: pos,
                sl,
                tp,
            },
            &format!("{id}-mm"),
        )
        .await
        .map_err(|e| e.to_string())?;
        book(t, "modified position", |s| {
            s.positions
                .iter()
                .any(|p| p.ticket == pos && (p.sl - sl).abs() < 0.01 && (p.tp - tp).abs() < 0.01)
        })
        .await
    })
    .await;
    step(log, "profit tracks the price (10 s)", async {
        let mut worst = 0.0f64;
        let mut changes = 0;
        let mut last = f64::NAN;
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let s = t.snapshot().await.map_err(|e| e.to_string())?;
            let (Some(p), Some(q), Some(spec)) = (s.positions.iter().find(|p| p.ticket == pos), s.quotes.get(sym), s.specs.get(sym)) else { continue };
            let ours = (q.bid - p.price_open) / spec.tick_size * spec.tick_value * p.volume;
            worst = worst.max((ours - p.profit).abs());
            if p.profit != last { changes += 1; last = p.profit; }
        }
        println!("    broker profit changed {changes} times in 10 snapshots; worst gap to price-based profit {worst:.2}");
        if worst > 0.5 { Err(format!("profit off the price by {worst:.2}")) } else { Ok(()) }
    }).await;
    step(log, "partial close half", async {
        t.send(
            &BrokerCommand::ClosePosition {
                ticket: pos,
                volume: Some(0.01),
            },
            &format!("{id}-half"),
        )
        .await
        .map_err(|e| e.to_string())?;
        book(t, "half left", |s| {
            s.positions
                .iter()
                .any(|p| p.ticket == pos && (p.volume - 0.01).abs() < 1e-6)
        })
        .await
    })
    .await;
    step(log, "close position", async {
        t.send(
            &BrokerCommand::ClosePosition {
                ticket: pos,
                volume: None,
            },
            &format!("{id}-mc"),
        )
        .await
        .map_err(|e| e.to_string())?;
        book(t, "closed position", |s| {
            s.positions.iter().all(|p| p.ticket != pos)
        })
        .await
    })
    .await;
    step(log, "closing deal in history", async {
        let start = Instant::now();
        loop {
            let now = talyon_core::engine::now_ms() / 1000;
            let deals = t
                .deals(now - 86_400, now + 60)
                .await
                .map_err(|e| e.to_string())?;
            if deals
                .iter()
                .any(|d| d.position_id == pos && d.entry != DealEntry::In)
            {
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(150) {
                return Err(format!("{} deals, none closing {pos}", deals.len()));
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    })
    .await;
}

async fn clean(t: &dyn Transport) {
    let Ok(s) = t.snapshot().await else { return };
    for o in s.orders.iter().filter(|o| o.comment.starts_with("gdchk")) {
        let _ = t
            .send(
                &BrokerCommand::CancelOrder { ticket: o.ticket },
                &format!("gdchk-clean-{}", o.ticket),
            )
            .await;
    }
    for p in s
        .positions
        .iter()
        .filter(|p| p.comment.starts_with("gdchk"))
    {
        let _ = t
            .send(
                &BrokerCommand::ClosePosition {
                    ticket: p.ticket,
                    volume: None,
                },
                &format!("gdchk-clean-{}", p.ticket),
            )
            .await;
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let sym = std::env::var("SYMBOL").unwrap_or_else(|_| "XAUUSD".into());
    let login: u64 = env("MT5_LOGIN").parse().expect("MT5_LOGIN");
    let cfg = match env("TRANSPORT").as_str() {
        "native" => TransportConfig::Mt5Native {
            address: env("MT5_ADDRESS"),
            login,
            password: env("MT5_PASSWORD"),
            client_build: 6182,
            login_profile_path: env("MT5_LOGIN_PROFILE"),
            server: env("MT5_SERVER"),
        },
        "webterm" => TransportConfig::WebTerm {
            login,
            password: env("MT5_PASSWORD"),
            server: env("MT5_SERVER"),
        },
        other => panic!("TRANSPORT=webterm|native, not {other:?}"),
    };
    let t = talyon_core::host::build_transport(&cfg, std::slice::from_ref(&sym))
        .expect("supported broker transport");
    let mut ticks = t.ticks(std::slice::from_ref(&sym)).await.ok();
    tokio::spawn(async move {
        if let Some(s) = ticks.as_mut() {
            while s.next().await.is_some() {
                ARRIVALS.lock().unwrap().push(talyon_core::engine::now_ms());
            }
        }
    });
    if !env("CANCEL").is_empty() || !env("LIST").is_empty() || !env("CLOSE").is_empty() {
        let _ = book(t.as_ref(), "ready", |s| {
            s.quotes.get(&sym).is_some_and(|q| q.bid > 0.0)
        })
        .await;
    }
    if !env("CANCEL").is_empty() {
        for ticket in env("CANCEL")
            .split(',')
            .filter_map(|x| x.trim().parse::<i64>().ok())
        {
            println!(
                "cancel {ticket}: {:?}",
                t.send(
                    &BrokerCommand::CancelOrder { ticket },
                    &format!("gdchk-cancel-{ticket}-{}", talyon_core::engine::now_ms())
                )
                .await
            );
        }
    }
    if !env("DEALS").is_empty() {
        let raw: Box<dyn Transport> =
            Box::new(talyon_core::transport::mt5_native::Mt5NativeTransport::new(
                env("MT5_ADDRESS"),
                login,
                env("MT5_PASSWORD"),
                6182,
                env("MT5_LOGIN_PROFILE"),
                env("MT5_SERVER"),
            ));
        for days in [1i64, 7, 35, 1] {
            let now = talyon_core::engine::now_ms() / 1000;
            let t0 = Instant::now();
            let r = raw.deals(now - days * 86_400, now + 60).await;
            println!(
                "raw native deals {days}d: {:?} in {} ms",
                r.map(|d| d.len()),
                t0.elapsed().as_millis()
            );
        }
        return;
    }
    if !env("CLOSE").is_empty() {
        for ticket in env("CLOSE")
            .split(',')
            .filter_map(|x| x.trim().parse::<i64>().ok())
        {
            println!(
                "close {ticket}: {:?}",
                t.send(
                    &BrokerCommand::ClosePosition {
                        ticket,
                        volume: None
                    },
                    &format!("gdchk-close-{ticket}-{}", talyon_core::engine::now_ms())
                )
                .await
            );
        }
    }
    if !env("FIND_TAG").is_empty() {
        let now = talyon_core::engine::now_ms() / 1000;
        let deals = t.deals(now - 2 * 86_400, now + 60).await.expect("deals");
        let hits: Vec<_> = deals
            .iter()
            .filter(|d| d.comment.contains(&env("FIND_TAG")))
            .collect();
        println!(
            "found {} of {} deals tagged {}",
            hits.len(),
            deals.len(),
            env("FIND_TAG")
        );
        for d in hits {
            println!(
                "deal {} {:?} {:?} {} @ {} profit {} {:?} time {}",
                d.ticket, d.side, d.entry, d.volume, d.price, d.profit, d.comment, d.time
            );
        }
        return;
    }
    if !env("LIST").is_empty() {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let s = t.snapshot().await.expect("snapshot");
        if let Some(q) = s.quotes.get(&sym) {
            println!(
                "quote {} bid {} ask {} age {} ms",
                sym,
                q.bid,
                q.ask,
                talyon_core::engine::now_ms() - q.time_ms
            );
        }
        for o in &s.orders {
            println!(
                "order {} {:?} {} @ {} sl {} tp {} {:?} setup {}",
                o.ticket, o.kind, o.volume, o.price, o.sl, o.tp, o.comment, o.time_setup
            );
        }
        for p in &s.positions {
            println!(
                "position {} {:?} {} @ {} sl {} tp {} {:?}",
                p.ticket, p.side, p.volume, p.price_open, p.sl, p.tp, p.comment
            );
        }
        return;
    }
    let rounds: usize = env("ROUNDS").parse().unwrap_or(2);
    let mut failed = 0;
    for n in 1..=rounds {
        let mut log = Vec::new();
        round(t.as_ref(), &sym, &mut log).await;
        clean(t.as_ref()).await;
        for (name, ok, ms, why) in &log {
            println!(
                "{} round {n} {:<38} {:>6} ms {}",
                if *ok { "PASS" } else { "FAIL" },
                name,
                ms,
                why
            );
            failed += usize::from(!ok);
        }
    }
    println!("{} failures", failed);
    std::process::exit(i32::from(failed > 0));
}
