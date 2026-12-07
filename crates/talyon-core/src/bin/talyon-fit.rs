//! Choose each channel's settings from what it actually did.
//!
//! Every channel gets the same treatment: split its history in two, search a
//! grid of settings on the first part, and report what those settings then did
//! on the second part, which the search never saw. The second number is the
//! only one worth anything. A setting that looks wonderful in the search and
//! ordinary out of sample was fitted to noise, and the report says so rather
//! than quietly presenting the flattering half.
//!
//! Channels with too few trades to split are not fitted at all. They get the
//! defaults and a line saying why, because twenty trades will happily "prove"
//! whatever you were hoping for.
//!
//!     cargo run --bin gd-fit -- data/signals data/bars/XAUUSD_M1.csv
//!     cargo run --bin gd-fit -- data/signals data/bars/XAUUSD_M1.csv --write config/channels.json

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use talyon_core::model::SymbolSpec;
use talyon_core::signals::replay::{
    Bar, Message, Result_, read_bars as bars, read_messages as messages, replay, summarise,
};
use talyon_core::signals::{AfterBreakeven, ChannelConfig, Mode};

/// Below this many trades in the training half, a channel is not fitted.
const ENOUGH_TO_FIT: usize = 40;

fn gold() -> SymbolSpec {
    SymbolSpec {
        reference_price: 4300.0,
        symbol: "XAUUSD".into(),
        digits: 2,
        point: 0.01,
        tick_size: 0.01,
        tick_value: 1.0,
        volume_min: 0.01,
        volume_step: 0.01,
        volume_max: 100.0,
        contract_size: 100.0,
        ..Default::default()
    }
}

/// The settings worth arguing about. Everything else is left at its default,
/// because a grid that searches everything finds a story in anything.
fn grid() -> Vec<ChannelConfig> {
    let mut out = Vec::new();
    for stop in [40.0, 60.0, 100.0, 150.0] {
        for be in [10.0, 20.0, 30.0, 50.0] {
            for trail in [20.0, 30.0, 50.0] {
                for after in [AfterBreakeven::Trail, AfterBreakeven::Hold] {
                    let mut c = ChannelConfig::new(0, "");
                    c.mode = Mode::Notify;
                    c.default_symbol = "XAUUSD".into();
                    c.default_stop_pips = stop;
                    c.breakeven_at_pips = be;
                    c.trail_pips = trail;
                    c.after_breakeven = after;
                    out.push(c);
                }
            }
        }
    }
    out
}

fn describe(c: &ChannelConfig) -> String {
    format!(
        "sl {:.0}  be {:.0}  trail {:.0} {}",
        c.default_stop_pips,
        c.breakeven_at_pips,
        c.trail_pips,
        match c.after_breakeven {
            AfterBreakeven::Hold => "hold",
            AfterBreakeven::Trail => "trail",
            AfterBreakeven::BankHalfThenTrail => "bank half",
        }
    )
}

fn line(r: &Result_) -> String {
    format!(
        "{:>5} trades  {:>8.0} pips  {:>5.0}% won  pf {:>5.2}  avg {:>6.1}  dd {:>7.0}",
        r.trades,
        r.pips,
        r.win_rate(),
        r.profit_factor().min(99.99),
        r.average(),
        r.drawdown
    )
}

