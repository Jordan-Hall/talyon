//! The trade journal over HTTP; the rules are in `crate::journal`.
//!
//! Every route here is the caller's own (SelfUser) and reads by their user
//! id only: `X-Tenant` does nothing, and no capability opens another
//! member's journal. With the brand's `journal` switch off every route is 404.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State as AxState};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, Caller, State};
use crate::auth::RateLimiter;
use crate::community::{self, Feature};
use crate::journal::{self, Filter};
use crate::store;

pub(super) fn limit(l: &RateLimiter, caller: &Caller, what: &str) -> ApiResult<()> {
    if l.allow(&caller.user.id.to_string()) {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            format!("too many {what}; wait a minute"),
        ))
    }
}

fn writes(hub: &State, caller: &Caller) -> ApiResult<()> {
    limit(&hub.limits.journal_user, caller, "journal changes")
}

pub(super) fn image_response(kind: String, bytes: Vec<u8>, cache: &str) -> Response {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, cache.to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    )
        .into_response()
}

/// `GET /v1/me/journal`: my entries, newest first.
pub async fn list(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(f): Query<Filter>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    let entries = journal::list(&c, caller.user.id, &f)?;
    let next = entries
        .last()
        .filter(|_| entries.len() == f.limit.unwrap_or(100).clamp(1, 500))
        .map(|e| json!({"before_ms": journal::sort_ms(&f, e), "before_id": e.id}));
    Ok(Json(json!({"entries": entries, "next": next})))
}

/// `POST /v1/me/journal`: a trade logged by hand, with notes.
pub async fn create(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let input = journal::parse_manual(v).map_err(ApiError::bad)?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    Ok(Json(
        json!({"entry": journal::create(&c, &caller.user, input)?}),
    ))
}

/// `POST /v1/me/journal/sync`: the phone's trades for one account.
pub async fn sync(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let input: journal::SyncIn =
        serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let mut c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    let tx = c.transaction()?;
    let out = journal::sync(&tx, &caller.user, input)?;
    tx.commit()?;
    Ok(Json(json!(out)))
}

pub async fn get(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    Ok(Json(
        json!({"entry": journal::entry(&c, caller.user.id, id)?.ok_or_else(ApiError::not_found)?}),
    ))
}

pub async fn update(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let patch = journal::parse_patch(v).map_err(ApiError::bad)?;
    let mut c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    let tx = c.transaction()?;
    let e = journal::update(&tx, &caller.user, id, patch)?;
    tx.commit()?;
    Ok(Json(json!({"entry": e})))
}

pub async fn delete(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    journal::remove(&c, &caller.user, id)?;
    Ok(Json(json!({"deleted": id})))
}

/// `POST /v1/me/journal/:id/images`: body is the image (PNG, JPEG, WebP).
pub async fn add_image(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let declared = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    Ok(Json(
        json!({"image": journal::add_image(&c, &caller.user, id, &body, &declared)?}),
    ))
}

pub async fn image(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    let (kind, bytes) = journal::image(&c, caller.user.id, id)?.ok_or_else(ApiError::not_found)?;
    Ok(image_response(kind, bytes, "private, max-age=3600"))
}

pub async fn delete_image(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    journal::remove_image(&c, &caller.user, id)?;
    Ok(Json(json!({"deleted": id})))
}

pub async fn accounts(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    Ok(Json(
        json!({"accounts": journal::balances(&c, caller.user.id)?}),
    ))
}

/// `PUT /v1/me/journal/accounts/:id`: the starting balance of MT5 account `:id`.
pub async fn put_account(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(account): Path<i64>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let b: journal::BalanceIn =
        serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    Ok(Json(
        json!({"account": journal::set_balance(&c, &caller.user, account, b)?}),
    ))
}

pub async fn delete_account(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(account): Path<i64>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    journal::remove_balance(&c, &caller.user, account)?;
    Ok(Json(json!({"deleted": account})))
}

#[derive(Deserialize)]
pub struct SummaryQuery {
    pub account: Option<i64>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub tag: Option<String>,
    pub setup: Option<String>,
    pub source: Option<String>,
    /// Minutes east of UTC for the day buckets, -840 to 840.
    pub tz: Option<i64>,
}

