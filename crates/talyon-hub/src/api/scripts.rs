//! Chart scripts and Pine marketplace over HTTP; the rules are in `crate::scripts`.

use axum::Json;
use axum::extract::{Path, Query, State as AxState};
use axum::http::StatusCode;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, Caller, State};
use crate::scripts::{self, Scope, ScriptLanguage};

fn body<T: DeserializeOwned + Default>(v: Option<Json<Value>>) -> ApiResult<T> {
    match v {
        None => Ok(T::default()),
        Some(Json(v)) => serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string())),
    }
}

fn closed<T: DeserializeOwned>(v: Value) -> ApiResult<T> {
    serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))
}

fn limit(hub: &State, caller: &Caller) -> ApiResult<()> {
    if hub.limits.scripts_user.allow(&caller.user.id.to_string()) {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "too many script changes; wait a minute".into(),
        ))
    }
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub q: Option<String>,
    #[serde(default)]
    pub scope: Scope,
}

/// `GET /v1/scripts?q=&scope=all|mine|installed`: scripts the caller may see.
pub async fn list(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    if q.q.as_deref().is_some_and(|q| q.chars().count() > 100) {
        return Err(ApiError::bad("a search is at most 100 characters"));
    }
    let c = hub.db.lock().unwrap();
    let mut out = Vec::new();
    for s in scripts::list(&c, &caller.user, q.scope, q.q.as_deref())? {
        out.push(scripts::summary(&c, &caller.user, &s)?);
    }
    Ok(Json(json!({"scripts": out})))
}

/// `GET /v1/scripts/marketplace`: searchable, sortable marketplace view.
pub async fn marketplace(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(f): Query<scripts::MarketplaceFilter>,
) -> ApiResult<Json<Value>> {
    if f.q.as_deref().is_some_and(|q| q.chars().count() > 100) {
        return Err(ApiError::bad("a search is at most 100 characters"));
    }
    let c = hub.db.lock().unwrap();
    let out = scripts::marketplace(&c, &caller.user, &f)?;
    Ok(Json(json!({"scripts": out})))
}

fn full(c: &crate::storage::Connection, caller: &Caller, s: &scripts::Script) -> ApiResult<Value> {
    let readable = scripts::can_read_source(&caller.user, s);
    let source = if readable {
        scripts::source(c, s.id, s.version)?
    } else {
        None
    };
    let versions = if readable {
        scripts::versions(c, s.id)?
    } else {
        Vec::new()
    };
    Ok(json!({
        "script": scripts::summary(c, &caller.user, s)?,
        "source": source,
        "versions": versions,
        "install": scripts::installed(c, caller.user.id, s.id)?,
    }))
}

/// `GET /v1/scripts/:id`: the script, its latest source (if open/owned), versions & install.
pub async fn get(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let s = scripts::visible(&c, &caller.user, id)?;
    Ok(Json(full(&c, &caller, &s)?))
}

/// `GET /v1/scripts/:id/versions/:version`: an earlier source (open/owned only).
pub async fn version(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path((id, version)): Path<(i64, i64)>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let s = scripts::visible(&c, &caller.user, id)?;
    if !scripts::can_read_source(&caller.user, &s) {
        return Err(ApiError::forbid("this script's source is protected"));
    }
    let source = scripts::source(&c, id, version)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(
        json!({"id": id, "version": version, "source": source}),
    ))
}

/// `POST /v1/scripts`: create a Pine or Rhai script.
pub async fn create(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let new: scripts::NewScript = closed(v)?;
    let lang = new
        .language
        .unwrap_or_else(|| scripts::detect_language(&new.source));
    scripts::check_source_lang(&new.source, lang).map_err(ApiError::bad)?;
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    let s = scripts::create(&tx, &caller.user, new)?;
    let out = full(&tx, &caller, &s)?;
    tx.commit()?;
    Ok(Json(out))
}

/// `PATCH /v1/scripts/:id`: update metadata or push a new version.
pub async fn update(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let patch: scripts::ScriptPatch = closed(v)?;
    if let Some(src) = &patch.source {
        let lang = patch
            .language
            .unwrap_or_else(|| scripts::detect_language(src));
        scripts::check_source_lang(src, lang).map_err(ApiError::bad)?;
    }
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    let s = scripts::update(&tx, &caller.user, id, patch)?;
    let out = full(&tx, &caller, &s)?;
    tx.commit()?;
    Ok(Json(out))
}

/// `DELETE /v1/scripts/:id`.
pub async fn delete(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    scripts::remove(&c, &caller.user, id)?;
    Ok(Json(json!({"deleted": id})))
}

