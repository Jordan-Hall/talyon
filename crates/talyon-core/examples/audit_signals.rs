//! Offline classification audit. Never constructs an engine or contacts a broker.
//! Usage: cargo run -p gd-core --example audit_signals -- HISTORY_DIR [CHANNELS_JSON]
//! Prices use a fixed diagnostic reference (4300), not historical market quotes.
use serde_json::json;
use talyon_core::signals::{
    ChannelConfig,
    parse::{Intent, parse},
    profiles,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().ok_or("history directory required")?;
    let configured: Vec<ChannelConfig> = match args.next() {
        Some(path) => serde_json::from_str(&std::fs::read_to_string(path)?)?,
        None => Vec::new(),
    };
    let profiles = profiles::known();
    let mut paths: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    paths.sort_by_key(|p| p.path());
    for path in paths {
        if path.path().extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        for (line, raw) in std::fs::read_to_string(path.path())?.lines().enumerate() {
            let row: serde_json::Value = serde_json::from_str(raw)
                .map_err(|e| format!("{}:{}: {e}", path.path().display(), line + 1))?;
            let id = row["channel_id"].as_i64().ok_or("missing channel_id")?;
            let text = row["text"].as_str().ok_or("missing text")?;
            let fallback = ChannelConfig::new(id, row["channel"].as_str().unwrap_or("unknown"));
            let actual = configured.iter().find(|c| c.id == id).unwrap_or(&fallback);
            let recommended = profiles.iter().find(|c| c.id == id).unwrap_or(actual);
            let symbol = if actual.default_symbol.is_empty() {
                "XAUUSD"
            } else {
                &actual.default_symbol
            };
            let reading = parse(text, &actual.dialect, symbol, 4300.0);
            let profiled = parse(text, &recommended.dialect, symbol, 4300.0);
            let kind = |i: &Intent| match i {
                Intent::Open(_) => "open",
                Intent::Manage(_) => "manage",
                Intent::Again | Intent::AgainAt(_) => "again",
                Intent::None => "none",
            };
            println!(
                "{}",
                json!({"channel_id": id, "channel": row["channel"], "id": row["id"],
                "date": row["date"], "reply_to": row["reply_to"], "configured": configured.iter().any(|c| c.id == id),
                "kind": kind(&reading), "profile_kind": kind(&profiled), "reading": reading})
            );
        }
    }
    Ok(())
}
