//! Tests every library strategy on every market we trade, on every timeframe
//! it offers, and writes rules/strategy_library_results.json. File-only: no
//! host, no network.
//!
//!     gd-library DATA_DIR OUT.json
//!
//! DATA_DIR holds:
//! - bars/<sym>_h1_broker_time.csv: gold and the indices on H1, broker clock
//!   (UTC+3 while the US is on summer time, else UTC+2). H4 and D1 are built
//!   from these on the broker's clock, as MT5 draws them.
//! - xauusd_m5.csv and btcusd_m5.csv (UTC): gold's M5, M15 and M30 come from
//!   the first (more history than its M1); Bitcoin's every timeframe from the
//!   second.
//! - bars/<sym>_d1_broker_time.csv: the FX majors' daily candles, broker
//!   clock, read where a market has no H1 (`examples/native_fx_bars.rs`
//!   writes them). The FX majors are priced and charged swap from the demo
//!   broker's own terms (`rules/fx_broker_terms.json`).
//! A market and timeframe with none of these has a "no_history" row.
//!
//! Every row also gets a walk-forward verdict (`rules::library_walkforward`),
//! counting every cell of every strategy (FX majors included) as a trial for
//! the deflated Sharpe. A row is proven when it held in both halves with 20+
//! trades and passed that gate; a strategy with no proven row reads "No
//! proven edge". Intraday rows keep their R by session, and
//! each market a line of the UK hours its intraday strategies made money in.
//!
//! Each series keeps its last GD_LIBRARY_MAX_BARS candles (120000, all we hold today): the replay
//! reads the markup of the whole history before each candle, as the in-app
//! test does, and that grows with the square of the length.
//!
//! GD_LIBRARY_ONLY (ids), GD_LIBRARY_TF (timeframes) and GD_LIBRARY_MARKETS
//! (symbols), each comma-separated, run a part; the rows they make replace
//! the same rows in OUT.json, so a long run can go in pieces.
//! The replay is the engine's own (`rules::strategy::backtest`), gross R.
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use talyon_core::markup::{self, config::MarkupConfig, ranker::Ranker};
use talyon_core::model::{Bar, SymbolSpec};
use talyon_core::rules::backtest_sessions::BucketStats;
use talyon_core::rules::library::{self, MarketResult, Results};
use talyon_core::rules::library_walkforward as wf;
use talyon_core::rules::strategy::{Backtest, Strategy};

const TIMEFRAMES: &[(&str, i64)] = &[
    ("M5", 300),
    ("M15", 900),
    ("M30", 1800),
    ("H1", 3600),
    ("H4", 14_400),
    ("D1", 86_400),
];

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// Days since 1970-01-01 for a civil date.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
/// The n-th Sunday (1-based) of a month, as days since 1970.
fn nth_sunday(y: i64, m: i64, n: i64) -> i64 {
    let first = days(y, m, 1);
    let wd = (first + 4).rem_euclid(7); // 0 = Sunday
    first + (7 - wd) % 7 + 7 * (n - 1)
}
/// The broker's offset from UTC at UTC second `t`: +3 h during US summer time.
fn broker_offset(t: i64) -> i64 {
    let day = t.div_euclid(86_400);
    let mut y = 1970 + day / 366;
    while days(y + 1, 1, 1) <= day {
        y += 1;
    }
    let start = nth_sunday(y, 3, 2) * 86_400 + 7 * 3600;
    let end = nth_sunday(y, 11, 1) * 86_400 + 6 * 3600;
    if t >= start && t < end {
        3 * 3600
    } else {
        2 * 3600
    }
}

fn read_broker_h1(path: &Path) -> Result<Vec<Bar>, String> {
    read_broker(path)
}

/// Candles with a broker-clock unix time in the first column, to UTC.
fn read_broker(path: &Path) -> Result<Vec<Bar>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() < 6 {
            continue;
        }
        let num = |i: usize| {
            f[i].trim()
                .parse::<f64>()
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        let tb: i64 = f[0]
            .trim()
            .parse()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        // broker time to UTC: try +3 first, keep it when it is summer time then
        let t = if broker_offset(tb - 3 * 3600) == 3 * 3600 {
            tb - 3 * 3600
        } else {
            tb - 2 * 3600
        };
        out.push(Bar {
            time: t,
            open: num(1)?,
            high: num(2)?,
            low: num(3)?,
            close: num(4)?,
            volume: num(5)?,
        });
    }
    Ok(out)
}