/// `POST /v1/scripts/:id/fork` {name?}: copy an open script into my own scripts.
pub async fn fork(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    v: Option<Json<Value>>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let f = body(v)?;
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    let s = scripts::fork(&tx, &caller.user, id, f)?;
    let out = full(&tx, &caller, &s)?;
    tx.commit()?;
    Ok(Json(out))
}

/// `PUT /v1/scripts/:id/install` {inputs?}: install on charts.
pub async fn install(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    v: Option<Json<Value>>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let i = body(v)?;
    let c = hub.db.lock().unwrap();
    let s = scripts::install(&c, &caller.user, id, i)?;
    Ok(Json(
        json!({"installed": true, "install": scripts::installed(&c, caller.user.id, id)?, "script": scripts::summary(&c, &caller.user, &s)?}),
    ))
}

/// `DELETE /v1/scripts/:id/install`.
pub async fn uninstall(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    scripts::uninstall(&c, &caller.user, id)?;
    Ok(Json(json!({"installed": false})))
}

/// `POST /v1/scripts/:id/boost` {rating?, review?}: boost / rate a marketplace script.
pub async fn boost(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    v: Option<Json<Value>>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let b: scripts::BoostInput = body(v)?;
    let c = hub.db.lock().unwrap();
    let s = scripts::boost(&c, &caller.user, id, b)?;
    Ok(Json(
        json!({"script": scripts::summary(&c, &caller.user, &s)?}),
    ))
}

/// `DELETE /v1/scripts/:id/boost`.
pub async fn unboost(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    scripts::unboost(&c, &caller.user, id)?;
    Ok(Json(json!({"boosted": false})))
}

/// `POST /v1/scripts/:id/trial`: activate a free trial on a paid script.
pub async fn start_trial(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    let expires_ms = scripts::start_trial(&c, &caller.user, id)?;
    Ok(Json(
        json!({"entitled": true, "kind": "trial", "expires_ms": expires_ms}),
    ))
}

#[derive(Deserialize)]
pub struct RunReq {
    pub symbol: Option<String>,
    pub tf: Option<String>,
    pub bars: Vec<talyon_pine::Bar>,
    #[serde(default)]
    pub inputs: std::collections::BTreeMap<String, Value>,
}

/// `POST /v1/scripts/:id/run`: execute a script server-side (supports protected/paid IP
/// without exposing source code to the client).
pub async fn run(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Json(req): Json<RunReq>,
) -> ApiResult<Json<Value>> {
    let (s, src) = {
        let c = hub.db.lock().unwrap();
        let s = scripts::visible(&c, &caller.user, id)?;
        if !scripts::has_entitlement(&c, &caller.user, &s, hub.now_ms())? {
            return Err(ApiError::forbid("entitlement required to run this script"));
        }
        let src = scripts::source(&c, s.id, s.version)?.ok_or_else(ApiError::not_found)?;
        (s, src)
    };
    if req.bars.len() > 20_000 {
        return Err(ApiError::bad("at most 20,000 bars per run"));
    }
    match s.language {
        ScriptLanguage::Pine => {
            let pine_req = talyon_pine::RunRequest {
                source: src,
                inputs: req.inputs,
                symbol: req.symbol.unwrap_or_else(|| "XAUUSD".into()),
                tf: req.tf.unwrap_or_else(|| "M15".into()),
                bars: req.bars,
            };
            let out = talyon_pine::run(&pine_req, &talyon_pine::Limits::default());
            if let Some(err) = out.error {
                return Err(ApiError::bad(err.message));
            }
            Ok(Json(json!({"language": "pine", "result": out})))
        }
        ScriptLanguage::Rhai => {
            let bars: Vec<talyon_core::model::Bar> = req
                .bars
                .iter()
                .map(|b| talyon_core::model::Bar {
                    time: b.time,
                    open: b.open,
                    high: b.high,
                    low: b.low,
                    close: b.close,
                    volume: b.volume,
                })
                .collect();
            let rhai_req = talyon_core::scripts::RunRequest {
                source: src,
                inputs: req.inputs,
                symbol: req.symbol.unwrap_or_else(|| "XAUUSD".into()),
                tf: req.tf.unwrap_or_else(|| "M15".into()),
                bars,
            };
            let out =
                talyon_core::scripts::run(&rhai_req, &talyon_core::scripts::Limits::default());
            if let Some(err) = out.error {
                return Err(ApiError::bad(err.message));
            }
            Ok(Json(json!({"language": "rhai", "result": out})))
        }
    }
}

