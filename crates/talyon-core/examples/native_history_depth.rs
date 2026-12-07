//! Read-only: how far back the broker's history goes on a DEMO account.
//!
//! 1. Tick history: one XAUUSD day (a weekday) N months ago for each N in
//!    TICK_MONTHS (default 1,6,24), timed. A day with no ticks means the
//!    broker keeps no ticks that far back.
//! 2. Bar history: for each symbol in DEPTH_SYMBOLS (default the eight FX
//!    majors), the oldest month with any bars. MT5 history is kept as minute
//!    bars, so this is also how far D1 goes back.
//!
//! Places, changes and closes nothing. Refuses any account that is not demo.
//!
//!   MT5_ADDRESS MT5_LOGIN MT5_PASSWORD MT5_LOGIN_PROFILE
//!   [TICK_MONTHS=1,6,24] [DEPTH_SYMBOLS=EURUSD,...] [SKIP_TICKS=1] [SKIP_BARS=1]
use broker_wire_session::{
    LoginProfile,
    client::{Client, Config},
};
use std::time::Instant;

const DAY: i64 = 86_400;

fn env(k: &str) -> Result<String, String> {
    std::env::var(k).map_err(|_| format!("set {k}"))
}

/// Broker-clock seconds of the start of the calendar month `months` before
/// the month holding `now`.
fn month_start(now: i64, months_back: i64) -> i64 {
    let (y, m, _) = civil(now.div_euclid(DAY));
    let total = y * 12 + (m - 1) - months_back;
    days_from_civil(total.div_euclid(12), total.rem_euclid(12) + 1, 1) * DAY
}

fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn ymd(seconds: i64) -> String {
    let (y, m, d) = civil(seconds.div_euclid(DAY));
    format!("{y:04}-{m:02}-{d:02}")
}

