//! gd-cored — the desk/VPS host for gd-core.
//!
//! Configuration is by environment (or a TOML file passed as the first
//! argument, same keys): CORE_ENGINE_ID, CORE_BIND, CORE_TOKEN, CORE_DATA_DIR,
//! CORE_TRANSPORT (native|webterm|sim; default: the recorded choice, else
//! native, the connection that places trades; the web terminal is read-only),
//! MT5_ACCOUNT, MT5_PASSWORD, MT5_SERVER, MT5_ADDRESS, MT5_LOGIN_PROFILE,
//! CORE_SYMBOLS. Nothing is armed at start; the app (or a POST /arm) arms it.
//!
//! Configured from the environment, the desk can be switched between the
//! web terminal and native MT5 without a restart of the process:
//! POST /transport stops the engine and starts it again on the new connection,
//! on the same port. If the new connection fails to start, or does not come up
//! on the same account within a minute, it goes back to the one it left. That
//! is the only time the desk changes connection by itself, and it says so: the
//! restarted engine carries the reason in `/state` (`engine.transport_notice`)
//! and sends it as a warning to every client that connects in the next ten
//! minutes. It never moves to a connection the owner did not choose.

use std::time::Duration;
use talyon_core::host::{HostConfig, start};
use talyon_core::transport_switch::{self, Choice, DeskTransports, Switcher, TransportMode};

const SWITCH_DEADLINE: Duration = Duration::from_secs(60);

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("info".parse().unwrap()),
        )
        .init();
    let mut cfg = HostConfig::from_env();
    let mut switchable = true;
    if let Some(path) = std::env::args().nth(1) {
        match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<HostConfig>(&text) {
                Ok(file_cfg) => {
                    cfg = file_cfg;
                    switchable = false;
                }
                Err(e) => {
                    eprintln!("config {path}: {e}");
                    std::process::exit(2);
                }
            },
            Err(e) => {
                eprintln!("config {path}: {e}");
                std::process::exit(2);
            }
        }
    }
    if cfg.token.is_empty() {
        eprintln!(
            "warning: CORE_TOKEN is empty — the API is unauthenticated; keep the bind on loopback or a private tailnet"
        );
    }
    let transports = DeskTransports::from_env();
    let mut mode = cfg
        .transport
        .as_ref()
        .map(TransportMode::of)
        .unwrap_or(TransportMode::Native);
    // Set after a switch: the mode to return to, and the account it was on.
    let mut verify: Option<(TransportMode, Option<(i64, String)>)> = None;
    // Set after a rollback: what the restarted engine tells every client.
    let mut notice: Option<String> = None;
    let mut first = true;
    loop {
        let mut requests = None;
        if switchable {
            let (switcher, rx) = Switcher::new(transports.clone(), mode, cfg.data_dir.clone());
            cfg.switcher = Some(switcher);
            requests = Some(rx);
        }
        let handle = match start(cfg.clone()).await {
            Ok(h) => h,
            // A switch whose new connection cannot even start goes back, like
            // one that starts but does not reach the account. Exiting here
            // left the failed mode recorded, so the next boot came up on it.
            Err(e) if verify.is_some() => {
                let (previous, _) = verify.take().unwrap();
                let why = format!("it failed to start: {e}");
                tracing::error!(target: "talyon_core::transport", "{} did not take over ({why}); returning to {}", mode.as_str(), previous.as_str());
                record(
                    &cfg,
                    previous,
                    Some(mode),
                    &format!("rolled back from {}: {why}", mode.as_str()),
                );
                notice = Some(went_back(previous, mode, &why));
                mode = previous;
                cfg.transport = transports.config(mode);
                continue;
            }
            Err(e) => {
                eprintln!("gd-cored: {e}");
                std::process::exit(1);
            }
        };
        tracing::info!(addr = %handle.addr, engine_id = %handle.engine.engine_id, transport = handle.engine.transport.name(), "gd-cored ready (not armed)");
        if let Some(message) = notice.take() {
            handle.engine.set_transport_notice(message);
        }
        // Later starts are switches or rollbacks, recorded with their outcome.
        if switchable && first {
            record(&cfg, mode, None, "started");
        }
        first = false;

        if let Some((previous, account)) = verify.take() {
            let outcome = tokio::select! {
                o = settle(&handle.engine, account.clone()) => o,
                _ = tokio::signal::ctrl_c() => { handle.stop().await; return; }
            };
            match outcome {
                Ok(summary) => {
                    tracing::warn!(target: "talyon_core::transport", "switched to {}: {summary}", mode.as_str());
                    record(&cfg, mode, Some(previous), &format!("connected: {summary}"));
                }
                Err(why) => {
                    tracing::error!(target: "talyon_core::transport", "{} did not take over ({why}); returning to {}", mode.as_str(), previous.as_str());
                    handle.stop().await;
                    record(
                        &cfg,
                        previous,
                        Some(mode),
                        &format!("rolled back from {}: {why}", mode.as_str()),
                    );
                    notice = Some(went_back(previous, mode, &why));
                    mode = previous;
                    cfg.transport = transports.config(mode);
                    continue;
                }
            }
        }

        let target = tokio::select! {
            _ = tokio::signal::ctrl_c() => None,
            t = async { match requests.as_mut() { Some(rx) => rx.recv().await, None => std::future::pending().await } } => t,
        };
        let Some(target) = target else {
            tracing::info!("shutting down");
            handle.stop().await;
            return;
        };
        let account = handle.engine.snapshot().map(|s| (s.login, s.server));
        tracing::warn!(target: "talyon_core::transport", "stopping the engine on {} to start it on {}", mode.as_str(), target.as_str());
        handle.stop().await;
        verify = Some((mode, account));
        record(&cfg, target, Some(mode), "switching");
        mode = target;
        cfg.transport = transports.config(mode);
    }
}

