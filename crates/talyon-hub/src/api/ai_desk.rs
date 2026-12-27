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

fn tf_secs(tf: &str) -> i64 {
    match tf {
        "M1" => 60,
        "M5" => 300,
        "M30" => 1_800,
        "H1" => 3_600,
        "H4" => 14_400,
        "D1" => 86_400,
        "W1" => 7 * 86_400,
        "MN1" => 31 * 86_400,
        _ => 900,
    }
}

/// The finished candles. Feeds end with the one still being drawn, and the models only
/// ever learned from finished ones.
fn closed_bars<'a>(
    bars: &'a [talyon_core::model::Bar],
    tf: &str,
    now_ms: i64,
) -> &'a [talyon_core::model::Bar] {
    match bars.last() {
        Some(b) if b.time + tf_secs(tf) > now_ms / 1000 => &bars[..bars.len() - 1],
        _ => bars,
    }
}

/// Why no trade can be called on these prices now, if it cannot.
fn no_price_now(
    bars: &[talyon_core::model::Bar],
    tf: &str,
    live: bool,
    now_ms: i64,
) -> Option<String> {
    let last = bars.last()?;
    let secs = tf_secs(tf);
    let age = now_ms / 1000 - last.time;
    if age > secs + (2 * secs).clamp(1_800, 21_600) {
        return Some("The newest candle is old, so the market is closed or its prices have stopped.".into());
    }
    (!live).then(|| "There is no live price for this market right now.".into())
}

