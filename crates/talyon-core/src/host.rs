//! Process-independent start/stop of an engine + API server. The daemon and
//! the Android service both call `start`; only where the config comes from
//! differs.

use crate::api;
use crate::candles::BarStore;
use crate::engine::Engine;
use crate::ledger::Ledger;
use crate::settings::{Settings, TransportConfig};
use crate::supervision::transport::SupervisedTransport;
use crate::supervision::{self, Journal};
use crate::transport::Transport;
use crate::transport::sim::SimTransport;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HostConfig {
    /// Stable per-installation id; the lease is held under it.
    pub engine_id: String,
    pub bind: String,
    pub token: String,
    pub data_dir: PathBuf,
    /// Applied only when the ledger has no saved settings yet.
    pub initial_settings: Option<Settings>,
    pub transport: Option<TransportConfig>,
    /// Set by the desk daemon only: mounts `/transport`, the owner's switch
    /// between web terminal and native. The phone never has it; there
    /// the connection is chosen per account in the app.
    #[serde(skip)]
    pub switcher: Option<crate::transport_switch::Switcher>,
    /// Find signals and never trade (CORE_FIND_ONLY=1): the desk, once
    /// phones trade their own accounts.
    #[serde(default)]
    pub find_only: bool,
    /// Stream only the prices something on this engine uses: set by phones.
    #[serde(default)]
    pub stream_on_demand: bool,
    /// Fetch the news calendar (Forex Factory weekly JSON) on this engine.
    /// On by default, phones included; tests turn it off to stay offline.
    pub fetch_news: bool,
    /// Authenticated browser sessions require a new explicit arm after login.
    #[serde(default)]
    pub clear_arm_intent_on_start: bool,
    /// Set by a host that runs several engines (`multi_host`): this engine
    /// sends to its broker only while it says so. Never read from a config.
    #[serde(skip)]
    pub admission: Option<crate::lifecycle::Admission>,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            engine_id: "desk".into(),
            bind: "127.0.0.1:8790".into(),
            token: String::new(),
            data_dir: PathBuf::from("./gd-core-data"),
            initial_settings: None,
            transport: None,
            switcher: None,
            find_only: false,
            stream_on_demand: false,
            fetch_news: true,
            clear_arm_intent_on_start: false,
            admission: None,
        }
    }
}

impl HostConfig {
    pub fn from_env() -> Self {
        let mut c = Self::default();
        c.find_only = std::env::var("CORE_FIND_ONLY").is_ok_and(|v| v == "1");
        c.fetch_news = !std::env::var("CORE_FETCH_NEWS").is_ok_and(|v| v == "0");
        if let Ok(v) = std::env::var("CORE_ENGINE_ID") {
            c.engine_id = v;
        }
        if let Ok(v) = std::env::var("CORE_BIND") {
            c.bind = v;
        }
        if let Ok(v) = std::env::var("CORE_TOKEN") {
            c.token = v;
        }
        if let Ok(v) = std::env::var("CORE_DATA_DIR") {
            c.data_dir = PathBuf::from(v);
        }
        // CORE_TRANSPORT if given, else what the desk was last switched to.
        let mode = crate::transport_switch::startup_mode(
            std::env::var("CORE_TRANSPORT").ok().as_deref(),
            &c.data_dir,
        );
        c.transport = crate::transport_switch::DeskTransports::from_env().config(mode);
        if let Ok(v) = std::env::var("CORE_SYMBOLS") {
            let mut s = Settings::default();
            s.symbols = v
                .split(',')
                .map(|x| x.trim().to_uppercase())
                .filter(|x| !x.is_empty())
                .collect();
            c.initial_settings = Some(s);
        }
        c
    }
}

