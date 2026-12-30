//! HTTP + SSE surface of the engine. The same routes serve the Android app
//! (over loopback when the engine is on the phone, over the tailnet
//! otherwise) and the Python strategy runtime.

use crate::candles::Timeframe;
use crate::engine::{ArmAck, Engine, EngineError, Event, MutateRequest};
use crate::ledger::{Drawing, Label};
use crate::settings::Settings;
use crate::signals as gd_signals;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use futures::Stream;
use serde::Deserialize;
use serde_json::json;
use std::convert::Infallible;
use std::sync::Arc;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

#[derive(Clone)]
pub struct AppState {
    pub engine: Arc<Engine>,
    pub token: String,
    /// Where client reports are appended; None disables /log.
    pub data_dir: Option<std::path::PathBuf>,
    pub telegram: Arc<crate::telegram::Controller>,
    /// B9: background strategy backtest jobs, keyed by job id (capped to 32).
    pub backtest_jobs: Arc<std::sync::Mutex<std::collections::HashMap<String, BacktestJob>>>,
}

#[derive(Clone, serde::Serialize)]
pub struct BacktestJob {
    pub job_id: String,
    pub strategy_id: String,
    pub symbol: String,
    pub status: String,
    pub progress: u8,
    pub created_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn router(engine: Arc<Engine>, token: String) -> Router {
    router_with(engine, token, None)
}

pub fn router_with(
    engine: Arc<Engine>,
    token: String,
    data_dir: Option<std::path::PathBuf>,
) -> Router {
    let telegram = crate::telegram::Controller::new(engine.clone(), data_dir.clone());
    if let (Some(dir), Ok(rt)) = (data_dir.clone(), tokio::runtime::Handle::try_current()) {
        rt.spawn(journal_engine_events(
            engine.subscribe(),
            dir.join("client.log"),
        ));
    }
    let state = AppState {
        engine,
        token,
        data_dir,
        telegram,
        backtest_jobs: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
    };
    let protected = Router::new()
        .route("/state", get(state_handler))
        .route("/bars", get(bars))
        .route("/watch", post(watch))
        .route("/deals", get(deals))
        .route("/events", get(events))
        .route("/mutate", post(mutate))
        .route("/one-click", post(one_click))
        .route("/settings", get(get_settings).put(put_settings))
        .route("/rulebook", get(get_rulebook))
        .route("/rulebook/rules", post(add_rule))
        .route("/rulebook/synced/rules", post(adopt_rule))
        .route("/rulebook/synced/changes", post(adopt_rule_change))
        .route(
            "/rulebook/rules/:id",
            axum::routing::put(change_rule).delete(remove_rule),
        )
        .route(
            "/rulebook/pending/:id",
            axum::routing::delete(cancel_rule_change),
        )
        .route("/rulebook/read", post(read_rulebook))
        .route("/rulebook/clarify", post(clarify_rulebook))
        .route("/assistant/read", post(read_assistant))
        .route("/rulebook/status", post(rulebook_status))
        .route("/rulebook/advice", post(rulebook_advice))
        .route("/trade-groups", post(merge_trades))
        .route("/trade-groups/split", post(split_trades))
        .route("/arm", post(arm))
        .route("/disarm", post(disarm))
        .route("/network", post(network_changed))
        .route("/markup", get(markup))
        .route("/market-read", get(market_read))
        .route("/decision", get(decision))
        .route("/decision/route", post(route_nexus_moe_decision))
        .route("/decision/v9/decide", post(decide_nexus_v9))
        .route("/decision/review", post(decision_review))
        .route("/decision/train", post(train_trade_model))
        .route("/decision/lm/train", post(train_trade_lm))
        .route("/decision/lm/chat", post(chat_trade_lm))
        .route("/decision/exit/evaluate", post(evaluate_open_trade_exit))
        .route("/decision/research/analyze", post(analyze_live_research))
        .route("/decision/research/ranker", get(get_cross_sectional_ranker))
        .route(
            "/decision/portfolio/allocate",
            post(allocate_portfolio_risk),
        )
        .route("/decision/drift/status", get(get_drift_guard_status))
        .route("/decision/drift/record", post(record_drift_guard_outcome))
        .route(
            "/decision/non-decision/evaluate",
            post(evaluate_non_decision_suite),
        )
        .route("/decision/news/score", post(score_news_headline))
        .route("/decision/tilt/evaluate", post(evaluate_trader_tilt))
        .route("/settings/providers/status", get(get_provider_keys_status))
        .route("/settings/providers/keys", post(update_provider_keys))
        .route("/drawings", get(get_drawings).put(put_drawing))
        .route("/drawings/:id", axum::routing::delete(delete_drawing))
        .route(
            "/alerts",
            get(get_price_alerts)
                .post(create_price_alert)
                .put(sync_price_alerts),
        )
        .route(
            "/alerts/:id",
            axum::routing::delete(delete_price_alert).put(update_price_alert),
        )
        .route("/labels", get(get_labels).post(post_label))
        .route("/ranker", get(get_ranker))
        .route("/ranker/train", post(train_ranker))
        .route(
            "/positions/:ticket/trailing",
            post(set_trailing)
                .get(get_trade_trailing)
                .put(put_trade_trailing)
                .delete(delete_trade_trailing),
        )
        .route(
            "/positions/:ticket/reversal-guard",
            get(get_trade_reversal_guard)
                .put(put_trade_reversal_guard)
                .delete(delete_trade_reversal_guard),
        )
        .route("/positions/:ticket/breakeven", get(mobile_breakeven_status))
        .route(
            "/positions/:ticket/partials",
            get(get_trade_partials)
                .put(put_trade_partials)
                .delete(delete_trade_partials),
        )
        .route(
            "/orders/:ticket/partials",
            get(get_order_partials)
                .put(put_order_partials)
                .delete(delete_order_partials),
        )
        .route("/log", get(get_log).post(post_log))
        .route("/diagnostics/orders", get(order_timings))
        .route("/orderflow/broker-depth", get(broker_depth))
        .route(
            "/orderflow/live",
            get(live_flow_wanted).post(live_flow_report),
        )
        .route("/strategies/stats", get(strategy_stats))
        .route("/strategies/:id/backtest", post(backtest))
        .route("/strategies/backtest/jobs", post(start_backtest_job))
        .route("/strategies/backtest/jobs/:job_id", get(get_backtest_job))
        .route("/strategies/:id/walkforward", post(walkforward))
        .route("/strategies/:id/split", post(split_strategy))
        .route("/strategies/:id/group_backtest", post(group_backtest))
        .route("/strategies/library", get(strategy_library))
        .route("/strategies/packs", get(strategy_packs))
        .route("/ai/strategy/discover", post(discover_ai_strategies))
        .route("/strategies/test", post(test_strategy))
        .route("/strategies/check", post(check_strategy))
        .route("/strategies/read", post(read_strategy_english))
        .route("/strategies/import-pine", post(import_pine_strategy))
        .route("/strategies/optimise", post(optimise_strategy))
        .route("/strategies/sweep", post(sweep_strategy))
        .route("/strategies/sweep/choices", post(sweep_choices))
        .route("/strategies/watch", get(strategy_watch))
        .route("/strategies/alerts", get(strategy_alerts))
        .route("/strategies/alerts/:id/place", post(place_strategy_alert))
        .route(
            "/strategies/alerts/:id/dismiss",
            post(dismiss_strategy_alert),
        )
        .route("/signals/inbound", post(signal_inbound))
        .route("/signals", get(signals))
        .route("/signals/history", get(signal_history))
        .route("/performance", get(performance))
        .route("/standings", get(standings))
        .route("/standings/hold", post(decide_hold))
        .route("/signals/copy-stop", get(copy_stops))
        .route(
            "/signals/copy-stop/:channel",
            axum::routing::put(set_copy_stop),
        )
        .route("/signals/copy-stop/:channel/reset", post(reset_copy_stop))
        .route("/calendar", get(calendar))
        .route(
            "/research/portfolio",
            post(portfolio_replay).layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/telegram", get(telegram_status).post(telegram_action))
        .route("/signals/:id/approve", post(approve_signal))
        .route("/signals/:id/reject", post(reject_signal))
        .route("/app/latest", get(app_latest))
        .route("/app/apk", get(app_apk))
        .merge(script_routes())
        .merge(crate::modular_api::routes())
        .route_layer(middleware::from_fn_with_state(state.clone(), auth));
    // /panel is public so a browser can load it (a browser cannot put the token
    // on the page request); the page itself carries the token on every API call
    // it makes. It only reads signals and answers them — the phone stays where
    // channels are configured.
    Router::new()
        .route("/health", get(health))
        .route("/panel", get(panel))
        .merge(protected)
        .with_state(state)
}

/// A signals panel for the laptop the engine runs on: the same waiting signals
/// the phone sees, with the same Place / No thanks, and a desktop notification
/// when one arrives. It polls rather than streams, because a browser cannot put
/// the auth token on an EventSource. Open it at /panel?token=CORE_TOKEN.
async fn panel() -> Html<&'static str> {
    Html(PANEL_HTML)
}

const PANEL_HTML: &str = r####"<!doctype html>
<html lang="en"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Talyon signals</title>
<style>
  :root { color-scheme: dark; }
  body { margin:0; background:#0B0F14; color:#E8ECF1; font:15px/1.5 system-ui,Segoe UI,Roboto,sans-serif; }
  header { padding:14px 18px; background:#121820; border-bottom:1px solid #22303D; display:flex; align-items:center; gap:12px; flex-wrap:wrap; }
  header b { color:#D9A441; font-size:17px; }
  #status { color:#8A97A8; font-size:13px; }
  #status .on { color:#3FBF7F; } #status .off { color:#E0A106; }
  main { padding:14px; max-width:720px; margin:0 auto; }
  .card { background:#121820; border:1px solid #22303D; border-radius:12px; padding:14px; margin:10px 0; }
  .chan { color:#4C92F2; font-size:13px; font-weight:600; }
  .sum { font-size:16px; margin:4px 0; }
  .risk { color:#8A97A8; font-size:13px; }
  .row { display:flex; gap:10px; margin-top:12px; }
  button { flex:1; padding:11px; border:0; border-radius:9px; font-size:15px; font-weight:600; cursor:pointer; }
  .go { background:#3FBF7F; color:#04120B; } .no { background:#1A222C; color:#E0524F; border:1px solid #2a3540; }
  .empty { color:#8A97A8; text-align:center; padding:40px 10px; }
  .tokbox { padding:14px; } .tokbox input { width:100%; padding:10px; border-radius:8px; border:1px solid #22303D; background:#0B0F14; color:#E8ECF1; box-sizing:border-box; }
  .toast { position:fixed; bottom:16px; left:50%; transform:translateX(-50%); background:#1A222C; border:1px solid #22303D; padding:10px 16px; border-radius:20px; font-size:13px; opacity:0; transition:opacity .2s; }
  .toast.show { opacity:1; }
</style></head><body>
<header><b>Talyon</b> <span id="status">connecting…</span></header>
<main>
  <div id="tok" class="tokbox" hidden>
    <p>Paste the engine token (CORE_TOKEN) to watch signals here:</p>
    <input id="tokin" type="password" placeholder="token" autocomplete="off">
    <div class="row"><button class="go" onclick="saveTok()">Connect</button></div>
  </div>
  <div id="list"></div>
</main>
<div id="toast" class="toast"></div>
<script>
const qs = new URLSearchParams(location.search);
let token = qs.get('token') || localStorage.getItem('gd_token') || '';
if (qs.get('token')) { localStorage.setItem('gd_token', token); history.replaceState({}, '', location.pathname); }
const seen = new Set();
let first = true;

function saveTok(){ token = document.getElementById('tokin').value.trim(); if(token){ localStorage.setItem('gd_token', token); document.getElementById('tok').hidden = true; tick(); } }
function toast(m){ const t=document.getElementById('toast'); t.textContent=m; t.classList.add('show'); setTimeout(()=>t.classList.remove('show'),1800); }
function hdr(){ return { 'Authorization': 'Bearer ' + token }; }

if ('Notification' in window && Notification.permission === 'default') Notification.requestPermission();

async function act(id, what){
  try { const r = await fetch('/signals/'+id+'/'+what, { method:'POST', headers: hdr() });
    toast(r.ok ? (what==='approve'?'Placing…':'Rejected') : ('Failed: '+r.status)); tick(); }
  catch(e){ toast('Failed: '+e); }
}

function render(pending){
  const list = document.getElementById('list');
  if (!pending.length){ list.innerHTML = '<div class="empty">Nothing waiting. Signals from a channel set to notify appear here.</div>'; return; }
  list.innerHTML = pending.map(p => `
    <div class="card">
      <div class="chan">${esc(p.channel)}</div>
      <div class="sum">${esc(p.summary||'')}</div>
      ${p.risk_cash>0?`<div class="risk">Risks ${p.risk_cash.toFixed(2)}</div>`:''}
      <div class="row">
        <button class="go" onclick="act('${p.id}','approve')">Place it</button>
        <button class="no" onclick="act('${p.id}','reject')">No thanks</button>
      </div>
    </div>`).join('');
}
function esc(s){ return String(s).replace(/[&<>"]/g, c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c])); }

async function tick(){
  if (!token){ document.getElementById('tok').hidden = false; document.getElementById('status').textContent='token needed'; return; }
  try {
    const sr = await fetch('/signals', { headers: hdr() });
    if (sr.status === 401){ localStorage.removeItem('gd_token'); token=''; document.getElementById('tok').hidden=false; document.getElementById('status').textContent='bad token'; return; }
    const s = await sr.json();
    const pending = (s.pending||[]).filter(p=>!p.decided);
    // Desktop notification for anything new (not on first load).
    for (const p of pending){ if(!seen.has(p.id)){ seen.add(p.id);
      if(!first && 'Notification' in window && Notification.permission==='granted')
        new Notification('New signal — '+p.channel, { body: p.summary||'' }); } }
    first = false;
    render(pending);
    let armed=false, acct='';
    try { const st = await (await fetch('/state',{headers:hdr()})).json(); armed = st.engine && st.engine.armed; acct = (st.login||'')+' '+(st.account_mode||''); } catch(e){}
    document.getElementById('status').innerHTML = `<span class="${armed?'on':'off'}">${armed?'armed':'not armed'}</span> · ${esc(acct)} · ${pending.length} waiting`;
  } catch(e){ document.getElementById('status').textContent='offline — retrying'; }
}
tick(); setInterval(tick, 4000);
</script></body></html>
"####;

/// Compare two bearer tokens without stopping at the first difference, so the
/// time taken tells a caller nothing about how much of a guess was right. Only
/// the length can show, and the length of a generated token is not a secret.
pub(crate) fn tokens_equal(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u64;
    for i in 0..a.len().max(b.len()) {
        diff |= (a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0)) as u64;
    }
    diff == 0
}

async fn auth(
    State(st): State<AppState>,
    headers: HeaderMap,
    req: axum::extract::Request,
    next: middleware::Next,
) -> Response {
    if st.token.is_empty() {
        return next.run(req).await;
    }
    let ok = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| tokens_equal(t, &st.token))
        .unwrap_or(false);
    if ok {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "unauthorized"})),
        )
            .into_response()
    }
}

pub(crate) fn err(e: EngineError) -> Response {
    let (code, body) = match &e {
        EngineError::NotArmed => (StatusCode::CONFLICT, json!({"error": "not_armed"})),
        EngineError::LeaseHeldBy(id) => (
            StatusCode::CONFLICT,
            json!({"error": "lease_held_by", "lease_held_by": id}),
        ),
        EngineError::Stale(ms) => (
            StatusCode::CONFLICT,
            json!({"error": "stale_state", "stale_ms": ms}),
        ),
        EngineError::StaleQuote(ms) => (
            StatusCode::CONFLICT,
            json!({"error": "stale_quote", "quote_age_ms": ms}),
        ),
        EngineError::RiskCap => (StatusCode::CONFLICT, json!({"error": "risk_cap_exceeded"})),
        EngineError::Uncertain(r) => (
            StatusCode::CONFLICT,
            json!({"error": "uncertain", "reason": r}),
        ),
        EngineError::Invalid(m) => (
            StatusCode::BAD_REQUEST,
            json!({"error": "invalid", "detail": m}),
        ),
        EngineError::Transport(t) => (
            StatusCode::BAD_GATEWAY,
            json!({"error": "transport", "detail": t.to_string()}),
        ),
        EngineError::Ledger(l) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": "ledger", "detail": l.to_string()}),
        ),
    };
    (code, Json(body)).into_response()
}

/// 10,000 bars of JSON and a 64 KB script fit well inside this.
const SCRIPT_BODY_LIMIT: usize = 4 * 1024 * 1024;
/// Scripts run at once; the rest wait their turn.
const SCRIPTS_AT_ONCE: usize = 2;

/// Chart scripts. Pure computation over the bars in the request: no engine
/// state, broker, ledger or lock is touched, so nothing here is on a trading
/// path. Each run is on its own thread, bounded by `scripts::Limits`.
fn script_routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(
            "/scripts/run",
            post(run_script).layer(axum::extract::DefaultBodyLimit::max(SCRIPT_BODY_LIMIT)),
        )
        .route("/scripts/examples", get(script_examples))
        .route(
            "/pine/run",
            post(run_pine).layer(axum::extract::DefaultBodyLimit::max(SCRIPT_BODY_LIMIT)),
        )
        .route(
            "/pine/backtest",
            post(backtest_pine).layer(axum::extract::DefaultBodyLimit::max(SCRIPT_BODY_LIMIT * 2)),
        )
        .route(
            "/pine/optimize",
            post(optimize_pine).layer(axum::extract::DefaultBodyLimit::max(SCRIPT_BODY_LIMIT * 2)),
        )
        .route(
            "/pine/portfolio",
            post(portfolio_pine).layer(axum::extract::DefaultBodyLimit::max(SCRIPT_BODY_LIMIT * 4)),
        )
        .route(
            "/pine/walkforward",
            post(walkforward_pine)
                .layer(axum::extract::DefaultBodyLimit::max(SCRIPT_BODY_LIMIT * 2)),
        )
        .route("/pine/examples", get(pine_examples))
        .route("/pine/generate", post(generate_pine_script))
        .route("/ai/strategy", post(generate_ai_strategy))
        .route("/ai/test", post(test_ai_provider))
        .route("/ai/models", get(ai_model_catalog))
        .route("/studies/catalog", get(studies_catalog))
        .route(
            "/studies/compute",
            post(studies_compute).layer(axum::extract::DefaultBodyLimit::max(SCRIPT_BODY_LIMIT)),
        )
}

async fn run_pine(Json(req): Json<talyon_pine::RunRequest>) -> Response {
    static RUNNING: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let Ok(_turn) = RUNNING
        .get_or_init(|| tokio::sync::Semaphore::new(SCRIPTS_AT_ONCE))
        .acquire()
        .await
    else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "pine_unavailable"})),
        )
            .into_response();
    };
    let limits = talyon_pine::Limits::default();
    match tokio::task::spawn_blocking(move || talyon_pine::run(&req, &limits)).await {
        Ok(out) => Json(out).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "pine_failed"})),
        )
            .into_response(),
    }
}

