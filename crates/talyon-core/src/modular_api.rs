//! Thin Axum routes exposing the 10 modular Rust crates (`gd-studies`, `gd-alerts`,
//! `gd-sizing`, `gd-propguard`, `gd-orders`, `gd-positions`, `gd-copier`,
//! `gd-analytics`, `gd-scanner`, `gd-exec-audit`) to Android, Web, and Desktop clients.

use crate::api::AppState;
use crate::candles::Timeframe;
use crate::engine::{EngineError, MutateRequest, now_ms};
use crate::model::{BrokerCommand, DealEntry, Side, SymbolSpec};
use crate::modular::{from_sizing_side, to_sizing_side, to_sizing_terms, to_study_bars};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

pub fn routes() -> Router<AppState> {
    Router::new()
        // Charting, Profiles, Smart Alerts & Calendar Overlay
        .route("/chart/studies", post(chart_studies))
        .route("/chart/studies/catalogue", get(study_catalogue))
        .route("/chart/profile", post(chart_profile))
        .route(
            "/smart-alerts",
            get(list_smart_alerts).post(upsert_smart_alert),
        )
        .route("/smart-alerts/:id", delete(delete_smart_alert))
        .route("/calendar/events", get(calendar_events))
        // Where price is likely to end up, and whether a stop may not hold: this account's own candles only.
        .route("/price-range", get(price_range))
        .route("/stop-check", get(stop_check))
        // One more question before an order far larger than usual.
        .route("/size-check", get(size_check))
        // Trade Sizing, Split-Zone & Execution Presets
        .route("/trade/preview", post(trade_preview))
        .route("/trade/split-zone", post(trade_split_zone))
        .route(
            "/trade/presets",
            get(get_trade_presets).put(put_trade_presets),
        )
        // Prop-Firm Guardian
        .route("/propguard", get(get_propguard).put(put_propguard))
        .route("/propguard/status", get(get_propguard_status))
        .route("/propguard/presets", get(get_propguard_presets))
        .route("/propguard/best-day", get(get_propguard_best_day))
        // OCO, Pending Guards, Batch & Kill-Switch
        .route("/orders/oco", get(list_oco).post(create_oco))
        .route("/orders/oco/:id", delete(delete_oco))
        .route("/orders/guards", get(list_guards).post(create_guard))
        .route("/orders/guards/:ticket", delete(delete_guard))
        .route("/orders/batch", post(orders_batch))
        // An order in several parts, and what is left of one that stopped half-way
        .route("/orders/plan", post(place_plan))
        .route("/orders/plan/:id/finish", post(finish_plan))
        .route("/orders/plan/:id/cancel", post(cancel_plan))
        // Position Flip & 5-Mode Trailing Stop
        .route("/positions/:ticket/flip", post(position_flip))
        .route(
            "/positions/:ticket/trail-preview",
            post(position_trail_preview),
        )
        // Journal Analytics (MAE/MFE, Heatmap), MTF Synced Replay & Confluence Scanner
        .route("/analytics/excursion", get(analytics_excursion))
        .route("/analytics/heatmap", get(analytics_heatmap))
        .route("/replay/synced-htf", post(replay_synced_htf))
        .route("/scanner/matrix", get(scanner_matrix))
        // Multi-Account Copier & Execution Quality Scorecard
        .route("/copier/rules", get(get_copier_rules).put(put_copier_rules))
        .route("/copier/preview", post(copier_preview))
        .route("/diagnostics/execution-quality", get(execution_quality))
}

#[derive(Deserialize)]
struct ChartStudiesReq {
    bars: Vec<talyon_studies::Bar>,
    specs: Vec<serde_json::Value>,
}

/// Every study offered, and how each is drawn.
async fn study_catalogue() -> Response {
    Json(json!({ "studies": talyon_studies::catalogue::catalogue() })).into_response()
}

