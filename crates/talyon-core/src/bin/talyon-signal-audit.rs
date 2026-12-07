//! Which real signals does the parser throw away?
//!
//! Replays every message the desk has received through the reading each
//! channel is live-configured with, and lists the ones that name a direction
//! yet come out as "not a signal". Those are the candidates for a missed trade.
//! A heads-up ("BUY NOW") followed within two minutes by a real order from the
//! same channel is not a miss -- that order is what gets traded -- so it is
//! counted separately. The second table answers the question that matters
//! more: of the messages that ARE orders, what did the desk actually do?
//!
//!     cargo run --bin gd-signal-audit -- data/audit/journal.jsonl data/audit/settings.json
use std::collections::BTreeMap;
use std::fs;

use talyon_core::signals::ChannelConfig;
use talyon_core::signals::parse::{Intent, parse};

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case(word))
}

fn names_direction(text: &str) -> bool {
    ["buy", "sell", "long", "short", "buying", "selling"]
        .iter()
        .any(|w| has_word(text, w))
}

fn has_number(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .any(|w| w.len() >= 2 && w.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

fn main() {
    let mut args = std::env::args().skip(1);
    let journal = args
        .next()
        .unwrap_or_else(|| "data/audit/journal.jsonl".into());
    let settings = args
        .next()
        .unwrap_or_else(|| "data/audit/settings.json".into());
    let show_all = std::env::args().any(|a| a == "--all");

    let settings: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings).expect("settings"))
            .expect("settings json");
    let channels: Vec<ChannelConfig> =
        serde_json::from_value(settings["signal_channels"].clone()).expect("signal_channels");
    let by_id: BTreeMap<i64, ChannelConfig> = channels.into_iter().map(|c| (c.id, c)).collect();

    #[derive(Default)]
    struct Tally {
        messages: usize,
        open: usize,
        manage: usize,
        none: usize,
        suspect: usize,
    }
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut suspects: Vec<String> = Vec::new();

    struct Seen {
        channel: i64,
        at_ms: i64,
        open: bool,
    }
    let mut rows: Vec<(serde_json::Value, Intent)> = Vec::new();
    for line in fs::read_to_string(&journal).expect("journal").lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let id = v["channel_id"].as_i64().unwrap_or(0);
        let Some(cfg) = by_id.get(&id) else { continue };
        let intent = parse(
            v["text"].as_str().unwrap_or(""),
            &cfg.dialect,
            &cfg.default_symbol,
            4330.0,
        );
        rows.push((v, intent));
    }
    let seen: Vec<Seen> = rows
        .iter()
        .map(|(v, i)| Seen {
            channel: v["channel_id"].as_i64().unwrap_or(0),
            at_ms: v["at_ms"].as_i64().unwrap_or(0),
            open: matches!(i, Intent::Open(_)),
        })
        .collect();
    let mut outcomes: BTreeMap<String, usize> = BTreeMap::new();
    let mut heads_up = 0;

    for (v, intent) in &rows {
        let text = v["text"].as_str().unwrap_or("");
        let cfg = &by_id[&v["channel_id"].as_i64().unwrap_or(0)];
        let t = tallies.entry(cfg.name.clone()).or_default();
        t.messages += 1;
        match intent {
            Intent::Open(_) | Intent::Again | Intent::AgainAt(_) => t.open += 1,
            Intent::Manage(_) => t.manage += 1,
            Intent::None => t.none += 1,
        }
        let recorded = v["_outcome"].as_str().unwrap_or("");
        if matches!(intent, Intent::Open(_)) {
            let o: serde_json::Value = serde_json::from_str(recorded).unwrap_or_default();
            let reason = o["reason"]
                .as_str()
                .map(|r| r.chars().take(48).collect::<String>())
                .unwrap_or_else(|| o["reason"].to_string());
            let key = format!(
                "{:<9} {}",
                o["outcome"].as_str().unwrap_or("?"),
                if o["reason"].is_null() {
                    String::new()
                } else {
                    reason
                }
            );
            *outcomes.entry(key).or_default() += 1;
        }
        let candidate = matches!(intent, Intent::None)
            && names_direction(text)
            && (has_number(text) || has_word(text, "now"));
        if !candidate && !show_all {
            continue;
        }
        let channel = v["channel_id"].as_i64().unwrap_or(0);
        let at = v["at_ms"].as_i64().unwrap_or(0);
        let followed = seen
            .iter()
            .any(|s| s.channel == channel && s.open && s.at_ms >= at && s.at_ms - at <= 120_000);
        if candidate && followed {
            heads_up += 1;
            continue;
        }
        if candidate {
            t.suspect += 1;
        }
        let one_line: String = text.replace('\n', " / ").chars().take(160).collect();
        suspects.push(format!(
            "{:<28} #{:<5} {:<40} {}",
            cfg.name.chars().take(28).collect::<String>(),
            v["message_id"].as_i64().unwrap_or(0),
            recorded.chars().take(40).collect::<String>(),
            one_line
        ));
    }

    println!(
        "{:<34} {:>6} {:>6} {:>6} {:>6} {:>8}",
        "channel", "msgs", "open", "manage", "none", "SUSPECT"
    );
    let mut total_suspect = 0;
    for (name, t) in &tallies {
        println!(
            "{:<34} {:>6} {:>6} {:>6} {:>6} {:>8}",
            name.chars().take(34).collect::<String>(),
            t.messages,
            t.open,
            t.manage,
            t.none,
            t.suspect
        );
        total_suspect += t.suspect;
    }
    println!("\nWhat the desk did with the messages that read as orders:");
    let mut outcome_list: Vec<_> = outcomes.into_iter().collect();
    outcome_list.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, n) in outcome_list {
        println!("  {n:>5}  {k}");
    }
    println!("\n{heads_up} heads-up(s) followed within two minutes by a real order (not misses).");
    println!(
        "{total_suspect} message(s) name a direction and a level (or \"now\") but read as not-a-signal:\n"
    );
    for s in &suspects {
        println!("{s}");
    }
}