/// The AI's decision, held back around big news like the engine's own review. The AI's own
/// call goes on its track record, whatever limits the person asking has set for themselves.
#[allow(clippy::too_many_arguments)]
fn decide_now(
    hub: &crate::hub::Hub,
    symbol: &str,
    mode: &str,
    tf: &str,
    bars: &[talyon_core::model::Bar],
    cfg: &DisciplineConfig,
    now_ms: i64,
    scheduled: bool,
) -> market_models::AiTradeDecision {
    let tick = live_tick_snapshot(hub, symbol, now_ms);
    let mut decision =
        decide_trade(&models_dir(hub), symbol, mode, closed_bars(bars, tf, now_ms), tick, cfg);
    if decision.raw_signal != "WAIT"
        && let Some(why) = no_price_now(bars, tf, tick.is_some(), now_ms)
    {
        decision.explanation = format!("WAIT on {}: {why}", decision.symbol);
        decision.action = "WAIT".into();
        decision.raw_signal = "WAIT".into();
        decision.discipline.allow_execution = false;
        decision.discipline.blocks.push(why);
    }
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
    let decision = decide_now(&hub, &sym, &req.mode, tf, &bars, &cfg, now_ms, false);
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
        Some(decide_now(&hub, s, mode, tf, &bars, &cfg, now_ms, false))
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
    let decision = decide_now(&hub, &sym, &req.mode, tf, &bars, &cfg, now_ms, false);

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
        decisions.push(decide_now(hub, sym, "auto", "M15", &bars, &cfg, now_ms, scheduled));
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

/// ln(1 + 1): how training wrote a spread or tick rate at its usual level.
const ORDINARY_RATIO: f64 = std::f64::consts::LN_2;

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
        "MN1" | "MONTHLY" => ("MN1", "daily"),
        "H4" | "4H" => ("H4", "intraday"),
        "H1" | "1H" => ("H1", "intraday"),
        "M30" | "30M" => ("M30", "intraday"),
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

    if tilt_size_mult <= 0.0 {
        return MarginGuardStatus {
            status: "BLOCKED",
            headroom_pct: headroom_pct.map(|hr| (hr * 10.0).round() / 10.0),
            max_safe_risk_pct: 0.0,
            note: "Recent losses look like revenge trading. Take a break before any new trade.".into(),
        };
    }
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
                    "Margin headroom {hr:.1}%. Cap risk at {max_safe_risk_pct:.2}% per trade."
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
                "Requested {requested_risk_pct:.2}% exceeds the safe cap ({max_safe_risk_pct:.2}%)."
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
/// symmetric Pre-Trade Margin Guard, and news-calendar hold.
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
    let classic = decide_now(&hub, &sym, mode_for_classic, tf, &bars, &cfg, now_ms, false);
    // Read from the calendar itself: v9.2 may lean when the classic model does not.
    let news_held = hub
        .news
        .snapshot_at(now_ms)
        .calendar
        .as_ref()
        .and_then(|cal| cal.minutes_to(&sym, true, now_ms as f64 / 1000.0))
        .is_some_and(|minutes| minutes * 60.0 <= market_models::NEWS_HOLD_SECS);
    let news_note =
        news_held.then(|| "High-impact news for this market is within 5 minutes.".to_string());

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
            looks_like_headline(prompt).then_some(prompt)
        });

    // Nothing about the person's own trades was sent, so their state is not known.
    let tilt_known = req.tilt_input.is_some() || req.discipline.is_some();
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

    let closed = closed_bars(&bars, tf, now_ms);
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
        let routed = bundle.router.route(&sym, closed, &router_ctx, &pool);

        let v9_model = if track == "daily" {
            bundle.v9_daily.as_ref()
        } else {
            bundle.v9_intraday.as_ref()
        };
        let v9_dec = v9_model.and_then(|m| {
            talyon_core::nexus_v9_use::decide(m, &sym, closed, None, spread_price)
                .ok()
        });

        let spread_to_atr = v9_dec
            .as_ref()
            .map(|d| d.spr_atr)
            .unwrap_or(classic.spread_r.clamp(0.0, 2.0));
        // No live VIX, yields or jobs data reach the hub: these are ordinary values that keep
        // the risk cap steady. They describe no real day, so they are never shown as a reading.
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
                // The S&P 500's fall from its 20-day high, not the person's own loss.
                dd20_pct: 0.0,
            },
        );
        let exec_out = evaluate_exec_cost(
            bundle.aux.get("exec_cost"),
            &ExecCostInput {
                hour_utc,
                spread_to_atr,
                bar_range_z: 0.0,
                vol_z: 0.0,
                tick_rate_z: ORDINARY_RATIO,
                spread_z: ORDINARY_RATIO,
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

        // The daily model speaks for a market whose own model is tested, on other candles.
        let own = |ready: bool| {
            routed.specialists.iter().any(|s| {
                s.expert_name != "abstain_cash" && s.evidence_pass && (s.available || !ready)
            })
        };
        let daily_view = v9_dec.is_some() && own(false) && !own(true);

        // Fuse NexusRouter abstain/regime with Nexus v9.2 standalone edge:
        let (mut action, probs, confidence, primary_expert) =
            if routed.primary_expert == "abstain_cash" && routed.abstain_weight >= 0.55 && !daily_view {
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

        let limits = &classic.discipline;
        let held: Option<String> = no_price_now(&bars, tf, tick.is_some(), now_ms)
            .or_else(|| news_note.clone())
            .or_else(|| (margin_guard.status == "BLOCKED").then(|| margin_guard.note.clone()))
            .or_else(|| {
                (!limits.daily_loss_ok).then(|| "Your daily loss limit is reached. Stop for today.".into())
            })
            .or_else(|| {
                (!limits.consecutive_loss_ok)
                    .then(|| "You reached your limit of losses in a row. Take a break.".into())
            });
        let no_view = if closed.len() < 60 {
            Some(format!("I have only {} finished candles and need 60 to judge it.", closed.len()))
        } else if primary_expert == "abstain_cash" {
            Some(if routed.specialists.iter().any(|s| s.available && s.expert_name != "abstain_cash") {
                "conditions are too poor for the tested models to call a direction.".into()
            } else {
                "no tested model covers this market or timeframe, so I can't call a direction.".into()
            })
        } else {
            None
        };
        if held.is_some() || no_view.is_some() {
            action = "WAIT".to_string();
        }

        let intent = classify_route_intent(prompt);
        let causal = compute_causal_levels(&bars, v9_dec.as_ref().map(|d| d.atr14).unwrap_or(0.0));
        let mut chart_actions: Vec<Value> = Vec::new();
        let buy_pct = (probs[0] * 100.0).round() as i64;
        let sell_pct = (probs[1] * 100.0).round() as i64;
        let flat_pct = (probs[2] * 100.0).round() as i64;
        let conf_pct = (confidence * 100.0).round() as i64;

        if intent == "clear_drawings" {
            chart_actions.push(json!({ "type": "clear_ai_drawings" }));
        } else if intent == "draw_entry" && held.is_none() {
            if let Some(ref c) = causal {
                chart_actions.push(json!({ "type": "clear_ai_drawings" }));
                if action == "BUY" || action == "SELL" {
                    let stop_dist = c.atr14 * 1.25;
                    let entry = c.last_close;
                    let sl = if action == "BUY" { entry - stop_dist } else { entry + stop_dist };
                    let tp1 = if action == "BUY" { entry + stop_dist * 1.8 } else { entry - stop_dist * 1.8 };
                    let tp2 = if action == "BUY" { entry + stop_dist * 2.5 } else { entry - stop_dist * 2.5 };
                    chart_actions.push(json!({
                        "type": "draw_trade_plan",
                        "side": action,
                        "entry": entry, "sl": sl, "tp1": tp1, "tp2": tp2,
                        "label": format!("AI {action} Plan")
                    }));
                    chart_actions.push(json!({ "type": "draw_hline", "id": "ai-entry", "price": entry, "label": format!("AI {action} Entry {}", fmt_px(entry)), "color": "#D9A441", "style": "solid" }));
                    chart_actions.push(json!({ "type": "draw_hline", "id": "ai-sl", "price": sl, "label": format!("AI SL {}", fmt_px(sl)), "color": "#EC635E", "style": "dashed" }));
                    chart_actions.push(json!({ "type": "draw_hline", "id": "ai-tp1", "price": tp1, "label": format!("AI TP1 (1.8R) {}", fmt_px(tp1)), "color": "#3FBF7F", "style": "dashed" }));
                    chart_actions.push(json!({ "type": "draw_hline", "id": "ai-tp2", "price": tp2, "label": format!("AI TP2 (2.5R) {}", fmt_px(tp2)), "color": "#3FBF7F", "style": "dashed" }));
                } else {
                    chart_actions.push(json!({
                        "type": "draw_trade_plan",
                        "side": "WAIT_TRIGGERS",
                        "entry": c.long_entry, "sl": c.long_sl, "tp1": c.long_tp1, "tp2": c.long_tp2,
                        "alt_entry": c.short_entry, "alt_sl": c.short_sl, "alt_tp1": c.short_tp1,
                        "label": "AI Conditional Breakout Triggers"
                    }));
                    chart_actions.push(json!({ "type": "draw_hline", "id": "ai-long-trigger", "price": c.long_entry, "label": format!("AI Long > {} (TP {})", fmt_px(c.long_entry), fmt_px(c.long_tp1)), "color": "#3FBF7F", "style": "dashed" }));
                    chart_actions.push(json!({ "type": "draw_hline", "id": "ai-long-sl", "price": c.long_sl, "label": format!("AI Long SL {}", fmt_px(c.long_sl)), "color": "#D9A441", "style": "dashed" }));
                    chart_actions.push(json!({ "type": "draw_hline", "id": "ai-short-trigger", "price": c.short_entry, "label": format!("AI Short < {} (TP {})", fmt_px(c.short_entry), fmt_px(c.short_tp1)), "color": "#EC635E", "style": "dashed" }));
                    chart_actions.push(json!({ "type": "draw_hline", "id": "ai-short-sl", "price": c.short_sl, "label": format!("AI Short SL {}", fmt_px(c.short_sl)), "color": "#D9A441", "style": "dashed" }));
                }
            }
        } else if intent == "support_resistance" {
            if let Some(ref c) = causal {
                let res2 = c.swing_high_60.max(c.swing_high_20 + c.atr14 * 0.5);
                let sup2 = c.swing_low_60.min(c.swing_low_20 - c.atr14 * 0.5);
                chart_actions.push(json!({ "type": "clear_ai_drawings" }));
                chart_actions.push(json!({ "type": "draw_hline", "id": "ai-res-2", "price": res2, "label": format!("AI Res 2 {}", fmt_px(res2)), "color": "#EC635E", "style": "dashed" }));
                chart_actions.push(json!({ "type": "draw_hline", "id": "ai-res-1", "price": c.swing_high_20, "label": format!("AI Res 1 {}", fmt_px(c.swing_high_20)), "color": "#EC635E", "style": "solid" }));
                chart_actions.push(json!({ "type": "draw_hline", "id": "ai-ema20", "price": c.ema20, "label": format!("AI EMA20 {}", fmt_px(c.ema20)), "color": "#D9A441", "style": "dashed" }));
                chart_actions.push(json!({ "type": "draw_hline", "id": "ai-sup-1", "price": c.swing_low_20, "label": format!("AI Sup 1 {}", fmt_px(c.swing_low_20)), "color": "#3FBF7F", "style": "solid" }));
                chart_actions.push(json!({ "type": "draw_hline", "id": "ai-sup-2", "price": sup2, "label": format!("AI Sup 2 {}", fmt_px(sup2)), "color": "#3FBF7F", "style": "dashed" }));
            }
        }

        let wait_why = match &no_view {
            Some(why) => format!(": {}", why.trim_end_matches('.')),
            None => format!(" (Buy {buy_pct}% / Sell {sell_pct}% / Flat {flat_pct}%)"),
        };
        let grounded_answer = match (intent, causal.as_ref()) {
            ("clear_drawings", _) => format!("Cleared all AI lines from your {sym} {tf} chart."),
            (i, _) if held.is_some() && matches!(i, "draw_entry" | "why_signal") => format!(
                "WAIT on {sym} {tf}. {}{}",
                held.as_deref().unwrap_or_default(),
                if i == "draw_entry" { " I have not drawn an entry." } else { "" }
            ),
            ("draw_entry", Some(c)) if action == "BUY" || action == "SELL" => {
                let stop_dist = c.atr14 * 1.25;
                let sl = if action == "BUY" { c.last_close - stop_dist } else { c.last_close + stop_dist };
                let tp1 = if action == "BUY" { c.last_close + stop_dist * 1.8 } else { c.last_close - stop_dist * 1.8 };
                let tp2 = if action == "BUY" { c.last_close + stop_dist * 2.5 } else { c.last_close - stop_dist * 2.5 };
                format!(
                    "Drawn {action} plan on {sym} {tf}: Entry {}, SL {} (1.25×ATR), TP1 {} (1.8R), TP2 {} (2.5R). Confidence {conf_pct}% via {primary_expert} with {} Margin Shield.",
                    fmt_px(c.last_close), fmt_px(sl), fmt_px(tp1), fmt_px(tp2), margin_guard.status
                )
            }
            ("draw_entry", Some(c)) => format!(
                "Drawn conditional triggers on {sym} {tf}. Current signal is WAIT{}. Watch Long breakout above {} (SL {} · TP {}) or Short breakdown below {} (SL {} · TP {}).",
                wait_why, fmt_px(c.long_entry), fmt_px(c.long_sl), fmt_px(c.long_tp1), fmt_px(c.short_entry), fmt_px(c.short_sl), fmt_px(c.short_tp1)
            ),
            ("support_resistance", Some(c)) => {
                let res2 = c.swing_high_60.max(c.swing_high_20 + c.atr14 * 0.5);
                let sup2 = c.swing_low_60.min(c.swing_low_20 - c.atr14 * 0.5);
                let side = if c.last_close >= c.ema20 { "above" } else { "below" };
                format!(
                    "Marked key {sym} {tf} structure on your chart: Resistance {} & {}, Support {} & {}. Price ({}) is {side} EMA20 ({}) with ATR14 {}.",
                    fmt_px(c.swing_high_20), fmt_px(res2), fmt_px(c.swing_low_20), fmt_px(sup2), fmt_px(c.last_close), fmt_px(c.ema20), fmt_px(c.atr14)
                )
            }
            ("sizing_risk", c_opt) => {
                let cap = margin_guard.max_safe_risk_pct;
                let stop_note = c_opt.map(|c| format!(" Current 1.25×ATR stop distance is {}.", fmt_px(c.atr14 * 1.25))).unwrap_or_default();
                if let Some(eq) = req.account_equity.filter(|e| *e > 0.0) {
                    format!(
                        "Margin Shield is {} (safe risk cap {cap:.2}% = ${:.2} max risk on ${eq:.0} equity).{stop_note}{SIZE_NOTE}",
                        margin_guard.status, eq * (cap / 100.0)
                    )
                } else {
                    format!("Margin Shield is {} with safe risk cap {cap:.2}% per trade ({}).{stop_note}{SIZE_NOTE}", margin_guard.status, margin_guard.note)
                }
            }
            (_, Some(c)) if action == "WAIT" => {
                let side = if c.last_close >= c.ema20 { "above" } else { "below" };
                format!(
                    "{sym} {tf} is WAIT{}. Price ({}) sits {side} EMA20 ({}). Wait for a break above {} (Long) or below {} (Short).",
                    wait_why, fmt_px(c.last_close), fmt_px(c.ema20), fmt_px(c.long_entry), fmt_px(c.short_entry)
                )
            }
            (_, Some(c)) => {
                let side = if c.last_close >= c.ema20 { "above" } else { "below" };
                format!(
                    "{action} bias on {sym} {tf} at {conf_pct}% (Buy {buy_pct}% / Sell {sell_pct}% via {primary_expert}). Price is {side} EMA20 ({}) with ATR14 {}.",
                    fmt_px(c.ema20), fmt_px(c.atr14)
                )
            }
            _ => format!(
                "WAIT on {sym} {tf}: {}",
                no_view.as_deref().unwrap_or("I don't have enough price history to judge it.")
            ),
        };

        // TradeLM is not asked for words here: on real headlines it wrote broken text such as
        // "ons and eng5 eng and engers", and no check on the words can make its claims true.
        let mut bullets = Vec::new();
        bullets.push(format!(
            "Router verdict: {action} on {sym} ({tf} · {track}){}.",
            if let Some(why) = held.as_ref().or(no_view.as_ref()) {
                format!(" — {}", why.trim_end_matches('.'))
            } else {
                format!(" (Buy {buy_pct}% / Sell {sell_pct}% / Flat {flat_pct}%) via {primary_expert}")
            }
        ));
        bullets.push(format!(
            "Margin Shield: {} — {}",
            margin_guard.status, margin_guard.note
        ));
        if let Some(ref c) = causal {
            bullets.push(format!(
                "Structure: Last {} · EMA20 {} · ATR14 {} · 20-bar range {}–{}.",
                fmt_px(c.last_close), fmt_px(c.ema20), fmt_px(c.atr14), fmt_px(c.swing_low_20), fmt_px(c.swing_high_20)
            ));
        }
        bullets.push(format!(
            "Guards: Tilt {} · Exec {} · Macro and Tail not checked (no live data)",
            if tilt_known { tilt_out.level.as_str() } else { "not checked" },
            if spread_price.is_some() { exec_out.style.as_str() } else { "not checked" }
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

        let explanation = grounded_answer;
        let answer = explanation.clone();

        let levels = match causal.as_ref() {
            Some(c) if action == "BUY" || action == "SELL" => {
                let up = if action == "BUY" { 1.0 } else { -1.0 };
                let stop = c.atr14 * 1.25 * up;
                Some(json!({
                    "entry": c.last_close,
                    "stop_loss": c.last_close - stop,
                    "take_profit": c.last_close + stop * 1.8,
                    "rr": 1.8,
                }))
            }
            _ => None,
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
                "macro_regime": Value::Null,
                "tilt_guard": tilt_known.then_some(&tilt_out),
                "tail_risk": Value::Null,
                "exec_cost": spread_price.map(|_| &exec_out),
                "news_pulse": news_out,
            },
            "specialists": routed.specialists,
            "explanation": explanation,
            "answer": answer,
            "bullets": bullets,
            "levels": levels,
            "intent": intent,
            "chart_actions": chart_actions,
            "disclaimer": AI_RISK_DISCLAIMER,
            "server_ms": now_ms,
        })
    });

    Ok(Json(payload))
}