/// A channel's settings, with the evidence that chose them and a mode that
/// follows from it.
///
/// A channel that lost money on the half of its history nobody fitted to comes
/// out switched off. Not deleted, not hidden — off, with the number that says
/// why, so turning it on is a decision someone makes rather than a default
/// nobody looked at.
fn decided(cfg: &ChannelConfig, holdout: &Result_, why: &str) -> serde_json::Value {
    let mut c = cfg.clone();
    let convincing = holdout.trades >= 10 && holdout.pips > 0.0 && holdout.profit_factor() > 1.1;
    c.mode = if convincing { Mode::Notify } else { Mode::Off };
    let mut v = serde_json::to_value(&c).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.insert("evidence".into(), serde_json::json!({
            "why": why,
            "holdout_trades": holdout.trades,
            "holdout_pips": (holdout.pips * 10.0).round() / 10.0,
            "holdout_win_rate": (holdout.win_rate() * 10.0).round() / 10.0,
            "holdout_profit_factor": (holdout.profit_factor().min(99.99) * 100.0).round() / 100.0,
            "holdout_drawdown_pips": holdout.drawdown.round(),
        }));
    }
    v
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "data/signals".into());
    let bar_path = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "data/bars/XAUUSD_M1.csv".into());
    let write_to = args
        .iter()
        .position(|a| a == "--write")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let report = args
        .iter()
        .position(|a| a == "--report")
        .and_then(|i| args.get(i + 1))
        .cloned();
    // channel, settings, first 70%, last 30%
    let mut surface: Vec<(String, ChannelConfig, Result_, Result_)> = Vec::new();

    let all_bars = bars(Path::new(&bar_path))?;
    println!("{} bars from {}\n", all_bars.len(), bar_path);
    let spec = gold();

    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    files.sort();

    let mut chosen: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    for f in &files {
        let (name, msgs) = messages(f)?;
        if msgs.is_empty() {
            continue;
        }
        let id: i64 = f
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.split('_').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);

        // Split by time, not by trade: the second half has to be a period the
        // search never looked at.
        let first = msgs.first().map(|m| m.at).unwrap_or(0);
        let last = msgs.last().map(|m| m.at).unwrap_or(0);
        let cut = first + (last - first) * 7 / 10;
        let (train_msgs, test_msgs): (Vec<Message>, Vec<Message>) =
            msgs.iter().cloned().partition(|m| m.at <= cut);
        let train_bars: Vec<Bar> = all_bars.iter().copied().filter(|b| b.time <= cut).collect();
        let test_bars: Vec<Bar> = all_bars.iter().copied().filter(|b| b.time > cut).collect();

        // The channel's own profile: how it writes an order, and how it writes
        // about one. A channel with no profile gets the generic reading.
        let mut baseline = talyon_core::signals::profiles::for_channel(id, &name);
        baseline.default_symbol = "XAUUSD".into();
        baseline.mode = Mode::Notify;
        let base_trades = replay(&train_msgs, &train_bars, &baseline, &spec);
        println!("=== {name}");
        // The biggest results are where a misread price shows up: a gold scalp
        // channel does not make five hundred pips on a trade, and a backtest
        // that quietly counts one is worse than no backtest.
        if std::env::args().any(|a| a == "--outliers") {
            let mut by_size = base_trades.clone();
            by_size.sort_by(|a, b| b.pips.abs().partial_cmp(&a.pips.abs()).unwrap());
            for t in by_size.iter().take(4) {
                let near = train_msgs
                    .iter()
                    .filter(|m| m.at <= t.opened_at && t.opened_at - m.at < 120)
                    .next_back()
                    .map(|m| m.text.replace('\n', " / "))
                    .unwrap_or_default();
                println!(
                    "  outlier {:>8.0} pips  {} -> {}  {} legs  {:?}  | {}",
                    t.pips,
                    t.entry,
                    t.exit,
                    t.legs,
                    t.reason,
                    near.chars().take(110).collect::<String>()
                );
            }
        }
        if base_trades.len() < ENOUGH_TO_FIT {
            println!(
                "  {} trades in the first 70% — too few to fit, so it keeps the defaults.",
                base_trades.len()
            );
            println!("  default   {}", line(&summarise(&base_trades)));
            let out = replay(&test_msgs, &test_bars, &baseline, &spec);
            println!("  holdout   {}", line(&summarise(&out)));
            chosen.insert(
                name.clone(),
                decided(&baseline, &summarise(&out), "too few trades to fit"),
            );
            println!();
            continue;
        }

        let mut best: Option<(ChannelConfig, Result_)> = None;
        for cand in grid() {
            let _ = &cand;
            // Search only the numbers, on top of the channel's own reading:
            // the dialect is not something to fit, it is something to get right.
            let mut c = baseline.clone();
            c.default_stop_pips = cand.default_stop_pips;
            c.breakeven_at_pips = cand.breakeven_at_pips;
            c.trail_pips = cand.trail_pips;
            c.after_breakeven = cand.after_breakeven;
            c.mode = Mode::Notify;
            let r = summarise(&replay(&train_msgs, &train_bars, &c, &spec));
            // Total pips, but only from a setting that traded enough to mean
            // something: a grid point that takes four trades can top any table.
            if r.trades < ENOUGH_TO_FIT / 2 {
                continue;
            }
            // Every cell is kept, not only the winner. A single best number
            // says nothing about whether the setting next to it was nearly as
            // good or catastrophic, and that shape is the thing worth reading.
            if report.is_some() {
                let h = summarise(&replay(&test_msgs, &test_bars, &c, &spec));
                surface.push((name.clone(), c.clone(), r.clone(), h));
            }
            if best.as_ref().map(|(_, b)| r.pips > b.pips).unwrap_or(true) {
                best = Some((c, r));
            }
        }
        let Some((cfg, train)) = best else {
            println!("  nothing in the grid traded enough to judge.\n");
            continue;
        };
        let test = summarise(&replay(&test_msgs, &test_bars, &cfg, &spec));
        let base_test = summarise(&replay(&test_msgs, &test_bars, &baseline, &spec));
        println!("  fitted    {}", describe(&cfg));
        println!("  in-sample {}", line(&train));
        println!("  holdout   {}", line(&test));
        println!(
            "  defaults  {}   (holdout, for comparison)",
            line(&base_test)
        );
        if test.pips <= base_test.pips {
            println!("  ! the fit did not beat the defaults out of sample — keeping the defaults.");
            chosen.insert(
                name.clone(),
                decided(
                    &baseline,
                    &base_test,
                    "the fit did not beat the defaults out of sample",
                ),
            );
        } else {
            chosen.insert(
                name.clone(),
                decided(&cfg, &test, "fitted, and it held up out of sample"),
            );
        }
        println!();
    }

    if let Some(path) = report {
        write_report(&path, &surface, &chosen)?;
        println!("breakdown written to {path}");
    }

    if let Some(path) = write_to {
        let json = serde_json::to_string_pretty(&chosen).unwrap_or_default();
        if let Some(parent) = Path::new(&path).parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&path, json)?;
        println!("written to {path}");
    }
    Ok(())
}

