//! Hubs and events over HTTP; the rules are in `crate::meetups`, the
//! calendar files in `crate::ics`.
//!
//! Member routes are 404 while the brand's `hubs_and_events` switch is off.
//! Staff routes (`events.manage`) work either way. Whoever a change books
//! off a waiting list, or an event's cancellation reaches, is told after
//! the change is committed and the database is unlocked.

use axum::Json;
use axum::extract::{Path, Query, State as AxState};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::journal::limit;
use super::{Actor, ApiError, ApiResult, Caller, State};
use crate::community::{self, Feature};
use crate::meetups::{self, Meetup, Venue};
use crate::store;
use crate::surreal::Key;

#[derive(Deserialize, Default)]
pub struct ListQuery {
    /// Only events at this hub.
    pub hub: Option<i64>,
    /// Events that have ended, latest first.
    #[serde(default)]
    pub past: bool,
    pub limit: Option<usize>,
    /// A calendar's range: events overlapping `[from_ms, to_ms)`.
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    /// Only the events the caller is booked or waiting on.
    #[serde(default)]
    pub mine: bool,
}

impl ListQuery {
    fn range(&self, viewer: Option<i64>, all: bool) -> ApiResult<Option<meetups::Range>> {
        let (from, to) = match (self.from_ms, self.to_ms) {
            (None, None) if !self.mine => return Ok(None),
            (None, None) => (i64::MIN / 2, i64::MAX / 2),
            (Some(f), Some(t)) if t > f && t - f <= 400 * 86_400_000 => (f, t),
            _ => {
                return Err(ApiError::bad(
                    "from_ms and to_ms come together, to after from, at most 400 days apart",
                ));
            }
        };
        Ok(Some(meetups::Range {
            from,
            to,
            venue: self.hub,
            viewer,
            mine: self.mine,
            all,
            limit: self.limit.unwrap_or(meetups::MAX_LIST),
        }))
    }
}

/// `GET /v1/hubs`: the brand's hubs, members-only ones marked (and locked to non-members).
pub async fn hubs(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    let member = meetups::member(&c, &caller.user)?;
    let now = hub.now_ms();
    let mut out = Vec::new();
    for v in meetups::venues(&c, &caller.user.tenant_id)? {
        out.push(meetups::view_venue(&c, member, &v, now)?);
    }
    Ok(Json(json!({"hubs": out, "member": member})))
}

/// `GET /v1/hubs/:id`: one hub and its events to come.
pub async fn hub_detail(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    let v = meetups::venue(&c, &caller.user.tenant_id, id)?.ok_or_else(ApiError::not_found)?;
    let member = meetups::member(&c, &caller.user)?;
    let now = hub.now_ms();
    let mut events = Vec::new();
    for m in meetups::meetups(
        &c,
        &caller.user.tenant_id,
        Some(v.id),
        now,
        false,
        false,
        50,
    )? {
        events.push(meetups::view_meetup(&c, &caller.user, member, &m, now)?);
    }
    Ok(Json(
        json!({"hub": meetups::view_venue(&c, member, &v, now)?, "events": events}),
    ))
}

/// `GET /v1/events?hub=&past=&limit=&from_ms=&to_ms=&mine=`.
pub async fn events(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    let member = meetups::member(&c, &caller.user)?;
    let now = hub.now_ms();
    let list = match q.range(Some(caller.user.id), false)? {
        Some(r) => meetups::meetups_between(&c, &caller.user.tenant_id, &r)?,
        None => meetups::meetups(
            &c,
            &caller.user.tenant_id,
            q.hub,
            now,
            q.past,
            false,
            q.limit.unwrap_or(50),
        )?,
    };
    let mut out = Vec::new();
    for m in list {
        out.push(meetups::view_meetup(&c, &caller.user, member, &m, now)?);
    }
    Ok(Json(
        json!({"events": out, "member": member, "now_ms": now}),
    ))
}

/// `GET /v1/events/next`: the soonest event that has not ended.
pub async fn next(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    let member = meetups::member(&c, &caller.user)?;
    let now = hub.now_ms();
    let event = match meetups::meetups(&c, &caller.user.tenant_id, None, now, false, false, 1)?
        .into_iter()
        .next()
    {
        Some(m) => Some(meetups::view_meetup(&c, &caller.user, member, &m, now)?),
        None => None,
    };
    Ok(Json(json!({"event": event, "now_ms": now})))
}

pub async fn event(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    let m = meetups::meetup(&c, &caller.user.tenant_id, id)?.ok_or_else(ApiError::not_found)?;
    let member = meetups::member(&c, &caller.user)?;
    Ok(Json(
        json!({"event": meetups::view_meetup(&c, &caller.user, member, &m, hub.now_ms())?}),
    ))
}

