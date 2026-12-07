//! Do a channel's own calls win the way it says they do?
//!
//! No settings of ours are involved. Every message that states its own stop
//! and targets is walked tick by tick from the moment it was posted: it waits
//! for price to reach the channel's entry, then records which came first, the
//! channel's TP1 or the channel's SL, and how many of its targets printed
//! before the stop. That is the channel's own definition of a win, measured on
//! broker prices instead of taken from its results posts.
//!
//!     cargo run --release --bin gd-scorecard -- data/signals data/xauusd_ticks.csv

use std::fs;
use std::path::PathBuf;

use talyon_core::model::SymbolSpec;
use talyon_core::signals::parse::{Intent, read};
use talyon_core::signals::replay::{Quote, Series, Ticks, read_messages, read_tick_files};
use talyon_core::signals::{plan, profiles};

/// How long an entry may rest before the call is counted as never filled.
const FILL_WITHIN_S: i64 = 4 * 3600;
/// How long a filled call is followed before it is counted as unresolved.
const FOLLOW_FOR_S: i64 = 3 * 86_400;

#[derive(Default)]
struct Card {
    calls: usize,
    unfilled: usize,
    /// TP1 printed before the stop.
    tp1_first: usize,
    /// The stop came before any target.
    sl_first: usize,
    /// TP1 printed, then price went all the way back to the stop.
    tp1_then_sl: usize,
    unresolved: usize,
    /// Targets reached before the stop, summed, for the average.
    targets_reached: usize,
    /// Pips from entry to TP1 and to the stop, summed, for the average.
    tp1_pips: f64,
    sl_pips: f64,
}