impl SummaryQuery {
    fn split(self) -> ApiResult<(Filter, i64)> {
        let tz = self.tz.unwrap_or(0);
        if !(-840..=840).contains(&tz) {
            return Err(ApiError::bad("tz is minutes from UTC, -840 to 840"));
        }
        let f = Filter {
            account: self.account,
            from: self.from,
            to: self.to,
            tag: self.tag,
            setup: self.setup,
            source: self.source,
            ..Filter::default()
        };
        Ok((f, tz))
    }
}

pub async fn summary(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<SummaryQuery>,
) -> ApiResult<Json<Value>> {
    let (f, tz) = q.split()?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    Ok(Json(
        json!({"summary": journal::summary(&c, caller.user.id, &f, tz)?}),
    ))
}

pub async fn shares(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    Ok(Json(
        json!({"shared_with": journal::shared_with(&c, &caller.user)?, "shared_to_me": journal::shared_to(&c, &caller.user)?}),
    ))
}

/// `PUT /v1/me/journal/shares/:id`: let member `:id` of my brand read my journal.
pub async fn share(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(viewer): Path<i64>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    let v = journal::share(&c, &caller.user, viewer)?;
    // Who may read it, never what it says.
    store::audit(
        &c,
        &caller.user.tenant_id,
        Some(caller.user.id),
        "journal.share",
        &format!("user:{}", v.id),
        json!({}),
    )?;
    Ok(Json(json!({"shared_with": v})))
}

pub async fn unshare(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(viewer): Path<i64>,
) -> ApiResult<Json<Value>> {
    writes(&hub, &caller)?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    if journal::unshare(&c, &caller.user, viewer)? {
        store::audit(
            &c,
            &caller.user.tenant_id,
            Some(caller.user.id),
            "journal.unshare",
            &format!("user:{viewer}"),
            json!({}),
        )?;
    }
    Ok(Json(json!({"shared": false})))
}

#[derive(Deserialize)]
pub struct SharedQuery {
    pub account: Option<i64>,
    pub tz: Option<i64>,
    pub before_ms: Option<i64>,
    pub before_id: Option<i64>,
    pub limit: Option<usize>,
    pub by: Option<String>,
}

/// `GET /v1/journals/:id`: the journal member `:id` shared with me: their
/// entries (newest first) and summary. Read only.
pub async fn shared(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(owner): Path<i64>,
    Query(q): Query<SharedQuery>,
) -> ApiResult<Json<Value>> {
    let tz = q.tz.unwrap_or(0);
    if !(-840..=840).contains(&tz) {
        return Err(ApiError::bad("tz is minutes from UTC, -840 to 840"));
    }
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    let o = journal::readable(&c, &caller.user, owner)?;
    let page = Filter {
        account: q.account,
        before_ms: q.before_ms,
        before_id: q.before_id,
        limit: q.limit,
        by: q.by.clone(),
        ..Filter::default()
    };
    let whole = Filter {
        account: q.account,
        ..Filter::default()
    };
    let mut entries = journal::list(&c, o.id, &page)?;
    for e in &mut entries {
        for i in &mut e.images {
            i.url = format!("/v1/journals/{}/images/{}", o.id, i.id);
        }
    }
    Ok(Json(json!({
        "owner": {"id": o.id, "name": o.name},
        "accounts": journal::balances(&c, o.id)?,
        "entries": entries,
        "summary": journal::summary(&c, o.id, &whole, tz)?,
    })))
}

/// `GET /v1/journals/:id/images/:image`: a screenshot in a journal shared with me.
pub async fn shared_image(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path((owner, image)): Path<(i64, i64)>,
) -> ApiResult<Response> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::Journal)?;
    let o = journal::readable(&c, &caller.user, owner)?;
    let (kind, bytes) = journal::image(&c, o.id, image)?.ok_or_else(ApiError::not_found)?;
    Ok(image_response(kind, bytes, "private, max-age=3600"))
}
