//! Per-account 2-way config sync HTTP handlers.
//!
//! - Member routes (`Access::SelfUser`, in `OPEN_ROUTES`):
//!   - `GET /v1/accounts/:id/config`
//!   - `PUT /v1/accounts/:id/config`
//!   Strictly check `account.user_id == caller.user.id`.
//! - Targeted admin routes (`Access::Cap`):
//!   - `GET /v1/admin/accounts/:id/config` (`Cap::AccountsView`)
//!   - `PUT /v1/admin/accounts/:id/config` (`Cap::UsersManage`)
//!   Scoped to `actor.tenant` and ONE specific `account_id`, pushing a live
//!   `account_config` notice to that user's stream so ONLY that account syncs.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State as AxState};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Actor, ApiError, ApiResult, Caller, State};
use crate::account_config::{self, AccountConfig, PutError, PutInput};
use crate::fanout::Frame;
use crate::store::{self, Account};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberPutReq {
    #[serde(default)]
    pub base_version: Option<i64>,
    pub settings: Value,
    #[serde(default)]
    pub rulebook: Option<Value>,
    #[serde(default)]
    pub note: Option<String>,
    /// `"client"` (default) or `"web"`.
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminPutReq {
    #[serde(default)]
    pub base_version: Option<i64>,
    #[serde(default)]
    pub force: bool,
    pub settings: Value,
    #[serde(default)]
    pub rulebook: Option<Value>,
    #[serde(default)]
    pub note: Option<String>,
}

fn own_account(c: &crate::storage::Connection, caller: &Caller, id: i64) -> ApiResult<Account> {
    store::account_in(c, &caller.user.tenant_id, id)?
        .filter(|a| a.user_id == caller.user.id)
        .ok_or_else(ApiError::not_found)
}

/// Broadcast a live sync notice to ONLY `acct.user_id` over `/v1/stream`, and
/// hydrate any active browser trading session bound to `acct.id`.
pub(crate) fn notify_updated(hub: &State, acct: &Account, cfg: &AccountConfig) {
    let payload = json!({
        "type": "account_config",
        "account_id": cfg.account_id,
        "login": cfg.login,
        "server": cfg.server,
        "version": cfg.version,
        "updated_ms": cfg.updated_ms,
        "updated_by": cfg.updated_by,
        "note": cfg.note,
    })
    .to_string();
    let _ = hub.fanout.deliver(
        &[acct.user_id],
        Frame::Notice("account_config", Arc::from(payload)),
    );
}

pub async fn get_mine(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let acct = own_account(&c, &caller, id)?;
    let cfg = account_config::get(&c, &acct)?;
    Ok(Json(json!({ "config": cfg, "defaults": defaults() })))
}

/// What an account no app has opened yet runs on, so the website can show and
/// change its settings before the first save.
pub(super) fn defaults() -> Value {
    serde_json::to_value(talyon_core::Settings::default()).unwrap_or(Value::Null)
}

pub async fn put_mine(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Json(req): Json<MemberPutReq>,
) -> ApiResult<Response> {
    let source = match req.source.as_deref().unwrap_or("client") {
        "client" => "client",
        "web" => "web",
        _ => return Err(ApiError::bad("source must be client or web")),
    };
    let (acct, result) = {
        let c = hub.db.lock().unwrap();
        let acct = own_account(&c, &caller, id)?;
        let res = account_config::put(
            &c,
            &acct,
            &PutInput {
                base_version: req.base_version,
                force: false,
                settings: req.settings,
                rulebook: req.rulebook,
                note: req.note,
                updated_by: source.into(),
                updated_actor: Some(caller.user.id),
            },
            hub.now_ms(),
        )?;
        if let Ok(ref saved) = res {
            store::audit(
                &c,
                &acct.tenant_id,
                Some(caller.user.id),
                "account_config.put",
                &format!("account:{}", acct.id),
                json!({ "version": saved.version, "by": source }),
            )?;
        }
        (acct, res)
    };
    match result {
        Ok(saved) => {
            notify_updated(&hub, &acct, &saved);
            Ok(Json(json!({ "config": saved })).into_response())
        }
        Err(PutError::Bad(msg)) => Err(ApiError::bad(msg)),
        Err(PutError::Refused(msg)) => Err(ApiError::bad(msg)),
        Err(PutError::Conflict(current)) => Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "error": "version_conflict",
                "current": current,
            })),
        )
            .into_response()),
    }
}

pub async fn admin_get(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let acct = store::account_in(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    let cfg = account_config::get(&c, &acct)?;
    Ok(Json(
        json!({ "account": acct, "config": cfg, "defaults": defaults() }),
    ))
}

pub async fn admin_put(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(req): Json<AdminPutReq>,
) -> ApiResult<Response> {
    let (acct, result) = {
        let c = hub.db.lock().unwrap();
        let acct = store::account_in(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
        let res = account_config::put(
            &c,
            &acct,
            &PutInput {
                base_version: req.base_version,
                force: req.force,
                settings: req.settings,
                rulebook: req.rulebook,
                note: req.note,
                updated_by: "admin".into(),
                updated_actor: Some(a.id()),
            },
            hub.now_ms(),
        )?;
        if let Ok(ref saved) = res {
            store::audit(
                &c,
                &a.tenant,
                Some(a.id()),
                "account_config.admin_put",
                &format!("account:{}", acct.id),
                json!({ "version": saved.version, "user_id": acct.user_id, "login": acct.login, "note": saved.note }),
            )?;
        }
        (acct, res)
    };
    match result {
        Ok(saved) => {
            notify_updated(&hub, &acct, &saved);
            Ok(Json(json!({ "account": acct, "config": saved })).into_response())
        }
        Err(PutError::Bad(msg)) => Err(ApiError::bad(msg)),
        Err(PutError::Refused(msg)) => Err(ApiError::bad(msg)),
        Err(PutError::Conflict(current)) => Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "error": "version_conflict",
                "current": current,
            })),
        )
            .into_response()),
    }
}
