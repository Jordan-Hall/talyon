//! `gd-desktop-ffi` — True Cross-Platform Native Desktop Bridge for Kedge Open-Core.
//!
//! Direct OS GPU Instancing + In-Process `gd-core` Single Broker Writer:
//! - Windows: WinUI 3 / .NET 9 NativeAOT (`talyon_desktop_ffi.dll` + Direct3D HLSL instanced shader)
//! - macOS:   SwiftUI + AppKit (`libgd_desktop_ffi.a` + Metal MSL instanced shader)
//! - Linux:   GTK4 + Libadwaita (direct Rust crate + OpenGL/Vulkan GLSL instanced shader)
//!
//! Zero Electron. Zero WebView. Zero wgpu bloat. Zero GPU->CPU readback on native GPU surfaces.

pub mod accounts;
pub mod brand;
pub mod hosted;
pub mod updater;
pub use brand::{active_brand_profile, set_active_brand_json, DesktopBrandProfile};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::{c_char, c_float, c_int, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
pub use talyon_ai_harness;
use talyon_chart_gpu::{
    hotkeys::{evaluate_hotkey, HotkeyConfig, KeyChord},
    scene::{DomRow, DrawingOverlay, GpuQuad, TradeLineOverlay},
    ChartPointerEvent, ChartSurfaceEngine, MultiMonitorLink, WorkspaceLinkHub,
};
use talyon_core::host::{start, Handle, HostConfig};

pub const OPEN_CORE_PROJECT_NAME: &str = "Kedge";
pub const OPEN_CORE_PROTOCOL_VERSION: u32 = 2;

pub type EventCallback = extern "C" fn(*const c_char, *mut c_void);

/// What every attempt to trade a broker account from a desktop is told.
pub(crate) const VIEW_ONLY: &str =
    "Broker accounts are view only on this computer. Trade from the phone app or MetaTrader.";

/// Built so that no broker account can be traded from it.
pub const BROKERS_VIEW_ONLY: bool = cfg!(feature = "view-only-brokers");

struct RunningHost {
    /// A broker account, not the example engine: it cannot be armed here.
    broker: bool,
    handle: Handle,
    runtime: tokio::runtime::Runtime,
    /// Whose engine this is: every account keeps its own folder.
    data_dir: PathBuf,
}

struct EventSink {
    cb: EventCallback,
    user_data: usize,
}

static HOST: Mutex<Option<RunningHost>> = Mutex::new(None);
#[cfg(test)]
static ONE_HOST_AT_A_TIME: Mutex<()> = Mutex::new(());
static EVENT_SINK: Mutex<Option<EventSink>> = Mutex::new(None);
static CHARTS: LazyLock<Mutex<HashMap<i64, ChartSurfaceEngine>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_CHART_ID: AtomicI64 = AtomicI64::new(1);
static WORKSPACE_HUB: LazyLock<WorkspaceLinkHub> = LazyLock::new(WorkspaceLinkHub::default);
static HOTKEYS: LazyLock<Mutex<HotkeyConfig>> =
    LazyLock::new(|| Mutex::new(HotkeyConfig::default()));
static AI_RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("ai harness tokio runtime")
});
static AI_HARNESS: LazyLock<Arc<talyon_ai_harness::AiHarness>> = LazyLock::new(|| {
    let db_path = std::env::var("KEDGE_AI_DB")
        .ok()
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var("LOCALAPPDATA")
                .or_else(|_| std::env::var("XDG_DATA_HOME"))
                .or_else(|_| std::env::var("HOME").map(|h| format!("{h}/.local/share")))
                .ok()
                .map(|root| {
                    std::path::PathBuf::from(root)
                        .join("KedgeDesktop")
                        .join("ai-harness.db")
                })
        });
    talyon_ai_harness::AiHarness::open(db_path.as_deref())
        .or_else(|_| talyon_ai_harness::AiHarness::open(None))
        .expect("init ai harness")
});

pub fn ai_harness() -> Arc<talyon_ai_harness::AiHarness> {
    Arc::clone(&AI_HARNESS)
}

pub fn ai_runtime_handle() -> tokio::runtime::Handle {
    AI_RUNTIME.handle().clone()
}

thread_local! {
    static LAST_ERROR: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn set_error(msg: impl Into<String>) {
    LAST_ERROR.with(|e| *e.borrow_mut() = Some(msg.into()));
}
fn clear_error() {
    LAST_ERROR.with(|e| *e.borrow_mut() = None);
}
fn into_c(s: String) -> *mut c_char {
    CString::new(s.replace('\0', " "))
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}
fn read_c(ptr: *const c_char) -> Result<String, String> {
    if ptr.is_null() {
        return Err("null C string".into());
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map(|s| s.to_owned())
        .map_err(|e| format!("invalid UTF-8: {e}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopRuntimeInfo {
    pub project: String,
    pub protocol_version: u32,
    pub os: String,
    pub arch: String,
    pub renderer_mode: String,
    pub modular_crates: Vec<String>,
    pub webview_used: bool,
    /// See [`BROKERS_VIEW_ONLY`]: the app then offers no trading on them.
    pub brokers_view_only: bool,
}

pub fn runtime_info() -> DesktopRuntimeInfo {
    DesktopRuntimeInfo {
        project: OPEN_CORE_PROJECT_NAME.into(),
        protocol_version: OPEN_CORE_PROTOCOL_VERSION,
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        renderer_mode: "direct_native_gpu_instanced_240fps".into(),
        modular_crates: vec![
            "gd-studies".into(),
            "gd-alerts".into(),
            "gd-sizing".into(),
            "gd-propguard".into(),
            "gd-orders".into(),
            "gd-positions".into(),
            "gd-copier".into(),
            "gd-analytics".into(),
            "gd-scanner".into(),
            "gd-exec-audit".into(),
            "gd-pine".into(),
            "gd-orderflow".into(),
            "gd-chart-gpu".into(),
            "gd-ai-harness".into(),
        ],
        webview_used: false,
        brokers_view_only: BROKERS_VIEW_ONLY,
    }
}

pub fn start_host_json(config_json: &str) -> Result<u16, String> {
    start_host_with(config_json, None)
}

/// The same engine for an account the app itself speaks to: see [`hosted`].
pub fn start_hosted_json(config_json: &str, ask: hosted::AskCallback) -> Result<u16, String> {
    start_host_with(config_json, Some(ask))
}

/// What the app adds to the config of an account it speaks to: its markets, and
/// the settings and rules the hub keeps for it.
#[derive(Default, Deserialize)]
#[serde(default)]
struct HostedSetup {
    symbols: Vec<String>,
    settings: Option<serde_json::Map<String, serde_json::Value>>,
    rulebook: Option<serde_json::Value>,
}

/// A saved account's settings, or a new one's with every protection off, as
/// `talyon_core::host::start` leaves them.
async fn start_hosted(
    mut cfg: HostConfig,
    own: HostedSetup,
    ask: hosted::AskCallback,
) -> Result<Handle, String> {
    use talyon_core::settings::{Settings, TransportConfig};
    std::fs::create_dir_all(&cfg.data_dir).map_err(|e| format!("data dir: {e}"))?;
    let ledger = Arc::new(
        talyon_core::ledger::Ledger::open(&cfg.data_dir.join("ledger.db"))
            .map_err(|e| format!("ledger: {e}"))?,
    );
    if cfg.clear_arm_intent_on_start {
        ledger
            .kv_set("arm_intent", "")
            .map_err(|_| "cannot clear previous arm intent".to_string())?;
    }
    let bars = Arc::new(
        talyon_core::candles::BarStore::open(&cfg.data_dir.join("bars.db"))
            .map_err(|e| format!("bars: {e}"))?,
    );
    let mut settings: Settings = match ledger
        .kv_get("settings")
        .map_err(|e| format!("saved settings: {e}"))?
    {
        Some(raw) => serde_json::from_str(&raw)
            .map_err(|e| format!("saved settings are invalid; refusing to reset policy: {e}"))?,
        None => {
            let mut new = cfg.initial_settings.take().unwrap_or_default();
            new.retire_old_protection_defaults();
            new
        }
    };
    // What the member's other devices saved for this account comes first.
    if let Some(theirs) = own.settings {
        let mut all = serde_json::to_value(&settings).map_err(|e| e.to_string())?;
        if let Some(all) = all.as_object_mut() {
            all.extend(theirs);
        }
        settings = serde_json::from_value(all)
            .map_err(|e| format!("this account's saved settings are not readable: {e}"))?;
    }
    if let Some(book) = own.rulebook {
        let book: talyon_core::rulebook::Book = serde_json::from_value(book)
            .map_err(|e| format!("this account's saved rules are not readable: {e}"))?;
        let raw = serde_json::to_string(&book).map_err(|e| e.to_string())?;
        ledger
            .kv_set("rulebook", &raw)
            .map_err(|_| "could not save this account's rules".to_string())?;
    }
    // The engine's own word for "no broker login here"; the link itself is ours.
    settings.transport = TransportConfig::Sim;
    if !own.symbols.is_empty() {
        settings.symbols = own.symbols;
    }
    settings.normalize();
    settings.clamp_saved_thresholds();
    settings.validate()?;
    let saved =
        serde_json::to_string(&settings).map_err(|_| "could not encode settings".to_string())?;
    ledger
        .kv_set("settings", &saved)
        .map_err(|_| "could not save settings".to_string())?;
    let link = Arc::new(hosted::HostedTransport::new(ask));
    talyon_core::host::start_with(cfg, settings, ledger, bars, link).await
}

/// Locks a broker account's engine twice over: it never arms, and its connection
/// is marked read only in the profile it logs in with, so the session itself
/// refuses every order, change and close.
fn lock_to_viewing(cfg: &mut HostConfig) -> Result<(), String> {
    use talyon_core::settings::TransportConfig;
    let path = match &cfg.transport {
        Some(TransportConfig::Mt5Native {
            login_profile_path, ..
        }) => login_profile_path.clone(),
        _ => return Err(VIEW_ONLY.into()),
    };
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("connection profile: {e}"))?;
    let mut profile: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("connection profile: {e}"))?;
    profile
        .get_mut("account")
        .and_then(|a| a.as_object_mut())
        .ok_or("The profile has no account identity")?
        .insert("read_only".into(), true.into());
    std::fs::write(&path, profile.to_string()).map_err(|e| format!("connection profile: {e}"))?;
    cfg.find_only = true;
    Ok(())
}

fn start_host_with(config_json: &str, ask: Option<hosted::AskCallback>) -> Result<u16, String> {
    let value: serde_json::Value =
        serde_json::from_str(config_json).map_err(|e| format!("host config: {e}"))?;
    // The same key the phone sends: true clears what was armed before, so a
    // newly connected account always starts with trading off.
    let fresh_arm = value
        .get("require_fresh_arm")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    // Rules that cannot be read are an error, never "no rules".
    let own: HostedSetup = match value.get("hosted") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("account setup: {e}"))?,
        None => HostedSetup::default(),
    };
    let broker = value["transport"]["kind"].as_str() != Some("sim");
    let mut cfg: HostConfig =
        serde_json::from_value(value).map_err(|e| format!("host config: {e}"))?;
    if fresh_arm {
        cfg.clear_arm_intent_on_start = true;
    }
    if BROKERS_VIEW_ONLY && broker && ask.is_none() {
        lock_to_viewing(&mut cfg)?;
    }
    let mut guard = HOST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(running) = guard.as_ref() {
        // Never hand one account's engine to somebody asking for another's.
        if running.data_dir != cfg.data_dir {
            return Err("another account's engine is still running; stop it first".into());
        }
        return Ok(running.handle.addr.port());
    }
    let data_dir = cfg.data_dir.clone();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("tokio runtime: {e}"))?;
    let handle = match ask {
        Some(ask) => runtime.block_on(start_hosted(cfg, own, ask))?,
        None => runtime.block_on(start(cfg))?,
    };
    let port = handle.addr.port();

    let mut rx = handle.engine.subscribe();
    runtime.spawn(async move {
        while let Ok(ev) = rx.recv().await {
            if let Ok(json) = serde_json::to_string(&ev) {
                let sink = EVENT_SINK.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(s) = sink.as_ref() {
                    if let Ok(cstr) = CString::new(json) {
                        (s.cb)(cstr.as_ptr(), s.user_data as *mut c_void);
                    }
                }
            }
        }
    });

    *guard = Some(RunningHost {
        broker,
        handle,
        runtime,
        data_dir,
    });
    Ok(port)
}

