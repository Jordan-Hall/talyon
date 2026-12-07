//! Physical hubs (venues) and events (tour dates, meet-ups, online
//! sessions) with booking.
//!
//! **Members only.** A hub or an event may be for members only; an event at a
//! members-only hub is too. Everyone in good standing in the brand sees that
//! it exists (name, city, time: the app shows a "members only" badge), but
//! only members ([`community::is_member`] with `events.manage`) see its
//! address or location and may book. Others see `locked: true`.
//!
//! **Booking.** One booking per member per event, idempotent. An event with
//! a capacity takes that many bookings ("Book a place"); when it is full a
//! member may join its waiting list, which is served in arrival order. An
//! event with no capacity just counts who is coming ("I'm coming"). The
//! capacity check and the write happen in one transaction, and a trigger
//! refuses any write that would book more than the capacity. When a booked
//! member cancels, or staff raise the capacity, the first waiting members
//! are booked in their place ([`promote`]) and told; this runs until the
//! event starts. Lowering the capacity never takes a place from anyone.
//! Bookings close at the cut-off (`cutoff_min` before the start) or, with
//! none, when the event ends. A cancelled event takes no bookings. Nothing
//! crosses brands.
//!
//! **Online events** have a join link, shown only to booked members and
//! staff. **Series** are weekly or monthly occurrences, each its own event
//! with its own bookings, sharing `series_id` (the first one's id).
//!
//! **Reminders** go to booked members [`LEADS_MIN`] before the start, once
//! per event, start time and lead, as live calls do (live.rs).

use crate::storage::{Connection, OptionalExtension, Row, params, q};
use serde::{Deserialize, Serialize};

use crate::caps::Cap;
use crate::charts::{self, Change, Owner, Refused};
use crate::community::{self, nullable};
use crate::store::{self, User};

pub const MAX_LIST: usize = 200;
/// RSVPs given and taken back, per member per minute.
pub const WRITES_PER_MINUTE: u32 = 30;

// ---- venues (hubs) ------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Venue {
    pub id: i64,
    pub tenant_id: String,
    pub name: String,
    pub city: String,
    pub address: String,
    pub description: String,
    pub members_only: bool,
    pub created_ms: i64,
    pub updated_ms: i64,
}

/// A hub as a member sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VenueView {
    pub id: i64,
    pub name: String,
    pub city: String,
    /// Blank when locked.
    pub address: String,
    pub description: String,
    pub members_only: bool,
    /// Members only, and the viewer is not a member.
    pub locked: bool,
    /// Scheduled events there that have not ended.
    pub upcoming: i64,
}

fn venue_row(r: &Row) -> crate::storage::Result<Venue> {
    Ok(Venue {
        id: r.get("id")?,
        tenant_id: r.get("tenant_id")?,
        name: r.get("name")?,
        city: r.get("city")?,
        address: r.get("address")?,
        description: r.get("description")?,
        members_only: r.get("members_only")?,
        created_ms: r.get("created_ms")?,
        updated_ms: r.get("updated_ms")?,
    })
}

const VENUE_COLS: &str =
    "id, tenant_id, name, city, address, description, members_only, created_ms, updated_ms";

pub fn venue(c: &Connection, tenant: &str, id: i64) -> crate::storage::Result<Option<Venue>> {
    c.query_row(
        q(format!("SELECT {VENUE_COLS} FROM venues WHERE id = ?1 AND tenant_id = ?2"),
          format!("SELECT {VENUE_COLS} FROM venues WHERE id = type::record('venues', $p1) AND tenant_id = $p2")),
        params![id, tenant],
        venue_row,
    )
    .optional()
}

pub fn venues(c: &Connection, tenant: &str) -> crate::storage::Result<Vec<Venue>> {
    let mut st = c.prepare(q(
        format!("SELECT {VENUE_COLS} FROM venues WHERE tenant_id = ?1 ORDER BY city, name, id LIMIT {MAX_LIST}"),
        format!("SELECT {VENUE_COLS} FROM venues WHERE tenant_id = $p1 ORDER BY city, name, id LIMIT {MAX_LIST}"),
    ))?;
    let rows = st.query_map([tenant], venue_row)?;
    rows.collect()
}

