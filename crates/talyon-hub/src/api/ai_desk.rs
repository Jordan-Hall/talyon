//! HTTP handlers for the AI Trading, Scalping, Strategy & Discipline Desk (`/v1/ai/*`).
//!
//! Exposes:
//! - `GET  /v1/ai/models`        — installed per-market 7-TF + global models & verified rules
//! - `POST /v1/ai/decide`        — live multi-timeframe AI trade/scalp decision + Discipline Gate
//! - `POST /v1/ai/ask`           — plain-English "Ask Talyon AI" with live market & model context
//! - `GET  /v1/ai/record`        — every call the AI made here and how it turned out
//! - `POST /v1/ai/paper-execute` — 1-click discipline-gated AI paper trade into a Hub Paper Account

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime};

use axum::Json;
use axum::extract::State as AxState;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use talyon_core::market_models::{
    self, DisciplineConfig, PerMarketModel, TickSnapshot, ask_trading_ai, decide_trade,
    detect_symbol_in_question, list_model_catalogue, load_verified_rules, normalize_symbol,
};
use talyon_core::nexus_router::{
    NexusRouterWeights, RouterContext, SpecialistPool, verified_zero_shot_peer,
};
use talyon_core::nexus_v9::NexusV9EdgeModel;
use talyon_core::non_decision_ai::{
    CompactMlpModel, ExecCostInput, MacroRegimeInput, TailRiskInput, TiltGuardInput,
    evaluate_exec_cost, evaluate_macro_regime, evaluate_tail_risk, evaluate_tilt_guard,
    score_news_pulse,
};
use talyon_core::trade_lm::TradeLm;

use super::me::fetch_bars_for_ai;
use super::{ApiError, ApiResult, Caller, State};
use crate::ai_record;
use crate::paper::{self, PlaceOrderInput};

/// Resolve the active AI models directory:
/// 1. `TALYON_MODELS_DIR` env override
/// 2. `{data_dir}/models` when populated (`manifest.json` present)
/// 3. `{web.dir}/models` (the `/hub/web/models` shipped inside `gd-hub:latest`, so v9.2 -> v10 hot-swaps automatically!)
/// 4. Fallback `{data_dir}/models` (or `./web/public/models` in local dev)
fn models_dir(hub: &crate::hub::Hub) -> PathBuf {
    if let Ok(env_dir) = std::env::var("TALYON_MODELS_DIR") {
        let p = PathBuf::from(env_dir.trim());
        if !p.as_os_str().is_empty() && p.exists() {
            return p;
        }
    }
    let data_models = hub.cfg.data_dir.join("models");
    if data_models.join("manifest.json").is_file() {
        return data_models;
    }
    if let Some(web_dir) = &hub.cfg.web.dir {
        let web_models = web_dir.join("models");
        if web_models.join("manifest.json").is_file() {
            return web_models;
        }
    }
    let dev_models = PathBuf::from("web/public/models");
    if dev_models.join("manifest.json").is_file() {
        return dev_models;
    }
    data_models
}

/// Build a live TickSnapshot for `symbol` from the hub's live quote map.
fn live_tick_snapshot(hub: &crate::hub::Hub, symbol: &str, now_ms: i64) -> Option<TickSnapshot> {
    let quotes = hub.public_market_quotes(now_ms);
    let sym = normalize_symbol(symbol);
    let q = quotes.get(&sym).or_else(|| {
        if sym == "SPX500" {
            quotes.get("SP500")
        } else {
            None
        }
    })?;
    if q.bid > 0.0 && q.ask > 0.0 {
        Some(TickSnapshot {
            bid: q.bid,
            ask: q.ask,
            median_spread: (q.ask - q.bid).max(1e-9),
            tick_rate_z: None,
            tick_imb_1m: None,
            tick_imb_5m: None,
            tick_eff_5m: None,
        })
    } else {
        None
    }
}

/// The AI's decision, held back around big news like the engine's own review. The AI's own
/// call goes on its track record, whatever limits the person asking has set for themselves.
fn decide_now(
    hub: &crate::hub::Hub,
    symbol: &str,
    mode: &str,
    bars: &[talyon_core::model::Bar],
    cfg: &DisciplineConfig,
    now_ms: i64,
    scheduled: bool,
) -> market_models::AiTradeDecision {
    let tick = live_tick_snapshot(hub, symbol, now_ms);
    let decision = decide_trade(&models_dir(hub), symbol, mode, bars, tick, cfg);
    let news = hub.news.snapshot_at(now_ms);
    let held = |d| market_models::hold_for_news(d, news.calendar.as_ref(), now_ms as f64 / 1000.0);
    let own = held(market_models::without_personal_limits(decision.clone()));
    if let Some(call) =
        ai_record::Call::from_decision(&own, &hub.public_market_quotes(now_ms), scheduled, now_ms)
    {
        let c = hub.db.lock().unwrap();
        if let Err(e) = ai_record::note(&c, &call) {
            tracing::warn!("AI call not recorded: {e}");
        }
    }
    held(decision)
}

