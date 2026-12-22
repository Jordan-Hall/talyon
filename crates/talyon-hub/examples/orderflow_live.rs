//! Read-only: run the hub's crypto order-flow feeds against the live public
//! exchange sockets for a short while and report what a member would get.
//! Every coin runs at once, each reported on its own. Public market data
//! only; nothing is stored.
//!
//! cargo run -p talyon-hub --example orderflow_live -- [seconds]
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use talyon_orderflow::VenueMask;
use talyon_orderflow::crypto::COINS;
use talyon_orderflow::frame::Kinds;
use talyon_orderflow::frame::kind_names;

#[tokio::main]
async fn main() {
    // As the hub does at start: two TLS back ends are linked in, so one is chosen.
    let _ = rustls::crypto::ring::default_provider().install_default();
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()))
        .init();
    let secs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let mut hub = talyon_hub::for_tests(
        Arc::new(talyon_hub::push::testing::RecordingPusher::default()),
        "ingest-token-for-the-live-check-000",
    );
    Arc::get_mut(&mut hub).unwrap().cfg.orderflow.btc = true;
    talyon_hub::orderflow::feeds::spawn(&hub);
    let runs: Vec<_> = COINS
        .iter()
        .map(|c| {
            let flow = hub.orderflow.get(c.sym).expect("flow");
            tokio::spawn(watch(c.sym, flow, secs))
        })
        .collect();
    for r in runs {
        println!("{}", r.await.expect("watch"));
    }
}

/// What a member watching every kind on every exchange gets for one coin.
async fn watch(sym: &'static str, flow: Arc<talyon_hub::orderflow::Flow>, secs: u64) -> String {
    let mut rx = flow.subscribe();
    let start = Instant::now();
    let mut bytes: BTreeMap<&'static str, (u64, u64)> = BTreeMap::new();
    let mut marks: BTreeMap<String, u64> = BTreeMap::new();
    let mut lagged = 0u64;
    let mut next_report = Duration::from_secs(10);
    while start.elapsed() < Duration::from_secs(secs) {
        match tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
            Ok(Ok(item)) => {
                if let Some(f) = item.frame(&flow.enc, VenueMask::ALL) {
                    let k = kind_names(Kinds(item.kind()))
                        .first()
                        .copied()
                        .unwrap_or("?");
                    let e = bytes.entry(k).or_default();
                    e.0 += 1;
                    e.1 += f.len() as u64;
                    if k == "mark" {
                        let v: serde_json::Value = serde_json::from_str(&f).unwrap();
                        *marks
                            .entry(v["what"].as_str().unwrap_or("?").to_string())
                            .or_default() += 1;
                    }
                }
            }
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(n))) => lagged += n,
            Ok(Err(_)) => break,
            Err(_) => {}
        }
        if start.elapsed() >= next_report {
            next_report += Duration::from_secs(10);
            let st: Vec<String> = flow
                .status()
                .iter()
                .map(|v| {
                    format!(
                        "Exchange {}: {:?} gaps {} basis {} age {} ms",
                        v.id.0 + 1,
                        v.state,
                        v.gaps,
                        v.basis,
                        talyon_hub::db::now_ms() - v.last_ms
                    )
                })
                .collect();
            println!(
                "{sym} [{:>3} s] {}",
                start.elapsed().as_secs(),
                st.join(" | ")
            );
        }
    }
    let el = start.elapsed().as_secs_f64();
    let mut out = format!("\n{sym} over {el:.0} s (all venues, every kind):\n");
    let mut total = 0;
    for (k, (n, b)) in &bytes {
        total += b;
        out.push_str(&format!(
            "  {k:7} {:6.1} frames/s {:8.0} bytes/s\n",
            *n as f64 / el,
            *b as f64 / el
        ));
    }
    out.push_str(&format!(
        "  total   {:8.0} bytes/s; window holds {} KiB; subscriber lagged by {lagged}\n",
        total as f64 / el,
        flow.window_bytes() / 1024
    ));
    out.push_str(&format!("  marks: {marks:?}"));
    out
}
