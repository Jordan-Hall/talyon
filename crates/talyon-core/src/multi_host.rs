//! Several engine hosts in one process, one per account, side by side.
//!
//! Each engine is keyed by its account's storage key and has its own tokio
//! runtime, data directory, ledger, token, port and admission gate. Nothing
//! is shared between two engines, so starting, arming, pausing or stopping
//! one never reaches another.
//!
//! Two gates decide whether an engine may send to its broker:
//! - its own gate, paused when that account is stopped (a user stop is per
//!   account) and resumed only by a newer start of the same key;
//! - the process gate, paused when the host itself must stop trading (the
//!   Android background time limit, the service going down). That pause is
//!   for every engine, and an engine that was running across it stays
//!   suspended until it is started again: a later start of another account
//!   never brings it back.
//!
//! [`SOLO`] is the key of the one engine a host runs when it runs a single
//! account. It never runs beside keyed engines: starting either kind stops
//! the other first.
use crate::candles::Timeframe;
use crate::engine::Engine;
use crate::host::{Handle, HostConfig};
use crate::lifecycle::{Admission, MutationGate};
use crate::model::{AccountSnapshot, Bar, BrokerCommand, BrokerResult, Deal};
use crate::transport::{Capabilities, TickStream, Transport, TransportError};
use async_trait::async_trait;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

/// Accounts one host keeps running at once. Each holds a broker session, a
/// price stream, three databases, an HTTP server and two worker threads; a
/// phone carries a few of those, not many. Three covers a live account, a
/// demo and one more (a challenge account) with room to spare on a mid-range
/// phone. The app says so when the cap is reached; this is the backstop.
pub const MAX_ENGINES: usize = 3;

/// The single engine of a host that runs one account at a time.
pub const SOLO: &str = "";

const PAUSED_MESSAGE: &str = "android_host_paused:no_broker_send";

/// A start request: the host config, whether what was armed before must be
/// forgotten first, and a hash standing for the whole request. The hash is
/// kept instead of the request, which holds the account password.
pub struct StartRequest {
    pub cfg: HostConfig,
    pub fresh_arm: bool,
    pub fingerprint: u64,
}

impl StartRequest {
    /// The JSON a mobile host sends: a `HostConfig` plus `require_fresh_arm`.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("config JSON: {e}"))?;
        let fresh_arm = value
            .get("require_fresh_arm")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let cfg: HostConfig =
            serde_json::from_value(value).map_err(|e| format!("host config: {e}"))?;
        Ok(Self {
            cfg,
            fresh_arm,
            fingerprint: fingerprint(text),
        })
    }
}

pub fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

struct Running {
    handle: Handle,
    runtime: tokio::runtime::Runtime,
    fingerprint: u64,
    data_dir: PathBuf,
    admission: Admission,
}

