//! Are we listening when a channel talks a trade through?
//!
//! Every message a channel posts while one of its calls is still live is read
//! the way the desk reads it: an instruction for the open trade, a layer to
//! add, a new order, or nothing. The ones read as nothing that use the words
//! of trade management ("close", "collect", "relayer", "BE") are listed, since
//! those are where we would be ignoring the channel.
//!
//!     cargo run --bin gd-followups -- data/signals-full data/audit/settings.json [--show 25]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use talyon_core::signals::parse::{Intent, read, read_layer};
use talyon_core::signals::replay::read_messages;
use talyon_core::signals::{ChannelConfig, profiles};

/// How long after a call its channel is taken to still be talking about it.
const LIVE_FOR_S: i64 = 6 * 3600;
const MANAGEMENT_WORDS: &[&str] = &[
    "close",
    "out",
    "exit",
    "collect",
    "take",
    "partial",
    "secure",
    "be",
    "breakeven",
    "b/e",
    "relayer",
    "re",
    "layer",
    "hold",
    "cut",
    "sl",
    "stop",
    "tp",
    "profit",
    "cancel",
    "risk free",
    "move",
];

fn live_config(settings: &serde_json::Value, id: i64, name: &str) -> ChannelConfig {
    let profile = profiles::for_channel(id, name);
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
    cfg
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "data/signals-full".into());
    let settings_path = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "data/audit/settings.json".into());
    let show: usize = args
        .iter()
        .position(|a| a == "--show")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(12);
    let settings: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings_path)?).unwrap_or_default();

    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    files.sort();

    println!(
        "{:<30} {:>6} {:>7} {:>6} {:>6} {:>7} {:>9}",
        "channel", "calls", "follow", "manage", "layer", "nothing", "sounds-mgmt"
    );
    let mut missed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut actions: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for f in &files {
        let (name, msgs) = read_messages(f)?;
        let id: i64 = f
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.split('_').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let cfg = live_config(&settings, id, &name);
        let (mut calls, mut follow, mut manage, mut layer, mut nothing, mut sounds) =
            (0, 0, 0, 0, 0, 0);
        let mut live_until = i64::MIN;
        let mut reference = 4300.0;
        for m in &msgs {
            // The price shorthand needs a reference; the last full price the
            // channel wrote is close enough to read "38" as 4338.
            if let Some(p) = m
                .text
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .filter_map(|w| w.parse::<f64>().ok())
                .find(|p| (1000.0..10000.0).contains(p))
            {
                reference = p;
            }
            let intent = read(
                cfg.id,
                &m.text,
                &cfg.dialect,
                &cfg.default_symbol,
                reference,
            );
            if matches!(intent, Intent::Open(_))
                && read_layer(cfg.id, &m.text, &cfg.dialect, reference).is_none()
            {
                calls += 1;
                live_until = m.at + LIVE_FOR_S;
                continue;
            }
            if m.at > live_until {
                continue;
            }
            follow += 1;
            if read_layer(cfg.id, &m.text, &cfg.dialect, reference).is_some() {
                layer += 1;
                *actions
                    .entry(name.clone())
                    .or_default()
                    .entry("AddLayer".into())
                    .or_default() += 1;
                continue;
            }
            match intent {
                Intent::Manage(a) => {
                    manage += 1;
                    for x in a {
                        let k = format!("{x:?}");
                        let k = k.split(['(', ' ', '{']).next().unwrap_or("").to_string();
                        *actions
                            .entry(name.clone())
                            .or_default()
                            .entry(k)
                            .or_default() += 1;
                    }
                }
                _ => {
                    nothing += 1;
                    let lower = m.text.to_lowercase();
                    let hit = MANAGEMENT_WORDS.iter().find(|w| {
                        lower.match_indices(*w).any(|(i, _)| {
                            let b = lower.as_bytes();
                            let before = i == 0 || !b[i - 1].is_ascii_alphanumeric();
                            let after =
                                i + w.len() >= b.len() || !b[i + w.len()].is_ascii_alphanumeric();
                            before && after
                        })
                    });
                    if let Some(w) = hit {
                        sounds += 1;
                        let line = format!(
                            "[{w}] #{} {}",
                            m.id,
                            m.text
                                .replace('\n', " / ")
                                .chars()
                                .take(120)
                                .collect::<String>()
                        );
                        missed.entry(name.clone()).or_default().push(line);
                    }
                }
            }
        }
        println!(
            "{:<30} {:>6} {:>7} {:>6} {:>6} {:>7} {:>9}",
            name.chars().take(30).collect::<String>(),
            calls,
            follow,
            manage,
            layer,
            nothing,
            sounds
        );
    }
    println!("\nWhat the follow-ups were read as:");
    for (name, a) in &actions {
        let list: Vec<String> = a.iter().map(|(k, v)| format!("{k} {v}")).collect();
        println!(
            "  {:<30} {}",
            name.chars().take(30).collect::<String>(),
            list.join(", ")
        );
    }
    println!("\nRead as nothing, but using management words (first {show} per channel):");
    for (name, lines) in &missed {
        println!("  == {name} ({} messages)", lines.len());
        for l in lines.iter().take(show) {
            println!("    {l}");
        }
    }
    Ok(())
}
