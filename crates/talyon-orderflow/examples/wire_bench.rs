//! What stored order flow costs in memory, and what its frames cost on the
//! wire as JSON, compressed JSON and packed binary, over the recorded fixture.
//!
//! cargo run --release -p talyon-orderflow --example wire_bench
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use flate2::{Compression, write::DeflateEncoder};
use serde_json::Value;
use talyon_orderflow::engine::btc_three_venues;
use talyon_orderflow::frame::{Encoder, Kinds};
use talyon_orderflow::packed::PackedHeat;
use talyon_orderflow::venues::BtcFeeds;
use talyon_orderflow::{Engine, Output, VenueMask};

struct Count;
static LIVE: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size(), Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static A: Count = Count;

fn put(b: &mut Vec<u8>, v: i64) {
    let mut z = ((v << 1) ^ (v >> 63)) as u64;
    while z >= 0x80 {
        b.push(z as u8 | 0x80);
        z >>= 7;
    }
    b.push(z as u8);
}
fn get(b: &[u8], at: &mut usize) -> i64 {
    let (mut z, mut s) = (0u64, 0);
    loop {
        let x = b[*at];
        *at += 1;
        z |= u64::from(x & 0x7f) << s;
        if x < 0x80 {
            return (z >> 1) as i64 ^ -((z & 1) as i64);
        }
        s += 7;
    }
}
/// Every number in document order as a zigzag varint; a row's first number
/// (its price) as the step from the row before.
fn pack(v: &Value, b: &mut Vec<u8>, prev: &mut i64, first: bool) {
    match v {
        Value::Number(n) => {
            let x = n
                .as_i64()
                .unwrap_or_else(|| (n.as_f64().unwrap() * 100.0) as i64);
            if first {
                put(b, x - *prev);
                *prev = x;
            } else {
                put(b, x);
            }
        }
        Value::Array(a) => {
            put(b, a.len() as i64);
            let rows = a.first().is_some_and(Value::is_array);
            let mut p = 0;
            for x in a {
                match x {
                    Value::Array(r) if rows => {
                        for (i, y) in r.iter().enumerate() {
                            pack(y, b, &mut p, i == 0);
                        }
                    }
                    _ => pack(x, b, prev, false),
                }
            }
        }
        Value::Object(o) => {
            for (k, x) in o {
                if !matches!(k.as_str(), "type" | "v" | "sym") {
                    pack(x, b, prev, false);
                }
            }
        }
        Value::String(s) => b.push(s.len() as u8),
        _ => b.push(0),
    }
}
fn deflate(level: u32, b: &[u8]) -> Vec<u8> {
    let mut e = DeflateEncoder::new(Vec::new(), Compression::new(level));
    e.write_all(b).unwrap();
    e.finish().unwrap()
}