/// Said with every risk figure: neither the person's own cap nor their broker's smallest
/// trade is known here.
const SIZE_NOTE: &str = " If your own limit is lower, use that. If your broker's smallest lot would risk more, skip the trade.";

struct CausalLevels {
    last_close: f64,
    atr14: f64,
    ema20: f64,
    swing_high_20: f64,
    swing_low_20: f64,
    swing_high_60: f64,
    swing_low_60: f64,
    long_entry: f64,
    long_sl: f64,
    long_tp1: f64,
    long_tp2: f64,
    short_entry: f64,
    short_sl: f64,
    short_tp1: f64,
}

fn fmt_px(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        return "—".into();
    }
    if v >= 500.0 {
        format!("{v:.2}")
    } else if v >= 20.0 {
        format!("{v:.3}")
    } else if v >= 0.01 {
        format!("{v:.5}")
    } else {
        // A coin at 0.00001234 keeps four figures, or its entry and stop read the same.
        let places = (3.0 - v.log10().floor()).clamp(5.0, 15.0) as usize;
        format!("{v:.places$}")
    }
}

/// A headline carries one of these as a whole word: "strategy" is not "rate".
fn looks_like_headline(text: &str) -> bool {
    text.len() >= 24
        && text.to_ascii_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| {
            matches!(
                w,
                "fed" | "cpi" | "eps" | "fomc" | "guidance" | "tariff" | "tariffs" | "yield" | "yields"
                    | "inflation" | "rate" | "rates" | "cfo" | "earnings" | "gdp" | "payroll" | "payrolls" | "nfp" | "sec"
            )
        })
}

