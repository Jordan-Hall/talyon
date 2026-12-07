//! Local Android verification against the real engine/API and a simulated broker.
//! No broker credentials or terminal are read. Start with a fresh data directory.
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use talyon_core::{
    candles::BarStore,
    host::{self, HostConfig},
    ledger::Ledger,
    settings::{Settings, TransportConfig},
    transport::sim::SimTransport,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter("talyon_core=info")
        .init();
    let data_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: mobile_verification <fresh-data-directory> [127.0.0.1:9890]")?;
    if data_dir.join("ledger.db").exists() {
        return Err(
            "use a fresh verification directory; simulated positions do not survive restart".into(),
        );
    }
    std::fs::create_dir_all(&data_dir)?;
    let bind = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "127.0.0.1:9890".into());
    let settings = Settings {
        transport: TransportConfig::Sim,
        ..Default::default()
    };
    let sim = Arc::new(SimTransport::new(10_000.0));
    sim.push_tick("XAUUSD", 2000.0, 2000.2, talyon_core::engine::now_ms());
    sim.push_tick("BTCUSD", 60_000.0, 60_005.0, talyon_core::engine::now_ms());
    // A real broker lists hundreds of symbols (the native transport's specs are
    // all of them); GD_SIM_SYMBOLS=N adds N more so screens see a list that long.
    let extra: usize = std::env::var("GD_SIM_SYMBOLS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    for i in 0..extra {
        let mut spec = talyon_core::model::SymbolSpec::xauusd();
        spec.symbol = format!("SYM{i:03}.r");
        sim.set_spec(spec);
    }
    let cfg = HostConfig {
        bind,
        data_dir: data_dir.clone(),
        engine_id: "mobile-verification".into(),
        token: "local-verification-only".into(),
        fetch_news: false,
        ..Default::default()
    };
    let ledger = Arc::new(Ledger::open(&data_dir.join("ledger.db"))?);
    let bars = Arc::new(BarStore::open(&data_dir.join("bars.db"))?);
    let host = host::start_with(cfg, settings, ledger, bars, sim.clone()).await?;
    println!(
        "SIMULATED BROKER at http://{}; token local-verification-only",
        host.addr
    );
    let started = Instant::now();
    let mut ticks = tokio::time::interval(Duration::from_millis(200));
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            _ = ticks.tick() => {
                let wave = (started.elapsed().as_secs_f64() / 5.0).sin();
                let now = talyon_core::engine::now_ms();
                sim.push_tick("XAUUSD", 2000.0 + wave, 2000.2 + wave, now);
                sim.push_tick("BTCUSD", 60_000.0 + wave * 20.0, 60_005.0 + wave * 20.0, now);
            }
        }
    }
    host.stop().await;
    Ok(())
}