#[derive(Deserialize, Default)]
pub struct BookQuery {
    /// When the event is full, join its waiting list.
    #[serde(default)]
    pub waitlist: bool,
}

/// `PUT /v1/events/:id/rsvp?waitlist=`: book a place, say I'm coming, or
/// (with `waitlist`, when full) join the waiting list.
pub async fn rsvp(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    Query(q): Query<BookQuery>,
) -> ApiResult<Json<Value>> {
    limit(&hub.limits.community_user, &caller, "changes")?;
    let mut c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    let tx = c.transaction()?;
    let v = meetups::book(&tx, &caller.user, id, hub.now_ms(), q.waitlist)?;
    tx.commit()?;
    hub.mirror.note(Key::Meetup(id));
    Ok(Json(json!({"event": v})))
}

/// `DELETE /v1/events/:id/rsvp`: cancel my booking, or leave the waiting
/// list. Whoever that books off the waiting list is told.
pub async fn unrsvp(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    limit(&hub.limits.community_user, &caller, "changes")?;
    let (view, promoted, event) = {
        let mut c = hub.db.lock().unwrap();
        community::require(&c, &caller.user, Feature::HubsAndEvents)?;
        let tx = c.transaction()?;
        let (view, promoted) = meetups::cancel(&tx, &caller.user, id, hub.now_ms())?;
        let event = meetups::meetup(&tx, &caller.user.tenant_id, id)?;
        tx.commit()?;
        (view, promoted, event)
    };
    hub.mirror.note(Key::Meetup(id));
    if let Some(e) = event {
        hub.tell_promoted(&e, &promoted)?;
    }
    Ok(Json(json!({"rsvp": false, "event": view})))
}

/// `GET /v1/me/rsvps`: the events I am booked or waiting on.
pub async fn my_rsvps(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    let member = meetups::member(&c, &caller.user)?;
    let now = hub.now_ms();
    let mut out = Vec::new();
    for m in meetups::my_rsvps(&c, &caller.user, now)? {
        out.push(meetups::view_meetup(&c, &caller.user, member, &m, now)?);
    }
    Ok(Json(json!({"events": out})))
}

fn calendar_file(body: String, filename: &str) -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                "text/calendar; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
        ],
        body,
    )
        .into_response()
}

/// `GET /v1/events/:id/ics`: one event as a calendar file.
pub async fn event_ics(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    let m = meetups::meetup(&c, &caller.user.tenant_id, id)?.ok_or_else(ApiError::not_found)?;
    let member = meetups::member(&c, &caller.user)?;
    let booking = meetups::booking(&c, id, caller.user.id)?.map(|(b, _)| b);
    let entry = crate::ics::entry(&caller.user.tenant_id, &m, booking, member);
    let brand = store::tenant(&c, &caller.user.tenant_id)?
        .map(|t| t.name)
        .unwrap_or_default();
    Ok(calendar_file(
        crate::ics::calendar(&brand, &[entry], hub.now_ms()),
        &format!("event-{id}.ics"),
    ))
}

/// `GET /v1/me/calendar-feed`: whether I have a calendar link.
pub async fn feed(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    let made = crate::ics::feed(&c, caller.user.id)?;
    Ok(Json(json!({"active": made.is_some(), "created_ms": made})))
}

/// `POST /v1/me/calendar-feed`: a new calendar link, shown this once; the old one stops working.
pub async fn new_feed(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    limit(&hub.limits.community_user, &caller, "changes")?;
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    let now = hub.now_ms();
    let token = crate::ics::new_feed(&c, &caller.user, now)?;
    Ok(Json(
        json!({"active": true, "created_ms": now, "path": format!("/v1/calendar/{token}.ics")}),
    ))
}

/// `DELETE /v1/me/calendar-feed`: turn my calendar link off.
pub async fn end_feed(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    community::require(&c, &caller.user, Feature::HubsAndEvents)?;
    crate::ics::end_feed(&c, caller.user.id)?;
    Ok(Json(json!({"active": false})))
}

