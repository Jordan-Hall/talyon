//! C ABI host for the iOS app, the counterpart of `android.rs`.
//!
//! iOS gives an app no foreground service, so the engine lives only while the
//! app is open: the app starts it on launch, pauses entries the moment it goes
//! to the background, and stops it before iOS suspends the process. Everything
//! else is the same engine and the same HTTP API the Android app talks to.
//!
//! Feature-gated (`ios-ffi`) rather than `target_os`-gated so the layer
//! compiles and is tested on any host. Nothing here links an Android library.
//!
//! C cannot throw: a failed call returns -1 (or null) and leaves its reason in
//! `gd_last_error` (per thread). Every returned string is the caller's to free with
//! `gd_string_free`. The contract is `include/talyon_core.h`.
#![cfg(feature = "ios-ffi")]
use crate::candles::Timeframe;
use crate::host::{Handle, HostConfig, start};
use crate::ledger::Ledger;
use crate::lifecycle::MutationGate;
use crate::model::{AccountSnapshot, Bar, BrokerCommand, BrokerResult, Deal};
use crate::transport::{Capabilities, TickStream, Transport, TransportError};
use async_trait::async_trait;
use std::ffi::{CStr, CString, c_char, c_double, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

struct Running {
    handle: Handle,
    runtime: tokio::runtime::Runtime,
}
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
static GATE: MutationGate = MutationGate::new_paused();
thread_local! {
    // Per thread, like errno: read it on the thread that made the failed call.
    static LAST_ERROR: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn set_error(message: impl Into<String>) {
    LAST_ERROR.with(|e| *e.borrow_mut() = Some(message.into()));
}
fn clear_error() {
    LAST_ERROR.with(|e| *e.borrow_mut() = None);
}
fn into_c(text: String) -> *mut c_char {
    CString::new(text.replace('\0', " "))
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}
fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".into())
}

/// Every broker write passes the lifecycle gate: once the app is backgrounded
/// nothing new is sent, even by a loop that was already running.
struct IosGate {
    inner: Arc<dyn Transport>,
}
pub(crate) fn guard_transport(inner: Arc<dyn Transport>) -> Arc<dyn Transport> {
    Arc::new(IosGate { inner })
}
#[async_trait]
impl Transport for IosGate {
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
        if !GATE.allows_mutation() {
            return Err(TransportError::Rejected {
                retcode: -1,
                msg: "ios_host_paused:no_broker_send".into(),
            });
        }
        // Admitted before a pause: it may already be at the broker, so it is
        // reconciled like any other send, never presumed cancelled.
        self.inner.send(command, id).await
    }
}

fn start_engine(text: &str) -> Result<u16, String> {
    let startup = GATE.start_token();
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("config JSON: {e}"))?;
    let fresh_arm = value
        .get("require_fresh_arm")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let cfg: HostConfig = serde_json::from_value(value).map_err(|e| format!("host config: {e}"))?;
    let mut guard = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(running) = guard.as_ref() {
        return Ok(running.handle.addr.port());
    }
    // An engine on a phone never comes back armed by itself: iOS may have
    // killed the app hours ago, and arming is a decision made in the open app.
    if fresh_arm {
        std::fs::create_dir_all(&cfg.data_dir).map_err(|e| format!("data directory: {e}"))?;
        Ledger::open(&cfg.data_dir.join("ledger.db"))
            .and_then(|ledger| ledger.kv_set("arm_intent", ""))
            .map_err(|e| format!("could not clear arm intent: {e}"))?;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("runtime: {e}"))?;
    if !GATE.resume_if_unchanged(startup) {
        return Err("Startup cancelled by a newer lifecycle pause".into());
    }
    match runtime.block_on(start(cfg)) {
        Ok(handle) => {
            let port = handle.addr.port();
            *guard = Some(Running { handle, runtime });
            Ok(port)
        }
        Err(error) => {
            GATE.pause();
            Err(error)
        }
    }
}

/// Start the engine from a JSON `HostConfig` (plus `require_fresh_arm`,
/// default true). Returns the loopback port, or -1 with `gd_last_error` set.
/// Blocks while stores open; call it off the main thread.
#[unsafe(no_mangle)]
pub extern "C" fn gd_start(config_json: *const c_char) -> c_int {
    clear_error();
    if config_json.is_null() {
        set_error("config is null");
        return -1;
    }
    let text = match unsafe { CStr::from_ptr(config_json) }.to_str() {
        Ok(t) => t.to_owned(),
        Err(e) => {
            set_error(format!("config is not UTF-8: {e}"));
            return -1;
        }
    };
    match catch_unwind(AssertUnwindSafe(|| start_engine(&text))) {
        Ok(Ok(port)) => port as c_int,
        Ok(Err(e)) => {
            set_error(e);
            -1
        }
        Err(p) => {
            GATE.pause();
            set_error(format!("engine start panicked: {}", panic_text(p)));
            -1
        }
    }
}

