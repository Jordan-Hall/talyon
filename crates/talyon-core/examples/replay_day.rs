//! Every channel's calls replayed tick by tick with the desk's own settings,
//! one JSON line per trade: replay_day <signals dir> <ticks csv[,..]> <settings.json>
use serde_json::{Value, json};
use talyon_core::model::SymbolSpec;
use talyon_core::signals::replay::{Ticks, read_messages, read_tick_files, replay_on};
use talyon_core::signals::{ChannelConfig, profiles};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let settings: Value = serde_json::from_str(&std::fs::read_to_string(&a[3]).unwrap()).unwrap();
    let spec = SymbolSpec {
        reference_price: 4300.0,
        ..SymbolSpec::xauusd()
    };
    let raw = read_tick_files(&a[2], spec.point, 0).unwrap();
    let ticks = Ticks {
        ticks: &raw,
        point: spec.point,
    };
    for e in std::fs::read_dir(&a[1]).unwrap().flatten() {
        let path = e.path();
        let id: i64 = path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .split('_')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let (name, msgs) = read_messages(&path).unwrap();
        let profile = profiles::for_channel(id, &name);
        let mut cfg = settings["signal_channels"]
            .as_array()
            .and_then(|cs| cs.iter().find(|c| c["id"].as_i64() == Some(id)))
            .and_then(|c| serde_json::from_value::<ChannelConfig>(c.clone()).ok())
            .unwrap_or_else(|| profile.clone());
        if cfg.dialect.aliases.is_empty() {
            cfg.dialect.aliases = profile.dialect.aliases;
        }
        cfg.symbols = vec!["XAUUSD".into()];
        cfg.default_symbol = "XAUUSD".into();
        for t in replay_on(&msgs, &ticks, &cfg, &spec) {
            println!("{}", json!({"channel_id": id, "channel": name, "trade": t}));
        }
    }
}