#[derive(Deserialize)]
pub struct BacktestReq {
    pub symbol: Option<String>,
    pub tf: Option<String>,
    pub bars: Vec<talyon_pine::Bar>,
    #[serde(default)]
    pub m1_bars: Vec<talyon_pine::Bar>,
    #[serde(default)]
    pub ticks: Vec<talyon_pine::Tick>,
    #[serde(default)]
    pub inputs: std::collections::BTreeMap<String, Value>,
    #[serde(default)]
    pub mode: Option<talyon_pine::broker::ExecutionMode>,
    #[serde(default)]
    pub initial_capital: Option<f64>,
    #[serde(default)]
    pub spread: Option<f64>,
    #[serde(default)]
    pub commission_value: Option<f64>,
    #[serde(default)]
    pub swap_long: Option<f64>,
    #[serde(default)]
    pub swap_short: Option<f64>,
    #[serde(default)]
    pub leverage: Option<f64>,
}

/// `POST /v1/scripts/:id/backtest`: server-side dual-mode Pine backtest (works for protected/paid scripts).
pub async fn backtest(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Json(req): Json<BacktestReq>,
) -> ApiResult<Json<Value>> {
    let (s, src) = {
        let c = hub.db.lock().unwrap();
        let s = scripts::visible(&c, &caller.user, id)?;
        if !scripts::has_entitlement(&c, &caller.user, &s, hub.now_ms())? {
            return Err(ApiError::forbid(
                "entitlement required to backtest this script",
            ));
        }
        let src = scripts::source(&c, s.id, s.version)?.ok_or_else(ApiError::not_found)?;
        (s, src)
    };
    if s.language != ScriptLanguage::Pine {
        return Err(ApiError::bad("strategy backtesting requires a Pine script"));
    }
    if req.bars.len() > 25_000 {
        return Err(ApiError::bad("at most 25,000 bars per backtest"));
    }
    let bt_req = talyon_pine::BacktestRequest {
        source: src,
        inputs: req.inputs,
        symbol: req.symbol.unwrap_or_else(|| "XAUUSD".into()),
        tf: req.tf.unwrap_or_else(|| "M15".into()),
        bars: req.bars,
        m1_bars: req.m1_bars,
        ticks: req.ticks,
        mode: req.mode,
        initial_capital: req.initial_capital,
        spread: req.spread,
        commission_value: req.commission_value,
        swap_long: req.swap_long,
        swap_short: req.swap_short,
        leverage: req.leverage,
        ..Default::default()
    };
    let out = talyon_pine::backtest(&bt_req, &talyon_pine::Limits::default());
    if let Some(err) = out.chart.error {
        return Err(ApiError::bad(err.message));
    }
    Ok(Json(json!({"chart": out.chart, "report": out.report})))
}

/// `POST /v1/scripts/:id/verify`: owner runs a server-audited backtest to stamp an
/// unforgeable Verified Backtest & Non-Repainting badge on the marketplace listing.
pub async fn verify(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Json(req): Json<BacktestReq>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let (s, src) = {
        let c = hub.db.lock().unwrap();
        let s = scripts::owned(&c, &caller.user, id)?;
        let src = scripts::source(&c, s.id, s.version)?.ok_or_else(ApiError::not_found)?;
        (s, src)
    };
    if s.language != ScriptLanguage::Pine {
        return Err(ApiError::bad(
            "verified backtest badges require a Pine strategy",
        ));
    }
    if req.bars.len() < 50 || req.bars.len() > 25_000 {
        return Err(ApiError::bad(
            "provide between 50 and 25,000 bars for verification",
        ));
    }
    let sym = req.symbol.unwrap_or_else(|| "XAUUSD".into());
    let tf = req.tf.unwrap_or_else(|| "M15".into());
    let bars_len = req.bars.len();
    let bt_req = talyon_pine::BacktestRequest {
        source: src,
        inputs: req.inputs,
        symbol: sym.clone(),
        tf: tf.clone(),
        bars: req.bars,
        m1_bars: req.m1_bars,
        ticks: req.ticks,
        mode: req.mode,
        initial_capital: req.initial_capital,
        spread: req.spread,
        commission_value: req.commission_value,
        swap_long: req.swap_long,
        swap_short: req.swap_short,
        leverage: req.leverage,
        ..Default::default()
    };
    let out = talyon_pine::backtest(&bt_req, &talyon_pine::Limits::default());
    if let Some(err) = out.chart.error {
        return Err(ApiError::bad(err.message));
    }
    let rep = out
        .report
        .ok_or_else(|| ApiError::bad("script produced no strategy report"))?;
    let badge = json!({
        "symbol": sym,
        "tf": tf,
        "bars": bars_len,
        "version": s.version,
        "data_quality": rep.data_quality,
        "non_repainting": out.chart.repaint_warnings.is_empty(),
        "repaint_warnings": out.chart.repaint_warnings,
        "trades": rep.total_trades,
        "return_pct": (rep.return_pct * 100.0).round() / 100.0,
        "profit_factor": (rep.profit_factor * 100.0).round() / 100.0,
        "max_drawdown_pct": (rep.max_drawdown_pct * 100.0).round() / 100.0,
        "sharpe": (rep.sharpe_daily * 100.0).round() / 100.0,
        "sortino": (rep.sortino_daily * 100.0).round() / 100.0,
        "win_rate_pct": (rep.win_rate_pct * 100.0).round() / 100.0,
        "walk_forward_oos_pf": (rep.robustness.walk_forward_holdout_pf * 100.0).round() / 100.0,
        "verdict": rep.robustness.verdict,
        "verified_at_ms": hub.now_ms(),
    });
    let c = hub.db.lock().unwrap();
    scripts::set_verified_backtest(&c, s.id, &badge.to_string())?;
    let updated =
        scripts::script(&c, &caller.user.tenant_id, s.id)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(
        json!({"badge": badge, "script": scripts::summary(&c, &caller.user, &updated)?}),
    ))
}

