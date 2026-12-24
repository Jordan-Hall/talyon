//! HTTP handlers for Hub-Backed Multi-Account Paper Practice Accounts (`/v1/paper/*`).

use axum::Json;
use axum::extract::{Path, State as AxState};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, Caller, State};
use crate::paper::{self, CreateAccountInput, PlaceOrderInput, UpdateAccountInput};

/// `GET /v1/paper/accounts`: list the signed-in member's paper practice accounts + live Bid/Ask quotes.
pub async fn list(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    let live = hub.public_market_quotes(now_ms);
    let c = hub.db.lock().unwrap();
    let accounts = paper::list_accounts(&c, &caller.user.tenant_id, caller.user.id, &live, now_ms)?;
    let symbols = paper::quotes_json(&live);
    Ok(Json(json!({ "accounts": accounts, "symbols": symbols })))
}

/// `POST /v1/paper/accounts`: create a new personal or Prop-Challenge paper practice account.
pub async fn create(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(input): Json<CreateAccountInput>,
) -> ApiResult<Json<Value>> {
    if input.name.trim().is_empty() || input.name.trim().len() > 80 {
        return Err(ApiError::bad("Account name must be 1 to 80 characters."));
    }
    let now_ms = hub.now_ms();
    let live = hub.public_market_quotes(now_ms);
    let c = hub.db.lock().unwrap();
    let existing = paper::list_accounts(&c, &caller.user.tenant_id, caller.user.id, &live, now_ms)?;
    if existing.len() >= 10 {
        return Err(ApiError::bad(
            "You may keep up to 10 paper practice accounts at once.",
        ));
    }
    let id = paper::create_account(&c, &caller.user.tenant_id, caller.user.id, &input, now_ms)?;
    let accounts = paper::list_accounts(&c, &caller.user.tenant_id, caller.user.id, &live, now_ms)?;
    Ok(Json(json!({ "ok": true, "id": id, "accounts": accounts })))
}

/// `PATCH /v1/paper/accounts/:id`: update leverage, account balance, name, currency, or PropGuard limits.
pub async fn update(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Json(input): Json<UpdateAccountInput>,
) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    let live = hub.public_market_quotes(now_ms);
    let c = hub.db.lock().unwrap();
    let found = paper::update_account(
        &c,
        &caller.user.tenant_id,
        caller.user.id,
        id,
        &input,
        &live,
        now_ms,
    )
    .map_err(ApiError::bad)?;
    if !found {
        return Err(ApiError::not_found());
    }
    let accounts = paper::list_accounts(&c, &caller.user.tenant_id, caller.user.id, &live, now_ms)?;
    Ok(Json(json!({ "ok": true, "accounts": accounts })))
}

/// `DELETE /v1/paper/accounts/:id`: delete one paper account.
pub async fn delete(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    if !paper::delete_account(&c, &caller.user.tenant_id, caller.user.id, id)? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "ok": true })))
}

/// `POST /v1/paper/accounts/:id/reset`: reset paper account balance, open positions, and PropGuard state.
pub async fn reset(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    let live = hub.public_market_quotes(now_ms);
    let c = hub.db.lock().unwrap();
    if !paper::reset_account(&c, &caller.user.tenant_id, caller.user.id, id, now_ms)? {
        return Err(ApiError::not_found());
    }
    let accounts = paper::list_accounts(&c, &caller.user.tenant_id, caller.user.id, &live, now_ms)?;
    Ok(Json(json!({ "ok": true, "accounts": accounts })))
}

/// `POST /v1/paper/accounts/:id/orders`: open a paper position, or leave an order
/// waiting when `price` is given. A stop and target are optional.
pub async fn place_order(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Json(input): Json<PlaceOrderInput>,
) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    let live = hub.public_market_quotes(now_ms);
    let c = hub.db.lock().unwrap();
    let res = paper::place(
        &c,
        &caller.user.tenant_id,
        caller.user.id,
        id,
        &input,
        &live,
        now_ms,
    )
    .map_err(ApiError::bad)?;
    let accounts = paper::list_accounts(&c, &caller.user.tenant_id, caller.user.id, &live, now_ms)?;
    Ok(Json(json!({ "result": res, "accounts": accounts })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModifyPosReq {
    #[serde(default)]
    pub sl: Option<f64>,
    #[serde(default)]
    pub tp: Option<f64>,
    #[serde(default)]
    pub move_to_be: bool,
}

/// `PATCH /v1/paper/accounts/:id/positions/:pos_id`: update SL/TP or move to breakeven.
pub async fn modify_position(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path((id, pos_id)): Path<(i64, i64)>,
    Json(req): Json<ModifyPosReq>,
) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    let live = hub.public_market_quotes(now_ms);
    let c = hub.db.lock().unwrap();
    let res = paper::modify_position(
        &c,
        &caller.user.tenant_id,
        caller.user.id,
        id,
        pos_id,
        req.sl,
        req.tp,
        req.move_to_be,
        &live,
    )
    .map_err(ApiError::bad)?;
    let accounts = paper::list_accounts(&c, &caller.user.tenant_id, caller.user.id, &live, now_ms)?;
    Ok(Json(json!({ "result": res, "accounts": accounts })))
}

/// `GET /v1/paper/accounts/:id/config`: the account's own rules and settings.
pub async fn get_config(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let config = paper::config(&c, &caller.user.tenant_id, caller.user.id, id)
        .map_err(ApiError::bad)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(
        json!({ "config": config, "defaults": super::account_config::defaults() }),
    ))
}

