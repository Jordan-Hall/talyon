//! Shared chart markup over HTTP; the rules are in `crate::charts`.
//!
//! Reads answer only with what the caller may see now; a chart they may not
//! see, or another brand's, is "not found". Writes are the owner's, and are
//! rate limited per user.

use axum::Json;
use axum::extract::{Path, Query, State as AxState};
use axum::http::StatusCode;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, Caller, State};
use crate::charts::{self, Refused};
use crate::store;

impl From<Refused> for ApiError {
    fn from(r: Refused) -> Self {
        match r {
            Refused::Bad(m) => ApiError::bad(m),
            Refused::Conflict(m) => ApiError::conflict(m),
            Refused::Forbidden(m) => ApiError::forbid(m),
            Refused::NotFound => ApiError::not_found(),
            Refused::Db(e) => {
                tracing::error!("charts: {e}");
                ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
        }
    }
}

/// A closed body: an unknown field (a position, an order, a P&L) is a 400.
fn body<T: DeserializeOwned>(v: Value) -> ApiResult<T> {
    serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))
}

fn limit(hub: &State, caller: &Caller) -> ApiResult<()> {
    if hub.limits.charts_user.allow(&caller.user.id.to_string()) {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "too many chart changes; wait a minute".into(),
        ))
    }
}

#[derive(Deserialize)]
pub struct ChartsQuery {
    pub symbol: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChartReview {
    expected_version: i64,
}

/// `GET /v1/charts`: every chart the caller may see, theirs included.
pub async fn list(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<ChartsQuery>,
) -> ApiResult<Json<Value>> {
    let symbol = q
        .symbol
        .as_deref()
        .map(charts::check_symbol)
        .transpose()
        .map_err(ApiError::bad)?;
    let c = hub.db.lock().unwrap();
    let mut out = Vec::new();
    for ch in charts::visible_charts(&c, &caller.user, symbol.as_deref())? {
        let mut v = json!(ch);
        v["mine"] = json!(ch.owner.id == caller.user.id);
        v["copying"] = json!(charts::copying(&c, caller.user.id, ch.id)?);
        v["drawings"] = json!(charts::count_drawings(&c, ch.id)?);
        out.push(v);
    }
    Ok(Json(json!({"charts": out})))
}

/// `GET /v1/charts/:id`: the chart and all its markup, at one version.
pub async fn get(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let ch = charts::chart(&c, &caller.user.tenant_id, id)?.ok_or_else(ApiError::not_found)?;
    if !charts::can_see(&c, &caller.user, &ch)? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({
        "version": ch.version,
        "copying": charts::copying(&c, caller.user.id, id)?,
        "drawings": charts::drawings(&c, id)?,
        "chart": ch,
    })))
}

/// `POST /v1/charts`: {symbol, timeframe?, visibility?, live?}.
pub async fn create(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let new = body(v)?;
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    let frames = charts::ChartFrames::default();
    let ch = charts::create(&tx, &frames, &caller.user, new)?;
    tx.commit()?;
    frames.deliver(&hub.fanout);
    Ok(Json(json!({"chart": ch})))
}

/// `PATCH /v1/charts/:id`: {timeframe?, visibility?, live?}.
pub async fn update(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Query(review): Query<ChartReview>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let patch = body(v)?;
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    charts::review_version(&tx, &caller.user, id, review.expected_version)?;
    let frames = charts::ChartFrames::default();
    let ch = charts::update(&tx, &frames, &caller.user, id, patch)?;
    tx.commit()?;
    frames.deliver(&hub.fanout);
    Ok(Json(json!({"chart": ch})))
}

/// `DELETE /v1/charts/:id`.
pub async fn delete(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Query(review): Query<ChartReview>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    charts::review_version(&tx, &caller.user, id, review.expected_version)?;
    let frames = charts::ChartFrames::default();
    charts::remove(&tx, &frames, &caller.user, id)?;
    tx.commit()?;
    frames.deliver(&hub.fanout);
    Ok(Json(json!({"deleted": id})))
}

/// `PUT /v1/charts/:id/drawings/:drawing`: add or replace one drawing.
pub async fn put_drawing(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path((id, drawing)): Path<(i64, String)>,
    Query(review): Query<ChartReview>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let d = body(v)?;
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    charts::review_version(&tx, &caller.user, id, review.expected_version)?;
    let frames = charts::ChartFrames::default();
    let (saved, version) = charts::put(&tx, &frames, &caller.user, id, &drawing, d)?;
    tx.commit()?;
    frames.deliver(&hub.fanout);
    Ok(Json(json!({"drawing": saved, "version": version})))
}