/// The built-in example engine: a made-up chart, no broker and no live prices.
pub(crate) fn demo_config(data_dir: &std::path::Path, token: &str) -> String {
    serde_json::json!({
        "engine_id": "kedge-desktop-local",
        "bind": "127.0.0.1:0",
        "token": token,
        "data_dir": data_dir,
        "transport": { "kind": "sim", "balance": 100000.0 },
        "symbols": ["XAUUSD", "BTCUSD", "EURUSD", "US100", "GER40"]
    })
    .to_string()
}

/// Starts the example engine on this computer's own address.
pub fn start_demo_host(data_dir: &str) -> Result<u16, String> {
    std::fs::create_dir_all(data_dir).map_err(|e| format!("create data_dir: {e}"))?;
    start_host_json(&demo_config(std::path::Path::new(data_dir), ""))
}

pub fn stop_host() {
    let running = HOST.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(r) = running {
        r.handle.engine.disarm("desktop_shutdown");
        r.runtime.block_on(r.handle.stop());
        r.runtime
            .shutdown_timeout(std::time::Duration::from_secs(3));
    }
}

pub fn host_status_json() -> serde_json::Value {
    let guard = HOST.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some(r) => {
            let st = r.handle.engine.status();
            serde_json::json!({ "running": true, "port": r.handle.addr.port(), "engine_id": st.engine_id, "armed": st.armed })
        }
        None => serde_json::json!({ "running": false, "armed": false }),
    }
}

pub fn arm_with_biometric(biometric_verified: bool, _reason: &str) -> Result<bool, String> {
    if !biometric_verified {
        return Err("OS biometric verification (Windows Hello / Touch ID / Polkit) is required to arm live execution".into());
    }
    let guard = HOST.lock().unwrap_or_else(|e| e.into_inner());
    let Some(r) = guard.as_ref() else {
        return Err("engine is not running".into());
    };
    if r.broker {
        return Err(VIEW_ONLY.into());
    }
    let ack = talyon_core::engine::ArmAck {
        warning_read: true,
        real_account: true,
    };
    r.handle
        .engine
        .arm(&ack)
        .map(|st| st.armed)
        .map_err(|e| e.to_string())
}

pub fn disarm_host(reason: &str) -> bool {
    let guard = HOST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = guard.as_ref() {
        !r.handle.engine.disarm(reason).armed
    } else {
        true
    }
}

pub fn workspace_hub() -> WorkspaceLinkHub {
    WORKSPACE_HUB.clone()
}

// ============================================================================
// C-ABI EXPORTS
// ============================================================================