pub struct MultiHost {
    /// The process gate: paused for every engine at once.
    global: Arc<MutationGate>,
    /// One start or stop at a time. Held across the slow work, so the two
    /// maps below are only ever locked for a moment.
    ops: Mutex<()>,
    engines: Mutex<HashMap<String, Running>>,
    /// Each key's own gate. Kept after a stop, so a pause that arrives while
    /// that key is starting cancels the start.
    gates: Mutex<HashMap<String, Arc<MutationGate>>>,
    /// Counts the owner's disarms of everything and of each key, so one that
    /// lands while an engine is starting is applied once it is up: an account
    /// coming back by itself must not arm just after "Disarm all".
    disarms: Mutex<(u64, HashMap<String, u64>)>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Default for MultiHost {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiHost {
    pub fn new() -> Self {
        Self {
            global: Arc::new(MutationGate::new_paused()),
            ops: Mutex::new(()),
            engines: Mutex::new(HashMap::new()),
            gates: Mutex::new(HashMap::new()),
            disarms: Mutex::new((0, HashMap::new())),
        }
    }

    /// The process gate, for a transport guard outside this module.
    pub fn global_gate(&self) -> Arc<MutationGate> {
        self.global.clone()
    }

    fn gate(&self, key: &str) -> Arc<MutationGate> {
        locked(&self.gates)
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(MutationGate::new_paused()))
            .clone()
    }

    fn disarm_count(&self, key: &str) -> (u64, u64) {
        let d = locked(&self.disarms);
        (d.0, d.1.get(key).copied().unwrap_or(0))
    }

    /// Start `key`'s engine beside whatever else runs, and return its port.
    /// The same request again answers with the running engine's port; a
    /// changed request replaces that engine only. A [`SOLO`] engine is
    /// stopped first: it is the other way of running, never both.
    pub fn start(&self, key: &str, request: StartRequest) -> Result<u16, String> {
        self.start_inner(key, request, false)
    }

    /// Start `key`'s engine as the only one: every other engine is stopped
    /// first. This is what a host running one account at a time calls.
    pub fn start_only(&self, key: &str, request: StartRequest) -> Result<u16, String> {
        self.start_inner(key, request, true)
    }

    fn start_inner(&self, key: &str, request: StartRequest, only: bool) -> Result<u16, String> {
        // Both tokens before anything else: a pause that lands at any point
        // after this line is newer than this start and wins.
        let global_token = self.global.start_token();
        let own = self.gate(key);
        let own_token = own.start_token();
        let disarms = self.disarm_count(key);
        let _ops = locked(&self.ops);
        let StartRequest {
            mut cfg,
            fresh_arm,
            fingerprint,
        } = request;

        let others: Vec<String> = locked(&self.engines)
            .keys()
            .filter(|k| k.as_str() != key && (only || k.as_str() == SOLO || key == SOLO))
            .cloned()
            .collect();
        for other in others {
            tracing::warn!(target: "talyon_core::multi_host", "start: stopping an engine that must not run beside this one");
            self.take_and_stop(&other, true);
        }
        let same = locked(&self.engines)
            .get(key)
            .map(|r| (r.fingerprint == fingerprint, r.handle.addr.port()));
        match same {
            Some((true, port)) => return Ok(port),
            // This account with other connection settings (an older password,
            // another connection type) is still up. Answering with its port
            // would leave the app on settings the engine does not have.
            Some((false, _)) => {
                tracing::warn!(target: "talyon_core::multi_host", "start: this engine is running with different connection settings; stopping it first");
                self.take_and_stop(key, true);
            }
            None => {}
        }
        {
            let engines = locked(&self.engines);
            if engines.values().any(|r| r.data_dir == cfg.data_dir) {
                return Err("Another running account already uses this data directory".into());
            }
            if engines.len() >= MAX_ENGINES {
                return Err(format!(
                    "{MAX_ENGINES} accounts are already running; stop one before starting another"
                ));
            }
        }
        if fresh_arm {
            cfg.clear_arm_intent_on_start = true;
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| format!("runtime: {e}"))?;
        if !self.global.resume_if_unchanged(global_token) || !own.resume_if_unchanged(own_token) {
            // The process gate may have been resumed for nothing: put it back
            // unless an engine is running on it.
            self.pause_global_if_idle();
            return Err("Startup cancelled by a newer lifecycle pause".into());
        }
        // The process gate's value while this engine may trade. Any pause
        // moves it for good, so a resume meant for a later start is not ours.
        let epoch = global_token & !1;
        let (global, gate) = (self.global.clone(), own.clone());
        let admission: Admission =
            Arc::new(move || global.start_token() == epoch && gate.allows_mutation());
        cfg.admission = Some(admission.clone());
        let data_dir = cfg.data_dir.clone();
        match runtime.block_on(crate::host::start(cfg)) {
            Ok(handle) => {
                let port = handle.addr.port();
                let engine = handle.engine.clone();
                locked(&self.engines).insert(
                    key.to_string(),
                    Running {
                        handle,
                        runtime,
                        fingerprint,
                        data_dir,
                        admission,
                    },
                );
                if self.disarm_count(key) != disarms {
                    engine.disarm("user");
                }
                Ok(port)
            }
            Err(error) => {
                own.pause();
                self.pause_global_if_idle();
                runtime.shutdown_timeout(std::time::Duration::from_secs(3));
                Err(error)
            }
        }
    }

    fn pause_global_if_idle(&self) {
        if locked(&self.engines).is_empty() {
            self.global.pause();
        }
    }

    /// Remove `key` and shut its host down. `disarm` is false only for a
    /// test's stand-in for the process dying.
    fn take_and_stop(&self, key: &str, disarm: bool) -> bool {
        let Some(running) = locked(&self.engines).remove(key) else {
            return false;
        };
        if disarm {
            running.handle.engine.disarm("user");
        }
        running.runtime.block_on(running.handle.stop());
        running
            .runtime
            .shutdown_timeout(std::time::Duration::from_secs(3));
        true
    }

    /// Stop trading on `key` now: no lock held across any work, no database
    /// or network operation. The engine stays up until [`MultiHost::stop`].
    pub fn pause(&self, key: &str) {
        self.gate(key).pause();
    }

    /// Stop trading on every engine now. Atomic; safe on a UI thread.
    pub fn pause_all(&self) {
        self.global.pause();
    }

    /// Disarm and stop `key`'s engine. Every other engine is untouched.
    /// True when there was one. May block for a few seconds.
    pub fn stop(&self, key: &str) -> bool {
        self.gate(key).pause();
        let _ops = locked(&self.ops);
        self.take_and_stop(key, true)
    }

    /// Disarm and stop every engine. May block for a few seconds each.
    pub fn stop_all(&self) {
        self.global.pause();
        let _ops = locked(&self.ops);
        let keys: Vec<String> = locked(&self.engines).keys().cloned().collect();
        for key in keys {
            self.gate(&key).pause();
            self.take_and_stop(&key, true);
        }
    }

    /// The owner's disarm of `key`, as the app's Disarm does it: the engine
    /// stays connected and does not re-arm itself. True when it was running.
    pub fn disarm(&self, key: &str) -> bool {
        *locked(&self.disarms).1.entry(key.to_string()).or_insert(0) += 1;
        let engine = self.engine(key);
        if let Some(e) = &engine {
            e.disarm("user");
        }
        engine.is_some()
    }

    /// The owner's disarm of every engine. Returns how many were running.
    pub fn disarm_all(&self) -> usize {
        locked(&self.disarms).0 += 1;
        let engines: Vec<Arc<Engine>> = locked(&self.engines)
            .values()
            .map(|r| r.handle.engine.clone())
            .collect();
        for e in &engines {
            e.disarm("user");
        }
        engines.len()
    }

    pub fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = locked(&self.engines).keys().cloned().collect();
        keys.sort();
        keys
    }