/// `GET /v1/ai/models`: list all installed AI models, cross-year verified rules, and deterministic code lessons.
pub async fn list_models(AxState(hub): AxState<State>, _caller: Caller) -> ApiResult<Json<Value>> {
    let dir = models_dir(&hub);
    let models = list_model_catalogue(&dir);
    let rules = load_verified_rules(&dir);
    let teachings: Vec<_> = rules
        .iter()
        .map(market_models::compile_deterministic_strategy)
        .collect();
    Ok(Json(json!({
        "models": models,
        "rules": &*rules,
        "teachings": teachings,
        "supported_symbols": [
            "XAUUSD", "NAS100", "SPX500", "GER40", "UK100",
            "EURUSD", "GBPUSD", "USDJPY", "USDCAD", "AUDUSD", "EURJPY", "GBPJPY",
            "BTCUSD", "ETHUSD"
        ]
    })))
}

#[derive(Deserialize)]
pub struct DecideReq {
    pub symbol: String,
    #[serde(default = "default_mode")]
    pub mode: String, // "auto" | "scalp" | "swing"
    #[serde(default)]
    pub discipline: Option<DisciplineConfig>,
}

fn default_mode() -> String {
    "auto".into()
}

fn pick_tf_for_mode(mode: &str) -> &'static str {
    match mode.trim().to_ascii_lowercase().as_str() {
        "scalp" | "m5" => "M5",
        "swing" | "h1" => "H1",
        _ => "M15",
    }
}

/// `POST /v1/ai/decide`: evaluate live 7-TF structure + per-market model + discovered rules + Discipline Gate.
pub async fn decide(
    AxState(hub): AxState<State>,
    _caller: Caller,
    Json(req): Json<DecideReq>,
) -> ApiResult<Json<Value>> {
    let sym = normalize_symbol(&req.symbol);
    if sym.is_empty() || sym.len() > 16 {
        return Err(ApiError::bad(
            "Provide a valid market symbol (e.g. XAUUSD, NAS100, GER40, USDJPY).",
        ));
    }
    let tf = pick_tf_for_mode(&req.mode);
    let now_ms = hub.now_ms();
    let bars = fetch_bars_for_ai(&hub, &sym, tf, 300).await;
    let cfg = req.discipline.unwrap_or_default();
    let decision = decide_now(&hub, &sym, &req.mode, &bars, &cfg, now_ms, false);
    Ok(Json(json!({
        "decision": decision,
        "bars_used": bars.len(),
        "tf": tf,
        "server_ms": now_ms
    })))
}

#[derive(Deserialize)]
pub struct AskReq {
    pub question: String,
    #[serde(default)]
    pub symbol: Option<String>,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub discipline: Option<DisciplineConfig>,
}

/// `POST /v1/ai/ask`: plain-English Q&A grounded in live 7-TF decisions, verified models, and discipline rules.
pub async fn ask(
    AxState(hub): AxState<State>,
    _caller: Caller,
    Json(req): Json<AskReq>,
) -> ApiResult<Json<Value>> {
    let q = req.question.trim();
    if q.is_empty() || q.len() > 1000 {
        return Err(ApiError::bad(
            "Question must be between 1 and 1000 characters.",
        ));
    }
    let now_ms = hub.now_ms();
    let cfg = req.discipline.unwrap_or_default();
    let dir = models_dir(&hub);

    // Detect symbol from question or explicit context
    let sym = detect_symbol_in_question(q).or_else(|| {
        req.symbol
            .as_deref()
            .map(normalize_symbol)
            .filter(|s| !s.is_empty())
    });

    let live_decision = if let Some(ref s) = sym {
        let mode = if q.to_ascii_lowercase().contains("scalp") {
            "scalp"
        } else if q.to_ascii_lowercase().contains("swing") {
            "swing"
        } else {
            req.mode.as_str()
        };
        let tf = pick_tf_for_mode(mode);
        let bars = fetch_bars_for_ai(&hub, s, tf, 300).await;
        Some(decide_now(&hub, s, mode, &bars, &cfg, now_ms, false))
    } else {
        None
    };

    let answer = ask_trading_ai(&dir, q, live_decision, &cfg);
    Ok(Json(json!({ "answer": answer, "server_ms": now_ms })))
}