/// MT5 accounts: one JSON request, one JSON answer (see `accounts`). It may
/// wait on the network, so never call it on the screen's thread.
#[unsafe(no_mangle)]
pub extern "C" fn gd_accounts_call(request_json: *const c_char) -> *mut c_char {
    let request = read_c(request_json)
        .and_then(|t| serde_json::from_str(&t).map_err(|e| format!("invalid request: {e}")));
    let answer = match request {
        Ok(request) => accounts::call(&request),
        Err(e) => serde_json::json!({ "ok": false, "error": e }),
    };
    into_c(answer.to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_info_json() -> *mut c_char {
    into_c(serde_json::to_string(&runtime_info()).unwrap_or_else(|_| "{}".into()))
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_brand_json() -> *mut c_char {
    into_c(serde_json::to_string(&active_brand_profile()).unwrap_or_else(|_| "{}".into()))
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_set_brand_json(brand_json: *const c_char) -> c_int {
    clear_error();
    let text = match read_c(brand_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return -1;
        }
    };
    match set_active_brand_json(&text) {
        Ok(_) => 1,
        Err(e) => {
            set_error(e);
            -1
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_last_error() -> *mut c_char {
    LAST_ERROR.with(|e| {
        e.borrow()
            .as_ref()
            .map(|s| into_c(s.clone()))
            .unwrap_or(std::ptr::null_mut())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_string_free(text: *mut c_char) {
    if !text.is_null() {
        drop(unsafe { CString::from_raw(text) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_start(config_json: *const c_char) -> c_int {
    clear_error();
    let text = match read_c(config_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return -1;
        }
    };
    match catch_unwind(AssertUnwindSafe(|| start_host_json(&text))) {
        Ok(Ok(port)) => port as c_int,
        Ok(Err(e)) => {
            set_error(e);
            -1
        }
        Err(_) => {
            set_error("gd_desktop_start panicked");
            -1
        }
    }
}

/// Starts the engine for a paper account. `ask` is called with a request
/// number and JSON for everything the engine wants from the account; the app
/// answers each with `gd_desktop_hosted_answer`.
#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_start_hosted(
    config_json: *const c_char,
    ask: Option<hosted::AskCallback>,
) -> c_int {
    clear_error();
    let (text, ask) = match (read_c(config_json), ask) {
        (Ok(s), Some(ask)) => (s, ask),
        (Err(e), _) => {
            set_error(e);
            return -1;
        }
        (_, None) => {
            set_error("nothing to ask about the account");
            return -1;
        }
    };
    match catch_unwind(AssertUnwindSafe(|| start_hosted_json(&text, ask))) {
        Ok(Ok(port)) => port as c_int,
        Ok(Err(e)) => {
            set_error(e);
            -1
        }
        Err(_) => {
            set_error("gd_desktop_start_hosted panicked");
            -1
        }
    }
}

/// The reply to one request: 1 when it was still waited for, else 0.
#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_hosted_answer(id: i64, reply_json: *const c_char) -> c_int {
    let reply = read_c(reply_json)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        // Not readable is not an answer: the engine treats it as unknown.
        .unwrap_or_else(|| serde_json::json!({ "unknown": true }));
    hosted::answer(id, reply) as c_int
}

/// A live price for the account's markets.
#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_hosted_tick(
    symbol: *const c_char,
    bid: f64,
    ask: f64,
    time_ms: i64,
) -> c_int {
    let Ok(symbol) = read_c(symbol) else { return 0 };
    if !(bid > 0.0 && ask >= bid && bid.is_finite() && ask.is_finite()) {
        return 0;
    }
    hosted::tick(talyon_core::model::Tick {
        symbol,
        time_ms,
        bid,
        ask,
    });
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_start_demo(data_dir: *const c_char) -> c_int {
    clear_error();
    let dir = match read_c(data_dir) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return -1;
        }
    };
    match catch_unwind(AssertUnwindSafe(|| start_demo_host(&dir))) {
        Ok(Ok(port)) => port as c_int,
        Ok(Err(e)) => {
            set_error(e);
            -1
        }
        Err(_) => {
            set_error("gd_desktop_start_demo panicked");
            -1
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_stop() {
    let _ = catch_unwind(stop_host);
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_status() -> *mut c_char {
    into_c(host_status_json().to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_arm_with_biometric(
    biometric_verified: c_int,
    reason: *const c_char,
) -> c_int {
    clear_error();
    let why = read_c(reason).unwrap_or_else(|_| "desktop_biometric".into());
    match arm_with_biometric(biometric_verified != 0, &why) {
        Ok(true) => 1,
        Ok(false) => 0,
        Err(e) => {
            set_error(e);
            -1
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_disarm(reason: *const c_char) -> c_int {
    let why = read_c(reason).unwrap_or_else(|_| "user".into());
    if disarm_host(&why) {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_subscribe_events(
    callback: Option<EventCallback>,
    user_data: *mut c_void,
) -> c_int {
    let mut guard = EVENT_SINK.lock().unwrap_or_else(|e| e.into_inner());
    *guard = callback.map(|cb| EventSink {
        cb,
        user_data: user_data as usize,
    });
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_compute_studies(request_json: *const c_char) -> *mut c_char {
    #[derive(Deserialize)]
    struct Req {
        bars: Vec<talyon_studies::Bar>,
        specs: Vec<serde_json::Value>,
    }
    clear_error();
    let text = match read_c(request_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let req: Req = match serde_json::from_str(&text) {
        Ok(r) => r,
        Err(e) => {
            set_error(e.to_string());
            return std::ptr::null_mut();
        }
    };
    match talyon_studies::catalogue::draw(&req.bars, &req.specs) {
        Ok((studies, failed)) => {
            into_c(serde_json::json!({ "studies": studies, "failed": failed }).to_string())
        }
        Err(e) => {
            set_error(e);
            std::ptr::null_mut()
        }
    }
}

/// Every study offered: name, what it shows and how it is drawn.
#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_study_catalogue() -> *mut c_char {
    clear_error();
    into_c(serde_json::json!({ "studies": talyon_studies::catalogue::catalogue() }).to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_compute_profile(request_json: *const c_char) -> *mut c_char {
    #[derive(Deserialize)]
    struct Req {
        bars: Vec<talyon_studies::Bar>,
        from_time: Option<i64>,
        to_time: Option<i64>,
        #[serde(default = "d_bins")]
        bins: usize,
        #[serde(default)]
        include_tpo: bool,
        #[serde(default)]
        include_cvd: bool,
    }
    fn d_bins() -> usize {
        32
    }
    clear_error();
    let text = match read_c(request_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let req: Req = match serde_json::from_str(&text) {
        Ok(r) => r,
        Err(e) => {
            set_error(e.to_string());
            return std::ptr::null_mut();
        }
    };
    let from = req
        .from_time
        .unwrap_or_else(|| req.bars.first().map(|b| b.time).unwrap_or(0));
    let to = req
        .to_time
        .unwrap_or_else(|| req.bars.last().map(|b| b.time).unwrap_or(i64::MAX));
    let vp = talyon_studies::profile::fixed_range_volume_profile(&req.bars, from, to, req.bins);
    let tpo = req
        .include_tpo
        .then(|| talyon_studies::profile::tpo_profile(&req.bars, req.bins.clamp(12, 64), 4))
        .flatten();
    let cvd = req
        .include_cvd
        .then(|| talyon_studies::finite_opt(&talyon_studies::profile::cvd(&req.bars)));
    into_c(serde_json::json!({ "volume_profile": vp, "tpo_profile": tpo, "cvd": cvd }).to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_trade_preview(request_json: *const c_char) -> *mut c_char {
    #[derive(Deserialize)]
    struct Req {
        input: talyon_sizing::TicketInput,
        terms: talyon_sizing::SymbolTerms,
        quote: talyon_sizing::Quote,
    }
    clear_error();
    let text = match read_c(request_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let req: Req = match serde_json::from_str(&text) {
        Ok(r) => r,
        Err(e) => {
            set_error(e.to_string());
            return std::ptr::null_mut();
        }
    };
    match talyon_sizing::preview_ticket(&req.input, &req.terms, req.quote) {
        Ok(p) => into_c(serde_json::to_string(&p).unwrap_or_else(|_| "{}".into())),
        Err(e) => {
            set_error(e);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_propguard_presets() -> *mut c_char {
    let presets = vec![
        talyon_propguard::preset("ftmo", 100_000.0),
        talyon_propguard::preset("fundednext", 100_000.0),
        talyon_propguard::preset("alphacapital", 100_000.0),
        talyon_propguard::preset("the5ers", 100_000.0),
    ];
    into_c(serde_json::json!({ "presets": presets }).to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_eval_hotkey(chord_json: *const c_char, armed: c_int) -> *mut c_char {
    clear_error();
    let text = match read_c(chord_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let chord: KeyChord = match serde_json::from_str(&text) {
        Ok(c) => c,
        Err(e) => {
            set_error(e.to_string());
            return std::ptr::null_mut();
        }
    };
    let cfg = HOTKEYS.lock().unwrap_or_else(|e| e.into_inner());
    into_c(
        serde_json::to_string(&evaluate_hotkey(&cfg, &chord, armed != 0))
            .unwrap_or_else(|_| "{}".into()),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_default_hotkeys() -> *mut c_char {
    let cfg = HOTKEYS.lock().unwrap_or_else(|e| e.into_inner());
    into_c(serde_json::to_string(&*cfg).unwrap_or_else(|_| "{}".into()))
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_workspace_link_update(link_json: *const c_char) -> c_int {
    clear_error();
    let text = match read_c(link_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return -1;
        }
    };
    let link: MultiMonitorLink = match serde_json::from_str(&text) {
        Ok(l) => l,
        Err(e) => {
            set_error(e.to_string());
            return -1;
        }
    };
    WORKSPACE_HUB.update(link);
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_workspace_link_get(group_name: *const c_char) -> *mut c_char {
    clear_error();
    let group = match read_c(group_name) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    match WORKSPACE_HUB.get(&group) {
        Some(link) => into_c(serde_json::to_string(&link).unwrap_or_else(|_| "{}".into())),
        None => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_create(
    symbol: *const c_char,
    timeframe: *const c_char,
    width_px: c_float,
    height_px: c_float,
    dpi_scale: c_float,
) -> i64 {
    let sym = read_c(symbol).unwrap_or_else(|_| "XAUUSD".into());
    let tf = read_c(timeframe).unwrap_or_else(|_| "M15".into());
    let id = NEXT_CHART_ID.fetch_add(1, Ordering::Relaxed);
    CHARTS.lock().unwrap_or_else(|e| e.into_inner()).insert(
        id,
        ChartSurfaceEngine::new(sym, tf, width_px, height_px, dpi_scale),
    );
    id
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_destroy(chart_id: i64) {
    CHARTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&chart_id);
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_resize(
    chart_id: i64,
    width_px: c_float,
    height_px: c_float,
    dpi_scale: c_float,
) -> c_int {
    let mut map = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = map.get_mut(&chart_id) else {
        set_error("unknown chart_id");
        return -1;
    };
    c.resize(width_px, height_px, dpi_scale);
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_set_bars_json(chart_id: i64, bars_json: *const c_char) -> c_int {
    let text = match read_c(bars_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return -1;
        }
    };
    let bars: Vec<talyon_studies::Bar> = match serde_json::from_str(&text) {
        Ok(b) => b,
        Err(e) => {
            set_error(e.to_string());
            return -1;
        }
    };
    let mut map = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = map.get_mut(&chart_id) else {
        set_error("unknown chart_id");
        return -1;
    };
    c.set_bars(bars);
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_set_studies_json(chart_id: i64, specs_json: *const c_char) -> c_int {
    let text = match read_c(specs_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return -1;
        }
    };
    let specs: Vec<serde_json::Value> = match serde_json::from_str(&text) {
        Ok(s) => s,
        Err(e) => {
            set_error(e.to_string());
            return -1;
        }
    };
    let mut map = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = map.get_mut(&chart_id) else {
        set_error("unknown chart_id");
        return -1;
    };
    match talyon_studies::catalogue::draw(&c.bars, &specs) {
        Ok((out, _)) => {
            c.set_studies(out.into_iter().map(|d| d.output).collect());
            1
        }
        Err(e) => {
            set_error(e);
            -1
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_set_trade_lines_json(
    chart_id: i64,
    trade_lines_json: *const c_char,
) -> c_int {
    let text = match read_c(trade_lines_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return -1;
        }
    };
    let lines: Vec<TradeLineOverlay> = match serde_json::from_str(&text) {
        Ok(l) => l,
        Err(e) => {
            set_error(e.to_string());
            return -1;
        }
    };
    let mut map = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = map.get_mut(&chart_id) else {
        set_error("unknown chart_id");
        return -1;
    };
    c.set_trade_lines(lines);
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_set_drawings_json(chart_id: i64, drawings_json: *const c_char) -> c_int {
    let text = match read_c(drawings_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return -1;
        }
    };
    let drawings: Vec<DrawingOverlay> = match serde_json::from_str(&text) {
        Ok(d) => d,
        Err(e) => {
            set_error(e.to_string());
            return -1;
        }
    };
    let mut map = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = map.get_mut(&chart_id) else {
        set_error("unknown chart_id");
        return -1;
    };
    c.set_drawings(drawings);
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_set_dom_json(
    chart_id: i64,
    dom_rows_json: *const c_char,
    show_dock: c_int,
) -> c_int {
    let text = match read_c(dom_rows_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return -1;
        }
    };
    let rows: Vec<DomRow> = match serde_json::from_str(&text) {
        Ok(r) => r,
        Err(e) => {
            set_error(e.to_string());
            return -1;
        }
    };
    let mut map = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = map.get_mut(&chart_id) else {
        set_error("unknown chart_id");
        return -1;
    };
    c.set_dom(rows, show_dock != 0);
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_pointer_event(chart_id: i64, event_json: *const c_char) -> *mut c_char {
    let text = match read_c(event_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let ev: ChartPointerEvent = match serde_json::from_str(&text) {
        Ok(e) => e,
        Err(e) => {
            set_error(e.to_string());
            return std::ptr::null_mut();
        }
    };
    let mut map = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = map.get_mut(&chart_id) else {
        set_error("unknown chart_id");
        return std::ptr::null_mut();
    };
    let res = c.on_pointer(ev);
    into_c(serde_json::to_string(&res).unwrap_or_else(|_| "{}".into()))
}

/// Direct 240fps GPU fast path: copies flat 32-byte `GpuQuad` instances straight into the OS GPU
/// mapped buffer (Direct3D `Map`, Metal `MTLBuffer.contents()`, OpenGL `glBufferSubData`).
/// Returns the number of instances written, or -1 on error.
#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_copy_quads(
    chart_id: i64,
    out_quads: *mut GpuQuad,
    max_quads: usize,
) -> c_int {
    if out_quads.is_null() {
        set_error("out_quads is null");
        return -1;
    }
    let mut map = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = map.get_mut(&chart_id) else {
        set_error("unknown chart_id");
        return -1;
    };
    let quads = c.prepare_frame_quads();
    let count = quads.len().min(max_quads);
    if count > 0 {
        unsafe { std::ptr::copy_nonoverlapping(quads.as_ptr(), out_quads, count) };
    }
    count as c_int
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_render_rgba8(
    chart_id: i64,
    out_buf: *mut u8,
    out_capacity: usize,
) -> c_int {
    if out_buf.is_null() {
        set_error("out_buf is null");
        return -1;
    }
    let mut map = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = map.get_mut(&chart_id) else {
        set_error("unknown chart_id");
        return -1;
    };
    let rgba = c.render_rgba8();
    if rgba.len() > out_capacity {
        set_error(format!("buffer too small: need {} bytes", rgba.len()));
        return -1;
    }
    unsafe { std::ptr::copy_nonoverlapping(rgba.as_ptr(), out_buf, rgba.len()) };
    rgba.len() as c_int
}

// ============================================================================
// MULTI-PROVIDER AI SUBSCRIPTION HARNESS C-ABI EXPORTS
// ============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_discover_providers() -> *mut c_char {
    let list = AI_HARNESS.discover_providers();
    into_c(serde_json::json!({ "providers": list }).to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_list_tools() -> *mut c_char {
    let list = AI_HARNESS.list_tools();
    into_c(serde_json::json!({ "tools": list }).to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_set_api_key(
    provider_id: *const c_char,
    api_key: *const c_char,
    custom_endpoint: *const c_char,
) -> c_int {
    clear_error();
    let pid_s = match read_c(provider_id) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return -1;
        }
    };
    let Some(pid) = talyon_ai_harness::ProviderId::parse(&pid_s) else {
        set_error(format!("unknown provider: {pid_s}"));
        return -1;
    };
    let key = read_c(api_key).unwrap_or_default();
    let endpoint = if custom_endpoint.is_null() {
        None
    } else {
        read_c(custom_endpoint)
            .ok()
            .filter(|s| !s.trim().is_empty())
    };
    AI_HARNESS.set_api_key(pid, key, endpoint);
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_create_thread(req_json: *const c_char) -> *mut c_char {
    clear_error();
    let text = match read_c(req_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let req: talyon_ai_harness::CreateThreadInput = match serde_json::from_str(&text) {
        Ok(r) => r,
        Err(e) => {
            set_error(e.to_string());
            return std::ptr::null_mut();
        }
    };
    match AI_HARNESS.create_thread(req) {
        Ok(thr) => into_c(serde_json::to_string(&thr).unwrap_or_else(|_| "{}".into())),
        Err(e) => {
            set_error(e);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_fork_thread(
    source_thread_id: *const c_char,
    new_title: *const c_char,
) -> *mut c_char {
    clear_error();
    let src = match read_c(source_thread_id) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let title = if new_title.is_null() {
        None
    } else {
        read_c(new_title).ok()
    };
    match AI_HARNESS.fork_thread(&src, title.as_deref()) {
        Ok(thr) => into_c(serde_json::to_string(&thr).unwrap_or_else(|_| "{}".into())),
        Err(e) => {
            set_error(e);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_list_threads() -> *mut c_char {
    clear_error();
    match AI_HARNESS.list_threads() {
        Ok(list) => into_c(serde_json::json!({ "threads": list }).to_string()),
        Err(e) => {
            set_error(e);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_send_turn(
    thread_id: *const c_char,
    prompt: *const c_char,
    context_json: *const c_char,
) -> *mut c_char {
    clear_error();
    let tid = match read_c(thread_id) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let p = match read_c(prompt) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let ctx = if context_json.is_null() {
        "{}".into()
    } else {
        read_c(context_json).unwrap_or_else(|_| "{}".into())
    };
    match AI_HARNESS.send_turn(AI_RUNTIME.handle(), &tid, p, ctx) {
        Ok(turn_id) => into_c(serde_json::json!({ "turn_id": turn_id }).to_string()),
        Err(e) => {
            set_error(e);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_poll_events(thread_id: *const c_char, after_seq: i64) -> *mut c_char {
    clear_error();
    let tid = match read_c(thread_id) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let events = AI_HARNESS.poll_events(&tid, after_seq);
    into_c(serde_json::json!({ "events": events }).to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_run_tool(
    thread_id: *const c_char,
    tool_name: *const c_char,
    args_json: *const c_char,
) -> *mut c_char {
    clear_error();
    let tid = match read_c(thread_id) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let name = match read_c(tool_name) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let args: serde_json::Value = read_c(args_json)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    match AI_HARNESS.request_tool_execution(&tid, &name, args) {
        Ok(out) => into_c(out.to_string()),
        Err(e) => {
            set_error(e);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_respond_approval(
    thread_id: *const c_char,
    approval_id: *const c_char,
    approved: c_int,
) -> *mut c_char {
    clear_error();
    let tid = match read_c(thread_id) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let aid = match read_c(approval_id) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    match AI_HARNESS.respond_approval(&tid, &aid, approved != 0) {
        Ok(out) => into_c(out.to_string()),
        Err(e) => {
            set_error(e);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_ai_cancel_turn(thread_id: *const c_char) -> c_int {
    let Ok(tid) = read_c(thread_id) else { return 0 };
    if AI_HARNESS.cancel_turn(&tid) {
        1
    } else {
        0
    }
}

/// Returns the 3 cross-platform default ATM Strategy templates (identical to Web & Android).
#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_atm_defaults_json() -> *mut c_char {
    clear_error();
    let templates = talyon_orders::atm::default_atm_templates();
    into_c(serde_json::to_string(&templates).unwrap_or_else(|_| "[]".into()))
}

/// Evaluates a multi-symbol x multi-timeframe confluence scan matrix using `gd-scanner`.
#[unsafe(no_mangle)]
pub extern "C" fn gd_desktop_scan_matrix_json(inputs_json: *const c_char) -> *mut c_char {
    clear_error();
    let raw = match read_c(inputs_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let inputs: Vec<talyon_scanner::ScanInput> = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            set_error(format!("invalid scan inputs: {e}"));
            return std::ptr::null_mut();
        }
    };
    let cells = talyon_scanner::scan_matrix(&inputs);
    into_c(serde_json::to_string(&cells).unwrap_or_else(|_| "[]".into()))
}

// ---------------------------------------------------------------------------
// Custom Pine Script v4/v5/v6 Strategy & Chart Indicator C-ABI
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn gd_pine_check(source: *const c_char) -> *mut c_char {
    clear_error();
    let src = match read_c(source) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let val = match talyon_pine::check(&src) {
        Ok(()) => serde_json::json!({ "ok": true }),
        Err(e) => {
            serde_json::json!({ "ok": false, "line": e.line, "column": e.column, "message": e.message })
        }
    };
    into_c(val.to_string())
}

/// One trade's review marks (JSON in -> JSON out), as on Android and iPhone.
#[unsafe(no_mangle)]
pub extern "C" fn gd_trade_review(request_json: *const c_char) -> *mut c_char {
    clear_error();
    let raw = match read_c(request_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    into_c(talyon_core::market_review::evaluate_json(&raw))
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_pine_run(request_json: *const c_char) -> *mut c_char {
    clear_error();
    let raw = match read_c(request_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let out = match serde_json::from_str::<talyon_pine::RunRequest>(&raw) {
        Ok(req) => talyon_pine::run(&req, &talyon_pine::Limits::default()),
        Err(e) => talyon_pine::RunOutput {
            error: Some(talyon_pine::PineError::plain(format!(
                "invalid request: {e}"
            ))),
            ..Default::default()
        },
    };
    into_c(serde_json::to_string(&out).unwrap_or_else(|_| "{}".into()))
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_pine_backtest(request_json: *const c_char) -> *mut c_char {
    clear_error();
    let raw = match read_c(request_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let out = match serde_json::from_str::<talyon_pine::BacktestRequest>(&raw) {
        Ok(req) => talyon_pine::backtest(&req, &talyon_pine::Limits::default()),
        Err(e) => talyon_pine::BacktestOutput {
            chart: talyon_pine::RunOutput {
                error: Some(talyon_pine::PineError::plain(format!(
                    "invalid request: {e}"
                ))),
                ..Default::default()
            },
            report: None,
            excursions: None,
        },
    };
    into_c(serde_json::to_string(&out).unwrap_or_else(|_| "{}".into()))
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_pine_optimize(request_json: *const c_char) -> *mut c_char {
    clear_error();
    let raw = match read_c(request_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let out = match serde_json::from_str::<talyon_pine::OptimizeRequest>(&raw) {
        Ok(req) => talyon_pine::optimize(&req, &talyon_pine::Limits::default()),
        Err(e) => talyon_pine::OptimizeOutput {
            error: Some(talyon_pine::PineError::plain(format!(
                "invalid request: {e}"
            ))),
            ..Default::default()
        },
    };
    into_c(serde_json::to_string(&out).unwrap_or_else(|_| "{}".into()))
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_pine_generate(prompt: *const c_char) -> *mut c_char {
    clear_error();
    let text = match read_c(prompt) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return std::ptr::null_mut();
        }
    };
    let generated = talyon_pine::generate_pine(&text);
    into_c(serde_json::to_string(&generated).unwrap_or_else(|_| "{}".into()))
}

/// Recompute all enabled `SavedPineChartScript`s on a chart surface from its live bars.
fn recompute_chart_pine_overlays(chart: &mut ChartSurfaceEngine) {
    if chart.pine_scripts.is_empty() || chart.bars.is_empty() {
        chart.set_pine_overlays(Vec::new());
        return;
    }
    let pine_bars: Vec<talyon_pine::Bar> = chart
        .bars
        .iter()
        .map(|b| talyon_pine::Bar {
            time: b.time,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
            volume: b.volume,
        })
        .collect();
    let mut overlays = Vec::new();
    for sc in &chart.pine_scripts {
        if !sc.enabled {
            continue;
        }
        let req = talyon_pine::RunRequest {
            source: sc.source.clone(),
            inputs: sc.inputs.clone(),
            symbol: chart.symbol.clone(),
            tf: chart.timeframe.clone(),
            bars: pine_bars.clone(),
        };
        let out = talyon_pine::run(&req, &talyon_pine::Limits::default());
        if out.error.is_none() {
            if let Ok(val) = serde_json::to_value(&out) {
                if let Ok(ov) =
                    serde_json::from_value::<talyon_chart_gpu::scene::PineOverlayData>(val)
                {
                    overlays.push(ov);
                }
            }
        }
    }
    chart.set_pine_overlays(overlays);
}

/// Apply a custom Pine Script indicator or precomputed `RunOutput` JSON directly onto a GPU chart surface.
/// Accepts either `{ "id"?: "...", "title"?: "...", "source": "...", "inputs"?: { ... }, "enabled"?: true }`
/// (saved into the chart's multi-script list and evaluated on live bars) or a precomputed `RunOutput` / `BacktestOutput` JSON.
#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_apply_pine_json(chart_id: i64, pine_json: *const c_char) -> c_int {
    clear_error();
    let raw = match read_c(pine_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return 0;
        }
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        set_error("invalid pine json");
        return 0;
    };
    let mut charts = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(chart) = charts.get_mut(&chart_id) else {
        set_error("unknown chart id");
        return 0;
    };
    if let Some(source) = val.get("source").and_then(|v| v.as_str()) {
        let inputs: std::collections::BTreeMap<String, serde_json::Value> = val
            .get("inputs")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let pine_bars: Vec<talyon_pine::Bar> = chart
            .bars
            .iter()
            .map(|b| talyon_pine::Bar {
                time: b.time,
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                volume: b.volume,
            })
            .collect();
        let req = talyon_pine::RunRequest {
            source: source.to_owned(),
            inputs: inputs.clone(),
            symbol: chart.symbol.clone(),
            tf: chart.timeframe.clone(),
            bars: pine_bars,
        };
        let out = talyon_pine::run(&req, &talyon_pine::Limits::default());
        if let Some(err) = out.error {
            set_error(err.to_string());
            return 0;
        }
        let title = val
            .get("title")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if out.title.is_empty() {
                    "Pine Script".into()
                } else {
                    out.title.clone()
                }
            });
        let id = val
            .get("id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| title.to_ascii_lowercase().replace(' ', "-"));
        let enabled = val.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
        let script = talyon_chart_gpu::SavedPineChartScript {
            id,
            title,
            source: source.to_owned(),
            inputs,
            enabled,
            overlay: out.overlay,
        };
        if let Some(pos) = chart.pine_scripts.iter().position(|s| s.id == script.id) {
            chart.pine_scripts[pos] = script;
        } else {
            chart.pine_scripts.push(script);
        }
        recompute_chart_pine_overlays(chart);
        return 1;
    }
    let overlay_json = if let Some(inner) = val.get("chart") {
        inner.clone()
    } else {
        val
    };
    match serde_json::from_value::<talyon_chart_gpu::scene::PineOverlayData>(overlay_json) {
        Ok(ov) => {
            chart.add_pine_overlay(ov);
            1
        }
        Err(e) => {
            set_error(format!("invalid pine overlay: {e}"));
            0
        }
    }
}

/// Replace the chart's saved Pine scripts from a cross-platform `pine_scripts` JSON array
/// (matching `GET /v1/me/chart-workspace` verbatim) and evaluate all enabled scripts.
#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_set_pine_scripts_json(
    chart_id: i64,
    scripts_json: *const c_char,
) -> c_int {
    clear_error();
    let raw = match read_c(scripts_json) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return 0;
        }
    };
    let scripts: Vec<talyon_chart_gpu::SavedPineChartScript> = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            set_error(format!("invalid pine_scripts json: {e}"));
            return 0;
        }
    };
    let mut charts = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(chart) = charts.get_mut(&chart_id) else {
        set_error("unknown chart id");
        return 0;
    };
    chart.pine_scripts = scripts;
    recompute_chart_pine_overlays(chart);
    1
}

/// Return the chart's saved `pine_scripts` array as JSON for persisting to `/v1/me/chart-workspace`.
#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_get_pine_scripts_json(chart_id: i64) -> *mut c_char {
    clear_error();
    let charts = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(chart) = charts.get(&chart_id) else {
        set_error("unknown chart id");
        return std::ptr::null_mut();
    };
    into_c(serde_json::to_string(&chart.pine_scripts).unwrap_or_else(|_| "[]".into()))
}

/// Toggle a saved Pine script ON (`enabled != 0`) or OFF (`enabled == 0`) without deleting it.
#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_toggle_pine(
    chart_id: i64,
    script_id: *const c_char,
    enabled: c_int,
) -> c_int {
    clear_error();
    let sid = match read_c(script_id) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return 0;
        }
    };
    let mut charts = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(chart) = charts.get_mut(&chart_id) else {
        set_error("unknown chart id");
        return 0;
    };
    if let Some(sc) = chart.pine_scripts.iter_mut().find(|s| s.id == sid) {
        sc.enabled = enabled != 0;
        recompute_chart_pine_overlays(chart);
        1
    } else {
        set_error("pine script id not found");
        0
    }
}

/// Remove a saved Pine script by id.
#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_remove_pine(chart_id: i64, script_id: *const c_char) -> c_int {
    clear_error();
    let sid = match read_c(script_id) {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return 0;
        }
    };
    let mut charts = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(chart) = charts.get_mut(&chart_id) else {
        set_error("unknown chart id");
        return 0;
    };
    let before = chart.pine_scripts.len();
    chart.pine_scripts.retain(|s| s.id != sid);
    if chart.pine_scripts.len() != before {
        recompute_chart_pine_overlays(chart);
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gd_chart_clear_pine(chart_id: i64) -> c_int {
    let mut charts = CHARTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(chart) = charts.get_mut(&chart_id) {
        chart.pine_scripts.clear();
        chart.clear_pine_overlays();
        1
    } else {
        0
    }
}

#[cfg(all(test, feature = "view-only-brokers"))]
mod view_only_tests;
#[cfg(test)]
mod tests {
    use super::*;

    /// The Windows app asks through this C function, so it is held to the same list.
    #[test]
    fn the_shared_list_of_questions_is_understood_through_the_windows_door() {
        let all: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../talyon-core/src/ask_questions.json")).unwrap();
        let bars: Vec<_> = (0..70)
            .map(|i| {
                let c = 4_000.0 + f64::from(i);
                serde_json::json!({"time": 1_760_000_000 + i * 900, "open": c - 1.0, "high": c + 4.0, "low": c - 4.0, "close": c, "volume": 5.0})
            })
            .collect();
        for l in &all {
            let ask = serde_json::json!({"op": "answer_question", "prompt": l["ask"], "symbol": "XAUUSD", "timeframe": "M15",
                "bars": bars, "equity": 500.0, "risk_pct": 0.5,
                "now": 1_760_000_000 + 70 * 900 + l["hours_old"].as_i64().unwrap_or(0) * 3_600});
            let text = CString::new(ask.to_string()).unwrap();
            let out = gd_edge_ai(text.as_ptr());
            assert!(!out.is_null(), "{l}");
            let said = unsafe { CStr::from_ptr(out) }.to_str().unwrap().to_owned();
            gd_desktop_string_free(out);
            let r: serde_json::Value = serde_json::from_str(&said).unwrap();
            assert_eq!(r["result"]["intent"], l["intent"], "{l}");
            assert!(
                r["result"]["answer"]
                    .as_str()
                    .unwrap()
                    .contains(l["says"].as_str().unwrap()),
                "{l}: {said}"
            );
        }
    }

    /// The same candles give Windows the trainer's numbers too (fixtures/price_range_cases.json).
    #[test]
    fn the_likely_range_is_the_same_through_the_windows_door() {
        let file: serde_json::Value =
            serde_json::from_str(include_str!("../../../fixtures/price_range_cases.json")).unwrap();
        let mut same = 0;
        for c in file["cases"].as_array().unwrap() {
            let bars: Vec<_> = c["bars"].as_array().unwrap().iter().map(|b| serde_json::json!({"time": b[0], "open": b[1], "high": b[2], "low": b[3], "close": b[4], "volume": b[5]})).collect();
            for w in c["want"].as_array().unwrap() {
                let hours = w[0].as_i64().unwrap();
                let used = matches!(
                    (c["timeframe"].as_str().unwrap(), hours),
                    ("M15", 1 | 4) | ("H1", 24)
                );
                if !used || (hours < 24 && w[4] == true) {
                    continue;
                }
                let ask = serde_json::json!({"op": "price_range", "symbol": c["symbol"], "timeframe": c["timeframe"], "hours": hours, "bars": bars, "now": c["now"], "check": true});
                let text = CString::new(ask.to_string()).unwrap();
                let out = gd_edge_ai(text.as_ptr());
                let said = unsafe { CStr::from_ptr(out) }.to_str().unwrap().to_owned();
                gd_desktop_string_free(out);
                let r: serde_json::Value = serde_json::from_str(&said).unwrap();
                for (name, i) in [("half_50", 1), ("half_80", 2), ("half_95", 3)] {
                    let gap = r["result"][name].as_f64().unwrap() / w[i].as_f64().unwrap() - 1.0;
                    assert!(gap.abs() < 1e-6, "{} {hours}h {name}", c["symbol"]);
                }
                same += 1;
            }
        }
        assert!(same > 20, "{same}");
    }

    #[test]
    fn direct_instanced_quads_and_inprocess_demo_host_work_end_to_end() {
        let _only = ONE_HOST_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let info_ptr = gd_desktop_info_json();
        let info_str = unsafe { CStr::from_ptr(info_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(info_ptr);
        assert!(info_str.contains("Kedge"));
        assert!(info_str.contains("direct_native_gpu_instanced_240fps"));
        assert!(info_str.contains("gd-ai-harness"));
        assert!(info_str.contains("\"webview_used\":false"));

        // Direct 240fps GPU quad copy C-ABI roundtrip
        let sym = CString::new("XAUUSD").unwrap();
        let tf = CString::new("M15").unwrap();
        let cid = gd_chart_create(sym.as_ptr(), tf.as_ptr(), 1280.0, 720.0, 1.0);
        let bars = CString::new(r#"[{"time":1700000000,"open":3600,"high":3605,"low":3598,"close":3603,"volume":100},{"time":1700000900,"open":3603,"high":3609,"low":3601,"close":3607,"volume":140}]"#).unwrap();
        assert_eq!(gd_chart_set_bars_json(cid, bars.as_ptr()), 1);
        let mut quads = vec![
            GpuQuad {
                x0: 0.0,
                y0: 0.0,
                x1: 0.0,
                y1: 0.0,
                color_rgba: 0,
                kind: 0,
                thickness: 0.0,
                _pad: 0.0
            };
            4096
        ];
        let count = gd_chart_copy_quads(cid, quads.as_mut_ptr(), quads.len());
        assert!(count > 40, "expected grid+candles+text quads, got {count}");
        gd_chart_destroy(cid);
    }

    #[test]
    fn ai_harness_c_abi_discovers_providers_and_streams_turns() {
        let p_ptr = gd_ai_discover_providers();
        let p_str = unsafe { CStr::from_ptr(p_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(p_ptr);
        assert!(p_str.contains("claude_code"));
        assert!(p_str.contains("codex"));
        assert!(p_str.contains("grok"));
        assert!(p_str.contains("gemini"));

        let req = CString::new(
            r#"{"title":"FFI Smoke","provider":"kedge_local","mode":"approval_required"}"#,
        )
        .unwrap();
        let thr_ptr = gd_ai_create_thread(req.as_ptr());
        let thr_str = unsafe { CStr::from_ptr(thr_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(thr_ptr);
        let thr_val: serde_json::Value = serde_json::from_str(&thr_str).unwrap();
        let tid = CString::new(thr_val["id"].as_str().unwrap()).unwrap();

        let prompt = CString::new("Analyze XAUUSD").unwrap();
        let ctx = CString::new(r#"{"symbol":"XAUUSD"}"#).unwrap();
        let turn_ptr = gd_ai_send_turn(tid.as_ptr(), prompt.as_ptr(), ctx.as_ptr());
        assert!(!turn_ptr.is_null());
        gd_desktop_string_free(turn_ptr);

        std::thread::sleep(std::time::Duration::from_millis(80));
        let ev_ptr = gd_ai_poll_events(tid.as_ptr(), 0);
        let ev_str = unsafe { CStr::from_ptr(ev_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(ev_ptr);
        assert!(ev_str.contains("turn_completed"));

        // White-label brand C-ABI roundtrip (open-core neutral default + dynamic client overlay)
        let b_ptr = gd_desktop_brand_json();
        let b_str = unsafe { CStr::from_ptr(b_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(b_ptr);
        assert!(b_str.contains("\"id\":\"kedge\""));
    }

    #[test]
    fn pine_custom_strategy_and_custom_chart_c_abi_roundtrip() {
        let strat = "//@version=5\nstrategy(\"FFI EMA\", overlay=true)\nf = ta.ema(close, 3)\ns = ta.ema(close, 7)\nplot(f, \"Fast\", color=color.blue)\nif ta.crossover(f, s)\n    strategy.entry(\"L\", strategy.long)\n";
        let strat_c = CString::new(strat).unwrap();
        let chk_ptr = gd_pine_check(strat_c.as_ptr());
        let chk = unsafe { CStr::from_ptr(chk_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(chk_ptr);
        assert!(chk.contains("\"ok\":true"), "check failed: {chk}");

        let bars: Vec<serde_json::Value> = (0..30)
            .map(|i| {
                let p = 2000.0 + ((i as f64) * 0.45).sin() * 20.0 + (i as f64) * 0.5;
                serde_json::json!({"time": 1700000000 + i * 900, "open": p - 1.0, "high": p + 2.5, "low": p - 2.5, "close": p, "volume": 100.0})
            })
            .collect();

        // 1. Custom Pine Strategy backtest via FFI
        let bt_req = CString::new(
            serde_json::json!({
                "source": strat,
                "symbol": "XAUUSD",
                "tf": "M15",
                "bars": bars,
                "mode": "trading_view"
            })
            .to_string(),
        )
        .unwrap();
        let bt_ptr = gd_pine_backtest(bt_req.as_ptr());
        let bt_str = unsafe { CStr::from_ptr(bt_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(bt_ptr);
        assert!(
            bt_str.contains("\"is_strategy\":true"),
            "bt failed: {bt_str}"
        );

        // 2. Custom Pine Chart indicator (both overlay=true & overlay=false oscillator) applied onto GPU chart
        let sym = CString::new("XAUUSD").unwrap();
        let tf = CString::new("M15").unwrap();
        let cid = gd_chart_create(sym.as_ptr(), tf.as_ptr(), 1280.0, 720.0, 1.0);
        let bars_c = CString::new(serde_json::to_string(&bars).unwrap()).unwrap();
        assert_eq!(gd_chart_set_bars_json(cid, bars_c.as_ptr()), 1);
        let mut quads = vec![
            GpuQuad {
                x0: 0.0,
                y0: 0.0,
                x1: 0.0,
                y1: 0.0,
                color_rgba: 0,
                kind: 0,
                thickness: 0.0,
                _pad: 0.0
            };
            8192
        ];
        let before = gd_chart_copy_quads(cid, quads.as_mut_ptr(), quads.len());

        let osc = "//@version=5\nindicator(\"RSI Pane\", overlay=false)\nr = ta.rsi(close, 14)\nplot(r, \"RSI\", color=color.purple)\nhline(70, \"OB\")\nhline(30, \"OS\")\n";
        let apply_c = CString::new(
            serde_json::json!({ "id": "rsi-pane", "title": "RSI Pane", "source": osc }).to_string(),
        )
        .unwrap();
        assert_eq!(gd_chart_apply_pine_json(cid, apply_c.as_ptr()), 1);
        // Add a second custom chart overlay simultaneously
        let ema_ov = "//@version=5\nindicator(\"EMA 9\", overlay=true)\nplot(ta.ema(close, 9), \"EMA9\", color=color.blue)\n";
        let apply2_c = CString::new(
            serde_json::json!({ "id": "ema-9", "title": "EMA 9", "source": ema_ov }).to_string(),
        )
        .unwrap();
        assert_eq!(gd_chart_apply_pine_json(cid, apply2_c.as_ptr()), 1);
        let after_both = gd_chart_copy_quads(cid, quads.as_mut_ptr(), quads.len());
        assert!(
            after_both > before,
            "expected multi-Pine custom chart quads: before={before} after={after_both}"
        );

        // Toggle RSI pane OFF without deleting it
        let rsi_id = CString::new("rsi-pane").unwrap();
        assert_eq!(gd_chart_toggle_pine(cid, rsi_id.as_ptr(), 0), 1);
        let after_toggle_off = gd_chart_copy_quads(cid, quads.as_mut_ptr(), quads.len());
        assert!(
            after_toggle_off < after_both && after_toggle_off > before,
            "expected toggle off to hide RSI while keeping EMA"
        );

        // Export saved pine_scripts JSON for cross-platform workspace sync and restore cleanly
        let exported_ptr = gd_chart_get_pine_scripts_json(cid);
        let exported = unsafe { CStr::from_ptr(exported_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(exported_ptr);
        assert!(exported.contains("\"id\":\"rsi-pane\"") && exported.contains("\"enabled\":false"));
        assert!(exported.contains("\"id\":\"ema-9\"") && exported.contains("\"enabled\":true"));

        assert_eq!(gd_chart_clear_pine(cid), 1);
        let restored_c = CString::new(exported).unwrap();
        assert_eq!(gd_chart_set_pine_scripts_json(cid, restored_c.as_ptr()), 1);
        assert_eq!(gd_chart_toggle_pine(cid, rsi_id.as_ptr(), 1), 1);
        assert_eq!(
            gd_chart_copy_quads(cid, quads.as_mut_ptr(), quads.len()),
            after_both
        );
        assert_eq!(gd_chart_remove_pine(cid, rsi_id.as_ptr()), 1);
        assert_eq!(gd_chart_clear_pine(cid), 1);
        gd_chart_destroy(cid);
    }

    #[test]
    fn training_catalogue_risk_gate_and_position_sizer_c_abi_roundtrip() {
        let cat_ptr = gd_training_catalogue_json();
        let cat = unsafe { CStr::from_ptr(cat_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(cat_ptr);
        assert!(cat.contains("01-risk-foundation") && cat.contains("08-pine-script"));

        let sz_req = CString::new(r#"{"balance":10000,"risk_pct":1.0,"entry_price":2650.0,"stop_price":2642.0,"contract_size":100.0}"#).unwrap();
        let sz_ptr = gd_training_position_size_json(sz_req.as_ptr());
        let sz = unsafe { CStr::from_ptr(sz_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(sz_ptr);
        assert!(
            sz.contains("\"lots\":0.12") && sz.contains("\"prop_safe\":true"),
            "sz={sz}"
        );

        let hold_req = CString::new(r#"{"is_18_or_older":true,"can_afford_loss":true,"using_borrowed_money":true,"in_financial_distress":false,"trading_under_emotional_distress":false,"understands_no_guarantees":true,"commits_to_risk_cap":true}"#).unwrap();
        let hold_ptr = gd_training_evaluate_risk_gate_json(hold_req.as_ptr());
        let hold = unsafe { CStr::from_ptr(hold_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        gd_desktop_string_free(hold_ptr);
        assert!(hold.contains("\"status\":\"hold\""), "hold={hold}");
    }
}

/// Export canonical 9-track risk-first training syllabus for native desktop shells.
#[no_mangle]
pub extern "C" fn gd_training_catalogue_json() -> *mut c_char {
    clear_error();
    let payload = serde_json::json!({
        "tracks": [
            {"id": "01-risk-foundation", "number": "01", "title": "Risk & Vulnerability Foundation", "free": true, "pass_pct": 90},
            {"id": "02-trade-management", "number": "02", "title": "Trade Management & ATM Execution", "free": false, "pass_pct": 80},
            {"id": "03-charting", "number": "03", "title": "Multi-Timeframe Charting & Structure", "free": false, "pass_pct": 80},
            {"id": "04-broker-mechanics", "number": "04", "title": "MT5, FIX 4.4 & cTrader Mechanics", "free": false, "pass_pct": 80},
            {"id": "05-gold-sessions", "number": "05", "title": "Gold Fundamentals & Liquidity Sessions", "free": false, "pass_pct": 80},
            {"id": "06-orderflow", "number": "06", "title": "Order Flow Mastery (Footprint, TPO & SuperDOM)", "free": false, "pass_pct": 80},
            {"id": "07-propguard", "number": "07", "title": "Prop Firm Survival & PropGuard", "free": false, "pass_pct": 85},
            {"id": "08-pine-script", "number": "08", "title": "Pine Script v4/v5/v6 Strategy Lab", "free": false, "pass_pct": 80},
            {"id": "09-psychology-mae", "number": "09", "title": "Psychology & Execution Quality (MAE/MFE)", "free": false, "pass_pct": 80}
        ]
    });
    into_c(payload.to_string())
}

#[derive(Deserialize)]
struct DesktopSizeReq {
    balance: f64,
    risk_pct: f64,
    entry_price: f64,
    stop_price: f64,
    #[serde(default = "default_contract_size")]
    contract_size: f64,
}
fn default_contract_size() -> f64 {
    100.0
}

/// Deterministic position size & PropGuard check callable directly from WinUI 3 / SwiftUI / GTK4.
#[no_mangle]
pub extern "C" fn gd_training_position_size_json(request_json: *const c_char) -> *mut c_char {
    clear_error();
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<String, String> {
        let raw = read_c(request_json)?;
        let req: DesktopSizeReq =
            serde_json::from_str(&raw).map_err(|e| format!("size req: {e}"))?;
        let dist = (req.entry_price - req.stop_price).abs();
        let bal = req.balance.max(0.0);
        let r_pct = req.risk_pct.clamp(0.0, 100.0);
        let risk_money = bal * (r_pct / 100.0);
        let money_per_unit = if req.contract_size >= 100_000.0 && req.entry_price > 20.0 {
            req.contract_size / req.entry_price.max(1.0)
        } else {
            req.contract_size.max(0.0001)
        };
        let loss_per_lot = dist * money_per_unit;
        let lots = if loss_per_lot > 0.0 {
            let floored = ((risk_money / loss_per_lot) * 100.0).floor() / 100.0;
            if floored >= 0.01 {
                (floored * 100.0).round() / 100.0
            } else {
                0.0
            }
        } else {
            0.0
        };
        let eff_money = ((lots * loss_per_lot) * 100.0).round() / 100.0;
        let eff_pct = if bal > 0.0 {
            ((eff_money / bal) * 10000.0).round() / 100.0
        } else {
            0.0
        };
        Ok(serde_json::json!({
            "lots": lots,
            "stop_distance": (dist * 10000.0).round() / 10000.0,
            "effective_risk_money": eff_money,
            "effective_risk_pct": eff_pct,
            "prop_safe": eff_pct <= 1.0 && lots > 0.0,
        })
        .to_string())
    }));
    match res {
        Ok(Ok(s)) => into_c(s),
        Ok(Err(e)) => {
            set_error(e);
            std::ptr::null_mut()
        }
        Err(_) => {
            set_error("panic in gd_training_position_size_json");
            std::ptr::null_mut()
        }
    }
}

#[derive(Deserialize)]
struct DesktopRiskGateReq {
    is_18_or_older: bool,
    can_afford_loss: bool,
    using_borrowed_money: bool,
    in_financial_distress: bool,
    trading_under_emotional_distress: bool,
    understands_no_guarantees: bool,
    commits_to_risk_cap: bool,
}

/// Evaluate Step 0 Safeguarding Gate locally in native desktop apps.
#[no_mangle]
pub extern "C" fn gd_training_evaluate_risk_gate_json(answers_json: *const c_char) -> *mut c_char {
    clear_error();
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<String, String> {
        let raw = read_c(answers_json)?;
        let a: DesktopRiskGateReq =
            serde_json::from_str(&raw).map_err(|e| format!("risk gate req: {e}"))?;
        let mut reasons = Vec::new();
        if !a.is_18_or_older {
            reasons.push("Must be aged 18 or older.");
        }
        if !a.can_afford_loss {
            reasons.push("Never risk money needed for essential living expenses.");
        }
        if a.using_borrowed_money {
            reasons.push("Never trade with borrowed funds, credit, or loans.");
        }
        if a.in_financial_distress {
            reasons.push("Pause trading while under urgent debt or bill distress.");
        }
        if a.trading_under_emotional_distress {
            reasons.push("Pause trading during severe emotional distress or loss chasing.");
        }
        if !a.understands_no_guarantees {
            reasons.push("Acknowledge educational-only risk disclosure.");
        }
        if !a.commits_to_risk_cap {
            reasons.push("Commit to <= 1% risk per trade and mandatory Stop Losses.");
        }
        let status = if reasons.is_empty() {
            "cleared"
        } else {
            "hold"
        };
        Ok(serde_json::json!({ "status": status, "reasons": reasons }).to_string())
    }));
    match res {
        Ok(Ok(s)) => into_c(s),
        Ok(Err(e)) => {
            set_error(e);
            std::ptr::null_mut()
        }
        Err(_) => {
            set_error("panic in gd_training_evaluate_risk_gate_json");
            std::ptr::null_mut()
        }
    }
}

/// Check a desktop release feed (`latest.json`) for a newer version.
/// Pass NULL or empty `feed_url` to use the active brand's `update_feed_url`.
#[no_mangle]
pub extern "C" fn gd_desktop_check_update_json(
    feed_url: *const c_char,
    current_version: *const c_char,
    current_version_code: u64,
) -> *mut c_char {
    clear_error();
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<String, String> {
        let brand = active_brand_profile();
        let url = if feed_url.is_null() {
            brand.update_feed_url.clone()
        } else {
            let s = read_c(feed_url)?;
            if s.trim().is_empty() {
                brand.update_feed_url.clone()
            } else {
                s
            }
        };
        if url.trim().is_empty() {
            return Err("no update_feed_url configured".into());
        }
        let ver = if current_version.is_null() {
            brand.app_version.clone()
        } else {
            let s = read_c(current_version)?;
            if s.trim().is_empty() {
                brand.app_version.clone()
            } else {
                s
            }
        };
        let code = if current_version_code == 0 {
            brand.app_version_code
        } else {
            current_version_code
        };
        let out = updater::check_for_update(&url, &ver, code)?;
        serde_json::to_string(&out).map_err(|e| format!("serialize update check: {e}"))
    }));
    match res {
        Ok(Ok(s)) => into_c(s),
        Ok(Err(e)) => {
            set_error(e);
            std::ptr::null_mut()
        }
        Err(_) => {
            set_error("panic in gd_desktop_check_update_json");
            std::ptr::null_mut()
        }
    }
}

/// Download & strictly SHA-256 verify a desktop update artifact described by `manifest_json`.
#[no_mangle]
pub extern "C" fn gd_desktop_download_update_json(
    manifest_json: *const c_char,
    dest_dir: *const c_char,
) -> *mut c_char {
    clear_error();
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<String, String> {
        let raw = read_c(manifest_json)?;
        let manifest: updater::DesktopReleaseManifest =
            serde_json::from_str(&raw).map_err(|e| format!("manifest json: {e}"))?;
        let dir = if dest_dir.is_null() {
            std::env::temp_dir().join("desktop-updates")
        } else {
            let s = read_c(dest_dir)?;
            if s.trim().is_empty() {
                std::env::temp_dir().join("desktop-updates")
            } else {
                std::path::PathBuf::from(s)
            }
        };
        let out = updater::download_and_verify(&manifest, &dir)?;
        serde_json::to_string(&out).map_err(|e| format!("serialize downloaded update: {e}"))
    }));
    match res {
        Ok(Ok(s)) => into_c(s),
        Ok(Err(e)) => {
            set_error(e);
            std::ptr::null_mut()
        }
        Err(_) => {
            set_error("panic in gd_desktop_download_update_json");
            std::ptr::null_mut()
        }
    }
}

/// Launch the verified native installer / updater for the current OS (returns 1 on success, 0 on error).
#[no_mangle]
pub extern "C" fn gd_desktop_apply_update(
    file_path: *const c_char,
    installer_type: *const c_char,
) -> c_int {
    clear_error();
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
        let path = read_c(file_path)?;
        let kind = if installer_type.is_null() {
            String::new()
        } else {
            read_c(installer_type)?
        };
        updater::apply_downloaded_update(std::path::Path::new(&path), &kind)
    }));
    match res {
        Ok(Ok(())) => 1,
        Ok(Err(e)) => {
            set_error(e);
            0
        }
        Err(_) => {
            set_error("panic in gd_desktop_apply_update");
            0
        }
    }
}

/// Safe Rust entrypoint to the on-device Edge AI runtime for Linux desktop.
pub fn evaluate_edge_ai_json(req: &str) -> String {
    talyon_core::edge_ai::evaluate_edge_ai(req)
}

/// Unified pure-Rust on-device Edge AI entrypoint for Desktop apps (Nexus-MoE Router,
/// Nexus v9.2/v10, 5 Non-Decision AI guards, TradeLM INT8 BPE). Runs 100% locally.
#[no_mangle]
pub extern "C" fn gd_edge_ai(input_json: *const c_char) -> *mut c_char {
    clear_error();
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<String, String> {
        let req = read_c(input_json)?;
        Ok(talyon_core::edge_ai::evaluate_edge_ai(&req))
    }));
    match res {
        Ok(Ok(s)) => into_c(s),
        Ok(Err(e)) => {
            set_error(e);
            std::ptr::null_mut()
        }
        Err(_) => {
            set_error("panic in gd_edge_ai");
            std::ptr::null_mut()
        }
    }
}