/// `DELETE /v1/charts/:id/drawings/:drawing`.
pub async fn delete_drawing(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path((id, drawing)): Path<(i64, String)>,
    Query(review): Query<ChartReview>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    charts::review_version(&tx, &caller.user, id, review.expected_version)?;
    let frames = charts::ChartFrames::default();
    let version = charts::erase(&tx, &frames, &caller.user, id, &drawing)?;
    tx.commit()?;
    frames.deliver(&hub.fanout);
    Ok(Json(json!({"deleted": drawing, "version": version})))
}

/// `PUT /v1/charts/:id/copy`: mirror this chart onto mine. The answer is
/// the chart's markup now; changes follow on the stream.
pub async fn copy(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Query(review): Query<ChartReview>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    if review.expected_version <= 0 {
        return Err(ApiError::bad("Invalid chart review version"));
    }
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    let ch = charts::copy(&tx, &caller.user, id, true)?;
    if ch.version != review.expected_version {
        return Err(ApiError::conflict(
            "The chart changed. Refresh and review your change again.",
        ));
    }
    let snapshot = json!({"copying": true, "version": ch.version, "drawings": charts::drawings(&tx, id)?, "chart": ch});
    tx.commit()?;
    Ok(Json(snapshot))
}

/// `DELETE /v1/charts/:id/copy`: detach the mirror.
pub async fn uncopy(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    charts::copy(&c, &caller.user, id, false)?;
    Ok(Json(json!({"copying": false})))
}

/// `GET /v1/follows`: whom I follow, and how many follow me.
pub async fn follows(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(json!({
        "following": charts::following(&c, &caller.user)?,
        "followers": charts::follower_count(&c, caller.user.id)?,
    })))
}

/// `PUT /v1/follows/:user`: follow a member of my own brand.
pub async fn follow(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(user): Path<i64>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    let target = store::user_in(&c, &caller.user.tenant_id, user)?
        .filter(|u| u.active() && u.member_status == "active")
        .ok_or_else(ApiError::not_found)?;
    if target.id == caller.user.id {
        return Err(ApiError::bad("you cannot follow yourself"));
    }
    charts::follow(&c, caller.user.id, target.id)?;
    Ok(Json(
        json!({"following": {"id": target.id, "name": target.name}}),
    ))
}

/// `DELETE /v1/follows/:user`.
pub async fn unfollow(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(user): Path<i64>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    charts::stop_following(&c, &hub.fanout, &caller.user, user)?;
    Ok(Json(json!({"following": false})))
}

/// `GET /v1/providers`: members of my brand who share charts now.
pub async fn providers(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"providers": charts::providers(&c, &caller.user)?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareViewReq {
    pub title: String,
    pub view: Value,
}

/// `POST /v1/charts/share-view`: publish a brand-scoped read-only chart view snapshot
/// that any member of the same brand can open via `/chart?view=<slug>`.
pub async fn share_view(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<ShareViewReq>,
) -> ApiResult<Json<Value>> {
    limit(&hub, &caller)?;
    let title = req.title.trim();
    if title.is_empty() || title.len() > 120 {
        return Err(ApiError::bad("title must be 1 to 120 characters"));
    }
    if !req.view.is_object() {
        return Err(ApiError::bad("view must be a JSON object"));
    }
    let view_json =
        serde_json::to_string(&req.view).map_err(|_| ApiError::bad("invalid view json"))?;
    if view_json.len() > 64 * 1024 {
        return Err(ApiError::bad("shared chart view exceeds 64 KB limit"));
    }
    let slug = format!("v_{}", crate::auth::random_token(8));
    let owner_name = if caller.user.name.trim().is_empty() {
        "Trader".to_string()
    } else {
        caller.user.name.trim().to_string()
    };
    let now_ms = hub.now_ms();
    let c = hub.db.lock().unwrap();
    crate::charts::save_shared_view(
        &c,
        &slug,
        &caller.user.tenant_id,
        caller.user.id,
        &owner_name,
        &title,
        &view_json,
        now_ms,
    )?;
    Ok(Json(json!({
        "slug": slug,
        "title": title,
        "url_path": format!("/chart?view={slug}"),
        "created_ms": now_ms,
    })))
}

/// `GET /v1/charts/shared/:slug`: fetch a brand-scoped shared chart view snapshot.
/// Never crosses tenants — another brand's slug returns 404.
pub async fn shared_view(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(slug): Path<String>,
) -> ApiResult<Json<Value>> {
    let s = slug.trim();
    if s.is_empty() || s.len() > 64 {
        return Err(ApiError::not_found());
    }
    let c = hub.db.lock().unwrap();
    let row = crate::charts::shared_view(&c, s, &caller.user.tenant_id)?;
    match row {
        Some(v) => Ok(Json(v)),
        None => Err(ApiError::not_found()),
    }
}