#[derive(Deserialize)]
pub struct PaperExecuteReq {
    pub account_id: i64,
    pub symbol: String,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub lots: Option<f64>,
    #[serde(default)]
    pub discipline: Option<DisciplineConfig>,
}

/// `POST /v1/ai/paper-execute`: run live AI decision + Discipline Gate, and if approved, open a
/// paper position with mandatory SL/TP in the caller's Hub Paper Account for forward-testing.
pub async fn paper_execute(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<PaperExecuteReq>,
) -> ApiResult<Json<Value>> {
    let sym = normalize_symbol(&req.symbol);
    let tf = pick_tf_for_mode(&req.mode);
    let now_ms = hub.now_ms();
    let bars = fetch_bars_for_ai(&hub, &sym, tf, 300).await;
    let cfg = req.discipline.unwrap_or_default();
    let decision = decide_now(&hub, &sym, &req.mode, &bars, &cfg, now_ms, false);

    if decision.action != "BUY" && decision.action != "SELL" {
        return Ok(Json(json!({
            "executed": false,
            "reason": decision.explanation,
            "decision": decision
        })));
    }

    let side = if decision.action == "BUY" {
        "buy".to_string()
    } else {
        "sell".to_string()
    };
    let lots = req.lots.unwrap_or(0.0).clamp(0.0, 5.0);
    let risk_pct = if lots > 0.0 {
        0.0
    } else {
        cfg.risk_per_trade_pct.clamp(0.1, 3.0)
    };
    let live = hub.public_market_quotes(now_ms);
    let paper_sym = if sym == "SPX500" && !live.contains_key("SPX500") && live.contains_key("SP500")
    {
        "SP500".to_string()
    } else {
        sym.clone()
    };

    let input = PlaceOrderInput {
        symbol: paper_sym,
        side,
        volume: lots,
        risk_pct,
        sl: decision.stop_loss,
        tp: decision.take_profit,
        price: None,
        mark_price: None,
        comment: format!(
            "AI {} ({:.0}% conf, {})",
            decision.action,
            decision.confidence * 100.0,
            decision.model_used
        ),
        client_mutation_id: None,
    };

    let c = hub.db.lock().unwrap();
    let res = paper::open_position(
        &c,
        &caller.user.tenant_id,
        caller.user.id,
        req.account_id,
        &input,
        &live,
        now_ms,
    )
    .map_err(ApiError::bad)?;
    let accounts = paper::list_accounts(&c, &caller.user.tenant_id, caller.user.id, &live, now_ms)?;
    Ok(Json(json!({
        "executed": true,
        "decision": decision,
        "order": res,
        "accounts": accounts
    })))
}

/// The markets the AI looks at on a sweep.
const SWEPT: [&str; 10] = [
    "XAUUSD", "NAS100", "SPX500", "GER40", "UK100", "EURUSD", "GBPUSD", "USDJPY", "USDCAD",
    "EURJPY",
];

/// The AI's view of every swept market; its calls go on the track record.
pub(crate) async fn sweep(
    hub: &crate::hub::Hub,
    scheduled: bool,
) -> Vec<market_models::AiTradeDecision> {
    let cfg = DisciplineConfig::default();
    let mut decisions = Vec::with_capacity(SWEPT.len());
    for sym in SWEPT {
        let bars = fetch_bars_for_ai(hub, sym, "M15", 200).await;
        // Each market at its own moment: the fetches before it take time, and a call is
        // filled at the price now.
        let now_ms = hub.now_ms();
        decisions.push(decide_now(hub, sym, "auto", &bars, &cfg, now_ms, scheduled));
    }
    decisions
}

/// `GET /v1/ai/record`: every call the AI made here and how each turned out, losses included.
pub async fn record(AxState(hub): AxState<State>, _caller: Caller) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    let record = {
        let c = hub.db.lock().unwrap();
        ai_record::record(&c)?
    };
    let mut body = serde_json::to_value(record).map_err(|_| ApiError::bad("record"))?;
    body["swept_markets"] = json!(SWEPT);
    body["sweep_minutes"] = json!(ai_record::SWEEP_MS / 60_000);
    body["server_ms"] = json!(now_ms);
    Ok(Json(body))
}

/// Also allow `GET /v1/ai/scan`: quick multi-market sweep across the top symbols.
pub async fn scan_markets(AxState(hub): AxState<State>, _caller: Caller) -> ApiResult<Json<Value>> {
    let dir = models_dir(&hub);
    let now_ms = hub.now_ms();
    let decisions = sweep(&hub, false).await;
    Ok(Json(json!({
        "decisions": decisions,
        "rules_count": market_models::load_verified_rules(&dir).len(),
        "server_ms": now_ms
    })))
}