pub struct Handle {
    pub engine: Arc<Engine>,
    pub addr: SocketAddr,
    pub token: String,
    shutdown: watch::Sender<bool>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Handle {
    /// Disarm and cancel immediately when the owning authenticated session ends.
    pub fn stop_now(&mut self) {
        self.engine.stop_session();
        let _ = self.shutdown.send(true);
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }

    pub async fn stop(mut self) {
        let _ = self.shutdown.send(true);
        for mut t in self.tasks.drain(..) {
            // A timed-out join would detach the task: the HTTP server would go
            // on holding the port for the app's open event streams, and the
            // old engine and its broker session would outlive the stop.
            if tokio::time::timeout(std::time::Duration::from_secs(5), &mut t)
                .await
                .is_err()
            {
                t.abort();
                let _ = t.await;
            }
        }
    }
}

/// Broker sessions whose deal history is slow sit behind an in-memory copy.
fn cached(t: Arc<dyn Transport>) -> Arc<dyn Transport> {
    Arc::new(crate::transport::cached_deals::CachedDeals::new(t))
}

pub fn build_transport(
    cfg: &TransportConfig,
    _symbols: &[String],
) -> Result<Arc<dyn Transport>, String> {
    Ok(match cfg {
        TransportConfig::Bridge { .. } => {
            return Err(
                "The MT5 terminal bridge is retired. Choose native MT5, which places trades."
                    .into(),
            );
        }
        TransportConfig::Sim => Arc::new(SimTransport::default()),
        TransportConfig::Mt5Native {
            address,
            login,
            password,
            client_build,
            login_profile_path,
            server,
        } => cached(Arc::new(
            crate::transport::mt5_native::Mt5NativeTransport::new(
                address.clone(),
                *login,
                password.clone(),
                *client_build,
                login_profile_path.clone(),
                server.clone(),
            ),
        )),
        TransportConfig::WebTerm {
            login,
            password,
            server,
        } => cached(Arc::new(crate::transport::webterm::WebTermTransport::new(
            *login,
            password.clone(),
            server.clone(),
        ))),
    })
}

/// Open the stores, build the engine, spawn its loops and the HTTP server.
pub async fn start(cfg: HostConfig) -> Result<Handle, String> {
    std::fs::create_dir_all(&cfg.data_dir).map_err(|e| format!("data dir: {e}"))?;
    let ledger = Arc::new(
        Ledger::open(&cfg.data_dir.join("ledger.db")).map_err(|e| format!("ledger: {e}"))?,
    );
    if cfg.clear_arm_intent_on_start {
        ledger
            .kv_set("arm_intent", "")
            .map_err(|_| "cannot clear previous arm intent".to_string())?;
    }
    let bars =
        Arc::new(BarStore::open(&cfg.data_dir.join("bars.db")).map_err(|e| format!("bars: {e}"))?);
    let mut settings: Settings = match ledger
        .kv_get("settings")
        .map_err(|e| format!("saved settings: {e}"))?
    {
        Some(raw) => serde_json::from_str(&raw)
            .map_err(|e| format!("saved settings are invalid; refusing to reset policy: {e}"))?,
        None => cfg.initial_settings.clone().unwrap_or_default(),
    };
    if let Some(t) = &cfg.transport {
        settings.transport = t.clone();
    }
    // Heal a config saved before this rule, or one a client left blank: a
    // signal channel with no default symbol drops every gold message, so a
    // restart fixes it rather than carrying the fault forward.
    settings.normalize();
    // Channels the platform no longer carries come off; one with an
    // open trade stays until it closes.
    let open: std::collections::HashSet<i64> = ledger
        .kv_get("signals")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<crate::signals::store::Store>(&raw).ok())
        .map(|st| {
            st.baskets
                .iter()
                .filter(|b| b.closed_ms == 0)
                .map(|b| b.channel_id)
                .collect()
        })
        .unwrap_or_default();
    let retired = crate::signals::profiles::drop_retired(&mut settings.signal_channels, &open);
    if !retired.is_empty() {
        tracing::info!(target: "talyon_core::host", "retired channels removed: {retired:?}");
    }
    // 29 Sep: signals size at up to 5% each and stop at 10% a day, so the
    // old 3% cap on open risk refused every manual trade beside one signal.
    // A cap still at the old default moves once; one chosen since stays.
    if ledger
        .kv_get("risk_defaults_2026_09_29")
        .ok()
        .flatten()
        .is_none()
    {
        if (settings.account_risk_cap_pct - 3.0).abs() < 1e-9 {
            settings.account_risk_cap_pct = 10.0;
        }
        let _ = ledger.kv_set("risk_defaults_2026_09_29", "1");
        let mut saved = settings.clone();
        saved.transport = api::without_secrets(&saved.transport);
        if let Ok(raw) = serde_json::to_string(&saved) {
            let _ = ledger.kv_set("settings", &raw);
        }
    }
    // 3 Oct: protections start off. One still at its old default (on only
    // because it was the default) moves once; one chosen since stays.
    if ledger
        .kv_get(crate::settings::PROTECTION_DEFAULTS_KEY)
        .ok()
        .flatten()
        .is_none()
    {
        let moved = settings.retire_old_protection_defaults();
        if !moved.is_empty() {
            tracing::info!(target: "talyon_core::host", "protections at their old default turned off: {moved:?}");
        }
        let _ = ledger.kv_set(crate::settings::PROTECTION_DEFAULTS_KEY, "1");
        let mut saved = settings.clone();
        saved.transport = api::without_secrets(&saved.transport);
        if let Ok(raw) = serde_json::to_string(&saved) {
            let _ = ledger.kv_set("settings", &raw);
        }
    }
    let clamped = settings.clamp_saved_thresholds();
    if !clamped.is_empty() {
        tracing::warn!(target: "talyon_core::host", "saved thresholds brought into range: {clamped:?}");
    }
    // A strategy saved on with an order-flow check off Bitcoin could never
    // read live order flow: it loads switched off, with a notice saying why.
    let off = crate::rules::live_flow::switch_off_unsupported(&mut settings);
    if !off.is_empty() {
        tracing::warn!(target: "talyon_core::host", "order-flow strategies off Bitcoin switched off: {:?}", off.iter().map(|(id, _)| id).collect::<Vec<_>>());
        crate::rules::live_flow::save_notices(&ledger, off);
    }
    settings.validate()?;
    let transport = build_transport(&settings.transport, &settings.symbols)?;
    // Built; the engine's copy (served and saved as a setting) needs no secret.
    settings.transport = api::without_secrets(&settings.transport);
    let saved =
        serde_json::to_string(&settings).map_err(|_| "could not encode settings".to_string())?;
    ledger
        .kv_set("settings", &saved)
        .map_err(|_| "could not save sanitized settings".to_string())?;
    start_with(cfg, settings, ledger, bars, transport).await
}

