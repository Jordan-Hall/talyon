//! Two real demo accounts in one process, as a phone runs them. Only the first
//! is ever armed or ordered on; the second must see none of it.
//! CHECK_B=sim puts a simulated account second. CHECK_READ_ONLY=1 arms nothing
//! and sends nothing: it is the only mode in which the second may be real.
use std::time::{Duration, Instant};
use talyon_core::{
    engine::{ArmAck, MutateRequest},
    host::HostConfig,
    model::*,
    multi_host::{MultiHost, StartRequest, fingerprint},
    settings::TransportConfig,
};

type R<T> = Result<T, Box<dyn std::error::Error>>;
fn var(k: &str) -> R<String> {
    std::env::var(k).map_err(|_| format!("{k} is not set").into())
}

fn request(root: &std::path::Path, key: &str, suffix: &str) -> R<StartRequest> {
    let cfg = HostConfig {
        engine_id: format!("check-{key}"),
        bind: "127.0.0.1:0".into(),
        token: format!("check-token-{key}"),
        data_dir: root.join(key),
        transport: Some(
            if suffix == "_B" && var("CHECK_B").is_ok_and(|v| v == "sim") {
                TransportConfig::Sim
            } else {
                TransportConfig::Mt5Native {
                    address: var(&format!("MT5_ADDRESS{suffix}"))?,
                    login: var(&format!("MT5_LOGIN{suffix}"))?.parse()?,
                    password: var(&format!("MT5_PASSWORD{suffix}"))?,
                    client_build: 6182,
                    login_profile_path: var(&format!("MT5_LOGIN_PROFILE{suffix}"))?,
                    server: var(&format!("MT5_SERVER{suffix}"))
                        .unwrap_or_else(|_| "VantageMarkets-Demo".into()),
                }
            },
        ),
        fetch_news: false,
        stream_on_demand: true,
        ..Default::default()
    };
    Ok(StartRequest {
        cfg,
        fresh_arm: true,
        fingerprint: fingerprint(key),
    })
}

fn check(ok: bool, what: &str) -> R<()> {
    println!("{} {what}", if ok { "PASS" } else { "FAIL" });
    if ok {
        Ok(())
    } else {
        Err(what.to_string().into())
    }
}