// ---------- Unified Read-Only Router (`POST /v1/ai/route`) ----------

const AI_RISK_DISCLAIMER: &str =
    "AI analysis is educational and probabilistic, not financial advice. Always verify stops, sizing, and broker margin before trading.";

#[derive(Default)]
struct HubEdgeBundle {
    dir: PathBuf,
    manifest_mtime: Option<SystemTime>,
    version: String,
    router: NexusRouterWeights,
    v9_intraday: Option<NexusV9EdgeModel>,
    v9_daily: Option<NexusV9EdgeModel>,
    trade_lm: Option<TradeLm>,
    aux: HashMap<String, CompactMlpModel>,
    markets: HashMap<String, PerMarketModel>,
}

fn hub_edge_cache() -> &'static Mutex<Option<HubEdgeBundle>> {
    static CACHE: OnceLock<Mutex<Option<HubEdgeBundle>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn read_model_file(base: &Path, manifest_url: &str, fallback_rel: &str) -> Option<String> {
    let trimmed = manifest_url.trim().trim_start_matches('/');
    let rel = trimmed.strip_prefix("models/").unwrap_or(trimmed);
    let candidate = if !rel.is_empty() {
        base.join(rel)
    } else {
        base.join(fallback_rel)
    };
    std::fs::read_to_string(&candidate)
        .ok()
        .or_else(|| std::fs::read_to_string(base.join(fallback_rel)).ok())
}

fn load_hub_edge_bundle(dir: &Path) -> HubEdgeBundle {
    let manifest_path = dir.join("manifest.json");
    let manifest_mtime = std::fs::metadata(&manifest_path)
        .ok()
        .and_then(|m| m.modified().ok());
    let manifest_val: Value = std::fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);

    let version = manifest_val
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("talyon-ai-v9.2")
        .to_string();

    let router_url = manifest_val
        .get("router")
        .and_then(Value::as_str)
        .unwrap_or("/models/nexus_router.json");
    let router = read_model_file(dir, router_url, "nexus_router.json")
        .and_then(|s| serde_json::from_str::<NexusRouterWeights>(&s).ok())
        .unwrap_or_default();

    let intraday_url = manifest_val
        .pointer("/nexus_edge/intraday/url")
        .or_else(|| manifest_val.pointer("/nexus_v92/intraday"))
        .and_then(Value::as_str)
        .unwrap_or("/models/nexus_v92_intraday.json");
    let daily_url = manifest_val
        .pointer("/nexus_edge/daily/url")
        .or_else(|| manifest_val.pointer("/nexus_v92/daily"))
        .and_then(Value::as_str)
        .unwrap_or("/models/nexus_v92_daily.json");

    let v9_intraday = read_model_file(dir, intraday_url, "nexus_v92_intraday.json")
        .and_then(|s| NexusV9EdgeModel::from_json_str(&s).ok());
    let v9_daily = read_model_file(dir, daily_url, "nexus_v92_daily.json")
        .and_then(|s| NexusV9EdgeModel::from_json_str(&s).ok());

    let lm_url = manifest_val
        .get("trade_lm")
        .and_then(Value::as_str)
        .unwrap_or("/models/trade_lm.json");
    let trade_lm = read_model_file(dir, lm_url, "trade_lm.json")
        .and_then(|s| TradeLm::from_json_str(&s).ok());

    let mut aux = HashMap::new();
    for kind in [
        "macro_regime",
        "tilt_guard",
        "tail_risk",
        "exec_cost",
        "news_pulse",
    ] {
        let fallback = format!("{kind}.json");
        let url = manifest_val
            .get("non_decision_ai")
            .and_then(|o| o.get(kind))
            .and_then(Value::as_str)
            .unwrap_or("");
        if let Some(m) = read_model_file(dir, url, &fallback)
            .and_then(|s| serde_json::from_str::<CompactMlpModel>(&s).ok())
        {
            aux.insert(kind.to_string(), m);
        }
    }

    let mut markets = HashMap::new();
    for sub in ["markets", "futures"] {
        if let Ok(entries) = std::fs::read_dir(dir.join(sub)) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json")
                    && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                    && let Ok(raw) = std::fs::read_to_string(&path)
                    && let Ok(m) = serde_json::from_str::<PerMarketModel>(&raw)
                {
                    markets.insert(normalize_symbol(stem), m);
                }
            }
        }
    }

    HubEdgeBundle {
        dir: dir.to_path_buf(),
        manifest_mtime,
        version,
        router,
        v9_intraday,
        v9_daily,
        trade_lm,
        aux,
        markets,
    }
}