async fn chart_studies(Json(req): Json<ChartStudiesReq>) -> Response {
    match talyon_studies::catalogue::draw(&req.bars, &req.specs) {
        Ok((studies, failed)) => {
            Json(json!({ "studies": studies, "failed": failed })).into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

#[derive(Deserialize)]
struct ChartProfileReq {
    bars: Vec<talyon_studies::Bar>,
    from_time: Option<i64>,
    to_time: Option<i64>,
    #[serde(default = "d_bins")]
    bins: usize,
    #[serde(default)]
    include_tpo: bool,
    #[serde(default)]
    include_cvd: bool,
    #[serde(default = "d_ib")]
    ib_bars: usize,
}
fn d_bins() -> usize {
    32
}
fn d_ib() -> usize {
    4
}

async fn chart_profile(Json(req): Json<ChartProfileReq>) -> Response {
    if let Err(e) = talyon_studies::validate_bars(&req.bars) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
    }
    let from = req
        .from_time
        .unwrap_or_else(|| req.bars.first().map(|b| b.time).unwrap_or(0));
    let to = req
        .to_time
        .unwrap_or_else(|| req.bars.last().map(|b| b.time).unwrap_or(i64::MAX));
    let vp = talyon_studies::profile::fixed_range_volume_profile(&req.bars, from, to, req.bins);
    let tpo = req
        .include_tpo
        .then(|| {
            let slice: Vec<talyon_studies::Bar> = req
                .bars
                .iter()
                .copied()
                .filter(|b| b.time >= from && b.time <= to)
                .collect();
            talyon_studies::profile::tpo_profile(&slice, req.bins.clamp(12, 64), req.ib_bars)
        })
        .flatten();
    let cvd = req
        .include_cvd
        .then(|| talyon_studies::finite_opt(&talyon_studies::profile::cvd(&req.bars)));
    Json(json!({ "volume_profile": vp, "tpo_profile": tpo, "cvd": cvd })).into_response()
}

async fn list_smart_alerts(State(st): State<AppState>) -> Json<serde_json::Value> {
    let alerts = st.engine.modular.smart_alerts.lock().unwrap().clone();
    Json(json!({ "alerts": alerts }))
}

async fn upsert_smart_alert(
    State(st): State<AppState>,
    Json(mut alert): Json<talyon_alerts::SmartAlert>,
) -> Response {
    if alert.id.trim().is_empty() {
        alert.id = format!("sa-{}", now_ms());
    }
    {
        let mut list = st.engine.modular.smart_alerts.lock().unwrap();
        if let Some(existing) = list.iter_mut().find(|a| a.id == alert.id) {
            *existing = alert.clone();
        } else {
            list.push(alert.clone());
        }
    }
    st.engine
        .modular
        .alert_states
        .lock()
        .unwrap()
        .remove(&alert.id);
    st.engine.persist_modular_alerts();
    Json(json!({ "ok": true, "alert": alert })).into_response()
}

async fn delete_smart_alert(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> Json<serde_json::Value> {
    {
        let mut list = st.engine.modular.smart_alerts.lock().unwrap();
        list.retain(|a| a.id != id);
    }
    st.engine.modular.alert_states.lock().unwrap().remove(&id);
    st.engine.persist_modular_alerts();
    Json(json!({ "ok": true }))
}

#[derive(Deserialize)]
struct CalendarEventsQuery {
    symbol: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
}

#[derive(Deserialize)]
struct RangeOf {
    symbol: String,
}

/// The range over the next 1, 4 and 24 open hours, from this broker's candles. What is missing says why.
async fn price_range(
    State(st): State<AppState>,
    Query(q): Query<RangeOf>,
) -> Json<serde_json::Value> {
    if !crate::price_range::on() {
        return Json(json!({ "on": false, "ranges": [], "missing": [] }));
    }
    let (ranges, missing) = ranges_of(&st, &q.symbol).await;
    Json(
        json!({ "on": true, "symbol": q.symbol, "ranges": ranges, "missing": missing, "about": crate::price_range::ABOUT }),
    )
}

async fn ranges_of(
    st: &AppState,
    symbol: &str,
) -> (Vec<crate::price_range::PriceRange>, Vec<serde_json::Value>) {
    let name = st.engine.broker_symbol(symbol);
    let (mut ranges, mut missing) = (Vec::new(), Vec::new());
    let age = quote_age(st, &name);
    let price = st
        .engine
        .snapshot()
        .and_then(|s| s.quotes.get(&name).map(|q| q.mid()));
    let mut kept: BTreeMap<&str, Vec<crate::model::Bar>> = BTreeMap::new();
    for (hours, tf) in crate::price_range::HOURS {
        if crate::price_range::kind(symbol).is_some() && !kept.contains_key(tf) {
            kept.insert(tf, own_bars(st, &name, tf, 320).await);
        }
        let bars = kept.get(tf).map(Vec::as_slice).unwrap_or_default();
        match crate::price_range::range(symbol, tf, hours, bars, now_ms() / 1000, age, price) {
            Ok(r) => ranges.push(r),
            Err(why) => missing.push(json!({ "hours": hours, "why": why })),
        }
    }
    let (ranges, behind) = crate::price_range::in_step(ranges);
    missing.extend(
        behind
            .into_iter()
            .map(|(hours, why)| json!({ "hours": hours, "why": why })),
    );
    (ranges, missing)
}

async fn own_bars(
    st: &AppState,
    broker_name: &str,
    tf: &str,
    count: usize,
) -> Vec<crate::model::Bar> {
    match Timeframe::parse(tf) {
        Some(tf) => st
            .engine
            .get_bars(broker_name, tf, count, None)
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    }
}

/// Seconds since this market's last price, when one is known.
fn quote_age(st: &AppState, broker_name: &str) -> Option<f64> {
    let s = st.engine.snapshot()?;
    let q = s.quotes.get(broker_name).filter(|q| q.time_ms > 0)?;
    Some((now_ms() - q.time_ms).max(0) as f64 / 1000.0)
}

#[derive(Deserialize)]
struct StopCheckQuery {
    symbol: String,
    /// How far away the stop is, in price. Left out when there is none.
    stop: Option<f64>,
    /// The reader's own clock, in minutes from UTC.
    utc_offset_mins: Option<i64>,
}

/// What may be wrong with a stop, the most serious first. The apps show the first one the person has not turned off
/// (`warn_<id>` in the chart switches they share), and it never holds an order back.
async fn stop_check(
    State(st): State<AppState>,
    Query(q): Query<StopCheckQuery>,
) -> Json<serde_json::Value> {
    let name = st.engine.broker_symbol(&q.symbol);
    let (m15, h1, d1) = tokio::join!(
        own_bars(&st, &name, "M15", 400),
        own_bars(&st, &name, "H1", 1_000),
        own_bars(&st, &name, "D1", 300)
    );
    let spread = st
        .engine
        .snapshot()
        .and_then(|s| s.quotes.get(&name).map(|t| t.ask - t.bid))
        .unwrap_or(0.0);
    let look = crate::stop_warning::Look {
        symbol: &q.symbol,
        m15: &m15,
        h1: &h1,
        d1: &d1,
        now: now_ms() / 1000,
        spread,
    };
    let pip = st
        .engine
        .snapshot()
        .and_then(|s| s.specs.get(&name).map(|x| x.pip_size()))
        .unwrap_or(0.0);
    let roll = crate::stop_warning::roll(
        &q.symbol,
        look.now,
        quote_age(&st, &name),
        spread,
        pip,
        q.stop,
        q.utc_offset_mins,
    );
    let mut all: Vec<serde_json::Value> =
        crate::stop_warning::with(crate::stop_warning::warnings(&look, q.stop), roll)
            .into_iter()
            .map(|w| json!(w))
            .collect();
    if let (true, Some(stop)) = (crate::price_range::on(), q.stop) {
        // Only the next hour: most stops sit inside 4 or 24 hours of ordinary movement, so a warning there would nearly always show.
        for r in ranges_of(&st, &q.symbol)
            .await
            .0
            .iter()
            .filter(|r| r.hours == 1)
        {
            if let Some(text) = crate::price_range::stop_note(r, stop) {
                all.push(json!({ "id": "range", "text": text }));
            }
        }
    }
    Json(json!({ "warnings": all }))
}

#[derive(Deserialize)]
struct SizeCheckQuery {
    symbol: String,
    lots: f64,
}

/// What to ask before a size this large goes, or null. It never refuses: the app asks, unless the trader turned that off
/// (`warn_size` in the chart switches the apps share).
async fn size_check(
    State(st): State<AppState>,
    Query(q): Query<SizeCheckQuery>,
) -> Json<serde_json::Value> {
    let name = st.engine.broker_symbol(&q.symbol);
    let own = match st.engine.own_sizes(&name) {
        Some(s) => s,
        None => {
            // Looked up once. An order waits on this, so a slow broker is not waited for: what the account can carry still counts.
            let now = now_ms() / 1000;
            let asked = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                st.engine.transport.deals(now - 90 * 86_400, now + 60),
            )
            .await;
            match asked {
                Ok(Ok(deals)) => {
                    let found = crate::size_question::Own::from_deals(&deals, &name);
                    st.engine.keep_own_sizes(&name, &found);
                    found
                }
                _ => Default::default(),
            }
        }
    };
    let usual = own.usual();
    let question = st.engine.size_question(&name, q.lots, &own);
    Json(json!({ "question": question, "usual": usual }))
}

async fn calendar_events(
    State(st): State<AppState>,
    Query(q): Query<CalendarEventsQuery>,
) -> Json<serde_json::Value> {
    let now = now_ms() / 1000;
    let from = q.from.unwrap_or(now - 7 * 86_400);
    let to = q.to.unwrap_or(now + 7 * 86_400);
    let snap = st.engine.news.snapshot();
    let cal = snap.calendar.unwrap_or_default();
    let sym = q.symbol.as_deref().unwrap_or("").to_ascii_uppercase();
    let events: Vec<serde_json::Value> = cal
        .readings(now)
        .into_iter()
        .filter(|r| {
            let ts = r.timestamp as i64;
            let in_range = ts >= from && ts <= to;
            let matches_sym = sym.is_empty()
                || sym.contains(&r.currency.to_ascii_uppercase())
                || (sym.contains("XAU") && r.currency.eq_ignore_ascii_case("USD"))
                || (sym.contains("GOLD") && r.currency.eq_ignore_ascii_case("USD"))
                || ((sym.contains("GER") || sym.contains("DE40") || sym.contains("DAX"))
                    && r.currency.eq_ignore_ascii_case("EUR"))
                || ((sym.contains("NAS")
                    || sym.contains("SP500")
                    || sym.contains("US30")
                    || sym.contains("BTC"))
                    && r.currency.eq_ignore_ascii_case("USD"));
            in_range && matches_sym
        })
        .map(|r| {
            json!({
                "time": r.timestamp as i64,
                "name": r.name,
                "currency": r.currency,
                "importance": r.importance,
                "actual": r.actual,
                "forecast": r.forecast,
                "previous": r.previous,
            })
        })
        .collect();
    Json(json!({ "events": events }))
}

#[derive(Deserialize)]
struct TradePreviewReq {
    symbol: String,
    side: talyon_sizing::Side,
    entry_price: Option<f64>,
    sl: f64,
    #[serde(default)]
    tp_legs: Vec<talyon_sizing::TpLeg>,
    size_mode: talyon_sizing::SizeMode,
    #[serde(default)]
    allow_min_lot_overrisk: bool,
    #[serde(default = "d_tol")]
    market_tolerance_pips: f64,
}
fn d_tol() -> f64 {
    2.0
}

fn not_yet(error: String) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response()
}

async fn trade_preview(State(st): State<AppState>, Json(req): Json<TradePreviewReq>) -> Response {
    let symbol = st.engine.broker_symbol(&req.symbol);
    let snap = st.engine.snapshot().unwrap_or_default();
    // Sized from the broker's own numbers, or not at all: none of them is guessed.
    let Some(spec) = snap.specs.get(&symbol).cloned() else {
        return not_yet(format!(
            "Your broker's {symbol} details haven't arrived yet. Connect your account and try again."
        ));
    };
    let Some(quote) = snap.quotes.get(&symbol).map(|q| talyon_sizing::Quote {
        bid: q.bid,
        ask: q.ask,
    }) else {
        return not_yet(format!("{symbol} has no live price right now."));
    };
    let (equity, raw_balance, free_margin) = (snap.equity, snap.balance, snap.margin_free);
    let balance = if raw_balance > 0.0 {
        raw_balance
    } else {
        equity
    };
    if equity <= 0.0 {
        return not_yet(
            "Your account balance hasn't arrived yet. Connect your account and try again.".into(),
        );
    }
    let input = talyon_sizing::TicketInput {
        symbol: symbol.clone(),
        side: req.side,
        entry_price: req.entry_price,
        sl: req.sl,
        tp_legs: req.tp_legs,
        size_mode: req.size_mode,
        equity,
        balance,
        free_margin,
        allow_min_lot_overrisk: req.allow_min_lot_overrisk,
        market_tolerance_pips: req.market_tolerance_pips,
    };
    match talyon_sizing::preview_ticket(&input, &to_sizing_terms(&spec), quote) {
        Ok(preview) => {
            let rules = st.engine.settings().prop_guard;
            let health = st.engine.account_health(&snap, Some(&symbol));
            let guard = talyon_propguard::evaluate_pre_trade(&rules, &health, preview.risk_cash);
            Json(json!({ "preview": preview, "prop_guard": guard, "currency": snap.currency }))
                .into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

#[derive(Deserialize)]
struct SplitZoneReq {
    symbol: String,
    side: talyon_sizing::Side,
    entries: Vec<f64>,
    sl: f64,
    total_risk_cash: f64,
}

async fn trade_split_zone(State(st): State<AppState>, Json(req): Json<SplitZoneReq>) -> Response {
    let symbol = st.engine.broker_symbol(&req.symbol);
    let snap = st.engine.snapshot().unwrap_or_default();
    let Some(spec) = snap.specs.get(&symbol).cloned() else {
        return not_yet(format!(
            "Your broker's {symbol} details haven't arrived yet. Connect your account and try again."
        ));
    };
    match talyon_sizing::split_zone_entries(
        req.side,
        &req.entries,
        req.sl,
        req.total_risk_cash,
        &to_sizing_terms(&spec),
    ) {
        Ok(legs) => Json(json!({ "legs": legs })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

async fn get_trade_presets(State(st): State<AppState>) -> Json<serde_json::Value> {
    let mut presets = st.engine.settings().execution_presets;
    if presets.is_empty() {
        presets = talyon_sizing::default_presets();
    }
    Json(json!({ "presets": presets }))
}

#[derive(Deserialize)]
struct PutPresetsReq {
    presets: Vec<talyon_sizing::ExecutionPreset>,
}

async fn put_trade_presets(State(st): State<AppState>, Json(req): Json<PutPresetsReq>) -> Response {
    let mut s = st.engine.settings();
    s.execution_presets = req.presets;
    match st.engine.update_settings(s) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn get_propguard(State(st): State<AppState>) -> Json<serde_json::Value> {
    let rules = st.engine.settings().prop_guard;
    let status = st.engine.prop_guard_status();
    Json(json!({ "rules": rules, "status": status }))
}

async fn put_propguard(
    State(st): State<AppState>,
    Json(sent): Json<serde_json::Value>,
) -> Response {
    match st.engine.save_prop_guard(&sent) {
        Ok(()) => Json(json!({
            "ok": true,
            "rules": st.engine.settings().prop_guard,
            "status": st.engine.prop_guard_status()
        }))
        .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn get_propguard_status(State(st): State<AppState>) -> Json<serde_json::Value> {
    Json(
        json!({ "status": st.engine.prop_guard_status(), "rules": st.engine.settings().prop_guard }),
    )
}

async fn get_propguard_best_day(State(st): State<AppState>) -> Response {
    match st.engine.prop_guard_best_day().await {
        Ok(best) => Json(json!({ "best_day": best })).into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn get_propguard_presets(State(st): State<AppState>) -> Json<serde_json::Value> {
    // The limits are worked out from the balance (falling back to credit equity), so there are none without it.
    let Some(bal) = st
        .engine
        .snapshot()
        .map(|s| if s.balance > 0.0 { s.balance } else { s.equity })
        .filter(|b| *b > 0.0)
    else {
        return Json(json!({ "presets": [] }));
    };
    // While the Guardian is on, its starting balance is the one that counts: today's
    // balance after a loss would move the firm's floor down.
    let saved = st.engine.settings().prop_guard;
    let start = if saved.enabled && saved.initial_balance > 0.0 {
        saved.initial_balance
    } else {
        bal
    };
    Json(json!({ "presets": talyon_propguard::presets(start) }))
}

async fn list_oco(State(st): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({ "groups": *st.engine.modular.oco_groups.lock().unwrap() }))
}

async fn create_oco(
    State(st): State<AppState>,
    Json(mut g): Json<talyon_orders::OcoGroup>,
) -> Json<serde_json::Value> {
    if g.id.trim().is_empty() {
        g.id = format!("oco-{}", now_ms());
    }
    st.engine.modular.oco_groups.lock().unwrap().push(g.clone());
    st.engine.persist_modular_oco();
    Json(json!({ "ok": true, "group": g }))
}

async fn delete_oco(State(st): State<AppState>, Path(id): Path<String>) -> Json<serde_json::Value> {
    st.engine
        .modular
        .oco_groups
        .lock()
        .unwrap()
        .retain(|g| g.id != id);
    st.engine.persist_modular_oco();
    Json(json!({ "ok": true }))
}

async fn list_guards(State(st): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({ "guards": *st.engine.modular.pending_guards.lock().unwrap() }))
}

async fn create_guard(
    State(st): State<AppState>,
    Json(g): Json<talyon_orders::PendingGuard>,
) -> Json<serde_json::Value> {
    {
        let mut list = st.engine.modular.pending_guards.lock().unwrap();
        list.retain(|x| x.order_ticket != g.order_ticket);
        list.push(g.clone());
    }
    st.engine.persist_modular_guards();
    Json(json!({ "ok": true, "guard": g }))
}

async fn delete_guard(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
) -> Json<serde_json::Value> {
    st.engine
        .modular
        .pending_guards
        .lock()
        .unwrap()
        .retain(|g| g.order_ticket != ticket);
    st.engine.persist_modular_guards();
    Json(json!({ "ok": true }))
}

async fn place_plan(
    State(st): State<AppState>,
    Json(plan): Json<crate::order_plan::Plan>,
) -> Response {
    match st.engine.place_plan(plan).await {
        Ok(a) => Json(a).into_response(),
        Err(e) => crate::api::err(e),
    }
}

async fn finish_plan(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    match st.engine.finish_plan(&id).await {
        Ok(a) => Json(a).into_response(),
        Err(e) => crate::api::err(e),
    }
}

async fn cancel_plan(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    match st.engine.cancel_plan(&id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => crate::api::err(e),
    }
}

async fn orders_batch(
    State(st): State<AppState>,
    Json(req): Json<talyon_orders::BatchRequest>,
) -> Response {
    let snap = st.engine.snapshot().unwrap_or_default();
    let positions: Vec<(String, talyon_orders::LivePositionSummary)> = snap
        .positions
        .iter()
        .map(|p| {
            (
                p.symbol.clone(),
                talyon_orders::LivePositionSummary {
                    ticket: p.ticket,
                    side: to_sizing_side(p.side),
                    entry: p.price_open,
                    sl: p.sl,
                    net_pnl: p.profit + p.swap + p.commission,
                },
            )
        })
        .collect();
    let pending: Vec<(String, i64)> = snap
        .orders
        .iter()
        .map(|o| (o.symbol.clone(), o.ticket))
        .collect();
    let actions = talyon_orders::plan_batch(&req, &positions, &pending);
    let results = st.engine.execute_order_actions(actions).await;
    let left: Vec<String> = results
        .iter()
        .filter(|r| r["ok"] != true)
        .map(|r| {
            let what = match r["action"].as_str() {
                Some("cancel_order") => "waiting order",
                Some("disarm_engine") => "trading could not be turned off",
                _ => "trade",
            };
            let ticket = r["ticket"].as_i64().map(|t| format!(" #{t}"));
            let why = r["error"].as_str().map(|e| format!(" ({e})"));
            format!(
                "{what}{}{}",
                ticket.unwrap_or_default(),
                why.unwrap_or_default()
            )
        })
        .collect();
    // "Close everything" that left something open is never an "ok": every app
    // shows this as the failure it is.
    if matches!(req, talyon_orders::BatchRequest::EmergencyFlattenAndDisarm) && !left.is_empty() {
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "error": "close_incomplete",
                "detail": format!(
                    "Not everything was closed. Still to check: {}. Close these in MT5 now, or arm the account and try again.",
                    left.join("; ")
                ),
                "executed": results,
            })),
        )
            .into_response();
    }
    Json(json!({ "ok": left.is_empty(), "executed": results })).into_response()
}

#[derive(Deserialize)]
struct FlipReq {
    #[serde(default)]
    dry_run: bool,
}

/// Close a trade and open the other way at the same size. The new trade has no stop or
/// target unless the trader's own rules need one; then it takes the old trade's own
/// distances. If the rules would still refuse it, that is said before anything is closed.
async fn position_flip(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
    Json(req): Json<FlipReq>,
) -> Response {
    let Some(snap) = st.engine.snapshot() else {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "no_account_snapshot" })),
        )
            .into_response();
    };
    let Some(pos) = snap.positions.iter().find(|p| p.ticket == ticket) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "position_not_found" })),
        )
            .into_response();
    };
    let spec = snap
        .specs
        .get(&pos.symbol)
        .cloned()
        .or_else(|| SymbolSpec::preset(&pos.symbol))
        .unwrap_or_else(SymbolSpec::xauusd);
    let Some(q) = snap.quotes.get(&pos.symbol) else {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "no_live_quote" })),
        )
            .into_response();
    };
    let ps = talyon_positions::PositionState {
        ticket: pos.ticket,
        side: to_sizing_side(pos.side),
        entry: pos.price_open,
        sl: pos.sl,
        tp: pos.tp,
        volume: pos.volume,
    };
    let health = st.engine.account_health(&snap, Some(&pos.symbol));
    let rules = st.engine.settings().prop_guard;
    // The account as it will be once the old trade is closed.
    let mut after = snap.clone();
    after.positions.retain(|p| p.ticket != ticket);
    let mut chosen = None;
    let mut refused = String::new();
    use talyon_positions::FlipCarry;
    for carry in [
        FlipCarry::Nothing,
        FlipCarry::Stop,
        FlipCarry::StopAndTarget,
    ] {
        let bare = BrokerCommand::Market {
            symbol: pos.symbol.clone(),
            side: from_sizing_side(ps.side.opposite()),
            volume: pos.volume,
            sl: 0.0,
            tp: 0.0,
            comment: "flip".into(),
        };
        let open_risk = crate::entry_preflight::entry_risk(&bare, &after, None, true)
            .map(|(risk, _)| risk)
            .unwrap_or(snap.equity);
        let plan = match talyon_positions::plan_safe_flip(
            &ps,
            talyon_sizing::Quote {
                bid: q.bid,
                ask: q.ask,
            },
            &to_sizing_terms(&spec),
            carry,
            open_risk,
            &rules,
            &health,
        ) {
            Ok(p) => p,
            Err(why) => {
                // The first reason is the one that asked for more than the bare trade.
                if refused.is_empty() {
                    refused = why;
                }
                continue;
            }
        };
        let order = BrokerCommand::Market {
            symbol: pos.symbol.clone(),
            side: from_sizing_side(plan.new_side),
            volume: plan.new_volume,
            sl: plan.new_sl,
            tp: plan.new_tp,
            comment: "flip".into(),
        };
        match st
            .engine
            .rule_refusal(&order, &after, plan.new_risk_cash, plan.new_sl == 0.0)
        {
            Some(why) => {
                if refused.is_empty() {
                    refused = why;
                }
            }
            None => {
                chosen = Some(plan);
                break;
            }
        }
    }
    let Some(plan) = chosen else {
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "error": "reverse_refused",
                "detail": format!("Not reversed, and nothing was closed: {refused}"),
            })),
        )
            .into_response();
    };
    if req.dry_run {
        return Json(json!({ "plan": plan })).into_response();
    }
    // Reverse protection: when hedging is disabled/forbidden, verify before
    // closing `ticket` that no *other* open position on this symbol would
    // block the opposite-side reverse leg. Never close the user's position
    // only to leave them stranded flat.
    let settings = st.engine.settings();
    let new_side = from_sizing_side(plan.new_side);
    if settings.forbid_hedging || !settings.allow_hedging {
        if let Some(blocker) = snap
            .positions
            .iter()
            .find(|p| p.ticket != ticket && p.symbol == pos.symbol && p.side != new_side)
        {
            let open = if blocker.side == Side::Buy {
                "buy"
            } else {
                "sell"
            };
            let msg = format!(
                "Cannot reverse: another {open} on {} (#{}) is open and hedging is off. Close it first, or allow hedging in Settings.",
                pos.symbol, blocker.ticket
            );
            return (
                StatusCode::CONFLICT,
                Json(json!({
                    "error": "hedging_not_allowed",
                    "detail": msg,
                    "plan": plan,
                })),
            )
                .into_response();
        }
    }
    let close = MutateRequest {
        client_mutation_id: format!("flip-close-{}-{}", ticket, now_ms()),
        command: BrokerCommand::ClosePosition {
            ticket,
            volume: None,
        },
        risk_cash: None,
    };
    let open = MutateRequest {
        client_mutation_id: format!("flip-open-{}-{}", ticket, now_ms()),
        command: BrokerCommand::Market {
            symbol: pos.symbol.clone(),
            side: new_side,
            volume: plan.new_volume,
            sl: plan.new_sl,
            tp: plan.new_tp,
            comment: "flip".into(),
        },
        risk_cash: Some(plan.new_risk_cash),
    };
    // Both halves are written down first: if the app stops between them, the trader is told on opening it.
    let both = format!("reverse-{ticket}-{}", now_ms());
    if let Err(e) = st.engine.note_reverse(&both, close.clone(), open.clone()) {
        return crate::api::err(e);
    }
    let close_res = st.engine.mutate(close).await;
    // A close with no answer yet may still go through, and then it is only half of what was asked for.
    let in_doubt = matches!(
        &close_res,
        Err(EngineError::Uncertain(_) | EngineError::Transport(_) | EngineError::Ledger(_))
    );
    if !matches!(&close_res, Ok(r) if r.ok) {
        if in_doubt {
            st.engine.reverse_in_doubt(&both)
        } else {
            st.engine.reverse_came_to(&both, false, false, None)
        }
    }
    match close_res {
        Err(e) => {
            return (
                StatusCode::CONFLICT,
                Json(json!({
                    "error": "reverse_close_failed",
                    "detail": format!("Close leg failed: {e}"),
                })),
            )
                .into_response();
        }
        Ok(r) if !r.ok => {
            let why = if r.error.trim().is_empty() {
                "broker rejected the close leg".to_string()
            } else {
                r.error
            };
            return (
                StatusCode::CONFLICT,
                Json(json!({
                    "error": "reverse_close_rejected",
                    "detail": format!("Close leg rejected: {why}"),
                })),
            )
                .into_response();
        }
        Ok(_) => {}
    }
    // Confirm the closed ticket has actually left the broker book before
    // submitting the reverse leg. Otherwise entry_preflight::hedging sees the
    // stale pre-close snapshot and refuses the reverse leg while the user is
    // already flat.
    let mut close_confirmed = false;
    for attempt in 0..20 {
        let _ = st.engine.refresh_snapshot().await;
        if let Some(fresh) = st.engine.snapshot()
            && !fresh.positions.iter().any(|p| p.ticket == ticket)
        {
            close_confirmed = true;
            break;
        }
        if attempt < 19 {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }
    }
    if !close_confirmed {
        st.engine.reverse_came_to(
            &both,
            true,
            false,
            Some("The account still showed the first trade as open".into()),
        );
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "error": "reverse_close_unconfirmed",
                "detail": format!(
                    "Close was sent for #{ticket}, but the broker book still shows it open. Reverse leg was cancelled to protect your account."
                ),
                "plan": plan,
            })),
        )
            .into_response();
    }
    let open_res = st.engine.one_click(open).await;
    let why = match &open_res {
        Ok(r) => Some(crate::signals::words::reason(&r.error)),
        // No answer is not a no.
        Err(EngineError::Uncertain(_) | EngineError::Transport(_) | EngineError::Ledger(_)) => None,
        Err(e) => Some(crate::signals::words::reason(&e.to_string())),
    };
    st.engine
        .reverse_came_to(&both, true, matches!(&open_res, Ok(r) if r.ok), why);
    match open_res {
        Ok(r) => {
            let _ = st.engine.refresh_snapshot().await;
            Json(json!({ "ok": r.ok, "plan": plan, "result": r })).into_response()
        }
        Err(e) => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": "reverse_open_failed",
                "detail": format!("Your trade was closed, but the other way was not opened: {e}"),
                "plan": plan,
            })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct TrailPreviewReq {
    mode: talyon_positions::TrailMode,
    #[serde(default)]
    apply: bool,
}