fn main() -> R<()> {
    let orders = var("MT5_DEMO_LOGIN")?;
    let orders = orders.as_str();
    let (sim, read_only) = (
        var("CHECK_B").is_ok_and(|v| v == "sim"),
        var("CHECK_READ_ONLY").is_ok(),
    );
    if var("MT5_LOGIN")? != orders || (!sim && var("MT5_LOGIN_B")? == orders) {
        return Err("orders only on MT5_DEMO_LOGIN, and B must be another account".into());
    }
    let dir = tempfile::tempdir()?;
    let rt = tokio::runtime::Runtime::new()?;
    let host = MultiHost::new();
    host.start("a", request(dir.path(), "a", "")?)?;
    host.start("b", request(dir.path(), "b", "_B")?)?;
    let (a, b) = (
        host.engine("a").ok_or("no a")?,
        host.engine("b").ok_or("no b")?,
    );
    let t = Instant::now();
    while (a.snapshot().is_none() || b.snapshot().is_none())
        && t.elapsed() < Duration::from_secs(120)
    {
        std::thread::sleep(Duration::from_millis(250));
    }
    let (sa, sb) = (
        a.snapshot().ok_or("A never connected")?,
        b.snapshot().ok_or("B never connected")?,
    );
    println!("both connected in {:.1}s", t.elapsed().as_secs_f32());
    check(sa.login != sb.login, "each engine has its own account")?;
    if read_only {
        check(!a.armed() && !b.armed(), "neither is armed")?;
        std::thread::sleep(Duration::from_secs(20));
        rt.block_on(async {
            a.refresh_snapshot().await?;
            b.refresh_snapshot().await
        })?;
        let (na, nb) = (a.snapshot().ok_or("A lost")?, b.snapshot().ok_or("B lost")?);
        check(
            na.login == sa.login && nb.login == sb.login,
            "after 20 s each engine still reads its own account",
        )?;
        host.stop("b");
        rt.block_on(a.refresh_snapshot())?;
        check(
            a.snapshot().is_some_and(|s| s.login == sa.login),
            "stopping B leaves A connected",
        )?;
        host.stop_all();
        println!("ALL PASS (read-only)");
        return Ok(());
    }
    check(
        sa.account_mode.as_deref() == Some("demo")
            && (sim || sb.account_mode.as_deref() == Some("demo")),
        "no real account is here",
    )?;
    let before_b: Vec<u64> = sb.positions.iter().map(|p| p.ticket as u64).collect();
    // An armed engine looks after every position it finds: never start on someone else's.
    check(
        sa.positions.is_empty() && sa.orders.is_empty(),
        "A is empty before the test",
    )?;

    check(!a.armed() && !b.armed(), "nothing arms by itself")?;
    a.arm(&ArmAck {
        warning_read: true,
        real_account: false,
    })?;
    check(a.armed() && !b.armed(), "arming A leaves B disarmed")?;
    let order = |id: &str, command: BrokerCommand| MutateRequest {
        client_mutation_id: format!("two-accounts-{id}-{}", std::process::id()),
        command,
        risk_cash: None,
    };
    let symbol = std::env::var("CHECK_SYMBOL").unwrap_or_else(|_| "EURUSD".into());
    let t = Instant::now();
    a.want_symbols(std::slice::from_ref(&symbol));
    while !a.snapshot().is_some_and(|s| s.quotes.contains_key(&symbol))
        && t.elapsed() < Duration::from_secs(30)
    {
        std::thread::sleep(Duration::from_millis(250));
        rt.block_on(a.refresh_snapshot()).ok();
    }
    let sl = a
        .snapshot()
        .and_then(|s| {
            s.quotes
                .get(&symbol)
                .map(|q| (q.bid * 0.99 * 100.0).round() / 100.0)
        })
        .ok_or("no quote")?;
    let opened = rt.block_on(a.mutate(order(
        "open",
        BrokerCommand::Market {
            symbol,
            side: Side::Buy,
            volume: 0.01,
            sl,
            tp: 0.0,
            comment: "two-account-check".into(),
        },
    )));
    let ticket_of = opened.as_ref().ok().and_then(|r| r.position);
    // From here on the position must be closed whatever fails.
    let result = (|| -> R<()> {
        let r = opened?;
        println!("opened {} {}", r.ok, r.error);
        check(r.ok, "A opened 0.01")?;
        rt.block_on(async {
            a.refresh_snapshot().await?;
            b.refresh_snapshot().await
        })?;
        let now_b: Vec<u64> = b
            .snapshot()
            .ok_or("B lost")?
            .positions
            .iter()
            .map(|p| p.ticket as u64)
            .collect();
        check(now_b == before_b, "B's positions are unchanged")?;
        host.stop("b");
        check(
            a.armed() && host.engine("a").is_some() && host.engine("b").is_none(),
            "stopping B leaves A running and armed",
        )?;
        Ok(())
    })();
    let t = Instant::now();
    let closed = loop {
        rt.block_on(a.refresh_snapshot()).ok();
        let open: Vec<u64> = a
            .snapshot()
            .map(|s| {
                s.positions
                    .iter()
                    .filter(|p| {
                        Some(p.ticket as i64) == ticket_of || p.comment.contains("two-account")
                    })
                    .map(|p| p.ticket as u64)
                    .collect()
            })
            .unwrap_or_default();
        if open.is_empty() && t.elapsed() > Duration::from_secs(5) {
            break true;
        }
        if t.elapsed() > Duration::from_secs(90) {
            println!("STILL OPEN {open:?}");
            break false;
        }
        for (i, ticket) in open.into_iter().enumerate() {
            if let Err(e) = rt.block_on(a.mutate(order(
                &format!("close-{i}-{}", t.elapsed().as_millis()),
                BrokerCommand::ClosePosition {
                    ticket: ticket as _,
                    volume: None,
                },
            ))) {
                println!("close: {e:?}");
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    };
    host.stop_all();
    check(closed, "A's test position is closed")?;
    result?;
    println!("ALL PASS");
    Ok(())
}