fn with_hub_edge<F, R>(dir: &Path, f: F) -> R
where
    F: FnOnce(&HubEdgeBundle) -> R,
{
    let mtime = std::fs::metadata(dir.join("manifest.json"))
        .ok()
        .and_then(|m| m.modified().ok());
    let mut guard = hub_edge_cache().lock().unwrap_or_else(|e| e.into_inner());
    let needs_reload = match guard.as_ref() {
        None => true,
        Some(b) => b.dir != dir || b.manifest_mtime != mtime,
    };
    if needs_reload {
        *guard = Some(load_hub_edge_bundle(dir));
    }
    f(guard.as_ref().expect("bundle just loaded"))
}

#[derive(Deserialize)]
pub struct RouteReq {
    #[serde(default)]
    pub symbol: Option<String>,
    #[serde(default)]
    pub timeframe: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub headline: Option<String>,
    #[serde(default)]
    pub account_equity: Option<f64>,
    #[serde(default)]
    pub free_margin: Option<f64>,
    #[serde(default)]
    pub used_margin: Option<f64>,
    #[serde(default)]
    pub risk_pct: Option<f64>,
    #[serde(default)]
    pub discipline: Option<DisciplineConfig>,
    #[serde(default)]
    pub tilt_input: Option<TiltGuardInput>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MarginGuardStatus {
    pub status: &'static str,
    pub headroom_pct: Option<f64>,
    pub max_safe_risk_pct: f64,
    pub note: String,
}

fn normalize_tf_and_track(tf_opt: Option<&str>, prompt: &str) -> (&'static str, &'static str) {
    let raw = tf_opt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_uppercase)
        .unwrap_or_else(|| {
            let p = prompt.to_ascii_lowercase();
            if p.contains("daily") || p.contains(" d1") || p.starts_with("d1 ") || p.contains("w1") {
                "D1".into()
            } else if p.contains("h4") || p.contains("4h") {
                "H4".into()
            } else if p.contains("h1") || p.contains("1h") || p.contains("swing") {
                "H1".into()
            } else if p.contains("scalp") || p.contains("m5") || p.contains("5m") {
                "M5".into()
            } else {
                "M15".into()
            }
        });
    match raw.as_str() {
        "D1" | "DAILY" => ("D1", "daily"),
        "W1" | "WEEKLY" => ("W1", "daily"),
        "H4" | "4H" => ("H4", "intraday"),
        "H1" | "1H" => ("H1", "intraday"),
        "M5" | "5M" => ("M5", "intraday"),
        "M1" | "1M" => ("M1", "intraday"),
        _ => ("M15", "intraday"),
    }
}

/// Symmetric pre-trade Margin Guard (TradeBench Track 6: prevents retail margin calls).
fn compute_margin_guard(
    equity: Option<f64>,
    free_margin: Option<f64>,
    used_margin: Option<f64>,
    requested_risk_pct: f64,
    tilt_size_mult: f64,
    macro_heat_mult: f64,
    tail_heat_scale: f64,
) -> MarginGuardStatus {
    let eq = equity.filter(|v| v.is_finite() && *v > 0.0);
    let fm = free_margin.filter(|v| v.is_finite() && *v >= 0.0);
    let um = used_margin.filter(|v| v.is_finite() && *v >= 0.0);

    let headroom_pct = match (eq, fm, um) {
        (Some(e), Some(f), _) => Some((f / e * 100.0).clamp(0.0, 100.0)),
        (Some(e), None, Some(u)) => Some(((e - u).max(0.0) / e * 100.0).clamp(0.0, 100.0)),
        _ => None,
    };

    // Scale base safe risk conservatively for small retail accounts ($500 margin shield)
    let base_cap = match eq {
        Some(e) if e < 1_000.0 => 0.5,
        Some(e) if e < 5_000.0 => 0.75,
        _ => 1.0,
    };
    let mult = (tilt_size_mult * macro_heat_mult * tail_heat_scale).clamp(0.15, 1.25);
    let max_safe_risk_pct = ((base_cap * mult) * 100.0).round() / 100.0;

    if let Some(hr) = headroom_pct {
        if hr < 35.0 {
            return MarginGuardStatus {
                status: "BLOCKED",
                headroom_pct: Some((hr * 10.0).round() / 10.0),
                max_safe_risk_pct: 0.0,
                note: format!(
                    "Free margin headroom is {hr:.1}% (< 35%). Pre-trade Margin Shield blocks new risk to prevent margin calls."
                ),
            };
        }
        if hr < 60.0 || requested_risk_pct > max_safe_risk_pct * 1.25 {
            return MarginGuardStatus {
                status: "CAUTION",
                headroom_pct: Some((hr * 10.0).round() / 10.0),
                max_safe_risk_pct,
                note: format!(
                    "Margin headroom {hr:.1}%. Cap risk at {max_safe_risk_pct:.2}% per trade under current regime."
                ),
            };
        }
        return MarginGuardStatus {
            status: "PASS",
            headroom_pct: Some((hr * 10.0).round() / 10.0),
            max_safe_risk_pct,
            note: format!(
                "Margin headroom {hr:.1}% healthy. Safe per-trade risk cap: {max_safe_risk_pct:.2}%."
            ),
        };
    }

    if requested_risk_pct > max_safe_risk_pct * 1.5 {
        MarginGuardStatus {
            status: "CAUTION",
            headroom_pct: None,
            max_safe_risk_pct,
            note: format!(
                "Requested {requested_risk_pct:.2}% exceeds regime-adjusted safe cap ({max_safe_risk_pct:.2}%)."
            ),
        }
    } else {
        MarginGuardStatus {
            status: "PASS",
            headroom_pct: None,
            max_safe_risk_pct,
            note: format!("Pre-trade Margin Shield active. Safe risk cap: {max_safe_risk_pct:.2}%."),
        }
    }
}

