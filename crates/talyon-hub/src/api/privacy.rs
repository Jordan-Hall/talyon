//! UK GDPR routes (crate::privacy): a member downloads their data or deletes
//! their account; owners (users.manage) answer a subject-access request or
//! erase a user of their brand. Audit rows carry ids only.

use axum::Json;
use axum::extract::{Path, State as AxState};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Actor, ApiError, ApiResult, Caller, State};
use crate::privacy::{self, By, EraseError};
use crate::store;
use crate::surreal::Key;

/// What a member types to delete their account.
pub const MEMBER_CONFIRM: &str = "DELETE";
/// What staff type to erase a user.
pub const STAFF_CONFIRM: &str = "ERASE";

fn download(v: Value, user: i64) -> Response {
    let body = serde_json::to_vec_pretty(&v).unwrap_or_default();
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"my-data-{user}.json\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        body,
    )
        .into_response()
}

/// GET /v1/me/stats-consent: whether this user allows their closed trades to
/// be included in strictly anonymised platform performance aggregates.
pub async fn get_stats_consent(
    AxState(hub): AxState<State>,
    caller: Caller,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let enabled = crate::privacy::stats_consent(&c, caller.user.id);
    Ok(Json(json!({ "share_anonymized_stats": enabled })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatsConsentReq {
    share_anonymized_stats: bool,
}

/// PUT /v1/me/stats-consent: opt in or opt out of anonymised platform performance stats.
pub async fn put_stats_consent(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<StatsConsentReq>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    crate::privacy::set_stats_consent(&c, caller.user.id, req.share_anonymized_stats)?;
    store::audit(
        &c,
        &caller.user.tenant_id,
        Some(caller.user.id),
        "privacy.stats_consent",
        &format!("user:{}", caller.user.id),
        json!({ "share_anonymized_stats": req.share_anonymized_stats }),
    )?;
    Ok(Json(
        json!({ "share_anonymized_stats": req.share_anonymized_stats }),
    ))
}

/// GET /v1/me/data: everything about the caller, as a JSON download.
pub async fn my_data(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Response> {
    let u = &caller.user;
    if !hub
        .limits
        .privacy_user
        .allow(&format!("export\u{0}{}", u.id))
    {
        return Err(ApiError::too_many());
    }
    let c = hub.db.lock().unwrap();
    let v =
        privacy::export(&c, &u.tenant_id, u.id, hub.now_ms())?.ok_or_else(ApiError::not_found)?;
    store::audit(
        &c,
        &u.tenant_id,
        Some(u.id),
        "account.export",
        &format!("user:{}", u.id),
        json!({"by": "member"}),
    )?;
    Ok(download(v, u.id))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteMe {
    password: String,
    confirm: String,
}

/// POST /v1/me/delete: the caller's password and "DELETE" erase their account.
pub async fn delete_me(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<DeleteMe>,
) -> ApiResult<Json<Value>> {
    let u = caller.user.clone();
    if req.confirm.trim() != MEMBER_CONFIRM {
        return Err(ApiError::bad(format!("type {MEMBER_CONFIRM} to confirm")));
    }
    if !hub
        .limits
        .privacy_user
        .allow(&format!("erase\u{0}{}", u.id))
    {
        return Err(ApiError::too_many());
    }
    let stored = u.password_hash.clone();
    let ok =
        tokio::task::spawn_blocking(move || crate::auth::verify_password(&req.password, &stored))
            .await
            .map_err(|_| ApiError::bad("could not check the password"))?;
    if !ok {
        // 400, not 401: a wrong password must not look like a lapsed session.
        return Err(ApiError::bad("password is wrong"));
    }
    let done = erase_now(&hub, &u.tenant_id, u.id, By::TheMember, Some(u.id))?;
    after_erase(&hub, &u.tenant_id).await;
    Ok(Json(json!({"ok": true, "erased": done})))
}

/// GET /v1/admin/users/:id/data: a subject-access request, answered by staff.
pub async fn user_data(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    if !hub
        .limits
        .privacy_user
        .allow(&format!("staff-export\u{0}{}", a.id()))
    {
        return Err(ApiError::too_many());
    }
    let c = hub.db.lock().unwrap();
    super::admin::touchable(&c, &a, id)?;
    let v = privacy::export(&c, &a.tenant, id, hub.now_ms())?.ok_or_else(ApiError::not_found)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "account.export",
        &format!("user:{id}"),
        json!({"by": "staff"}),
    )?;
    Ok(download(v, id))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EraseReq {
    confirm: String,
}

/// POST /v1/admin/users/:id/erase: staff erase a user of their brand.
pub async fn erase_user(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(req): Json<EraseReq>,
) -> ApiResult<Json<Value>> {
    if req.confirm.trim() != STAFF_CONFIRM {
        return Err(ApiError::bad(format!("type {STAFF_CONFIRM} to confirm")));
    }
    {
        let c = hub.db.lock().unwrap();
        super::admin::touchable(&c, &a, id)?;
    }
    let done = erase_now(&hub, &a.tenant, id, By::Staff, Some(a.id()))?;
    after_erase(&hub, &a.tenant).await;
    Ok(Json(json!({"ok": true, "erased": done})))
}

fn erase_now(
    hub: &State,
    tenant: &str,
    user: i64,
    by: By,
    actor: Option<i64>,
) -> ApiResult<privacy::Erased> {
    let done = {
        let c = hub.db.lock().unwrap();
        privacy::erase(&c, tenant, user, by, actor, hub.now_ms()).map_err(|e| match e {
            EraseError::NotFound => ApiError::not_found(),
            EraseError::LastOwner => ApiError::conflict(
                "the brand's last owner cannot be erased; hand the brand to another owner first",
            ),
            EraseError::Db(e) => {
                tracing::error!("erase: {e}");
                ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
        })?
    };
    hub.fanout.disconnect(user);
    hub.mirror.note(Key::User(user));
    hub.mirror.note(Key::Trader(user));
    for &m in &done.meetups {
        hub.mirror.note(Key::Meetup(m));
    }
    for &s in &done.live_sessions {
        hub.mirror.note(Key::LiveSession(s));
    }
    Ok(done)
}

/// Out of the brand's Telegram groups, then forget the memberships.
async fn after_erase(hub: &State, tenant: &str) {
    crate::telegram::reconcile(hub, tenant).await;
    let c = hub.db.lock().unwrap();
    let _ = privacy::forget_removed_members(&c, tenant);
}