    pub fn engine(&self, key: &str) -> Option<Arc<Engine>> {
        locked(&self.engines)
            .get(key)
            .map(|r| r.handle.engine.clone())
    }

    /// `running`, and for a running engine its `port`, `engine_id`, `armed`
    /// (armed and allowed to send) and `suspended` (not allowed to send).
    pub fn status(&self, key: &str) -> serde_json::Value {
        match locked(&self.engines).get(key) {
            Some(running) => Self::status_of(key, running),
            None => serde_json::json!({"key": key, "running": false, "suspended": true}),
        }
    }

    /// Every running engine's status, by key order, and whether the whole
    /// host is paused.
    pub fn status_all(&self) -> serde_json::Value {
        let engines = locked(&self.engines);
        let mut list: Vec<(&String, &Running)> = engines.iter().collect();
        list.sort_by(|a, b| a.0.cmp(b.0));
        let list: Vec<serde_json::Value> = list
            .into_iter()
            .map(|(k, r)| Self::status_of(k, r))
            .collect();
        serde_json::json!({"engines": list, "suspended": !self.global.allows_mutation()})
    }

    fn status_of(key: &str, running: &Running) -> serde_json::Value {
        let status = running.handle.engine.status();
        let admitted = (running.admission)();
        serde_json::json!({"key": key, "running": true, "port": running.handle.addr.port(), "engine_id": status.engine_id,
            "armed": status.armed && admitted, "suspended": !admitted})
    }

    /// The host going away without anyone stopping it (an app update, a
    /// crash): nothing is disarmed, so what was armed is still intended.
    #[cfg(test)]
    fn vanish(&self, key: &str) -> bool {
        let _ops = locked(&self.ops);
        self.take_and_stop(key, false)
    }
}

/// A transport that sends to the broker only while `allow` says so. Reads,
/// prices and reconciliation always pass: a paused engine still sees its
/// account, and a command admitted before the pause is still settled.
pub struct GatedTransport {
    inner: Arc<dyn Transport>,
    allow: Admission,
}

pub fn gated(inner: Arc<dyn Transport>, allow: Admission) -> Arc<dyn Transport> {
    Arc::new(GatedTransport { inner, allow })
}

