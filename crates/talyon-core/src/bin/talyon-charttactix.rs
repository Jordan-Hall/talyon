//! Benchmarks all 6 ChartTactix educational-center concepts on real multi-year
//! broker H1/H4 data after realistic broker spreads & swap costs:
//!
//!   gd-charttactix DATA_DIR
//!
//! 1. New setups vs baselines: BprRetest vs IfvgRetest, BreakerRetest &
//!    UnicornModel vs OrderBlock, OutAndInSweep & CrtInIrl vs LiquiditySweep.
//! 2. Filter A/B study on FvgRetest, OrderBlock, StructureBreak:
//!    +AwayFromOpposingFvg, +FvgOrderFlow, +DailyCandleBias, +FullEngulfing vs
//!    +Engulfing, and the combined BOE Stack.
//! 3. Multi-symbol SMT Divergence matrix across 3 positively correlated pairs
//!    (EURUSD/GBPUSD, EURJPY/GBPJPY, NAS100/SP500) and 3 negatively correlated
//!    pairs (EURUSD/USDCAD, EURUSD/USDJPY, XAUUSD/USDJPY), comparing Raw SMT,
//!    +FullEngulfing, +TwoSwingStop, +HTF IRL, and All Combined.
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use talyon_core::markup::{self, config::MarkupConfig, ranker::Ranker};
use talyon_core::model::{Bar, SymbolSpec};
use talyon_core::research::setups::{Model, Setup};
use talyon_core::research::smt::{SmtConfig, replay_smt};
use talyon_core::rules::confirm::{CandlePattern, Confirmation};
use talyon_core::rules::strategy::{
    Backtest, BacktestOptions, Entry, StopMode, Strategy, backtest_with,
};
use talyon_core::signals::replay::bootstrap_sum_ci;

fn main() {
    if let Err(e) = run() {
        eprintln!("gd-charttactix: {e}");
        std::process::exit(1);
    }
}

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

fn read_broker_csv(path: &Path) -> Result<(Vec<Bar>, f64), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    let mut spreads = Vec::new();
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
        if f.len() >= 7 {
            if let Ok(sp) = f[6].trim().parse::<f64>() {
                if sp > 0.0 {
                    spreads.push(sp);
                }
            }
        }
    }
    spreads.sort_by(|a, b| a.total_cmp(b));
    let med_pts = spreads.get(spreads.len() / 2).copied().unwrap_or(0.0);
    Ok((out, med_pts))
}

fn resample(bars: &[Bar], step: i64, offset: i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for b in bars {
        let open = (b.time + offset).div_euclid(step) * step - offset;
        match out.last_mut() {
            Some(x) if x.time == open => {
                x.high = x.high.max(b.high);
                x.low = x.low.min(b.low);
                x.close = b.close;
                x.volume += b.volume;
            }
            _ => out.push(Bar { time: open, ..*b }),
        }
    }
    out
}

fn spec_for(symbol: &str, ref_price: f64) -> SymbolSpec {
    if let Some(t) = talyon_core::rules::broker_terms::terms_for(symbol) {
        return t.spec(ref_price);
    }
    match symbol {
        "XAUUSD" => SymbolSpec {
            symbol: "XAUUSD".into(),
            digits: 2,
            point: 0.01,
            contract_size: 100.0,
            volume_min: 0.01,
            volume_max: 100.0,
            volume_step: 0.01,
            ..Default::default()
        },
        "NAS100" | "SP500" | "GER40" => SymbolSpec {
            symbol: symbol.into(),
            digits: 2,
            point: 0.01,
            contract_size: 1.0,
            volume_min: 0.01,
            volume_max: 100.0,
            volume_step: 0.01,
            ..Default::default()
        },
        s if s.ends_with("JPY") => SymbolSpec {
            symbol: s.into(),
            digits: 3,
            point: 0.001,
            contract_size: 100_000.0,
            volume_min: 0.01,
            volume_max: 100.0,
            volume_step: 0.01,
            ..Default::default()
        },
        _ => SymbolSpec {
            symbol: symbol.into(),
            digits: 5,
            point: 0.00001,
            contract_size: 100_000.0,
            volume_min: 0.01,
            volume_max: 100.0,
            volume_step: 0.01,
            ..Default::default()
        },
    }
}

#[derive(Default, Clone)]
struct Agg {
    trades: usize,
    wins: usize,
    total_r: f64,
    first_r: f64,
    second_r: f64,
    gross_win: f64,
    gross_loss: f64,
    max_dd: f64,
    rs: Vec<f64>,
}

