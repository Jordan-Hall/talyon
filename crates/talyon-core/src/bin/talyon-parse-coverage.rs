//! Does each channel's reader still read the channel as it wrote months ago?
//!
//! The hand labels are each channel's latest messages, so a reader fitted to
//! them can miss a format the channel used earlier (bare calls with no stop,
//! before it moved to full blocks). This walks a channel's whole
//! history, month by month, and counts the messages that look like a call -- a
//! side word and a price in a short message -- against what the reader makes
//! of them, then prints the ones it does not read as an order or a layer.
//!
//!     cargo run --release --bin gd-parse-coverage -- data/signals-full [data/audit/settings.json] [--show 8] [--channel NAME]
//!
//! `--by-topic` (a forum export with a "topic" on each message, FORUM
//! TRADES): per topic, the messages that carry a trading word (buy, sell,
//! SL, TP, layer, close, partial, BE, entry...) and how the reader reads
//! them -- order, layer, instruction, "the call again" -- and the ones it reads
//! as nothing, which are the reader's worklist (most are results and chat).
//! `--bars a.csv,b.csv` gives the candles shorthand is read against.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use talyon_core::signals::parse::{
    Action, Context, InContext, Intent, in_context, read, read_layer,
};
use talyon_core::signals::replay::read_messages;
use talyon_core::signals::{ChannelConfig, profiles};

fn looks_like_call(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '.')
        .filter(|w| !w.is_empty())
        .collect();
    let side = words.iter().any(|w| *w == "buy" || *w == "sell");
    let price = words.iter().any(|w| {
        w.len() >= 2
            && w.chars().all(|c| c.is_ascii_digit() || c == '.')
            && w.chars().next().is_some_and(|c| c.is_ascii_digit())
    });
    side && price && words.len() <= 30
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "data/signals-full".into());
    let settings_path = args
        .get(2)
        .filter(|a| !a.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| "data/audit/settings.json".into());
    let show: usize = args
        .iter()
        .position(|a| a == "--show")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(8);
    let only = args
        .iter()
        .position(|a| a == "--channel")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.to_lowercase());
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&settings_path).unwrap_or_default())
            .unwrap_or_default();

    let bars = args
        .iter()
        .position(|a| a == "--bars")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "data/xauusd_m1_from_ticks.csv,data/xauusd_m5.csv".into());
    let mut closes: Vec<(i64, f64)> = bars
        .split(',')
        .map(str::trim)
        .flat_map(|p| {
            fs::read_to_string(p)
                .unwrap_or_default()
                .lines()
                .skip(1)
                .filter_map(|l| {
                    let f: Vec<&str> = l.split(',').collect();
                    Some((f.get(1)?.parse().ok()?, f.get(5)?.parse().ok()?))
                })
                .collect::<Vec<(i64, f64)>>()
        })
        .collect();
    closes.sort_by_key(|c| c.0);
    closes.dedup_by_key(|c| c.0);
    let market_at = |t: i64| {
        let i = closes.partition_point(|c| c.0 <= t);
        (i > 0 && t - closes[i - 1].0 < 3 * 86_400).then(|| closes[i - 1].1)
    };

    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    files.sort();
    println!(
        "{:<34} {:>7} {:>8} {:>6} {:>6} {:>6}  {:>6}",
        "channel / month", "msgs", "callish", "order", "layer", "other", "read%"
    );
    for path in files {
        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        if only
            .as_ref()
            .is_some_and(|o| !stem.to_lowercase().contains(o.as_str()))
        {
            continue;
        }
        let Ok((name, messages)) = read_messages(&path) else {
            continue;
        };
        let id: i64 = stem
            .split('_')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let profile = profiles::for_channel(id, &name);
        let mut cfg = settings
            .get("signal_channels")
            .and_then(|c| c.as_array())
            .and_then(|cs| {
                cs.iter()
                    .find(|c| c.get("id").and_then(|i| i.as_i64()) == Some(id))
            })
            .and_then(|c| serde_json::from_value::<ChannelConfig>(c.clone()).ok())
            .unwrap_or_else(|| profile.clone());
        if cfg.dialect.aliases.is_empty() {
            cfg.dialect.aliases = profile.dialect.aliases;
        }
        if args.iter().any(|a| a == "--by-topic") {
            by_topic(&name, &messages, &cfg, &market_at, show);
            continue;
        }
        // month -> (messages, call-like, read as order, as layer, other, missed samples)
        let mut months: BTreeMap<String, (usize, usize, usize, usize, usize, Vec<String>)> =
            BTreeMap::new();
        let mut reference = 4300.0;
        for m in &messages {
            if let Some(p) = market_at(m.at) {
                reference = p;
            }
            let month = chrono_month(m.at);
            let e = months.entry(month).or_default();
            e.0 += 1;
            if !looks_like_call(&m.text) {
                continue;
            }
            e.1 += 1;
            if read_layer(cfg.id, &m.text, &cfg.dialect, reference).is_some() {
                e.3 += 1;
            } else if matches!(
                read(
                    cfg.id,
                    &m.text,
                    &cfg.dialect,
                    &cfg.default_symbol,
                    reference
                ),
                Intent::Open(_) | Intent::Again | Intent::AgainAt(_)
            ) {
                e.2 += 1;
            } else {
                e.4 += 1;
                if e.5.len() < show {
                    e.5.push(format!(
                        "#{} {}",
                        m.id,
                        m.text
                            .replace('\n', " / ")
                            .chars()
                            .take(100)
                            .collect::<String>()
                    ));
                }
            }
        }
        println!("{name}");
        for (month, (n, callish, order, layer, other, missed)) in &months {
            let pct = if *callish == 0 {
                "-".to_string()
            } else {
                format!("{:.0}%", (order + layer) as f64 * 100.0 / *callish as f64)
            };
            println!(
                "  {:<32} {:>7} {:>8} {:>6} {:>6} {:>6}  {:>6}",
                month, n, callish, order, layer, other, pct
            );
            for s in missed {
                println!("      not read: {s}");
            }
        }
    }
    Ok(())
}

