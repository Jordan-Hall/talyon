//! The real-tick store and long tick replays, for the server or a PC.
//!
//!     gd-ticks info   --store DIR --symbol XAUUSD
//!     gd-ticks fill   --store DIR --symbol XAUUSD --days 30          (built with --features mt5-native-transport)
//!     gd-ticks replay --store DIR --symbol XAUUSD --strategy ID --tf H1 [--bars BARS.csv]
//!                     [--m1 M1.csv] [--offset SECONDS] [--spread PRICE] [--from YYYY-MM-DD] [--to YYYY-MM-DD]
//!
//! Without --bars the candles are built from the held ticks' bids (broker
//! days --from up to --to, or every day held).
//!
//! One job at a time: each takes `DIR/.gd-ticks.lock` and refuses to start
//! while another holds it. `--max-mb N` (default 2048) ends the job when its
//! resident memory passes N MB (Linux; read from /proc). On the shared server
//! also run it under a hard cap and low priority, for example
//!
//!     systemd-run --user --scope -p MemoryMax=2G -p CPUQuota=100% nice -n 19 gd-ticks replay ...
//!     docker run --rm --memory 2g --cpus 1 -v /data/ticks:/ticks IMAGE gd-ticks replay --store /ticks ...
//!
//! Replays read the store a day at a time (a busy gold day is about half a
//! million ticks, 12 MB in memory), so a run of months stays small.
//!
//! `fill` connects on its own native client (never the desk's), from
//! MT5_ADDRESS, MT5_LOGIN, MT5_PASSWORD and MT5_LOGIN_PROFILE, and refuses an
//! account the profile does not mark demo. It only reads history. Ticks are
//! stored on the broker's clock, New York + 7 hours, and a replay follows its
//! summer time; `--offset` fixes it instead, for candles that were converted
//! with one offset (as the engine does).
//!
//! `--strategies FILE` runs a JSON list of whole strategies instead, one line of
//! JSON each with its walk-forward (`--trials` names how many were tried);
//! `--costs 1` charges the market's default swap.
//!
//! A day made of trades has a price and no spread. Replaying one needs the
//! spread named with `--spread` (price units): none is ever made up. Money in
//! the result is in `--account-currency` (default USD): a market quoted in
//! another currency (USDJPY in yen) is converted at the real rate of each
//! trade's entry and exit, from H1 closes of the conversion pair held in the
//! same store (USDJPY, USDCAD, EURUSD...). When no such pair is held the
//! replay stops with an error; `--no-convert 1` keeps the money in the quote
//! currency instead. No rate is ever assumed. No swap or commission is
//! charged.
//!
//! `gd-ticks portfolio --store DIR --legs FILE.json` merges many legs'
//! replays into one account; see [`portfolio`] for the file.
//!
//! BARS.csv and M1.csv: `time,open,high,low,close[,volume]`, time in UTC unix
//! seconds, a header line, oldest first. Prints the backtest as JSON, with the
//! archive's source and the spread it was charged.
use std::collections::HashMap;
use std::path::Path;
use talyon_core::markup::{self, config::MarkupConfig, ranker::Ranker};
use talyon_core::model::{Bar, SymbolSpec};
use talyon_core::rules::dst::{BrokerZone, server_offset_at};
use talyon_core::rules::ticks::{self, JobLock, StoredTicks, TickStore};

fn main() {
    if let Err(e) = run() {
        eprintln!("gd-ticks: {e}");
        std::process::exit(1);
    }
}

fn args() -> (String, HashMap<String, String>) {
    let mut it = std::env::args().skip(1);
    let cmd = it.next().unwrap_or_default();
    let mut map = HashMap::new();
    let rest: Vec<String> = it.collect();
    let mut i = 0;
    while i < rest.len() {
        if let Some(k) = rest[i].strip_prefix("--") {
            let v = rest.get(i + 1).filter(|v| !v.starts_with("--")).cloned();
            i += if v.is_some() { 2 } else { 1 };
            map.insert(k.to_string(), v.unwrap_or_default());
        } else {
            i += 1;
        }
    }
    (cmd, map)
}

fn need<'a>(a: &'a HashMap<String, String>, k: &str) -> Result<&'a str, String> {
    a.get(k)
        .map(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("--{k} is needed"))
}

fn memory_check(max_mb: u64) -> impl Fn() -> Result<(), String> {
    move || match ticks::resident_mb() {
        Some(mb) if mb > max_mb => Err(format!("memory {mb} MB passed --max-mb {max_mb}; stopped")),
        _ => Ok(()),
    }
}

