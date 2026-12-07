//! Weekly live calls: a brand's schedule (title, educator, start, duration,
//! join link, recording), "alerts on" per member, and reminders before each
//! call over the stream and push.
//!
//! **Who sees what.** Every member in good standing of the brand sees the
//! schedule. The join and recording links go only to those entitled to the
//! call: anyone in good standing for an open call, members
//! ([`community::is_member`]) for a members-only one, and holders of
//! `live.manage` always. Nothing crosses brands.
//!
//! **Reminders.** A member with alerts on is reminded [`LEADS_MIN`] minutes
//! before each call they are entitled to: over the stream when a phone is
//! connected, by push otherwise. [`due`] takes the time as an argument, so it
//! is tested without waiting. Only the latest lead whose time has come is
//! sent, once per call, start time and lead: a hub that was down does not
//! send a backlog, and a call moved to a new time reminds again.

use crate::storage::{Connection, OptionalExtension, Row, params, q};
use serde::{Deserialize, Serialize};

use crate::caps::Cap;
use crate::charts::{self, Change, Owner, Refused};
use crate::community::{self, nullable};
use crate::store::{self, User};

/// How long before a call its reminders go: a day, and a quarter of an hour.
pub const LEADS_MIN: &[i64] = &[1440, 15];
pub const MAX_UPCOMING: usize = 100;
/// Alerts on and off, per member per minute.
pub const WRITES_PER_MINUTE: u32 = 30;

/// A call as stored. `join_url` is the brand's: see [`Session`] for what a
/// member is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Stored {
    pub id: i64,
    pub tenant_id: String,
    pub educator: Option<Owner>,
    pub title: String,
    pub description: String,
    pub starts_ms: i64,
    pub duration_min: i64,
    pub join_url: String,
    pub recording_url: String,
    pub members_only: bool,
    pub status: String,
    pub created_ms: i64,
    pub updated_ms: i64,
}

impl Stored {
    pub fn ends_ms(&self) -> i64 {
        self.starts_ms + self.duration_min * 60_000
    }
}

/// A call as a member sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Session {
    pub id: i64,
    pub title: String,
    pub description: String,
    pub educator: Option<Owner>,
    pub starts_ms: i64,
    pub duration_min: i64,
    pub ends_ms: i64,
    pub members_only: bool,
    /// scheduled or cancelled.
    pub status: String,
    /// Whether the viewer may join: the links are shown only then.
    pub entitled: bool,
    pub join_url: Option<String>,
    pub recording_url: Option<String>,
    pub updated_ms: i64,
}

const COLS: &str = "s.id, s.tenant_id, s.educator_id, u.name AS educator_name, s.title, s.description, s.starts_ms, s.duration_min,
    s.join_url, s.recording_url, s.members_only, s.status, s.created_ms, s.updated_ms";
const FROM: &str = "FROM live_sessions s LEFT JOIN users u ON u.id = s.educator_id";
/// The same in SurrealQL: the educator's name read through `educator_id`.
const COLS_S: &str = "id, tenant_id, educator_id, (IF educator_id != NONE { type::record('users', educator_id).name }) AS educator_name,
    title, description, starts_ms, duration_min, join_url, recording_url, members_only, status, created_ms, updated_ms";
const FROM_S: &str = "FROM live_sessions";

fn row(r: &Row) -> crate::storage::Result<Stored> {
    let educator: Option<i64> = r.get("educator_id")?;
    Ok(Stored {
        id: r.get("id")?,
        tenant_id: r.get("tenant_id")?,
        educator: match educator {
            Some(id) => Some(Owner {
                id,
                name: r
                    .get::<_, Option<String>>("educator_name")?
                    .unwrap_or_default(),
            }),
            None => None,
        },
        title: r.get("title")?,
        description: r.get("description")?,
        starts_ms: r.get("starts_ms")?,
        duration_min: r.get("duration_min")?,
        join_url: r.get("join_url")?,
        recording_url: r.get("recording_url")?,
        members_only: r.get("members_only")?,
        status: r.get("status")?,
        created_ms: r.get("created_ms")?,
        updated_ms: r.get("updated_ms")?,
    })
}

