//! Does the engine slow down as it runs? Replays the recorded fixture back to
//! back for an hour of market time (or `MINUTES`) and prints the cost per event as it goes.
//! The recording's book was cut to $100 around the price; a real one is tens
//! of thousands of levels deep, so the sequenced venue's snapshot is made
//! deep again: from the exchange's REST book when `BOOK` names a file of it
//! (`{"bids":[["price","size",..],..],"asks":..}`), else from made-up sizes.
//!
//! cargo run --release -p talyon-orderflow --example soak_bench
use std::hash::{Hash, Hasher};
use std::time::Instant;

use talyon_orderflow::engine::btc_three_venues;
use talyon_orderflow::fixed::parse_units;
use talyon_orderflow::venues::BtcFeeds;
use talyon_orderflow::{BookMsg, Engine, Level, Normalized, VenueId};

/// Levels further than $100 from `mid` on one side.
fn deep(book: &Option<serde_json::Value>, side: &str, mid: i64) -> Vec<Level> {
    let sign = if side == "bids" { -1 } else { 1 };
    if let Some(b) = book {
        let all: Vec<Level> = b[side]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| Level {
                price: parse_units(l[0].as_str().unwrap(), 2).unwrap(),
                qty: parse_units(l[1].as_str().unwrap(), 8).unwrap(),
            })
            .collect();
        let top = all[0].price;
        return all
            .into_iter()
            .map(|l| Level {
                price: mid + (l.price - top),
                ..l
            })
            .filter(|l| (l.price - mid).abs() > 10_000)
            .collect();
    }
    let mut x = 88_172_645_463_325_252u64;
    (0..15_000)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            Level {
                price: mid + sign * (10_001 + i * 137),
                qty: 100_000 + (x % 5_000_000) as i64 * if x % 16 == 0 { 60 } else { 1 },
            }
        })
        .collect()
}

/// A longer recording (`FEED`, the fixture's format), once through, timed per
/// two minutes of market time, with a hash of every output (`HASH=1`) to
/// compare two builds.
fn recording(path: &str) {
    let text = std::fs::read_to_string(path).unwrap();
    let mut feeds = BtcFeeds::default();
    let mut engine = Engine::new(btc_three_venues("BTCUSD"));
    let (mut msgs, mut out) = (Vec::new(), Vec::new());
    let (mut read, mut push, mut n, mut from) = (0.0, 0.0, 0u32, 0);
    let hashing = std::env::var("HASH").is_ok();
    let mut hash = std::hash::DefaultHasher::new();
    for l in text.lines() {
        let Ok(l) = serde_json::from_str::<serde_json::Value>(l) else {
            break;
        };
        let t = l["t"].as_i64().unwrap();
        if from == 0 {
            from = t;
        }
        let a = Instant::now();
        let v = feeds.read(
            l["v"].as_str().unwrap(),
            l["m"].as_str().unwrap(),
            t,
            &mut msgs,
        );
        read += a.elapsed().as_secs_f64();
        let Ok(Some(v)) = v else { continue };
        let a = Instant::now();
        for m in msgs.drain(..) {
            engine.push(v, m, t, &mut out);
        }
        push += a.elapsed().as_secs_f64();
        if hashing {
            out.iter().for_each(|o| format!("{o:?}").hash(&mut hash));
        }
        out.clear();
        n += 1;
        if t - from >= 120_000 {
            let s = (t - from) as f64 / 1000.0;
            println!(
                "{:5.0} messages/s: reading {:.2}% of a core, engine {:.2}%",
                f64::from(n) / s,
                read * 100.0 / s,
                push * 100.0 / s
            );
            (read, push, n, from) = (0.0, 0.0, 0, t);
        }
    }
    if hashing {
        println!("outputs hash to {:016x}", hash.finish());
    }
}

fn main() {
    if let Ok(path) = std::env::var("FEED") {
        return recording(&path);
    }
    let lines: Vec<serde_json::Value> = include_str!("../fixtures/btc-3venue.jsonl")
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let mut feeds = BtcFeeds::default();
    let mut msgs = Vec::new();
    let mut events: Vec<(VenueId, i64, Normalized)> = Vec::new();
    for l in &lines {
        msgs.clear();
        let t = l["t"].as_i64().unwrap();
        let v = feeds
            .read(
                l["v"].as_str().unwrap(),
                l["m"].as_str().unwrap(),
                t,
                &mut msgs,
            )
            .unwrap()
            .unwrap();
        events.extend(msgs.drain(..).map(|n| (v, t, n)));
    }
    let book = std::env::var("BOOK")
        .ok()
        .map(|p| serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap());
    let mut levels = 0;
    for (v, _, n) in &mut events {
        if let (VenueId(0), Normalized::Book(BookMsg::Snapshot { bids, asks, .. })) = (*v, n) {
            let mid = bids.iter().map(|l| l.price).max().unwrap();
            bids.extend(deep(&book, "bids", mid));
            asks.extend(deep(&book, "asks", mid));
            levels = bids.len() + asks.len();
        }
    }
    println!("sequenced venue's book: {levels} levels");
    // The first round brings the snapshots; later rounds only diffs and trades.
    let snapshot = |n: &Normalized| matches!(n, Normalized::Book(BookMsg::Snapshot { .. }));
    let span = events.last().unwrap().1 - events[0].1 + 1;
    let mut engine = Engine::new(btc_three_venues("BTCUSD"));
    let mut out = Vec::new();
    let minutes: i64 = std::env::var("MINUTES").map_or(60, |m| m.parse().unwrap());
    let rounds = minutes * 60_000 / span;
    let step = rounds / 6;
    for block in 0..6 {
        let a = Instant::now();
        for r in block * step..(block + 1) * step {
            for (v, t, n) in &events {
                if r > 0 && *v == VenueId(0) && snapshot(n) {
                    continue;
                }
                let mut n = n.clone();
                let at = t + r * span;
                if let Normalized::Trade(x) = &mut n {
                    x.recv_ms = at;
                    x.venue_ms = at;
                }
                engine.push(*v, n, at, &mut out);
                out.clear();
            }
        }
        let secs = a.elapsed().as_secs_f64();
        println!(
            "after {:2.0} min: {:6.1} us per event, {:.2}% of a core",
            ((block + 1) * step * span) as f64 / 60_000.0,
            secs * 1e6 / (events.len() as i64 * step) as f64,
            secs * 100_000.0 / (step * span) as f64
        );
    }
}