fn run() -> Result<(), String> {
    let (cmd, a) = args();
    let store = TickStore::new(need(&a, "store")?);
    let max_mb: u64 = a.get("max-mb").and_then(|v| v.parse().ok()).unwrap_or(2048);
    if cmd == "portfolio" {
        let _lock = JobLock::take(store.root(), "portfolio")?;
        return portfolio(&a, store, max_mb);
    }
    let symbol = need(&a, "symbol")?.to_string();
    match cmd.as_str() {
        "info" => {
            let days = store.days(&symbol);
            let bytes: u64 = days
                .iter()
                .filter_map(|d| std::fs::metadata(store.day_path(&symbol, *d)).ok())
                .map(|m| m.len())
                .sum();
            match (days.first(), days.last()) {
                (Some(f), Some(l)) => println!(
                    "{symbol}: {} days, {} to {}, {:.1} MB",
                    days.len(),
                    ticks::day_name(*f),
                    ticks::day_name(*l),
                    bytes as f64 / 1e6
                ),
                _ => println!("{symbol}: no days held"),
            }
            Ok(())
        }
        "fill" => {
            let _lock = JobLock::take(store.root(), "fill")?;
            fill(&a, &store, &symbol, max_mb)
        }
        "replay" => {
            let _lock = JobLock::take(store.root(), "replay")?;
            replay(&a, store, &symbol, max_mb)
        }
        "export-bars" => {
            let tf = need(&a, "tf")?;
            let out_path = need(&a, "out")?;
            let zone = BrokerZone::NewYorkServer;
            let bars = bars_from_store(&store, &symbol, tf, zone, &a)?;
            let mut file = std::io::BufWriter::new(
                std::fs::File::create(out_path).map_err(|e| format!("{out_path}: {e}"))?,
            );
            use std::io::Write;
            writeln!(file, "timestamp,open,high,low,close,tick_volume")
                .map_err(|e| e.to_string())?;
            for b in &bars {
                writeln!(
                    file,
                    "{},{:.5},{:.5},{:.5},{:.5},{:.1}",
                    b.time, b.open, b.high, b.low, b.close, b.volume
                )
                .map_err(|e| e.to_string())?;
            }
            println!("exported {} {} bars to {out_path}", bars.len(), symbol);
            Ok(())
        }
        "export-m1" => {
            let out_path = need(&a, "out")?;
            let n = export_m1(&store, &symbol, BrokerZone::NewYorkServer, &a, out_path)?;
            println!("exported {n} {symbol} minutes to {out_path}");
            Ok(())
        }
        _ => Err(
            "usage: talyon-ticks info|fill|replay|portfolio|export-bars|export-m1 --store DIR ... (see the source header)"
                .into(),
        ),
    }
}

#[cfg(feature = "mt5-native-transport")]
fn fill(
    a: &HashMap<String, String>,
    store: &TickStore,
    symbol: &str,
    max_mb: u64,
) -> Result<(), String> {
    use broker_wire_session::{
        LoginProfile,
        client::{Client, Config},
    };
    let env = |k: &str| std::env::var(k).map_err(|_| format!("set {k}"));
    let days: i64 = need(a, "days")?.parse().map_err(|_| "--days is a number")?;
    let profile = LoginProfile::from_json(
        &std::fs::read_to_string(env("MT5_LOGIN_PROFILE")?).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let login: u64 = env("MT5_LOGIN")?
        .parse()
        .map_err(|_| "MT5_LOGIN is a number")?;
    if profile
        .account_mode(login)
        .map_err(|e| e.to_string())?
        .to_string()
        != "demo"
    {
        return Err("refusing: the profile does not mark this account demo".into());
    }
    let mut client = Client::connect(&Config {
        address: env("MT5_ADDRESS")?,
        login,
        password: env("MT5_PASSWORD")?,
        client_build: profile.client_build,
        profile,
    })
    .map_err(|e| e.to_string())?;
    let offset = i64::from(
        client
            .state
            .server_timezone_minutes
            .ok_or("server timezone missing")?,
    ) * 60;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs() as i64;
    let today = (now + offset).div_euclid(86_400);
    let name = client
        .state
        .symbols
        .iter()
        .map(|s| s.name.clone())
        .find(|n| n == symbol)
        .or_else(|| {
            client
                .state
                .symbols
                .iter()
                .map(|s| s.name.clone())
                .find(|n| n.starts_with(symbol))
        })
        .ok_or_else(|| format!("{symbol} is not on this server"))?;
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mem = memory_check(max_mb);
    let started = std::time::Instant::now();
    let report = talyon_core::rules::tick_fill::fill(
        &mut client,
        store,
        &name,
        today - days,
        today,
        &stop,
        |r| {
            eprintln!(
                "{:.0}s: {} answers, {} days written, oldest {}",
                started.elapsed().as_secs_f64(),
                r.answers,
                r.days_written,
                r.oldest.map(ticks::day_name).unwrap_or_default()
            );
            mem()
        },
    )?;
    println!(
        "{name}: {} days written ({} ticks, {:.1} MB) from {} answers in {:.0}s{}",
        report.days_written,
        report.ticks_written,
        report.bytes_written as f64 / 1e6,
        report.answers,
        started.elapsed().as_secs_f64(),
        if report.ran_out {
            "; the broker holds no older ticks"
        } else {
            ""
        }
    );
    Ok(())
}

#[cfg(not(feature = "mt5-native-transport"))]
fn fill(_: &HashMap<String, String>, _: &TickStore, _: &str, _: u64) -> Result<(), String> {
    Err("fill needs a build with --features mt5-native-transport".into())
}

fn read_bars(path: &Path) -> Result<Vec<Bar>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let f: Vec<f64> = line
            .split(',')
            .map(|v| v.trim().parse::<f64>())
            .collect::<Result<_, _>>()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if f.len() < 5 {
            continue;
        }
        out.push(Bar {
            time: f[0] as i64,
            open: f[1],
            high: f[2],
            low: f[3],
            close: f[4],
            volume: f.get(5).copied().unwrap_or(0.0),
        });
    }
    Ok(out)
}