/// The broker's own name for a symbol (some servers add a suffix).
fn resolve(client: &Client, base: &str) -> Option<String> {
    let names: Vec<&str> = client
        .state
        .symbols
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    names
        .iter()
        .find(|n| **n == base)
        .or_else(|| names.iter().find(|n| n.starts_with(base)))
        .map(|n| n.to_string())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let profile = LoginProfile::from_json(&std::fs::read_to_string(env("MT5_LOGIN_PROFILE")?)?)?;
    let login: u64 = env("MT5_LOGIN")?.parse()?;
    if login == 10_000_002 {
        return Err("refusing the live account".into());
    }
    if profile.account_mode(login)?.to_string() != "demo" {
        return Err("refusing: the profile does not mark this account demo".into());
    }
    let started = Instant::now();
    let mut client = Client::connect(&Config {
        address: env("MT5_ADDRESS")?,
        login,
        password: env("MT5_PASSWORD")?,
        client_build: profile.client_build,
        profile,
    })?;
    println!(
        "connected in {:.1}s, mode {:?}, {} symbols",
        started.elapsed().as_secs_f64(),
        client.account_mode,
        client.state.symbols.len()
    );
    let offset = i64::from(
        client
            .state
            .server_timezone_minutes
            .ok_or("server timezone missing")?,
    ) * 60;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64
        + offset;
    println!("server offset {}s; broker date today {}", offset, ymd(now));

    // BAR_SAMPLE=EURUSD:1996-11,...: the first bars of a month, to see what they are.
    if let Ok(list) = std::env::var("BAR_SAMPLE") {
        for item in list.split(',') {
            let Some((base, month)) = item.split_once(':') else {
                continue;
            };
            let Some(name) = resolve(&client, base) else {
                continue;
            };
            let (y, m): (i64, i64) = (month[..4].parse()?, month[5..7].parse()?);
            let from = days_from_civil(y, m, 1) * DAY;
            let bars = client.bars(&name, from, from + 3 * DAY)?;
            let gaps: Vec<i64> = bars
                .windows(2)
                .map(|w| w[1].time - w[0].time)
                .take(5)
                .collect();
            println!(
                "sample {name} {month}: {} bars in 3 days; gaps {:?}s",
                bars.len(),
                gaps
            );
            for b in bars.iter().take(3) {
                println!(
                    "  {} {:02}:{:02} {:?}",
                    ymd(b.time),
                    b.time.rem_euclid(DAY) / 3600,
                    b.time.rem_euclid(3600) / 60,
                    b
                );
            }
        }
        return Ok(());
    }
    if std::env::var("SKIP_TICKS").is_err() {
        let gold = resolve(&client, "XAUUSD").ok_or("no XAUUSD on this server")?;
        let months: Vec<i64> = std::env::var("TICK_MONTHS")
            .unwrap_or_else(|_| "1,6,24".into())
            .split(',')
            .filter_map(|m| m.trim().parse().ok())
            .collect();
        for back in months {
            // The Wednesday on or after the day `back` months ago.
            let mut day = (now - back * 30 * DAY).div_euclid(DAY);
            while (day + 4).rem_euclid(7) != 3 {
                day += 1;
            }
            let from = day * DAY;
            let t = Instant::now();
            let result = client.ticks(&gold, from * 1000, (from + DAY) * 1000);
            let took = t.elapsed().as_secs_f64();
            match result {
                Ok(ticks) => {
                    let mut spreads: Vec<f64> = ticks
                        .iter()
                        .filter(|t| t.bid > 0.0 && t.ask > 0.0)
                        .map(|t| t.ask - t.bid)
                        .collect();
                    spreads.sort_by(|a, b| a.partial_cmp(b).unwrap());
                    let median = spreads.get(spreads.len() / 2).copied().unwrap_or(f64::NAN);
                    let first = ticks.first().map(|t| t.time_ms / 1000).unwrap_or(0);
                    let last = ticks.last().map(|t| t.time_ms / 1000).unwrap_or(0);
                    println!(
                        "ticks {gold} {} ({back} months back): {} ticks in {took:.1}s; first {:02}:{:02} last {:02}:{:02} broker time; median spread {median:.3}",
                        ymd(from),
                        ticks.len(),
                        first.rem_euclid(DAY) / 3600,
                        first.rem_euclid(3600) / 60,
                        last.rem_euclid(DAY) / 3600,
                        last.rem_euclid(3600) / 60,
                    );
                }
                Err(e) => println!(
                    "ticks {gold} {} ({back} months back): error after {took:.1}s: {e}",
                    ymd(from)
                ),
            }
        }
    }

    if std::env::var("SKIP_BARS").is_err() {
        let symbols: Vec<String> = std::env::var("DEPTH_SYMBOLS")
            .unwrap_or_else(|_| "EURUSD,GBPUSD,USDJPY,AUDUSD,USDCAD,NZDUSD,EURJPY,GBPJPY".into())
            .split(',')
            .map(|s| s.trim().to_string())
            .collect();
        for base in symbols {
            let Some(name) = resolve(&client, &base) else {
                println!("bars {base}: not on this server");
                continue;
            };
            let mut requests = 0usize;
            let mut slowest = 0f64;
            let mut total = 0f64;
            // Whether month `back` months ago has any bars (its first 10 days).
            let mut has = |client: &mut Client,
                           back: i64|
             -> Result<Option<i64>, Box<dyn std::error::Error>> {
                let from = month_start(now, back);
                let t = Instant::now();
                let bars = client.bars(&name, from, from + 10 * DAY);
                let took = t.elapsed().as_secs_f64();
                requests += 1;
                total += took;
                slowest = slowest.max(took);
                match bars {
                    Ok(bars) => Ok(bars.first().map(|b| b.time)),
                    // A month the broker refuses counts as one with no bars.
                    Err(e) => {
                        println!("bars {name} {}: {e}", &ymd(from)[..7]);
                        Ok(None)
                    }
                }
            };
            // Coarse: years back until a miss.
            let mut hit = 0i64;
            let mut miss = None;
            for years in [1i64, 2, 3, 5, 8, 10, 12, 15, 20, 25, 30] {
                if has(&mut client, years * 12)?.is_some() {
                    hit = years * 12;
                } else {
                    miss = Some(years * 12);
                    break;
                }
            }
            // Fine: the oldest month with bars between the last hit and the miss.
            if let Some(mut lo_miss) = miss {
                while lo_miss - hit > 1 {
                    let mid = (hit + lo_miss) / 2;
                    if has(&mut client, mid)?.is_some() {
                        hit = mid
                    } else {
                        lo_miss = mid
                    }
                }
            }
            let oldest = month_start(now, hit);
            let first_bar = has(&mut client, hit)?.unwrap_or(oldest);
            println!(
                "bars {name}: oldest month with bars {} (first bar {}), {:.1} years{}; {requests} requests, {:.1}s total, slowest {slowest:.1}s",
                &ymd(oldest)[..7],
                ymd(first_bar),
                (now - first_bar) as f64 / (365.25 * DAY as f64),
                if miss.is_none() {
                    " or more (30-year probe hit)"
                } else {
                    ""
                },
                total,
            );
        }
    }
    Ok(())
}
