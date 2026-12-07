//! What the desk's reader makes of each message in a /signals/history export:
//! one line per message, oldest first, with the topic, the reading and the text.
//!
//!     cargo run -p gd-core --example read_history -- history.json [reference price]
use talyon_core::signals::parse::{self, Dialect, Intent};

fn main() {
    let path = std::env::args().nth(1).expect("history.json");
    let reference: f64 = std::env::args()
        .nth(2)
        .and_then(|v| v.parse().ok())
        .unwrap_or(3900.0);
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("json");
    let mut rows: Vec<&serde_json::Value> = rows.iter().collect();
    rows.sort_by_key(|r| r["message"]["at_ms"].as_i64().unwrap_or(0));
    let dialect = Dialect::default();
    for r in rows {
        let m = &r["message"];
        let text = m["text"].as_str().unwrap_or("");
        let id = m["channel_id"].as_i64().unwrap_or(0);
        let reading = match parse::read(id, text, &dialect, "XAUUSD", reference) {
            Intent::Open(d) => format!(
                "OPEN {} {:?} entries {:?}{}{} stop {:?} tps {:?} src {:?}",
                d.symbol,
                d.side,
                d.entries,
                if d.entry_is_range { " (range)" } else { "" },
                if d.market { " MARKET" } else { "" },
                d.stop,
                d.targets,
                d.source
            ),
            Intent::Manage(a) => format!("MANAGE {a:?}"),
            Intent::Again => "AGAIN".into(),
            Intent::AgainAt(p) => format!("AGAIN AT {p}"),
            Intent::None => "none".into(),
        };
        let layer = parse::read_layer(id, text, &dialect, reference)
            .map(|(e, _)| format!(" LAYER {e:?}"))
            .unwrap_or_default();
        println!(
            "#{} topic {} reply {} | {reading}{layer}\n    {}",
            m["message_id"],
            m["topic_id"],
            m["reply_to"],
            text.replace('\n', " / ")
        );
    }
}