fn classify_route_intent(prompt: &str) -> &'static str {
    // Whole words only: "plot" is not "lot", and "market" is not "mark".
    let words: String = prompt
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '&' || c == '/' { c } else { ' ' })
        .collect();
    let p = format!(" {} ", words.split_whitespace().collect::<Vec<_>>().join(" "));
    let has = |keys: &[&str]| keys.iter().any(|k| p.contains(&format!(" {k} ")));
    if has(&["clear", "remove", "delete", "erase", "hide", "wipe"])
        && has(&["line", "lines", "drawing", "drawings", "level", "levels", "zone", "zones", "ai", "clear chart", "clear the chart", "clear my chart"])
    {
        return "clear_drawings";
    }
    if has(&["support", "supports", "resistance", "resistances", "s&r", "s/r", "supply", "demand", "fvg", "fvgs", "key zone", "key zones", "key level", "key levels", "swing high", "swing highs", "swing low", "swing lows"]) {
        return "support_resistance";
    }
    if has(&["draw", "mark", "plot", "put a line", "add a line"]) {
        return "draw_entry";
    }
    if has(&["lot", "lots", "size", "sizing", "margin", "leverage", "how much", "risk per trade", "tilt"]) {
        return "sizing_risk";
    }
    if has(&["go into", "go in", "get in", "where should i enter", "where to enter", "where do i enter", "entry", "entries", "trigger", "triggers", "stop loss", "take profit", "sl", "tp", "trade plan", "level", "levels"]) {
        return "draw_entry";
    }
    if let Some((_, after)) = p.split_once(" where ") {
        if after.split(' ').any(|w| matches!(w, "enter" | "buy" | "sell" | "trade")) {
            return "draw_entry";
        }
    }
    "why_signal"
}