/// The candles of the held days from --from to --to, built from their bids
/// a day at a time.
fn bars_from_store(
    store: &TickStore,
    symbol: &str,
    tf: &str,
    zone: BrokerZone,
    a: &HashMap<String, String>,
) -> Result<Vec<Bar>, String> {
    let seconds = talyon_core::candles::Timeframe::parse(tf)
        .map(|t| t.seconds())
        .ok_or_else(|| format!("timeframe {tf} unknown"))?;
    let days = store.days(symbol);
    let first = a
        .get("from")
        .and_then(|d| ticks::parse_day(d))
        .or(days.first().copied())
        .ok_or("no days held")?;
    let last = a
        .get("to")
        .and_then(|d| ticks::parse_day(d))
        .or(days.last().map(|d| d + 1))
        .ok_or("no days held")?;
    let mut out: Vec<Bar> = Vec::new();
    for day in days.into_iter().filter(|d| *d >= first && *d < last) {
        let held = store.load_day(symbol, day)?.unwrap_or_default();
        // The day's own offset; a summer-time change falls in a closed weekend for every
        // market but crypto, whose one change day is read on its starting offset.
        let offset = broker_offset(day * 86_400, zone);
        let utc: Vec<ticks::Tick> = held
            .iter()
            .map(|t| ticks::Tick {
                time_ms: t.time_ms - offset * 1000,
                ..*t
            })
            .collect();
        for b in ticks::bars_from_ticks(&utc, seconds, offset) {
            match out.last_mut() {
                Some(l) if l.time == b.time => {
                    l.high = l.high.max(b.high);
                    l.low = l.low.min(b.low);
                    l.close = b.close;
                    l.volume += b.volume;
                }
                _ => out.push(b),
            }
        }
    }
    eprintln!("{} {tf} candles built from the held ticks", out.len());
    Ok(out)
}

/// One UTC minute of ticks, as the model trainers read it
/// (`tools/discover_mtf_spot_strategies.py::build_symbol_dataset`).
#[derive(Default)]
struct Minute {
    ts: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    ticks: f64,
    up: f64,
    down: f64,
    abs_move: f64,
    spread_sum: f64,
    spread_max: f64,
}

impl Minute {
    fn row(&self) -> [f64; 11] {
        [
            self.ts as f64,
            self.open,
            self.high,
            self.low,
            self.close,
            self.ticks,
            self.up,
            self.down,
            self.abs_move,
            self.spread_sum / self.ticks.max(1.0),
            self.spread_max,
        ]
    }
}