async fn backtest_pine(Json(req): Json<talyon_pine::BacktestRequest>) -> Response {
    static RUNNING: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let Ok(_turn) = RUNNING
        .get_or_init(|| tokio::sync::Semaphore::new(SCRIPTS_AT_ONCE))
        .acquire()
        .await
    else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "pine_unavailable"})),
        )
            .into_response();
    };
    let limits = talyon_pine::Limits::default();
    match tokio::task::spawn_blocking(move || talyon_pine::backtest(&req, &limits)).await {
        Ok(out) => Json(out).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "pine_backtest_failed"})),
        )
            .into_response(),
    }
}

async fn optimize_pine(Json(req): Json<talyon_pine::OptimizeRequest>) -> Response {
    static RUNNING: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let Ok(_turn) = RUNNING
        .get_or_init(|| tokio::sync::Semaphore::new(1))
        .acquire()
        .await
    else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "pine_unavailable"})),
        )
            .into_response();
    };
    let limits = talyon_pine::Limits::default();
    match tokio::task::spawn_blocking(move || talyon_pine::optimize(&req, &limits)).await {
        Ok(out) => Json(out).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "pine_optimize_failed"})),
        )
            .into_response(),
    }
}

async fn pine_examples() -> Json<serde_json::Value> {
    Json(json!({"examples": talyon_pine::examples::examples()}))
}

#[derive(Deserialize)]
struct PineGenerateBody {
    prompt: String,
    #[serde(default)]
    current_source: Option<String>,
    #[serde(default)]
    ai: Option<crate::ai_provider::AiProviderConfig>,
}

/// Generate or edit a compile-verified Pine Script v5 strategy or indicator.
/// Uses caller-supplied BYOK AI (with auto compile-repair loop) when provided,
/// falling back cleanly to the offline composer.
async fn generate_pine_script(
    Json(body): Json<PineGenerateBody>,
) -> Json<crate::ai_provider::PineGenerateResponse> {
    Json(
        crate::ai_provider::generate_pine_with_ai(
            &body.prompt,
            body.current_source.as_deref(),
            body.ai.as_ref(),
        )
        .await,
    )
}

#[derive(Deserialize)]
struct AiStrategyBody {
    prompt: String,
    #[serde(default)]
    ai: Option<crate::ai_provider::AiProviderConfig>,
}

async fn generate_ai_strategy(
    Json(body): Json<AiStrategyBody>,
) -> Json<crate::ai_provider::StrategyGenerateResponse> {
    Json(crate::ai_provider::generate_strategy_with_ai(&body.prompt, body.ai.as_ref()).await)
}

/// Curated per-market strategy packs built from the out-of-sample library.
/// Shared by Android, Web, and Native Desktop.
async fn strategy_packs(
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<crate::rules::packs::PacksResponse> {
    let symbol = q
        .get("symbol")
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty());
    Json(crate::rules::packs::build_packs(symbol))
}

/// AI Multi-Candidate Strategy Discovery: generates diverse setups for a plain-English
/// goal, replays every candidate on live broker bars, and ranks them by out-of-sample durability.
async fn discover_ai_strategies(
    State(st): State<AppState>,
    Json(req): Json<crate::rules::ai_discover::DiscoverRequest>,
) -> Response {
    match st.engine.discover_strategies(&req, 1_500).await {
        Ok(resp) => Json(resp).into_response(),
        Err(e) => err(e),
    }
}

async fn test_ai_provider(
    Json(cfg): Json<crate::ai_provider::AiProviderConfig>,
) -> Json<crate::ai_provider::AiTestResponse> {
    Json(crate::ai_provider::test_connection(&cfg).await)
}

async fn ai_model_catalog() -> Json<serde_json::Value> {
    Json(crate::ai_provider::model_catalog())
}

#[derive(Deserialize)]
#[serde(default)]
struct PinePortfolioRequest {
    source: String,
    series: Vec<talyon_pine::portfolio::SymbolSeries>,
    inputs: std::collections::BTreeMap<String, serde_json::Value>,
    config: Option<talyon_pine::broker::StrategyConfig>,
    initial_capital: Option<f64>,
    mode: Option<talyon_pine::broker::ExecutionMode>,
}

impl Default for PinePortfolioRequest {
    fn default() -> Self {
        Self {
            source: String::new(),
            series: Vec::new(),
            inputs: std::collections::BTreeMap::new(),
            config: None,
            initial_capital: None,
            mode: None,
        }
    }
}

async fn portfolio_pine(Json(req): Json<PinePortfolioRequest>) -> Response {
    static RUNNING: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let Ok(_turn) = RUNNING
        .get_or_init(|| tokio::sync::Semaphore::new(1))
        .acquire()
        .await
    else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "pine_unavailable"})),
        )
            .into_response();
    };
    let limits = talyon_pine::Limits::default();
    let mut cfg = req.config.unwrap_or_default();
    if let Some(c) = req.initial_capital {
        if c > 0.0 {
            cfg.initial_capital = c;
        }
    }
    if let Some(m) = req.mode {
        cfg.mode = m;
    }
    match tokio::task::spawn_blocking(move || {
        talyon_pine::portfolio::run_portfolio(&req.source, &req.series, &cfg, req.inputs, &limits)
    })
    .await
    {
        Ok(Ok(report)) => Json(report).into_response(),
        Ok(Err(msg)) => (StatusCode::BAD_REQUEST, Json(json!({"error": msg}))).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "pine_portfolio_failed"})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
#[serde(default)]
struct PineWalkForwardRequest {
    source: String,
    symbol: String,
    tf: String,
    bars: Vec<talyon_pine::Bar>,
    inputs: std::collections::BTreeMap<String, serde_json::Value>,
    config: Option<talyon_pine::broker::StrategyConfig>,
    initial_capital: Option<f64>,
    mode: Option<talyon_pine::broker::ExecutionMode>,
    num_folds: usize,
}

impl Default for PineWalkForwardRequest {
    fn default() -> Self {
        Self {
            source: String::new(),
            symbol: "XAUUSD".into(),
            tf: "H1".into(),
            bars: Vec::new(),
            inputs: std::collections::BTreeMap::new(),
            config: None,
            initial_capital: None,
            mode: None,
            num_folds: 4,
        }
    }
}

async fn walkforward_pine(Json(req): Json<PineWalkForwardRequest>) -> Response {
    static RUNNING: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let Ok(_turn) = RUNNING
        .get_or_init(|| tokio::sync::Semaphore::new(1))
        .acquire()
        .await
    else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "pine_unavailable"})),
        )
            .into_response();
    };
    let limits = talyon_pine::Limits::default();
    let mut cfg = req.config.unwrap_or_default();
    if let Some(c) = req.initial_capital {
        if c > 0.0 {
            cfg.initial_capital = c;
        }
    }
    if let Some(m) = req.mode {
        cfg.mode = m;
    }
    match tokio::task::spawn_blocking(move || {
        talyon_pine::portfolio::rolling_walk_forward(
            &req.source,
            &req.symbol,
            &req.tf,
            &req.bars,
            &cfg,
            req.inputs,
            req.num_folds,
            &limits,
        )
    })
    .await
    {
        Ok(Ok(report)) => Json(report).into_response(),
        Ok(Err(msg)) => (StatusCode::BAD_REQUEST, Json(json!({"error": msg}))).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "pine_walkforward_failed"})),
        )
            .into_response(),
    }
}