/// `POST /v1/ai/route`: Read-only unified AI router endpoint (decoupled from `allow_server_trading`).
/// Combines `NexusRouter`, `Nexus v9.2` (`intraday`/`daily`), all 5 Non-Decision AI guards,
/// symmetric Pre-Trade Margin Guard, news-calendar hold, and `TradeLM` explanation.
pub async fn route(
    AxState(hub): AxState<State>,
    _caller: Caller,
    Json(req): Json<RouteReq>,
) -> ApiResult<Json<Value>> {
    let started = Instant::now();
    let prompt = req.prompt.as_deref().unwrap_or("").trim();
    if prompt.len() > 1000 {
        return Err(ApiError::bad("Prompt must be at most 1000 characters."));
    }

    let sym = req
        .symbol
        .as_deref()
        .map(normalize_symbol)
        .filter(|s| !s.is_empty())
        .or_else(|| detect_symbol_in_question(prompt))
        .unwrap_or_else(|| "XAUUSD".to_string());
    if sym.len() > 16 {
        return Err(ApiError::bad("Invalid symbol."));
    }

    let (tf, track) = normalize_tf_and_track(req.timeframe.as_deref(), prompt);
    let now_ms = hub.now_ms();
    let dir = models_dir(&hub);
    let cfg = req.discipline.clone().unwrap_or_default();
    let bars = fetch_bars_for_ai(&hub, &sym, tf, 300).await;
    let tick = live_tick_snapshot(&hub, &sym, now_ms);
    let spread_price = tick.map(|t| (t.ask - t.bid).max(0.0));

    // Classic hub multi-TF decision (for SL/TP structure levels, news hold, and AI track record).
    let mode_for_classic = match tf {
        "M1" | "M5" => "scalp",
        "H1" | "H4" | "D1" | "W1" => "swing",
        _ => "auto",
    };
    let classic = decide_now(&hub, &sym, mode_for_classic, &bars, &cfg, now_ms, false);
    let news_held = classic.explanation.to_ascii_lowercase().contains("news")
        && classic.action == "WAIT"
        && classic.raw_signal != "WAIT";
    let news_note = if news_held {
        Some(classic.explanation.clone())
    } else {
        None
    };

    let router_ctx = RouterContext {
        spread_price,
        equity: req.account_equity.unwrap_or(10_000.0),
        lot_step: 0.01,
        ..RouterContext::default()
    };

    let hour_utc = (((now_ms / 1000).rem_euclid(86_400)) as f64) / 3600.0;
    let headline = req
        .headline
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let p = prompt.to_ascii_lowercase();
            let looks_like_news = prompt.len() >= 24
                && (p.contains("fed")
                    || p.contains("cpi")
                    || p.contains("eps")
                    || p.contains("fomc")
                    || p.contains("guidance")
                    || p.contains("tariff")
                    || p.contains("yield")
                    || p.contains("inflation")
                    || p.contains("rate"));
            looks_like_news.then_some(prompt)
        });

    let tilt_input = req.tilt_input.clone().unwrap_or(TiltGuardInput {
        loss_streak: cfg.current_consecutive_losses.max(0) as u32,
        mins_since_last_loss: if cfg.current_consecutive_losses > 0 { 15.0 } else { 180.0 },
        lot_escalation_ratio: 1.0,
        sl_widened_count: 0,
        trades_last_2h: 1,
        daily_dd_pct: cfg.current_daily_loss_pct.max(0.0),
        off_session: hour_utc >= 21.5 && hour_utc <= 22.5,
        recent_wr_10: 0.5,
    });

    let payload = with_hub_edge(&dir, |bundle| {
        let native_model = bundle.markets.get(&sym);
        let peer_model = verified_zero_shot_peer(&sym).and_then(|p| bundle.markets.get(p));
        let pool = SpecialistPool {
            native_model,
            peer_model,
            macro_model: None,
            peer1_bars: None,
            peer2_bars: None,
            drift_report: None,
        };
        let routed = bundle.router.route(&sym, &bars, &router_ctx, &pool);

        let v9_model = if track == "daily" {
            bundle.v9_daily.as_ref().or(bundle.v9_intraday.as_ref())
        } else {
            bundle.v9_intraday.as_ref().or(bundle.v9_daily.as_ref())
        };
        let v9_dec = v9_model.and_then(|m| {
            m.decide_bars(&sym, &bars, None, spread_price)
                .ok()
        });

        let spread_to_atr = v9_dec
            .as_ref()
            .map(|d| d.spr_atr)
            .unwrap_or(classic.spread_r.clamp(0.0, 2.0));
        let macro_out = evaluate_macro_regime(
            bundle.aux.get("macro_regime"),
            &MacroRegimeInput {
                vix_level: 17.0,
                vix_z60: 0.0,
                vix_chg5: 0.0,
                yield_curve_10y2y: 0.25,
                dgs10_chg20: 0.0,
                dgs2_chg20: 0.0,
                fed_minus_10y: 0.1,
                unemp_chg60: 0.0,
            },
        );
        let tilt_out = evaluate_tilt_guard(bundle.aux.get("tilt_guard"), &tilt_input);
        let tail_out = evaluate_tail_risk(
            bundle.aux.get("tail_risk"),
            &TailRiskInput {
                rv5: 0.14,
                rv20: 0.15,
                rv60: 0.15,
                corr_spy_qqq: 0.85,
                corr_spy_gld: 0.05,
                vix_level: 17.0,
                vix_chg5: 0.0,
                yield_curve_10y2y: 0.25,
                dd20_pct: cfg.current_daily_loss_pct.max(0.0),
            },
        );
        let exec_out = evaluate_exec_cost(
            bundle.aux.get("exec_cost"),
            &ExecCostInput {
                hour_utc,
                spread_to_atr,
                bar_range_z: 0.0,
                vol_z: 0.0,
                tick_rate_z: 0.0,
                spread_z: 0.0,
                h1_range_z: 0.0,
            },
        );
        let news_out = headline.map(|h| score_news_pulse(bundle.aux.get("news_pulse"), h));

        let requested_risk = req.risk_pct.unwrap_or(cfg.risk_per_trade_pct).clamp(0.05, 5.0);
        let margin_guard = compute_margin_guard(
            req.account_equity,
            req.free_margin,
            req.used_margin,
            requested_risk,
            tilt_out.size_cap_mult,
            macro_out.heat_multiplier,
            tail_out.portfolio_heat_scale,
        );

        // Fuse NexusRouter abstain/regime with Nexus v9.2 standalone edge:
        let (mut action, probs, confidence, primary_expert) =
            if routed.primary_expert == "abstain_cash" && routed.abstain_weight >= 0.55 {
                (
                    "WAIT".to_string(),
                    routed.probs,
                    routed.confidence,
                    "abstain_cash".to_string(),
                )
            } else if let Some(ref v9) = v9_dec {
                (
                    v9.action.clone(),
                    v9.probs,
                    v9.confidence,
                    v9.model_name.clone(),
                )
            } else {
                (
                    routed.action.clone(),
                    routed.probs,
                    routed.confidence,
                    routed.primary_expert.clone(),
                )
            };

        if news_held || margin_guard.status == "BLOCKED" || tilt_out.level.eq_ignore_ascii_case("block") {
            action = "WAIT".to_string();
        }

        let lm_context = format!(
            "symbol {} tf {} track {} action {} conf {:.0}% expert {} regime {} margin {} tilt {} exec {}",
            sym.to_ascii_lowercase(),
            tf.to_ascii_lowercase(),
            track,
            action.to_ascii_lowercase(),
            confidence * 100.0,
            primary_expert.to_ascii_lowercase(),
            macro_out.regime.to_ascii_lowercase(),
            margin_guard.status.to_ascii_lowercase(),
            tilt_out.level.to_ascii_lowercase(),
            exec_out.style.to_ascii_lowercase(),
        );
        let lm_prompt = if prompt.is_empty() {
            format!("summarize {} {} setup and risk", sym, tf)
        } else {
            prompt.to_string()
        };
        let lm_reply = bundle
            .trade_lm
            .as_ref()
            .map(|lm| lm.ask_with_context(&lm_context, &lm_prompt, 48))
            .filter(|s| !s.trim().is_empty());

        let qa = if !prompt.is_empty() {
            Some(ask_trading_ai(&dir, prompt, Some(classic.clone()), &cfg))
        } else {
            None
        };

        let mut bullets = Vec::new();
        bullets.push(format!(
            "Router verdict: {action} on {sym} ({tf} · {track}) at {:.0}% confidence via {primary_expert}.",
            confidence * 100.0
        ));
        bullets.push(format!(
            "Margin Shield: {} — {}",
            margin_guard.status, margin_guard.note
        ));
        bullets.push(format!(
            "Guards: Macro {} (×{:.2}) · Tilt {} · Exec {} · Tail {:.0}%",
            macro_out.regime,
            macro_out.heat_multiplier,
            tilt_out.level,
            exec_out.style,
            tail_out.tail_stress_prob * 100.0
        ));
        if let Some(ref np) = news_out {
            bullets.push(format!(
                "NewsPulse: {} (vol shock {:.0}%, half-life {:.1}h)",
                np.sentiment,
                np.vol_shock_prob * 100.0,
                np.half_life_hours
            ));
        }
        if let Some(ref n) = news_note {
            bullets.push(format!("News hold active: {n}"));
        }

        let explanation = lm_reply
            .clone()
            .or_else(|| qa.as_ref().map(|a| a.answer.clone()))
            .unwrap_or_else(|| routed.rationale.clone());
        let answer = qa
            .as_ref()
            .map(|a| a.answer.clone())
            .unwrap_or_else(|| explanation.clone());

        let levels = if classic.entry > 0.0 && classic.stop_loss > 0.0 && classic.take_profit > 0.0 {
            Some(json!({
                "entry": classic.entry,
                "stop_loss": classic.stop_loss,
                "take_profit": classic.take_profit,
                "rr": classic.rr,
            }))
        } else {
            None
        };

        json!({
            "source": "hub-route",
            "latency_ms": started.elapsed().as_millis() as u64,
            "model_version": bundle.version,
            "symbol": sym,
            "timeframe": tf,
            "track": track,
            "bars_used": bars.len(),
            "action": action,
            "confidence": confidence,
            "probs": probs,
            "primary_expert": primary_expert,
            "regime_label": routed.regime_label,
            "recommended_exit_mode": routed.recommended_exit_mode,
            "risk_multiplier": routed.risk_multiplier,
            "abstain_weight": routed.abstain_weight,
            "news_held": news_held,
            "news_note": news_note,
            "margin_guard": margin_guard,
            "non_decision": {
                "macro_regime": macro_out,
                "tilt_guard": tilt_out,
                "tail_risk": tail_out,
                "exec_cost": exec_out,
                "news_pulse": news_out,
            },
            "specialists": routed.specialists,
            "explanation": explanation,
            "answer": answer,
            "bullets": bullets,
            "levels": levels,
            "disclaimer": AI_RISK_DISCLAIMER,
            "server_ms": now_ms,
        })
    });

    Ok(Json(payload))
}

