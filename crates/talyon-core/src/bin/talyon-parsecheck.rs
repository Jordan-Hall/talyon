//! Does what we place match what the channel actually said?
//!
//! Reads the exported history, runs each message through the channel's own
//! configured reading, and compares the plan against the numbers written in the
//! text. A channel whose messages mostly fail to read, or whose stop comes out
//! as ours rather than theirs, is one trading on assumptions.
//!
//!     cargo run --bin gd-parsecheck -- data/signals
use std::fs;
use std::path::Path;

use talyon_core::model::SymbolSpec;
use talyon_core::signals::parse::{Intent, parse};
use talyon_core::signals::{ChannelConfig, plan, profiles};

fn stated_number_after(text: &str, labels: &[&str]) -> Option<f64> {
    let low = text.to_lowercase();
    for l in labels {
        if let Some(i) = low.find(l) {
            let tail = &low[i + l.len()..];
            let mut num = String::new();
            for ch in tail.chars() {
                if ch.is_ascii_digit() || ch == '.' {
                    num.push(ch);
                } else if !num.is_empty() {
                    break;
                } else if ch == ':' || ch == '-' || ch == ' ' || ch == '\u{a0}' {
                    continue;
                } else {
                    break;
                }
            }
            if let Ok(v) = num.trim_end_matches('.').parse::<f64>() {
                if v > 100.0 {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "data/signals".into());
    // --dump: print every message read as an order, with the plan it became,
    // so a channel's reading can be checked line by line against its posts.
    let dump = std::env::args().any(|a| a == "--dump");
    let spec = SymbolSpec::xauusd();
    println!(
        "{:<34} {:>6} {:>6} {:>7} {:>8} {:>8}",
        "channel", "msgs", "orders", "ourSL", "SLmatch", "TPmatch"
    );
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    files.sort();
    for path in files
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
    {
        let Some(id) = file_channel_id(path) else {
            continue;
        };
        let cfg: ChannelConfig = profiles::for_channel(id, "");
        let raw = fs::read_to_string(path).unwrap_or_default();
        let (mut msgs, mut orders, mut assumed, mut sl_ok, mut sl_seen, mut tp_ok, mut tp_seen) =
            (0, 0, 0, 0, 0, 0, 0);
        let mut misses: Vec<String> = Vec::new();
        for line in raw.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let text = v.get("text").and_then(|t| t.as_str()).unwrap_or("");
            if text.trim().is_empty() {
                continue;
            }
            msgs += 1;
            // Price the shorthand against a number in the message itself so the
            // check does not depend on today's market.
            let reference = first_big_number(text).unwrap_or(4300.0);
            let Intent::Open(draft) = parse(text, &cfg.dialect, "XAUUSD", reference) else {
                continue;
            };
            let Ok(p) = plan(&draft, &cfg, &spec, 100_000.0, reference, false) else {
                continue;
            };
            orders += 1;
            if dump {
                let id = v.get("id").and_then(|x| x.as_i64()).unwrap_or(0);
                let date = v.get("date").and_then(|x| x.as_str()).unwrap_or("");
                let legs: Vec<String> = p.legs.iter().map(|l| format!("{:.1}", l.entry)).collect();
                let tps: Vec<String> = p.targets.iter().map(|t| format!("{:.1}", t)).collect();
                println!(
                    "  #{id} {} {:?} legs=[{}] sl={:.1}{} tp=[{}] :: {}",
                    &date[5..16],
                    p.side,
                    legs.join(","),
                    p.stop,
                    if p.stop_assumed { "*" } else { "" },
                    tps.join(","),
                    one_line(text).chars().take(110).collect::<String>()
                );
            }
            if p.stop_assumed {
                assumed += 1;
            }
            if let Some(said) = stated_number_after(text, &["sl", "s.l.", "stop loss"]) {
                sl_seen += 1;
                if (p.stop - said).abs() < 0.51 {
                    sl_ok += 1;
                } else if misses.len() < 2 {
                    misses.push(format!(
                        "      said SL {said} -> placed {:.2} | {}",
                        p.stop,
                        one_line(text)
                    ));
                }
            }
            if let Some(said) = stated_number_after(text, &["tp1", "tp 1", "take profit 1"]) {
                tp_seen += 1;
                if p.targets.first().is_some_and(|t| (t - said).abs() < 0.51) {
                    tp_ok += 1;
                }
            }
        }
        let pct = |a: i32, b: i32| {
            if b == 0 {
                "-".to_string()
            } else {
                format!("{}%", a * 100 / b)
            }
        };
        println!(
            "{:<34} {:>6} {:>6} {:>7} {:>8} {:>8}",
            short(path),
            msgs,
            orders,
            assumed,
            pct(sl_ok, sl_seen),
            pct(tp_ok, tp_seen)
        );
        for m in misses {
            println!("{m}");
        }
    }
}

fn one_line(t: &str) -> String {
    t.replace('\n', " | ").chars().take(70).collect()
}
fn first_big_number(t: &str) -> Option<f64> {
    let mut cur = String::new();
    for ch in t.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            cur.push(ch);
        } else {
            if let Ok(v) = cur.trim_end_matches('.').parse::<f64>() {
                if v > 1000.0 {
                    return Some(v);
                }
            }
            cur.clear();
        }
    }
    cur.trim_end_matches('.')
        .parse::<f64>()
        .ok()
        .filter(|v| *v > 1000.0)
}
fn file_channel_id(p: &Path) -> Option<i64> {
    p.file_name()?.to_str()?.split('_').next()?.parse().ok()
}
fn short(p: &Path) -> String {
    p.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .splitn(2, '_')
        .nth(1)
        .unwrap_or("?")
        .chars()
        .take(33)
        .collect()
}