async fn studies_catalog() -> Json<serde_json::Value> {
    Json(json!({"studies": talyon_pine::ta::study_catalog()}))
}

#[derive(Deserialize)]
struct StudyComputeRequest {
    id: String,
    #[serde(default = "default_study_period")]
    period: usize,
    param2: Option<f64>,
    bars: Vec<talyon_pine::Bar>,
}
fn default_study_period() -> usize {
    14
}

async fn studies_compute(Json(req): Json<StudyComputeRequest>) -> Response {
    match talyon_pine::ta::compute_study(&req.bars, &req.id, req.period, req.param2) {
        Ok(res) => Json(res).into_response(),
        Err(msg) => (StatusCode::BAD_REQUEST, Json(json!({"error": msg}))).into_response(),
    }
}

/// `POST /scripts/run` {source, inputs, symbol, tf, bars}: the plots and
/// drawings the script makes, the inputs it declares, and any error with its
/// line. A script's own error is still a 200: `error` says what went wrong.
async fn run_script(Json(req): Json<crate::scripts::RunRequest>) -> Response {
    static RUNNING: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let Ok(_turn) = RUNNING
        .get_or_init(|| tokio::sync::Semaphore::new(SCRIPTS_AT_ONCE))
        .acquire()
        .await
    else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "scripts_unavailable"})),
        )
            .into_response();
    };
    let limits = crate::scripts::Limits::default();
    match tokio::task::spawn_blocking(move || crate::scripts::run_isolated(req, limits)).await {
        Ok(out) => Json(out).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "script_failed"})),
        )
            .into_response(),
    }
}

/// `GET /scripts/examples`: the scripts that ship with the app.
async fn script_examples() -> Json<serde_json::Value> {
    Json(json!({"examples": crate::scripts::examples()}))
}

async fn health(State(st): State<AppState>) -> Json<serde_json::Value> {
    let s = st.engine.status();
    Json(
        json!({"ok": true, "version": s.version, "engine_id": s.engine_id, "armed": s.armed, "lease": s.lease, "transport": s.transport, "transport_up": s.transport_up, "find_only": s.find_only}),
    )
}

/// Diagnostics (3.14): each recent order's time in queue, link check, send,
/// the broker's first answer and its final result, with a summary per stage.
async fn order_timings(State(st): State<AppState>) -> Json<serde_json::Value> {
    let orders = st.engine.order_timings();
    let summary = crate::transport::timing::summary(&orders);
    Json(json!({"transport": st.engine.status().transport, "orders": orders, "summary": summary}))
}

/// The broker's own book for the order-flow ladder: `{symbol, message, counts,
/// stale, error}`; `message` goes to a device session on the `broker_depth`
/// preset. 409 while the owner has it off.
async fn broker_depth(
    State(st): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let Some(symbol) = q
        .get("symbol")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && s.len() <= 32)
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "symbol_required"})),
        )
            .into_response();
    };
    match st.engine.broker_depth(symbol).await {
        Ok(v) => Json(v).into_response(),
        Err(crate::engine::EngineError::Invalid(e)) if e == "broker_depth_off" => {
            (StatusCode::CONFLICT, Json(json!({"error": e}))).into_response()
        }
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn state_handler(State(st): State<AppState>) -> Json<crate::engine::StateResponse> {
    Json(st.engine.state())
}

#[derive(Deserialize)]
struct BarsQuery {
    symbol: String,
    tf: String,
    #[serde(default = "default_count")]
    count: usize,
    before: Option<i64>,
    /// Only what the engine already holds, never a wait on the broker: the
    /// chart takes history from the brand's hub and the live end from here.
    #[serde(default)]
    stored: bool,
}

fn default_count() -> usize {
    500
}

async fn bars(State(st): State<AppState>, Query(q): Query<BarsQuery>) -> Response {
    // Sub-minute tick-aggregated timeframes (S5 / S15 / S30) via gd-studies.
    let tf_up = q.tf.trim().to_ascii_uppercase();
    if matches!(tf_up.as_str(), "S5" | "S15" | "S30") {
        let secs = match tf_up.as_str() {
            "S5" => 5,
            "S15" => 15,
            _ => 30,
        };
        let symbol = st.engine.broker_symbol(&q.symbol);
        st.engine.want_symbols(std::slice::from_ref(&symbol));
        return Json(
            st.engine
                .seconds_bars(&symbol, secs, q.count.clamp(1, 2000)),
        )
        .into_response();
    }
    let Some(tf) = Timeframe::parse(&q.tf) else {
        // Any other chart timeframe (M2, H6, W1, MN1, 90m, 2D …) is built from a stored one.
        let Some(frame) = crate::chart_frame::ChartFrame::parse(&q.tf) else {
            return err(EngineError::Invalid(format!("unknown timeframe {}", q.tf)));
        };
        let symbol = st.engine.broker_symbol(&q.symbol);
        st.engine.want_symbols(std::slice::from_ref(&symbol));
        return match st
            .engine
            .frame_bars(&symbol, &frame, q.count.clamp(1, 5000), q.before, q.stored)
            .await
        {
            Ok(b) => Json(b).into_response(),
            Err(e) => err(e),
        };
    };
    let symbol = st.engine.broker_symbol(&q.symbol);
    st.engine.want_symbols(std::slice::from_ref(&symbol));
    let count = q.count.clamp(1, 5000);
    if q.stored {
        return match st.engine.stored_bars(&symbol, tf, count, q.before) {
            Ok(b) => Json(b).into_response(),
            Err(e) => err(e),
        };
    }
    match st.engine.get_bars(&symbol, tf, count, q.before).await {
        Ok(b) => Json(b).into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct RangeQuery {
    from: Option<i64>,
    to: Option<i64>,
}

async fn deals(State(st): State<AppState>, Query(q): Query<RangeQuery>) -> Response {
    let now = crate::engine::now_ms() / 1000;
    let from = q.from.unwrap_or(now - 30 * 86_400);
    let to = q.to.unwrap_or(now + 60);
    match st.engine.transport.deals(from, to).await {
        Ok(d) => {
            st.engine.note_stop_fills(&d);
            Json(d).into_response()
        }
        Err(e) => err(EngineError::Transport(e)),
    }
}

async fn events(
    State(st): State<AppState>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let rx = st.engine.subscribe();
    let initial = Event::Snapshot(st.engine.snapshot().unwrap_or_default());
    // A client that connects after the desk undid a connection switch still
    // hears about it: the engine restarted, so the original event is gone.
    let notice = st
        .engine
        .transport_notice()
        .map(|message| Ok::<Event, ()>(Event::Warning { message }));
    let head = tokio_stream::iter(std::iter::once(Ok::<Event, ()>(initial)).chain(notice));
    let live = BroadcastStream::new(rx).filter_map(|r| r.ok().map(Ok::<Event, ()>));
    let stream = head.chain(live).map(|e| {
        let ev = e.unwrap();
        let name = match &ev {
            Event::Tick(_) => "tick",
            Event::Bar { .. } => "bar",
            Event::Snapshot(_) => "snapshot",
            Event::Mutation { .. } => "mutation",
            Event::Lease { .. } => "lease",
            Event::Warning { .. } => "warning",
            Event::Markup { .. } => "markup",
            Event::Transport { .. } => "transport",
            Event::Alert { .. } => "alert",
            Event::PriceAlert { .. } => "price_alert",
            Event::PositionOpened { .. } => "position_opened",
            Event::PositionClosed { .. } => "position_closed",
            Event::SignalQueued { .. } => "signal_queued",
            Event::SignalPlaced { .. } => "signal_placed",
            Event::SignalSent { .. } => "signal_sent",
            Event::SignalManaged { .. } => "signal_managed",
            Event::SignalWithdrawn { .. } => "signal_withdrawn",
            Event::StrategyAlert { .. } => "strategy_alert",
            Event::NewsReleased { .. } => "news_released",
            Event::SmartAlert { .. } => "smart_alert",
            Event::ReversalGuard { .. } => "reversal_guard",
        };
        Ok(SseEvent::default()
            .event(name)
            .data(serde_json::to_string(&ev).unwrap_or_default()))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn mutate(State(st): State<AppState>, Json(req): Json<MutateRequest>) -> Response {
    match st.engine.mutate(req).await {
        Ok(r) => Json(r).into_response(),
        Err(EngineError::RiskCap) => (
            StatusCode::CONFLICT,
            Json(json!({"error": "risk_cap_exceeded", "detail": st.engine.risk_cap_detail()})),
        )
            .into_response(),
        Err(e) => err(e),
    }
}

async fn one_click(State(st): State<AppState>, Json(req): Json<MutateRequest>) -> Response {
    match st.engine.one_click(req).await {
        Ok(r) => Json(r).into_response(),
        Err(EngineError::RiskCap) => (
            StatusCode::CONFLICT,
            Json(json!({"error": "risk_cap_exceeded", "detail": st.engine.risk_cap_detail()})),
        )
            .into_response(),
        Err(e) => err(e),
    }
}

/// A message from the ingest. This is the webhook: the Telegram client calls
/// it, the engine decides what the message means, and the answer says what was
/// done — queued, placed, a change to a basket, or nothing and why.
async fn signal_inbound(
    State(st): State<AppState>,
    Json(msg): Json<gd_signals::inbox::Inbound>,
) -> Response {
    Json(st.engine.on_signal(msg).await).into_response()
}

/// What is waiting, what is on, and how each channel is set.
async fn signals(State(st): State<AppState>) -> Response {
    let store = st.engine.signals.lock().unwrap();
    let channels = st.engine.settings().signal_channels.clone();
    Json(json!({
        "pending": store.pending.iter().filter(|p| p.decided.is_none()).collect::<Vec<_>>(),
        "baskets": store.open_baskets().collect::<Vec<_>>(),
        "channels": channels,
    }))
    .into_response()
}

async fn signal_history(State(st): State<AppState>) -> Response {
    match st
        .engine
        .ledger
        .signal_history(&st.engine.signal_account(), 100)
    {
        Ok(rows) => Json(rows).into_response(),
        Err(e) => err(EngineError::Ledger(e)),
    }
}
/// What is coming, what was expected, and how far reality missed.
///
/// The engine's one calendar (see `calendar_feed`): its own fetch of the
/// weekly feed, or the `RISK_EVENTS_FILE` while that is current. The answer
/// always says how old the data is and whether the last attempt to refresh
/// it failed, so the app can say "Could not refresh news" rather than show
/// an empty week.
async fn calendar(State(st): State<AppState>) -> Response {
    let now = crate::engine::now_ms() / 1000;
    let snap = st.engine.news.snapshot();
    let policy = st.engine.settings().news_blackout.clone();
    let cal = snap.calendar.clone().unwrap_or_default();
    let mut answer = snap.json(now);
    answer["path"] = json!(snap.path);
    answer["error"] = json!(snap.last_error);
    answer["blackout"] = json!(cal.blackout(&policy, now));
    // Per traded symbol: an index only counts its own currencies' releases.
    answer["blackout_by_symbol"] = st
        .engine
        .settings()
        .symbols
        .iter()
        .map(|s| (s.clone(), json!(cal.blackout_for(&policy, now, s))))
        .collect::<serde_json::Map<String, serde_json::Value>>()
        .into();
    answer["blackout_enabled"] = json!(policy.enabled);
    Json(answer).into_response()
}

/// Why a channel is or is not trading on its own.
///
/// The auto-cull can quietly drop a channel from Auto to Notify, and a silent
/// downgrade is indistinguishable from a bug -- so the verdict and its reason
/// are readable, not just logged.
/// Accept or refuse the quality gate's suggestion for one channel.
///
/// A dedicated endpoint rather than a settings round-trip: the app does not
/// model every field of the engine's settings, and PUTting back what it does
/// understand would quietly drop the rest.
async fn decide_hold(State(st): State<AppState>, Json(body): Json<serde_json::Value>) -> Response {
    let Some(id) = body.get("channel_id").and_then(|v| v.as_i64()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "channel_id is required"})),
        )
            .into_response();
    };
    let hold = body.get("hold").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut s = st.engine.settings();
    s.auto_cull.approved_holds.retain(|x| *x != id);
    s.auto_cull.dismissed_holds.retain(|x| *x != id);
    if hold {
        s.auto_cull.approved_holds.push(id);
    } else {
        s.auto_cull.dismissed_holds.push(id);
    }
    if let Err(e) = st.engine.update_settings(s) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response();
    }
    standings(State(st)).await
}

/// "Stop copying at a loss", every channel: its setting, its count since it
/// was set, and whether copying has stopped (signals::copy_stop).
async fn copy_stops(State(st): State<AppState>) -> Response {
    Json(json!({ "channels": st.engine.copy_stop_status() })).into_response()
}

/// Set one channel's copy stop; a fresh count starts from now.
async fn set_copy_stop(
    State(st): State<AppState>,
    Path(channel): Path<i64>,
    Json(body): Json<crate::signals::copy_stop::CopyStop>,
) -> Response {
    match st.engine.set_copy_stop(channel, body).await {
        Ok(rows) => Json(json!({ "channels": rows })).into_response(),
        Err(e) => err(e),
    }
}

/// "Copy again": copy the channel again, on a fresh count from now.
async fn reset_copy_stop(State(st): State<AppState>, Path(channel): Path<i64>) -> Response {
    match st.engine.reset_copy_stop(channel).await {
        Ok(rows) => Json(json!({ "channels": rows })).into_response(),
        Err(e) => err(e),
    }
}

async fn standings(State(st): State<AppState>) -> Response {
    let held = st.engine.channel_standings.read().unwrap().clone();
    let policy = st.engine.settings().auto_cull;
    let rows: Vec<serde_json::Value> = st
        .engine
        .settings()
        .signal_channels
        .iter()
        .map(|c| {
            let verdict = held.get(&c.id);
            let effective = st.engine.effective_channel_mode(c);
            serde_json::json!({
                "id": c.id,
                "name": c.name,
                "configured_mode": c.mode,
                "effective_mode": effective,
                // `held` is what is actually happening; `hold_suggested` is the
                // gate's opinion the owner has not answered yet. Reporting only
                // the opinion is what let the app claim a channel was held when
                // it was still trading.
                "held": effective != c.mode,
                "hold_suggested": verdict.is_some_and(|v| v.reason().is_some()),
                "hold_approved": policy.approved_holds.contains(&c.id),
                "hold_dismissed": policy.dismissed_holds.contains(&c.id),
                "reason": verdict.and_then(|v| v.reason()),
            })
        })
        .collect();
    Json(serde_json::json!({
        "policy_enabled": policy.enabled,
        "ask_first": policy.ask_first,
        "channels": rows,
    }))
    .into_response()
}

async fn performance(
    State(st): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let days = q
        .get("days")
        .and_then(|n| n.parse::<i64>().ok())
        .unwrap_or(30);
    match st.engine.channel_scores(days).await {
        Ok(scores) => Json(scores).into_response(),
        Err(e) => err(e),
    }
}
async fn portfolio_replay(Json(request): Json<serde_json::Value>) -> Response {
    static RESEARCH: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
    let permit = match RESEARCH
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(1)))
        .clone()
        .try_acquire_owned()
    {
        Ok(p) => p,
        Err(_) => return (
            StatusCode::CONFLICT,
            Json(json!({"error":"research_busy","detail":"One native replay is already running"})),
        )
            .into_response(),
    };
    match tokio::task::spawn_blocking(move || {
        let _permit = permit;
        crate::research::report(request)
    })
    .await
    {
        Ok(Ok(report)) => Json(report).into_response(),
        Ok(Err(e)) => err(EngineError::Invalid(e)),
        Err(_) => err(EngineError::Invalid("research worker failed".into())),
    }
}
async fn telegram_status(State(st): State<AppState>) -> Json<crate::telegram::Status> {
    Json(st.telegram.status())
}
async fn telegram_action(
    State(st): State<AppState>,
    Json(action): Json<crate::telegram::Action>,
) -> Response {
    // Native login must never be exposed on a tokenless engine API.
    if st.token.is_empty() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error":"configure an engine token before native Telegram"})),
        )
            .into_response();
    }
    match st.telegram.action(action) {
        Ok(()) => Json(st.telegram.status()).into_response(),
        Err(e) => err(EngineError::Invalid(e)),
    }
}