/// The words both apps show when a switch was undone. The desk never moves
/// from one connection to another on its own; it only returns to the one the
/// owner was already using, and says so.
fn went_back(to: TransportMode, from: TransportMode, why: &str) -> String {
    format!(
        "Connection change undone: {} did not take over ({why}), so the desk went back to {}.",
        from.label(),
        to.label()
    )
}

fn record(cfg: &HostConfig, mode: TransportMode, previous: Option<TransportMode>, note: &str) {
    let choice = Choice {
        mode,
        previous,
        at_ms: talyon_core::engine::now_ms(),
        note: note.into(),
    };
    if let Err(e) = transport_switch::save_choice(&cfg.data_dir, &choice) {
        tracing::warn!("could not record the transport choice: {e}");
    }
}

/// Wait for the new connection to see the account, and check it is the same
/// account the desk was on.
async fn settle(
    engine: &talyon_core::engine::Engine,
    account: Option<(i64, String)>,
) -> Result<String, String> {
    let deadline = tokio::time::Instant::now() + SWITCH_DEADLINE;
    loop {
        if let Some(s) = engine
            .snapshot()
            .filter(|s| s.login > 0 && !s.server.is_empty())
        {
            if let Some((login, server)) = &account {
                if *login > 0 && (s.login != *login || s.server != *server) {
                    return Err(format!(
                        "it reported account {} on {}, not {login} on {server}",
                        s.login, s.server
                    ));
                }
            }
            return Ok(format!(
                "account {} on {}, {} position(s), {} order(s)",
                s.login,
                s.server,
                s.positions.len(),
                s.orders.len()
            ));
        }
        if tokio::time::Instant::now() >= deadline {
            let status = engine.status();
            return Err(format!(
                "no account within {}s (link {})",
                SWITCH_DEADLINE.as_secs(),
                if status.transport_up { "up" } else { "down" }
            ));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
