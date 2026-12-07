//! "Meet the traders" over HTTP; the rules are in `crate::traders`.
//!
//! Member routes are 404 while the brand's `trader_profiles` switch is off.
//! A provider edits their own profile (`/v1/me/trader-profile`); staff
//! holding `traders.manage` edit anyone's in their brand, switch on or off.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State as AxState};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{Value, json};

use super::journal::{image_response, limit};
use super::{Actor, ApiError, ApiResult, Caller, State};
use crate::community::{self, Feature};
use crate::store;
use crate::surreal::Key;
use crate::traders;

fn content_type(headers: &HeaderMap) -> String {
    headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string()
}

/// `GET /v1/traders`: my brand's traders.
pub async fn list(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::TraderProfiles)?;
    Ok(Json(json!({"traders": traders::list(&c, &caller.user)?})))
}

/// `GET /v1/traders/:id`: one trader, with bio, learning notes and path.
pub async fn get(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::TraderProfiles)?;
    let t = traders::trader(&c, &caller.user, id)?;
    Ok(Json(
        json!({"trader": traders::view(&c, &caller.user, &t, true)?}),
    ))
}

pub async fn avatar(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::TraderProfiles)?;
    let (kind, bytes) =
        traders::avatar(&c, &caller.user.tenant_id, id)?.ok_or_else(ApiError::not_found)?;
    Ok(image_response(kind, bytes, "private, max-age=300"))
}

// ---- my own ------------------------------------------------------------------------

fn provider(caller: &Caller) -> ApiResult<()> {
    if caller.user.provider {
        Ok(())
    } else {
        Err(ApiError::forbid(
            "only a trader (provider) has a trader profile",
        ))
    }
}

pub async fn mine(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::TraderProfiles)?;
    provider(&caller)?;
    Ok(Json(
        json!({"profile": traders::editable(&c, &caller.user)?}),
    ))
}

/// `PATCH /v1/me/trader-profile {headline?, bio?, specialities?, learning_notes?, path?}`.
pub async fn update_mine(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    limit(&hub.limits.traders_user, &caller, "profile changes")?;
    let p: traders::ProfilePatch =
        serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let mut c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::TraderProfiles)?;
    provider(&caller)?;
    let tx = c.transaction()?;
    traders::update(&tx, &caller.user.tenant_id, caller.user.id, p)?;
    tx.commit()?;
    hub.mirror.note(Key::Trader(caller.user.id));
    Ok(Json(
        json!({"profile": traders::editable(&c, &caller.user)?}),
    ))
}

pub async fn put_my_avatar(
    AxState(hub): AxState<State>,
    caller: Caller,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    limit(&hub.limits.traders_user, &caller, "profile changes")?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::TraderProfiles)?;
    provider(&caller)?;
    let url = traders::set_avatar(
        &c,
        &caller.user.tenant_id,
        caller.user.id,
        &body,
        &content_type(&headers),
    )?;
    hub.mirror.note(Key::Trader(caller.user.id));
    Ok(Json(json!({"avatar_url": url})))
}

pub async fn delete_my_avatar(
    AxState(hub): AxState<State>,
    caller: Caller,
) -> ApiResult<Json<Value>> {
    limit(&hub.limits.traders_user, &caller, "profile changes")?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::TraderProfiles)?;
    provider(&caller)?;
    traders::remove_avatar(&c, &caller.user.tenant_id, caller.user.id)?;
    hub.mirror.note(Key::Trader(caller.user.id));
    Ok(Json(json!({"avatar_url": null})))
}

// ---- staff ------------------------------------------------------------------------------

fn target(c: &crate::storage::Connection, a: &Actor, id: i64) -> ApiResult<store::User> {
    store::user_in(c, &a.tenant, id)?.ok_or_else(ApiError::not_found)
}

/// `GET /v1/admin/traders`: the brand's providers, with their profiles as stored.
pub async fn admin_list(AxState(hub): AxState<State>, a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let mut out = Vec::new();
    for u in store::list_users(&c, &a.tenant, "")?
        .into_iter()
        .filter(|u| u.provider)
    {
        out.push(traders::editable(&c, &u)?);
    }
    Ok(Json(
        json!({"traders": out, "enabled": community::enabled(&c, &a.tenant, Feature::TraderProfiles)?}),
    ))
}

pub async fn admin_get(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let u = target(&c, &a, id)?;
    Ok(Json(json!({"profile": traders::editable(&c, &u)?})))
}

pub async fn admin_update(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let p: traders::ProfilePatch =
        serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let mut c = hub.db.lock().unwrap();
    let u = target(&c, &a, id)?;
    let tx = c.transaction()?;
    traders::update(&tx, &a.tenant, u.id, p)?;
    store::audit(
        &tx,
        &a.tenant,
        Some(a.id()),
        "trader.profile",
        &format!("user:{id}"),
        json!({}),
    )?;
    tx.commit()?;
    hub.mirror.note(Key::Trader(id));
    Ok(Json(json!({"profile": traders::editable(&c, &u)?})))
}

pub async fn admin_put_avatar(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let u = target(&c, &a, id)?;
    let url = traders::set_avatar(&c, &a.tenant, u.id, &body, &content_type(&headers))?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "trader.avatar",
        &format!("user:{id}"),
        json!({"bytes": body.len()}),
    )?;
    hub.mirror.note(Key::Trader(id));
    Ok(Json(json!({"avatar_url": url})))
}

pub async fn admin_delete_avatar(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let u = target(&c, &a, id)?;
    traders::remove_avatar(&c, &a.tenant, u.id)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "trader.avatar",
        &format!("user:{id}"),
        json!({"removed": true}),
    )?;
    hub.mirror.note(Key::Trader(id));
    Ok(Json(json!({"avatar_url": null})))
}
