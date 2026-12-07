//! Live calls over HTTP; the rules are in `crate::live`.
//!
//! Member routes are 404 while the brand's `live_calls` switch is off. Staff
//! routes (`live.manage`) work either way, so calls can be scheduled before
//! launch, and always show the join link.

use axum::Json;
use axum::extract::{Path, Query, State as AxState};
use serde::Deserialize;
use serde_json::{Value, json};

use super::journal::limit;
use super::{Actor, ApiError, ApiResult, Caller, State};
use crate::community::{self, Feature};
use crate::live::{self, Stored};
use crate::store;
use crate::surreal::Key;

#[derive(Deserialize, Default)]
pub struct ListQuery {
    /// Calls that have ended, latest first.
    #[serde(default)]
    pub past: bool,
    pub limit: Option<usize>,
}

/// `GET /v1/live-calls`: the brand's calls that have not ended, soonest first.
pub async fn list(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::LiveCalls)?;
    let mut out = Vec::new();
    for s in live::list(
        &c,
        &caller.user.tenant_id,
        hub.now_ms(),
        q.past,
        false,
        q.limit.unwrap_or(50),
    )? {
        out.push(live::view(&c, &caller.user, &s)?);
    }
    Ok(Json(json!({"sessions": out})))
}

/// `GET /v1/live-calls/next`: the call on now or the soonest, whether my
/// alerts are on, and the hub's clock for a countdown.
pub async fn next(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::LiveCalls)?;
    let now = hub.now_ms();
    let session = match live::next(&c, &caller.user.tenant_id, now)? {
        Some(s) => Some(live::view(&c, &caller.user, &s)?),
        None => None,
    };
    Ok(Json(
        json!({"session": session, "alerts": live::alerts_on(&c, caller.user.id)?, "now_ms": now}),
    ))
}

pub async fn get(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::LiveCalls)?;
    let s = live::get(&c, &caller.user.tenant_id, id)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({"session": live::view(&c, &caller.user, &s)?})))
}

pub async fn alerts(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::LiveCalls)?;
    Ok(Json(
        json!({"on": live::alerts_on(&c, caller.user.id)?, "leads_min": live::LEADS_MIN}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlertsIn {
    on: bool,
}

/// `PUT /v1/me/live-alerts {on}`: reminders before every call I may join.
pub async fn set_alerts(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    limit(&hub.limits.community_user, &caller, "changes")?;
    let a: AlertsIn = serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::LiveCalls)?;
    live::set_alerts(&c, caller.user.id, a.on)?;
    hub.mirror.note(Key::User(caller.user.id));
    Ok(Json(json!({"on": a.on, "leads_min": live::LEADS_MIN})))
}

// ---- staff ---------------------------------------------------------------------------

/// A call as staff see it: everything, links included.
fn staff_view(s: &Stored) -> Value {
    json!({
        "id": s.id, "title": s.title, "description": s.description, "educator": s.educator,
        "starts_ms": s.starts_ms, "duration_min": s.duration_min, "ends_ms": s.ends_ms(),
        "join_url": s.join_url, "recording_url": s.recording_url, "members_only": s.members_only,
        "status": s.status, "created_ms": s.created_ms, "updated_ms": s.updated_ms,
    })
}

/// `GET /v1/admin/live-calls?past=`: every call, cancelled ones too.
pub async fn admin_list(
    AxState(hub): AxState<State>,
    a: Actor,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let rows = live::list(
        &c,
        &a.tenant,
        hub.now_ms(),
        q.past,
        true,
        q.limit.unwrap_or(100),
    )?;
    Ok(Json(
        json!({"sessions": rows.iter().map(staff_view).collect::<Vec<_>>(), "enabled": community::enabled(&c, &a.tenant, Feature::LiveCalls)?}),
    ))
}

pub async fn admin_create(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let input: live::SessionIn =
        serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let c = hub.db.lock().unwrap();
    let s = live::create(&c, &a.tenant, a.id(), input)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "live.create",
        &format!("live:{}", s.id),
        json!({"title": s.title, "starts_ms": s.starts_ms}),
    )?;
    hub.mirror.note(Key::LiveSession(s.id));
    Ok(Json(json!({"session": staff_view(&s)})))
}

pub async fn admin_update(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let patch: live::SessionPatch =
        serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let c = hub.db.lock().unwrap();
    let s = live::update(&c, &a.tenant, id, patch)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "live.update",
        &format!("live:{id}"),
        json!({"starts_ms": s.starts_ms, "status": s.status}),
    )?;
    hub.mirror.note(Key::LiveSession(id));
    Ok(Json(json!({"session": staff_view(&s)})))
}

pub async fn admin_delete(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    live::remove(&c, &a.tenant, id)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "live.delete",
        &format!("live:{id}"),
        json!({}),
    )?;
    hub.mirror.note(Key::LiveSession(id));
    Ok(Json(json!({"deleted": id})))
}