fn compute_causal_levels(bars: &[talyon_core::model::Bar], fallback_atr: f64) -> Option<CausalLevels> {
    if bars.len() < 15 {
        return None;
    }
    let n = bars.len();
    let last_close = bars[n - 1].close;
    if !last_close.is_finite() || last_close <= 0.0 {
        return None;
    }
    let mut tr_sum = 0.0;
    let mut tr_cnt = 0usize;
    for i in n.saturating_sub(14).max(1)..n {
        let cur = &bars[i];
        let prev = &bars[i - 1];
        let tr = (cur.high - cur.low)
            .max((cur.high - prev.close).abs())
            .max((cur.low - prev.close).abs());
        if tr.is_finite() && tr > 0.0 {
            tr_sum += tr;
            tr_cnt += 1;
        }
    }
    let atr14 = if tr_cnt > 0 {
        tr_sum / tr_cnt as f64
    } else if fallback_atr.is_finite() && fallback_atr > 0.0 {
        fallback_atr
    } else {
        last_close * 0.0025
    };

    let start60 = n.saturating_sub(60);
    let alpha = 2.0 / 21.0;
    let mut ema20 = bars[start60].close;
    for b in &bars[(start60 + 1)..n] {
        ema20 = alpha * b.close + (1.0 - alpha) * ema20;
    }
    let start20 = n.saturating_sub(20);
    let mut swing_high_20 = f64::NEG_INFINITY;
    let mut swing_low_20 = f64::INFINITY;
    for b in &bars[start20..n] {
        swing_high_20 = swing_high_20.max(b.high);
        swing_low_20 = swing_low_20.min(b.low);
    }
    let mut swing_high_60 = swing_high_20;
    let mut swing_low_60 = swing_low_20;
    for b in &bars[start60..n] {
        swing_high_60 = swing_high_60.max(b.high);
        swing_low_60 = swing_low_60.min(b.low);
    }

    let stop_dist = atr14 * 1.25;
    let long_entry = swing_high_20.max(last_close + atr14 * 0.35);
    let short_entry = swing_low_20.min(last_close - atr14 * 0.35);
    Some(CausalLevels {
        last_close,
        atr14,
        ema20,
        swing_high_20,
        swing_low_20,
        swing_high_60,
        swing_low_60,
        long_entry,
        long_sl: long_entry - stop_dist,
        long_tp1: long_entry + stop_dist * 1.8,
        long_tp2: long_entry + stop_dist * 2.5,
        short_entry,
        short_sl: short_entry + stop_dist,
        short_tp1: short_entry - stop_dist * 1.8,
    })
}

