//! Authenticated diagnostics, policy controls and reviewed EXISTING-trade management.
use super::transport::{SupervisedTransport, account_key, estimate};
use super::{Policy, Status};
use crate::engine::{Engine, EngineError, MobileTradeRequest, OverrideRequest, now_ms};
use crate::model::BrokerCommand;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

#[derive(Clone)]
struct Context {
    engine: Arc<Engine>,
    supervised: Arc<SupervisedTransport>,
    token: String,
}

pub fn router(engine: Arc<Engine>, supervised: Arc<SupervisedTransport>, token: String) -> Router {
    let context = Context {
        engine,
        supervised,
        token,
    };
    Router::new()
        .route("/execution", get(status))
        .route(
            "/execution/low-account-override",
            get(low_override).put(set_low_override),
        )
        .route("/execution/trade-action", post(trade_action))
        .route("/execution/policy", get(policy).put(set_policy))
        .route("/execution/preview", post(preview))
        .route("/execution/pause", post(pause))
        .route("/execution/resume", post(resume))
        .route("/execution/reconcile", post(reconcile))
        .route_layer(middleware::from_fn_with_state(context.clone(), auth))
        .with_state(context)
}

async fn auth(
    State(context): State<Context>,
    headers: HeaderMap,
    request: axum::extract::Request,
    next: middleware::Next,
) -> Response {
    let valid = context.token.is_empty()
        || headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|token| crate::api::tokens_equal(token, &context.token));
    if valid {
        next.run(request).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"unauthorized"})),
        )
            .into_response()
    }
}
fn error(status: StatusCode, message: impl ToString) -> Response {
    (status, Json(json!({"error":message.to_string()}))).into_response()
}
fn snapshot_key(context: &Context) -> std::result::Result<String, Response> {
    context
        .engine
        .snapshot()
        .map(|s| account_key(&s))
        .ok_or_else(|| error(StatusCode::CONFLICT, "account_not_observed"))
}
fn read(context: &Context) -> std::result::Result<Status, Response> {
    context
        .supervised
        .journal
        .status(&snapshot_key(context)?, now_ms())
        .map_err(|e| error(StatusCode::SERVICE_UNAVAILABLE, e))
}
async fn status(State(context): State<Context>) -> Response {
    match read(&context) {
        Ok(s) => Json(s).into_response(),
        Err(e) => e,
    }
}
async fn policy(State(context): State<Context>) -> Response {
    match read(&context) {
        Ok(s) => Json(s.account.policy).into_response(),
        Err(e) => e,
    }
}
async fn set_policy(State(context): State<Context>, Json(policy): Json<Policy>) -> Response {
    let _control = context.supervised.control.lock().await;
    if context.engine.armed() {
        return error(
            StatusCode::CONFLICT,
            "disarm_before_changing_execution_policy",
        );
    }
    let key = match snapshot_key(&context) {
        Ok(k) => k,
        Err(e) => return e,
    };
    if let Err(e) = context.supervised.journal.set_policy(&key, &policy) {
        return error(StatusCode::BAD_REQUEST, e);
    }
    match read(&context) {
        Ok(s) => Json(s).into_response(),
        Err(e) => e,
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pause {
    reason: String,
}
async fn pause(State(context): State<Context>, Json(request): Json<Pause>) -> Response {
    let _control = context.supervised.control.lock().await;
    let key = match snapshot_key(&context) {
        Ok(k) => k,
        Err(e) => return e,
    };
    if let Err(e) = context.supervised.journal.pause(&key, &request.reason) {
        return error(StatusCode::BAD_REQUEST, e);
    }
    // Entry-only pause: broker protective orders and management keep running.
    match read(&context) {
        Ok(s) => Json(s).into_response(),
        Err(e) => e,
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resume {
    acknowledge: bool,
}
async fn resume(State(context): State<Context>, Json(request): Json<Resume>) -> Response {
    if !request.acknowledge {
        return error(StatusCode::BAD_REQUEST, "explicit_acknowledgement_required");
    }
    let _control = context.supervised.control.lock().await;
    let key = match snapshot_key(&context) {
        Ok(k) => k,
        Err(e) => return e,
    };
    if let Err(e) = context.supervised.journal.resume(&key) {
        return error(StatusCode::SERVICE_UNAVAILABLE, e);
    }
    match read(&context) {
        Ok(s) => Json(s).into_response(),
        Err(e) => e,
    }
}
async fn preview(State(context): State<Context>, Json(command): Json<BrokerCommand>) -> Response {
    let Some(snapshot) = context.engine.snapshot() else {
        return error(StatusCode::CONFLICT, "account_not_observed");
    };
    let state = match read(&context) {
        Ok(s) => s,
        Err(e) => return e,
    };
    match estimate(&command, &snapshot, &state.account.policy) {
        Ok(cost) => Json(json!({"estimate":cost, "snapshot_ms":snapshot.timestamp_ms,
            "currency":snapshot.currency, "places_order":false,
            "note":"Estimated execution costs and target distance, not expected profitability or a margin check."})).into_response(),
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}
async fn reconcile(State(context): State<Context>) -> Response {
    // Never acquire transport control before the engine dispatch lock: a send
    // acquires these in the opposite order. Reconciliation sends no new order.
    match context.engine.reconcile_uncertain().await {
        Ok(core_resolved) => {
            let _control = context.supervised.control.lock().await;
            let key = match snapshot_key(&context) {
                Ok(k) => k,
                Err(e) => return e,
            };
            // Hand it the live book so an attempt the ledger cannot explain
            // can still be settled against what the broker actually holds.
            let snap = context.engine.snapshot();
            match context.supervised.reconcile_journal(&key, snap.as_ref()) {
                Ok(journal_resolved) => {
                    Json(json!({"core_resolved":core_resolved,"journal_resolved":journal_resolved}))
                        .into_response()
                }
                Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e),
            }
        }
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e),
    }
}

fn mobile_error(e: EngineError) -> Response {
    let (status, code) = match &e {
        EngineError::Uncertain(_) => (StatusCode::CONFLICT, "uncertain"),
        EngineError::Invalid(_) => (StatusCode::UNPROCESSABLE_ENTITY, "review_required"),
        EngineError::NotArmed => (StatusCode::CONFLICT, "not_armed"),
        EngineError::Stale(_) | EngineError::StaleQuote(_) => (StatusCode::CONFLICT, "stale_state"),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "broker_or_storage_error"),
    };
    (status, Json(json!({"error":code,"detail":e.to_string()}))).into_response()
}
async fn low_override(State(c): State<Context>) -> Response {
    match c.engine.low_account_override_status() {
        Ok(s) => Json(s).into_response(),
        Err(e) => mobile_error(e),
    }
}
async fn set_low_override(State(c): State<Context>, Json(r): Json<OverrideRequest>) -> Response {
    match c.engine.set_low_account_override(r).await {
        Ok(s) => Json(s).into_response(),
        Err(e) => mobile_error(e),
    }
}
async fn trade_action(State(c): State<Context>, Json(r): Json<MobileTradeRequest>) -> Response {
    match c.engine.mobile_trade_action(r).await {
        Ok(s) => Json(s).into_response(),
        Err(e) => mobile_error(e),
    }
}
