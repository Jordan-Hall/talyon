//! Write the frames a subscriber to every venue and kind would get from the
//! recorded fixture, one per line: the meta frame first, then backlog_end,
//! then the live frames. Client tests read the result.
//!
//! cargo run -p gd-orderflow --example dump_frames -- <out.jsonl>
use talyon_orderflow::engine::btc_three_venues;
use talyon_orderflow::frame::Encoder;
use talyon_orderflow::venues::BtcFeeds;
use talyon_orderflow::{Engine, VenueMask};

fn main() {
    let path = std::env::args().nth(1).expect("output path");
    let text = include_str!("../fixtures/btc-3venue.jsonl");
    let cfg = btc_three_venues("BTCUSD");
    let enc = Encoder::new(&cfg);
    let mut feeds = BtcFeeds::default();
    let mut engine = Engine::new(cfg.clone());
    let mut lines = vec![
        enc.meta(&cfg),
        "{\"type\":\"orderflow\",\"v\":1,\"sym\":\"BTCUSD\",\"k\":\"backlog_end\"}".to_string(),
    ];
    let mut out = Vec::new();
    let mut msgs = Vec::new();
    let mut last = 0;
    for l in text.lines().filter(|l| !l.is_empty()) {
        let j: serde_json::Value = serde_json::from_str(l).unwrap();
        let t = j["t"].as_i64().unwrap();
        msgs.clear();
        let v = feeds
            .read(
                j["v"].as_str().unwrap(),
                j["m"].as_str().unwrap(),
                t,
                &mut msgs,
            )
            .unwrap()
            .unwrap();
        for n in msgs.drain(..) {
            out.clear();
            engine.push(v, n, t, &mut out);
            lines.extend(out.iter().filter_map(|o| enc.encode(o, VenueMask::ALL, t)));
        }
        last = t;
    }
    out.clear();
    engine.advance(last + 61_000, &mut out);
    lines.extend(
        out.iter()
            .filter_map(|o| enc.encode(o, VenueMask::ALL, last + 61_000)),
    );
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    println!("{} frames to {path}", lines.len());
}