/// Approve a waiting signal, optionally with the owner's own numbers.
///
/// An empty body approves what the channel said. A body approves the same
/// message read with the entries, stop, targets or size the owner chose, which
/// the engine works out again rather than taking as given.
async fn approve_signal(
    State(st): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<crate::signals::engine_ops::Edit>>,
) -> Response {
    let edit = body.map(|Json(e)| e);
    match st.engine.approve_signal(&id, edit).await {
        // What was placed, in the words the phone's notification uses; an
        // older app reads only `ok`. `status` is "awaiting" when a leg went
        // and the broker's answer is still to come: sent, not failed, and
        // the rest of the signal follows once it confirms.
        Ok(placed) => {
            let (title, summary, symbol) = st.engine.signal_words(&id, &placed).unwrap_or_default();
            let status = if placed.awaiting {
                "awaiting"
            } else {
                "placed"
            };
            Json(json!({"ok": true, "basket": placed.basket, "status": status, "title": title, "summary": summary, "symbol": symbol})).into_response()
        }
        Err(e) => err(e),
    }
}

/// How near each watched strategy is to its setup (the strategy watch widget). Reads only.
async fn strategy_watch(State(st): State<AppState>) -> Response {
    Json(st.engine.strategy_watch()).into_response()
}

async fn strategy_alerts(State(st): State<AppState>) -> Response {
    Json(st.engine.strategy_alerts()).into_response()
}

/// "Place this trade" on an Alert-mode strategy's setup. The answer is the
/// broker's, as for any order: `ok` only when the broker took it.
async fn place_strategy_alert(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    match st.engine.place_strategy_alert(&id).await {
        Ok(r) => Json(r).into_response(),
        Err(EngineError::RiskCap) => (
            StatusCode::CONFLICT,
            Json(json!({"error": "risk_cap_exceeded", "detail": st.engine.risk_cap_detail()})),
        )
            .into_response(),
        Err(e) => err(e),
    }
}

async fn dismiss_strategy_alert(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    Json(json!({"ok": st.engine.dismiss_strategy_alert(&id)})).into_response()
}

async fn reject_signal(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    st.engine.reject_signal(&id).await;
    Json(json!({"ok": true})).into_response()
}

/// The connection as it may be shown or stored: the broker password and the
/// bridge token stay with the transport that was built from them.
pub fn without_secrets(t: &crate::settings::TransportConfig) -> crate::settings::TransportConfig {
    use crate::settings::TransportConfig::*;
    match t.clone() {
        Bridge { url, .. } => Bridge {
            url,
            token: String::new(),
        },
        Mt5Native {
            address,
            login,
            client_build,
            login_profile_path,
            server,
            ..
        } => Mt5Native {
            address,
            login,
            password: String::new(),
            client_build,
            login_profile_path,
            server,
        },
        WebTerm { login, server, .. } => WebTerm {
            login,
            password: String::new(),
            server,
        },
        Sim => Sim,
    }
}

/// The rulebook as the app shows it: each rule with its fixed sentence and when its free day
/// ends, and each waiting change with what the rule will say once it applies. A chained
/// rule also carries each link's own line (`links`) and where it stands today (`progress`:
/// links fired, when, and when it starts over at the next trading day).
fn rulebook_view(engine: &Engine, book: crate::rulebook::Book) -> Json<serde_json::Value> {
    let now = crate::engine::now_ms();
    let resets_ms = (now / 86_400_000 + 1) * 86_400_000;
    let rules: Vec<serde_json::Value> = book.rules.iter().map(|r| {
        let progress = (!r.then.is_empty()).then(|| {
            let p = engine.rule_chain_progress(&r.id);
            json!({ "fired": p.fired_ms.len(), "fired_ms": p.fired_ms, "resets_ms": resets_ms })
        });
        json!({
            "rule": r, "text": crate::rulebook::describe(r), "free_until_ms": r.since_ms + crate::rulebook::SETTLE_MS,
            "links": crate::rulebook::describe_links(r), "progress": progress,
        })
    }).collect();
    let pending: Vec<serde_json::Value> = book
        .pending
        .iter()
        .map(|c| {
            json!({
                "id": c.id, "requested_ms": c.requested_ms, "effective_ms": c.effective_ms,
                "to": c.to, "text": c.to.as_ref().map(crate::rulebook::describe),
                "links": c.to.as_ref().map(crate::rulebook::describe_links),
            })
        })
        .collect();
    Json(json!({ "rules": rules, "pending": pending, "now_ms": now }))
}

async fn get_rulebook(State(st): State<AppState>) -> Json<serde_json::Value> {
    rulebook_view(&st.engine, st.engine.rulebook())
}

#[derive(serde::Deserialize)]
struct RuleStatusBody {
    symbol: String,
    side: String,
    #[serde(default)]
    lots: f64,
    #[serde(default)]
    sl: f64,
    #[serde(default)]
    tp: f64,
}

/// Where the owner's rules stand for an order not yet placed. Read-only.
async fn rulebook_status(
    State(st): State<AppState>,
    Json(b): Json<RuleStatusBody>,
) -> Json<serde_json::Value> {
    let buy = !b.side.eq_ignore_ascii_case("sell");
    Json(json!({ "lines": st.engine.rule_status(&b.symbol, buy, b.lots, b.sl, b.tp, true) }))
}

#[derive(Deserialize)]
struct RuleAdviceBody {
    symbol: String,
    side: String,
    lots: f64,
    /// How far away the stop is, in price. 0: none.
    #[serde(default)]
    stop: f64,
}

/// The adviser's answer on the owner's saved rules for a trade not placed yet. Read-only.
async fn rulebook_advice(
    State(st): State<AppState>,
    Json(b): Json<RuleAdviceBody>,
) -> Json<crate::adviser::Decision> {
    Json(st.engine.rule_advice(
        &b.symbol,
        !b.side.eq_ignore_ascii_case("sell"),
        b.lots,
        b.stop,
    ))
}

async fn add_rule(State(st): State<AppState>, Json(rule): Json<crate::rulebook::Rule>) -> Response {
    match st.engine.rulebook_add(rule) {
        Ok(b) => rulebook_view(&st.engine, b).into_response(),
        Err(e) => err(e),
    }
}

/// A rule the owner set on another device: it keeps the age it has there.
async fn adopt_rule(
    State(st): State<AppState>,
    Json(rule): Json<crate::rulebook::Rule>,
) -> Response {
    match st.engine.rulebook_adopt(rule) {
        Ok(b) => rulebook_view(&st.engine, b).into_response(),
        Err(e) => err(e),
    }
}

/// A change already waiting on another device: its wait goes on here, not from the start.
async fn adopt_rule_change(
    State(st): State<AppState>,
    Json(change): Json<crate::rulebook::Change>,
) -> Response {
    match st.engine.rulebook_adopt_change(change) {
        Ok(b) => rulebook_view(&st.engine, b).into_response(),
        Err(e) => err(e),
    }
}

async fn change_rule(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(rule): Json<crate::rulebook::Rule>,
) -> Response {
    match st.engine.rulebook_change(&id, rule) {
        Ok(b) => rulebook_view(&st.engine, b).into_response(),
        Err(e) => err(e),
    }
}

async fn remove_rule(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    match st.engine.rulebook_remove(&id) {
        Ok(b) => rulebook_view(&st.engine, b).into_response(),
        Err(e) => err(e),
    }
}

async fn cancel_rule_change(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    match st.engine.rulebook_cancel(&id) {
        Ok(b) => rulebook_view(&st.engine, b).into_response(),
        Err(e) => err(e),
    }
}

#[derive(serde::Deserialize)]
struct RulesText {
    text: String,
}

/// Rules written in plain English, read into general rules with their fixed read-back.
/// Saves nothing: the app shows what was read and the owner adds the ones they confirm.
async fn read_rulebook(Json(body): Json<RulesText>) -> Json<crate::rules_english::BookReading> {
    let text: String = body.text.chars().take(2_000).collect();
    Json(crate::rules_english::read_book(&text))
}

/// A typed or spoken request read into one app action by keywords (T8a). Saves and sends nothing:
/// the app shows what it will do, and anything with money waits for the user's one tap.
async fn read_assistant(Json(body): Json<AssistantText>) -> Json<crate::assistant::Reading> {
    let text: String = body.text.chars().take(500).collect();
    Json(crate::assistant::read_request_with(&text, body.context))
}

#[derive(serde::Deserialize)]
struct AssistantText {
    text: String,
    #[serde(default)]
    context: Option<crate::assistant::PendingAction>,
}

#[derive(serde::Deserialize)]
struct ClarifyBody {
    sentence: String,
    #[serde(default)]
    answers: crate::clarify::Answers,
}

/// The next follow-up question for a rule sentence, or its read-back to confirm (see `clarify`).
/// Saves nothing: the owner's tap on "Add this rule" is the only thing that saves.
async fn clarify_rulebook(Json(body): Json<ClarifyBody>) -> Json<crate::clarify::Step> {
    let sentence: String = body.sentence.chars().take(2_000).collect();
    Json(crate::clarify::rule_step(&sentence, &body.answers))
}

async fn get_settings(State(st): State<AppState>) -> Json<Settings> {
    let mut s = st.engine.settings();
    s.transport = without_secrets(&s.transport);
    Json(s)
}

