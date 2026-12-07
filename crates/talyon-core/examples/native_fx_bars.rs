//! Read-only, demo 10000001 only: the FX majors' daily candles and symbol
//! terms, for the library's daily FX tests (backtest v2, S1 to S3).
//!
//! - Bars: each symbol's history a year a request (the broker answers in
//!   minute bars, and daily bars only before its minute history starts),
//!   built into broker-day D1 candles as they arrive and written to
//!   OUT_DIR/bars/<sym>_d1_broker_time.csv, the format gd-library reads:
//!   `time_broker,open,high,low,close,tick_volume,spread` (spread: the
//!   median of the day's minute spreads, in points). The broker day still
//!   open is left out.
//! - Terms: OUT_DIR/fx_symbol_specs.json, with digits, point, tick size and
//!   value, contract size and the swap (mode, long, short, triple day).
//! - DEALS=1 instead lists the account's closed deals that carried swap, to
//!   check the swap figures against what the broker actually charged.
//!
//! Places, changes and closes nothing. Refuses any account but the demo.
//!
//!   MT5_ADDRESS MT5_LOGIN MT5_PASSWORD MT5_LOGIN_PROFILE OUT_DIR
//!   [SYMBOLS=EURUSD,...] [FROM=EURUSD:1999,...] [SKIP_BARS=1] [DEALS=1]
//!
//! The swap is MT5's own (`mt5_native::records::Symbol`): `swap_3day`
//! counts from 0 = Sunday. tick_value is in the profit currency where the
//! broker leaves it at 0 (`tick_value_in_profit_currency`).
use broker_wire_session::{
    LoginProfile,
    client::{Client, Config},
};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Instant;

const DAY: i64 = 86_400;
const MAJORS: &str = "EURUSD,GBPUSD,USDJPY,AUDUSD,USDCAD,NZDUSD,EURJPY,GBPJPY";

