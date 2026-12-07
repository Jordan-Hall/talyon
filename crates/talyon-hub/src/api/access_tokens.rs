//! `/v1/me/access-tokens`: a member's own tokens for MCP tools. Making one
//! needs the password; an access token can never make another.

use axum::Json;
use axum::extract::{Path, State as AxState};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, Caller, State};
use crate::access_tokens as tokens;
use crate::store;

pub async fn list(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"tokens": tokens::list(&c, caller.user.id, hub.now_ms())?, "scopes": tokens::SCOPES, "max_days": tokens::MAX_DAYS}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Create {
    password: String,
    name: String,
    scopes: Vec<String>,
    days: i64,
}

pub async fn create(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<Create>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    super::journal::limit(
        &hub.limits.token_changes_user,
        &caller,
        "access token changes",
    )?;
    super::security::confirm_password(&hub, &caller.user, req.password).await?;
    let c = hub.db.lock().unwrap();
    // The password check ran outside the lock: a sign-out or a password change
    // in that time ends this session, and it may not leave a token behind.
    let still = store::user_by_id(&c, caller.user.id)?
        .is_some_and(|u| u.active() && u.password_hash == caller.user.password_hash)
        && store::family_live(&c, &caller.claims.fam)?;
    if !still {
        return Err(ApiError::unauthorized());
    }
    let (secret, id) = tokens::create(
        &c,
        &caller.user,
        &req.name,
        &req.scopes,
        req.days,
        hub.now_ms(),
    )?
    .map_err(ApiError::bad)?;
    store::audit(
        &c,
        &caller.user.tenant_id,
        Some(caller.user.id),
        "access_token.create",
        &format!("access_token:{id}"),
        json!({"scopes": req.scopes, "days": req.days}),
    )?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"token": secret, "id": id})),
    ))
}

pub async fn delete(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    super::journal::limit(
        &hub.limits.token_changes_user,
        &caller,
        "access token changes",
    )?;
    let c = hub.db.lock().unwrap();
    if !tokens::delete(&c, caller.user.id, id)? {
        return Err(ApiError::not_found());
    }
    store::audit(
        &c,
        &caller.user.tenant_id,
        Some(caller.user.id),
        "access_token.delete",
        &format!("access_token:{id}"),
        json!({}),
    )?;
    Ok(Json(json!({"deleted": id})))
}
