//! JNI host with atomic Android lifecycle admission and off-main-thread shutdown.
#![cfg(target_os = "android")]
use crate::multi_host::{MultiHost, SOLO, StartRequest};
use crate::transport::Transport;
use jni::JNIEnv;
use jni::objects::{JClass, JDoubleArray, JString};
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean, jdoubleArray, jint, jlong, jstring};
use std::sync::{Arc, Mutex, OnceLock};

/// Every engine this process hosts: one per account when several run at
/// once, or the single [`SOLO`] engine. All the lifecycle logic is in
/// `multi_host`, which is tested off the phone; this file only crosses JNI.
fn hosts() -> &'static MultiHost {
    static HOSTS: OnceLock<MultiHost> = OnceLock::new();
    HOSTS.get_or_init(MultiHost::new)
}

/// Pure bounded computation, independent of the running engine and lifecycle lock.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_chartStudy(
    mut env: JNIEnv,
    _class: JClass,
    input: JDoubleArray,
    kind: jint,
    period: jint,
) -> jdoubleArray {
    let result = (|| -> Result<jdoubleArray, String> {
        let n = env.get_array_length(&input).map_err(|e| e.to_string())?;
        if n < 0 || n as usize > crate::chart_studies::MAX_POINTS {
            return Err("too many chart points".into());
        }
        let mut values = vec![0.0; n as usize];
        env.get_double_array_region(&input, 0, &mut values)
            .map_err(|e| e.to_string())?;
        let output =
            crate::chart_studies::compute(&values, kind, period as usize).map_err(str::to_owned)?;
        let array = env
            .new_double_array(output.len() as jint)
            .map_err(|e| e.to_string())?;
        env.set_double_array_region(&array, 0, &output)
            .map_err(|e| e.to_string())?;
        Ok(array.into_raw())
    })();
    match result {
        Ok(array) => array,
        Err(message) => {
            let _ = env.throw_new("java/lang/IllegalArgumentException", message);
            std::ptr::null_mut()
        }
    }
}
/// Market structure over a candle window: JSON in, JSON out, the same
/// `evaluate_json` the browser WASM build runs. Pure; call from a worker.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_marketStructure(
    mut env: JNIEnv,
    _class: JClass,
    input: JString,
) -> jstring {
    let text: String = match env.get_string(&input) {
        Ok(s) => s.into(),
        Err(e) => {
            let _ = env.throw_new(
                "java/lang/IllegalArgumentException",
                format!("structure input: {e}"),
            );
            return std::ptr::null_mut();
        }
    };
    let output = crate::market_structure::evaluate_json(&text);
    env.new_string(output)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
/// One trade's review marks (market_review): the structure plus the few
/// marks that explain the trade. JSON in, JSON out. Pure; call from a worker.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_reviewStructure(
    mut env: JNIEnv,
    _class: JClass,
    input: JString,
) -> jstring {
    let text: String = match env.get_string(&input) {
        Ok(s) => s.into(),
        Err(e) => {
            let _ = env.throw_new(
                "java/lang/IllegalArgumentException",
                format!("review input: {e}"),
            );
            return std::ptr::null_mut();
        }
    };
    let output = crate::market_review::evaluate_json(&text);
    env.new_string(output)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
/// Order-flow studies over bar frames (JSON in, JSON out), the same
/// `evaluate_json` the browser runs. Pure; call from a worker.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_orderflowEvaluate(
    mut env: JNIEnv,
    _class: JClass,
    input: JString,
) -> jstring {
    let r = orderflow_str(&mut env, &input).map(|t| talyon_orderflow::json_api::evaluate_json(&t));
    orderflow_out(&mut env, r)
}

/// On-device Edge AI (System-1 Nexus v6 SIMD decision + active exit + portfolio heat + TradeLM v5 INT8 BPE chat).
/// JSON in -> JSON out, identical to the Browser WASM `evaluate_edge_ai` and iOS `gd_edge_ai` contract.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_edgeAi(
    mut env: JNIEnv,
    _class: JClass,
    input: JString,
) -> jstring {
    let r = orderflow_str(&mut env, &input).map(|t| crate::edge_ai::evaluate_edge_ai(&t));
    orderflow_out(&mut env, r)
}

/// Pure Pine Script v4/v5/v6 chart evaluation on-device (JSON RunRequest -> JSON RunOutput).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_pineRun(
    mut env: JNIEnv,
    _class: JClass,
    input: JString,
) -> jstring {
    let r = orderflow_str(&mut env, &input).map(|t| {
        let out = match serde_json::from_str::<talyon_pine::RunRequest>(&t) {
            Ok(req) => talyon_pine::run(&req, &talyon_pine::Limits::default()),
            Err(e) => talyon_pine::RunOutput {
                error: Some(talyon_pine::PineError::plain(format!(
                    "invalid request: {e}"
                ))),
                ..Default::default()
            },
        };
        serde_json::to_string(&out).unwrap_or_else(|_| "{}".into())
    });
    orderflow_out(&mut env, r)
}