/// `GET /v1/calendar/:token.ics`, no sign-in: the member's feed. 404 for
/// an unknown or ended link, and whenever the member could not see it in the app.
pub async fn public_feed(AxState(hub): AxState<State>, Path(file): Path<String>) -> Response {
    let Some(token) = file
        .strip_suffix(".ics")
        .filter(|t| !t.is_empty() && t.len() <= 64)
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let body = {
        let c = hub.db.lock().unwrap();
        crate::ics::feed_for(&c, token, hub.now_ms())
    };
    match body {
        Ok(Some(b)) => calendar_file(b, "events.ics"),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => {
            tracing::warn!("calendar feed: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

// ---- staff ---------------------------------------------------------------------------

fn venue_json(v: &Venue) -> Value {
    json!({"id": v.id, "name": v.name, "city": v.city, "address": v.address, "description": v.description,
           "members_only": v.members_only, "created_ms": v.created_ms, "updated_ms": v.updated_ms})
}

fn meetup_json(c: &crate::storage::Connection, m: &Meetup) -> crate::storage::Result<Value> {
    Ok(json!({
        "id": m.id, "title": m.title, "description": m.description, "location": m.location,
        "hub": m.venue.as_ref().map(|v| json!({"id": v.id, "name": v.name, "city": v.city, "address": v.address})),
        "starts_ms": m.starts_ms, "ends_ms": m.ends_ms, "capacity": m.capacity,
        "going": meetups::going(c, m.id)?, "waiting": meetups::waiting(c, m.id)?,
        "members_only": m.own_members_only, "effective_members_only": m.members_only(), "status": m.status,
        "kind": m.kind, "join_url": m.join_url, "cutoff_min": m.cutoff_min, "series_id": m.series_id, "repeat_every": m.repeat_every,
        "created_ms": m.created_ms, "updated_ms": m.updated_ms,
    }))
}

pub async fn admin_hubs(AxState(hub): AxState<State>, a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let hubs: Vec<Value> = meetups::venues(&c, &a.tenant)?
        .iter()
        .map(venue_json)
        .collect();
    Ok(Json(
        json!({"hubs": hubs, "enabled": community::enabled(&c, &a.tenant, Feature::HubsAndEvents)?}),
    ))
}

pub async fn admin_create_hub(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let input: meetups::VenueIn =
        serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let c = hub.db.lock().unwrap();
    let v = meetups::create_venue(&c, &a.tenant, input)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "hub.create",
        &format!("hub:{}", v.id),
        json!({"name": v.name}),
    )?;
    hub.mirror.note(Key::Venue(v.id));
    Ok(Json(json!({"hub": venue_json(&v)})))
}

pub async fn admin_update_hub(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let patch: meetups::VenuePatch =
        serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let c = hub.db.lock().unwrap();
    let v = meetups::update_venue(&c, &a.tenant, id, patch)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "hub.update",
        &format!("hub:{id}"),
        json!({}),
    )?;
    hub.mirror.note(Key::Venue(id));
    Ok(Json(json!({"hub": venue_json(&v)})))
}

pub async fn admin_delete_hub(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let at: Vec<i64> =
        meetups::meetups(&c, &a.tenant, Some(id), 0, false, true, meetups::MAX_LIST)?
            .iter()
            .map(|m| m.id)
            .collect();
    meetups::remove_venue(&c, &a.tenant, id)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "hub.delete",
        &format!("hub:{id}"),
        json!({}),
    )?;
    hub.mirror.note(Key::Venue(id));
    for m in at {
        hub.mirror.note(Key::Meetup(m));
    }
    Ok(Json(json!({"deleted": id})))
}

/// `GET /v1/admin/events?hub=&past=&from_ms=&to_ms=`: every event, cancelled ones too.
pub async fn admin_events(
    AxState(hub): AxState<State>,
    a: Actor,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let list = match q.range(None, true)? {
        Some(r) => meetups::meetups_between(&c, &a.tenant, &r)?,
        None => meetups::meetups(
            &c,
            &a.tenant,
            q.hub,
            hub.now_ms(),
            q.past,
            true,
            q.limit.unwrap_or(100),
        )?,
    };
    let mut out = Vec::new();
    for m in list {
        out.push(meetup_json(&c, &m)?);
    }
    Ok(Json(
        json!({"events": out, "enabled": community::enabled(&c, &a.tenant, Feature::HubsAndEvents)?}),
    ))
}

/// `POST /v1/admin/events`: one event, or with `repeat` a series.
pub async fn admin_create_event(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let input: meetups::MeetupIn =
        serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    let made = meetups::create_meetup(&tx, &a.tenant, a.id(), input)?;
    let first = made.first().ok_or_else(ApiError::not_found)?;
    store::audit(
        &tx,
        &a.tenant,
        Some(a.id()),
        "event.create",
        &format!("event:{}", first.id),
        json!({"title": first.title, "starts_ms": first.starts_ms, "occurrences": made.len()}),
    )?;
    let event = meetup_json(&tx, first)?;
    tx.commit()?;
    let ids: Vec<i64> = made.iter().map(|m| m.id).collect();
    for id in &ids {
        hub.mirror.note(Key::Meetup(*id));
    }
    Ok(Json(json!({"event": event, "series": ids})))
}

/// `PATCH /v1/admin/events/:id`: with `series: true`, this and the later
/// occurrences. Those a raised capacity books off the waiting list, and
/// those a cancellation reaches, are told.
pub async fn admin_update_event(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let patch: meetups::MeetupPatch =
        serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let (updated, event) = {
        let mut c = hub.db.lock().unwrap();
        let tx = c.transaction()?;
        let updated = meetups::update_meetup(&tx, &a.tenant, id, patch, hub.now_ms())?;
        let first = &updated[0].event;
        store::audit(
            &tx,
            &a.tenant,
            Some(a.id()),
            "event.update",
            &format!("event:{id}"),
            json!({"starts_ms": first.starts_ms, "status": first.status, "occurrences": updated.len()}),
        )?;
        let event = meetup_json(&tx, first)?;
        tx.commit()?;
        (updated, event)
    };
    for u in &updated {
        hub.mirror.note(Key::Meetup(u.event.id));
        hub.tell_promoted(&u.event, &u.promoted)?;
        hub.tell_cancelled(&u.event, &u.cancelled_for)?;
    }
    Ok(Json(
        json!({"event": event, "updated": updated.iter().map(|u| u.event.id).collect::<Vec<_>>()}),
    ))
}

#[derive(Deserialize, Default)]
pub struct DeleteQuery {
    /// This and the later occurrences of its series.
    #[serde(default)]
    pub series: bool,
}

pub async fn admin_delete_event(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Query(q): Query<DeleteQuery>,
) -> ApiResult<Json<Value>> {
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    let ids = meetups::remove_meetup(&tx, &a.tenant, id, q.series)?;
    store::audit(
        &tx,
        &a.tenant,
        Some(a.id()),
        "event.delete",
        &format!("event:{id}"),
        json!({"deleted": ids}),
    )?;
    tx.commit()?;
    for i in &ids {
        hub.mirror.note(Key::Meetup(*i));
    }
    Ok(Json(json!({"deleted": id, "occurrences": ids})))
}

/// `GET /v1/admin/events/:id/rsvps`: who is booked and waiting, by name.
pub async fn admin_rsvps(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let list = meetups::attendee_list(&c, &a.tenant, id)?;
    let going: Vec<Value> = list
        .iter()
        .filter(|x| x.state == "booked")
        .map(|x| json!({"id": x.user_id, "name": x.name}))
        .collect();
    let booked = going.len();
    Ok(Json(json!({
        "going": going,
        "booked": booked,
        "waiting": list.len() - booked,
        "attended": list.iter().filter(|x| x.attended).count(),
        "attendees": list,
    })))
}

/// `GET /v1/admin/events/:id/attendees.csv`.
pub async fn admin_attendees_csv(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let c = hub.db.lock().unwrap();
    let list = meetups::attendee_list(&c, &a.tenant, id)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "event.attendees_export",
        &format!("event:{id}"),
        json!({"rows": list.len()}),
    )?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"event-{id}-attendees.csv\""),
            ),
        ],
        meetups::attendees_csv(&list),
    )
        .into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckIn {
    pub user_id: i64,
    pub attended: bool,
}