/// A trading word, whole: what a message that might be an instruction has.
fn trading_words(text: &str) -> bool {
    const WORDS: &[&str] = &[
        "buy",
        "sell",
        "sl",
        "tp",
        "tp1",
        "tp2",
        "layer",
        "layering",
        "close",
        "partial",
        "partials",
        "be",
        "breakeven",
        "entry",
        "stop",
        "cancel",
        "limit",
        "limits",
        "risk free",
        "re enter",
        "reenter",
        "hold",
    ];
    let lower = text.to_lowercase();
    WORDS.iter().any(|w| {
        lower.match_indices(w).any(|(at, _)| {
            let b = lower.as_bytes();
            let end = at + w.len();
            (at == 0 || !b[at - 1].is_ascii_alphanumeric())
                && (end >= b.len() || !b[end].is_ascii_alphanumeric())
        })
    })
}

/// `--by-topic`: each forum topic's messages with a trading word, by how the
/// reader reads them, as the desk reads them (in order, with what came before).
fn by_topic(
    name: &str,
    messages: &[talyon_core::signals::replay::Message],
    cfg: &ChannelConfig,
    market_at: &dyn Fn(i64) -> Option<f64>,
    show: usize,
) {
    // topic -> (messages, with a trading word, order, layer, instruction, again, nothing, samples)
    let mut topics: BTreeMap<i64, (usize, usize, usize, usize, usize, usize, usize, Vec<String>)> =
        BTreeMap::new();
    let mut context = Context::default();
    let mut reference = 4300.0;
    for m in messages {
        if let Some(p) = market_at(m.at) {
            reference = p;
        }
        let text = match in_context(
            cfg.id,
            &m.text,
            &cfg.dialect,
            &cfg.default_symbol,
            reference,
            m.at,
            &mut context,
        ) {
            InContext::Skip => continue,
            InContext::ReadAs { text, .. } => text,
            InContext::AsWritten => m.text.clone(),
        };
        let e = topics.entry(m.topic.unwrap_or(0)).or_default();
        e.0 += 1;
        if !trading_words(&text) {
            continue;
        }
        e.1 += 1;
        if read_layer(cfg.id, &text, &cfg.dialect, reference).is_some() {
            e.3 += 1;
            continue;
        }
        match read(cfg.id, &text, &cfg.dialect, &cfg.default_symbol, reference) {
            Intent::Open(_) => e.2 += 1,
            Intent::Again | Intent::AgainAt(_) => e.5 += 1,
            Intent::Manage(a)
                if a.iter().any(|x| {
                    !matches!(
                        x,
                        Action::TargetHit(_) | Action::CancelPending | Action::EntryMissed
                    )
                }) =>
            {
                e.4 += 1
            }
            _ => {
                e.6 += 1;
                if e.7.len() < show {
                    e.7.push(format!(
                        "#{} {}",
                        m.id,
                        text.replace('\n', " / ")
                            .chars()
                            .take(110)
                            .collect::<String>()
                    ));
                }
            }
        }
    }
    println!("{name}");
    println!(
        "  {:>6} {:>7} {:>9} {:>6} {:>6} {:>6} {:>6} {:>8}",
        "topic", "msgs", "trading", "order", "layer", "manage", "again", "nothing"
    );
    for (topic, (n, words, order, layer, manage, again, nothing, samples)) in &topics {
        println!(
            "  {:>6} {:>7} {:>9} {:>6} {:>6} {:>6} {:>6} {:>8}",
            topic, n, words, order, layer, manage, again, nothing
        );
        for s in samples {
            println!("      nothing: {s}");
        }
    }
}

/// "2026-07" from unix seconds.
fn chrono_month(at: i64) -> String {
    let days = at.div_euclid(86_400);
    // Civil-from-days (Howard Hinnant), enough for a month label.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y}-{m:02}")
}
