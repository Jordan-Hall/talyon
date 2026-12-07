//! Read-only check of the web-terminal transport against the native one on
//! the same account: tick values the engine sizes with, the clock of the
//! latest candle, a narrow deal window, and how long repeated snapshots take.
//!
//!     MT5_ADDRESS=.. MT5_LOGIN=.. MT5_PASSWORD=.. MT5_SERVER=.. MT5_LOGIN_PROFILE=..
//!     SYMBOLS=XAUUSD,EURUSD,USDJPY,BTCUSD,USDX
//!     cargo run -p gd-core --features mt5-native-transport --example webterm_check
//!
//! Prints symbols, values and counts only; never the account or password.

use std::time::{Duration, Instant};
use talyon_core::candles::Timeframe;
use talyon_core::transport::{
    Transport, mt5_native::Mt5NativeTransport, webterm::WebTermTransport,
};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[tokio::main]
async fn main() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
    let login: u64 = std::env::var("MT5_LOGIN")
        .or_else(|_| std::env::var("MT5_ACCOUNT"))
        .expect("set MT5_LOGIN")
        .parse()
        .unwrap();
    let symbols: Vec<String> = std::env::var("SYMBOLS")
        .unwrap_or_else(|_| "XAUUSD,EURUSD,USDJPY,BTCUSD,USDX".into())
        .split(',')
        .map(str::to_string)
        .collect();
    let profile = env("MT5_LOGIN_PROFILE");
    let build =
        serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&profile).unwrap())
            .unwrap()["client_build"]
            .as_u64()
            .unwrap() as u16;

    let native = Mt5NativeTransport::new(
        env("MT5_ADDRESS"),
        login,
        env("MT5_PASSWORD"),
        build,
        profile,
        env("MT5_SERVER"),
    );
    native
        .resubscribe(&symbols)
        .await
        .expect("native subscribe");
    tokio::time::sleep(Duration::from_secs(3)).await;
    let n = native.snapshot().await.expect("native snapshot");

    let web = WebTermTransport::new(login, env("MT5_PASSWORD"), env("MT5_SERVER"));
    web.resubscribe(&symbols)
        .await
        .expect("web-terminal subscribe");
    let mut durations = Vec::new();
    let mut w = None;
    for _ in 0..4 {
        let t = Instant::now();
        let s = web.snapshot().await.expect("web-terminal snapshot");
        durations.push(t.elapsed().as_millis());
        w = Some(s);
    }
    let w = w.unwrap();
    println!("web-terminal snapshot durations (ms): {durations:?}");
    println!(
        "server UTC offset: web terminal {:?} s, native {:?} s",
        w.server_utc_offset_seconds, n.server_utc_offset_seconds
    );
    println!(
        "{:<8} {:>14} {:>14} {:>10} {:>10} {:>9} {:>9}",
        "symbol", "tick value web", "tick value nat", "contract", "contract", "min lot", "min lot"
    );
    for s in &symbols {
        let (a, b) = (w.specs.get(s), n.specs.get(s));
        match (a, b) {
            (Some(a), Some(b)) => println!(
                "{s:<8} {:>14.6} {:>14.6} {:>10} {:>10} {:>9} {:>9}{}",
                a.tick_value,
                b.tick_value,
                a.contract_size,
                b.contract_size,
                a.volume_min,
                b.volume_min,
                if (a.tick_value - b.tick_value).abs() <= 1e-3 * b.tick_value.abs().max(1e-9) {
                    "  same"
                } else {
                    "  DIFFERENT"
                }
            ),
            _ => println!("{s:<8} missing: web {} native {}", a.is_some(), b.is_some()),
        }
    }
    println!(
        "quotes: web {:?}",
        symbols
            .iter()
            .map(|s| (s, w.quotes.get(s).map(|q| (q.bid, q.ask))))
            .collect::<Vec<_>>()
    );

    let bars = web
        .history_latest("BTCUSD", Timeframe::M1, 30, None)
        .await
        .expect("web-terminal candles");
    let last = bars.last().map(|b| b.time).unwrap_or(0);
    println!(
        "web-terminal latest BTCUSD M1 candle opened {} s before UTC now ({} candles)",
        now() - last,
        bars.len()
    );
    let nb = native
        .history_latest("BTCUSD", Timeframe::M1, 30, None)
        .await
        .expect("native candles");
    println!(
        "native latest BTCUSD M1 candle opened {} s before UTC now; same open time as web: {}",
        now() - nb.last().map(|b| b.time).unwrap_or(0),
        nb.last().map(|b| b.time) == bars.last().map(|b| b.time)
    );

    let month = web
        .deals(now() - 60 * 86400, now() + 60)
        .await
        .expect("web-terminal deals");
    let native_month = native
        .deals(now() - 60 * 86400, now() + 60)
        .await
        .expect("native deals");
    println!(
        "deals in 60 days: web {} native {}",
        month.len(),
        native_month.len()
    );
    if let Some(d) = month
        .iter()
        .rev()
        .find(|d| d.entry == talyon_core::model::DealEntry::Out)
    {
        let narrow = web
            .deals(d.time - 300, d.time + 300)
            .await
            .expect("narrow window");
        let n2 = native
            .deals(d.time - 300, d.time + 300)
            .await
            .expect("narrow native");
        println!(
            "10-minute window around a closing deal: web returns it {}, native returns it {}, same UTC time {}",
            narrow.iter().any(|x| x.ticket == d.ticket),
            n2.iter().any(|x| x.ticket == d.ticket),
            n2.iter().find(|x| x.ticket == d.ticket).map(|x| x.time) == Some(d.time)
        );
        let opening = month.iter().find(|x| {
            x.position_id == d.position_id && x.entry == talyon_core::model::DealEntry::In
        });
        println!(
            "its position pairs with an opening deal: {}",
            opening.is_some()
        );
    }
    drop(web);
    drop(native);
    tokio::time::sleep(Duration::from_secs(1)).await;
}