#[async_trait]
impl Transport for GatedTransport {
    fn name(&self) -> &'static str {
        self.inner.name()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }
    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
        self.inner.snapshot().await
    }
    async fn history(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        self.inner.history(symbol, tf, from, to).await
    }
    async fn history_latest(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        self.inner.history_latest(symbol, tf, count, before).await
    }
    async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError> {
        self.inner.deals(from, to).await
    }
    async fn deals_checked(
        &self,
        from: i64,
        to: i64,
    ) -> Result<(Vec<Deal>, Option<i64>), TransportError> {
        self.inner.deals_checked(from, to).await
    }
    fn money_moves(&self, from: i64) -> Option<Vec<crate::model::MoneyMove>> {
        self.inner.money_moves(from)
    }
    async fn ticks(&self, symbols: &[String]) -> Result<TickStream, TransportError> {
        self.inner.ticks(symbols).await
    }
    async fn resubscribe(&self, symbols: &[String]) -> Result<(), TransportError> {
        self.inner.resubscribe(symbols).await
    }
    async fn reconnect(&self) {
        self.inner.reconnect().await
    }
    async fn settled(&self, id: &str, receipt: &BrokerResult) {
        self.inner.settled(id, receipt).await;
    }
    fn order_timings(&self) -> Vec<crate::transport::timing::OrderTiming> {
        self.inner.order_timings()
    }
    async fn broker_depth(&self, symbol: &str) -> Result<serde_json::Value, TransportError> {
        self.inner.broker_depth(symbol).await
    }
    async fn receipt(
        &self,
        id: &str,
        command: &BrokerCommand,
    ) -> Result<Option<BrokerResult>, TransportError> {
        self.inner.receipt(id, command).await
    }
    async fn send(
        &self,
        command: &BrokerCommand,
        id: &str,
    ) -> Result<BrokerResult, TransportError> {
        if !(self.allow)() {
            return Err(TransportError::Rejected {
                retcode: -1,
                msg: PAUSED_MESSAGE.into(),
            });
        }
        // A command admitted before pause may already be in flight. It must be
        // reconciled, not presumed cancelled merely because the host stops.
        self.inner.send(command, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ArmAck;
    use crate::ledger::Ledger;
    use crate::model::Side;
    use crate::settings::TransportConfig;
    use crate::transport::sim::SimTransport;
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn request_with(root: &Path, account: &str, fresh_arm: bool, password: &str) -> StartRequest {
        let cfg = HostConfig {
            engine_id: format!("phone-{account}"),
            bind: "127.0.0.1:0".into(),
            token: format!("token-{account}"),
            data_dir: root.join(account),
            transport: Some(TransportConfig::Sim),
            fetch_news: false,
            stream_on_demand: true,
            ..Default::default()
        };
        StartRequest {
            cfg,
            fresh_arm,
            fingerprint: fingerprint(&format!("{account}|{fresh_arm}|{password}")),
        }
    }
    fn request(root: &Path, account: &str, fresh_arm: bool) -> StartRequest {
        request_with(root, account, fresh_arm, "pw")
    }
    const ACK: ArmAck = ArmAck {
        warning_read: true,
        real_account: true,
    };
    fn armed(host: &MultiHost, key: &str) -> bool {
        host.status(key)["armed"].as_bool().unwrap_or(false)
    }
    fn running(host: &MultiHost, key: &str) -> bool {
        host.status(key)["running"].as_bool().unwrap_or(false)
    }
    fn suspended(host: &MultiHost, key: &str) -> bool {
        host.status(key)["suspended"].as_bool().unwrap_or(true)
    }
    fn wait_for(what: &str, check: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !check() {
            assert!(Instant::now() < until, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    fn intent(dir: &Path) -> String {
        Ledger::open(&dir.join("ledger.db"))
            .unwrap()
            .kv_get("arm_intent")
            .unwrap()
            .unwrap_or_default()
    }

    #[test]
    fn two_accounts_run_side_by_side_and_arming_one_does_not_arm_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let host = MultiHost::new();
        let live = host
            .start("live", request(dir.path(), "live", true))
            .unwrap();
        let demo = host
            .start("demo", request(dir.path(), "demo", true))
            .unwrap();
        assert_ne!(live, demo, "each engine has its own port");
        assert_eq!(host.keys(), vec!["demo".to_string(), "live".to_string()]);
        assert!(
            !armed(&host, "live") && !armed(&host, "demo"),
            "nothing arms by itself"
        );
        let (a, b) = (host.engine("live").unwrap(), host.engine("demo").unwrap());
        assert_ne!(a.engine_id, b.engine_id);
        assert!(!Arc::ptr_eq(&a.ledger, &b.ledger));
        assert!(
            dir.path().join("live/ledger.db").exists()
                && dir.path().join("demo/ledger.db").exists(),
            "a ledger each"
        );

        a.arm(&ACK).unwrap();
        assert!(armed(&host, "live"));
        assert!(!armed(&host, "demo"), "arming live armed demo");
        assert!(!b.armed());
        assert!(
            !a.ledger
                .kv_get("arm_intent")
                .unwrap()
                .unwrap_or_default()
                .is_empty()
        );
        assert!(
            b.ledger
                .kv_get("arm_intent")
                .unwrap()
                .unwrap_or_default()
                .is_empty(),
            "the arm was written to the other account's ledger"
        );
        // A setting saved on one account is not on the other.
        let mut s = a.settings();
        s.account_risk_cap_pct = 4.0;
        a.update_settings(s).unwrap();
        assert_eq!(a.settings().account_risk_cap_pct, 4.0);
        assert_eq!(
            b.settings().account_risk_cap_pct,
            0.0,
            "one account's risk limit reached the other"
        );
        let all = host.status_all();
        assert_eq!(all["engines"].as_array().unwrap().len(), 2);
        assert_eq!(all["suspended"], false);
        host.stop_all();
        assert!(host.keys().is_empty());
    }

    #[test]
    fn stopping_one_account_leaves_the_other_running_and_armed() {
        let dir = tempfile::tempdir().unwrap();
        let host = MultiHost::new();
        host.start("live", request(dir.path(), "live", true))
            .unwrap();
        let demo_port = host
            .start("demo", request(dir.path(), "demo", true))
            .unwrap();
        host.engine("live").unwrap().arm(&ACK).unwrap();
        let demo = host.engine("demo").unwrap();
        demo.arm(&ACK).unwrap();

        assert!(host.stop("live"));
        assert!(!running(&host, "live"));
        assert!(
            intent(&dir.path().join("live")).is_empty(),
            "a stopped account is disarmed for good"
        );
        assert!(
            running(&host, "demo") && armed(&host, "demo") && !suspended(&host, "demo"),
            "stopping live disturbed demo"
        );
        assert_eq!(host.status("demo")["port"], demo_port);
        assert!(demo.armed());
        assert!(
            std::net::TcpStream::connect(("127.0.0.1", demo_port)).is_ok(),
            "demo's API went away"
        );
        assert!(!host.stop("live"), "nothing left to stop");
        // Started again, live comes back beside demo, and not armed.
        host.start("live", request(dir.path(), "live", false))
            .unwrap();
        std::thread::sleep(Duration::from_millis(400));
        assert!(
            !armed(&host, "live"),
            "a stopped account armed itself when started again"
        );
        assert!(armed(&host, "demo"));
        host.stop_all();
    }

    #[test]
    fn the_same_start_twice_is_one_engine_and_a_changed_one_replaces_only_that_engine() {
        let dir = tempfile::tempdir().unwrap();
        let host = MultiHost::new();
        let live = host
            .start("live", request(dir.path(), "live", true))
            .unwrap();
        let demo = host
            .start("demo", request(dir.path(), "demo", true))
            .unwrap();
        let demo_engine = host.engine("demo").unwrap();
        demo_engine.arm(&ACK).unwrap();
        let live_engine = host.engine("live").unwrap();

        assert_eq!(
            host.start("live", request(dir.path(), "live", true))
                .unwrap(),
            live,
            "the same request started a second engine"
        );
        assert!(Arc::ptr_eq(&live_engine, &host.engine("live").unwrap()));

        // A new password for live: that engine is replaced, demo is not touched.
        host.start(
            "live",
            request_with(dir.path(), "live", true, "new password"),
        )
        .unwrap();
        assert!(
            !Arc::ptr_eq(&live_engine, &host.engine("live").unwrap()),
            "the engine with the old settings is still the one running"
        );
        assert!(Arc::ptr_eq(&demo_engine, &host.engine("demo").unwrap()));
        assert_eq!(host.status("demo")["port"], demo);
        assert!(armed(&host, "demo"), "replacing live disarmed demo");
        assert_eq!(host.keys().len(), 2);
        host.stop_all();
    }

    #[test]
    fn after_the_host_dies_only_the_account_that_was_armed_arms_again() {
        let dir = tempfile::tempdir().unwrap();
        let host = MultiHost::new();
        host.start("live", request(dir.path(), "live", true))
            .unwrap();
        host.start("demo", request(dir.path(), "demo", true))
            .unwrap();
        host.engine("live").unwrap().arm(&ACK).unwrap();
        assert!(host.vanish("live") && host.vanish("demo"));

        // Back after an update or a crash: nobody asked for a fresh arm.
        host.start("live", request(dir.path(), "live", false))
            .unwrap();
        host.start("demo", request(dir.path(), "demo", false))
            .unwrap();
        wait_for("live to arm again", || armed(&host, "live"));
        std::thread::sleep(Duration::from_millis(400));
        assert!(
            !armed(&host, "demo"),
            "an account that was never armed armed itself"
        );

        // The same, but the owner had stopped the host: both must ask again.
        assert!(host.vanish("live") && host.vanish("demo"));
        host.start("live", request(dir.path(), "live", true))
            .unwrap();
        host.start("demo", request(dir.path(), "demo", true))
            .unwrap();
        std::thread::sleep(Duration::from_millis(600));
        assert!(
            !armed(&host, "live") && !armed(&host, "demo"),
            "a fresh arm was required and an account armed itself"
        );
        assert!(intent(&dir.path().join("live")).is_empty());
        host.stop_all();
    }

    #[test]
    fn a_pause_is_per_account_and_a_host_pause_is_for_every_account() {
        let dir = tempfile::tempdir().unwrap();
        let host = MultiHost::new();
        host.start("live", request(dir.path(), "live", true))
            .unwrap();
        host.start("demo", request(dir.path(), "demo", true))
            .unwrap();
        host.engine("live").unwrap().arm(&ACK).unwrap();
        host.engine("demo").unwrap().arm(&ACK).unwrap();

        host.pause("live");
        assert!(
            suspended(&host, "live") && !armed(&host, "live"),
            "a paused account still reads as armed"
        );
        assert!(
            !suspended(&host, "demo") && armed(&host, "demo"),
            "pausing live paused demo"
        );

        host.pause_all();
        assert!(suspended(&host, "demo") && !armed(&host, "demo"));
        assert_eq!(host.status_all()["suspended"], true);
        // A third account started after the host pause may trade; the two that
        // were running across the pause stay suspended until started again.
        host.start("prop", request(dir.path(), "prop", true))
            .unwrap();
        assert!(!suspended(&host, "prop"));
        assert!(
            suspended(&host, "live") && suspended(&host, "demo"),
            "a later start resumed an engine that was paused"
        );
        // Starting a paused engine again with the same request does not resume it.
        host.start("demo", request(dir.path(), "demo", true))
            .unwrap();
        assert!(suspended(&host, "demo"));
        host.stop_all();
        assert!(host.keys().is_empty());
    }

    #[test]
    fn a_pause_during_a_start_cancels_that_start_only() {
        let dir = tempfile::tempdir().unwrap();
        let host = Arc::new(MultiHost::new());
        host.start("demo", request(dir.path(), "demo", true))
            .unwrap();
        // Hold the operations lock so the start below waits with its tokens taken.
        let ops = locked(&host.ops);
        let other = host.clone();
        let root = dir.path().to_path_buf();
        let starting =
            std::thread::spawn(move || other.start("live", request(&root, "live", true)));
        // A loaded machine may not run that thread for a while: wait until it has made its gate.
        for _ in 0..1_000 {
            if locked(&host.gates).contains_key("live") {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(300));
        host.pause("live");
        drop(ops);
        let refused = starting
            .join()
            .unwrap()
            .expect_err("a start older than the pause went ahead");
        assert!(refused.contains("cancelled"), "{refused}");
        assert!(!running(&host, "live"));
        assert!(
            running(&host, "demo") && !suspended(&host, "demo"),
            "cancelling live's start paused demo"
        );
        // A new start after the pause works.
        host.start("live", request(dir.path(), "live", true))
            .unwrap();
        assert!(!suspended(&host, "live"));
        host.stop_all();
    }

    #[test]
    fn there_is_a_cap_and_two_engines_never_share_a_data_directory() {
        let dir = tempfile::tempdir().unwrap();
        let host = MultiHost::new();
        host.start("a", request(dir.path(), "a", true)).unwrap();
        let mut same_dir = request(dir.path(), "b", true);
        same_dir.cfg.data_dir = dir.path().join("a");
        let refused = host
            .start("b", same_dir)
            .expect_err("two engines on one ledger");
        assert!(refused.contains("data directory"), "{refused}");
        assert!(
            running(&host, "a") && !suspended(&host, "a"),
            "a refused start paused a running engine"
        );
        host.start("b", request(dir.path(), "b", true)).unwrap();
        host.start("c", request(dir.path(), "c", true)).unwrap();
        assert_eq!(MAX_ENGINES, 3);
        let refused = host
            .start("d", request(dir.path(), "d", true))
            .expect_err("a fourth engine started");
        assert!(refused.contains("already running"), "{refused}");
        assert_eq!(host.keys().len(), 3);
        // Restarting one of the three is not a fourth.
        host.start("c", request_with(dir.path(), "c", true, "changed"))
            .unwrap();
        host.stop("b");
        host.start("d", request(dir.path(), "d", true)).unwrap();
        host.stop_all();
    }

    #[test]
    fn the_single_engine_never_runs_beside_keyed_ones() {
        let dir = tempfile::tempdir().unwrap();
        let host = MultiHost::new();
        // One account at a time, as before: a start for another account replaces the first.
        let first = host
            .start_only(SOLO, request(dir.path(), "live", true))
            .unwrap();
        assert_eq!(
            host.start_only(SOLO, request(dir.path(), "live", true))
                .unwrap(),
            first
        );
        host.engine(SOLO).unwrap().arm(&ACK).unwrap();
        host.start_only(SOLO, request(dir.path(), "demo", true))
            .unwrap();
        assert_eq!(host.keys(), vec![SOLO.to_string()]);
        assert!(!armed(&host, SOLO), "the account switched to came up armed");
        assert!(
            intent(&dir.path().join("live")).is_empty(),
            "the account switched away from kept its arm"
        );
        // Several at once turned on: the single engine goes, even for the same account.
        host.start("demo", request(dir.path(), "demo", true))
            .unwrap();
        host.start("live", request(dir.path(), "live", true))
            .unwrap();
        assert_eq!(host.keys(), vec!["demo".to_string(), "live".to_string()]);
        host.engine("live").unwrap().arm(&ACK).unwrap();
        // Turned off again: the single engine replaces every keyed one, and they are disarmed.
        host.start_only(SOLO, request(dir.path(), "demo", true))
            .unwrap();
        assert_eq!(host.keys(), vec![SOLO.to_string()]);
        assert!(intent(&dir.path().join("live")).is_empty());
        host.stop_all();
    }

    #[test]
    fn disarm_all_disarms_every_engine_and_leaves_them_connected() {
        let dir = tempfile::tempdir().unwrap();
        let host = MultiHost::new();
        host.start("live", request(dir.path(), "live", true))
            .unwrap();
        host.start("demo", request(dir.path(), "demo", true))
            .unwrap();
        host.start("prop", request(dir.path(), "prop", true))
            .unwrap();
        host.engine("live").unwrap().arm(&ACK).unwrap();
        host.engine("demo").unwrap().arm(&ACK).unwrap();
        assert!(host.disarm("demo"));
        assert!(
            !armed(&host, "demo") && armed(&host, "live"),
            "disarming demo disarmed live"
        );
        assert!(!host.disarm("nobody"));
        host.engine("demo").unwrap().arm(&ACK).unwrap();
        assert_eq!(host.disarm_all(), 3);
        for key in ["live", "demo", "prop"] {
            assert!(running(&host, key) && !armed(&host, key), "{key}");
            assert!(
                intent(&dir.path().join(key)).is_empty(),
                "{key} would arm itself again"
            );
        }
        host.stop_all();
    }

    #[test]
    fn a_disarm_all_during_a_start_keeps_that_engine_disarmed() {
        let dir = tempfile::tempdir().unwrap();
        let host = Arc::new(MultiHost::new());
        host.start("live", request(dir.path(), "live", true))
            .unwrap();
        host.engine("live").unwrap().arm(&ACK).unwrap();
        assert!(host.vanish("live"));
        // Coming back by itself, armed before; Disarm all arrives while it starts.
        let ops = locked(&host.ops);
        let (other, root) = (host.clone(), dir.path().to_path_buf());
        let starting =
            std::thread::spawn(move || other.start("live", request(&root, "live", false)));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(host.disarm_all(), 0);
        drop(ops);
        starting.join().unwrap().unwrap();
        std::thread::sleep(Duration::from_millis(600));
        assert!(
            running(&host, "live") && !armed(&host, "live"),
            "it armed itself just after Disarm all"
        );
        assert!(intent(&dir.path().join("live")).is_empty());
        host.stop_all();
    }

    #[test]
    fn a_fault_on_one_account_leaves_the_other_running_and_armed() {
        let dir = tempfile::tempdir().unwrap();
        let host = MultiHost::new();
        let demo_port = host
            .start("demo", request(dir.path(), "demo", true))
            .unwrap();
        host.engine("demo").unwrap().arm(&ACK).unwrap();
        let ok = |when: &str| {
            assert!(armed(&host, "demo") && !suspended(&host, "demo"), "{when}");
            assert!(
                std::net::TcpStream::connect(("127.0.0.1", demo_port)).is_ok(),
                "{when}"
            );
        };
        // A start that fails: its data directory cannot be made.
        std::fs::write(dir.path().join("live"), b"not a directory").unwrap();
        assert!(
            host.start("live", request(dir.path(), "live", true))
                .is_err()
        );
        ok("a failed start");
        // A panic on another engine's own runtime.
        host.start("prop", request(dir.path(), "prop", true))
            .unwrap();
        let task = locked(&host.engines)["prop"]
            .runtime
            .spawn(async { panic!("a fault in one account") });
        wait_for("the panic", || task.is_finished());
        ok("a panic in another engine");
        // That engine can still be stopped, and the failed one started once it is mended.
        assert!(host.stop("prop"));
        std::fs::remove_file(dir.path().join("live")).unwrap();
        host.start("live", request(dir.path(), "live", true))
            .unwrap();
        ok("after both");
        host.stop_all();
    }

    #[test]
    fn a_start_request_is_read_from_the_mobile_json() {
        let text = r#"{"engine_id":"phone-abc","bind":"127.0.0.1:0","token":"t","data_dir":"/data/x","require_fresh_arm":true,
            "stream_on_demand":true,"transport":{"kind":"sim"}}"#;
        let request = StartRequest::from_json(text).unwrap();
        assert!(
            request.fresh_arm && request.cfg.stream_on_demand && request.cfg.admission.is_none()
        );
        assert_eq!(request.cfg.engine_id, "phone-abc");
        assert_eq!(request.fingerprint, fingerprint(text));
        assert!(
            !StartRequest::from_json(r#"{"engine_id":"e"}"#)
                .unwrap()
                .fresh_arm
        );
        assert!(StartRequest::from_json("not json").is_err());
    }

    #[tokio::test]
    async fn a_gated_transport_refuses_sends_while_paused_and_still_reads() {
        let sim = SimTransport::new(10_000.0);
        sim.push_tick("XAUUSD", 2000.0, 2000.2, crate::engine::now_ms());
        let gate = Arc::new(MutationGate::new_paused());
        let allow = gate.clone();
        let transport = gated(Arc::new(sim), Arc::new(move || allow.allows_mutation()));
        let buy = BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.01,
            sl: 1990.0,
            tp: 0.0,
            comment: String::new(),
        };
        let refused = transport
            .send(&buy, "m1")
            .await
            .expect_err("a paused host sent an order");
        assert!(
            matches!(&refused, TransportError::Rejected { msg, .. } if msg.contains("host_paused")),
            "{refused:?}"
        );
        assert!(
            transport.snapshot().await.unwrap().positions.is_empty(),
            "the refused order reached the broker"
        );
        assert!(gate.resume_if_unchanged(gate.start_token()));
        transport
            .send(&buy, "m2")
            .await
            .expect("an admitted order is sent");
        assert_eq!(transport.snapshot().await.unwrap().positions.len(), 1);
        gate.pause();
        assert!(transport.send(&buy, "m3").await.is_err());
        // The open trade keeps its stop at the broker while the host is paused.
        let held = transport.snapshot().await.unwrap().positions;
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].sl, 1990.0, "a pause took the stop off the broker");
    }
}