pub fn get(c: &Connection, tenant: &str, id: i64) -> crate::storage::Result<Option<Stored>> {
    c.query_row(
        q(format!("SELECT {COLS} {FROM} WHERE s.id = ?1 AND s.tenant_id = ?2"),
          format!("SELECT {COLS_S} {FROM_S} WHERE id = type::record('live_sessions', $p1) AND tenant_id = $p2")),
        params![id, tenant],
        row,
    )
    .optional()
}

/// Whether `viewer` may join `s` now.
pub fn entitled(c: &Connection, viewer: &User, s: &Stored) -> crate::storage::Result<bool> {
    if viewer.tenant_id != s.tenant_id || !charts::in_good_standing(viewer) {
        return Ok(false);
    }
    if s.educator.as_ref().is_some_and(|e| e.id == viewer.id) {
        return Ok(true);
    }
    if !s.members_only {
        return Ok(true);
    }
    community::is_member(c, viewer, Cap::LiveManage)
}

pub fn view(c: &Connection, viewer: &User, s: &Stored) -> crate::storage::Result<Session> {
    let ok = entitled(c, viewer, s)?;
    let link = |u: &str| (ok && !u.is_empty()).then(|| u.to_string());
    Ok(Session {
        id: s.id,
        title: s.title.clone(),
        description: s.description.clone(),
        educator: s.educator.clone(),
        starts_ms: s.starts_ms,
        duration_min: s.duration_min,
        ends_ms: s.ends_ms(),
        members_only: s.members_only,
        status: s.status.clone(),
        entitled: ok,
        join_url: link(&s.join_url),
        recording_url: link(&s.recording_url),
        updated_ms: s.updated_ms,
    })
}

/// A brand's calls that have not ended by `now`, soonest first; with
/// `past`, those that have, latest first. Cancelled ones only with `all`.
pub fn list(
    c: &Connection,
    tenant: &str,
    now: i64,
    past: bool,
    all: bool,
    limit: usize,
) -> crate::storage::Result<Vec<Stored>> {
    let (cmp, order) = if past { ("<=", "DESC") } else { (">", "ASC") };
    let mut st = c.prepare(q(
        format!(
            "SELECT {COLS} {FROM} WHERE s.tenant_id = ?1 AND (s.starts_ms + s.duration_min * 60000) {cmp} ?2
           AND (?3 OR s.status = 'scheduled')
         ORDER BY s.starts_ms {order}, s.id LIMIT ?4"
        ),
        format!(
            "SELECT {COLS_S} {FROM_S} WHERE tenant_id = $p1 AND (starts_ms + duration_min * 60000) {cmp} $p2
           AND ($p3 = 1 OR status = 'scheduled')
         ORDER BY starts_ms {order}, id LIMIT $p4"
        ),
    ))?;
    let rows = st.query_map(
        params![tenant, now, all, limit.clamp(1, MAX_UPCOMING) as i64],
        row,
    )?;
    rows.collect()
}

/// The next scheduled call that has not ended: the one on now, or the soonest.
pub fn next(c: &Connection, tenant: &str, now: i64) -> crate::storage::Result<Option<Stored>> {
    Ok(list(c, tenant, now, false, false, 1)?.into_iter().next())
}

// ---- alerts on ------------------------------------------------------------------

pub fn alerts_on(c: &Connection, user: i64) -> crate::storage::Result<bool> {
    c.query_row(
        q(
            "SELECT 1 FROM live_alerts WHERE user_id = ?1",
            "SELECT VALUE 1 FROM live_alerts WHERE user_id = $p1",
        ),
        [user],
        |_| Ok(()),
    )
    .optional()
    .map(|r| r.is_some())
}

pub fn set_alerts(c: &Connection, user: i64, on: bool) -> crate::storage::Result<()> {
    if on {
        c.execute(
            q("INSERT OR IGNORE INTO live_alerts (user_id, created_ms) VALUES (?1, ?2)", "IF count(SELECT VALUE id FROM live_alerts WHERE user_id = $p1) = 0 { CREATE live_alerts SET user_id = $p1, created_ms = $p2 } ELSE { [] }"),
            params![user, crate::db::now_ms()],
        )?;
    } else {
        c.execute(
            q(
                "DELETE FROM live_alerts WHERE user_id = ?1",
                "DELETE live_alerts WHERE user_id = $p1 RETURN BEFORE",
            ),
            [user],
        )?;
    }
    Ok(())
}