/// Pure Pine Script dual-mode (TV 1:1 + Real-Tick) strategy backtester on-device.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_pineBacktest(
    mut env: JNIEnv,
    _class: JClass,
    input: JString,
) -> jstring {
    let r = orderflow_str(&mut env, &input).map(|t| {
        let out = match serde_json::from_str::<talyon_pine::BacktestRequest>(&t) {
            Ok(req) => talyon_pine::backtest(&req, &talyon_pine::Limits::default()),
            Err(e) => talyon_pine::BacktestOutput {
                chart: talyon_pine::RunOutput {
                    error: Some(talyon_pine::PineError::plain(format!(
                        "invalid backtest request: {e}"
                    ))),
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        serde_json::to_string(&out).unwrap_or_else(|_| "{}".into())
    });
    orderflow_out(&mut env, r)
}

/// Pure Pine Script Grid / Genetic optimizer on-device.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_pineOptimize(
    mut env: JNIEnv,
    _class: JClass,
    input: JString,
) -> jstring {
    let r = orderflow_str(&mut env, &input).map(|t| {
        let out = match serde_json::from_str::<talyon_pine::OptimizeRequest>(&t) {
            Ok(req) => talyon_pine::optimize(&req, &talyon_pine::Limits::default()),
            Err(e) => talyon_pine::OptimizeOutput {
                error: Some(talyon_pine::PineError::plain(format!(
                    "invalid optimize request: {e}"
                ))),
                ..Default::default()
            },
        };
        serde_json::to_string(&out).unwrap_or_else(|_| "{}".into())
    });
    orderflow_out(&mut env, r)
}

/// Built-in 34+ study catalog JSON for Android chart picker.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_studyCatalog(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out =
        serde_json::to_string(&talyon_pine::ta::study_catalog()).unwrap_or_else(|_| "[]".into());
    orderflow_out(&mut env, Ok(out))
}

/// Compute any built-in chart study from the shared Rust TA engine (JSON in -> JSON out).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_studyCompute(
    mut env: JNIEnv,
    _class: JClass,
    input: JString,
) -> jstring {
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
    let r = orderflow_str(&mut env, &input).and_then(|t| {
        let req: Req = serde_json::from_str(&t).map_err(|e| format!("study request: {e}"))?;
        let res = talyon_pine::ta::compute_study(&req.bars, &req.id, req.period, req.param2)?;
        serde_json::to_string(&res).map_err(|e| e.to_string())
    });
    orderflow_out(&mut env, r)
}

/// On-device order-flow engines, by handle. A handle is an index into this
/// table, never a pointer, so a stale or forged handle cannot touch memory.
static ORDERFLOW: Mutex<Vec<Option<talyon_orderflow::json_api::Session>>> = Mutex::new(Vec::new());
const MAX_ORDERFLOW_SESSIONS: usize = 16;

fn orderflow_str(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s)
        .map(Into::into)
        .map_err(|e| format!("orderflow input: {e}"))
}

fn orderflow_out(env: &mut JNIEnv, r: Result<String, String>) -> jstring {
    match r {
        Ok(s) => env
            .new_string(s)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        Err(m) => {
            let _ = env.throw_new("java/lang/IllegalArgumentException", m);
            std::ptr::null_mut()
        }
    }
}

fn with_orderflow<T>(
    handle: jlong,
    f: impl FnOnce(&mut talyon_orderflow::json_api::Session) -> T,
) -> Result<T, String> {
    let mut table = ORDERFLOW
        .lock()
        .map_err(|_| "order-flow sessions poisoned".to_string())?;
    let s = orderflow_slot(handle)
        .and_then(|i| table.get_mut(i))
        .and_then(Option::as_mut)
        .ok_or("no such order-flow session")?;
    Ok(f(s))
}

