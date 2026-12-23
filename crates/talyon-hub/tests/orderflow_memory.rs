//! What the hub's stored order flow really takes on the heap: four hours of
//! it is the largest thing the hub keeps, and its `keep_mb` cap is only a cap
//! if the bytes it counts are the bytes it uses.
//!
//! `FEED=<file>` (the order-flow fixture's format) measures a longer recording.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use talyon_hub::orderflow::{Flow, Limits};
use talyon_orderflow::VenueMask;
use talyon_orderflow::engine::btc_three_venues;
use talyon_orderflow::frame::Kinds;
use talyon_orderflow::venues::BtcFeeds;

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

/// One recording through a flow, with or without a member watching it live.
struct Run {
    counted: usize,
    /// Heap freed with the flow: its window, engine and books.
    held: usize,
    /// Heap that reading a backlog and history left behind.
    left: i64,
    ms: i64,
}

fn run(text: &str, watched: bool) -> Run {
    let flow = Flow::new(
        btc_three_venues("BTCUSD"),
        Limits {
            bytes: 1 << 30,
            keep_ms: 86_400_000,
        },
    );
    let mut rx = watched.then(|| flow.subscribe());
    let mut feeds = BtcFeeds::default();
    let mut msgs = Vec::new();
    let (mut first, mut last, mut seen) = (0, 0, 0);
    for l in text.lines() {
        let Ok(l) = serde_json::from_str::<serde_json::Value>(l) else {
            break;
        };
        last = l["t"].as_i64().unwrap();
        if first == 0 {
            first = last;
        }
        let (v, m) = (l["v"].as_str().unwrap(), l["m"].as_str().unwrap());
        if let Ok(Some(v)) = feeds.read(v, m, last, &mut msgs) {
            for n in msgs.drain(..) {
                flow.push(v, n, last);
            }
        }
        while let Some(Ok(item)) = rx.as_mut().map(|rx| rx.try_recv()) {
            seen += item.frame(&flow.enc, VenueMask::ALL).map_or(0, |f| f.len());
        }
    }
    assert_eq!(seen > 0, watched);
    drop(rx);
    let counted = flow.window_bytes();
    let before = LIVE.load(Ordering::Relaxed);
    let read = flow.backlog(last, 3600).len();
    let (frames, _) = flow.history(first, last, Kinds::ALL, VenueMask::ALL, 1000);
    assert!(read > 0 && !frames.is_empty());
    drop(frames);
    let after = LIVE.load(Ordering::Relaxed);
    drop(flow);
    Run {
        counted,
        held: after - LIVE.load(Ordering::Relaxed),
        left: after as i64 - before as i64,
        ms: last - first,
    }
}

#[test]
fn the_window_holds_what_it_counts_whoever_reads_it() {
    let text = match std::env::var("FEED") {
        Ok(p) => std::fs::read_to_string(p).unwrap(),
        Err(_) => include_str!("../../talyon-orderflow/fixtures/btc-3venue.jsonl").into(),
    };
    let (alone, watched) = (run(&text, false), run(&text, true));
    for (who, r) in [("nobody", &alone), ("a member", &watched)] {
        println!(
            "{} s, {who} watching: counted {}, held {}, reading left {}",
            r.ms / 1000,
            r.counted,
            r.held,
            r.left
        );
    }
    assert_eq!(
        alone.left, 0,
        "a backlog or history read stays in the window"
    );
    assert!(alone.counted <= alone.held);
    assert!(
        watched.held <= alone.held + alone.held / 50,
        "live frames stay in the window: {} against {}",
        watched.held,
        alone.held
    );
}
