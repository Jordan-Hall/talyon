//! Every message in the history that reads as EntryMissed, for review.
use talyon_core::signals::parse::{Action, Dialect, Intent, read};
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
        let Ok((name, msgs)) = read_messages(&path) else {
            continue;
        };
        for m in msgs {
            if let Intent::Manage(a) = read(id, &m.text, &Dialect::default(), "XAUUSD", 4300.0) {
                if a.contains(&Action::EntryMissed) {
                    println!(
                        "{:<22} #{:<5} {}",
                        name.chars().take(22).collect::<String>(),
                        m.id,
                        m.text
                            .replace('\n', " / ")
                            .chars()
                            .take(110)
                            .collect::<String>()
                    );
                }
            }
        }
    }
}
