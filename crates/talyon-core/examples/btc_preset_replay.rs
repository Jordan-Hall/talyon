//! The app's BTC preset (`LocalStrategies.BTC`, gd-core's `h1_breakout::preset`)
//! replayed the way the phone runs it, judged by the strategy library's gate.
//!
//!     cargo run --release -p gd-core --example btc_preset_replay -- btcusd_m5.csv strategy_library_results.json
//!
//! It differs from gd-library's candle replay in three ways:
//! - It uses the bid/ask portfolio replay (`research::portfolio`), which applies
//!   the hourly-close-against exit (on by default for this preset) and one
//!   position at a time.
//! - Each M5 candle becomes a path of ticks: open, the extreme visited first,
//!   the other extreme, close, with each leg cut into 8 even steps. The
//!   replay fills a stop at the quote that reaches it, so four ticks a candle
//!   would fill every stop at the candle's extreme.
//! - Costs are the library's: the assumed spread on top of the bid, a quarter
//!   of it as slippage, and Bitcoin's default swap of -0.055% of the value per
//!   night, weekends included.
//!
//! R per trade = the price move over the initial stop distance, less swap.
//! The halves split at the middle of the candles by entry time. The
//! walk-forward is the library's: 70/30 by exit time, and the deflated Sharpe
//! uses the library run's trial count and holdout-Sharpe spread, read from
//! the results file. The same run is repeated with the hourly exit off, as a
//! check against gd-library's own figure.
use talyon_core::model::{Bar, Side, SymbolSpec, Tick};
use talyon_core::research::portfolio::{self, Contract, Request};
use talyon_core::rules::backtest_costs::{default_costs, swap_nights};
use talyon_core::rules::library_walkforward as wf;
use talyon_core::rules::strategy::assumed_spread;

/// The broker's offset from UTC (+3 h in US summer time), as gd-library uses it.
fn broker_offset(t: i64) -> i64 {
    fn days(y: i64, m: i64, d: i64) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
    }
    fn nth_sunday(y: i64, m: i64, n: i64) -> i64 {
        let first = days(y, m, 1);
        let wd = (first + 4).rem_euclid(7);
        first + (7 - wd) % 7 + 7 * (n - 1)
    }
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