/// Refuse every new broker write at once. No lock, no I/O: safe on the main
/// thread in the instant the app is told it is leaving the foreground.
#[unsafe(no_mangle)]
pub extern "C" fn gd_pause_entries() {
    GATE.pause();
}

/// Disarm and stop the engine. Blocks up to a few seconds; call it off the
/// main thread (inside a background task when the app is backgrounding).
#[unsafe(no_mangle)]
pub extern "C" fn gd_stop() {
    GATE.pause();
    let _ = catch_unwind(|| {
        let running = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(running) = running {
            running.handle.engine.disarm("user");
            running.runtime.block_on(running.handle.stop());
            running
                .runtime
                .shutdown_timeout(std::time::Duration::from_secs(3));
        }
    });
}

fn status_json() -> serde_json::Value {
    let guard = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some(running) => {
            let status = running.handle.engine.status();
            serde_json::json!({"running": true, "port": running.handle.addr.port(), "engine_id": status.engine_id,
                "armed": status.armed && GATE.allows_mutation(), "suspended": !GATE.allows_mutation()})
        }
        None => serde_json::json!({"running": false, "suspended": true}),
    }
}

/// JSON: running, port, engine_id, armed and suspended — the same object the
/// Android host returns. Free it with `gd_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn gd_status() -> *mut c_char {
    match catch_unwind(status_json) {
        Ok(v) => into_c(v.to_string()),
        Err(p) => {
            set_error(format!("status panicked: {}", panic_text(p)));
            std::ptr::null_mut()
        }
    }
}

/// Why the last call on this thread failed, or null when it did not. Free it
/// with `gd_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn gd_last_error() -> *mut c_char {
    match LAST_ERROR.with(|e| e.borrow().clone()) {
        Some(e) => into_c(e),
        None => std::ptr::null_mut(),
    }
}

/// Free a string this library returned. Null is ignored.
#[unsafe(no_mangle)]
pub extern "C" fn gd_string_free(text: *mut c_char) {
    if !text.is_null() {
        drop(unsafe { CString::from_raw(text) });
    }
}

/// The chart studies the Android chart uses, independent of the engine.
/// Writes `count` values into `output` (capacity `output_len`) and returns
/// how many were written, or -1 with `gd_last_error` set.
#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_study(
    input: *const c_double,
    count: usize,
    kind: c_int,
    period: c_int,
    output: *mut c_double,
    output_len: usize,
) -> c_int {
    clear_error();
    if count > crate::chart_studies::MAX_POINTS {
        set_error("too many chart points");
        return -1;
    }
    if (count > 0 && input.is_null()) || output.is_null() || period < 0 {
        set_error("invalid chart study arguments");
        return -1;
    }
    let values = if count == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(input, count) }
    };
    match catch_unwind(|| crate::chart_studies::compute(values, kind, period as usize)) {
        Ok(Ok(result)) if result.len() <= output_len => {
            unsafe { std::ptr::copy_nonoverlapping(result.as_ptr(), output, result.len()) };
            result.len() as c_int
        }
        Ok(Ok(result)) => {
            set_error(format!("output needs {} values", result.len()));
            -1
        }
        Ok(Err(e)) => {
            set_error(e);
            -1
        }
        Err(p) => {
            set_error(format!("chart study panicked: {}", panic_text(p)));
            -1
        }
    }
}

/// One trade's review marks: the market structure plus the few marks that explain
/// the trade (JSON in -> JSON out, as on Android). Call off the main thread. Free with `gd_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn gd_trade_review(request_json: *const c_char) -> *mut c_char {
    clear_error();
    if request_json.is_null() {
        set_error("request is null");
        return std::ptr::null_mut();
    }
    let text = match unsafe { CStr::from_ptr(request_json) }.to_str() {
        Ok(t) => t,
        Err(e) => {
            set_error(format!("not UTF-8: {e}"));
            return std::ptr::null_mut();
        }
    };
    match catch_unwind(|| crate::market_review::evaluate_json(text)) {
        Ok(out) => into_c(out),
        Err(p) => {
            set_error(format!("trade review panicked: {}", panic_text(p)));
            std::ptr::null_mut()
        }
    }
}

