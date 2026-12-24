//! HTTP handlers for the AI Trading, Scalping, Strategy & Discipline Desk (`/v1/ai/*`).
//!
//! Exposes:
//! - `GET  /v1/ai/models`        — installed per-market 7-TF + global models & verified rules
//! - `POST /v1/ai/decide`        — live multi-timeframe AI trade/scalp decision + Discipline Gate
//! - `POST /v1/ai/ask`           — plain-English "Ask Talyon AI" with live market & model context
//! - `GET  /v1/ai/record`        — every call the AI made here and how it turned out
//! - `POST /v1/ai/paper-execute` — 1-click discipline-gated AI paper trade into a Hub Paper Account

use axum::Json;
use axum::extract::State as AxState;
use serde::Deserialize;
use serde_json::{Value, json};
use talyon_core::market_models::{
    self, DisciplineConfig, TickSnapshot, ask_trading_ai, decide_trade, detect_symbol_in_question,
    list_model_catalogue, load_verified_rules, normalize_symbol,
};

use super::me::fetch_bars_for_ai;
use super::{ApiError, ApiResult, Caller, State};
use crate::ai_record;
use crate::paper::{self, PlaceOrderInput};

fn models_dir(hub: &crate::hub::Hub) -> std::path::PathBuf {
    hub.cfg.data_dir.join("models")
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