/// `POST /v1/admin/events/:id/check-in {user_id, attended}`.
pub async fn admin_check_in(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let body: CheckIn = serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let c = hub.db.lock().unwrap();
    meetups::check_in(&c, &a.tenant, id, body.user_id, body.attended, hub.now_ms())?;
    hub.mirror.note(Key::Meetup(id));
    Ok(Json(
        json!({"user_id": body.user_id, "attended": body.attended}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub text: String,
    #[serde(default = "booked")]
    pub to: String,
}

fn booked() -> String {
    "booked".into()
}

/// `POST /v1/admin/events/:id/message {text, to}`: a note to the booked,
/// the waiting, or both, on their stream or by push.
pub async fn admin_message(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let body: Message = serde_json::from_value(v).map_err(|e| ApiError::bad(e.to_string()))?;
    let text = community::lines(&body.text, 500, "a message").map_err(ApiError::bad)?;
    if text.is_empty() {
        return Err(ApiError::bad("a message is required"));
    }
    let (event, users) = {
        let c = hub.db.lock().unwrap();
        let event = meetups::meetup(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
        let users = meetups::recipients(&c, &a.tenant, id, &body.to)?;
        store::audit(
            &c,
            &a.tenant,
            Some(a.id()),
            "event.message",
            &format!("event:{id}"),
            json!({"to": body.to, "recipients": users.len()}),
        )?;
        (event, users)
    };
    let (streamed, pushed) = hub.tell_about_event(
        "event_message",
        &event,
        &users,
        event.title.clone(),
        text.clone(),
        json!({"text": text}),
    )?;
    Ok(Json(
        json!({"recipients": users.len(), "streamed": streamed, "pushed": pushed}),
    ))
}