/// Run a Pine Script v4/v5/v6 chart study/indicator on iOS (JSON in -> JSON out). Free with `gd_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn gd_pine_run(request_json: *const c_char) -> *mut c_char {
    clear_error();
    if request_json.is_null() {
        set_error("request is null");
        return std::ptr::null_mut();
    }
    let text = match unsafe { CStr::from_ptr(request_json) }.to_str() {
        Ok(t) => t,
        Err(e) => {
            set_error(format!("not UTF-8: {e}"));
            return std::ptr::null_mut();
        }
    };
    match catch_unwind(|| {
        let out = match serde_json::from_str::<talyon_pine::RunRequest>(text) {
            Ok(req) => talyon_pine::run(&req, &talyon_pine::Limits::default()),
            Err(e) => talyon_pine::RunOutput {
                error: Some(talyon_pine::PineError::plain(format!(
                    "invalid request: {e}"
                ))),
                ..Default::default()
            },
        };
        serde_json::to_string(&out).unwrap_or_else(|_| "{}".into())
    }) {
        Ok(s) => into_c(s),
        Err(p) => {
            set_error(format!("pine_run panicked: {}", panic_text(p)));
            std::ptr::null_mut()
        }
    }
}

/// Run a Pine Script dual-mode (TV 1:1 + Real-Tick) strategy backtest on iOS. Free with `gd_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn gd_pine_backtest(request_json: *const c_char) -> *mut c_char {
    clear_error();
    if request_json.is_null() {
        set_error("request is null");
        return std::ptr::null_mut();
    }
    let text = match unsafe { CStr::from_ptr(request_json) }.to_str() {
        Ok(t) => t,
        Err(e) => {
            set_error(format!("not UTF-8: {e}"));
            return std::ptr::null_mut();
        }
    };
    match catch_unwind(|| {
        let out = match serde_json::from_str::<talyon_pine::BacktestRequest>(text) {
            Ok(req) => talyon_pine::backtest(&req, &talyon_pine::Limits::default()),
            Err(e) => talyon_pine::BacktestOutput {
                chart: talyon_pine::RunOutput {
                    error: Some(talyon_pine::PineError::plain(format!(
                        "invalid request: {e}"
                    ))),
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        serde_json::to_string(&out).unwrap_or_else(|_| "{}".into())
    }) {
        Ok(s) => into_c(s),
        Err(p) => {
            set_error(format!("pine_backtest panicked: {}", panic_text(p)));
            std::ptr::null_mut()
        }
    }
}

/// Built-in 34+ study catalog JSON for iOS chart picker. Free with `gd_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn gd_study_catalog() -> *mut c_char {
    into_c(serde_json::to_string(&talyon_pine::ta::study_catalog()).unwrap_or_else(|_| "[]".into()))
}

/// Compute any built-in chart study on iOS (JSON `{id, period, param2?, bars}` -> JSON StudyResult).
#[unsafe(no_mangle)]
pub extern "C" fn gd_study_compute(request_json: *const c_char) -> *mut c_char {
    #[derive(serde::Deserialize)]
    struct Req {
        id: String,
        #[serde(default = "def_p")]
        period: usize,
        param2: Option<f64>,
        bars: Vec<talyon_pine::Bar>,
    }
    fn def_p() -> usize {
        14
    }
    clear_error();
    if request_json.is_null() {
        set_error("request is null");
        return std::ptr::null_mut();
    }
    let text = match unsafe { CStr::from_ptr(request_json) }.to_str() {
        Ok(t) => t,
        Err(e) => {
            set_error(format!("not UTF-8: {e}"));
            return std::ptr::null_mut();
        }
    };
    match catch_unwind(|| -> Result<String, String> {
        let req: Req = serde_json::from_str(text).map_err(|e| format!("study request: {e}"))?;
        let res = talyon_pine::ta::compute_study(&req.bars, &req.id, req.period, req.param2)?;
        serde_json::to_string(&res).map_err(|e| e.to_string())
    }) {
        Ok(Ok(s)) => into_c(s),
        Ok(Err(e)) => {
            set_error(e);
            std::ptr::null_mut()
        }
        Err(p) => {
            set_error(format!("study_compute panicked: {}", panic_text(p)));
            std::ptr::null_mut()
        }
    }
}

/// On-device Edge AI (System-1 Nexus v6 SIMD decision + active exit + portfolio heat + TradeLM v5 INT8 BPE chat).
/// JSON in -> JSON out, identical to the Browser WASM `evaluate_edge_ai` and Android `edgeAi` contract.
/// Free returned string with `gd_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn gd_edge_ai(request_json: *const c_char) -> *mut c_char {
    clear_error();
    if request_json.is_null() {
        set_error("request is null");
        return std::ptr::null_mut();
    }
    let text = match unsafe { CStr::from_ptr(request_json) }.to_str() {
        Ok(t) => t,
        Err(e) => {
            set_error(format!("not UTF-8: {e}"));
            return std::ptr::null_mut();
        }
    };
    match catch_unwind(|| crate::edge_ai::evaluate_edge_ai(text)) {
        Ok(s) => into_c(s),
        Err(p) => {
            set_error(format!("edge_ai panicked: {}", panic_text(p)));
            std::ptr::null_mut()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(p: *mut c_char) -> Option<String> {
        if p.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        gd_string_free(p);
        Some(s)
    }

    // One test: the host is process-wide state, and parallel tests would race on it.
    #[test]
    fn the_host_refuses_bad_config_then_starts_pauses_and_stops_a_sim_engine() {
        let bad = CString::new("{not json").unwrap();
        assert_eq!(gd_start(bad.as_ptr()), -1);
        assert!(take(gd_last_error()).unwrap().starts_with("config JSON"));
        assert_eq!(gd_start(std::ptr::null()), -1);
        let status: serde_json::Value = serde_json::from_str(&take(gd_status()).unwrap()).unwrap();
        assert_eq!(status["running"], false);
        assert!(!GATE.allows_mutation());

        let dir = tempfile::tempdir().unwrap();
        let cfg = serde_json::json!({"engine_id": "ios-test", "bind": "127.0.0.1:0", "token": "t",
            "data_dir": dir.path(), "transport": {"kind": "sim"}})
        .to_string();
        let cfg = CString::new(cfg).unwrap();
        let port = gd_start(cfg.as_ptr());
        assert!(port > 0, "{:?}", take(gd_last_error()));
        assert!(take(gd_last_error()).is_none());
        assert_eq!(
            gd_start(cfg.as_ptr()),
            port,
            "a second start returns the running engine"
        );
        let status: serde_json::Value = serde_json::from_str(&take(gd_status()).unwrap()).unwrap();
        assert_eq!(status["running"], true);
        assert_eq!(status["suspended"], false);
        assert_eq!(status["armed"], false);
        gd_pause_entries();
        assert!(!GATE.allows_mutation());
        let status: serde_json::Value = serde_json::from_str(&take(gd_status()).unwrap()).unwrap();
        assert_eq!(status["suspended"], true);
        gd_stop();
        let status: serde_json::Value = serde_json::from_str(&take(gd_status()).unwrap()).unwrap();
        assert_eq!(status["running"], false);
    }

    #[test]
    fn chart_study_reports_a_short_buffer_instead_of_overrunning_it() {
        let input = [1.0, 2.0, 3.0, 4.0];
        let mut out = [0.0; 1];
        assert_eq!(
            gd_chart_study(
                input.as_ptr(),
                input.len(),
                1,
                2,
                out.as_mut_ptr(),
                out.len()
            ),
            -1
        );
        let mut out = [0.0; 4];
        assert_eq!(
            gd_chart_study(
                input.as_ptr(),
                input.len(),
                1,
                2,
                out.as_mut_ptr(),
                out.len()
            ),
            4
        );
        assert!(out[0].is_nan());
        assert_eq!(&out[1..], &[1.5, 2.5, 3.5]);
    }

    #[test]
    fn pine_and_study_catalog_ffi_work() {
        let cat: serde_json::Value =
            serde_json::from_str(&take(gd_study_catalog()).unwrap()).unwrap();
        assert!(cat.as_array().unwrap().len() >= 30);

        let bars: Vec<serde_json::Value> = (0..60).map(|i| {
            let p = 2000.0 + (i as f64) * 1.5;
            serde_json::json!({"time": 1_700_000_000 + i * 900, "open": p, "high": p + 2.0, "low": p - 2.0, "close": p + 1.0, "volume": 100.0})
        }).collect();
        let study_req = CString::new(
            serde_json::json!({"id": "supertrend", "period": 10, "param2": 2.0, "bars": bars})
                .to_string(),
        )
        .unwrap();
        let study_out: serde_json::Value =
            serde_json::from_str(&take(gd_study_compute(study_req.as_ptr())).unwrap()).unwrap();
        assert!(!study_out["series"].as_array().unwrap().is_empty());

        let pine_req = CString::new(serde_json::json!({
            "source": "//@version=5\nindicator('Test', overlay=true)\nplot(ta.ema(close, 9), 'EMA9')",
            "symbol": "XAUUSD", "tf": "M15", "bars": bars
        }).to_string()).unwrap();
        let pine_out: serde_json::Value =
            serde_json::from_str(&take(gd_pine_run(pine_req.as_ptr())).unwrap()).unwrap();
        assert!(pine_out["error"].is_null());
        assert_eq!(pine_out["plots"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn edge_ai_ffi_status_and_null_guard_work() {
        assert!(gd_edge_ai(std::ptr::null()).is_null());
        assert!(take(gd_last_error()).unwrap().contains("null"));

        let req = CString::new(r#"{"op":"status"}"#).unwrap();
        let out: serde_json::Value =
            serde_json::from_str(&take(gd_edge_ai(req.as_ptr())).unwrap()).unwrap();
        assert_eq!(out["ok"], true);
        assert!(out["result"]["loaded_markets"].is_array());
        assert!(out["result"]["trade_lm"].is_object());
        assert!(out["result"]["router"].is_object());
    }
}