#[cfg(test)]
mod route_tests {
    use super::*;

    #[test]
    fn normalizes_timeframes_to_intraday_or_daily_track() {
        assert_eq!(normalize_tf_and_track(Some("M15"), ""), ("M15", "intraday"));
        assert_eq!(normalize_tf_and_track(Some("H4"), ""), ("H4", "intraday"));
        assert_eq!(normalize_tf_and_track(Some("D1"), ""), ("D1", "daily"));
        assert_eq!(normalize_tf_and_track(None, "Check BTCUSD daily setup"), ("D1", "daily"));
        assert_eq!(normalize_tf_and_track(None, "Should I scalp gold?"), ("M5", "intraday"));
    }

    #[test]
    fn symmetric_margin_guard_blocks_low_headroom_and_caps_small_retail_equity() {
        let blocked = compute_margin_guard(Some(500.0), Some(120.0), Some(380.0), 0.5, 1.0, 1.0, 1.0);
        assert_eq!(blocked.status, "BLOCKED");
        assert_eq!(blocked.max_safe_risk_pct, 0.0);

        let retail = compute_margin_guard(Some(500.0), Some(450.0), Some(50.0), 0.5, 1.0, 1.0, 1.0);
        assert_eq!(retail.status, "PASS");
        assert!(retail.max_safe_risk_pct <= 0.5);
    }
}