/// `GET /v1/scripts/examples`: Pine Script + Rhai starter examples.
pub async fn examples(_caller: Caller) -> Json<Value> {
    Json(json!({
        "examples": talyon_core::scripts::examples(),
        "pine_examples": talyon_pine::examples::examples(),
    }))
}

/// `POST /v1/pine/run`: stateless sandboxed Pine Script v4/v5/v6 chart evaluation
/// running directly on `gd-hub` (works without a paired desktop/MT5 trading core).
pub async fn pine_run(
    Json(req): Json<talyon_pine::RunRequest>,
) -> ApiResult<Json<talyon_pine::RunOutput>> {
    if req.source.len() > 64 * 1024 {
        return Err(ApiError::bad("Pine source exceeds 64 KB limit"));
    }
    if req.bars.len() > 10_000 {
        return Err(ApiError::bad("at most 10,000 bars per run"));
    }
    static RUNNING: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let _permit = RUNNING
        .get_or_init(|| tokio::sync::Semaphore::new(4))
        .acquire()
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "pine runner unavailable".into(),
            )
        })?;
    let limits = talyon_pine::Limits::default();
    let out = tokio::task::spawn_blocking(move || talyon_pine::run(&req, &limits))
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "pine execution failed".into(),
            )
        })?;
    Ok(Json(out))
}

/// `POST /v1/pine/backtest`: stateless sandboxed Pine Script dual-mode backtest
/// running directly on `gd-hub`.
pub async fn pine_backtest(
    Json(req): Json<talyon_pine::BacktestRequest>,
) -> ApiResult<Json<talyon_pine::BacktestOutput>> {
    if req.source.len() > 64 * 1024 {
        return Err(ApiError::bad("Pine source exceeds 64 KB limit"));
    }
    if req.bars.len() > 10_000 {
        return Err(ApiError::bad("at most 10,000 bars per backtest"));
    }
    static RUNNING: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let _permit = RUNNING
        .get_or_init(|| tokio::sync::Semaphore::new(2))
        .acquire()
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "pine backtester unavailable".into(),
            )
        })?;
    let limits = talyon_pine::Limits::default();
    let out = tokio::task::spawn_blocking(move || talyon_pine::backtest(&req, &limits))
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "pine backtest failed".into(),
            )
        })?;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct PineGenerateReq {
    pub prompt: String,
    #[serde(default)]
    pub current_source: Option<String>,
}

/// `POST /v1/pine/generate`: compile-verified offline Pine Script composer on `gd-hub`
/// (zero outbound network calls; works without a paired trading core).
pub async fn pine_generate(
    Json(req): Json<PineGenerateReq>,
) -> ApiResult<Json<talyon_core::ai_provider::PineGenerateResponse>> {
    if req.prompt.trim().is_empty() || req.prompt.len() > 4_000 {
        return Err(ApiError::bad(
            "prompt must be between 1 and 4,000 characters",
        ));
    }
    if req
        .current_source
        .as_ref()
        .is_some_and(|s| s.len() > 64 * 1024)
    {
        return Err(ApiError::bad("current_source exceeds 64 KB limit"));
    }
    let resp = talyon_core::ai_provider::generate_pine_with_ai(
        req.prompt.trim(),
        req.current_source.as_deref(),
        None,
    )
    .await;
    Ok(Json(resp))
}
