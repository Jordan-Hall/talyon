//! Price alerts over HTTP; the rules are in `crate::price_alerts`.
//!
//! Every route is the caller's own (SelfUser) and reads by their user id
//! only: `X-Tenant` does nothing and no capability opens another member's
//! alerts. Alerts are for every signed-in member; an order-flow alert also
//! needs the brand's `orderflow` switch.

use axum::Json;
use axum::extract::{Path, State as AxState};
use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, Caller, State};
use crate::price_alerts::{self as alerts, ClaimIn, Refusal};

fn writes(hub: &State, caller: &Caller) -> ApiResult<()> {
    super::journal::limit(&hub.limits.alerts_user, caller, "price alert changes")
}

fn refused(r: Refusal) -> ApiError {
    match r {
        Refusal::Bad(m) => ApiError::bad(m),
        Refusal::NotFound => ApiError::not_found(),
        Refusal::Db(e) => e.into(),
    }
}

/// `GET /v1/me/alerts`: my alerts, with where each stands.
pub async fn list(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let orderflow = crate::orderflow::btc_allowed(
        &c,
        &hub.btc_users(),
        caller.user.id,
        &caller.user.tenant_id,
    )?;
    let now = hub.now_ms();
    let mut list = alerts::list(&c, &caller.user, now)?;
    alerts::mark_flow_paused(&mut list, hub.alert_flow_live(now));
    Ok(Json(json!({"alerts": list, "orderflow": orderflow})))
}

/// `POST /v1/me/alerts`: a new alert from any device.
pub async fn create(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(v): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    writes(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    let orderflow = crate::orderflow::btc_allowed(
        &c,
        &hub.btc_users(),
        caller.user.id,
        &caller.user.tenant_id,
    )?;
    let now = hub.now_ms();
    let rule = alerts::create(&c, &caller.user, v, orderflow, now).map_err(refused)?;
    let out = alerts::one(&c, &caller.user, &rule.id, now)?.ok_or_else(ApiError::not_found)?;
    Ok((StatusCode::CREATED, Json(json!({"alert": out}))))
}

/// `PUT /v1/me/alerts/:id`: edit, pause, resume or move; a new version.
pub async fn update(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    let orderflow = crate::orderflow::btc_allowed(
        &c,
        &hub.btc_users(),
        caller.user.id,
        &caller.user.tenant_id,
    )?;
    let now = hub.now_ms();
    let rule = alerts::update(&c, &caller.user, &id, v, orderflow, now).map_err(refused)?;
    let out = alerts::one(&c, &caller.user, &rule.id, now)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({"alert": out})))
}

/// `DELETE /v1/me/alerts/:id`.
pub async fn delete(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    if alerts::delete(&c, &caller.user, &id)? {
        Ok(Json(json!({"deleted": id})))
    } else {
        Err(ApiError::not_found())
    }
}

/// `POST /v1/me/alerts/:id/claim`: "this fired here; should I notify?"
/// The first claim of one move answers `notify: true`; the rest `false`.
pub async fn claim(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let input: ClaimIn = serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    let out =
        alerts::claim(&tx, caller.user.id, &id, &input, "device", hub.now_ms()).map_err(refused)?;
    tx.commit()?;
    Ok(Json(json!(out)))
}