// ---- staff changes ----------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionIn {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub educator_id: Option<i64>,
    pub starts_ms: i64,
    #[serde(default = "d_duration")]
    pub duration_min: i64,
    #[serde(default)]
    pub join_url: String,
    #[serde(default)]
    pub recording_url: String,
    #[serde(default)]
    pub members_only: bool,
}

fn d_duration() -> i64 {
    60
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionPatch {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub educator_id: Option<Option<i64>>,
    #[serde(default)]
    pub starts_ms: Option<i64>,
    #[serde(default)]
    pub duration_min: Option<i64>,
    #[serde(default)]
    pub join_url: Option<String>,
    #[serde(default)]
    pub recording_url: Option<String>,
    #[serde(default)]
    pub members_only: Option<bool>,
    /// scheduled or cancelled.
    #[serde(default)]
    pub status: Option<String>,
}

fn educator(c: &Connection, tenant: &str, id: Option<i64>) -> Change<Option<i64>> {
    match id {
        None => Ok(None),
        Some(id) => {
            let u = store::user_in(c, tenant, id)?
                .filter(charts::in_good_standing)
                .ok_or_else(|| {
                    Refused::Bad("the educator must be an active member of this brand".into())
                })?;
            Ok(Some(u.id))
        }
    }
}

fn duration(d: i64) -> Change<i64> {
    if (1..=720).contains(&d) {
        Ok(d)
    } else {
        Err(Refused::Bad("duration_min is 1 to 720".into()))
    }
}

pub fn create(c: &Connection, tenant: &str, by: i64, s: SessionIn) -> Change<Stored> {
    let bad = Refused::Bad;
    let title = community::line(&s.title, 1, 120, "a title").map_err(bad)?;
    let description = community::lines(&s.description, 2000, "a description").map_err(bad)?;
    let starts = community::time_ms(s.starts_ms, "starts_ms").map_err(bad)?;
    let dur = duration(s.duration_min)?;
    let join = community::url(&s.join_url, "join_url").map_err(bad)?;
    let rec = community::url(&s.recording_url, "recording_url").map_err(bad)?;
    let ed = educator(c, tenant, s.educator_id)?;
    let now = crate::db::now_ms();
    c.execute(
        q("INSERT INTO live_sessions (tenant_id, educator_id, title, description, starts_ms, duration_min, join_url, recording_url,
            members_only, created_by, created_ms, updated_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
          "CREATE type::record('live_sessions', $id) SET tenant_id = $p1, educator_id = $p2, title = $p3, description = $p4, starts_ms = $p5,
            duration_min = $p6, join_url = $p7, recording_url = $p8, members_only = $p9, created_by = $p10, created_ms = $p11, updated_ms = $p11")
        .new_id("live_sessions"),
        params![tenant, ed, title, description, starts, dur, join, rec, s.members_only, by, now],
    )?;
    get(c, tenant, c.last_insert_rowid())?.ok_or(Refused::NotFound)
}

pub fn update(c: &Connection, tenant: &str, id: i64, p: SessionPatch) -> Change<Stored> {
    let s = get(c, tenant, id)?.ok_or(Refused::NotFound)?;
    let bad = Refused::Bad;
    let title = p
        .title
        .map(|t| community::line(&t, 1, 120, "a title"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(s.title);
    let description = p
        .description
        .map(|t| community::lines(&t, 2000, "a description"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(s.description);
    let starts = p
        .starts_ms
        .map(|t| community::time_ms(t, "starts_ms"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(s.starts_ms);
    let dur = p
        .duration_min
        .map(duration)
        .transpose()?
        .unwrap_or(s.duration_min);
    let join = p
        .join_url
        .map(|u| community::url(&u, "join_url"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(s.join_url);
    let rec = p
        .recording_url
        .map(|u| community::url(&u, "recording_url"))
        .transpose()
        .map_err(bad)?
        .unwrap_or(s.recording_url);
    let ed = match p.educator_id {
        Some(e) => educator(c, tenant, e)?,
        None => s.educator.map(|e| e.id),
    };
    let status = match p.status.as_deref() {
        None => s.status,
        Some(st @ ("scheduled" | "cancelled")) => st.to_string(),
        Some(_) => return Err(Refused::Bad("status is scheduled or cancelled".into())),
    };
    c.execute(
        q("UPDATE live_sessions SET title = ?3, description = ?4, starts_ms = ?5, duration_min = ?6, join_url = ?7, recording_url = ?8,
            members_only = ?9, educator_id = ?10, status = ?11, updated_ms = ?12
         WHERE id = ?1 AND tenant_id = ?2",
          "UPDATE live_sessions SET title = $p3, description = $p4, starts_ms = $p5, duration_min = $p6, join_url = $p7, recording_url = $p8,
            members_only = $p9, educator_id = $p10, status = $p11, updated_ms = $p12
         WHERE id = type::record('live_sessions', $p1) AND tenant_id = $p2"),
        params![id, tenant, title, description, starts, dur, join, rec, p.members_only.unwrap_or(s.members_only), ed, status, crate::db::now_ms()],
    )?;
    get(c, tenant, id)?.ok_or(Refused::NotFound)
}

pub fn remove(c: &Connection, tenant: &str, id: i64) -> Change<()> {
    let n = c.execute(
        q("DELETE FROM live_sessions WHERE id = ?1 AND tenant_id = ?2", "DELETE live_sessions WHERE id = type::record('live_sessions', $p1) AND tenant_id = $p2 RETURN BEFORE"),
        params![id, tenant],
    )?;
    if n == 0 {
        Err(Refused::NotFound)
    } else {
        Ok(())
    }
}

// ---- reminders ---------------------------------------------------------------------

/// A reminder to send now: the call, its lead, and who to tell.
#[derive(Debug, Clone, PartialEq)]
pub struct Due {
    pub session: Stored,
    pub lead_min: i64,
    pub users: Vec<i64>,
}

/// The lead whose time has come for a call starting at `starts`: the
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

/// The reminders due at `now`, each marked sent as it is returned (so a
/// second call with the same `now` returns nothing). Calls of brands with
/// live calls off, or suspended, are skipped and not marked.
pub fn due(c: &Connection, now: i64) -> crate::storage::Result<Vec<Due>> {
    let horizon = now + LEADS_MIN.iter().max().copied().unwrap_or(0) * 60_000;
    let mut st = c.prepare(q(
        format!(
            "SELECT {COLS} {FROM} JOIN tenants t ON t.id = s.tenant_id
         WHERE s.status = 'scheduled' AND s.starts_ms > ?1 AND s.starts_ms <= ?2 AND t.live_calls = 1 AND t.status = 'active'
         ORDER BY s.starts_ms, s.id"
        ),
        format!(
            "SELECT {COLS_S} {FROM_S}
         WHERE status = 'scheduled' AND starts_ms > $p1 AND starts_ms <= $p2
           AND type::record('tenants', tenant_id).live_calls = 1 AND type::record('tenants', tenant_id).status = 'active'
         ORDER BY starts_ms, id"
        ),
    ))?;
    let sessions = st
        .query_map(params![now, horizon], row)?
        .collect::<crate::storage::Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for s in sessions {
        let Some(lead) = current_lead(s.starts_ms, now) else {
            continue;
        };
        let fresh = c.execute(
            q("INSERT OR IGNORE INTO live_reminders (session_id, starts_ms, lead_min, sent_ms) VALUES (?1, ?2, ?3, ?4)",
              "IF count(SELECT VALUE id FROM live_reminders WHERE session_id = $p1 AND starts_ms = $p2 AND lead_min = $p3) = 0 {
                   CREATE live_reminders SET session_id = $p1, starts_ms = $p2, lead_min = $p3, sent_ms = $p4
               } ELSE { [] }"),
            params![s.id, s.starts_ms, lead, now],
        )? == 1;
        if !fresh {
            continue;
        }
        let mut users = Vec::new();
        let mut st = c.prepare(q(
            "SELECT a.user_id FROM live_alerts a JOIN users u ON u.id = a.user_id WHERE u.tenant_id = ?1 ORDER BY a.user_id",
            "SELECT VALUE user_id FROM live_alerts WHERE type::record('users', user_id).tenant_id = $p1 ORDER BY user_id",
        ))?;
        let ids = st
            .query_map([&s.tenant_id], |r| r.get::<_, i64>(0))?
            .collect::<crate::storage::Result<Vec<_>>>()?;
        for id in ids {
            let Some(u) = store::user_in(c, &s.tenant_id, id)? else {
                continue;
            };
            if entitled(c, &u, &s)? {
                users.push(u.id);
            }
        }
        out.push(Due {
            session: s,
            lead_min: lead,
            users,
        });
    }
    Ok(out)
}

/// What a reminder says: (title, body).
pub fn reminder_text(s: &Stored, now: i64) -> (String, String) {
    let mins = ((s.starts_ms - now) as f64 / 60_000.0).ceil().max(1.0) as i64;
    let when = if mins >= 120 {
        format!("in {} hours", (mins + 30) / 60)
    } else {
        format!("in {mins} min")
    };
    (format!("Live call {when}"), s.title.clone())
}

// ---- sending ------------------------------------------------------------------------

/// What one reminder pass sent: (call, lead, streamed, pushed).
pub type Sent = Vec<(i64, i64, usize, usize)>;

impl crate::hub::Hub {
    /// Send the live-call reminders due at `now`: a `live_call` frame to the
    /// members connected, a push (kind `live_call`) to the rest.
    pub fn send_live_reminders(
        self: &std::sync::Arc<Self>,
        now: i64,
    ) -> crate::storage::Result<Sent> {
        let due = {
            let c = self.db.lock().unwrap();
            due(&c, now)?
        };
        let mut out = Vec::new();
        for d in due {
            let (title, body) = reminder_text(&d.session, now);
            let frame = serde_json::json!({
                "type": "live_call",
                "session_id": d.session.id,
                "title": d.session.title,
                "starts_ms": d.session.starts_ms,
                "lead_min": d.lead_min,
            });
            let delivery = self.fanout.deliver(
                &d.users,
                crate::fanout::Frame::Notice("live_call", std::sync::Arc::from(frame.to_string())),
            );
            let note = crate::push::PushNote {
                event_id: d.session.id,
                channel_id: 0,
                kind: "live_call".into(),
                title,
                body,
                image_url: None,
                alert: None,
            };
            let pushed = self.push_offline(&delivery.offline, note)?;
            out.push((d.session.id, d.lead_min, delivery.delivered.len(), pushed));
        }
        Ok(out)
    }

    /// Every 30 s: send the live-call reminders that are due.
    pub fn spawn_live_reminders(self: &std::sync::Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                if let Err(e) = hub.send_live_reminders(hub.now_ms()) {
                    tracing::warn!("live-call reminders: {e}");
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_lead_is_the_latest_reached() {
        let start = 10_000_000_000;
        let m = 60_000;
        assert_eq!(current_lead(start, start - 1500 * m), None);
        assert_eq!(current_lead(start, start - 1440 * m), Some(1440));
        assert_eq!(current_lead(start, start - 16 * m), Some(1440));
        assert_eq!(current_lead(start, start - 15 * m), Some(15));
        assert_eq!(current_lead(start, start - 1), Some(15));
        assert_eq!(current_lead(start, start), None);
    }

    #[test]
    fn reminder_words() {
        let s = Stored {
            id: 1,
            tenant_id: "t".into(),
            educator: None,
            title: "Gold weekly".into(),
            description: String::new(),
            starts_ms: 100 * 60_000 * 60,
            duration_min: 60,
            join_url: String::new(),
            recording_url: String::new(),
            members_only: false,
            status: "scheduled".into(),
            created_ms: 0,
            updated_ms: 0,
        };
        assert_eq!(
            reminder_text(&s, s.starts_ms - 15 * 60_000).0,
            "Live call in 15 min"
        );
        assert_eq!(
            reminder_text(&s, s.starts_ms - 1440 * 60_000).0,
            "Live call in 24 hours"
        );
    }
}