#[cfg(test)]
mod route_tests {
    use super::*;

    #[test]
    fn classifies_five_intents() {
        assert_eq!(classify_route_intent("Can we draw a line where you think I should go into on the trade?"), "draw_entry");
        assert_eq!(classify_route_intent("Mark support and resistance zones"), "support_resistance");
        assert_eq!(classify_route_intent("Clear all AI lines"), "clear_drawings");
        assert_eq!(classify_route_intent("What lot size fits my margin?"), "sizing_risk");
        assert_eq!(classify_route_intent("Why wait right now?"), "why_signal");
        assert_eq!(classify_route_intent("Plot my entry"), "draw_entry");
        assert_eq!(classify_route_intent("How is the market looking?"), "why_signal");
        assert_eq!(classify_route_intent("Is there a clear entry on the chart?"), "draw_entry");
        assert_eq!(classify_route_intent("Clear the chart"), "clear_drawings");
    }

    fn bars(n: i64, tf: i64, last_open: i64) -> Vec<talyon_core::model::Bar> {
        (0..n)
            .map(|i| talyon_core::model::Bar {
                time: last_open - (n - 1 - i) * tf,
                open: 1.0,
                high: 1.1,
                low: 0.9,
                close: 1.0,
                volume: 5.0,
            })
            .collect()
    }