/// An empty token lets every request through, arming included, so it is only
/// for an engine nothing but this machine can reach. True when `bind` is open
/// to others (or not known to be loopback) and there is no token.
fn open_api_refused(bind: &str, token: &str) -> bool {
    use std::net::ToSocketAddrs;
    if !token.trim().is_empty() {
        return false;
    }
    match bind.to_socket_addrs() {
        Ok(addrs) => addrs.into_iter().any(|a| !a.ip().is_loopback()),
        // Cannot be resolved: the bind below fails on its own.
        Err(_) => false,
    }
}

pub async fn start_with(
    cfg: HostConfig,
    mut settings: Settings,
    ledger: Arc<Ledger>,
    bars: Arc<BarStore>,
    transport: Arc<dyn Transport>,
) -> Result<Handle, String> {
    if open_api_refused(&cfg.bind, &cfg.token) {
        return Err("a non-loopback engine API requires a bearer token".into());
    }
    settings.transport = api::without_secrets(&settings.transport);
    settings.validate()?;
    std::fs::create_dir_all(&cfg.data_dir).map_err(|e| format!("data dir: {e}"))?;
    let journal =
        Arc::new(Journal::open(&cfg.data_dir.join("supervision.db")).map_err(|e| e.to_string())?);
    let transport = match &cfg.admission {
        Some(allow) => crate::multi_host::gated(transport, allow.clone()),
        None => transport,
    };
    #[cfg(target_os = "android")]
    let transport = crate::android::guard_transport(transport);
    #[cfg(feature = "ios-ffi")]
    let transport = crate::ios::guard_transport(transport);
    let supervised = Arc::new(SupervisedTransport::new(
        transport,
        ledger.clone(),
        journal,
        settings.clone(),
    ));
    let engine = Engine::new(&cfg.engine_id, settings, ledger, bars, supervised.clone());
    engine.set_find_only(cfg.find_only);
    engine.set_stream_on_demand(cfg.stream_on_demand);
    supervised
        .attach_engine(&engine)
        .map_err(|e| e.to_string())?;
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let listener = tokio::net::TcpListener::bind(&cfg.bind)
        .await
        .map_err(|e| format!("bind {}: {e}", cfg.bind))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    if !addr.ip().is_loopback() && cfg.token.trim().is_empty() {
        return Err("a non-loopback engine API requires a bearer token".into());
    }
    let mut app = api::router_with(
        engine.clone(),
        cfg.token.clone(),
        Some(cfg.data_dir.clone()),
    )
    .merge(supervision::api::router(
        engine.clone(),
        supervised,
        cfg.token.clone(),
    ));
    if let Some(switcher) = &cfg.switcher {
        app = app.merge(switcher.router(engine.clone(), cfg.token.clone()));
    }
    let mut rx_http = shutdown_rx.clone();
    let http = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = rx_http.changed().await;
            })
            .await;
    });
    // News: the saved copy first, so a restart has it before any fetch.
    engine.news.attach_dir(&cfg.data_dir);
    let mut tasks = Vec::new();
    if cfg.fetch_news {
        let news = engine.news.clone();
        let fetcher: Arc<dyn crate::calendar_feed::Fetch> =
            Arc::new(crate::calendar_feed::HttpFetch::from_env());
        let rx_news = shutdown_rx.clone();
        tasks.push(tokio::spawn(
            async move { news.run(fetcher, rx_news).await },
        ));
    }
    let eng = engine.clone();
    let loops = tokio::spawn(async move { eng.run(shutdown_rx).await });
    tasks.extend([http, loops]);
    Ok(Handle {
        engine,
        addr,
        token: cfg.token,
        shutdown: shutdown_tx,
        tasks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_token_is_only_allowed_on_loopback() {
        assert!(open_api_refused("0.0.0.0:8790", ""));
        assert!(open_api_refused("192.168.1.5:8790", "  "));
        assert!(open_api_refused("[::]:8790", ""));
        assert!(!open_api_refused("127.0.0.1:8790", ""));
        assert!(!open_api_refused("[::1]:8790", ""));
        assert!(!open_api_refused("0.0.0.0:8790", "secret"));
    }

    #[tokio::test]
    async fn the_host_will_not_start_open_to_the_network_without_a_token() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = HostConfig {
            engine_id: "open".into(),
            bind: "0.0.0.0:0".into(),
            token: String::new(),
            data_dir: dir.path().into(),
            transport: Some(TransportConfig::Sim),
            fetch_news: false,
            ..Default::default()
        };
        let refused = start(cfg.clone())
            .await
            .err()
            .expect("an open API with no token must not start");
        assert!(refused.contains("bearer token"), "{refused}");
        // The same config on loopback still starts, as the phone and the tests use it.
        let handle = start(HostConfig {
            bind: "127.0.0.1:0".into(),
            ..cfg
        })
        .await
        .expect("loopback with no token starts");
        handle.stop().await;
    }

    /// A phone updated from before 3 Oct starts with its old-default
    /// protections off, keeps what it chose, and a threshold saved out of
    /// today's range is brought in rather than stopping the engine.
    #[tokio::test]
    async fn a_phone_with_old_settings_starts_with_protections_off() {
        let dir = tempfile::tempdir().unwrap();
        {
            let ledger = Ledger::open(&dir.path().join("ledger.db")).unwrap();
            ledger.kv_set("settings", r#"{"transport":{"kind":"sim"},"symbols":["XAUUSD"],"account_risk_cap_pct":10.0,
                "signal_daily_loss_pct":7.0,"allow_hedging":false,"signals_keep_all_layers":false,"max_quote_age_ms":2000}"#).unwrap();
        }
        let cfg = HostConfig {
            engine_id: "migrate".into(),
            bind: "127.0.0.1:0".into(),
            token: "t".into(),
            data_dir: dir.path().into(),
            transport: Some(TransportConfig::Sim),
            fetch_news: false,
            ..Default::default()
        };
        let handle = start(cfg.clone())
            .await
            .expect("starts despite the old out-of-range quote age");
        let s = handle.engine.settings();
        assert_eq!(
            (
                s.account_risk_cap_pct,
                s.allow_hedging,
                s.signals_keep_all_layers
            ),
            (0.0, false, true),
            "hedging stays off (owner, 30 Sep)"
        );
        assert_eq!(
            s.signal_daily_loss_pct, 7.0,
            "a value the owner chose stays"
        );
        assert_eq!(
            s.max_quote_age_ms, 5_000,
            "the stale-price check stays on, at its tightest allowed threshold"
        );
        handle.stop().await;
        // Once only: a cap set back to 10 afterwards is the owner's choice.
        {
            let ledger = Ledger::open(&dir.path().join("ledger.db")).unwrap();
            let mut saved: Settings =
                serde_json::from_str(&ledger.kv_get("settings").unwrap().unwrap()).unwrap();
            saved.account_risk_cap_pct = 10.0;
            ledger
                .kv_set("settings", &serde_json::to_string(&saved).unwrap())
                .unwrap();
        }
        let handle = start(cfg).await.unwrap();
        assert_eq!(handle.engine.settings().account_risk_cap_pct, 10.0);
        handle.stop().await;
    }
}