impl Agg {
    fn add_backtest(&mut self, bt: &Backtest) {
        self.trades += bt.trades;
        self.wins += bt.wins;
        self.total_r += bt.total_r;
        self.first_r += bt.first_half_r;
        self.second_r += bt.second_half_r;
        self.gross_win += bt.gross_win_r;
        self.gross_loss += bt.gross_loss_r;
        self.max_dd = self.max_dd.max(bt.max_drawdown_r);
        let mut prev = 0.0;
        for &c in &bt.curve {
            self.rs.push(c - prev);
            prev = c;
        }
    }
    fn pf(&self) -> f64 {
        if self.gross_loss > 0.0 {
            self.gross_win / self.gross_loss
        } else if self.gross_win > 0.0 {
            99.0
        } else {
            0.0
        }
    }
    fn win_pct(&self) -> f64 {
        if self.trades > 0 {
            100.0 * self.wins as f64 / self.trades as f64
        } else {
            0.0
        }
    }
    fn ci_str(&self) -> String {
        match bootstrap_sum_ci(&self.rs, 400, 42) {
            Some(ci) => format!("[{:+.1}, {:+.1}]", ci.low, ci.high),
            None => "n<10".into(),
        }
    }
}

fn base_strategy(id: &str, tf: &str, entry: Entry, confirmations: Vec<Confirmation>) -> Strategy {
    Strategy {
        id: id.into(),
        name: id.into(),
        enabled: true,
        timeframe: tf.into(),
        entry,
        with_bias_only: false,
        stop: StopMode::LastSwing { pad_atr: 0.1 },
        tp_r: 2.0,
        cooldown_bars: 2,
        confirmations,
        ..Default::default()
    }
}