async fn position_trail_preview(
    State(st): State<AppState>,
    Path(ticket): Path<i64>,
    Json(req): Json<TrailPreviewReq>,
) -> Response {
    let Some(snap) = st.engine.snapshot() else {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "no_account_snapshot" })),
        )
            .into_response();
    };
    let Some(pos) = snap.positions.iter().find(|p| p.ticket == ticket) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "position_not_found" })),
        )
            .into_response();
    };
    let spec = snap
        .specs
        .get(&pos.symbol)
        .cloned()
        .or_else(|| SymbolSpec::preset(&pos.symbol))
        .unwrap_or_else(SymbolSpec::xauusd);
    let Some(q) = snap.quotes.get(&pos.symbol) else {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "no_live_quote" })),
        )
            .into_response();
    };
    let ps = talyon_positions::PositionState {
        ticket: pos.ticket,
        side: to_sizing_side(pos.side),
        entry: pos.price_open,
        sl: pos.sl,
        tp: pos.tp,
        volume: pos.volume,
    };
    let next_sl = talyon_positions::next_trailing_stop(
        &ps,
        req.mode,
        talyon_sizing::Quote {
            bid: q.bid,
            ask: q.ask,
        },
        &to_sizing_terms(&spec),
    );
    if req.apply {
        if let Some(new_sl) = next_sl {
            let res = st
                .engine
                .mutate(MutateRequest {
                    client_mutation_id: format!("trail-{}-{}", ticket, now_ms()),
                    command: BrokerCommand::ModifyPosition {
                        ticket,
                        sl: new_sl,
                        tp: pos.tp,
                    },
                    risk_cash: None,
                })
                .await;
            return Json(json!({ "next_sl": next_sl, "applied": matches!(&res, Ok(r) if r.ok), "error": res.err().map(|e| e.to_string()) })).into_response();
        }
    }
    Json(json!({ "next_sl": next_sl, "applied": false })).into_response()
}

