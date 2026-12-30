//! Replay a recorded 3-venue orderflow JSONL capture into deterministic L2 AI feature CSV
//! for zero-cost training of `L2HftScorer` (`tools/train_l2_hft.py`), and benchmark pure-Rust
//! streaming `L2HftScorer` throughput.
//!
//! Usage:
//!   cargo run --release -p talyon-orderflow --example record_l2_features -- [input.jsonl] [output.csv]

use std::fs::File;
use std::io::{BufWriter, Write};
use std::time::Instant;

use talyon_orderflow::ai_features::{L2_FEATURE_NAMES, OrderflowFeatureExtractor};
use talyon_orderflow::engine::btc_three_venues;
use talyon_orderflow::hft_scorer::{L2HftAction, L2HftScorer};
use talyon_orderflow::venues::BtcFeeds;
use talyon_orderflow::{Engine, Output};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let raw = if args.len() >= 2 && args[1] != "-" {
        std::fs::read_to_string(&args[1]).expect("read input jsonl")
    } else {
        include_str!("../fixtures/btc-3venue.jsonl").to_string()
    };
    let out_csv = args.get(2).cloned();

    let mut feeds = BtcFeeds::default();
    let mut engine = Engine::new(btc_three_venues("BTCUSD"));
    let mut extractor = OrderflowFeatureExtractor::default();
    let mut scorer = L2HftScorer::with_default_microstructure();
    let mut out: Vec<Output> = Vec::new();
    let mut msgs = Vec::new();

    let mut writer = out_csv.as_ref().map(|p| {
        let mut w = BufWriter::new(File::create(p).expect("create csv"));
        write!(w, "at_ms,mid_price,engram_token").unwrap();
        for name in L2_FEATURE_NAMES {
            write!(w, ",{name}").unwrap();
        }
        writeln!(w).unwrap();
        w
    });

    let mut dom_count = 0u64;
    let mut score_ns = 0u128;
    let mut action_counts = [0u64; 4];

    for line in raw.lines().filter(|l| !l.is_empty()) {
        let j: serde_json::Value = serde_json::from_str(line).unwrap();
        let v = j["v"].as_str().unwrap();
        let t = j["t"].as_i64().unwrap();
        let m = j["m"].as_str().unwrap();
        msgs.clear();
        if let Ok(Some(venue)) = feeds.read(v, m, t, &mut msgs) {
            for n in msgs.drain(..) {
                out.clear();
                engine.push(venue, n, t, &mut out);
                for item in &out {
                    if let Some(snap) = extractor.observe_output(item) {
                        dom_count += 1;
                        let t0 = Instant::now();
                        let verdict = scorer.score_snapshot(&snap);
                        score_ns += t0.elapsed().as_nanos();
                        match verdict.action {
                            L2HftAction::MakerSafe => action_counts[0] += 1,
                            L2HftAction::ToxicPause => action_counts[1] += 1,
                            L2HftAction::LeanLong => action_counts[2] += 1,
                            L2HftAction::LeanShort => action_counts[3] += 1,
                        }
                        if let Some(w) = writer.as_mut() {
                            write!(
                                w,
                                "{},{:.2},{}",
                                snap.at_ms, snap.mid_price, snap.engram_token
                            )
                            .unwrap();
                            for f in snap.features {
                                write!(w, ",{f:.6}").unwrap();
                            }
                            writeln!(w).unwrap();
                        }
                    }
                }
            }
        }
    }
    if let Some(mut w) = writer {
        w.flush().unwrap();
    }
    let avg_us = if dom_count > 0 {
        (score_ns as f64 / dom_count as f64) / 1000.0
    } else {
        0.0
    };
    println!(
        "Scored {dom_count} DOM snapshots in {:.2} us/snapshot | actions: safe={} toxic={} long={} short={}",
        avg_us, action_counts[0], action_counts[1], action_counts[2], action_counts[3]
    );
}