    #[test]
    fn the_candle_still_being_drawn_is_not_given_to_the_models() {
        let b = bars(70, 900, 900_000);
        assert_eq!(closed_bars(&b, "M15", 900_020_000).len(), 69);
        assert_eq!(closed_bars(&b, "M15", 900_900_000).len(), 70);
        assert!(closed_bars(&[], "M15", 900_020_000).is_empty());
    }

    #[test]
    fn old_candles_or_no_live_price_stop_a_trade_call() {
        let friday = 1_798_232_400; // Fri 25 Dec 2026 21:00 UTC
        assert_eq!(chrono_weekday(friday), 5);
        for (tf, open) in [("M15", friday), ("H1", friday), ("H4", friday - 3_600), ("D1", friday - 75_600)] {
            let b = bars(70, tf_secs(tf), open);
            assert_eq!(no_price_now(&b, tf, true, (friday + 600) * 1000), None, "{tf} open");
            assert!(no_price_now(&b, tf, true, (friday + 86_400) * 1000).is_some(), "{tf} Saturday");
            assert!(no_price_now(&b, tf, false, (friday + 600) * 1000).is_some(), "{tf} no quote");
        }
    }

    fn chrono_weekday(secs: i64) -> i64 {
        (secs.div_euclid(86_400) + 4).rem_euclid(7)
    }

    #[test]
    fn a_question_with_rate_inside_a_word_is_not_a_headline() {
        assert!(!looks_like_headline("Which strategy should I use for this market?"));
        assert!(looks_like_headline("Fed cuts rates by 25 bps as core CPI cools"));
        assert_eq!(classify_route_intent("Where should I buy gold?"), "draw_entry");
    }

    #[test]
    fn a_very_small_price_keeps_its_figures() {
        assert_eq!(fmt_px(0.00001234), "0.00001234");
        assert_eq!(fmt_px(0.5), "0.50000");
        assert_eq!(fmt_px(157.123), "157.123");
    }

    #[test]
    fn a_revenge_trading_lock_allows_no_risk() {
        let locked = compute_margin_guard(Some(10_000.0), Some(9_500.0), None, 0.5, 0.0, 1.0, 1.0);
        assert_eq!((locked.status, locked.max_safe_risk_pct), ("BLOCKED", 0.0));
    }

    #[test]
    fn normalizes_timeframes_to_intraday_or_daily_track() {
        assert_eq!(normalize_tf_and_track(Some("M15"), ""), ("M15", "intraday"));
        assert_eq!(normalize_tf_and_track(Some("M30"), ""), ("M30", "intraday"));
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