#[derive(Deserialize)]
struct AnalyticsQuery {
    #[serde(default = "d_days")]
    days: i64,
}
fn d_days() -> i64 {
    30
}

async fn closed_trades_for_analytics(
    st: &AppState,
    days: i64,
) -> Vec<talyon_analytics::ClosedTradeInput> {
    let now = now_ms() / 1000;
    let from = now - days.clamp(1, 365) * 86_400;
    let deals = st
        .engine
        .transport
        .deals(from, now + 60)
        .await
        .unwrap_or_default();
    st.engine.note_stop_fills(&deals);
    let snap = st.engine.snapshot().unwrap_or_default();
    let mut opens: BTreeMap<i64, (i64, f64, bool, String, f64, String)> = BTreeMap::new();
    let mut trades = Vec::new();
    for d in &deals {
        match d.entry {
            DealEntry::In => {
                opens.insert(
                    d.position_id,
                    (
                        d.time,
                        d.price,
                        d.side == crate::model::Side::Buy,
                        d.symbol.clone(),
                        d.volume,
                        d.comment.clone(),
                    ),
                );
            }
            DealEntry::Out | DealEntry::InOut => {
                if let Some((open_t, entry, is_buy, sym, vol, comment)) = opens.get(&d.position_id)
                {
                    let pip = snap
                        .specs
                        .get(sym)
                        .map(|s| s.pip_size())
                        .or_else(|| SymbolSpec::preset(sym).map(|s| s.pip_size()))
                        .unwrap_or(0.1);
                    trades.push(talyon_analytics::ClosedTradeInput {
                        id: d.position_id.to_string(),
                        symbol: sym.clone(),
                        is_buy: *is_buy,
                        open_time: *open_t,
                        close_time: d.time,
                        entry: *entry,
                        exit: d.price,
                        initial_sl: 0.0,
                        volume: *vol,
                        net_pnl: d.net(),
                        pip_size: pip,
                        source: comment.clone(),
                    });
                }
            }
        }
    }
    trades
}