fn main() {
    let text = include_str!("../fixtures/btc-3venue.jsonl");
    let lines: Vec<Value> = text
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let secs = (lines.last().unwrap()["t"].as_i64().unwrap() - lines[0]["t"].as_i64().unwrap())
        as f64
        / 1000.0;
    let cfg = btc_three_venues("BTCUSD");
    let enc = Encoder::new(&cfg);
    let (mut feeds, mut engine) = (BtcFeeds::default(), Engine::new(cfg));
    let (mut kept, mut msgs) = (Vec::new(), Vec::new());
    let (mut heap, mut heat_n) = (0usize, 0);
    for l in &lines {
        msgs.clear();
        let t = l["t"].as_i64().unwrap();
        let venue = feeds
            .read(
                l["v"].as_str().unwrap(),
                l["m"].as_str().unwrap(),
                t,
                &mut msgs,
            )
            .unwrap()
            .unwrap();
        for n in msgs.drain(..) {
            let mut out = Vec::new();
            engine.push(venue, n, t, &mut out);
            kept.extend(out);
        }
    }
    for o in &kept {
        if let Output::Heat(h) = o {
            let a = LIVE.load(Ordering::Relaxed);
            let copy = h
                .cells
                .iter()
                .map(|c| Vec::<u32>::with_capacity(c.capacity()))
                .collect::<Vec<_>>();
            heap += LIVE.load(Ordering::Relaxed) - a;
            heat_n += 1;
            drop(copy);
        }
    }
    println!(
        "{secs:.1} s of market; Output is {} bytes; heat cells {:.0} heap bytes per column",
        size_of::<Output>(),
        heap as f64 / heat_n as f64
    );

    // What one reader costs: each stored frame encoded again, heat unpacked first.
    let us = |f: &mut dyn FnMut()| {
        let (t, mut n) = (Instant::now(), 0);
        while t.elapsed().as_millis() < 500 {
            f();
            n += 1;
        }
        t.elapsed().as_secs_f64() * 1e6 / n as f64
    };
    let is_stored =
        |o: &&Output| Kinds::of(o) & (1 | 2 | 16 | 32) != 0 || matches!(o, Output::Bar(_, true));
    let packs: Vec<PackedHeat> = kept
        .iter()
        .filter_map(|o| {
            if let Output::Heat(h) = o {
                Some(PackedHeat::pack(h))
            } else {
                None
            }
        })
        .collect();
    let unpack = us(&mut || {
        packs
            .iter()
            .for_each(|p| drop(std::hint::black_box(p.unpack())))
    });
    let encode = us(&mut || {
        kept.iter()
            .filter(is_stored)
            .for_each(|o| drop(std::hint::black_box(enc.encode(o, VenueMask::ALL, 0))))
    });
    let frames: Vec<String> = kept
        .iter()
        .filter(is_stored)
        .filter_map(|o| enc.encode(o, VenueMask::ALL, 0))
        .collect();
    let batch = frames
        .iter()
        .cycle()
        .take(256)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    let hour = 3600.0 / secs / 1000.0;
    println!(
        "an hour's backlog: unpack {:.1} ms, encode {:.1} ms; deflate-6 of 256 frames ({} KB) {:.1} ms, {:.0} such batches",
        unpack * hour,
        encode * hour,
        batch.len() / 1024,
        us(&mut || drop(std::hint::black_box(deflate(6, batch.as_bytes())))) / 1000.0,
        frames.len() as f64 * 3600.0 / secs / 256.0
    );

    // One subscriber's hour: the stored kinds.
    let stored: Vec<String> = kept
        .iter()
        .filter(|o| Kinds::of(o) & (1 | 2 | 16 | 32) != 0 || matches!(o, Output::Bar(_, true)))
        .filter_map(|o| enc.encode(o, VenueMask::ALL, 0))
        .collect();
    let live: Vec<String> = kept
        .iter()
        .filter_map(|o| enc.encode(o, VenueMask::ALL, 0))
        .collect();
    for (name, fs) in [("backlog kinds", &stored), ("live, all kinds", &live)] {
        let json: usize = fs.iter().map(String::len).sum();
        let vals: Vec<Value> = fs
            .iter()
            .map(|f| serde_json::from_str(f).unwrap())
            .collect();
        let packed: Vec<Vec<u8>> = vals
            .iter()
            .map(|v| {
                let mut b = Vec::new();
                pack(v, &mut b, &mut 0, false);
                b
            })
            .collect();
        let bin: usize = packed.iter().map(Vec::len).sum();
        let (jall, ball) = (fs.join("\n").into_bytes(), packed.concat());
        println!("{name}: {} frames, bytes per market second:", fs.len());
        let row = |n: &str, b: usize| {
            println!(
                "  {n:26} {:7.0}  {:5.1}%",
                b as f64 / secs,
                b as f64 * 100.0 / json as f64
            )
        };
        row("JSON", json);
        row(
            "JSON, deflate per frame",
            fs.iter().map(|f| deflate(1, f.as_bytes()).len()).sum(),
        );
        row("JSON, deflate-1 together", deflate(1, &jall).len());
        row("JSON, deflate-6 together", deflate(6, &jall).len());
        row("binary", bin);
        row("binary, deflate-6 together", deflate(6, &ball).len());
        let time = |f: &mut dyn FnMut()| {
            let t = Instant::now();
            let mut n = 0;
            while t.elapsed().as_millis() < 300 {
                f();
                n += 1;
            }
            t.elapsed().as_secs_f64() * 1e6 / n as f64 / fs.len() as f64
        };
        println!(
            "  parse JSON {:.2} us/frame",
            time(&mut || for f in fs {
                std::hint::black_box(serde_json::from_str::<Value>(f).unwrap());
            })
        );
        println!(
            "  read binary {:.2} us/frame",
            time(&mut || for p in &packed {
                let mut at = 0;
                let mut s = 0i64;
                while at < p.len() {
                    s = s.wrapping_add(get(p, &mut at));
                }
                std::hint::black_box(s);
            })
        );
        println!(
            "  deflate-1 {:.2} us/frame, deflate-6 {:.2} us/frame",
            time(&mut || {
                std::hint::black_box(deflate(1, &jall));
            }),
            time(&mut || {
                std::hint::black_box(deflate(6, &jall));
            })
        );
    }
}