/// Writes every held day as 1-minute rows of 11 little-endian f64:
/// UTC minute start, bid open/high/low/close, ticks, bid upticks, downticks,
/// summed absolute bid moves, mean and max spread (ask - bid, price units).
/// `--from`/`--to` (YYYY-MM-DD, broker days) narrow it. Returns the minutes written.
fn export_m1(
    store: &TickStore,
    symbol: &str,
    zone: BrokerZone,
    a: &HashMap<String, String>,
    out_path: &str,
) -> Result<usize, String> {
    use std::io::Write;
    let days = store.days(symbol);
    let first = a.get("from").and_then(|d| ticks::parse_day(d));
    let last = a.get("to").and_then(|d| ticks::parse_day(d));
    let part = format!("{out_path}.part");
    let mut file =
        std::io::BufWriter::new(std::fs::File::create(&part).map_err(|e| format!("{part}: {e}"))?);
    let mut written = 0usize;
    let mut cur: Option<Minute> = None;
    let mut prev_bid: Option<f64> = None;
    let mut emit =
        |m: &Minute, file: &mut std::io::BufWriter<std::fs::File>| -> Result<(), String> {
            for v in m.row() {
                file.write_all(&v.to_le_bytes())
                    .map_err(|e| e.to_string())?;
            }
            written += 1;
            Ok(())
        };
    for day in days
        .into_iter()
        .filter(|d| first.is_none_or(|f| *d >= f) && last.is_none_or(|l| *d < l))
    {
        let held = store.load_day(symbol, day)?.unwrap_or_default();
        let offset = broker_offset(day * 86_400, zone);
        for t in &held {
            let utc_s = t.time_ms.div_euclid(1000) - offset;
            let minute = utc_s.div_euclid(60) * 60;
            let spread = (t.ask - t.bid).max(0.0);
            let m = match cur.as_mut() {
                Some(m) if m.ts == minute => m,
                Some(m) if minute < m.ts => continue, // never step back in time
                _ => {
                    if let Some(done) = cur.take() {
                        emit(&done, &mut file)?;
                    }
                    cur.insert(Minute {
                        ts: minute,
                        open: t.bid,
                        high: t.bid,
                        low: t.bid,
                        ..Minute::default()
                    })
                }
            };
            m.high = m.high.max(t.bid);
            m.low = m.low.min(t.bid);
            m.close = t.bid;
            m.ticks += 1.0;
            if let Some(p) = prev_bid {
                let d = t.bid - p;
                if d > 0.0 {
                    m.up += 1.0;
                } else if d < 0.0 {
                    m.down += 1.0;
                }
                m.abs_move += d.abs();
            }
            m.spread_sum += spread;
            m.spread_max = m.spread_max.max(spread);
            prev_bid = Some(t.bid);
        }
    }
    if let Some(done) = cur.take() {
        emit(&done, &mut file)?;
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    std::fs::rename(&part, out_path).map_err(|e| format!("{out_path}: {e}"))?;
    Ok(written)
}

/// The offset at broker-clock second `broker`.
fn broker_offset(broker: i64, zone: BrokerZone) -> i64 {
    server_offset_at(broker - server_offset_at(broker, zone), zone)
}

/// A market's terms in its own quote currency, with the digits its ticks are kept in.
fn archive_spec(symbol: &str, reference: f64, digits: u32) -> SymbolSpec {
    let point = 10f64.powi(-(digits as i32));
    let contract = match symbol {
        "XAUUSD" => 100.0,
        "XAGUSD" => 5_000.0,
        "USOIL" => 1_000.0,
        s if s.starts_with("BTC") || s.starts_with("ETH") || talyon_core::model::is_index(s) => 1.0,
        _ => 100_000.0,
    };
    let mut spec = SymbolSpec::preset(symbol).unwrap_or_else(SymbolSpec::xauusd);
    spec.symbol = symbol.into();
    spec.margin_per_lot = Default::default();
    spec.digits = digits as _;
    (spec.point, spec.tick_size, spec.tick_value) = (point, point, point * contract);
    (spec.contract_size, spec.reference_price) = (contract, reference);
    spec
}

fn replay(
    a: &HashMap<String, String>,
    store: TickStore,
    symbol: &str,
    max_mb: u64,
) -> Result<(), String> {
    let tf = need(a, "tf")?;
    let todo: Vec<talyon_core::rules::strategy::Strategy> = match a.get("strategies") {
        Some(path) => {
            serde_json::from_str(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)
                .map_err(|e| format!("{path}: {e}"))?
        }
        None => vec![library_strategy(need(a, "strategy")?, tf)?],
    };
    let trials = a
        .get("trials")
        .map(|t| t.parse::<f64>().map_err(|_| "--trials is a number"))
        .transpose()?
        .map(|t| t as usize);
    let m = market(a, store, symbol, &todo, max_mb)?;
    for (st, result) in todo.iter().zip(m.results) {
        if a.contains_key("strategies") {
            use talyon_core::rules::library_walkforward as wf;
            let closed = wf::closed_trades(&result).unwrap_or_default();
            let (cut, training, holdout) = wf::split(&closed, m.span.0, m.span.1);
            let verdict =
                wf::judge_with_null(cut, &training, &holdout, trials.unwrap_or(todo.len()), 5, 7);
            println!(
                "{}",
                serde_json::json!({"id": st.id, "name": st.name, "tf": tf, "result": result, "walk_forward": verdict})
            );
        } else {
            println!(
                "{}",
                serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
            );
        }
    }
    Ok(())
}

/// A library strategy in its variant for `tf`.
fn library_strategy(id: &str, tf: &str) -> Result<talyon_core::rules::strategy::Strategy, String> {
    let lib = talyon_core::rules::library::strategies();
    let entry = lib
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("no library strategy {id}"))?;
    Ok(talyon_core::rules::library::variant(entry, tf).unwrap_or_else(|| entry.strategy.clone()))
}