fn run_batch(
    symbol: &str,
    tf: &str,
    bars: &[Bar],
    spec: &SymbolSpec,
    offset: i64,
    strategies: &[Strategy],
) -> Vec<Backtest> {
    let cfg = MarkupConfig::default();
    let ranker = Ranker::default();
    let shared: Mutex<HashMap<usize, Arc<OnceLock<markup::Markup>>>> = Mutex::new(HashMap::new());
    let other: Mutex<HashMap<(usize, i64, i64), markup::Markup>> = Mutex::new(HashMap::new());
    let compute = |w: &[Bar]| -> markup::Markup {
        let from = w.len().saturating_sub(350);
        let wtf = w
            .windows(2)
            .map(|p| p[1].time - p[0].time)
            .filter(|&d| d > 0)
            .min()
            .unwrap_or(3600);
        let tf_name = match wtf {
            d if d >= 86_400 => "D1",
            d if d >= 14_400 => "H4",
            d if d >= 3_600 => "H1",
            _ => tf,
        };
        markup::compute(symbol, tf_name, &w[from..], spec, &cfg, &ranker)
            .with_periods(&markup::periods::daily_from_bars(&w[from..], offset))
    };
    let costs = talyon_core::rules::broker_terms::terms_for(symbol)
        .and_then(|t| t.costs())
        .unwrap_or_else(|| talyon_core::rules::backtest_costs::default_costs(spec));

    strategies
        .iter()
        .map(|st| {
            let markup_at = |w: &[Bar]| -> markup::Markup {
                let n = w.len();
                let on_series = n > 0
                    && n <= bars.len()
                    && w[0].time == bars[0].time
                    && w[n - 1].time == bars[n - 1].time;
                if !on_series {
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
                let cell = shared.lock().unwrap().entry(n).or_default().clone();
                cell.get_or_init(|| compute(w)).clone()
            };
            let warmup = st.bars_needed().min(bars.len() / 4).max(120);
            let opts = BacktestOptions {
                costs: Some(costs.clone()),
                ..Default::default()
            };
            backtest_with(
                st, symbol, tf, bars, spec, &markup_at, offset, warmup, &opts,
            )
        })
        .collect()
}

fn run() -> Result<(), String> {
    let data = std::env::args().nth(1).unwrap_or_else(|| "data".into());
    let bars_dir = Path::new(&data).join("bars");
    let offset = 2 * 3600;
    let symbols = ["XAUUSD", "EURUSD", "GBPUSD", "NAS100", "SP500", "GER40"];
    // Load H1 bars (cap at last 8,000 H1 bars ~= 1.5 years for fast, clean multi-symbol runs;
    // H4 resampled from the FULL ~16,900 H1 bars ~= 3 full years!).
    let mut full_h1: HashMap<String, (Vec<Bar>, f64)> = HashMap::new();
    for sym in [
        "XAUUSD", "EURUSD", "GBPUSD", "AUDUSD", "EURJPY", "GBPJPY", "USDCAD", "USDJPY", "NAS100",
        "SP500", "GER40",
    ] {
        let p = bars_dir.join(format!("{}_h1_broker_time.csv", sym.to_lowercase()));
        if p.exists() {
            full_h1.insert(sym.into(), read_broker_csv(&p)?);
        }
    }

    println!("# ChartTactix Quantitative Audit (Real Broker Data After Costs)\n");

    // === BENCHMARK A: New Setups vs Baselines on H4 (full ~3 years, ~4200 bars per symbol) ===
    let setup_defs: Vec<(&str, Entry)> = vec![
        (
            "FvgRetest (baseline)",
            Entry::Research {
                model: Model {
                    setup: Setup::FvgRetest,
                    lookback: 20,
                    ..Default::default()
                },
            },
        ),
        (
            "IfvgRetest (baseline)",
            Entry::Research {
                model: Model {
                    setup: Setup::IfvgRetest,
                    lookback: 20,
                    ..Default::default()
                },
            },
        ),
        (
            "BprRetest (ChartTactix)",
            Entry::Research {
                model: Model {
                    setup: Setup::BprRetest,
                    lookback: 30,
                    ..Default::default()
                },
            },
        ),
        (
            "OrderBlock (baseline)",
            Entry::OrderBlock {
                pivot: 2,
                max_age: 60,
                fresh: true,
            },
        ),
        (
            "BreakerRetest (ChartTactix)",
            Entry::Research {
                model: Model {
                    setup: Setup::BreakerRetest,
                    lookback: 60,
                    ..Default::default()
                },
            },
        ),
        (
            "UnicornModel (ChartTactix)",
            Entry::Research {
                model: Model {
                    setup: Setup::UnicornModel,
                    lookback: 60,
                    ..Default::default()
                },
            },
        ),
        (
            "LiquiditySweep (baseline)",
            Entry::Research {
                model: Model {
                    setup: Setup::LiquiditySweep,
                    lookback: 20,
                    ..Default::default()
                },
            },
        ),
        (
            "OutAndInSweep (ChartTactix)",
            Entry::Research {
                model: Model {
                    setup: Setup::OutAndInSweep,
                    lookback: 20,
                    ..Default::default()
                },
            },
        ),
        (
            "CrtInIrl (ChartTactix)",
            Entry::Research {
                model: Model {
                    setup: Setup::CrtInIrl,
                    lookback: 20,
                    ..Default::default()
                },
            },
        ),
    ];

    for tf_label in ["H4", "H1"] {
        let step = if tf_label == "H4" { 14_400 } else { 3_600 };
        let sts: Vec<Strategy> = setup_defs
            .iter()
            .map(|(name, entry)| base_strategy(name, tf_label, entry.clone(), vec![]))
            .collect();
        let mut aggs: Vec<Agg> = vec![Agg::default(); sts.len()];
        let mut per_sym_rows: Vec<(String, String, usize, f64, f64, f64, f64)> = Vec::new();
        for sym in symbols {
            let Some((raw_h1, _)) = full_h1.get(sym) else {
                continue;
            };
            let bars = if tf_label == "H4" {
                resample(raw_h1, step, offset)
            } else {
                let start = raw_h1.len().saturating_sub(5_000);
                raw_h1[start..].to_vec()
            };
            let spec = spec_for(sym, bars.last().map(|b| b.close).unwrap_or(1.0));
            let res = run_batch(sym, tf_label, &bars, &spec, offset, &sts);
            for (k, bt) in res.iter().enumerate() {
                aggs[k].add_backtest(bt);
                let pf = if bt.gross_loss_r > 0.0 {
                    bt.gross_win_r / bt.gross_loss_r
                } else {
                    0.0
                };
                if bt.trades >= 15 && bt.first_half_r > 0.0 && bt.second_half_r > 0.0 {
                    per_sym_rows.push((
                        sts[k].id.clone(),
                        sym.into(),
                        bt.trades,
                        bt.total_r,
                        bt.first_half_r,
                        bt.second_half_r,
                        pf,
                    ));
                }
            }
        }
        println!("## Benchmark A ({tf_label}) — Setups vs Baselines across 6 core markets\n");
        println!(
            "| Setup | Trades | Win% | Total R | 1st Half R | 2nd Half R (OOS) | PF | MaxDD R | 95% Boot CI |"
        );
        println!("|---|---:|---:|---:|---:|---:|---:|---:|---|");
        for (k, (name, _)) in setup_defs.iter().enumerate() {
            let a = &aggs[k];
            println!(
                "| {name} | {} | {:.1}% | {:+.2} | {:+.2} | {:+.2} | {:.2} | {:.1} | {} |",
                a.trades,
                a.win_pct(),
                a.total_r,
                a.first_r,
                a.second_r,
                a.pf(),
                a.max_dd,
                a.ci_str()
            );
        }
        if !per_sym_rows.is_empty() {
            println!("\nSingle-market cells positive in BOTH halves ({tf_label}, >=15 trades):");
            for (s, sym, n, tot, h1, h2, pf) in per_sym_rows {
                println!(
                    "- `{s}` on `{sym}`: {n} trades, total {tot:+.2}R (H1 {h1:+.2}R, OOS H2 {h2:+.2}R, PF {pf:.2})"
                );
            }
        }
        println!();
    }

    // === BENCHMARK B: Filter A/B Study on H4 across 6 core markets ===
    let filter_variants: Vec<(&str, Vec<Confirmation>)> = vec![
        ("Baseline (none)", vec![]),
        (
            "+AwayFromOpposingFvg (1.5 ATR)",
            vec![Confirmation::AwayFromOpposingFvg {
                max_atr: 1.5,
                timeframe: String::new(),
            }],
        ),
        (
            "+AwayFromOpposingFvg (1.5 ATR + D1)",
            vec![Confirmation::AwayFromOpposingFvg {
                max_atr: 1.5,
                timeframe: "D1".into(),
            }],
        ),
        (
            "+FvgOrderFlow (H4, 30)",
            vec![Confirmation::FvgOrderFlow {
                timeframe: String::new(),
                lookback: 30,
            }],
        ),
        (
            "+DailyCandleBias (D1)",
            vec![Confirmation::DailyCandleBias {
                timeframe: "D1".into(),
            }],
        ),
        (
            "+Engulfing (body)",
            vec![Confirmation::Candle {
                pattern: CandlePattern::Engulfing,
            }],
        ),
        (
            "+FullEngulfing (wick)",
            vec![Confirmation::Candle {
                pattern: CandlePattern::FullEngulfing,
            }],
        ),
        (
            "+BOE Stack (D1 bias + FVG flow + no opp FVG)",
            vec![
                Confirmation::DailyCandleBias {
                    timeframe: "D1".into(),
                },
                Confirmation::FvgOrderFlow {
                    timeframe: String::new(),
                    lookback: 30,
                },
                Confirmation::AwayFromOpposingFvg {
                    max_atr: 1.5,
                    timeframe: "D1".into(),
                },
            ],
        ),
    ];
    let base_entries: Vec<(&str, Entry)> = vec![
        (
            "FvgRetest",
            Entry::Research {
                model: Model {
                    setup: Setup::FvgRetest,
                    lookback: 20,
                    ..Default::default()
                },
            },
        ),
        (
            "OrderBlock",
            Entry::OrderBlock {
                pivot: 2,
                max_age: 60,
                fresh: true,
            },
        ),
        (
            "StructureBreak",
            Entry::StructureBreak {
                kinds: vec!["bos".into(), "choch".into()],
            },
        ),
    ];

    println!(
        "## Benchmark B (H4) — ChartTactix Filter A/B Impact (Pooled across FvgRetest + OrderBlock + StructureBreak, 6 markets)\n"
    );
    let mut filter_aggs: Vec<Agg> = vec![Agg::default(); filter_variants.len()];
    let mut sts_b = Vec::new();
    let mut map_idx = Vec::new();
    for (ei, (ename, entry)) in base_entries.iter().enumerate() {
        for (fi, (fname, confs)) in filter_variants.iter().enumerate() {
            sts_b.push(base_strategy(
                &format!("{ename} {fname}"),
                "H4",
                entry.clone(),
                confs.clone(),
            ));
            map_idx.push((ei, fi));
        }
    }
    for sym in symbols {
        let Some((raw_h1, _)) = full_h1.get(sym) else {
            continue;
        };
        let bars = resample(raw_h1, 14_400, offset);
        let spec = spec_for(sym, bars.last().map(|b| b.close).unwrap_or(1.0));
        let res = run_batch(sym, "H4", &bars, &spec, offset, &sts_b);
        for (idx, bt) in res.iter().enumerate() {
            let (_, fi) = map_idx[idx];
            filter_aggs[fi].add_backtest(bt);
        }
    }
    println!(
        "| Filter Variant | Trades | Win% | Avg R/Trade | Total R | 1st Half R | 2nd Half R (OOS) | PF | 95% Boot CI |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---|");
    for (fi, (fname, _)) in filter_variants.iter().enumerate() {
        let a = &filter_aggs[fi];
        let avg = if a.trades > 0 {
            a.total_r / a.trades as f64
        } else {
            0.0
        };
        println!(
            "| {fname} | {} | {:.1}% | {:+.3} | {:+.2} | {:+.2} | {:+.2} | {:.2} | {} |",
            a.trades,
            a.win_pct(),
            avg,
            a.total_r,
            a.first_r,
            a.second_r,
            a.pf(),
            a.ci_str()
        );
    }
    println!();

    // === BENCHMARK C: Multi-Symbol SMT Divergence Matrix (Full H1, real median spreads) ===
    let smt_pairs = [
        ("EURUSD", "GBPUSD", false, "Positive"),
        ("EURJPY", "GBPJPY", false, "Positive"),
        ("NAS100", "SP500", false, "Positive"),
        ("EURUSD", "USDCAD", true, "Negative (USD inv)"),
        ("EURUSD", "USDJPY", true, "Negative (USD inv)"),
        ("XAUUSD", "USDJPY", true, "Negative (Gold vs JPY)"),
    ];
    let smt_modes = [
        ("Raw SMT", false, false, false),
        ("+FullEngulfing", true, false, false),
        ("+TwoSwingStop", false, true, false),
        ("+HTF IRL (H4 FVG)", false, false, true),
        ("+All Combined", true, true, true),
    ];

    println!(
        "## Benchmark C (H1 Full History) — Multi-Symbol SMT Divergence Matrix (After Real Median Spread)\n"
    );
    println!(
        "| Pair | Corr | Mode | Trades | Win% | Total R | 1st Half R | 2nd Half R (OOS) | PF | MaxDD R | 95% Boot CI |"
    );
    println!("|---|---|---|---:|---:|---:|---:|---:|---:|---:|---|");
    for (p_sym, q_sym, inv, corr) in smt_pairs {
        let (Some((p_bars, p_med_pts)), Some((q_bars, _))) =
            (full_h1.get(p_sym), full_h1.get(q_sym))
        else {
            continue;
        };
        let spec = spec_for(p_sym, p_bars.last().map(|b| b.close).unwrap_or(1.0));
        let spread_px = p_med_pts * spec.point;
        let mid_time = p_bars[p_bars.len() / 2].time;
        for (mname, eng, two_sw, irl) in smt_modes {
            let rep = replay_smt(
                p_sym,
                q_sym,
                p_bars,
                q_bars,
                SmtConfig {
                    lookback: 20,
                    stop_atr: 1.0,
                    target_r: 2.0,
                    spread: spread_px,
                    inverted_peer: inv,
                    require_full_engulfing: eng,
                    two_swing_stop: two_sw,
                    require_htf_irl: irl,
                },
            );
            let mut h1 = 0.0;
            let mut h2 = 0.0;
            let mut rs = Vec::with_capacity(rep.sample.len());
            for tr in &rep.sample {
                rs.push(tr.r);
                if tr.entry_time < mid_time {
                    h1 += tr.r;
                } else {
                    h2 += tr.r;
                }
            }
            let win_pct = if rep.trades > 0 {
                100.0 * rep.wins as f64 / rep.trades as f64
            } else {
                0.0
            };
            let ci = match bootstrap_sum_ci(&rs, 400, 42) {
                Some(c) => format!("[{:+.1}, {:+.1}]", c.low, c.high),
                None => "n<10".into(),
            };
            println!(
                "| {p_sym}/{q_sym} | {corr} | {mname} | {} | {:.1}% | {:+.2} | {:+.2} | {:+.2} | {:.2} | {:.1} | {ci} |",
                rep.trades, win_pct, rep.total_r, h1, h2, rep.profit_factor, rep.max_drawdown_r
            );
        }
    }

    Ok(())
}