/// M5 candles from an export with a UTC unix time in the second column.
fn read_utc_m5(path: &Path) -> Result<Vec<Bar>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out: Vec<Bar> = Vec::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() < 7 {
            continue;
        }
        let num = |i: usize| f[i].trim().parse::<f64>().unwrap_or(f64::NAN);
        let t: i64 = match f[1].trim().parse() {
            Ok(t) => t,
            Err(_) => continue,
        };
        let b = Bar {
            time: t - t.rem_euclid(300),
            open: num(2),
            high: num(3),
            low: num(4),
            close: num(5),
            volume: num(6),
        };
        if ![b.open, b.high, b.low, b.close]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0)
        {
            continue;
        }
        if out.last().is_some_and(|l| l.time >= b.time) {
            continue;
        }
        out.push(b);
    }
    Ok(out)
}

/// Candles of `secs` built from shorter ones, on the clock `offset` gives.
fn aggregate(src: &[Bar], secs: i64, offset: impl Fn(i64) -> i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for b in src {
        let o = offset(b.time);
        let start = (b.time + o) - (b.time + o).rem_euclid(secs) - o;
        match out.last_mut() {
            Some(l) if l.time == start => {
                l.high = l.high.max(b.high);
                l.low = l.low.min(b.low);
                l.close = b.close;
                l.volume += b.volume;
            }
            _ => out.push(Bar {
                time: start,
                ..b.clone()
            }),
        }
    }
    out
}

/// The market's spec from its own name (FX, index, crypto or gold), never a
/// gold fallback for a market it does not know.
fn spec_for(symbol: &str, reference: f64) -> Result<SymbolSpec, String> {
    talyon_core::rules::broker_terms::spec_for(symbol, reference)
        .ok_or_else(|| format!("{symbol}: no contract terms known for this market"))
}

/// Every timeframe's candles of one market that we have, newest last.
fn series(
    data: &Path,
    symbol: &str,
    max_bars: usize,
) -> Result<HashMap<&'static str, Vec<Bar>>, String> {
    let mut out: HashMap<&'static str, Vec<Bar>> = HashMap::new();
    let m5_path = data.join(format!("{}_m5.csv", symbol.to_ascii_lowercase()));
    let h1_path = data.join("bars").join(format!(
        "{}_h1_broker_time.csv",
        symbol.to_ascii_lowercase()
    ));
    let m5 = if m5_path.exists() {
        read_utc_m5(&m5_path)?
    } else {
        Vec::new()
    };
    let h1 = if h1_path.exists() {
        read_broker_h1(&h1_path)?
    } else if !m5.is_empty() {
        aggregate(&m5, 3600, broker_offset)
    } else {
        Vec::new()
    };
    if !m5.is_empty() {
        out.insert("M5", m5.clone());
        out.insert("M15", aggregate(&m5, 900, broker_offset));
        out.insert("M30", aggregate(&m5, 1800, broker_offset));
    }
    let d1_path = data.join("bars").join(format!(
        "{}_d1_broker_time.csv",
        symbol.to_ascii_lowercase()
    ));
    if !h1.is_empty() {
        out.insert("H4", aggregate(&h1, 14_400, broker_offset));
        let h1_d1 = aggregate(&h1, 86_400, broker_offset);
        let d1_file = if d1_path.exists() {
            read_broker(&d1_path)?
        } else {
            Vec::new()
        };
        out.insert(
            "D1",
            if d1_file.len() > h1_d1.len() {
                d1_file
            } else {
                h1_d1
            },
        );
        out.insert("H1", h1);
    } else if d1_path.exists() {
        out.insert("D1", read_broker(&d1_path)?);
    }
    for v in out.values_mut() {
        if v.len() > max_bars {
            v.drain(..v.len() - max_bars);
        }
    }
    out.retain(|_, v| v.len() >= 300);
    Ok(out)
}