/// Handles start at 1, so 0 (and anything negative) is never a session.
fn orderflow_slot(handle: jlong) -> Option<usize> {
    usize::try_from(handle).ok()?.checked_sub(1)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_orderflowSessionNew(
    mut env: JNIEnv,
    _class: JClass,
    config: JString,
) -> jlong {
    let r = orderflow_str(&mut env, &config)
        .and_then(|c| talyon_orderflow::json_api::Session::new(&c))
        .and_then(|s| {
            let mut table = ORDERFLOW
                .lock()
                .map_err(|_| "order-flow sessions poisoned".to_string())?;
            if let Some(i) = table.iter().position(Option::is_none) {
                table[i] = Some(s);
                return Ok(i as jlong + 1);
            }
            if table.len() >= MAX_ORDERFLOW_SESSIONS {
                return Err("too many order-flow sessions".into());
            }
            table.push(Some(s));
            Ok(table.len() as jlong)
        });
    match r {
        Ok(h) => h,
        Err(m) => {
            let _ = env.throw_new("java/lang/IllegalArgumentException", m);
            -1
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_orderflowSessionMeta(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jstring {
    let r = with_orderflow(handle, |s| s.meta());
    orderflow_out(&mut env, r)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_orderflowSessionPush(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    msg: JString,
) -> jstring {
    let r = orderflow_str(&mut env, &msg).and_then(|m| with_orderflow(handle, |s| s.push_json(&m)));
    orderflow_out(&mut env, r)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_orderflowSessionAdvance(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    now_ms: jlong,
) -> jstring {
    let r = with_orderflow(handle, |s| s.advance(now_ms));
    orderflow_out(&mut env, r)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_orderflowSessionFree(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if let (Ok(mut table), Some(i)) = (ORDERFLOW.lock(), orderflow_slot(handle))
        && let Some(slot) = table.get_mut(i)
    {
        *slot = None;
    }
}

/// Every host started in this process sends only while the process gate is
/// open, whether or not it was started through `multi_host`.
pub(crate) fn guard_transport(inner: Arc<dyn Transport>) -> Arc<dyn Transport> {
    let gate = hosts().global_gate();
    crate::multi_host::gated(inner, Arc::new(move || gate.allows_mutation()))
}
fn init_logging() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("gd-core"),
        )
    });
}
fn text_of(env: &mut JNIEnv, value: &JString, what: &str) -> Option<String> {
    match env.get_string(value) {
        Ok(s) => Some(s.into()),
        Err(e) => {
            let _ = env.throw_new("java/lang/IllegalArgumentException", format!("{what}: {e}"));
            None
        }
    }
}
fn start_request(env: &mut JNIEnv, config: &JString) -> Option<StartRequest> {
    let text = text_of(env, config, "config")?;
    match StartRequest::from_json(&text) {
        Ok(request) => Some(request),
        Err(e) => {
            let _ = env.throw_new("java/lang/IllegalArgumentException", e);
            None
        }
    }
}
fn port_or_throw(env: &mut JNIEnv, result: Result<u16, String>) -> jint {
    match result {
        Ok(port) => port as jint,
        Err(error) => {
            let _ = env.throw_new("java/lang/IllegalStateException", error);
            -1
        }
    }
}
fn json_out(env: &mut JNIEnv, value: serde_json::Value) -> jstring {
    env.new_string(value.to_string())
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

// ---- one account at a time: the single engine ----

/// Starts the one engine, replacing whatever else runs (another account, or
/// this one with older connection settings). Returns its port.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_start(
    mut env: JNIEnv,
    _class: JClass,
    config: JString,
) -> jint {
    init_logging();
    let Some(request) = start_request(&mut env, &config) else {
        return -1;
    };
    let result = hosts().start_only(SOLO, request);
    port_or_throw(&mut env, result)
}
/// Stops every engine from trading. Atomic: no mutex, database or network
/// operation on Android's UI thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_pauseEntries(
    _env: JNIEnv,
    _class: JClass,
) {
    hosts().pause_all();
}
/// Disarms and stops every engine.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_stop(
    _env: JNIEnv,
    _class: JClass,
) {
    hosts().stop_all();
    log::info!("gd-core stopped");
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_status(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let mut value = hosts().status(SOLO);
    if let Some(map) = value.as_object_mut() {
        map.remove("key");
    }
    json_out(&mut env, value)
}

// ---- several accounts at once: one engine per account key ----

/// Starts `key`'s engine beside the others and returns its port. The same
/// config again answers with the running engine; a changed one replaces
/// that engine only.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_startAccount(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
    config: JString,
) -> jint {
    init_logging();
    let Some(key) = text_of(&mut env, &key, "account key") else {
        return -1;
    };
    if key.is_empty() {
        let _ = env.throw_new("java/lang/IllegalArgumentException", "account key is empty");
        return -1;
    }
    let Some(request) = start_request(&mut env, &config) else {
        return -1;
    };
    let result = hosts().start(&key, request);
    port_or_throw(&mut env, result)
}
/// Stops `key`'s engine from trading. No database or network operation.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_pauseAccount(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
) {
    if let Some(key) = text_of(&mut env, &key, "account key") {
        hosts().pause(&key);
    }
}
/// Disarms and stops `key`'s engine; the others keep running. May block.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_stopAccount(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
) {
    if let Some(key) = text_of(&mut env, &key, "account key") {
        if hosts().stop(&key) {
            log::info!("gd-core: one account's engine stopped");
        }
    }
}
/// `{"engines":[{key, running, port, engine_id, armed, suspended}], "suspended"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_statusAll(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    json_out(&mut env, hosts().status_all())
}
/// The owner's disarm of `key`'s engine; it stays connected and the others
/// are untouched. True when that engine was running.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_disarmAccount(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
) -> jboolean {
    match text_of(&mut env, &key, "account key") {
        Some(key) => {
            if hosts().disarm(&key) {
                JNI_TRUE
            } else {
                JNI_FALSE
            }
        }
        None => JNI_FALSE,
    }
}
/// The owner's disarm of every engine; they stay connected. Returns how many.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_golddesk_mobile_engine_EngineNative_disarmAll(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    hosts().disarm_all() as jint
}