async fn analytics_excursion(
    State(st): State<AppState>,
    Query(q): Query<AnalyticsQuery>,
) -> Json<serde_json::Value> {
    let trades = closed_trades_for_analytics(&st, q.days).await;
    let mut bars_by_sym: BTreeMap<String, Vec<talyon_studies::Bar>> = BTreeMap::new();
    for t in &trades {
        if !bars_by_sym.contains_key(&t.symbol) {
            if let Ok(b) = st.engine.bars.latest(&t.symbol, Timeframe::M5, 3000, None) {
                bars_by_sym.insert(t.symbol.clone(), to_study_bars(&b));
            }
        }
    }
    let summary = talyon_analytics::compute_excursions(&trades, &bars_by_sym);
    Json(json!({ "excursion": summary }))
}

async fn analytics_heatmap(
    State(st): State<AppState>,
    Query(q): Query<AnalyticsQuery>,
) -> Json<serde_json::Value> {
    let trades = closed_trades_for_analytics(&st, q.days).await;
    let heatmap = talyon_analytics::build_heatmap(&trades);
    Json(json!({ "heatmap": heatmap }))
}

#[derive(Deserialize)]
struct ReplaySyncReq {
    base_bars: Vec<talyon_studies::Bar>,
    cursor_time: i64,
    htf_seconds: i64,
    #[serde(default)]
    challenge: Option<ReplayChallengeReq>,
}