/// Write the whole search, not the winner.
///
/// A single chosen row invites exactly the objection it deserves: pick the best
/// cell out of ninety-six and of course it looks good. What answers that is the
/// surface around it — whether the settings either side did nearly as well,
/// whether the holdout agreed with the fit, and how wide the spread was between
/// the best cell and the worst. A channel whose good result sits alone on a
/// cliff has been fitted to noise, and that is visible here and nowhere else.
fn write_report(
    path: &str,
    surface: &[(String, ChannelConfig, Result_, Result_)],
    chosen: &BTreeMap<String, serde_json::Value>,
) -> std::io::Result<()> {
    let mut out = String::new();
    out.push_str("# Every setting, per channel\n\n");
    out.push_str(
        "Each channel's settings were searched on the **first 70%** of its history\n\
         and every one of them re-run on the **last 30%**, which the search never\n\
         saw. This is that whole search rather than the row that won it.\n\n\
         Read the *spread* before the top row. Where the good cells cluster\n\
         together the setting is real; where one cell stands alone the search has\n\
         found noise, and the holdout column is what tells the two apart. A `pf`\n\
         under 1 lost money.\n\n",
    );

    let mut channels: Vec<&String> = surface.iter().map(|(n, ..)| n).collect();
    channels.dedup();
    for name in channels {
        let mut rows: Vec<&(String, ChannelConfig, Result_, Result_)> =
            surface.iter().filter(|(n, ..)| n == name).collect();
        if rows.is_empty() {
            continue;
        }
        rows.sort_by(|a, b| {
            b.3.pips
                .partial_cmp(&a.3.pips)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        out.push_str(&format!("## {name}\n\n"));
        if let Some(v) = chosen.get(name) {
            let mode = v.get("mode").and_then(|m| m.as_str()).unwrap_or("off");
            let why = v
                .get("evidence")
                .and_then(|e| e.get("why"))
                .and_then(|w| w.as_str())
                .unwrap_or("");
            out.push_str(&format!("**Running: {mode}** — {why}.\n\n"));
        }

        let holdout_positive = rows.iter().filter(|r| r.3.pips > 0.0).count();
        let best = rows.first().map(|r| r.3.pips).unwrap_or(0.0);
        let worst = rows.last().map(|r| r.3.pips).unwrap_or(0.0);
        out.push_str(&format!(
            "{} of {} settings made money out of sample; the spread between the best \
             and the worst was {:.0} pips.\n\n",
            holdout_positive,
            rows.len(),
            best - worst
        ));

        out.push_str("| sl | be | trail | after | fit trades | fit pips | fit pf | holdout trades | holdout pips | holdout pf | holdout dd |\n");
        out.push_str("|---|---|---|---|---|---|---|---|---|---|---|\n");
        for (_, c, train, test) in rows {
            out.push_str(&format!(
                "| {:.0} | {:.0} | {:.0} | {} | {} | {:.0} | {:.2} | {} | {:.0} | {:.2} | {:.0} |\n",
                c.default_stop_pips,
                c.breakeven_at_pips,
                c.trail_pips,
                match c.after_breakeven {
                    AfterBreakeven::Hold => "hold",
                    AfterBreakeven::Trail => "trail",
                    AfterBreakeven::BankHalfThenTrail => "bank half",
                },
                train.trades,
                train.pips,
                train.profit_factor().min(99.99),
                test.trades,
                test.pips,
                test.profit_factor().min(99.99),
                test.drawdown,
            ));
        }
        out.push('\n');
    }

    out.push_str(
        "## What the replay assumes\n\n\
         Within a minute bar the **stop is checked before the target**, because a bar\n\
         that touches both says nothing about which came first. Anything still open\n\
         when the history ends is closed at the last price. Spread and slippage are\n\
         not modelled, so every row here is better than the same settings would have\n\
         been in the market — which matters most for the tight-stop rows, where a\n\
         couple of pips of spread is a large share of the risk.\n",
    );

    if let Some(parent) = Path::new(path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(path, out)
}