/// The transport is not a setting a client can change here: the running one is
/// kept. A client that only knows the bridge's shape sends `{"kind":"web_term",
/// "url":""}` back for a web-terminal engine, which must not fail the save.
async fn put_settings(
    State(st): State<AppState>,
    Json(mut body): Json<serde_json::Value>,
) -> Response {
    let mut groups_given = false;
    if let Some(o) = body.as_object_mut() {
        o.remove("transport");
        groups_given = o.contains_key("trade_groups");
    }
    let mut s: Settings = match serde_json::from_value(body) {
        Ok(s) => s,
        Err(e) => return err(EngineError::Invalid(format!("settings: {e}"))),
    };
    s.transport = without_secrets(&st.engine.settings().transport);
    // An app from before merged trades must not split them by saving.
    if !groups_given {
        s.trade_groups = st.engine.settings().trade_groups;
    }
    if let Err(e) = s.validate() {
        return err(EngineError::Invalid(e));
    }
    for c in &s.signal_channels {
        if let Err(e) = c.validate_entry_rules() {
            return err(EngineError::Invalid(format!("channel {}: {e}", c.name)));
        }
    }
    let added: Vec<String> = s
        .symbols
        .iter()
        .filter(|symbol| !st.engine.settings().symbols.contains(symbol))
        .cloned()
        .collect();
    if !added.is_empty() {
        if let Err(e) = st.engine.transport.resubscribe(&added).await {
            return err(EngineError::Transport(e));
        }
    }
    match st.engine.update_settings(s) {
        Ok(()) => Json(st.engine.settings()).into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct TradeGroupBody {
    tickets: Vec<i64>,
}
async fn merge_trades(State(st): State<AppState>, Json(b): Json<TradeGroupBody>) -> Response {
    match st.engine.merge_trades(&b.tickets) {
        Ok(g) => Json(json!({"trade_groups": g})).into_response(),
        Err(e) => err(e),
    }
}
async fn split_trades(State(st): State<AppState>, Json(b): Json<TradeGroupBody>) -> Response {
    match st.engine.split_trades(&b.tickets) {
        Ok(g) => Json(json!({"trade_groups": g})).into_response(),
        Err(e) => err(e),
    }
}

async fn arm(State(st): State<AppState>, Json(ack): Json<ArmAck>) -> Response {
    match st.engine.arm(&ack) {
        Ok(s) => Json(s).into_response(),
        Err(e) => err(e),
    }
}

/// The phone's network changed: reconnect to the broker now.
async fn network_changed(State(st): State<AppState>) -> Response {
    st.engine.transport.reconnect().await;
    Json(serde_json::json!({"ok": true})).into_response()
}

async fn disarm(State(st): State<AppState>) -> Response {
    Json(st.engine.disarm("user")).into_response()
}

#[derive(Deserialize)]
struct MarkupQuery {
    symbol: String,
    tf: String,
    #[serde(default = "default_count")]
    bars: usize,
}

#[derive(Deserialize)]
struct WatchRequest {
    symbols: Vec<String>,
}

/// A chart on screen: stream these for the next minute. It asks again while open.
async fn watch(State(st): State<AppState>, Json(req): Json<WatchRequest>) -> Response {
    let symbols: Vec<String> = req
        .symbols
        .iter()
        .take(20)
        .map(|s| st.engine.broker_symbol(s))
        .collect();
    st.engine.want_symbols(&symbols);
    Json(json!({"streaming": st.engine.streamed_symbols()})).into_response()
}

/// What the chart is showing now, in plain words (crate::market_read): described, never predicted.
#[derive(Deserialize)]
struct DecisionQuery {
    symbol: String,
    #[serde(default = "default_decision_tf")]
    tf: String,
    #[serde(default)]
    orderflow: Option<f64>,
    #[serde(default)]
    macro_bias: Option<f64>,
    #[serde(default)]
    hour_expectancy_r: Option<f64>,
}

fn default_decision_tf() -> String {
    "H1".into()
}

/// Scored lean from the quote, candles, calendar, account day, and any order-flow or macro the caller passes.
/// It does not send an order.
async fn decision(State(st): State<AppState>, Query(q): Query<DecisionQuery>) -> Response {
    let Some(tf) = Timeframe::parse(&q.tf) else {
        return err(EngineError::Invalid(format!(
            "the decision runs on M1 to D1, not {}",
            q.tf
        )));
    };
    let symbol = st.engine.broker_symbol(&q.symbol);
    st.engine.want_symbols(std::slice::from_ref(&symbol));
    let extras = crate::decision::Extras {
        orderflow: q.orderflow,
        macro_bias: q.macro_bias,
        hour_expectancy_r: q.hour_expectancy_r,
        ..crate::decision::Extras::default()
    };
    match st.engine.decide(&symbol, tf, extras).await {
        Ok(d) => Json(d).into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct ReviewBody {
    #[serde(default)]
    replies: Vec<String>,
    /// When true, the gap controller fetches missing calendar, announcements and headlines itself.
    #[serde(default)]
    auto: bool,
    #[serde(default)]
    orderflow: Option<f64>,
    #[serde(default)]
    macro_bias: Option<f64>,
    #[serde(default)]
    hour_expectancy_r: Option<f64>,
}

/// The small on-device model reviews the lean and may ask for one more source.
/// `replies` are its earlier lines. With `auto`, the same loop runs without a model.
async fn decision_review(
    State(st): State<AppState>,
    Query(q): Query<DecisionQuery>,
    Json(b): Json<ReviewBody>,
) -> Response {
    let Some(tf) = Timeframe::parse(&q.tf) else {
        return err(EngineError::Invalid(format!(
            "the decision runs on M1 to D1, not {}",
            q.tf
        )));
    };
    let symbol = st.engine.broker_symbol(&q.symbol);
    st.engine.want_symbols(std::slice::from_ref(&symbol));
    let extras = crate::decision::Extras {
        orderflow: b.orderflow.or(q.orderflow),
        macro_bias: b.macro_bias.or(q.macro_bias),
        hour_expectancy_r: b.hour_expectancy_r.or(q.hour_expectancy_r),
        ..crate::decision::Extras::default()
    };
    match st
        .engine
        .review(&symbol, tf, extras, &b.replies, b.auto)
        .await
    {
        Ok(r) => Json(r).into_response(),
        Err(e) => err(e),
    }
}

/// Fit the trading decision model on this symbol's closed candles.
async fn train_trade_model(State(st): State<AppState>, Query(q): Query<DecisionQuery>) -> Response {
    let Some(tf) = Timeframe::parse(&q.tf) else {
        return err(EngineError::Invalid(format!(
            "the decision model trains on M1 to D1, not {}",
            q.tf
        )));
    };
    let symbol = st.engine.broker_symbol(&q.symbol);
    match st.engine.train_trade_model(&symbol, tf).await {
        Ok(m) => Json(json!({
            "model": "trade-softmax",
            "samples": m.samples,
            "holdout": m.holdout,
            "holdout_logloss": m.holdout_logloss,
            "baseline_logloss": m.baseline_logloss,
        }))
        .into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct LmTrainBody {
    #[serde(default)]
    text: String,
}

/// Train the dedicated trading language model. Optional `text` is added to the built-in trading lines.
async fn train_trade_lm(State(st): State<AppState>, Json(b): Json<LmTrainBody>) -> Response {
    match st.engine.train_trade_lm(&b.text) {
        Ok(lm) => Json(json!({
            "model": "trade-lm",
            "samples": lm.samples,
            "loss": lm.loss,
            "start_loss": lm.start_loss,
            "vocab": lm.vocab.len(),
        }))
        .into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct LmChatBody {
    prompt: String,
    #[serde(default)]
    context: String,
}

/// Chat directly with the locally-trained trading, company & futures LLM (`trade_lm.json`).
async fn chat_trade_lm(State(st): State<AppState>, Json(b): Json<LmChatBody>) -> Response {
    match st.engine.chat_trade_lm_with_context(&b.context, &b.prompt) {
        Ok((reply, vocab, loss)) => Json(json!({
            "model": "trade-lm-v5-int8-bpe",
            "reply": reply,
            "vocab": vocab,
            "loss": loss,
        }))
        .into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct ExitEvalBody {
    symbol: String,
    #[serde(default = "default_h1_tf")]
    tf: String,
    position: crate::nexus_exit::OpenPositionState,
}

fn default_h1_tf() -> String {
    "H1".into()
}

#[derive(Deserialize)]
struct RouteDecisionBody {
    symbol: String,
    #[serde(default = "default_h1_tf")]
    tf: String,
    #[serde(default)]
    context: crate::nexus_router::RouterContext,
    #[serde(default)]
    include_lm_summary: bool,
}

#[derive(Deserialize)]
struct DecideV9Body {
    symbol: String,
    #[serde(default = "default_h1_tf")]
    tf: String,
    #[serde(default)]
    track: Option<String>,
}

/// Score a market with the peer-reviewed Talyon Nexus v9.2 Standalone Edge model (intraday or daily).
async fn decide_nexus_v9(State(st): State<AppState>, Json(b): Json<DecideV9Body>) -> Response {
    let Some(tf) = Timeframe::parse(&b.tf) else {
        return err(EngineError::Invalid(format!("invalid timeframe {}", b.tf)));
    };
    let symbol = st.engine.broker_symbol(&b.symbol);
    match st.engine.decide_v9(&symbol, tf, b.track.as_deref()).await {
        Ok(dec) => Json(dec).into_response(),
        Err(e) => err(e),
    }
}

/// Unified Nexus-MoE Meta-Router: ONE System-1 AI front-door dynamically routing to verified specialists.
async fn route_nexus_moe_decision(
    State(st): State<AppState>,
    Json(b): Json<RouteDecisionBody>,
) -> Response {
    let Some(tf) = Timeframe::parse(&b.tf) else {
        return err(EngineError::Invalid(format!("invalid timeframe {}", b.tf)));
    };
    let symbol = st.engine.broker_symbol(&b.symbol);
    match st
        .engine
        .route_decision(&symbol, tf, b.context, b.include_lm_summary)
        .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(e),
    }
}

/// Ask Nexus v5 + AI Dynamic Exit Manager whether to hold, cut early, lock profit, take a partial, or trail a runner.
async fn evaluate_open_trade_exit(
    State(st): State<AppState>,
    Json(b): Json<ExitEvalBody>,
) -> Response {
    let Some(tf) = Timeframe::parse(&b.tf) else {
        return err(EngineError::Invalid(format!("invalid timeframe {}", b.tf)));
    };
    let symbol = st.engine.broker_symbol(&b.symbol);
    match st
        .engine
        .evaluate_open_trade_ai(&symbol, tf, &b.position)
        .await
    {
        Ok(dec) => Json(dec).into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct LiveResearchBody {
    symbol: String,
    #[serde(default)]
    question: Option<String>,
    #[serde(default)]
    fundamentals: Option<crate::live_research::CompanyFundamentals>,
}

/// Live free-data stock & stock-index futures quant forecast + TradeLM grounded analyst brief.
async fn analyze_live_research(
    State(st): State<AppState>,
    Json(b): Json<LiveResearchBody>,
) -> Response {
    match st
        .engine
        .analyze_live_research(&b.symbol, b.question.as_deref(), b.fundamentals.as_ref())
        .await
    {
        Ok(brief) => Json(brief).into_response(),
        Err(e) => err(e),
    }
}

/// Serve the latest 50-stock ChebyKAN cross-sectional alpha ranker report (`futures/cross_sectional_ranker.json`).
async fn get_cross_sectional_ranker() -> Response {
    let models_dir = crate::market_models::resolve_models_dir();
    let path = models_dir
        .join("futures")
        .join("cross_sectional_ranker.json");
    match std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
    {
        Some(mut v) => {
            if let Some(obj) = v.as_object_mut() {
                obj.insert("available".into(), json!(true));
            }
            Json(v).into_response()
        }
        None => Json(json!({
            "available": false,
            "reason": "cross_sectional_ranker.json not found in models/futures/"
        }))
        .into_response(),
    }
}

/// Return live rolling post-settlement drift-guard reports across all tracked symbols.
async fn get_drift_guard_status(State(st): State<AppState>) -> Response {
    Json(json!({ "guards": st.engine.drift_status_all() })).into_response()
}

#[derive(Deserialize)]
struct DriftRecordBody {
    symbol: String,
    realized_r: f64,
}

/// Record a settled live/paper trade R outcome into the symbol's rolling LiveDriftGuard.
async fn record_drift_guard_outcome(
    State(st): State<AppState>,
    Json(b): Json<DriftRecordBody>,
) -> Response {
    let report = st.engine.record_drift_outcome(&b.symbol, b.realized_r);
    Json(json!({
        "symbol": crate::portfolio_risk::canonical_symbol(&b.symbol),
        "report": report,
    }))
    .into_response()
}

fn load_aux_model_file(filename: &str) -> Option<crate::non_decision_ai::CompactMlpModel> {
    let models_dir = std::env::var("TALYON_MODELS_DIR")
        .or_else(|_| std::env::var("GD_MODELS_DIR"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("data/models"));
    std::fs::read_to_string(models_dir.join(filename))
        .or_else(|_| {
            std::fs::read_to_string(std::path::Path::new("web/public/models").join(filename))
        })
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}

#[derive(Deserialize)]
struct NonDecisionSuiteBody {
    #[serde(default)]
    macro_input: Option<crate::non_decision_ai::MacroRegimeInput>,
    #[serde(default)]
    tilt_input: Option<crate::non_decision_ai::TiltGuardInput>,
    #[serde(default)]
    tail_input: Option<crate::non_decision_ai::TailRiskInput>,
    #[serde(default)]
    exec_input: Option<crate::non_decision_ai::ExecCostInput>,
    #[serde(default)]
    headline: Option<String>,
}

/// Evaluate any subset of Talyon's 5 non-decision AI models in a single ultra-fast local call.
async fn evaluate_non_decision_suite(Json(b): Json<NonDecisionSuiteBody>) -> Response {
    let macro_out = b.macro_input.as_ref().map(|inp| {
        let m = load_aux_model_file("macro_regime.json");
        crate::non_decision_ai::evaluate_macro_regime(m.as_ref(), inp)
    });
    let tilt_out = b.tilt_input.as_ref().map(|inp| {
        let m = load_aux_model_file("tilt_guard.json");
        crate::non_decision_ai::evaluate_tilt_guard(m.as_ref(), inp)
    });
    let tail_out = b.tail_input.as_ref().map(|inp| {
        let m = load_aux_model_file("tail_risk.json");
        crate::non_decision_ai::evaluate_tail_risk(m.as_ref(), inp)
    });
    let exec_out = b.exec_input.as_ref().map(|inp| {
        let m = load_aux_model_file("exec_cost.json");
        crate::non_decision_ai::evaluate_exec_cost(m.as_ref(), inp)
    });
    let news_out = b.headline.as_deref().map(|h| {
        let m = load_aux_model_file("news_pulse.json");
        crate::non_decision_ai::score_news_pulse(m.as_ref(), h)
    });
    Json(json!({
        "macro_regime": macro_out,
        "tilt_guard": tilt_out,
        "tail_risk": tail_out,
        "exec_cost": exec_out,
        "news_pulse": news_out,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct NewsScoreBody {
    headline: String,
}

async fn score_news_headline(Json(b): Json<NewsScoreBody>) -> Response {
    let m = load_aux_model_file("news_pulse.json");
    Json(crate::non_decision_ai::score_news_pulse(
        m.as_ref(),
        &b.headline,
    ))
    .into_response()
}

async fn evaluate_trader_tilt(Json(inp): Json<crate::non_decision_ai::TiltGuardInput>) -> Response {
    let m = load_aux_model_file("tilt_guard.json");
    Json(crate::non_decision_ai::evaluate_tilt_guard(
        m.as_ref(),
        &inp,
    ))
    .into_response()
}

#[derive(Deserialize)]
struct PortfolioAllocBody {
    equity: f64,
    symbol: String,
    is_long: bool,
    base_risk_pct: f64,
    #[serde(default = "default_one_f64")]
    forecast_vol_ratio: f64,
    #[serde(default)]
    open_legs: Vec<crate::portfolio_risk::OpenRiskLeg>,
    #[serde(default)]
    lots: f64,
    #[serde(default = "default_lot_step_api")]
    lot_step: f64,
}

fn default_one_f64() -> f64 {
    1.0
}
fn default_lot_step_api() -> f64 {
    0.01
}

/// Correlation- & volatility-targeted portfolio risk sizing + auto-tiered hybrid exit recommendation.
async fn allocate_portfolio_risk(Json(b): Json<PortfolioAllocBody>) -> Response {
    let alloc = crate::portfolio_risk::PortfolioRiskAllocator::for_account_equity(b.equity);
    let risk = alloc.allocate_risk_pct(
        &b.open_legs,
        &b.symbol,
        b.is_long,
        b.base_risk_pct,
        b.forecast_vol_ratio,
    );
    let exit_mode =
        crate::portfolio_risk::select_hybrid_exit_mode(b.equity, b.lots, b.lot_step, &b.symbol);
    Json(json!({
        "allocation": risk,
        "recommended_exit_mode": exit_mode,
    }))
    .into_response()
}

/// Safe masked view of Brand-Managed + User BYOK market-data provider keys and free signup links.
async fn get_provider_keys_status(State(st): State<AppState>) -> Response {
    let cfg = st.engine.settings().data_providers;
    Json(json!({
        "brand_id": cfg.brand_id,
        "prefer_brand_over_byok": cfg.prefer_brand_over_byok,
        "providers": cfg.status_views(),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct UpdateProviderKeysBody {
    #[serde(default)]
    brand_id: Option<String>,
    #[serde(default)]
    prefer_brand_over_byok: Option<bool>,
    #[serde(default)]
    brand_keys: Option<std::collections::HashMap<String, String>>,
    #[serde(default)]
    byok_keys: Option<std::collections::HashMap<String, String>>,
}

/// Configure User BYOK keys or White-Label Brand keys (empty string value clears a key).
async fn update_provider_keys(
    State(st): State<AppState>,
    Json(b): Json<UpdateProviderKeysBody>,
) -> Response {
    match st.engine.update_provider_keys(
        b.brand_id,
        b.prefer_brand_over_byok,
        b.brand_keys,
        b.byok_keys,
    ) {
        Ok(providers) => Json(json!({ "providers": providers })).into_response(),
        Err(e) => err(e),
    }
}

async fn market_read(State(st): State<AppState>, Query(q): Query<MarkupQuery>) -> Response {
    let Some(tf) = Timeframe::parse(&q.tf) else {
        return err(EngineError::Invalid(format!(
            "the market reader runs on M1 to D1, not {}",
            q.tf
        )));
    };
    let symbol = st.engine.broker_symbol(&q.symbol);
    st.engine.want_symbols(std::slice::from_ref(&symbol));
    match st.engine.market_read(&symbol, tf).await {
        Ok(r) => Json(r).into_response(),
        Err(e) => err(e),
    }
}

async fn markup(State(st): State<AppState>, Query(q): Query<MarkupQuery>) -> Response {
    let Some(tf) = Timeframe::parse(&q.tf) else {
        let Some(frame) = crate::chart_frame::ChartFrame::parse(&q.tf) else {
            return err(EngineError::Invalid(format!("unknown timeframe {}", q.tf)));
        };
        let symbol = st.engine.broker_symbol(&q.symbol);
        st.engine.want_symbols(std::slice::from_ref(&symbol));
        return match st
            .engine
            .frame_markup(&symbol, &frame, q.bars.clamp(50, 5000))
            .await
        {
            Ok(m) => Json(m).into_response(),
            Err(e) => err(e),
        };
    };
    let symbol = st.engine.broker_symbol(&q.symbol);
    st.engine.want_symbols(std::slice::from_ref(&symbol));
    match st.engine.markup(&symbol, tf, q.bars.clamp(50, 5000)).await {
        Ok(m) => Json(m).into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct SymbolQuery {
    symbol: Option<String>,
}

async fn get_drawings(State(st): State<AppState>, Query(q): Query<SymbolQuery>) -> Response {
    let symbol = q.symbol.unwrap_or_default().to_uppercase();
    match st.engine.ledger.drawings(&symbol) {
        Ok(d) => Json(d).into_response(),
        Err(e) => err(EngineError::Ledger(e)),
    }
}

fn price_alert_account(st: &AppState) -> Result<String, EngineError> {
    st.engine
        .snapshot()
        .filter(crate::supervision::transport::complete)
        .map(|snapshot| crate::supervision::transport::account_key(&snapshot))
        .ok_or_else(|| {
            EngineError::Invalid("Connect a broker account before managing price alerts".into())
        })
}

/// An alert as a form sends it: the shared rule, with the id, version and
/// times optional (the engine fills them in for a new one).
#[derive(Deserialize)]
struct PriceAlertBody {
    #[serde(default)]
    id: Option<String>,
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

fn alert_rule_from(
    body: PriceAlertBody,
    id: Option<&str>,
) -> Result<crate::alert_rules::AlertRule, EngineError> {
    let mut fields = body.rest;
    for derived in ["status", "fired_count", "last_fired_ms"] {
        fields.remove(derived);
    }
    let now = crate::engine::now_ms();
    fields.insert(
        "id".into(),
        json!(
            id.map(str::to_string)
                .or(body.id)
                .filter(|i| !i.trim().is_empty())
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
        ),
    );
    fields.entry("created_ms").or_insert(json!(now));
    fields.insert("updated_ms".into(), json!(now));
    let rule: crate::alert_rules::AlertRule =
        serde_json::from_value(serde_json::Value::Object(fields))
            .map_err(|e| EngineError::Invalid(format!("Invalid price alert: {e}")))?;
    rule.validate().map_err(EngineError::Invalid)?;
    Ok(rule)
}

async fn get_price_alerts(State(st): State<AppState>) -> Response {
    let account = match price_alert_account(&st) {
        Ok(account) => account,
        Err(error) => return err(error),
    };
    match st
        .engine
        .ledger
        .alert_rules(&account, crate::engine::now_ms())
    {
        Ok(alerts) => Json(alerts).into_response(),
        Err(error) => err(EngineError::Ledger(error)),
    }
}

fn on_this_broker(
    st: &AppState,
    rule: &mut crate::alert_rules::AlertRule,
) -> Result<(), EngineError> {
    let symbol = st.engine.broker_symbol(rule.symbol.trim());
    let snapshot = st.engine.snapshot();
    let specs = snapshot.as_ref().map(|s| &s.specs);
    if specs.is_some_and(|specs| specs.contains_key(&symbol)) {
        rule.symbol = symbol;
        return Ok(());
    }
    // Made on another broker or the website (`XAUUSD`) and this broker spells
    // it `XAUUSDm`: the same market, watched under this broker's name.
    let market = crate::alert_rules::canonical_symbol(&rule.symbol);
    let mut same: Vec<&String> = specs
        .into_iter()
        .flat_map(|s| s.keys())
        .filter(|k| crate::alert_rules::canonical_symbol(k) == market)
        .collect();
    same.sort_by_key(|k| k.len());
    match same.first() {
        Some(name) => {
            rule.symbol = (*name).clone();
            Ok(())
        }
        None => Err(EngineError::Invalid(
            "Choose a symbol available on this broker account".into(),
        )),
    }
}

async fn create_price_alert(
    State(st): State<AppState>,
    Json(body): Json<PriceAlertBody>,
) -> Response {
    let account = match price_alert_account(&st) {
        Ok(account) => account,
        Err(error) => return err(error),
    };
    let mut rule = match alert_rule_from(body, None) {
        Ok(rule) => rule,
        Err(error) => return err(error),
    };
    if let Err(error) = on_this_broker(&st, &mut rule) {
        return err(error);
    }
    match st.engine.ledger.create_alert_rule(&account, rule) {
        Ok(rule) => {
            st.engine.want_symbols(std::slice::from_ref(&rule.symbol));
            (StatusCode::CREATED, Json(rule)).into_response()
        }
        Err(rusqlite::Error::InvalidParameterName(message)) => err(EngineError::Invalid(message)),
        Err(error) => err(EngineError::Ledger(error)),
    }
}

/// Edit, pause, resume or move one alert.
async fn update_price_alert(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PriceAlertBody>,
) -> Response {
    let account = match price_alert_account(&st) {
        Ok(account) => account,
        Err(error) => return err(error),
    };
    let mut rule = match alert_rule_from(body, Some(&id)) {
        Ok(rule) => rule,
        Err(error) => return err(error),
    };
    if let Err(error) = on_this_broker(&st, &mut rule) {
        return err(error);
    }
    match st.engine.ledger.update_alert_rule(&account, rule) {
        Ok(Some(rule)) => {
            st.engine.want_symbols(std::slice::from_ref(&rule.symbol));
            Json(rule).into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({"error": "not_found"}))).into_response(),
        Err(rusqlite::Error::InvalidParameterName(message)) => err(EngineError::Invalid(message)),
        Err(error) => err(EngineError::Ledger(error)),
    }
}

/// The member's whole list from the hub replaces this account's copy.
/// Symbols this broker does not list are kept off (the hub still watches them).
async fn sync_price_alerts(
    State(st): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let account = match price_alert_account(&st) {
        Ok(account) => account,
        Err(error) => return err(error),
    };
    let Some(list) = body.get("alerts").and_then(|a| a.as_array()) else {
        return err(EngineError::Invalid("Send {\"alerts\": [...]}".into()));
    };
    if list.len() > 500 {
        return err(EngineError::Invalid("At most 500 price alerts".into()));
    }
    let mut rules = Vec::new();
    for value in list {
        let Ok(mut rule) = serde_json::from_value::<crate::alert_rules::AlertRule>(value.clone())
        else {
            continue;
        };
        if rule.validate().is_err() || on_this_broker(&st, &mut rule).is_err() {
            continue;
        }
        rules.push(rule);
    }
    match st.engine.ledger.replace_alert_rules(&account, &rules) {
        Ok(out) => {
            let symbols: Vec<String> = rules.iter().map(|r| r.symbol.clone()).collect();
            st.engine.want_symbols(&symbols);
            Json(json!({"kept": out.kept, "skipped": list.len() - out.kept, "local": out.local}))
                .into_response()
        }
        Err(error) => err(EngineError::Ledger(error)),
    }
}

async fn delete_price_alert(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    let account = match price_alert_account(&st) {
        Ok(account) => account,
        Err(error) => return err(error),
    };
    match st.engine.ledger.delete_alert_rule(&account, &id) {
        Ok(true) => Json(json!({"deleted": id})).into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({"error": "not_found"}))).into_response(),
        Err(error) => err(EngineError::Ledger(error)),
    }
}

async fn put_drawing(State(st): State<AppState>, Json(mut d): Json<Drawing>) -> Response {
    if d.id.is_empty() {
        d.id = uuid::Uuid::new_v4().to_string();
    }
    d.symbol = d.symbol.to_uppercase();
    d.updated_ms = crate::engine::now_ms();
    match st.engine.ledger.put_drawing(&d) {
        Ok(()) => Json(d).into_response(),
        Err(e) => err(EngineError::Ledger(e)),
    }
}

async fn delete_drawing(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    match st.engine.ledger.delete_drawing(&id) {
        Ok(true) => Json(json!({"deleted": id})).into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({"error": "not_found"}))).into_response(),
        Err(e) => err(EngineError::Ledger(e)),
    }
}

async fn get_labels(State(st): State<AppState>, Query(q): Query<SymbolQuery>) -> Response {
    match st.engine.ledger.labels(q.symbol.as_deref()) {
        Ok(l) => Json(l).into_response(),
        Err(e) => err(EngineError::Ledger(e)),
    }
}

async fn post_label(State(st): State<AppState>, Json(l): Json<Label>) -> Response {
    match st.engine.add_label(l) {
        Ok(l) => Json(l).into_response(),
        Err(e) => err(e),
    }
}

async fn get_ranker(State(st): State<AppState>) -> Json<crate::markup::Ranker> {
    Json(st.engine.ranker())
}

async fn train_ranker(State(st): State<AppState>) -> Response {
    match st.engine.train_ranker().await {
        Ok(r) => Json(r).into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct TrailingBody {
    enabled: bool,
}

async fn mobile_breakeven_status(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
) -> Json<serde_json::Value> {
    Json(json!({"rule": st.engine.mobile_breakeven_status(ticket)}))
}

/// Legacy switch: off is a per-trade trailing that never trails, on goes
/// back to the general setting. Both survive a restart now.
async fn set_trailing(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
    Json(b): Json<TrailingBody>,
) -> Response {
    let result = if b.enabled {
        st.engine.clear_trade_trailing(ticket).await
    } else {
        st.engine
            .set_trade_trailing(
                ticket,
                crate::rules::trailing::TradeTrailing {
                    enabled: false,
                    ..Default::default()
                },
            )
            .await
    };
    match result {
        Ok(status) => {
            st.engine.set_trailing(ticket, b.enabled);
            Json(json!({"ticket": ticket, "trailing": b.enabled, "trailing_off": st.engine.trailing_off(), "status": status})).into_response()
        }
        Err(e) => trailing_err(e),
    }
}

/// The per-trade trailing endpoints answer a refusal with the reason as the
/// error itself ("trailing_not_allowed: ...", "no_such_position").
fn trailing_err(e: EngineError) -> Response {
    match e {
        EngineError::Invalid(m) => {
            (StatusCode::BAD_REQUEST, Json(json!({"error": m}))).into_response()
        }
        other => err(other),
    }
}

/// One position's take-partial points (crate::partials), or null.
async fn get_trade_partials(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
) -> Json<Option<crate::partials::Plan>> {
    Json(st.engine.trade_partials(ticket))
}

async fn put_trade_partials(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
    Json(req): Json<crate::partials::Request>,
) -> Response {
    match st.engine.set_trade_partials(ticket, req).await {
        Ok(p) => Json(p).into_response(),
        Err(e) => err(e),
    }
}

async fn delete_trade_partials(State(st): State<AppState>, Path(ticket): Path<i64>) -> Response {
    match st.engine.clear_trade_partials(ticket).await {
        Ok(()) => Json(serde_json::json!({"ok": true})).into_response(),
        Err(e) => err(e),
    }
}

/// A pending order's take-partial points, as they will apply at its price, or null.
async fn get_order_partials(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
) -> Json<Option<crate::partials::Plan>> {
    Json(st.engine.order_partials(ticket))
}

async fn put_order_partials(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
    Json(req): Json<crate::partials::Request>,
) -> Response {
    match st.engine.set_order_partials(ticket, req).await {
        Ok(p) => Json(p).into_response(),
        Err(e) => err(e),
    }
}

async fn delete_order_partials(State(st): State<AppState>, Path(ticket): Path<i64>) -> Response {
    match st.engine.clear_order_partials(ticket).await {
        Ok(()) => Json(serde_json::json!({"ok": true})).into_response(),
        Err(e) => err(e),
    }
}

async fn get_trade_trailing(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
) -> Json<crate::engine::trade_management::TradeTrailingStatus> {
    Json(st.engine.trade_trailing_status(ticket))
}

async fn put_trade_trailing(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
    Json(rule): Json<crate::rules::trailing::TradeTrailing>,
) -> Response {
    match st.engine.set_trade_trailing(ticket, rule).await {
        Ok(status) => Json(status).into_response(),
        Err(e) => trailing_err(e),
    }
}

async fn delete_trade_trailing(State(st): State<AppState>, Path(ticket): Path<i64>) -> Response {
    match st.engine.clear_trade_trailing(ticket).await {
        Ok(status) => Json(status).into_response(),
        Err(e) => trailing_err(e),
    }
}

async fn get_trade_reversal_guard(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
) -> Json<crate::rules::reversal_guard::TradeReversalGuardStatus> {
    Json(st.engine.trade_reversal_guard_status(ticket))
}

async fn put_trade_reversal_guard(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
    Json(rule): Json<crate::rules::reversal_guard::ReversalGuardRule>,
) -> Response {
    match st.engine.set_trade_reversal_guard(ticket, rule).await {
        Ok(status) => Json(status).into_response(),
        Err(e) => trailing_err(e),
    }
}

async fn delete_trade_reversal_guard(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
) -> Response {
    match st.engine.clear_trade_reversal_guard(ticket).await {
        Ok(status) => Json(status).into_response(),
        Err(e) => trailing_err(e),
    }
}

/// One report from a client (the phone app): a crash, or an error it showed
/// the user. Kept as newline-delimited JSON next to the ledger so whoever runs
/// the engine can read what the phone hit without being handed the phone.
#[derive(serde::Deserialize, serde::Serialize)]
pub struct ClientLog {
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub time_ms: i64,
}

const LOG_MAX_BYTES: u64 = 2 * 1024 * 1024;

fn log_path(st: &AppState) -> Option<std::path::PathBuf> {
    st.data_dir.as_ref().map(|d| d.join("client.log"))
}

fn append_log(path: &std::path::Path, entry: &ClientLog) -> std::io::Result<()> {
    if std::fs::metadata(path)
        .map(|m| m.len() > LOG_MAX_BYTES)
        .unwrap_or(false)
    {
        let _ = std::fs::rename(path, path.with_extension("log.1"));
    }
    let line = serde_json::to_string(entry).unwrap_or_default();
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| writeln!(f, "{line}"))
}

/// The engine's own warnings and signal decisions go in the same log as the
/// app's reports, so Diagnostics shows why a phone's engine did something.
/// Filter and humanise engine `Event::Warning` messages before persisting them
/// to `client.log` (shown in Diagnostics). Returns `None` for benign transient
/// reconnect chatter or unsupported optional broker symbols.
fn classify_journal_warning(message: &str) -> Option<(&'static str, String)> {
    let m = message.trim();
    if m.is_empty()
        || m == "tick stream ended; reconnecting"
        || m == "tick stream is back"
        || (m.starts_with("tick stream unavailable:")
            && m.to_ascii_lowercase().contains("unknown symbol"))
    {
        return None;
    }
    // Normal broker two-step fill: MT5 acknowledges a market order with 10008
    // ("placed") milliseconds before the deal arrives and reconciles.
    if m.contains("accepted (10008) but not filled yet") {
        let ticket = m
            .split("market order ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .filter(|t| t.chars().all(|c| c.is_ascii_digit()) && !t.is_empty());
        let line = match ticket {
            Some(t) => format!("Market order #{t} accepted by broker; confirming fill."),
            None => "Market order accepted by broker; confirming fill.".into(),
        };
        return Some(("info", line));
    }
    if let Some(rest) = m.strip_prefix("tick stream unavailable:") {
        let detail = rest
            .trim()
            .strip_prefix("transport unavailable:")
            .unwrap_or(rest)
            .trim();
        return Some(("warn", format!("Live price feed reconnecting ({detail})")));
    }
    Some(("warn", m.to_string()))
}

async fn journal_engine_events(
    mut rx: tokio::sync::broadcast::Receiver<crate::engine::Event>,
    path: std::path::PathBuf,
) {
    use crate::engine::Event;
    let mut last_logged: Option<(String, String)> = None;
    loop {
        let (level, message) = match rx.recv().await {
            Ok(Event::Warning { message }) => {
                let Some((lvl, clean)) = classify_journal_warning(&message) else {
                    continue;
                };
                (lvl, clean)
            }
            Ok(Event::SignalManaged { channel, what, .. }) => {
                ("info", format!("{channel}: {what}"))
            }
            Ok(_) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        };
        let key = (level.to_string(), message.clone());
        if last_logged.as_ref() == Some(&key) {
            continue;
        }
        last_logged = Some(key);
        let entry = ClientLog {
            level: level.into(),
            message,
            detail: String::new(),
            client: "engine".into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
            time_ms: crate::engine::now_ms(),
        };
        let _ = append_log(&path, &entry);
    }
}

async fn post_log(State(st): State<AppState>, Json(mut entry): Json<ClientLog>) -> Response {
    let Some(path) = log_path(&st) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "logging_disabled"})),
        )
            .into_response();
    };
    if entry.time_ms == 0 {
        entry.time_ms = crate::engine::now_ms();
    }
    // A misbehaving client must not fill the disk: truncate fields, then rotate.
    entry.message.truncate(2_000);
    entry.detail.truncate(20_000);
    match append_log(&path, &entry) {
        Ok(()) => {
            tracing::warn!(client = %entry.client, level = %entry.level, "client: {}", entry.message);
            Json(json!({"logged": true})).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

/// The last `limit` reports, newest last — so the desk can read them back.
async fn get_log(
    State(st): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let Some(path) = log_path(&st) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "logging_disabled"})),
        )
            .into_response();
    };
    let limit: usize = q
        .get("limit")
        .and_then(|v| v.parse().ok())
        .unwrap_or(100)
        .min(1000);
    let body = std::fs::read_to_string(&path).unwrap_or_default();
    let lines: Vec<serde_json::Value> = body
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let start = lines.len().saturating_sub(limit);
    Json(json!(&lines[start..])).into_response()
}

/// The optional body of a backtest: commission and swap to use instead of
/// the market's defaults (`rules::backtest_costs::default_costs`).
#[derive(Deserialize, Default)]
struct BacktestBody {
    #[serde(default)]
    costs: Option<crate::rules::backtest_costs::Costs>,
    /// The money results' starting balance (0: 10,000) and compounding.
    #[serde(default, flatten)]
    money: crate::rules::backtest_money::MoneySettings,
}

/// Replay one strategy over stored bars: `?symbol=` and `?bars=` optional.
/// The body may be empty, `{}`, or `{"costs": {...}, "start_balance": 5000,
/// "compounding": true}`, each part optional.
async fn backtest(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
    body: axum::body::Bytes,
) -> Response {
    let symbol = q.get("symbol").cloned().unwrap_or_default();
    let bars: usize = q.get("bars").and_then(|v| v.parse().ok()).unwrap_or(1_500);
    let body: BacktestBody = if body.iter().all(|b| b.is_ascii_whitespace()) {
        BacktestBody::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(b) => b,
            Err(e) => return problem(format!("the backtest settings could not be read: {e}")),
        }
    };
    match st
        .engine
        .backtest_costed(&id, &symbol, bars, body.costs, body.money)
        .await
    {
        Ok(r) => Json(r).into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct BacktestJobReq {
    strategy_id: String,
    #[serde(default)]
    symbol: String,
    #[serde(default = "default_job_bars")]
    bars: usize,
    #[serde(default)]
    costs: Option<crate::rules::backtest_costs::Costs>,
    #[serde(default, flatten)]
    money: crate::rules::backtest_money::MoneySettings,
}
fn default_job_bars() -> usize {
    1_500
}

/// B9: Start a long strategy backtest asynchronously and poll progress via
/// `GET /strategies/backtest/jobs/:job_id`.
async fn start_backtest_job(
    State(st): State<AppState>,
    Json(req): Json<BacktestJobReq>,
) -> Response {
    if req.strategy_id.trim().is_empty() {
        return problem("strategy_id is required".into());
    }
    let job_id = uuid::Uuid::new_v4().to_string();
    let now = crate::engine::now_ms();
    let job = BacktestJob {
        job_id: job_id.clone(),
        strategy_id: req.strategy_id.clone(),
        symbol: req.symbol.clone(),
        status: "running".into(),
        progress: 10,
        created_ms: now,
        result: None,
        error: None,
    };
    {
        let mut map = st.backtest_jobs.lock().unwrap();
        if map.len() >= 32 {
            if let Some(oldest) = map
                .values()
                .min_by_key(|j| j.created_ms)
                .map(|j| j.job_id.clone())
            {
                map.remove(&oldest);
            }
        }
        map.insert(job_id.clone(), job.clone());
    }
    let engine = st.engine.clone();
    let jobs = st.backtest_jobs.clone();
    let jid = job_id.clone();
    tokio::spawn(async move {
        let out = engine
            .backtest_costed(
                &req.strategy_id,
                &req.symbol,
                req.bars,
                req.costs,
                req.money,
            )
            .await;
        let mut map = jobs.lock().unwrap();
        if let Some(entry) = map.get_mut(&jid) {
            match out {
                Ok(res) => {
                    entry.status = "done".into();
                    entry.progress = 100;
                    entry.result = serde_json::to_value(res).ok();
                }
                Err(e) => {
                    entry.status = "failed".into();
                    entry.progress = 100;
                    entry.error = Some(e.to_string());
                }
            }
        }
    });
    (StatusCode::ACCEPTED, Json(job)).into_response()
}

/// B9: Poll status and result of an async backtest job.
async fn get_backtest_job(State(st): State<AppState>, Path(job_id): Path<String>) -> Response {
    let map = st.backtest_jobs.lock().unwrap();
    match map.get(&job_id) {
        Some(job) => Json(job.clone()).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "backtest job not found" })),
        )
            .into_response(),
    }
}

/// "Split by session": one copy of the strategy per market session, each
/// off and listed under it. Returns `{copies, notes}`.
async fn split_strategy(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    match st.engine.split_by_session(&id) {
        Ok(s) => Json(serde_json::json!({ "copies": s.copies, "notes": s.notes })).into_response(),
        Err(e) => err(e),
    }
}

/// A split strategy's copies replayed together on one account (`id`: the
/// original or any copy). Query and body as `/strategies/:id/backtest`.
async fn group_backtest(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
    body: axum::body::Bytes,
) -> Response {
    let symbol = q.get("symbol").cloned().unwrap_or_default();
    let bars: usize = q.get("bars").and_then(|v| v.parse().ok()).unwrap_or(1_500);
    let body: BacktestBody = if body.iter().all(|b| b.is_ascii_whitespace()) {
        BacktestBody::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(b) => b,
            Err(e) => return problem(format!("the backtest settings could not be read: {e}")),
        }
    };
    match st
        .engine
        .backtest_group(&id, &symbol, bars, body.costs, body.money)
        .await
    {
        Ok(r) => Json(r).into_response(),
        Err(e) => err(e),
    }
}

/// A walk-forward test of one strategy on its stored candles. The evidence is
/// saved on the strategy; the answer is that evidence plus whether the Quality
/// gate would let it trade (`passed`, and `reason` when it would not).
async fn walkforward(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    match st.engine.walk_forward(&id).await {
        Ok(ev) => {
            let mut policy = st.engine.settings().admission;
            policy.require_walkforward = true;
            let verdict =
                crate::research::evidence::admits(Some(&ev), &policy, crate::engine::now_ms());
            let mut body = serde_json::to_value(&ev).unwrap_or_else(|_| json!({}));
            body["passed"] = json!(verdict.is_admitted());
            body["reason"] = json!(verdict.reason());
            Json(body).into_response()
        }
        Err(e) => err(e),
    }
}

/// The ready-made strategies, each with what it did on every market we trade.
async fn strategy_library() -> Response {
    Json(json!({
        "strategies": crate::rules::library::library(),
        "markets": crate::rules::library::MARKETS.iter().map(|(s, l)| json!({"symbol": s, "label": l})).collect::<Vec<_>>(),
        "note": crate::rules::library::results().note,
    })).into_response()
}

#[derive(serde::Deserialize)]
struct StrategyRequest {
    strategy: crate::rules::strategy::Strategy,
    #[serde(default)]
    symbol: String,
    #[serde(default)]
    bars: Option<usize>,
    /// Commission and swap instead of the market's defaults ("Test it" only).
    #[serde(default)]
    costs: Option<crate::rules::backtest_costs::Costs>,
    /// The money results' starting balance (0: 10,000) and compounding.
    #[serde(default, flatten)]
    money: crate::rules::backtest_money::MoneySettings,
}

/// A strategy replayed without saving it: the builder's "Test it".
async fn test_strategy(State(st): State<AppState>, Json(req): Json<StrategyRequest>) -> Response {
    if let Err(why) = st.engine.check_strategy(&req.strategy) {
        return problem(why);
    }
    match st
        .engine
        .backtest_strategy_costed(
            &req.strategy,
            &req.symbol,
            req.bars.unwrap_or(1_500),
            req.costs,
            req.money,
        )
        .await
    {
        Ok(r) => Json(r).into_response(),
        Err(e) => err(e),
    }
}

/// Whether the engine would accept this strategy, and if not why, in plain
/// words. The builder asks on every change and blocks Save until it is ok.
async fn check_strategy(
    State(st): State<AppState>,
    Json(strategy): Json<crate::rules::strategy::Strategy>,
) -> Response {
    match st.engine.check_strategy(&strategy) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(why) => {
            Json(json!({"ok": false, "problem": crate::rules::library::plain_problem(&why)}))
                .into_response()
        }
    }
}

#[derive(serde::Deserialize)]
struct PineSource {
    source: String,
}

/// A strategy written in plain English, read into the stored strategy shape, switched off.
/// Saves nothing: the app shows the reading, runs the replay with costs, and the owner saves it.
async fn read_strategy_english(
    Json(body): Json<RulesText>,
) -> Json<crate::strategy_english::StrategyReading> {
    let text: String = body.text.chars().take(2_000).collect();
    Json(crate::strategy_english::read_strategy(&text))
}

/// A simple TradingView Pine strategy read by pattern; whatever cannot be converted is listed.
/// Nothing is run and nothing is saved.
async fn import_pine_strategy(
    Json(body): Json<PineSource>,
) -> Json<crate::pine_import::PineImport> {
    let source: String = body.source.chars().take(30_000).collect();
    Json(crate::pine_import::import_pine(&source))
}

/// Variations of the strategy chosen on the first half of the candles and
/// judged on the second: "Find the best settings".
async fn optimise_strategy(
    State(st): State<AppState>,
    Json(req): Json<StrategyRequest>,
) -> Response {
    if let Err(why) = st.engine.check_strategy(&req.strategy) {
        return problem(why);
    }
    match st
        .engine
        .optimise(&req.strategy, &req.symbol, req.bars.unwrap_or(2_000))
        .await
    {
        Ok(r) => Json(r).into_response(),
        Err(e) => err(e),
    }
}

#[derive(Deserialize)]
struct SweepRequest {
    #[serde(flatten)]
    req: StrategyRequest,
    x: crate::rules::sweep::SweepAxis,
    y: crate::rules::sweep::SweepAxis,
}

/// "Try a range of settings": two settings, each over a few values, every
/// pair replayed on the same candles, with the chance the best is luck.
async fn sweep_strategy(State(st): State<AppState>, Json(r): Json<SweepRequest>) -> Response {
    if let Err(why) = st.engine.check_strategy(&r.req.strategy) {
        return problem(why);
    }
    match st
        .engine
        .sweep(
            &r.req.strategy,
            &r.req.symbol,
            r.req.bars.unwrap_or(1_500),
            r.x,
            r.y,
            r.req.costs,
            r.req.money,
        )
        .await
    {
        Ok(g) => Json(g).into_response(),
        Err(e) => err(e),
    }
}

/// The settings the grid can vary for a strategy, with suggested values.
async fn sweep_choices(Json(req): Json<StrategyRequest>) -> Response {
    Json(crate::rules::sweep::choices(&req.strategy)).into_response()
}

fn problem(why: String) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"error": "invalid", "detail": crate::rules::library::plain_problem(&why)})),
    )
        .into_response()
}

/// What each strategy has done, over `days` (default 30) of broker history.
async fn strategy_stats(
    State(st): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let days: i64 = q
        .get("days")
        .and_then(|v| v.parse().ok())
        .unwrap_or(30)
        .clamp(1, 365);
    Json(st.engine.strategy_stats(days).await).into_response()
}

/// The markets the host should fetch live exchange order flow for, and
/// whether each is live now (strategies with an order-flow check).
async fn live_flow_wanted(State(st): State<AppState>) -> Response {
    let now = crate::engine::now_ms();
    let wanted = st.engine.live_flow_wanted();
    let available: Vec<&String> = wanted
        .iter()
        .filter(|s| st.engine.live_flow.status(s, now) == crate::rules::live_flow::Status::Live)
        .collect();
    Json(serde_json::json!({ "wanted": wanted, "available": available })).into_response()
}

/// The host pushes what the hub said about a market's live order flow.
async fn live_flow_report(
    State(st): State<AppState>,
    Json(r): Json<crate::rules::live_flow::Report>,
) -> Response {
    st.engine.accept_live_flow(&r);
    Json(serde_json::json!({ "ok": true })).into_response()
}

// ---- over-the-air app updates ------------------------------------------------
//
// The engine hands out the build it was given: drop `app.apk` in the data dir
// (deploy/publish_apk.ps1 does this) and every phone pointed at this engine is
// offered it. The version comes from the APK's own manifest, read as a zip, so
// there is nothing to keep in step by hand.

fn apk_path(st: &AppState) -> Option<std::path::PathBuf> {
    st.data_dir
        .as_ref()
        .map(|d| d.join("app.apk"))
        .filter(|p| p.exists())
}

/// versionCode and versionName, read out of the APK's binary manifest.
fn apk_version(path: &std::path::Path) -> Option<(i64, String)> {
    let meta = std::fs::metadata(path).ok()?;
    // A sidecar wins when present: exact, and free.
    if let Ok(txt) = std::fs::read_to_string(path.with_extension("apk.version")) {
        let mut parts = txt.trim().splitn(2, ' ');
        let code = parts.next()?.parse().ok()?;
        return Some((code, parts.next().unwrap_or("").to_string()));
    }
    // Otherwise the file's own mtime stands in for a version: a newer file is a
    // newer build, which is all the phone needs to decide.
    let secs = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    Some((secs, String::new()))
}

async fn app_latest(State(st): State<AppState>) -> Response {
    let Some(path) = apk_path(&st) else {
        return Json(json!({"available": false})).into_response();
    };
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let (code, name) = apk_version(&path).unwrap_or((0, String::new()));
    Json(json!({
        "available": true,
        "version_code": code,
        "version_name": name,
        "size": size,
        "url": "/app/apk",
    }))
    .into_response()
}

async fn app_apk(State(st): State<AppState>) -> Response {
    let Some(path) = apk_path(&st) else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "no_apk"}))).into_response();
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            [
                (
                    axum::http::header::CONTENT_TYPE,
                    "application/vnd.android.package-archive",
                ),
                (
                    axum::http::header::CONTENT_DISPOSITION,
                    "attachment; filename=\"gold-desk.apk\"",
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod scripts_route_tests {
    use super::*;

    async fn serve() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, script_routes::<()>()).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn a_script_runs_over_http_and_its_errors_carry_their_line() {
        let base = serve().await;
        let http = reqwest::Client::new();
        let bars: Vec<_> = (0..3)
            .map(|i| json!({"time": 1_790_000_000 + i * 60, "open": 4390.0, "high": 4391.0, "low": 4389.0, "close": 4390.5, "volume": 1.0}))
            .collect();
        let post =
            |body: serde_json::Value| http.post(format!("{base}/scripts/run")).json(&body).send();

        let r = post(json!({"source": "plot(close, \"Close\");\nhline(4000.0, \"Level\");", "symbol": "XAUUSD", "tf": "M1", "bars": bars}))
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let out: serde_json::Value = r.json().await.unwrap();
        assert_eq!(out["error"], serde_json::Value::Null);
        assert_eq!(out["plots"][0]["points"].as_array().unwrap().len(), 3);
        assert_eq!(out["drawings"][0]["shape"], "hline");
        assert_eq!(out["drawings"][0]["timeframe"], "M1");

        let out: serde_json::Value =
            post(json!({"source": "let a = 1;\nsend_order(a);", "bars": bars}))
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
        assert_eq!(out["error"]["line"], 2);
        assert_eq!(
            out["error"]["message"],
            "there is no function `send_order` in chart scripts"
        );

        // A closed body: nothing but a script, its inputs and its bars.
        assert!(
            post(json!({"source": "", "order": {"volume": 1.0}}))
                .await
                .unwrap()
                .status()
                .is_client_error()
        );

        let ex: serde_json::Value = http
            .get(format!("{base}/scripts/examples"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ex["examples"].as_array().unwrap().len(), 4);
    }
}

#[cfg(test)]
mod token_compare_tests {
    use super::tokens_equal;

    #[test]
    fn tokens_match_only_when_every_byte_and_the_length_match() {
        assert!(tokens_equal("abc123", "abc123"));
        assert!(!tokens_equal("abc123", "abc124"));
        assert!(!tokens_equal("abc123", "abc12"));
        assert!(
            !tokens_equal("abc", "abc\0"),
            "a longer token with only zero bytes after is not the same"
        );
        assert!(!tokens_equal("", "x"));
        assert!(tokens_equal("", ""));
    }

    #[test]
    fn journal_warning_classifier_filters_noise_and_humanises_10008() {
        use super::classify_journal_warning;
        assert_eq!(
            classify_journal_warning("tick stream ended; reconnecting"),
            None
        );
        assert_eq!(classify_journal_warning("tick stream is back"), None);
        assert_eq!(
            classify_journal_warning(
                "tick stream unavailable: transport unavailable: unknown symbol USOIL"
            ),
            None,
        );
        assert_eq!(
            classify_journal_warning(
                "mutation a72c38ce-9975-40bc-bcb6-7e6c2ec680d2 uncertain: native trade outcome uncertain: market order 42190 accepted (10008) but not filled yet"
            ),
            Some((
                "info",
                "Market order #42190 accepted by broker; confirming fill.".to_string()
            )),
        );
        assert_eq!(
            classify_journal_warning(
                "tick stream unavailable: transport unavailable: connection reset"
            ),
            Some((
                "warn",
                "Live price feed reconnecting (connection reset)".to_string()
            )),
        );
    }
}