#[derive(Deserialize)]
struct ReplayChallengeReq {
    rules: talyon_propguard::PropRuleSet,
    start_balance: f64,
    equity: f64,
    hwm: f64,
    day_start: f64,
}

async fn replay_synced_htf(Json(req): Json<ReplaySyncReq>) -> Json<serde_json::Value> {
    let htf_bars =
        talyon_analytics::synced_htf_bars(&req.base_bars, req.cursor_time, req.htf_seconds);
    let challenge_status = req.challenge.map(|c| {
        talyon_analytics::score_replay_challenge(
            &c.rules,
            c.start_balance,
            c.equity,
            c.hwm,
            c.day_start,
        )
    });
    Json(json!({ "htf_bars": htf_bars, "challenge_status": challenge_status }))
}

#[derive(Deserialize)]
struct ScannerQuery {
    symbols: Option<String>,
    tfs: Option<String>,
}

async fn scanner_matrix(
    State(st): State<AppState>,
    Query(q): Query<ScannerQuery>,
) -> Json<serde_json::Value> {
    let settings = st.engine.settings();
    let symbols: Vec<String> = match q.symbols {
        Some(s) if !s.trim().is_empty() => s
            .split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect(),
        _ => {
            let mut all = settings.symbols.clone();
            for w in &settings.watch_symbols {
                if !all.iter().any(|x| x.eq_ignore_ascii_case(w)) {
                    all.push(w.clone());
                }
            }
            all
        }
    };
    let tfs: Vec<Timeframe> = match q.tfs {
        Some(s) if !s.trim().is_empty() => s.split(',').filter_map(Timeframe::parse).collect(),
        _ => vec![
            Timeframe::M5,
            Timeframe::M15,
            Timeframe::H1,
            Timeframe::H4,
            Timeframe::D1,
        ],
    };
    let mut inputs = Vec::new();
    for sym in &symbols {
        let broker_sym = st.engine.broker_symbol(sym);
        for &tf in &tfs {
            if let Ok(bars) = st.engine.bars.latest(&broker_sym, tf, 120, None) {
                if bars.len() >= 30 {
                    inputs.push(talyon_scanner::ScanInput {
                        symbol: sym.clone(),
                        timeframe: tf.name().to_string(),
                        bars: to_study_bars(&bars),
                    });
                }
            }
        }
    }
    let cells = talyon_scanner::scan_matrix(&inputs);
    Json(
        json!({ "symbols": symbols, "timeframes": tfs.iter().map(|t| t.name()).collect::<Vec<_>>(), "cells": cells }),
    )
}

async fn get_copier_rules(State(st): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({ "rules": st.engine.settings().copier_rules }))
}

#[derive(Deserialize)]
struct PutCopierReq {
    rules: Vec<talyon_copier::FollowerRule>,
}