fn read_m5(path: &str) -> Vec<Bar> {
    let text = std::fs::read_to_string(path).expect("read the M5 candles");
    let mut out: Vec<Bar> = Vec::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() < 7 {
            continue;
        }
        let num = |i: usize| f[i].trim().parse::<f64>().unwrap_or(f64::NAN);
        let Ok(t) = f[1].trim().parse::<i64>() else {
            continue;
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
    out
}

/// The library run's trial count and holdout-Sharpe spread, from its results.
fn library_trials(path: &str) -> (usize, f64) {
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read the results"))
            .expect("results JSON");
    let mut cells = Vec::new();
    let mut trials = 0usize;
    for rows in v["results"].as_object().expect("results").values() {
        for r in rows.as_array().into_iter().flatten() {
            if let Some(w) = r.get("walk_forward").filter(|w| !w.is_null()) {
                cells.push((
                    w["holdout_trades"].as_u64().unwrap_or(0) as usize,
                    w["holdout_sharpe"].as_f64().unwrap_or(0.0),
                ));
                trials = trials.max(w["trials"].as_u64().unwrap_or(0) as usize);
            }
        }
    }
    (trials, wf::trial_sharpe_sd(&wf::judged_sharpes(&cells)))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    assert_eq!(
        args.len(),
        3,
        "usage: btc_preset_replay BTCUSD_M5.csv RESULTS.json"
    );
    let bars = read_m5(&args[1]);
    let (trials, sd) = library_trials(&args[2]);
    let (from, to) = (bars[0].time, bars.last().unwrap().time);
    let offset = broker_offset(bars[bars.len() / 2].time);
    let price = bars.last().unwrap().close;
    let mut spec = SymbolSpec::btcusd();
    spec.symbol = "BTCUSD".into();
    spec.reference_price = price;
    if !(spec.margin_per_lot > 0.0) {
        spec.margin_per_lot = (price * spec.contract_size / 100.0).max(1.0);
    }
    spec.volume_max = spec.volume_max.max(1000.0);
    // Each leg of the candle's path in STEPS even steps: the replay fills a stop at the quote that
    // reaches it, so four ticks a candle would fill every stop at the candle's extreme.
    const STEPS: usize = 8;
    let make_ticks = || {
        let mut ticks = Vec::with_capacity(bars.len() * (3 * STEPS + 1));
        for b in &bars {
            let path = if b.close >= b.open {
                [b.open, b.low, b.high, b.close]
            } else {
                [b.open, b.high, b.low, b.close]
            };
            let mut prices = vec![path[0]];
            for leg in path.windows(2) {
                for s in 1..=STEPS {
                    prices.push(leg[0] + (leg[1] - leg[0]) * s as f64 / STEPS as f64);
                }
            }
            let gap = 300_000 / prices.len() as i64;
            for (k, bid) in prices.into_iter().enumerate() {
                ticks.push(Tick {
                    symbol: "BTCUSD".into(),
                    time_ms: b.time * 1000 + gap * k as i64,
                    bid,
                    ask: bid + assumed_spread(&spec, bid),
                });
            }
        }
        ticks
    };
    let costs = default_costs(&spec);
    println!(
        "BTCUSD M5 {} candles, {} to {} (UTC seconds), broker offset {} h; library trials {trials}, holdout Sharpe spread {sd:.3}",
        bars.len(),
        from,
        to,
        offset / 3600
    );
    for (label, h1_against) in [
        ("as the phone runs it (hourly exit on)", None),
        ("check: hourly exit off", Some(false)),
    ] {
        let mut st = talyon_core::rules::h1_breakout::preset(
            talyon_core::rules::h1_breakout::BTC_ID,
            "BTCUSD",
        )
        .expect("the BTC preset");
        st.enabled = true;
        st.exit_h1_against = h1_against;
        let req = Request {
            currency: "USD".into(),
            initial_balance: 1_000_000.0,
            risk_cap_pct: 10.0,
            stop_out_pct: 20.0,
            max_quote_age_ms: 7 * 86_400_000,
            execution_delay_ms: 0,
            server_offset_seconds: offset,
            trade_from_ms: 0,
            house: None,
            account_management_for_all: false,
            contracts: vec![Contract {
                tick_value_profit: spec.tick_value,
                commission_per_lot_per_side: 0.0,
                slippage_ticks: 0.25 * assumed_spread(&spec, price) / spec.tick_size,
                carry_long_per_day: 0.0,
                carry_short_per_day: 0.0,
                rollover_hour_utc: 0,
                triple_weekday: -1,
                spec: spec.clone(),
            }],
            strategies: vec![st.clone()],
            ticks: make_ticks(),
        };
        let out = portfolio::run(&req).expect("the replay");
        let mut trades: Vec<(i64, i64, f64, String)> = Vec::new();
        for t in &out.trades {
            let risk = (t.entry - t.initial_stop).abs();
            if !(risk > 0.0) {
                continue;
            }
            let sign = if t.side == Side::Buy { 1.0 } else { -1.0 };
            let (open_s, close_s) = (t.opened_ms / 1000, t.closed_ms / 1000);
            let pct = if t.side == Side::Buy {
                costs.swap_long
            } else {
                costs.swap_short
            };
            let swap_r =
                swap_nights(&costs, open_s, close_s, offset) * pct / 100.0 * t.entry / risk;
            trades.push((
                open_s,
                close_s,
                sign * (t.exit - t.entry) / risk + swap_r,
                t.reason.clone(),
            ));
        }
        let r: Vec<f64> = trades.iter().map(|t| t.2).collect();
        let total: f64 = r.iter().sum();
        let (wins, losses): (f64, f64) = (
            r.iter().filter(|x| **x > 0.0).sum(),
            -r.iter().filter(|x| **x < 0.0).sum::<f64>(),
        );
        let mid = from + (to - from) / 2;
        let half = |first: bool| -> (usize, f64) {
            let v: Vec<f64> = trades
                .iter()
                .filter(|t| (t.0 < mid) == first)
                .map(|t| t.2)
                .collect();
            (v.len(), v.iter().sum())
        };
        let ((n1, r1), (n2, r2)) = (half(true), half(false));
        let mut by_exit: Vec<(i64, f64)> = trades.iter().map(|t| (t.1, t.2)).collect();
        by_exit.sort_by_key(|t| t.0);
        let (cut, training, holdout) = wf::split(&by_exit, from, to);
        let w = wf::judge(cut, &training, &holdout, trials, sd);
        let mut reasons = std::collections::BTreeMap::<String, usize>::new();
        for t in &trades {
            *reasons.entry(t.3.clone()).or_default() += 1;
        }
        println!("\n== {label} ==");
        println!(
            "trades {}  R {:+.2}  PF {:.2}  win rate {:.0}%",
            r.len(),
            total,
            if losses > 0.0 {
                wins / losses
            } else {
                f64::INFINITY
            },
            100.0 * r.iter().filter(|x| **x > 0.0).count() as f64 / r.len().max(1) as f64
        );
        println!("first half {n1} trades {r1:+.2}R; second half {n2} trades {r2:+.2}R");
        println!("exits {reasons:?}; refused {:?}", out.rejected);
        println!(
            "walk-forward (cut {cut}): training {} trades {:+.2}R; holdout {} trades {:+.2}R PF {:.2} Sharpe {:.3}; deflated Sharpe {:.2} after {} trials",
            w.training_trades,
            w.training_r,
            w.holdout_trades,
            w.holdout_r,
            w.holdout_profit_factor,
            w.holdout_sharpe,
            w.deflated_sharpe,
            w.trials
        );
        println!(
            "verdict: {}",
            if w.passed {
                "PASSED".to_string()
            } else {
                format!("refused: {}", w.reason)
            }
        );
    }
}