fn list(var: &str) -> Option<Vec<String>> {
    std::env::var(var)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| {
            v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
}

type Key = (usize, i64, i64);

/// Replays several strategies on the same candles at once, one thread each,
/// sharing the markup of each window: each is computed once, and kept only
/// while a strategy still behind may ask for it.
fn replay_together(
    symbol: &str,
    tf: &str,
    bars: &[Bar],
    spec: &SymbolSpec,
    offset: i64,
    sts: &[Strategy],
) -> Vec<Backtest> {
    const LAG: usize = 256;
    let cfg = MarkupConfig::default();
    let ranker = Ranker::default_weights();
    let tf_secs = TIMEFRAMES
        .iter()
        .find(|(n, _)| *n == tf)
        .map(|(_, s)| *s)
        .unwrap_or(3600);
    let compute = |w: &[Bar]| -> markup::Markup {
        // The day/week/month levels from the last 70 days, on broker days.
        let last = w.last().map(|b| b.time).unwrap_or(0);
        let from = w.partition_point(|b| b.time < last - 70 * 86_400);
        let wtf = if w.len() > 1 {
            (w[w.len() - 1].time - w[w.len() - 2].time).max(60)
        } else {
            tf_secs
        };
        let name = TIMEFRAMES
            .iter()
            .rev()
            .find(|(_, s)| wtf >= *s)
            .map(|(n, _)| *n)
            .unwrap_or(tf);
        markup::compute(symbol, name, w, spec, &cfg, &ranker)
            .with_periods(&markup::periods::daily_from_bars(&w[from..], offset))
    };
    let shared: Mutex<HashMap<usize, Arc<OnceLock<markup::Markup>>>> = Mutex::new(HashMap::new());
    let other: Mutex<HashMap<Key, markup::Markup>> = Mutex::new(HashMap::new());
    let progress: Vec<AtomicUsize> = sts.iter().map(|_| AtomicUsize::new(0)).collect();
    let slowest = || {
        progress
            .iter()
            .map(|p| p.load(Ordering::Acquire))
            .min()
            .unwrap_or(usize::MAX)
    };
    struct Done<'a>(&'a AtomicUsize);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.store(usize::MAX, Ordering::Release);
        }
    }
    std::thread::scope(|scope| {
        let handles: Vec<_> = sts
            .iter()
            .enumerate()
            .map(|(t, st)| {
                let (shared, other, progress, compute, slowest) =
                    (&shared, &other, &progress, &compute, &slowest);
                scope.spawn(move || {
                    let _done = Done(&progress[t]);
                    let markup_at = |w: &[Bar]| -> markup::Markup {
                        let n = w.len();
                        let on_series = n > 0
                            && n <= bars.len()
                            && w[0].time == bars[0].time
                            && w[n - 1].time == bars[n - 1].time;
                        if !on_series {
                            // Another window (a higher timeframe's candles): its own small cache.
                            let key = (
                                n,
                                w.first().map(|b| b.time).unwrap_or(0),
                                w.last().map(|b| b.time).unwrap_or(0),
                            );
                            if let Some(m) = other.lock().unwrap().get(&key) {
                                return m.clone();
                            }
                            let m = compute(w);
                            let mut o = other.lock().unwrap();
                            if o.len() > 4000 {
                                o.clear();
                            }
                            o.insert(key, m.clone());
                            return m;
                        }
                        progress[t].store(n, Ordering::Release);
                        // Wait for the slowest strategy to come within LAG candles.
                        while n > slowest().saturating_add(LAG) {
                            std::thread::sleep(std::time::Duration::from_millis(1));
                        }
                        let cell = {
                            let mut c = shared.lock().unwrap();
                            if n % 64 == 0 {
                                let low = slowest();
                                c.retain(|k, _| *k >= low);
                            }
                            c.entry(n).or_default().clone()
                        };
                        cell.get_or_init(|| compute(w)).clone()
                    };
                    let warmup = st.bars_needed().min(bars.len() / 4).max(120);
                    // The broker's own swap where we hold its terms (the FX majors).
                    let costs = talyon_core::rules::broker_terms::terms_for(symbol)
                        .and_then(|t| t.costs())
                        .unwrap_or_else(|| talyon_core::rules::backtest_costs::default_costs(spec));
                    let stored_ticks = std::env::var("GD_LIBRARY_TICK_STORE")
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                        .map(|dir| {
                            talyon_core::rules::ticks::StoredTicks::new(
                                talyon_core::rules::ticks::TickStore::new(dir),
                                symbol,
                                offset,
                            )
                        });
                    let opts = talyon_core::rules::strategy::BacktestOptions {
                        costs: Some(costs),
                        ticks: stored_ticks
                            .as_ref()
                            .map(|t| t as &dyn talyon_core::rules::ticks::TickSource),
                        ..Default::default()
                    };
                    talyon_core::rules::strategy::backtest_with(
                        st, symbol, tf, bars, spec, &markup_at, offset, warmup, &opts,
                    )
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("a replay thread panicked"))
            .collect()
    })
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        return Err("Usage: gd-library DATA_DIR OUT.json".into());
    }
    let data = Path::new(&args[1]);
    let out_path = Path::new(&args[2]);
    let max_bars: usize = std::env::var("GD_LIBRARY_MAX_BARS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120_000);
    let only = list("GD_LIBRARY_ONLY");
    let tf_only = list("GD_LIBRARY_TF");
    let market_only = list("GD_LIBRARY_MARKETS");
    let partial = only.is_some() || tf_only.is_some() || market_only.is_some();
    let mut all: Results = if partial && out_path.exists() {
        serde_json::from_str(&std::fs::read_to_string(out_path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
    } else {
        Results::default()
    };
    all.generated = std::env::var("GD_LIBRARY_STAMP").unwrap_or_default();
    all.note = "R on past candles after an assumed spread, slippage and gaps, and each market's default swap (rough figures, no commission: standard-account spreads). Halves split the tested candles at the middle. \
                Gold and the indices: H1 from January 2024, H4 and D1 built from it; gold's M5 to M30 from April 2025. Bitcoin: every timeframe from September 2025. \
                No intraday history below H1 for the indices yet. \
                FX majors: daily candles from the demo broker (EUR/USD from 1999, the rest as far back as it holds), charged its own swap as read on the day (fx_broker_terms.json); \
                Every row also has a walk-forward (the last 30% of the span held out, a deflated Sharpe counting every row tried, a Monte Carlo ruin check);                 proven = held in both halves with 20+ trades and passed it.".into();
    // GD_LIBRARY_FX_ALL=1 (research only): every any-market strategy is
    // tried on the FX majors too, where bars/<sym>_h1_broker_time.csv exists.
    let fx_all = std::env::var("GD_LIBRARY_FX_ALL").is_ok_and(|v| v == "1");
    let lib: Vec<library::LibraryStrategy> = library::strategies()
        .into_iter()
        .filter(|s| only.as_ref().is_none_or(|o| o.contains(&s.id)))
        .map(|mut s| {
            if fx_all && s.markets.is_empty() {
                s.fx_majors = true;
            }
            s
        })
        .collect();
    // Each FX cell's training and holdout R, for the walk-forward pass.
    let mut nets: HashMap<(String, String, String), (i64, Vec<f64>, Vec<f64>)> = HashMap::new();
    // Each market's intraday trades by UK hours block and session, summed over its strategies.
    let mut hours: HashMap<String, (Vec<BucketStats>, Vec<BucketStats>)> = HashMap::new();
    for (symbol, label) in library::all_markets() {
        if market_only
            .as_ref()
            .is_some_and(|m| !m.iter().any(|x| x == symbol))
        {
            continue;
        }
        let all_series = series(data, symbol, max_bars)?;
        let reference = all_series
            .get("H1")
            .or_else(|| all_series.get("M5"))
            .and_then(|b| b.last())
            .map(|b| b.close)
            .unwrap_or(0.0);
        let spec = spec_for(symbol, reference)?;
        for (tf, _) in TIMEFRAMES {
            if tf_only.as_ref().is_some_and(|t| !t.iter().any(|x| x == tf)) {
                continue;
            }
            let mine: Vec<&library::LibraryStrategy> = lib
                .iter()
                .filter(|s| s.for_market(symbol) && s.offered().iter().any(|o| o == tf))
                .collect();
            if mine.is_empty() {
                continue;
            }
            let mut rows: Vec<(String, MarketResult)> = Vec::new();
            match all_series.get(tf) {
                None => {
                    for s in &mine {
                        rows.push((s.id.clone(), MarketResult::no_history(symbol, label, tf)));
                    }
                    println!("{symbol} {tf}: no history, {} strategies", mine.len());
                }
                Some(bars) => {
                    // One offset for the replay's session hours and broker days.
                    let offset = broker_offset(bars[bars.len() / 2].time);
                    let sts: Vec<Strategy> = mine
                        .iter()
                        .map(|s| {
                            library::strategy_on(&s.id, symbol, tf, &s.id)
                                .ok_or(format!("{} on {tf}", s.id))
                        })
                        .collect::<Result<_, _>>()?;
                    let started = std::time::Instant::now();
                    let tests = replay_together(symbol, tf, bars, &spec, offset, &sts);
                    println!(
                        "{symbol} {tf}: {} candles, {} strategies, {:.0}s",
                        bars.len(),
                        sts.len(),
                        started.elapsed().as_secs_f64()
                    );
                    for (s, b) in mine.iter().zip(&tests) {
                        let mut r = MarketResult::from_backtest(b, label);
                        // Every cell gets a walk-forward (23 Nov: not only the FX majors).
                        match wf::closed_trades(b) {
                            Some(trades) => {
                                let (cut, training, holdout) = wf::split(&trades, b.from, b.to);
                                r.walk_forward = Some(wf::judge(cut, &training, &holdout, 1, 0.0));
                                nets.insert(
                                    (s.id.clone(), symbol.to_string(), tf.to_string()),
                                    (cut, training, holdout),
                                );
                            }
                            None => println!(
                                "  {} {symbol} {tf}: trades without times, no walk-forward",
                                s.id
                            ),
                        }
                        if *tf != "D1" {
                            let (blocks, sessions) =
                                hours.entry(symbol.to_string()).or_insert_with(|| {
                                    (
                                        b.by_session.blocks.iter().map(empty).collect(),
                                        b.by_session.sessions.iter().map(empty).collect(),
                                    )
                                });
                            add(blocks, &b.by_session.blocks);
                            add(sessions, &b.by_session.sessions);
                        }
                        println!(
                            "  {:<28} {:>4} trades {:>+7.1}R PF {:.2} halves {:+.1}/{:+.1} {}",
                            s.id,
                            r.trades,
                            r.total_r,
                            r.profit_factor,
                            r.first_half_r,
                            r.second_half_r,
                            r.verdict
                        );
                        rows.push((s.id.clone(), r));
                    }
                }
            }
            for (id, r) in rows {
                let v = all.results.entry(id).or_default();
                v.retain(|x| !(x.symbol == r.symbol && x.timeframe == r.timeframe));
                v.push(r);
            }
        }
    }
    // Only strategies still in the library, in a steady order.
    let ids: Vec<String> = library::strategies().into_iter().map(|s| s.id).collect();
    all.results.retain(|k, _| ids.contains(k));
    walk_forward_pass(&mut all, &nets);
    if !partial {
        for (market, (blocks, sessions)) in &hours {
            all.best_hours
                .insert(market.clone(), hours_line(blocks, sessions));
        }
    }
    all.verdicts.retain(|k, _| ids.contains(k));
    let tf_rank = |t: &str| TIMEFRAMES.iter().position(|(n, _)| *n == t).unwrap_or(99);
    let market_rank = |m: &str| {
        library::all_markets()
            .position(|(s, _)| *s == m)
            .unwrap_or(99)
    };
    for v in all.results.values_mut() {
        v.sort_by_key(|r| (market_rank(&r.symbol), tf_rank(&r.timeframe)));
    }
    let json = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(out_path, json + "\n").map_err(|e| e.to_string())?;
    println!("written {}", out_path.display());
    Ok(())
}

fn empty(b: &BucketStats) -> BucketStats {
    BucketStats {
        key: b.key.clone(),
        label: b.label.clone(),
        ..Default::default()
    }
}

fn add(into: &mut [BucketStats], from: &[BucketStats]) {
    for (a, b) in into.iter_mut().zip(from) {
        a.trades += b.trades;
        a.wins += b.wins;
        a.losses += b.losses;
        a.total_r += b.total_r;
        a.gross_win_r += b.gross_win_r;
        a.gross_loss_r += b.gross_loss_r;
        a.average_r = if a.trades > 0 {
            a.total_r / a.trades as f64
        } else {
            0.0
        };
    }
}

/// One market's intraday library strategies by UK hours: the blocks that
/// made money on enough trades, best first, then the sessions that lost.
fn hours_line(blocks: &[BucketStats], sessions: &[BucketStats]) -> String {
    const ENOUGH: usize = 30;
    let mut good: Vec<&BucketStats> = blocks
        .iter()
        .filter(|b| b.trades >= ENOUGH && b.total_r > 0.0)
        .collect();
    good.sort_by(|a, b| b.average_r.total_cmp(&a.average_r));
    let lost: Vec<&BucketStats> = sessions
        .iter()
        .filter(|s| s.trades >= ENOUGH && s.total_r < 0.0)
        .collect();
    let show = |b: &BucketStats| format!("{} {:+.1}R over {} trades", b.label, b.total_r, b.trades);
    let mut line = if good.is_empty() {
        "No UK hours made money over the intraday strategies".to_string()
    } else {
        format!(
            "Made money (UK time): {}",
            good.iter().map(|b| show(b)).collect::<Vec<_>>().join("; ")
        )
    };
    if !lost.is_empty() {
        line += &format!(
            ". Lost: {}",
            lost.iter().map(|b| show(b)).collect::<Vec<_>>().join("; ")
        );
    }
    line + ". Summed over every intraday library strategy and timeframe."
}

/// The walk-forward over every cell of every library strategy (each
/// strategy, market and timeframe is a trial, the FX majors' too), and the
/// spread of their holdout Sharpes is the deflated Sharpe's yardstick. Cells
/// replayed in this run are judged again with those; a cell is proven when
/// it held in both halves with enough trades and passed the gate. A strategy
/// with no proven cell reads "No proven edge".
fn walk_forward_pass(
    all: &mut Results,
    nets: &HashMap<(String, String, String), (i64, Vec<f64>, Vec<f64>)>,
) {
    let lib = library::strategies();
    let sharpes: Vec<(usize, f64)> = lib
        .iter()
        .flat_map(|s| all.results.get(&s.id).into_iter().flatten())
        .filter_map(|r| r.walk_forward.as_ref())
        .map(|w| (w.holdout_trades, w.holdout_sharpe))
        .collect::<Vec<_>>();
    let sharpes = wf::judged_sharpes(&sharpes);
    // Every market and timeframe replayed with a trade is a try, judged or not:
    // a result kept from an older run without a walk-forward still counts.
    let tried = lib
        .iter()
        .flat_map(|s| all.results.get(&s.id).into_iter().flatten())
        .filter(|r| r.trades > 0)
        .count();
    let (trials, sd) = (
        tried.max(sharpes.len()).max(1),
        wf::trial_sharpe_sd(&sharpes),
    );
    println!("walk-forward: {trials} cells counted as tries, holdout Sharpe spread {sd:.3}");
    for s in &lib {
        let Some(rows) = all.results.get_mut(&s.id) else {
            continue;
        };
        for r in rows.iter_mut() {
            if let Some((cut, training, holdout)) =
                nets.get(&(s.id.clone(), r.symbol.clone(), r.timeframe.clone()))
            {
                r.walk_forward = Some(wf::judge(*cut, training, holdout, trials, sd));
            }
            r.proven = r.is_proven();
        }
        let cells: Vec<&MarketResult> = rows.iter().filter(|r| r.walk_forward.is_some()).collect();
        if cells.is_empty() {
            continue;
        }
        let passed: Vec<String> = cells
            .iter()
            .filter(|r| r.proven)
            .map(|r| format!("{} {}", r.label, r.timeframe))
            .collect();
        let verdict = if passed.is_empty() {
            format!(
                "No proven edge: none of {} markets and timeframes passed the walk-forward after costs ({} tries counted)",
                cells.len(),
                trials
            )
        } else {
            format!(
                "Proven on {} of {} ({}): held in both halves and passed the walk-forward after costs, {} tries counted; no proven edge on the rest",
                passed.len(),
                cells.len(),
                passed.join(", "),
                trials
            )
        };
        println!("{}: {verdict}", s.id);
        all.verdicts.insert(s.id.clone(), verdict);
    }
}