async fn put_copier_rules(State(st): State<AppState>, Json(req): Json<PutCopierReq>) -> Response {
    let mut s = st.engine.settings();
    s.copier_rules = req.rules;
    match st.engine.update_settings(s) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct CopierPreviewReq {
    master: talyon_copier::MasterFill,
    #[serde(default)]
    follower_equity: Option<f64>,
}

async fn copier_preview(
    State(st): State<AppState>,
    Json(req): Json<CopierPreviewReq>,
) -> Json<serde_json::Value> {
    let rules = st.engine.settings().copier_rules;
    let snap = st.engine.snapshot().unwrap_or_default();
    let avail: Vec<String> = snap.specs.keys().cloned().collect();
    let mut plans = Vec::new();
    for rule in &rules {
        let mapped = talyon_copier::map_symbol(&req.master.symbol, &rule.symbol_overrides, &avail)
            .unwrap_or_else(|| req.master.symbol.clone());
        let spec = snap
            .specs
            .get(&mapped)
            .cloned()
            .or_else(|| SymbolSpec::preset(&mapped))
            .unwrap_or_else(SymbolSpec::xauusd);
        let quote = snap
            .quotes
            .get(&mapped)
            .map(|q| talyon_sizing::Quote {
                bid: q.bid,
                ask: q.ask,
            })
            .unwrap_or(talyon_sizing::Quote {
                bid: req.master.entry_price,
                ask: req.master.entry_price + spec.point * 10.0,
            });
        let mut health = st.engine.account_health(&snap, Some(&mapped));
        if let Some(eq) = req.follower_equity.filter(|v| *v > 0.0) {
            health.equity = eq;
            health.balance = eq;
            health.day_start_equity = eq;
            health.high_water_mark = eq;
            health.day_end_high = eq;
        }
        match talyon_copier::plan_copy(
            &req.master,
            rule,
            &mapped,
            &to_sizing_terms(&spec),
            quote,
            &health,
        ) {
            Ok(plan) => {
                plans.push(json!({ "account_id": rule.account_id, "ok": true, "plan": plan }))
            }
            Err(why) => {
                plans.push(json!({ "account_id": rule.account_id, "ok": false, "reason": why }))
            }
        }
    }
    Json(json!({ "plans": plans }))
}

async fn execution_quality(State(st): State<AppState>) -> Json<serde_json::Value> {
    let samples: Vec<talyon_exec_audit::ExecutionSample> = st
        .engine
        .modular
        .exec_samples
        .lock()
        .unwrap()
        .iter()
        .cloned()
        .collect();
    let scorecards = talyon_exec_audit::scorecards(&samples);
    let planned: Vec<_> = st
        .engine
        .modular
        .planned_fills
        .lock()
        .unwrap()
        .iter()
        .cloned()
        .collect();
    Json(
        json!({ "scorecards": scorecards, "sample_count": samples.len(), "planned_fills": planned }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::AppState;
    use crate::candles::BarStore;
    use crate::engine::Engine;
    use crate::ledger::Ledger;
    use crate::settings::{Settings, TransportConfig};
    use crate::transport::sim::SimTransport;
    use std::sync::Arc;

    async fn flip_harness(allow_hedging: bool) -> (AppState, SimTransport) {
        let sim = SimTransport::new(10_000.0);
        sim.push_tick("XAUUSD", 3800.0, 3800.5, now_ms());
        let mut s = Settings::default();
        s.transport = TransportConfig::Sim;
        s.allow_hedging = allow_hedging;
        s.forbid_hedging = !allow_hedging;
        let ledger = Arc::new(Ledger::open_memory().unwrap());
        ledger.activate_account(1, "Sim").unwrap();
        let engine = Engine::new(
            "test-flip",
            s,
            ledger,
            Arc::new(BarStore::open_memory().unwrap()),
            Arc::new(sim.clone()),
        );
        engine.refresh_snapshot().await.unwrap();
        engine
            .arm(&crate::engine::ArmAck {
                warning_read: true,
                real_account: true,
            })
            .unwrap();
        let telegram = crate::telegram::Controller::new(engine.clone(), None);
        let state = AppState {
            engine,
            token: String::new(),
            data_dir: None,
            telegram,
            backtest_jobs: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        };
        (state, sim)
    }

    #[tokio::test]
    async fn flip_succeeds_with_hedging_disabled_after_refreshing_closed_leg() {
        let (st, _sim) = flip_harness(false).await;
        let open = st
            .engine
            .mutate(MutateRequest {
                client_mutation_id: "seed-buy-1".into(),
                command: BrokerCommand::Market {
                    symbol: "XAUUSD".into(),
                    side: Side::Buy,
                    volume: 0.05,
                    sl: 3790.0,
                    tp: 3820.0,
                    comment: "seed".into(),
                },
                risk_cash: Some(50.0),
            })
            .await
            .unwrap();
        assert!(open.ok, "seed buy should fill: {open:?}");
        st.engine.refresh_snapshot().await.unwrap();
        let buy_ticket = st.engine.snapshot().unwrap().positions[0].ticket;

        let resp = position_flip(
            State(st.clone()),
            Path(buy_ticket),
            Json(FlipReq { dry_run: false }),
        )
        .await;
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "flip must succeed after closing single buy"
        );
        let snap = st.engine.snapshot().unwrap();
        assert_eq!(snap.positions.len(), 1);
        assert_eq!(snap.positions[0].side, Side::Sell);
        assert_ne!(snap.positions[0].ticket, buy_ticket);
        assert_eq!(
            (snap.positions[0].sl, snap.positions[0].tp),
            (0.0, 0.0),
            "no rule asks for a stop or target, so none is added"
        );
    }

    #[tokio::test]
    async fn a_fill_is_recorded_with_its_quote_and_an_unknown_price_stays_unknown() {
        let (st, _sim) = flip_harness(true).await;
        let sent = st.engine.mutate(MutateRequest {
            client_mutation_id: "sample-1".into(),
            command: BrokerCommand::Market {
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.01,
                sl: 3790.0,
                tp: 0.0,
                comment: String::new(),
            },
            risk_cash: Some(10.0),
        });
        assert!(sent.await.unwrap().ok);
        let last = || {
            st.engine
                .modular
                .exec_samples
                .lock()
                .unwrap()
                .back()
                .cloned()
                .unwrap()
        };
        let s = last();
        assert_eq!(
            (s.bid, s.ask, s.requested_price),
            (Some(3800.0), Some(3800.5), 3800.5)
        );
        assert!(
            s.quote_age_ms.is_some_and(|a| (0..60_000).contains(&a)) && s.slippage_pips().is_some()
        );
        // No price from the broker, then no tick when it was sent.
        let quote = st.engine.snapshot().unwrap().quotes["XAUUSD"].clone();
        st.engine.record_execution_sample(
            "Sim",
            "XAUUSD",
            Side::Buy,
            0.01,
            1,
            2,
            3800.5,
            None,
            0.1,
            10.0,
            false,
            Some(&quote),
        );
        assert_eq!((last().fill_price, last().slippage_pips()), (None, None));
        st.engine.record_execution_sample(
            "Sim",
            "XAUUSD",
            Side::Buy,
            0.01,
            1,
            2,
            0.0,
            Some(3800.5),
            0.1,
            10.0,
            false,
            None,
        );
        assert_eq!(
            (last().slippage_pips(), last().quote_age_ms, last().bid),
            (None, None, None)
        );
        let Json(q) = execution_quality(State(st.clone())).await;
        assert_eq!(
            (
                &q["scorecards"][0]["filled_orders"],
                &q["scorecards"][0]["priced_fills"]
            ),
            (&json!(3), &json!(1))
        );
    }

    #[tokio::test]
    async fn fills_of_waiting_orders_and_stops_are_kept_once_and_old_saves_still_load() {
        use crate::model::{AccountSnapshot, Deal, Order, OrderKind, Position};
        let (st, _sim) = flip_harness(true).await;
        let order = |ticket, price, stop_limit| Order {
            ticket,
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyStop,
            volume: 0.1,
            price,
            sl: 0.0,
            tp: 0.0,
            time_setup: 0,
            comment: String::new(),
            stop_limit,
            expiry: 0,
        };
        let trade = |ticket, price_open| Position {
            ticket,
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.1,
            price_open,
            time_open: 50,
            ..Default::default()
        };
        let before = AccountSnapshot {
            server: "Sim".into(),
            orders: vec![
                order(7, 3_810.0, 0.0),
                order(8, 3_820.0, 3_819.0),
                order(9, 3_830.0, 0.0),
            ],
            ..Default::default()
        };
        // 7 filled worse, 8 filled at its limit, 9 was cancelled, 10 was a market order.
        let now = AccountSnapshot {
            server: "Sim".into(),
            positions: vec![trade(7, 3_810.6), trade(8, 3_819.0), trade(10, 3_800.0)],
            ..Default::default()
        };
        st.engine.note_pending_fills(&before, &now);
        st.engine.note_pending_fills(&before, &now);
        let deal = |ticket, entry, side, price, comment: &str| Deal {
            ticket,
            order: 0,
            position_id: 7,
            symbol: "XAUUSD".into(),
            side,
            entry,
            volume: 0.1,
            price,
            profit: 0.0,
            swap: 0.0,
            commission: 0.0,
            time: 90,
            comment: comment.into(),
        };
        let deals = [
            deal(21, DealEntry::Out, Side::Sell, 3_789.2, "[sl 3790.00]"),
            deal(22, DealEntry::Out, Side::Sell, 3_830.0, "by hand"),
            deal(23, DealEntry::In, Side::Buy, 3_810.6, "[sl 1.0]"),
        ];
        st.engine.note_stop_fills(&deals);
        st.engine.note_stop_fills(&deals);
        let kept: Vec<_> = st
            .engine
            .modular
            .planned_fills
            .lock()
            .unwrap()
            .iter()
            .map(|f| (f.kind.clone(), f.ticket, f.asked, f.filled))
            .collect();
        assert_eq!(
            kept,
            [
                ("pending".to_string(), 7, 3_810.0, 3_810.6),
                ("pending".into(), 8, 3_819.0, 3_819.0),
                ("stop".into(), 21, 3_790.0, 3_789.2)
            ]
        );
        let Json(q) = execution_quality(State(st.clone())).await;
        assert_eq!(q["planned_fills"].as_array().unwrap().len(), 3);
        assert_eq!(q["sample_count"], 0, "market orders are averaged apart");
        // Read back after a restart; an account that never saved any starts empty.
        assert_eq!(
            crate::modular::ModularState::load(&st.engine.ledger)
                .planned_fills
                .lock()
                .unwrap()
                .len(),
            3
        );
        assert!(
            crate::modular::ModularState::load(&Ledger::open_memory().unwrap())
                .planned_fills
                .lock()
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_size_ten_times_the_usual_is_asked_about_and_still_goes() {
        let (st, _sim) = flip_harness(true).await;
        let ask = |lots: f64| {
            let st = st.clone();
            async move {
                size_check(
                    State(st),
                    Query(SizeCheckQuery {
                        symbol: "XAUUSD".into(),
                        lots,
                    }),
                )
                .await
                .0
            }
        };
        let send = |id: &'static str, lots: f64| {
            st.engine.one_click(MutateRequest {
                client_mutation_id: id.into(),
                command: BrokerCommand::Market {
                    symbol: "XAUUSD".into(),
                    side: Side::Buy,
                    volume: lots,
                    sl: 0.0,
                    tp: 0.0,
                    comment: String::new(),
                },
                risk_cash: None,
            })
        };
        assert_eq!(ask(0.01).await, json!({ "question": null, "usual": null }));
        for id in ["own-1", "own-2", "own-3"] {
            assert!(send(id, 0.01).await.unwrap().ok);
        }
        assert_eq!(ask(0.09).await["question"], json!(null));
        assert!(
            ask(0.1).await["question"]
                .as_str()
                .unwrap()
                .starts_with("0.1 lots is 10 times your usual size on this market, 0.01 lots.")
        );
        // It only asks: the engine takes the order, and one large trade does not change what is usual.
        assert!(send("own-4", 0.1).await.unwrap().ok);
        for id in ["own-5", "own-6", "own-7", "own-8"] {
            assert!(send(id, 0.1).await.unwrap().ok);
        }
        assert_eq!(
            ask(0.1).await["usual"],
            0.01,
            "said yes to five times in one sitting, and still not usual"
        );
        assert!(ask(0.1).await["question"].is_string());
        assert_eq!(ask(f64::NAN).await["question"], json!(null));
    }

    #[tokio::test]
    async fn a_market_with_no_candles_says_nothing_and_never_guesses() {
        let (st, _sim) = flip_harness(true).await;
        let Json(w) = stop_check(
            State(st.clone()),
            Query(StopCheckQuery {
                symbol: "NOSUCH".into(),
                stop: Some(1.0),
                utc_offset_mins: None,
            }),
        )
        .await;
        assert_eq!(w, json!({ "warnings": [] }));
        let Json(r) = price_range(
            State(st.clone()),
            Query(RangeOf {
                symbol: "XAUUSD".into(),
            }),
        )
        .await;
        assert_eq!(r["on"], crate::price_range::on());
        assert_eq!(r["ranges"], json!([]));
        let (_, missing) = ranges_of(&st, "USOIL").await;
        assert!(
            missing.len() == 3
                && missing[0]["why"]
                    .as_str()
                    .unwrap()
                    .contains("only a range for")
        );
    }

    #[tokio::test]
    async fn limits_in_money_are_kept_and_refuse_a_trade_that_could_break_them() {
        let (st, _sim) = flip_harness(true).await;
        let put = |sent: serde_json::Value| put_propguard(State(st.clone()), Json(sent));
        let mut rules = json!({ "enabled": true, "preset_name": "Custom", "initial_balance": 10_000.0,
            "max_daily_loss_pct": 0.0, "max_total_drawdown_pct": 0.0, "drawdown_kind": "static_initial",
            "consistency_cap_pct": 50.0, "day_reset": "chicago",
            "custom": { "daily_loss": 100.0, "total_loss": 400.0, "trail_day_end": true, "lock_at": 10_000.0, "highest_day_end": 10_300.0 } });
        rules["initial_balance"] = json!(0.0);
        assert_eq!(put(rules.clone()).await.status(), StatusCode::BAD_REQUEST);
        assert!(
            !st.engine.settings().prop_guard.enabled,
            "nothing was saved"
        );
        rules["initial_balance"] = json!(10_000.0);
        assert_eq!(put(rules).await.status(), StatusCode::OK);
        // The day's limit is the nearer one: 9,900 against 10,300 - 400.
        let status = st.engine.prop_guard_status();
        assert_eq!(
            (status.floor, status.total_buffer_cash),
            (Some(9_900.0), 100.0)
        );
        let buy = |id: &str, risk: f64| MutateRequest {
            client_mutation_id: id.into(),
            command: BrokerCommand::Market {
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.01,
                sl: 3790.0,
                tp: 0.0,
                comment: String::new(),
            },
            risk_cash: Some(risk),
        };
        let refused = st.engine.mutate(buy("too-much", 150.0)).await.unwrap_err();
        assert!(refused.to_string().contains("daily loss"), "{refused}");
        assert!(st.engine.mutate(buy("fits", 11.0)).await.unwrap().ok);

        // An app from before these saves the page: they stay.
        let mut old = serde_json::to_value(st.engine.settings().prop_guard).unwrap();
        old.as_object_mut().unwrap().remove("custom");
        old.as_object_mut().unwrap().remove("day_reset");
        assert_eq!(put(old).await.status(), StatusCode::OK);
        let kept = st.engine.settings().prop_guard;
        assert_eq!(kept.custom.unwrap().daily_loss, 100.0);
        assert_eq!(kept.day_reset, talyon_propguard::DayReset::Chicago);

        let best = st.engine.prop_guard_best_day().await.unwrap().unwrap();
        assert_eq!((best.cap_pct, best.best), (50.0, 0.0));
        _sim.deals_time_out(true);
        assert!(
            st.engine.prop_guard_best_day().await.is_err(),
            "a history not read is not an empty one"
        );
    }

    #[tokio::test]
    async fn flip_follows_a_stop_rule_or_says_no_before_closing() {
        let (st, _sim) = flip_harness(false).await;
        let seed = |id: &str, sl: f64| MutateRequest {
            client_mutation_id: id.into(),
            command: BrokerCommand::Market {
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.05,
                sl,
                tp: 0.0,
                comment: String::new(),
            },
            risk_cash: None,
        };
        let flip = |ticket| {
            position_flip(
                State(st.clone()),
                Path(ticket),
                Json(FlipReq { dry_run: false }),
            )
        };
        assert!(st.engine.one_click(seed("bare", 0.0)).await.unwrap().ok);
        st.engine.refresh_snapshot().await.unwrap();
        let bare = st.engine.snapshot().unwrap().positions[0].ticket;
        let rule = crate::rulebook::from_legacy(
            &serde_json::from_value(json!({ "require_stop": true })).unwrap(),
            0,
        )
        .remove(0);
        st.engine.rulebook_add(rule).unwrap();

        // The rule needs a stop and the trade never had one: refused, and still open.
        assert_eq!(flip(bare).await.status(), StatusCode::CONFLICT);
        st.engine.refresh_snapshot().await.unwrap();
        assert_eq!(st.engine.snapshot().unwrap().positions[0].ticket, bare);

        // With a stop of its own, the new trade takes the same distance.
        st.engine
            .mutate(MutateRequest {
                client_mutation_id: "close-bare".into(),
                command: BrokerCommand::ClosePosition {
                    ticket: bare,
                    volume: None,
                },
                risk_cash: None,
            })
            .await
            .unwrap();
        st.engine.refresh_snapshot().await.unwrap();
        assert!(
            st.engine
                .one_click(seed("stopped", 3790.0))
                .await
                .unwrap()
                .ok
        );
        st.engine.refresh_snapshot().await.unwrap();
        let stopped = st.engine.snapshot().unwrap().positions[0].ticket;
        assert_eq!(flip(stopped).await.status(), StatusCode::OK);
        let now = st.engine.snapshot().unwrap().positions[0].clone();
        assert_eq!(now.side, Side::Sell);
        assert!(now.sl > now.price_open, "{now:?}");
        assert_eq!(now.tp, 0.0);
    }

    #[tokio::test]
    async fn flip_refuses_before_closing_when_another_same_side_position_blocks_reverse() {
        let (st, _sim) = flip_harness(false).await;
        for i in 1..=2 {
            let open = st
                .engine
                .mutate(MutateRequest {
                    client_mutation_id: format!("seed-buy-{i}"),
                    command: BrokerCommand::Market {
                        symbol: "XAUUSD".into(),
                        side: Side::Buy,
                        volume: 0.05,
                        sl: 3790.0,
                        tp: 3820.0,
                        comment: "seed".into(),
                    },
                    risk_cash: Some(50.0),
                })
                .await
                .unwrap();
            assert!(open.ok);
            st.engine.refresh_snapshot().await.unwrap();
        }
        let positions_before = st.engine.snapshot().unwrap().positions;
        assert_eq!(positions_before.len(), 2);
        let first_ticket = positions_before[0].ticket;

        let resp = position_flip(
            State(st.clone()),
            Path(first_ticket),
            Json(FlipReq { dry_run: false }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        st.engine.refresh_snapshot().await.unwrap();
        // Neither buy was closed — reverse protection blocked before touching the broker.
        let positions_after = st.engine.snapshot().unwrap().positions;
        assert_eq!(positions_after.len(), 2);
        assert!(positions_after.iter().all(|p| p.side == Side::Buy));
    }
}
