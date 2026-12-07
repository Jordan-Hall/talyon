//! Every message in the history with what its channel's reader made of it, one JSON line each.
use talyon_core::signals::parse::{Dialect, Intent, read};
use talyon_core::signals::replay::read_messages;
fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "data/signals-full".into());
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let path = e.path();
        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        let id: i64 = stem
            .split('_')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let Ok((_, msgs)) = read_messages(&path) else {
            continue;
        };
        for m in msgs {
            let got = match read(id, &m.text, &Dialect::default(), "XAUUSD", 4300.0) {
                Intent::Open(_) => "open".to_string(),
                Intent::Manage(a) => format!("{a:?}"),
                Intent::Again => "again".to_string(),
                Intent::AgainAt(p) => format!("again at {p}"),
                Intent::None => String::new(),
            };
            println!(
                "{}",
                serde_json::json!({"channel_id": id, "id": m.id, "read": got})
            );
        }
    }
}
