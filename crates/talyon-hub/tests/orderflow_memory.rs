//! What the hub's stored order flow really takes on the heap: four hours of
//! it is the largest thing the hub keeps, and its `keep_mb` cap is only a cap
//! if the bytes it counts are the bytes it uses.
//!
//! `FEED=<file>` (the order-flow fixture's format) measures a longer recording.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use talyon_hub::orderflow::{Flow, Limits};
use talyon_orderflow::engine::btc_three_venues;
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

#[test]
fn the_window_counts_what_it_holds_and_reading_it_adds_nothing() {
    let text = match std::env::var("FEED") {
        Ok(p) => std::fs::read_to_string(p).unwrap(),
        Err(_) => include_str!("../../talyon-orderflow/fixtures/btc-3venue.jsonl").into(),
    };
    let flow = Flow::new(
        btc_three_venues("BTCUSD"),
        Limits {
            bytes: 1 << 30,
            keep_ms: 86_400_000,
        },
    );
    let mut feeds = BtcFeeds::default();
    let mut msgs = Vec::new();
    let (mut first, mut last) = (0, 0);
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
    }
    let counted = flow.window_bytes();
    let before = LIVE.load(Ordering::Relaxed);
    let read = flow.backlog(last, 3600).len();
    let (frames, _) = flow.history(
        first,
        last,
        talyon_orderflow::frame::Kinds::ALL,
        talyon_orderflow::VenueMask::ALL,
        1000,
    );
    assert!(read > 0 && !frames.is_empty());
    drop(frames);
    assert_eq!(
        LIVE.load(Ordering::Relaxed),
        before,
        "frames made for a reader must not stay in the window"
    );
    // Everything the flow owns goes with it; what the engine and its books
    // hold is small beside hours of window, not beside this fixture.
    drop(flow);
    let held = before - LIVE.load(Ordering::Relaxed);
    let hours4 = 4.0 * 3_600_000.0 / (last - first) as f64 / 1e6;
    println!(
        "{} s: counted {counted}, held {held} with books; four hours {:.0} MB counted, {:.0} MB held",
        (last - first) / 1000,
        counted as f64 * hours4,
        held as f64 * hours4
    );
    assert!(counted <= held, "{counted} counted, {held} held");
}
