//! What a channel actually posts, measured with the parser that will trade it.
//!
//! Before a single configuration number is worth arguing about, two questions
//! have to be answered per channel: how much of what it posts is a trade at
//! all, and how much of that does the parser read. Guessing at either produces
//! a backtest of an imaginary channel.
//!
//! So this replays an export through the same code the engine runs and reports
//! what it found — including, deliberately, the messages that look like signals
//! and did not parse. That list is the work queue for each channel's dialect.
//!
//!     cargo run --bin gd-signals -- profile data/signals
//!     cargo run --bin gd-signals -- profile data/signals --misses 20

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use talyon_core::signals::parse::{Dialect, Intent, parse};

#[derive(Default)]
struct Profile {
    channel: String,
    messages: usize,
    opens: usize,
    manages: usize,
    ignored: usize,
    with_stop: usize,
    with_target: usize,
    market: usize,
    ranges: usize,
    layered: usize,
    sized: usize,
    symbols: BTreeMap<String, usize>,
    /// Messages that read like a trade to a person but not to the parser.
    misses: Vec<String>,
}

/// A message nobody would call chat: it names a direction and quotes a price.
fn looks_like_a_signal(text: &str) -> bool {
    let lower = text.to_lowercase();
    let directional = ["buy", "sell", "long", "short"]
        .iter()
        .any(|w| lower.contains(w));
    let priced = text.chars().filter(|c| c.is_ascii_digit()).count() >= 4;
    directional && priced
}

fn profile(
    path: &Path,
    dialect: &Dialect,
    known: &str,
    reference: f64,
) -> std::io::Result<Profile> {
    let raw = fs::read_to_string(path)?;
    let mut p = Profile::default();
    for line in raw.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let text = v.get("text").and_then(|t| t.as_str()).unwrap_or("");
        if p.channel.is_empty() {
            p.channel = v
                .get("channel")
                .and_then(|t| t.as_str())
                .unwrap_or("?")
                .to_string();
        }
        p.messages += 1;
        match parse(text, dialect, known, reference) {
            Intent::Open(d) => {
                p.opens += 1;
                if d.stop.is_some() {
                    p.with_stop += 1;
                }
                if !d.targets.is_empty() {
                    p.with_target += 1;
                }
                if d.market {
                    p.market += 1;
                }
                if d.entry_is_range {
                    p.ranges += 1;
                }
                if d.entries.len() > 1 {
                    p.layered += 1;
                }
                if d.size_multiple != 1.0 {
                    p.sized += 1;
                }
                *p.symbols.entry(d.symbol).or_default() += 1;
            }
            Intent::Manage(_) | Intent::Again | Intent::AgainAt(_) => p.manages += 1,
            Intent::None => {
                p.ignored += 1;
                if looks_like_a_signal(text) {
                    p.misses.push(text.replace('\n', " ⏎ "));
                }
            }
        }
    }
    Ok(p)
}

fn pct(n: usize, of: usize) -> f64 {
    if of == 0 {
        0.0
    } else {
        n as f64 * 100.0 / of as f64
    }
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "data/signals".to_string());
    let show_misses: usize = args
        .iter()
        .position(|a| a == "--misses")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);

    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    files.sort();

    // No dialect and no assumed symbol: this is the baseline, and the point is
    // to find out where the generic reading falls short per channel.
    let dialect = Dialect::default();
    println!(
        "{:<34} {:>7} {:>7} {:>7} {:>7} {:>6} {:>6} {:>6} {:>6}",
        "channel", "msgs", "trades", "manage", "miss?", "sl%", "tp%", "layer", "mkt"
    );
    let mut all = Vec::new();
    for f in &files {
        let p = profile(f, &dialect, "XAUUSD", 4300.0)?;
        println!(
            "{:<34} {:>7} {:>7} {:>7} {:>7} {:>5.0}% {:>5.0}% {:>6} {:>6}",
            p.channel.chars().take(34).collect::<String>(),
            p.messages,
            p.opens,
            p.manages,
            p.misses.len(),
            pct(p.with_stop, p.opens),
            pct(p.with_target, p.opens),
            p.layered,
            p.market,
        );
        all.push(p);
    }

    for p in &all {
        if p.misses.is_empty() && p.symbols.is_empty() {
            continue;
        }
        println!("\n=== {} ===", p.channel);
        if !p.symbols.is_empty() {
            let syms: Vec<String> = p.symbols.iter().map(|(s, n)| format!("{s} {n}")).collect();
            println!("  symbols: {}", syms.join(", "));
        }
        println!(
            "  ranges {}  layered {}  stated size {}",
            p.ranges, p.layered, p.sized
        );
        for m in p.misses.iter().take(show_misses) {
            println!("  miss: {}", m.chars().take(160).collect::<String>());
        }
        if p.misses.len() > show_misses {
            println!("  … and {} more", p.misses.len() - show_misses);
        }
    }
    Ok(())
}