/// `--symbol NAME` (default XAUUSD): the market the tick file holds. Gold
/// keeps the spec it always had; any other market's comes from its name.
fn research_spec(args: &[String]) -> (String, SymbolSpec) {
    let symbol = args
        .iter()
        .position(|a| a == "--symbol")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "XAUUSD".into());
    if symbol == "XAUUSD" {
        return (
            symbol,
            SymbolSpec {
                reference_price: 4300.0,
                ..SymbolSpec::xauusd()
            },
        );
    }
    let spec = talyon_core::rules::broker_terms::spec_for(&symbol, 0.0).unwrap_or_else(|| {
        eprintln!("{symbol}: no contract terms known for this market");
        std::process::exit(2)
    });
    (symbol, spec)
}
fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "data/signals".into());
    let tick_path = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "data/xauusd_ticks.csv".into());
    let (symbol, spec) = research_spec(&args);
    let pip = spec.pip_size();

    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    files.sort();
    let channels: Vec<_> = files
        .iter()
        .filter_map(|f| read_messages(f).ok().map(|m| (f.clone(), m)))
        .collect();
    let first_msg = channels
        .iter()
        .filter_map(|(_, (_, m))| m.first().map(|m| m.at))
        .min()
        .unwrap_or(0);
    let raw = read_tick_files(&tick_path, spec.point, (first_msg - 86_400) * 1000)?;
    let ticks = Ticks {
        ticks: &raw,
        point: spec.point,
    };
    let last = raw.last().map(|t| t.ms / 1000).unwrap_or(0);
    let list = args
        .iter()
        .position(|a| a == "--list")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.to_lowercase());

    println!(
        "{:<30} {:>5} {:>6} {:>8} {:>7} {:>9} {:>6} {:>6} {:>6} {:>6}",
        "channel",
        "calls",
        "filled",
        "TP1 1st",
        "SL 1st",
        "TP1 ->SL",
        "tgts",
        "tp1 p",
        "sl p",
        "open"
    );
    for (f, (name, msgs)) in &channels {
        let id: i64 = f
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.split('_').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let mut cfg = profiles::for_channel(id, name);
        cfg.symbols = vec![symbol.clone()];
        cfg.default_symbol = symbol.clone();
        let mut card = Card::default();
        let listing = list
            .as_ref()
            .is_some_and(|l| name.to_lowercase().contains(l.as_str()));
        for m in msgs.iter().filter(|m| m.at + FOLLOW_FOR_S <= last) {
            let start = ticks.seek(m.at);
            if start >= ticks.count() {
                continue;
            }
            let reference = ticks.at(start).mid();
            let Intent::Open(draft) = read(
                cfg.id,
                &m.text,
                &cfg.dialect,
                &cfg.default_symbol,
                reference,
            ) else {
                continue;
            };
            let Ok(p) = plan(&draft, &cfg, &spec, 100_000.0, reference, true) else {
                continue;
            };
            // Only calls that carry their own stop and targets: the claim is
            // about those, and anything else would be scoring our defaults.
            if p.stop_assumed || p.targets.is_empty() {
                continue;
            }
            card.calls += 1;
            let side = p.side;
            let sign = side.sign();
            // The entry price first reached: at market, or the nearest leg.
            let nearest = p.legs.iter().map(|l| l.entry).filter(|e| *e > 0.0).fold(
                None,
                |acc: Option<f64>, e| {
                    Some(acc.map_or(e, |a| if (e - a) * sign > 0.0 { e } else { a }))
                },
            );
            let at_market = p.legs.iter().any(|l| l.entry <= 0.0);
            let mut i = start;
            let entry = loop {
                if i >= ticks.count() {
                    break None;
                }
                let q = ticks.at(i);
                if q.time() - m.at > FILL_WITHIN_S {
                    break None;
                }
                if at_market {
                    break Some(q.entry_last(side));
                }
                if let Some(e) = nearest {
                    if (e - q.entry_best(side)) * sign >= 0.0 {
                        break Some(e);
                    }
                }
                i += 1;
            };
            let say = |what: String| {
                if listing {
                    let text = m.text.replace('\n', " / ");
                    println!(
                        "  {} UTC  #{:<5} {:?} SL {:.2} TP1 {:.2}  {what}  | {}",
                        utc(m.at),
                        m.id,
                        side,
                        p.stop,
                        p.targets[0],
                        text.chars().take(90).collect::<String>()
                    );
                }
            };
            let Some(entry) = entry else {
                card.unfilled += 1;
                say("never reached the entry".into());
                continue;
            };
            card.tp1_pips += (p.targets[0] - entry) * sign / pip;
            card.sl_pips += (entry - p.stop) * sign / pip;
            let mut reached = 0usize;
            let mut resolved = false;
            while i < ticks.count() {
                let q = ticks.at(i);
                if q.time() - m.at > FOLLOW_FOR_S {
                    break;
                }
                let px = q.exit_last(side);
                if (px - p.stop) * sign <= 0.0 {
                    say(format!(
                        "entry {entry:.2} -> STOP at {} after {} target(s)",
                        utc(q.time()),
                        reached
                    ));
                    if reached == 0 {
                        card.sl_first += 1;
                    } else {
                        card.tp1_then_sl += 1;
                    }
                    resolved = true;
                    break;
                }
                while reached < p.targets.len() && (px - p.targets[reached]) * sign >= 0.0 {
                    if reached == 0 {
                        card.tp1_first += 1;
                    }
                    reached += 1;
                }
                if reached == p.targets.len() {
                    say(format!(
                        "entry {entry:.2} -> ALL {} targets by {}",
                        reached,
                        utc(q.time())
                    ));
                    resolved = true;
                    break;
                }
                i += 1;
            }
            card.targets_reached += reached;
            if !resolved {
                say(format!(
                    "entry {entry:.2} -> {} target(s), stop never hit in 3 days",
                    reached
                ));
            }
            if !resolved && reached == 0 {
                card.unresolved += 1;
            }
        }
        let filled = card.calls - card.unfilled;
        let pct = |n: usize| {
            if filled > 0 {
                format!("{:.0}%", n as f64 * 100.0 / filled as f64)
            } else {
                "-".into()
            }
        };
        let avg = |x: f64| if filled > 0 { x / filled as f64 } else { 0.0 };
        println!(
            "{:<30} {:>5} {:>6} {:>8} {:>7} {:>9} {:>6.1} {:>6.0} {:>6.0} {:>6}",
            name.chars().take(30).collect::<String>(),
            card.calls,
            filled,
            pct(card.tp1_first),
            pct(card.sl_first),
            pct(card.tp1_then_sl),
            if filled > 0 {
                card.targets_reached as f64 / filled as f64
            } else {
                0.0
            },
            avg(card.tp1_pips),
            avg(card.sl_pips),
            card.unresolved
        );
    }
    println!("\nTP1 1st: TP1 printed before the stop (the channel's own 'win').");
    println!(
        "SL 1st: the stop came before any target. TP1 ->SL: TP1 printed, then the stop was hit."
    );
    println!(
        "tgts: average targets printed before the stop. tp1 p / sl p: average pips from entry to TP1 and to the stop."
    );
    Ok(())
}

/// Unix seconds as "2026-09-15 18:48:03".
fn utc(t: i64) -> String {
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}