fn env(k: &str) -> Result<String, String> {
    std::env::var(k).map_err(|_| format!("set {k}"))
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn year_of(seconds: i64) -> i64 {
    let mut y = 1970 + seconds.div_euclid(DAY) / 366;
    while days_from_civil(y + 1, 1, 1) * DAY <= seconds {
        y += 1;
    }
    y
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

#[derive(Clone)]
struct Day {
    time: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: u64,
    spreads: Vec<i32>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let profile = LoginProfile::from_json(&std::fs::read_to_string(env("MT5_LOGIN_PROFILE")?)?)?;
    let login: u64 = env("MT5_LOGIN")?.parse()?;
    if login != env("MT5_DEMO_LOGIN")?.parse::<u64>()? {
        return Err("refusing: this reads only from MT5_DEMO_LOGIN".into());
    }
    if profile.account_mode(login)?.to_string() != "demo" {
        return Err("refusing: the profile does not mark this account demo".into());
    }
    let out = std::path::PathBuf::from(env("OUT_DIR")?);
    std::fs::create_dir_all(out.join("bars"))?;
    let started = Instant::now();
    let mut client = Client::connect(&Config {
        address: env("MT5_ADDRESS")?,
        login,
        password: env("MT5_PASSWORD")?,
        client_build: profile.client_build,
        profile,
    })?;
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
    println!(
        "connected in {:.1}s, {} symbols, server offset {}s",
        started.elapsed().as_secs_f64(),
        client.state.symbols.len(),
        offset
    );
    let symbols: Vec<String> = std::env::var("SYMBOLS")
        .unwrap_or_else(|_| MAJORS.into())
        .split(',')
        .map(|s| s.trim().to_string())
        .collect();

    if std::env::var("DEALS").is_ok() {
        // Closed deals over the last two years that carried swap, with the
        // position's open and close times so the nights can be counted.
        let deals = client.deals(now - 730 * DAY, now + DAY)?;
        let mut opened: BTreeMap<u64, i64> = BTreeMap::new();
        for d in &deals {
            if d.entry == 0 {
                opened.insert(d.position, d.time);
            }
        }
        let mut text = String::from("symbol,position,kind,opened_broker,closed_broker,lots,swap\n");
        for d in deals.iter().filter(|d| d.swap != 0.0) {
            let _ = writeln!(
                text,
                "{},{},{},{},{},{},{}",
                d.symbol,
                d.position,
                d.kind,
                opened.get(&d.position).copied().unwrap_or(0),
                d.time,
                d.volume as f64 / 1e8,
                d.swap
            );
        }
        std::fs::write(out.join("swap_deals.csv"), &text)?;
        println!(
            "{} deals, {} with swap, written to swap_deals.csv",
            deals.len(),
            text.lines().count() - 1
        );
        return Ok(());
    }

    let mut specs = Vec::new();
    for base in &symbols {
        let Some(name) = resolve(&client, base) else {
            println!("{base}: not on this server");
            continue;
        };
        let s = client.symbol(&name)?.clone();
        // The record leaves tick size and value at 0 for these: a tick is a
        // point, worth a point of the contract in the profit currency.
        let tick_size = if s.tick_size > 0.0 {
            s.tick_size
        } else {
            s.point
        };
        let tick_value_quote = tick_size * s.contract_size;
        specs.push(serde_json::json!({
            "symbol": base, "broker_name": name, "digits": s.digits, "point": s.point,
            "tick_size": tick_size, "tick_value": s.tick_value, "tick_value_in_profit_currency": tick_value_quote,
            "contract_size": s.contract_size, "base_currency": s.base_currency, "profit_currency": s.profit_currency,
            "swap_mode": s.swap_mode, "swap_long": s.swap_long, "swap_short": s.swap_short,
            "swap_3day": s.triple_swap_day(), "swap_rates": s.swap_rates, "swap_year_days": s.swap_year_days,
        }));
    }
    std::fs::write(
        out.join("fx_symbol_specs.json"),
        serde_json::to_string_pretty(&specs)? + "\n",
    )?;
    println!("terms of {} symbols written", specs.len());
    if std::env::var("SKIP_BARS").is_ok() {
        return Ok(());
    }

    let from_year: BTreeMap<String, i64> = std::env::var("FROM")
        .unwrap_or_else(|_| "EURUSD:1999".into())
        .split(',')
        .filter_map(|kv| {
            kv.split_once(':')
                .and_then(|(k, v)| Some((k.trim().to_string(), v.trim().parse().ok()?)))
        })
        .collect();
    let today = now.div_euclid(DAY) * DAY;
    for base in &symbols {
        let Some(name) = resolve(&client, base) else {
            continue;
        };
        let first = *from_year.get(base).unwrap_or(&1996);
        let t = Instant::now();
        let mut days: BTreeMap<i64, Day> = BTreeMap::new();
        let mut requests = 0;
        for y in first..=year_of(now) {
            let (from, to) = (
                days_from_civil(y, 1, 1) * DAY,
                (days_from_civil(y + 1, 1, 1) * DAY).min(today),
            );
            if from >= to {
                break;
            }
            requests += 1;
            let bars = match client.bars(&name, from, to) {
                Ok(b) => b,
                Err(e) => {
                    println!("{name} {y}: {e}");
                    continue;
                }
            };
            for b in bars {
                if ![b.open, b.high, b.low, b.close]
                    .iter()
                    .all(|v| v.is_finite() && *v > 0.0)
                {
                    continue;
                }
                let start = b.time.div_euclid(DAY) * DAY;
                let d = days.entry(start).or_insert_with(|| Day {
                    time: start,
                    open: b.open,
                    high: b.high,
                    low: b.low,
                    close: b.close,
                    volume: 0,
                    spreads: Vec::new(),
                });
                d.high = d.high.max(b.high);
                d.low = d.low.min(b.low);
                d.close = b.close;
                d.volume += b.tick_volume;
                d.spreads.push(b.spread);
            }
        }
        let mut text = String::from("time_broker,open,high,low,close,tick_volume,spread\n");
        for d in days.values_mut() {
            d.spreads.sort_unstable();
            let spread = d.spreads.get(d.spreads.len() / 2).copied().unwrap_or(0);
            let _ = writeln!(
                text,
                "{},{},{},{},{},{},{}",
                d.time, d.open, d.high, d.low, d.close, d.volume, spread
            );
        }
        let path = out
            .join("bars")
            .join(format!("{}_d1_broker_time.csv", base.to_ascii_lowercase()));
        std::fs::write(&path, &text)?;
        let first_day = days.keys().next().copied().unwrap_or(0);
        println!(
            "{name}: {} daily candles from {} ({} requests, {:.0}s)",
            days.len(),
            year_of(first_day),
            requests,
            t.elapsed().as_secs_f64()
        );
    }
    Ok(())
}
