//! Throughput of the readers + engine over the recorded fixture, and the
//! frame bytes a subscriber would receive per second of market time.
//!
//! cargo run --release -p gd-orderflow --example replay_bench
use std::time::Instant;

use talyon_orderflow::engine::btc_three_venues;
use talyon_orderflow::frame::{Encoder, Kinds};
use talyon_orderflow::venues::BtcFeeds;
use talyon_orderflow::{Engine, Output, VenueMask};

fn main() {
    let text = include_str!("../fixtures/btc-3venue.jsonl");
    let lines: Vec<(String, i64, String)> = text
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let j: serde_json::Value = serde_json::from_str(l).unwrap();
            (
                j["v"].as_str().unwrap().to_string(),
                j["t"].as_i64().unwrap(),
                j["m"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let span_ms = lines.last().unwrap().1 - lines[0].1;
    let rounds = 20;
    let mut events = 0u64;
    let mut engine_ns = 0u128;
    let mut read_ns = 0u128;
    let mut frames = 0u64;
    let mut bytes = [0u64; 8];
    let cfg = btc_three_venues("BTCUSD");
    let enc = Encoder::new(&cfg);
    for _ in 0..rounds {
        let mut feeds = BtcFeeds::default();
        let mut engine = Engine::new(cfg.clone());
        let mut out: Vec<Output> = Vec::new();
        let mut msgs = Vec::new();
        for (v, t, m) in &lines {
            msgs.clear();
            let a = Instant::now();
            let venue = feeds.read(v, m, *t, &mut msgs).unwrap().unwrap();
            read_ns += a.elapsed().as_nanos();
            let b = Instant::now();
            for n in msgs.drain(..) {
                events += 1;
                engine.push(venue, n, *t, &mut out);
            }
            engine_ns += b.elapsed().as_nanos();
        }
        for o in &out {
            let kind = Kinds::of(o);
            if kind == 0 {
                continue;
            }
            if let Some(f) = enc.encode(o, VenueMask::ALL, 0) {
                frames += 1;
                bytes[kind.trailing_zeros() as usize] += f.len() as u64;
            }
        }
    }
    let secs = (span_ms as f64 / 1000.0) * rounds as f64;
    println!(
        "fixture: {} messages over {:.1} s of market time, {} rounds",
        lines.len(),
        span_ms as f64 / 1000.0,
        rounds
    );
    println!(
        "normalised events: {events} ({:.0} per market second)",
        events as f64 / secs
    );
    println!(
        "reader:  {:.0} messages/s",
        (lines.len() as f64 * rounds as f64) / (read_ns as f64 / 1e9)
    );
    println!(
        "engine:  {:.0} events/s",
        events as f64 / (engine_ns as f64 / 1e9)
    );
    println!(
        "frames:  {frames} ({:.1} per market second)",
        frames as f64 / secs
    );
    let names = ["heat", "trades", "bar", "dom", "tape", "mark", "status"];
    let mut total = 0;
    for (i, n) in names.iter().enumerate() {
        total += bytes[i];
        println!(
            "  {n:7} {:8.0} bytes per market second",
            bytes[i] as f64 / secs
        );
    }
    println!(
        "  total   {:8.0} bytes per market second (all kinds, all venues)",
        total as f64 / secs
    );
}