/// One market's replays: a result per strategy, the span the walk-forward
/// splits (first traded candle to the last), the market's terms and its
/// quote-to-account rates (`None` when it is quoted in the account currency
/// or `--no-convert` keeps the quote currency).
struct Market {
    results: Vec<talyon_core::rules::strategy::Backtest>,
    span: (i64, i64),
    spec: SymbolSpec,
    rates: Option<talyon_core::rules::fx_convert::RateSeries>,
}

fn market(
    a: &HashMap<String, String>,
    store: TickStore,
    symbol: &str,
    todo: &[talyon_core::rules::strategy::Strategy],
    max_mb: u64,
) -> Result<Market, String> {
    let tf = need(a, "tf")?;
    let number = |k: &str| {
        a.get(k)
            .map(|v| v.parse::<f64>().map_err(|_| format!("--{k} is a number")))
            .transpose()
    };
    let zone = number("offset")?.map_or(BrokerZone::NewYorkServer, |o| BrokerZone::Fixed(o as i64));
    let spread = number("spread")?.filter(|s| *s > 0.0);
    let sample = store
        .days(symbol)
        .into_iter()
        .rev()
        .find_map(|d| {
            store
                .load_day(symbol, d)
                .ok()
                .flatten()
                .filter(|t| !t.is_empty())
        })
        .ok_or("no ticks held")?;
    if spread.is_none() && sample.iter().all(|t| t.ask <= t.bid) {
        return Err(format!(
            "{symbol}'s ticks are trades, which have no spread: name the one to charge with --spread"
        ));
    }
    let file = store
        .days(symbol)
        .last()
        .map(|d| store.day_path(symbol, *d))
        .ok_or("no ticks held")?;
    let digits = u32::from(
        *std::fs::read(&file)
            .map_err(|e| e.to_string())?
            .get(5)
            .ok_or("a tick file is cut short")?,
    );
    let source_name = std::fs::read_to_string(store.root().join(symbol).join("import.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["source"].as_str().map(String::from));
    let start_of = |k: &str| {
        a.get(k)
            .and_then(|d| ticks::parse_day(d))
            .map(|d| d * 86_400 - broker_offset(d * 86_400, zone))
    };
    let (from, to) = (start_of("from"), start_of("to"));
    let mut bars = match a.get("bars") {
        Some(path) => read_bars(Path::new(path))?,
        None => bars_from_store(&store, symbol, tf, zone, a)?,
    };
    let m1 = a.get("m1").map(|p| read_bars(Path::new(p))).transpose()?;
    let warmup = todo
        .iter()
        .map(|s| s.bars_needed())
        .max()
        .unwrap_or(0)
        .min(bars.len() / 4)
        .max(120);
    // Keep the warm-up before --from; end at --to.
    if let Some(to) = to {
        bars.retain(|b| b.time < to);
    }
    if let Some(from) = from {
        let first = bars
            .partition_point(|b| b.time < from)
            .saturating_sub(warmup);
        bars.drain(..first);
    }
    let reference = bars.last().map(|b| b.close).unwrap_or(0.0);
    let spec = archive_spec(symbol, reference, digits);
    let offset = match zone {
        BrokerZone::Fixed(o) => o,
        z => server_offset_at(bars.last().map(|b| b.time).unwrap_or(0), z),
    };
    let account = a
        .get("account-currency")
        .map(|c| c.trim().to_ascii_uppercase())
        .unwrap_or_else(|| "USD".into());
    let quote = talyon_core::rules::fx_convert::quote_currency(symbol)
        .ok_or_else(|| format!("{symbol}: its quote currency is unknown"))?;
    let rates = if quote == account || a.contains_key("no-convert") {
        None
    } else {
        let (pair, inverted) = talyon_core::rules::fx_convert::conversion_pairs(&quote, &account).into_iter()
            .find(|(p, _)| !store.days(p).is_empty())
            .ok_or_else(|| format!("{symbol} is quoted in {quote}: no {quote}{account} or {account}{quote} ticks are held to turn it into {account}                 (add the pair to the store, or pass --no-convert 1 to keep the money in {quote})"))?;
        let rate_bars = bars_from_store(&store, &pair, "H1", zone, a)?;
        let series = talyon_core::rules::fx_convert::RateSeries::from_bars(
            &pair,
            inverted,
            &rate_bars,
            3600,
            4 * 86_400,
        );
        if series.is_empty() {
            return Err(format!(
                "{pair}: no candles in the replay's span to convert {quote} to {account}"
            ));
        }
        Some(series)
    };
    let to_account = rates.as_ref().map(|r| move |t: i64| r.to_account(t));
    let markup_bars = a
        .get("markup-bars")
        .map(|v| v.parse::<usize>().ok().filter(|n| *n >= 300))
        .map(|v| v.ok_or("--markup-bars is a whole number, 300 or more"))
        .transpose()?
        .unwrap_or(0);
    let cfg = MarkupConfig::default();
    let ranker = Ranker::default_weights();
    let mem = memory_check(max_mb);
    let checked = std::cell::Cell::new(0usize);
    let markup_at = |w: &[Bar]| -> markup::Markup {
        checked.set(checked.get() + 1);
        if checked.get() % 500 == 0 {
            if let Err(e) = mem() {
                eprintln!("gd-ticks: {e}");
                std::process::exit(2);
            }
        }
        let last = w.last().map(|b| b.time).unwrap_or(0);
        // Day, week and month levels need 70 days, which a shortened window
        // may not hold: read them from all the candles up to this one.
        let at = bars.partition_point(|b| b.time <= last);
        let w_all = match (w.last(), at.checked_sub(1).map(|k| &bars[k])) {
            (Some(a), Some(b)) if a == b => &bars[..at],
            _ => w,
        };
        let start = w_all.partition_point(|b| b.time < last - 70 * 86_400);
        markup::compute(symbol, tf, w, &spec, &cfg, &ranker).with_periods(
            &markup::periods::daily_from_bars(&w_all[start..], server_offset_at(last, zone)),
        )
    };
    let source = StoredTicks::zoned(store, symbol, zone, spread);
    let opts = talyon_core::rules::strategy::BacktestOptions {
        per_bar_dst: Some(zone),
        m1: m1.as_deref(),
        ticks: Some(&source),
        costs: a
            .contains_key("costs")
            .then(|| talyon_core::rules::backtest_costs::default_costs(&spec)),
        max_trades: 100_000,
        decide_on: markup_bars,
        to_account: to_account
            .as_ref()
            .map(|f| talyon_core::rules::fx_convert::ToAccount(f)),
        ..Default::default()
    };
    let mut results = Vec::new();
    for st in todo {
        let mut result = talyon_core::rules::strategy::backtest_with(
            st, symbol, tf, &bars, &spec, &markup_at, offset, warmup, &opts,
        );
        for e in source.errors.borrow().iter().take(5) {
            eprintln!("gd-ticks: unreadable day: {e}");
        }
        let charged = spread.map_or("as quoted".into(), |s| format!("{s}, named by --spread"));
        let name = source_name.as_deref().unwrap_or("broker");
        result.money.currency = if rates.is_some() {
            account.clone()
        } else {
            quote.clone()
        };
        let converted = match &rates {
            Some(r) => format!(
                "Money in {account}, converted from {quote} at {} H1 closes at each entry and exit ({} trades had no rate and are left out).",
                r.pair, result.money.trades_no_rate
            ),
            None if quote != account => format!("Money in {quote}, not converted."),
            None => String::new(),
        };
        result.data_note = format!("{} Ticks: {name}. Spread: {charged}. {} A candle without ticks is filled at an assumed spread. {converted}", result.data_note,
            if opts.costs.is_some() { "The market's default swap is charged, no commission." } else { "No swap or commission is charged." }).trim().to_string();
        results.push(result);
    }
    let span = (
        bars.get(warmup).map_or(0, |b| b.time),
        bars.last().map_or(0, |b| b.time),
    );
    Ok(Market {
        results,
        span,
        spec,
        rates,
    })
}

/// `gd-ticks portfolio --legs FILE.json`: the legs' replays merged into one
/// account (see `talyon_core::rules::portfolio_overlay`). FILE.json:
///
///     {"from": "2018-01-01", "to": "2026-10-31", "costs": true, "start_balance": 100000,
///      "risk_pct": 0.5, "compounding": true, "currency_cap_pct": 2, "max_leverage": 5,
///      "risk_split": "volatility", "account_currency": "USD", "cache": "DIR",
///      "legs": [{"strategy": "lib_connors_rsi2", "symbol": "SPX500", "tf": "D1"},
///               {"strategy": "lib_turtle_runner", "symbol": "BTCUSD", "tf": "H4", "spread": 20}]}
///
/// Legs on the same market, timeframe and spread share one candle build.
/// With `cache` each leg's trades are kept in DIR and a leg already there is
/// not replayed again (delete its file to redo it). `risk_split`
/// "volatility" weights each leg by 1 / its training monthly R volatility;
/// anything else gives every leg the base risk (times its own `weight`).
fn portfolio(a: &HashMap<String, String>, store: TickStore, max_mb: u64) -> Result<(), String> {
    use talyon_core::rules::portfolio_overlay as po;
    let path = need(a, "legs")?;
    let file: LegFile =
        serde_json::from_str(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?)
            .map_err(|e| format!("{path}: {e}"))?;
    let cache = file.cache.as_ref().map(std::path::PathBuf::from);
    if let Some(dir) = &cache {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let account = file
        .account_currency
        .clone()
        .unwrap_or_else(|| "USD".into())
        .to_ascii_uppercase();
    let cache_path = |l: &LegDef| {
        cache
            .as_ref()
            .map(|d| d.join(format!("{}_{}_{}.json", l.symbol, l.tf, l.strategy)))
    };
    let mut runs: Vec<Option<LegRun>> = file
        .legs
        .iter()
        .map(|l| {
            cache_path(l)
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|t| serde_json::from_str::<LegRun>(&t).ok())
        })
        .collect();
    // Group the legs still to replay by market, timeframe and spread.
    let mut groups: Vec<(String, String, Option<f64>, Vec<usize>)> = Vec::new();
    for (i, l) in file
        .legs
        .iter()
        .enumerate()
        .filter(|(i, _)| runs[*i].is_none())
    {
        match groups
            .iter_mut()
            .find(|g| g.0 == l.symbol && g.1 == l.tf && g.2 == l.spread)
        {
            Some(g) => g.3.push(i),
            None => groups.push((l.symbol.clone(), l.tf.clone(), l.spread, vec![i])),
        }
    }
    for (symbol, tf, spread, idx) in groups {
        let started = std::time::Instant::now();
        let mut args: HashMap<String, String> = [
            ("tf", tf.clone()),
            ("from", file.from.clone()),
            ("to", file.to.clone()),
            ("account-currency", account.clone()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        if let Some(s) = spread {
            args.insert("spread".into(), s.to_string());
        }
        if file.costs {
            args.insert("costs".into(), "1".into());
        }
        if let Some(n) = file.markup_bars {
            args.insert("markup-bars".into(), n.to_string());
        }
        let todo: Vec<_> = idx
            .iter()
            .map(|&i| library_strategy(&file.legs[i].strategy, &tf))
            .collect::<Result<_, _>>()?;
        let m = market(&args, store.clone(), &symbol, &todo, max_mb)?;
        for (&i, result) in idx.iter().zip(&m.results) {
            use talyon_core::rules::library_walkforward as wf;
            let closed = wf::closed_trades(result).unwrap_or_default();
            let (cut, training, holdout) = wf::split(&closed, m.span.0, m.span.1);
            let rate = |t: i64| match &m.rates {
                Some(r) => r.to_account(t),
                None => Some(1.0),
            };
            let trades = result
                .sample
                .iter()
                .filter(|t| t.outcome != "open")
                .map(|t| CachedTrade {
                    side: t.side,
                    entered: t.entry_time,
                    exited: t.exit_time,
                    r: t.r,
                    risk: t.risk,
                    entry: t.entry,
                    rate_in: rate(t.entry_time),
                    rate_out: rate(t.exit_time),
                })
                .collect::<Vec<_>>();
            // Too few candles to run leaves the flag unset with no trades at all.
            if !result.trades_listed_all && result.trades > 0 {
                return Err(format!(
                    "{symbol} {tf} {}: more trades than the replay lists",
                    file.legs[i].strategy
                ));
            }
            let run = LegRun {
                total_r: result.total_r,
                trades_count: result.trades,
                max_drawdown_r: result.max_drawdown_r,
                spec: m.spec.clone(),
                walk_forward: wf::judge_with_null(cut, &training, &holdout, 1, 5, 7),
                trades,
            };
            if let Some(p) = cache_path(&file.legs[i]) {
                std::fs::write(&p, serde_json::to_string(&run).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            }
            eprintln!(
                "{symbol} {tf} {}: {} trades, {:.1} R ({:.0}s)",
                file.legs[i].strategy,
                run.trades_count,
                run.total_r,
                started.elapsed().as_secs_f64()
            );
            runs[i] = Some(run);
        }
    }
    let runs: Vec<LegRun> = runs
        .into_iter()
        .map(|r| r.ok_or("a leg did not run"))
        .collect::<Result<_, _>>()?;
    let day = |d: &str| {
        ticks::parse_day(d)
            .map(|d| d * 86_400)
            .ok_or_else(|| format!("{d} is not YYYY-MM-DD"))
    };
    let (from, to) = (day(&file.from)?, day(&file.to)?);
    let holdout_from = from
        + ((to - from) as f64 * talyon_core::rules::library_walkforward::TRAINING_SHARE) as i64;
    let trades: Vec<po::LegTrade> = runs
        .iter()
        .enumerate()
        .flat_map(|(leg, r)| {
            r.trades.iter().map(move |t| po::LegTrade {
                leg,
                side: t.side,
                entered: t.entered,
                exited: t.exited,
                r: t.r,
                risk: t.risk,
                entry: t.entry,
                rate_in: t.rate_in,
                rate_out: t.rate_out,
            })
        })
        .collect();
    let split = if file.risk_split == "volatility" {
        po::volatility_weights(&trades, runs.len(), holdout_from)
    } else {
        vec![1.0; runs.len()]
    };
    let legs: Vec<po::Leg> = file
        .legs
        .iter()
        .zip(&runs)
        .zip(&split)
        .map(|((l, r), w)| po::Leg {
            name: format!("{} {} {}", l.strategy, l.symbol, l.tf),
            symbol: l.symbol.clone(),
            spec: r.spec.clone(),
            weight: w * l.weight.unwrap_or(1.0),
        })
        .collect();
    let settings = po::Settings {
        start_balance: file.start_balance,
        risk_pct: file.risk_pct,
        compounding: file.compounding,
        currency_cap_pct: file.currency_cap_pct,
        max_leverage: file.max_leverage,
        holdout_from,
    };
    let result = po::run(&legs, &trades, &settings);
    // The matrix's own gate on the account's weighted R per trade, for comparison.
    let (training, holdout): (Vec<f64>, Vec<f64>) = (
        result
            .taken_r
            .iter()
            .filter(|t| t.0 < holdout_from)
            .map(|t| t.1)
            .collect(),
        result
            .taken_r
            .iter()
            .filter(|t| t.0 >= holdout_from)
            .map(|t| t.1)
            .collect(),
    );
    let matrix_gate = talyon_core::rules::library_walkforward::judge_with_null(
        holdout_from,
        &training,
        &holdout,
        1,
        5,
        7,
    );
    let standalone: Vec<_> = file.legs.iter().zip(&runs).map(|(l, r)| serde_json::json!({
        "leg": format!("{} {} {}", l.strategy, l.symbol, l.tf), "trades": r.trades_count, "total_r": r.total_r,
        "max_drawdown_r": r.max_drawdown_r, "walk_forward": r.walk_forward })).collect();
    println!("{}", serde_json::to_string_pretty(&serde_json::json!({
        "account_currency": account, "settings": settings, "risk_split": file.risk_split, "costs": file.costs,
        "standalone": standalone, "portfolio": result, "matrix_gate_on_weighted_r": matrix_gate,
        "note": "Each leg's trades come from its own real-tick replay; the account takes or skips them in time order on one shared closed balance. Drawdown is on closed trades." })).map_err(|e| e.to_string())?);
    Ok(())
}

#[derive(serde::Deserialize)]
struct LegFile {
    from: String,
    to: String,
    #[serde(default)]
    costs: bool,
    start_balance: f64,
    risk_pct: f64,
    #[serde(default = "yes")]
    compounding: bool,
    #[serde(default)]
    currency_cap_pct: f64,
    #[serde(default)]
    max_leverage: f64,
    #[serde(default)]
    risk_split: String,
    #[serde(default)]
    account_currency: Option<String>,
    #[serde(default)]
    cache: Option<String>,
    /// Read market structure from at most this many of the latest candles.
    #[serde(default)]
    markup_bars: Option<usize>,
    legs: Vec<LegDef>,
}
fn yes() -> bool {
    true
}

#[derive(serde::Deserialize)]
struct LegDef {
    strategy: String,
    symbol: String,
    tf: String,
    #[serde(default)]
    spread: Option<f64>,
    #[serde(default)]
    weight: Option<f64>,
}

/// One leg's replay as the cache keeps it.
#[derive(serde::Serialize, serde::Deserialize)]
struct LegRun {
    total_r: f64,
    trades_count: usize,
    max_drawdown_r: f64,
    spec: SymbolSpec,
    walk_forward: talyon_core::rules::library_walkforward::WalkForward,
    trades: Vec<CachedTrade>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedTrade {
    side: talyon_core::model::Side,
    entered: i64,
    exited: i64,
    r: f64,
    risk: f64,
    entry: f64,
    rate_in: Option<f64>,
    rate_out: Option<f64>,
}