pub fn view_venue(
    c: &Connection,
    member: bool,
    v: &Venue,
    now: i64,
) -> crate::storage::Result<VenueView> {
    let locked = v.members_only && !member;
    let upcoming = c.query_row(
        q("SELECT COUNT(*) FROM meetups WHERE venue_id = ?1 AND status = 'scheduled' AND ends_ms > ?2",
          "RETURN count(SELECT VALUE id FROM meetups WHERE venue_id = $p1 AND status = 'scheduled' AND ends_ms > $p2)"),
        params![v.id, now],
        |r| r.get(0),
    )?;
    Ok(VenueView {
        id: v.id,
        name: v.name.clone(),
        city: v.city.clone(),
        address: if locked {
            String::new()
        } else {
            v.address.clone()
        },
        description: v.description.clone(),
        members_only: v.members_only,
        locked,
        upcoming,
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VenueIn {
    pub name: String,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub members_only: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VenuePatch {
    pub name: Option<String>,
    pub city: Option<String>,
    pub address: Option<String>,
    pub description: Option<String>,
    pub members_only: Option<bool>,
}

pub fn create_venue(c: &Connection, tenant: &str, v: VenueIn) -> Change<Venue> {
    let bad = Refused::Bad;
    let name = community::line(&v.name, 1, 80, "a name").map_err(bad)?;
    let city = community::line(&v.city, 0, 80, "a city").map_err(bad)?;
    let address = community::lines(&v.address, 300, "an address").map_err(bad)?;
    let description = community::lines(&v.description, 2000, "a description").map_err(bad)?;
    let now = crate::db::now_ms();
    c.execute(
        q("INSERT INTO venues (tenant_id, name, city, address, description, members_only, created_ms, updated_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
          "CREATE type::record('venues', $id) SET tenant_id = $p1, name = $p2, city = $p3, address = $p4, description = $p5, members_only = $p6,
           created_ms = $p7, updated_ms = $p7")
        .new_id("venues"),
        params![tenant, name, city, address, description, v.members_only, now],
    )?;
    venue(c, tenant, c.last_insert_rowid())?.ok_or(Refused::NotFound)
}

pub fn update_venue(c: &Connection, tenant: &str, id: i64, p: VenuePatch) -> Change<Venue> {
    let v = venue(c, tenant, id)?.ok_or(Refused::NotFound)?;
    let bad = Refused::Bad;
    let name = p
        .name
        .map(|t| community::line(&t, 1, 80, "a name"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(v.name);
    let city = p
        .city
        .map(|t| community::line(&t, 0, 80, "a city"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(v.city);
    let address = p
        .address
        .map(|t| community::lines(&t, 300, "an address"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(v.address);
    let description = p
        .description
        .map(|t| community::lines(&t, 2000, "a description"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(v.description);
    c.execute(
        q("UPDATE venues SET name = ?3, city = ?4, address = ?5, description = ?6, members_only = ?7, updated_ms = ?8 WHERE id = ?1 AND tenant_id = ?2",
          "UPDATE venues SET name = $p3, city = $p4, address = $p5, description = $p6, members_only = $p7, updated_ms = $p8
           WHERE id = type::record('venues', $p1) AND tenant_id = $p2"),
        params![id, tenant, name, city, address, description, p.members_only.unwrap_or(v.members_only), crate::db::now_ms()],
    )?;
    venue(c, tenant, id)?.ok_or(Refused::NotFound)
}

/// Delete a hub; its events stay, with no hub.
pub fn remove_venue(c: &Connection, tenant: &str, id: i64) -> Change<()> {
    let n = c.execute(
        q("DELETE FROM venues WHERE id = ?1 AND tenant_id = ?2", "DELETE venues WHERE id = type::record('venues', $p1) AND tenant_id = $p2 RETURN BEFORE"),
        params![id, tenant],
    )?;
    if n == 0 {
        Err(Refused::NotFound)
    } else {
        Ok(())
    }
}

// ---- events -----------------------------------------------------------------------

/// How long before an event its reminders go to the booked: a day, and 15
/// minutes, as for live calls.
pub const LEADS_MIN: &[i64] = &[1440, 15];
/// Occurrences in one series, the first included.
pub const MAX_SERIES: usize = 52;

#[derive(Debug, Clone, PartialEq)]
pub struct Meetup {
    pub id: i64,
    pub tenant_id: String,
    pub venue: Option<Venue>,
    pub title: String,
    pub description: String,
    pub location: String,
    pub starts_ms: i64,
    pub ends_ms: i64,
    pub capacity: Option<i64>,
    /// Its own flag; see [`Meetup::members_only`].
    pub own_members_only: bool,
    pub status: String,
    /// in_person or online.
    pub kind: String,
    /// Online events only; see the module docs for who sees it.
    pub join_url: String,
    pub cutoff_min: Option<i64>,
    pub series_id: Option<i64>,
    /// week or month, on every occurrence of a series.
    pub repeat_every: Option<String>,
    pub created_ms: i64,
    pub updated_ms: i64,
}

impl Meetup {
    /// For members only: its own flag, or its hub's.
    pub fn members_only(&self) -> bool {
        self.own_members_only || self.venue.as_ref().is_some_and(|v| v.members_only)
    }

    /// When bookings close: the cut-off before the start, or the end.
    pub fn booking_closes_ms(&self) -> i64 {
        match self.cutoff_min {
            Some(m) => self.starts_ms - m * 60_000,
            None => self.ends_ms,
        }
    }

    /// Scheduled, and its bookings have not closed at `now`.
    pub fn booking_open(&self, now: i64) -> bool {
        self.status == "scheduled" && now < self.booking_closes_ms() && now < self.ends_ms
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HubRef {
    pub id: i64,
    pub name: String,
    pub city: String,
    /// Blank when the event is locked to the viewer.
    pub address: String,
}

/// A member's place at an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Booking {
    Booked,
    /// On the waiting list, at this 1-based position.
    Waiting(i64),
}

/// An event as a member sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeetupView {
    pub id: i64,
    pub title: String,
    pub description: String,
    pub kind: String,
    /// Blank when locked.
    pub location: String,
    pub hub: Option<HubRef>,
    pub starts_ms: i64,
    pub ends_ms: i64,
    pub capacity: Option<i64>,
    /// Booked.
    pub going: i64,
    pub spots_left: Option<i64>,
    /// On the waiting list.
    pub waiting: i64,
    pub members_only: bool,
    pub locked: bool,
    /// scheduled or cancelled.
    pub status: String,
    /// Whether the viewer is booked (kept for apps that predate the waiting list).
    pub rsvp: bool,
    /// booked, waiting, or null.
    pub my_booking: Option<&'static str>,
    pub waiting_position: Option<i64>,
    pub attended: bool,
    /// Only for a booked viewer of an online event.
    pub join_url: Option<String>,
    pub cutoff_min: Option<i64>,
    pub booking_closes_ms: Option<i64>,
    pub booking_open: bool,
    pub series_id: Option<i64>,
    pub repeat_every: Option<String>,
    pub updated_ms: i64,
}

const MEETUP_COLS: &str = "id, tenant_id, venue_id, title, description, location, starts_ms, ends_ms, capacity, members_only, status,
    kind, join_url, cutoff_min, series_id, repeat_every, created_ms, updated_ms";

/// An event and its hub's id (the hub is read after).
fn meetup_row(r: &Row) -> crate::storage::Result<(Meetup, Option<i64>)> {
    Ok((
        Meetup {
            id: r.get("id")?,
            tenant_id: r.get("tenant_id")?,
            venue: None,
            title: r.get("title")?,
            description: r.get("description")?,
            location: r.get("location")?,
            starts_ms: r.get("starts_ms")?,
            ends_ms: r.get("ends_ms")?,
            capacity: r.get("capacity")?,
            own_members_only: r.get("members_only")?,
            status: r.get("status")?,
            kind: r.get("kind")?,
            join_url: r.get("join_url")?,
            cutoff_min: r.get("cutoff_min")?,
            series_id: r.get("series_id")?,
            repeat_every: r.get("repeat_every")?,
            created_ms: r.get("created_ms")?,
            updated_ms: r.get("updated_ms")?,
        },
        r.get("venue_id")?,
    ))
}

fn with_venue(
    c: &Connection,
    rows: Vec<(Meetup, Option<i64>)>,
) -> crate::storage::Result<Vec<Meetup>> {
    let mut out = Vec::with_capacity(rows.len());
    for (mut m, v) in rows {
        if let Some(v) = v {
            m.venue = venue(c, &m.tenant_id, v)?;
        }
        out.push(m);
    }
    Ok(out)
}

pub fn meetup(c: &Connection, tenant: &str, id: i64) -> crate::storage::Result<Option<Meetup>> {
    let row = c
        .query_row(
            q(format!("SELECT {MEETUP_COLS} FROM meetups WHERE id = ?1 AND tenant_id = ?2"),
              format!("SELECT {MEETUP_COLS} FROM meetups WHERE id = type::record('meetups', $p1) AND tenant_id = $p2")),
            params![id, tenant],
            meetup_row,
        )
        .optional()?;
    Ok(with_venue(c, row.into_iter().collect())?.pop())
}

/// A brand's events: those not ended by `now` soonest first, or with `past`
/// those that have, latest first; at one hub if `venue` is given. Cancelled
/// ones only with `all`.
pub fn meetups(
    c: &Connection,
    tenant: &str,
    venue: Option<i64>,
    now: i64,
    past: bool,
    all: bool,
    limit: usize,
) -> crate::storage::Result<Vec<Meetup>> {
    let (cmp, order) = if past { ("<=", "DESC") } else { (">", "ASC") };
    let mut st = c.prepare(q(
        format!(
            "SELECT {MEETUP_COLS} FROM meetups WHERE tenant_id = ?1 AND (?2 IS NULL OR venue_id = ?2) AND ends_ms {cmp} ?3
           AND (?4 OR status = 'scheduled')
         ORDER BY starts_ms {order}, id LIMIT ?5"
        ),
        format!(
            "SELECT {MEETUP_COLS} FROM meetups WHERE tenant_id = $p1 AND ($p2 = NONE OR venue_id = $p2) AND ends_ms {cmp} $p3
           AND ($p4 = 1 OR status = 'scheduled')
         ORDER BY starts_ms {order}, id LIMIT $p5"
        ),
    ))?;
    let rows = st
        .query_map(
            params![tenant, venue, now, all, limit.clamp(1, MAX_LIST) as i64],
            meetup_row,
        )?
        .collect::<crate::storage::Result<Vec<_>>>()?;
    with_venue(c, rows)
}

/// What a calendar asks for: the events overlapping `[from, to)`, soonest
/// first. Cancelled ones only with `all`, or when `viewer` had a place at
/// them (so their calendar shows it was cancelled). With `mine`, only those
/// `viewer` is booked or waiting on.
pub struct Range {
    pub from: i64,
    pub to: i64,
    pub venue: Option<i64>,
    pub viewer: Option<i64>,
    pub mine: bool,
    pub all: bool,
    pub limit: usize,
}

pub fn meetups_between(
    c: &Connection,
    tenant: &str,
    r: &Range,
) -> crate::storage::Result<Vec<Meetup>> {
    let mut st = c.prepare(q(
        format!(
            "SELECT {MEETUP_COLS} FROM meetups WHERE tenant_id = ?1 AND (?2 IS NULL OR venue_id = ?2) AND starts_ms < ?4 AND ends_ms > ?3
           AND (?6 OR status = 'scheduled' OR id IN (SELECT meetup_id FROM meetup_rsvps WHERE user_id = ?5))
           AND (NOT ?7 OR id IN (SELECT meetup_id FROM meetup_rsvps WHERE user_id = ?5))
         ORDER BY starts_ms, id LIMIT ?8"
        ),
        format!(
            "LET $mine = (SELECT VALUE meetup_id FROM meetup_rsvps WHERE user_id = $p5);
         SELECT {MEETUP_COLS} FROM meetups WHERE tenant_id = $p1 AND ($p2 = NONE OR venue_id = $p2) AND starts_ms < $p4 AND ends_ms > $p3
           AND ($p6 = 1 OR status = 'scheduled' OR record::id(id) IN $mine)
           AND ($p7 = 0 OR record::id(id) IN $mine)
         ORDER BY starts_ms, id LIMIT $p8"
        ),
    ))?;
    let rows = st
        .query_map(
            params![
                tenant,
                r.venue,
                r.from,
                r.to,
                r.viewer,
                r.all,
                r.mine,
                r.limit.clamp(1, MAX_LIST) as i64
            ],
            meetup_row,
        )?
        .collect::<crate::storage::Result<Vec<_>>>()?;
    with_venue(c, rows)
}

/// Booked places.
pub fn going(c: &Connection, meetup: i64) -> crate::storage::Result<i64> {
    c.query_row(
        q("SELECT COUNT(*) FROM meetup_rsvps WHERE meetup_id = ?1 AND state = 'booked'",
          "RETURN count(SELECT VALUE id FROM meetup_rsvps WHERE meetup_id = $p1 AND state = 'booked')"),
        [meetup],
        |r| r.get(0),
    )
}

pub fn waiting(c: &Connection, meetup: i64) -> crate::storage::Result<i64> {
    c.query_row(
        q("SELECT COUNT(*) FROM meetup_rsvps WHERE meetup_id = ?1 AND state = 'waiting'",
          "RETURN count(SELECT VALUE id FROM meetup_rsvps WHERE meetup_id = $p1 AND state = 'waiting')"),
        [meetup],
        |r| r.get(0),
    )
}

/// `user`'s place at `meetup`, and whether they were checked in.
pub fn booking(
    c: &Connection,
    meetup: i64,
    user: i64,
) -> crate::storage::Result<Option<(Booking, bool)>> {
    let row = c
        .query_row(
            q("SELECT state, seq, attended_ms IS NOT NULL FROM meetup_rsvps WHERE meetup_id = ?1 AND user_id = ?2",
              "SELECT VALUE [state, seq, attended_ms != NONE] FROM meetup_rsvps WHERE meetup_id = $p1 AND user_id = $p2"),
            params![meetup, user],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, bool>(2)?)),
        )
        .optional()?;
    let Some((state, seq, attended)) = row else {
        return Ok(None);
    };
    if state == "booked" {
        return Ok(Some((Booking::Booked, attended)));
    }
    let ahead: i64 = c.query_row(
        q("SELECT COUNT(*) FROM meetup_rsvps WHERE meetup_id = ?1 AND state = 'waiting' AND seq < ?2",
          "RETURN count(SELECT VALUE id FROM meetup_rsvps WHERE meetup_id = $p1 AND state = 'waiting' AND seq < $p2)"),
        params![meetup, seq],
        |r| r.get(0),
    )?;
    Ok(Some((Booking::Waiting(ahead + 1), attended)))
}

pub fn view_meetup(
    c: &Connection,
    viewer: &User,
    member: bool,
    m: &Meetup,
    now: i64,
) -> crate::storage::Result<MeetupView> {
    let locked = m.members_only() && !member;
    let going = going(c, m.id)?;
    let mine = booking(c, m.id, viewer.id)?;
    let booked = matches!(mine, Some((Booking::Booked, _)));
    Ok(MeetupView {
        id: m.id,
        title: m.title.clone(),
        description: m.description.clone(),
        kind: m.kind.clone(),
        location: if locked {
            String::new()
        } else {
            m.location.clone()
        },
        hub: m.venue.as_ref().map(|v| HubRef {
            id: v.id,
            name: v.name.clone(),
            city: v.city.clone(),
            address: if locked {
                String::new()
            } else {
                v.address.clone()
            },
        }),
        starts_ms: m.starts_ms,
        ends_ms: m.ends_ms,
        capacity: m.capacity,
        going,
        spots_left: m.capacity.map(|cap| (cap - going).max(0)),
        waiting: waiting(c, m.id)?,
        members_only: m.members_only(),
        locked,
        status: m.status.clone(),
        rsvp: booked,
        my_booking: mine.map(|(b, _)| match b {
            Booking::Booked => "booked",
            Booking::Waiting(_) => "waiting",
        }),
        waiting_position: match mine {
            Some((Booking::Waiting(n), _)) => Some(n),
            _ => None,
        },
        attended: mine.is_some_and(|(_, a)| a),
        join_url: (booked && !locked && !m.join_url.is_empty()).then(|| m.join_url.clone()),
        cutoff_min: m.cutoff_min,
        booking_closes_ms: m.cutoff_min.map(|_| m.booking_closes_ms()),
        booking_open: !locked && m.booking_open(now),
        series_id: m.series_id,
        repeat_every: m.repeat_every.clone(),
        updated_ms: m.updated_ms,
    })
}

/// Whether `viewer` counts as a member for hubs and events.
pub fn member(c: &Connection, viewer: &User) -> crate::storage::Result<bool> {
    community::is_member(c, viewer, Cap::EventsManage)
}

/// Book a place, or say "I'm coming" when there is no limit. When the
/// event is full: refused, unless `waitlist`, which joins the waiting list
/// at the back. Idempotent: a member who has a place (or is waiting) keeps
/// it. Refused when the event is locked to the viewer, cancelled, over or
/// past its cut-off. Run it inside a transaction.
pub fn book(
    c: &Connection,
    viewer: &User,
    id: i64,
    now: i64,
    waitlist: bool,
) -> Change<MeetupView> {
    if !charts::in_good_standing(viewer) {
        return Err(Refused::NotFound);
    }
    let m = meetup(c, &viewer.tenant_id, id)?.ok_or(Refused::NotFound)?;
    let is_member = member(c, viewer)?;
    if booking(c, id, viewer.id)?.is_none() {
        if m.members_only() && !is_member {
            return Err(Refused::Forbidden("this event is for members only".into()));
        }
        if m.status != "scheduled" || m.ends_ms <= now {
            return Err(Refused::Bad("this event is not taking bookings".into()));
        }
        if !m.booking_open(now) {
            return Err(Refused::Bad("bookings for this event have closed".into()));
        }
        let free = match m.capacity {
            Some(cap) => going(c, id)? < cap,
            None => true,
        };
        let state = match (free, waitlist) {
            (true, _) => "booked",
            (false, true) => "waiting",
            (false, false) => return Err(Refused::Forbidden("this event is full".into())),
        };
        c.execute(
            q("INSERT INTO meetup_rsvps (meetup_id, user_id, created_ms, state, seq)
             VALUES (?1, ?2, ?3, ?4, (SELECT COALESCE(MAX(seq), 0) + 1 FROM meetup_rsvps WHERE meetup_id = ?1))",
              "LET $seq = ((SELECT VALUE seq FROM meetup_rsvps WHERE meetup_id = $p1 ORDER BY seq DESC LIMIT 1)[0] ?? 0) + 1;
               CREATE meetup_rsvps SET meetup_id = $p1, user_id = $p2, created_ms = $p3, state = $p4, seq = $seq"),
            params![id, viewer.id, now, state],
        )?;
    }
    Ok(view_meetup(c, viewer, is_member, &m, now)?)
}

/// Cancel a booking or leave the waiting list. A freed place goes to the
/// first waiting members ([`promote`]); returns who they are. Run it inside
/// a transaction.
pub fn cancel(c: &Connection, viewer: &User, id: i64, now: i64) -> Change<(MeetupView, Vec<i64>)> {
    let m = meetup(c, &viewer.tenant_id, id)?.ok_or(Refused::NotFound)?;
    let was = booking(c, id, viewer.id)?;
    c.execute(
        q(
            "DELETE FROM meetup_rsvps WHERE meetup_id = ?1 AND user_id = ?2",
            "DELETE meetup_rsvps WHERE meetup_id = $p1 AND user_id = $p2 RETURN BEFORE",
        ),
        params![id, viewer.id],
    )?;
    let promoted = if matches!(was, Some((Booking::Booked, _))) {
        promote(c, &m, now)?
    } else {
        Vec::new()
    };
    let is_member = member(c, viewer)?;
    Ok((view_meetup(c, viewer, is_member, &m, now)?, promoted))
}

/// Book the first waiting members into the free places, in arrival order,
/// while the event is scheduled and has not started. Returns their ids.
pub fn promote(c: &Connection, m: &Meetup, now: i64) -> crate::storage::Result<Vec<i64>> {
    let m = match meetup(c, &m.tenant_id, m.id)? {
        Some(m) if m.status == "scheduled" && now < m.starts_ms => m,
        _ => return Ok(Vec::new()),
    };
    let free = match m.capacity {
        Some(cap) => (cap - going(c, m.id)?).max(0),
        None => i64::MAX,
    };
    if free == 0 {
        return Ok(Vec::new());
    }
    let mut st = c.prepare(q(
        "SELECT user_id FROM meetup_rsvps WHERE meetup_id = ?1 AND state = 'waiting' ORDER BY seq, user_id LIMIT ?2",
        "SELECT VALUE user_id FROM (SELECT user_id, seq FROM meetup_rsvps WHERE meetup_id = $p1 AND state = 'waiting' ORDER BY seq, user_id LIMIT $p2)",
    ))?;
    let ids = st
        .query_map(params![m.id, free], |r| r.get::<_, i64>(0))?
        .collect::<crate::storage::Result<Vec<_>>>()?;
    for u in &ids {
        c.execute(
            q(
                "UPDATE meetup_rsvps SET state = 'booked' WHERE meetup_id = ?1 AND user_id = ?2",
                "UPDATE meetup_rsvps SET state = 'booked' WHERE meetup_id = $p1 AND user_id = $p2",
            ),
            params![m.id, u],
        )?;
    }
    Ok(ids)
}

/// The events `viewer` is booked or waiting on that have not ended, soonest first.
pub fn my_rsvps(c: &Connection, viewer: &User, now: i64) -> crate::storage::Result<Vec<Meetup>> {
    let mut st = c.prepare(q(
        format!(
            "SELECT {MEETUP_COLS} FROM meetups WHERE tenant_id = ?1 AND ends_ms > ?2
           AND id IN (SELECT meetup_id FROM meetup_rsvps WHERE user_id = ?3)
         ORDER BY starts_ms, id LIMIT {MAX_LIST}"
        ),
        format!(
            "LET $mine = (SELECT VALUE meetup_id FROM meetup_rsvps WHERE user_id = $p3);
         SELECT {MEETUP_COLS} FROM meetups WHERE tenant_id = $p1 AND ends_ms > $p2
           AND record::id(id) IN $mine
         ORDER BY starts_ms, id LIMIT {MAX_LIST}"
        ),
    ))?;
    let rows = st
        .query_map(params![viewer.tenant_id, now, viewer.id], meetup_row)?
        .collect::<crate::storage::Result<Vec<_>>>()?;
    with_venue(c, rows)
}

/// One row of an event's attendee list, for staff.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Attendee {
    pub user_id: i64,
    pub name: String,
    /// booked or waiting.
    pub state: String,
    /// On the waiting list, 1-based.
    pub position: Option<i64>,
    pub joined_ms: i64,
    pub attended: bool,
}

/// Who is booked (in booking order), then who is waiting (in queue order).
pub fn attendee_list(c: &Connection, tenant: &str, id: i64) -> Change<Vec<Attendee>> {
    meetup(c, tenant, id)?.ok_or(Refused::NotFound)?;
    let mut st = c.prepare(
        q("SELECT u.id, u.name, r.state, r.created_ms, r.attended_ms IS NOT NULL FROM meetup_rsvps r JOIN users u ON u.id = r.user_id
         WHERE r.meetup_id = ?1 AND u.tenant_id = ?2 ORDER BY r.state = 'waiting', r.seq, r.created_ms, u.id",
          "SELECT VALUE [user_id, name, state, created_ms, attended] FROM (
             SELECT user_id, type::record('users', user_id).name AS name, state, created_ms, attended_ms != NONE AS attended,
                    state = 'waiting' AS queued, seq
             FROM meetup_rsvps WHERE meetup_id = $p1 AND type::record('users', user_id).tenant_id = $p2
             ORDER BY queued, seq, created_ms, user_id)"),
    )?;
    let rows = st.query_map(params![id, tenant], |r| {
        Ok(Attendee {
            user_id: r.get(0)?,
            name: r.get(1)?,
            state: r.get(2)?,
            position: None,
            joined_ms: r.get(3)?,
            attended: r.get(4)?,
        })
    })?;
    let mut out = rows.collect::<crate::storage::Result<Vec<_>>>()?;
    let mut n = 0;
    for a in out.iter_mut().filter(|a| a.state == "waiting") {
        n += 1;
        a.position = Some(n);
    }
    Ok(out)
}

/// Who is booked, for staff: names only.
pub fn attendees(c: &Connection, tenant: &str, id: i64) -> Change<Vec<Owner>> {
    Ok(attendee_list(c, tenant, id)?
        .into_iter()
        .filter(|a| a.state == "booked")
        .map(|a| Owner {
            id: a.user_id,
            name: a.name,
        })
        .collect())
}

/// Mark a booked member as there (or not).
pub fn check_in(
    c: &Connection,
    tenant: &str,
    id: i64,
    user: i64,
    attended: bool,
    now: i64,
) -> Change<()> {
    meetup(c, tenant, id)?.ok_or(Refused::NotFound)?;
    let n = c.execute(
        q(
            "UPDATE meetup_rsvps SET attended_ms = CASE WHEN ?3 THEN COALESCE(attended_ms, ?4) END
         WHERE meetup_id = ?1 AND user_id = ?2 AND state = 'booked'",
            "UPDATE meetup_rsvps SET attended_ms = IF $p3 = 1 { attended_ms ?? $p4 } ELSE { NONE }
         WHERE meetup_id = $p1 AND user_id = $p2 AND state = 'booked'",
        ),
        params![id, user, attended, now],
    )?;
    if n == 0 {
        Err(Refused::Bad(
            "only a booked member can be checked in".into(),
        ))
    } else {
        Ok(())
    }
}

/// Who a staff message goes to: the booked, the waiting, or both.
pub fn recipients(c: &Connection, tenant: &str, id: i64, to: &str) -> Change<Vec<i64>> {
    let want: &[&str] = match to {
        "booked" => &["booked"],
        "waiting" => &["waiting"],
        "everyone" => &["booked", "waiting"],
        _ => return Err(Refused::Bad("to is booked, waiting or everyone".into())),
    };
    Ok(attendee_list(c, tenant, id)?
        .into_iter()
        .filter(|a| want.contains(&a.state.as_str()))
        .map(|a| a.user_id)
        .collect())
}

/// An attendee list as CSV: one row per member, cells that a spreadsheet
/// would run as a formula made plain.
pub fn attendees_csv(list: &[Attendee]) -> String {
    fn cell(s: &str) -> String {
        let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            format!("'{s}")
        } else {
            s.to_string()
        };
        if s.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s
        }
    }
    let mut out = String::from("name,state,waiting_position,joined_utc,attended\r\n");
    for a in list {
        let joined = crate::ics::utc_iso(a.joined_ms);
        let pos = a.position.map(|p| p.to_string()).unwrap_or_default();
        out.push_str(&format!(
            "{},{},{},{},{}\r\n",
            cell(&a.name),
            a.state,
            pos,
            joined,
            if a.attended { "yes" } else { "no" }
        ));
    }
    out
}

/// Repeat an event: `count` occurrences in all, the first included.
/// `starts_ms` are the later occurrences' starts as the staff member's
/// device worked them out in its own time zone (so a weekly event keeps its
/// local time across a clock change); without them the hub repeats in UTC,
/// a week apart or on the same date each month (months without that date
/// are skipped).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    pub every: String,
    pub count: usize,
    #[serde(default)]
    pub starts_ms: Option<Vec<i64>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeetupIn {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub hub_id: Option<i64>,
    pub starts_ms: i64,
    pub ends_ms: i64,
    #[serde(default)]
    pub capacity: Option<i64>,
    #[serde(default)]
    pub members_only: bool,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub join_url: String,
    #[serde(default)]
    pub cutoff_min: Option<i64>,
    #[serde(default)]
    pub repeat: Option<Repeat>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeetupPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub hub_id: Option<Option<i64>>,
    pub starts_ms: Option<i64>,
    pub ends_ms: Option<i64>,
    #[serde(default, deserialize_with = "nullable")]
    pub capacity: Option<Option<i64>>,
    pub members_only: Option<bool>,
    /// scheduled or cancelled.
    pub status: Option<String>,
    pub kind: Option<String>,
    pub join_url: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub cutoff_min: Option<Option<i64>>,
    /// Apply this to this and the later occurrences of its series (times excepted).
    #[serde(default)]
    pub series: bool,
}

fn hub_of(c: &Connection, tenant: &str, id: Option<i64>) -> Change<Option<i64>> {
    match id {
        None => Ok(None),
        Some(id) => Ok(Some(
            venue(c, tenant, id)?
                .ok_or_else(|| Refused::Bad("no such hub in this brand".into()))?
                .id,
        )),
    }
}

fn times(starts: i64, ends: i64) -> Change<(i64, i64)> {
    let s = community::time_ms(starts, "starts_ms").map_err(Refused::Bad)?;
    let e = community::time_ms(ends, "ends_ms").map_err(Refused::Bad)?;
    if e <= s {
        return Err(Refused::Bad("an event ends after it starts".into()));
    }
    Ok((s, e))
}

fn capacity(cap: Option<i64>) -> Change<Option<i64>> {
    match cap {
        Some(n) if !(1..=100_000).contains(&n) => Err(Refused::Bad(
            "capacity is 1 to 100000, or null for no limit".into(),
        )),
        cap => Ok(cap),
    }
}

fn cutoff(m: Option<i64>) -> Change<Option<i64>> {
    match m {
        Some(n) if !(0..=525_600).contains(&n) => Err(Refused::Bad(
            "cutoff_min is 0 to 525600 minutes, or null for none".into(),
        )),
        m => Ok(m),
    }
}

/// The kind and join link together: an online event needs an https link,
/// an in-person one has none.
fn kind_and_link(kind: &str, join_url: &str) -> Change<(String, String)> {
    let url = community::url(join_url, "join_url").map_err(Refused::Bad)?;
    match kind {
        "online" if url.is_empty() => Err(Refused::Bad("an online event needs a join_url".into())),
        "online" => Ok(("online".into(), url)),
        "in_person" if !url.is_empty() => {
            Err(Refused::Bad("an in-person event has no join_url".into()))
        }
        "in_person" => Ok(("in_person".into(), url)),
        _ => Err(Refused::Bad("kind is in_person or online".into())),
    }
}

/// The starts of a series' occurrences after the first.
fn later_starts(first: i64, r: &Repeat) -> Change<Vec<i64>> {
    if !(2..=MAX_SERIES).contains(&r.count) {
        return Err(Refused::Bad(format!(
            "a series has 2 to {MAX_SERIES} occurrences"
        )));
    }
    if r.every != "week" && r.every != "month" {
        return Err(Refused::Bad("repeat.every is week or month".into()));
    }
    let starts = match &r.starts_ms {
        Some(s) => s.clone(),
        None => utc_repeats(first, &r.every, r.count - 1),
    };
    if starts.len() != r.count - 1 {
        return Err(Refused::Bad(
            "repeat.starts_ms lists the occurrences after the first: count - 1 of them".into(),
        ));
    }
    let mut prev = first;
    for s in &starts {
        community::time_ms(*s, "repeat.starts_ms").map_err(Refused::Bad)?;
        if *s <= prev {
            return Err(Refused::Bad(
                "repeat.starts_ms are in order, each after the one before".into(),
            ));
        }
        prev = *s;
    }
    Ok(starts)
}

/// `n` starts after `first`, a week apart, or on the same UTC date each
/// month (skipping months without it).
pub fn utc_repeats(first: i64, every: &str, n: usize) -> Vec<i64> {
    if every == "week" {
        return (1..=n as i64).map(|i| first + i * 7 * 86_400_000).collect();
    }
    let (days, rem) = (first.div_euclid(86_400_000), first.rem_euclid(86_400_000));
    let (y, m, d) = civil(days);
    let mut out = Vec::with_capacity(n);
    let (mut y2, mut m2) = (y, m);
    while out.len() < n {
        m2 += 1;
        if m2 > 12 {
            m2 = 1;
            y2 += 1;
        }
        if d <= days_in_month(y2, m2) {
            out.push(days_from_civil(y2, m2, d) * 86_400_000 + rem);
        }
    }
    out
}

/// Civil date (year, month, day) from days since 1970-01-01 (Howard Hinnant's algorithm).
pub fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Create an event, or with `repeat` a series of them; returns them in order.
pub fn create_meetup(c: &Connection, tenant: &str, by: i64, m: MeetupIn) -> Change<Vec<Meetup>> {
    let bad = Refused::Bad;
    let title = community::line(&m.title, 1, 120, "a title").map_err(bad)?;
    let description = community::lines(&m.description, 4000, "a description").map_err(bad)?;
    let location = community::lines(&m.location, 300, "a location").map_err(bad)?;
    let (s, e) = times(m.starts_ms, m.ends_ms)?;
    let cap = capacity(m.capacity)?;
    let cut = cutoff(m.cutoff_min)?;
    let (kind, join_url) = kind_and_link(m.kind.as_deref().unwrap_or("in_person"), &m.join_url)?;
    let hub = hub_of(c, tenant, m.hub_id)?;
    let later = match &m.repeat {
        Some(r) => later_starts(s, r)?,
        None => Vec::new(),
    };
    let every = m.repeat.as_ref().map(|r| r.every.clone());
    let now = crate::db::now_ms();
    let mut ids = Vec::new();
    let mut series: Option<i64> = None;
    for start in std::iter::once(s).chain(later) {
        c.execute(
            q("INSERT INTO meetups (tenant_id, venue_id, title, description, location, starts_ms, ends_ms, capacity, members_only, created_by,
                created_ms, updated_ms, kind, join_url, cutoff_min, series_id, repeat_every)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12, ?13, ?14, ?15, ?16)",
              "CREATE type::record('meetups', $id) SET tenant_id = $p1, venue_id = $p2, title = $p3, description = $p4, location = $p5,
                starts_ms = $p6, ends_ms = $p7, capacity = $p8, members_only = $p9, created_by = $p10, created_ms = $p11, updated_ms = $p11,
                kind = $p12, join_url = $p13, cutoff_min = $p14, series_id = $p15, repeat_every = $p16")
            .new_id("meetups"),
            params![tenant, hub, title, description, location, start, start + (e - s), cap, m.members_only, by, now, kind, join_url, cut, series, every],
        )?;
        let id = c.last_insert_rowid();
        if every.is_some() && series.is_none() {
            series = Some(id);
            c.execute(
                q(
                    "UPDATE meetups SET series_id = ?1 WHERE id = ?1",
                    "UPDATE meetups SET series_id = $p1 WHERE id = type::record('meetups', $p1)",
                ),
                [id],
            )?;
        }
        ids.push(id);
    }
    let mut out = Vec::new();
    for id in ids {
        out.push(meetup(c, tenant, id)?.ok_or(Refused::NotFound)?);
    }
    Ok(out)
}

/// An event that changed, and who to tell: those booked off the waiting
/// list, and (when it was cancelled) everyone who had a place or was waiting.
#[derive(Debug)]
pub struct Updated {
    pub event: Meetup,
    pub promoted: Vec<i64>,
    pub cancelled_for: Vec<i64>,
}

/// Change an event; with `series`, this one and its series' later
/// occurrences (each keeps its own times). Run it inside a transaction.
pub fn update_meetup(
    c: &Connection,
    tenant: &str,
    id: i64,
    p: MeetupPatch,
    now: i64,
) -> Change<Vec<Updated>> {
    let first = meetup(c, tenant, id)?.ok_or(Refused::NotFound)?;
    let mut targets = vec![first.clone()];
    if p.series {
        if let Some(sid) = first.series_id {
            let mut st = c.prepare(q(
                "SELECT id FROM meetups WHERE tenant_id = ?1 AND series_id = ?2 AND starts_ms > ?3 AND id <> ?4 ORDER BY starts_ms",
                "SELECT VALUE id FROM (SELECT id, starts_ms FROM meetups WHERE tenant_id = $p1 AND series_id = $p2 AND starts_ms > $p3
                   AND id != type::record('meetups', $p4) ORDER BY starts_ms)",
            ))?;
            let ids = st
                .query_map(params![tenant, sid, first.starts_ms, id], |r| {
                    r.get::<_, i64>(0)
                })?
                .collect::<crate::storage::Result<Vec<_>>>()?;
            for i in ids {
                targets.extend(meetup(c, tenant, i)?);
            }
        }
    }
    let mut out = Vec::new();
    for (i, m) in targets.into_iter().enumerate() {
        let mut p = p.clone();
        if i > 0 {
            p.starts_ms = None;
            p.ends_ms = None;
        }
        out.push(update_one(c, tenant, m, p, now)?);
    }
    Ok(out)
}

fn update_one(
    c: &Connection,
    tenant: &str,
    m: Meetup,
    p: MeetupPatch,
    now: i64,
) -> Change<Updated> {
    let id = m.id;
    let bad = Refused::Bad;
    let title = p
        .title
        .map(|t| community::line(&t, 1, 120, "a title"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(m.title.clone());
    let description = p
        .description
        .map(|t| community::lines(&t, 4000, "a description"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(m.description.clone());
    let location = p
        .location
        .map(|t| community::lines(&t, 300, "a location"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(m.location.clone());
    let (s, e) = times(
        p.starts_ms.unwrap_or(m.starts_ms),
        p.ends_ms.unwrap_or(m.ends_ms),
    )?;
    let cap = match p.capacity {
        Some(cap) => capacity(cap)?,
        None => m.capacity,
    };
    let cut = match p.cutoff_min {
        Some(cut) => cutoff(cut)?,
        None => m.cutoff_min,
    };
    let kind = p.kind.unwrap_or(m.kind.clone());
    // Turning an online event into an in-person one drops its link.
    let link = p.join_url.unwrap_or_else(|| {
        if kind == "online" {
            m.join_url.clone()
        } else {
            String::new()
        }
    });
    let (kind, join_url) = kind_and_link(&kind, &link)?;
    let hub = match p.hub_id {
        Some(h) => hub_of(c, tenant, h)?,
        None => m.venue.as_ref().map(|v| v.id),
    };
    let status = match p.status.as_deref() {
        None => m.status.clone(),
        Some(st @ ("scheduled" | "cancelled")) => st.to_string(),
        Some(_) => return Err(Refused::Bad("status is scheduled or cancelled".into())),
    };
    c.execute(
        q("UPDATE meetups SET venue_id = ?3, title = ?4, description = ?5, location = ?6, starts_ms = ?7, ends_ms = ?8, capacity = ?9,
            members_only = ?10, status = ?11, updated_ms = ?12, kind = ?13, join_url = ?14, cutoff_min = ?15
         WHERE id = ?1 AND tenant_id = ?2",
          "UPDATE meetups SET venue_id = $p3, title = $p4, description = $p5, location = $p6, starts_ms = $p7, ends_ms = $p8, capacity = $p9,
            members_only = $p10, status = $p11, updated_ms = $p12, kind = $p13, join_url = $p14, cutoff_min = $p15
         WHERE id = type::record('meetups', $p1) AND tenant_id = $p2"),
        params![id, tenant, hub, title, description, location, s, e, cap, p.members_only.unwrap_or(m.own_members_only), status,
            crate::db::now_ms(), kind, join_url, cut],
    )?;
    let event = meetup(c, tenant, id)?.ok_or(Refused::NotFound)?;
    let cancelled_for = if m.status == "scheduled" && event.status == "cancelled" {
        attendee_list(c, tenant, id)?
            .into_iter()
            .map(|a| a.user_id)
            .collect()
    } else {
        Vec::new()
    };
    let promoted = promote(c, &event, now)?;
    Ok(Updated {
        event,
        promoted,
        cancelled_for,
    })
}

/// Delete an event; with `series`, this one and its series' later occurrences.
/// Returns the ids deleted.
pub fn remove_meetup(c: &Connection, tenant: &str, id: i64, series: bool) -> Change<Vec<i64>> {
    let m = meetup(c, tenant, id)?.ok_or(Refused::NotFound)?;
    let ids: Vec<i64> = match (series, m.series_id) {
        (true, Some(sid)) => {
            let mut st = c.prepare(q(
                "SELECT id FROM meetups WHERE tenant_id = ?1 AND series_id = ?2 AND (starts_ms > ?3 OR id = ?4)",
                "SELECT VALUE id FROM meetups WHERE tenant_id = $p1 AND series_id = $p2 AND (starts_ms > $p3 OR id = type::record('meetups', $p4))",
            ))?;
            let rows = st.query_map(params![tenant, sid, m.starts_ms, id], |r| {
                r.get::<_, i64>(0)
            })?;
            rows.collect::<crate::storage::Result<Vec<_>>>()?
        }
        _ => vec![id],
    };
    for i in &ids {
        c.execute(
            q(
                "DELETE FROM meetups WHERE id = ?1 AND tenant_id = ?2",
                "DELETE meetups WHERE id = type::record('meetups', $p1) AND tenant_id = $p2",
            ),
            params![i, tenant],
        )?;
    }
    Ok(ids)
}

// ---- reminders ----------------------------------------------------------------------

/// A reminder to send now: the event, its lead, and who to tell.
#[derive(Debug, Clone, PartialEq)]
pub struct Due {
    pub event: Meetup,
    pub lead_min: i64,
    pub users: Vec<i64>,
}

/// The lead whose time has come for an event starting at `starts`: the
/// smallest lead already reached, None before the first or once it started.
pub fn current_lead(starts: i64, now: i64) -> Option<i64> {
    if now >= starts {
        return None;
    }
    LEADS_MIN
        .iter()
        .copied()
        .filter(|l| now >= starts - l * 60_000)
        .min()
}

/// The reminders due at `now`, each marked sent as it is returned. Only the
/// latest lead reached is sent, so a hub that was down sends no backlog.
/// Events of brands with hubs and events off, or suspended, are skipped and
/// not marked. Only booked members in good standing who may still see the
/// event are told.
pub fn due(c: &Connection, now: i64) -> crate::storage::Result<Vec<Due>> {
    let horizon = now + LEADS_MIN.iter().max().copied().unwrap_or(0) * 60_000;
    let mut st = c.prepare(q(
        format!(
            "SELECT {MEETUP_COLS} FROM meetups WHERE status = 'scheduled' AND starts_ms > ?1 AND starts_ms <= ?2
           AND tenant_id IN (SELECT id FROM tenants WHERE hubs_and_events = 1 AND status = 'active')
         ORDER BY starts_ms, id"
        ),
        format!(
            "LET $on = (SELECT VALUE record::id(id) FROM tenants WHERE hubs_and_events = 1 AND status = 'active');
         SELECT {MEETUP_COLS} FROM meetups WHERE status = 'scheduled' AND starts_ms > $p1 AND starts_ms <= $p2
           AND tenant_id IN $on
         ORDER BY starts_ms, id"
        ),
    ))?;
    let rows = st
        .query_map(params![now, horizon], meetup_row)?
        .collect::<crate::storage::Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for m in with_venue(c, rows)? {
        let Some(lead) = current_lead(m.starts_ms, now) else {
            continue;
        };
        let fresh = c.execute(
            q("INSERT OR IGNORE INTO meetup_reminders (meetup_id, starts_ms, lead_min, sent_ms) VALUES (?1, ?2, ?3, ?4)",
              "IF count(SELECT VALUE id FROM meetup_reminders WHERE meetup_id = $p1 AND starts_ms = $p2 AND lead_min = $p3) = 0 {
                   CREATE meetup_reminders SET meetup_id = $p1, starts_ms = $p2, lead_min = $p3, sent_ms = $p4
               } ELSE { [] }"),
            params![m.id, m.starts_ms, lead, now],
        )? == 1;
        if !fresh {
            continue;
        }
        let mut users = Vec::new();
        let mut st = c.prepare(q(
            "SELECT user_id FROM meetup_rsvps WHERE meetup_id = ?1 AND state = 'booked' ORDER BY user_id",
            "SELECT VALUE user_id FROM meetup_rsvps WHERE meetup_id = $p1 AND state = 'booked' ORDER BY user_id",
        ))?;
        for id in st
            .query_map([m.id], |r| r.get::<_, i64>(0))?
            .collect::<crate::storage::Result<Vec<_>>>()?
        {
            let Some(u) = store::user_in(c, &m.tenant_id, id)? else {
                continue;
            };
            if charts::in_good_standing(&u) && (!m.members_only() || member(c, &u)?) {
                users.push(u.id);
            }
        }
        out.push(Due {
            event: m,
            lead_min: lead,
            users,
        });
    }
    Ok(out)
}

/// When it starts, in words: "in 24 hours", "in 1 hour", "in 20 min".
pub fn starts_in(starts: i64, now: i64) -> String {
    let mins = ((starts - now) as f64 / 60_000.0).ceil().max(1.0) as i64;
    match mins {
        m if m >= 120 => format!("in {} hours", (m + 30) / 60),
        m if m >= 60 => "in 1 hour".into(),
        m => format!("in {m} min"),
    }
}

// ---- telling members ----------------------------------------------------------------

/// What one reminder pass sent: (event, lead, streamed, pushed).
pub type Sent = Vec<(i64, i64, usize, usize)>;

impl crate::hub::Hub {
    /// Tell `users` about `event`: a `kind` frame on their stream when
    /// connected, a push (same kind) otherwise. `extra` is merged into the
    /// frame. Call it with the database unlocked. Returns (streamed, pushed).
    pub fn tell_about_event(
        self: &std::sync::Arc<Self>,
        kind: &'static str,
        event: &Meetup,
        users: &[i64],
        title: String,
        body: String,
        extra: serde_json::Value,
    ) -> crate::storage::Result<(usize, usize)> {
        if users.is_empty() {
            return Ok((0, 0));
        }
        let mut frame = serde_json::json!({"type": kind, "event_id": event.id, "title": event.title, "starts_ms": event.starts_ms});
        if let (Some(f), serde_json::Value::Object(x)) = (frame.as_object_mut(), extra) {
            f.extend(x);
        }
        let delivery = self.fanout.deliver(
            users,
            crate::fanout::Frame::Notice(kind, std::sync::Arc::from(frame.to_string())),
        );
        let note = crate::push::PushNote {
            event_id: event.id,
            channel_id: 0,
            kind: kind.into(),
            title,
            body,
            image_url: None,
            alert: None,
        };
        let pushed = self.push_offline(&delivery.offline, note)?;
        Ok((delivery.delivered.len(), pushed))
    }

    /// Tell members booked off a waiting list that they have a place.
    pub fn tell_promoted(
        self: &std::sync::Arc<Self>,
        event: &Meetup,
        users: &[i64],
    ) -> crate::storage::Result<(usize, usize)> {
        self.tell_about_event(
            "event_booking",
            event,
            users,
            "You have a place".into(),
            format!("A place opened up at {} and it is yours.", event.title),
            serde_json::json!({"state": "booked"}),
        )
    }

    /// Tell those with a place, or waiting, that an event was cancelled.
    pub fn tell_cancelled(
        self: &std::sync::Arc<Self>,
        event: &Meetup,
        users: &[i64],
    ) -> crate::storage::Result<(usize, usize)> {
        self.tell_about_event(
            "event_cancelled",
            event,
            users,
            "Event cancelled".into(),
            event.title.clone(),
            serde_json::json!({}),
        )
    }

    /// Send the event reminders due at `now` to the booked.
    pub fn send_event_reminders(
        self: &std::sync::Arc<Self>,
        now: i64,
    ) -> crate::storage::Result<Sent> {
        let due = {
            let c = self.db.lock().unwrap();
            due(&c, now)?
        };
        let mut out = Vec::new();
        for d in due {
            let title = format!("Starts {}", starts_in(d.event.starts_ms, now));
            let (streamed, pushed) = self.tell_about_event(
                "event_reminder",
                &d.event,
                &d.users,
                title,
                d.event.title.clone(),
                serde_json::json!({"lead_min": d.lead_min}),
            )?;
            out.push((d.event.id, d.lead_min, streamed, pushed));
        }
        Ok(out)
    }

    /// Every 30 s: send the event reminders that are due.
    pub fn spawn_event_reminders(self: &std::sync::Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                if let Err(e) = hub.send_event_reminders(hub.now_ms()) {
                    tracing::warn!("event reminders: {e}");
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000;

    #[test]
    fn the_current_lead_is_the_latest_reached() {
        let start = 10_000_000_000;
        let m = 60_000;
        assert_eq!(current_lead(start, start - 1441 * m), None);
        assert_eq!(current_lead(start, start - 1440 * m), Some(1440));
        assert_eq!(current_lead(start, start - 16 * m), Some(1440));
        assert_eq!(current_lead(start, start - 15 * m), Some(15));
        assert_eq!(current_lead(start, start - 1), Some(15));
        assert_eq!(current_lead(start, start), None);
    }

    #[test]
    fn starts_in_words() {
        let m = 60_000;
        assert_eq!(starts_in(1440 * m, 0), "in 24 hours");
        assert_eq!(starts_in(60 * m, 0), "in 1 hour");
        assert_eq!(starts_in(20 * m, 0), "in 20 min");
    }

    #[test]
    fn monthly_repeats_keep_the_date_and_skip_months_without_it() {
        // 31 Jan 2027 18:00 UTC.
        let first = days_from_civil(2027, 1, 31) * DAY + 18 * 3_600_000;
        let got: Vec<(i64, i64, i64)> = utc_repeats(first, "month", 3)
            .iter()
            .map(|s| civil(s.div_euclid(DAY)))
            .collect();
        assert_eq!(got, vec![(2027, 3, 31), (2027, 5, 31), (2027, 7, 31)]);
        assert!(
            utc_repeats(first, "month", 3)
                .iter()
                .all(|s| s.rem_euclid(DAY) == 18 * 3_600_000)
        );
        assert_eq!(
            utc_repeats(first, "week", 2),
            vec![first + 7 * DAY, first + 14 * DAY]
        );
        assert_eq!(civil(days_from_civil(2028, 2, 29)), (2028, 2, 29));
    }

    #[test]
    fn a_series_is_validated() {
        let r = |count, starts: Option<Vec<i64>>| Repeat {
            every: "week".into(),
            count,
            starts_ms: starts,
        };
        let first = 1_800_000_000_000;
        assert_eq!(later_starts(first, &r(3, None)).unwrap().len(), 2);
        assert!(later_starts(first, &r(1, None)).is_err());
        assert!(later_starts(first, &r(53, None)).is_err());
        assert!(
            later_starts(first, &r(3, Some(vec![first + DAY]))).is_err(),
            "count - 1 starts"
        );
        assert!(
            later_starts(first, &r(3, Some(vec![first + 2 * DAY, first + DAY]))).is_err(),
            "in order"
        );
        assert_eq!(
            later_starts(first, &r(3, Some(vec![first + DAY, first + 2 * DAY]))).unwrap(),
            vec![first + DAY, first + 2 * DAY]
        );
        assert!(
            later_starts(
                first,
                &Repeat {
                    every: "day".into(),
                    count: 2,
                    starts_ms: None
                }
            )
            .is_err()
        );
    }

    #[test]
    fn csv_cells_never_run_as_formulas() {
        let a = Attendee {
            user_id: 1,
            name: "=HYPERLINK(\"x\")".into(),
            state: "booked".into(),
            position: None,
            joined_ms: 0,
            attended: true,
        };
        let b = Attendee {
            user_id: 2,
            name: "Ann, Lee".into(),
            state: "waiting".into(),
            position: Some(1),
            joined_ms: 0,
            attended: false,
        };
        let csv = attendees_csv(&[a, b]);
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert_eq!(lines[0], "name,state,waiting_position,joined_utc,attended");
        assert_eq!(
            lines[1],
            "\"'=HYPERLINK(\"\"x\"\")\",booked,,1970-01-01T00:00:00Z,yes"
        );
        assert_eq!(lines[2], "\"Ann, Lee\",waiting,1,1970-01-01T00:00:00Z,no");
    }
}