/// `PUT /v1/paper/accounts/:id/config`: save them over the version last read;
/// 409 when another device saved first, as for an MT5 account.
pub async fn put_config(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Json(req): Json<super::account_config::MemberPutReq>,
) -> ApiResult<Response> {
    let c = hub.db.lock().unwrap();
    let (tenant, user) = (&caller.user.tenant_id, caller.user.id);
    let current = paper::config(&c, tenant, user, id)
        .map_err(ApiError::bad)?
        .ok_or_else(ApiError::not_found)?;
    let saved = paper::put_config(
        &c,
        tenant,
        user,
        id,
        req.base_version.unwrap_or(current.version),
        &req.settings,
        req.rulebook.as_ref().unwrap_or(&current.rulebook),
    )
    .map_err(ApiError::bad)?;
    Ok(match saved {
        Some(config) => Json(json!({ "config": config })).into_response(),
        None => (
            StatusCode::CONFLICT,
            Json(json!({ "error": "version_conflict", "current": current })),
        )
            .into_response(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModifyOrderReq {
    #[serde(default)]
    pub price: Option<f64>,
    #[serde(default)]
    pub sl: Option<f64>,
    #[serde(default)]
    pub tp: Option<f64>,
}

/// `PATCH /v1/paper/accounts/:id/orders/:order_id`: move a waiting order or its stop and target.
pub async fn modify_order(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path((id, order_id)): Path<(i64, i64)>,
    Json(req): Json<ModifyOrderReq>,
) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    let live = hub.public_market_quotes(now_ms);
    let c = hub.db.lock().unwrap();
    let (tenant, user) = (&caller.user.tenant_id, caller.user.id);
    let res = paper::modify_order(
        &c, tenant, user, id, order_id, req.price, req.sl, req.tp, &live,
    )
    .map_err(ApiError::bad)?;
    let accounts = paper::list_accounts(&c, tenant, user, &live, now_ms)?;
    Ok(Json(json!({ "result": res, "accounts": accounts })))
}

/// `DELETE /v1/paper/accounts/:id/orders/:order_id`: cancel a waiting order.
pub async fn cancel_order(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path((id, order_id)): Path<(i64, i64)>,
) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    let live = hub.public_market_quotes(now_ms);
    let c = hub.db.lock().unwrap();
    let (tenant, user) = (&caller.user.tenant_id, caller.user.id);
    let res = paper::cancel_order(&c, tenant, user, id, order_id).map_err(ApiError::bad)?;
    let accounts = paper::list_accounts(&c, tenant, user, &live, now_ms)?;
    Ok(Json(json!({ "result": res, "accounts": accounts })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosePosReq {
    #[serde(default = "d_100")]
    pub close_pct: f64,
    #[serde(default)]
    pub exit_price: Option<f64>,
    #[serde(default)]
    pub reason: String,
}
fn d_100() -> f64 {
    100.0
}

/// `POST /v1/paper/accounts/:id/positions/:pos_id/close`: full or partial close a paper position.
pub async fn close_position(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path((id, pos_id)): Path<(i64, i64)>,
    Json(req): Json<ClosePosReq>,
) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    // Server always settles against authoritative live quotes; field kept for request compatibility.
    let _ = req.exit_price;
    let live = hub.public_market_quotes(now_ms);
    let c = hub.db.lock().unwrap();
    let res = paper::close_position(
        &c,
        &caller.user.tenant_id,
        caller.user.id,
        id,
        pos_id,
        req.close_pct,
        None,
        &req.reason,
        &live,
        now_ms,
    )
    .map_err(ApiError::bad)?;
    let accounts = paper::list_accounts(&c, &caller.user.tenant_id, caller.user.id, &live, now_ms)?;
    Ok(Json(json!({ "result": res, "accounts": accounts })))
}
