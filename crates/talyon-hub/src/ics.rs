//! iCalendar (RFC 5545) for events: one event as a file to add to a
//! calendar, and each member's private feed of the events they are booked
//! or waiting on, which phones, Google Calendar and Outlook subscribe to.
//!
//! **The feed link.** `/v1/calendar/<token>.ics` with a random 32-byte
//! token. The hub keeps only its SHA-256, so the link is shown once when it
//! is made; making a new one ends the old, and the member may turn it off.
//! Every fetch checks again that the member is in good standing and the
//! brand's hubs and events are on. A join link is in the feed only for a
//! booked member who may still see the event.

use crate::storage::{Connection, OptionalExtension, params, q};

use crate::meetups::{self, Booking, Meetup};
use crate::store::{self, User};

/// `ms` as `YYYYMMDDTHHMMSSZ`.
pub fn utc_stamp(ms: i64) -> String {
    let (y, mo, d, h, mi, s) = parts(ms);
    format!("{y:04}{mo:02}{d:02}T{h:02}{mi:02}{s:02}Z")
}

/// `ms` as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn utc_iso(ms: i64) -> String {
    let (y, mo, d, h, mi, s) = parts(ms);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

fn parts(ms: i64) -> (i64, i64, i64, i64, i64, i64) {
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let (y, mo, d) = meetups::civil(days);
    (
        y,
        mo,
        d,
        rem / 3_600_000,
        rem / 60_000 % 60,
        rem / 1000 % 60,
    )
}

/// A TEXT value: backslash, semicolon, comma and line breaks escaped.
pub fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// One content line, folded at 75 octets (never inside a character) and ended with CRLF.
fn line(out: &mut String, content: &str) {
    let mut width = 0;
    for ch in content.chars() {
        let n = ch.len_utf8();
        if width + n > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(ch);
        width += n;
    }
    out.push_str("\r\n");
}

/// One event as a calendar shows it.
pub struct Entry {
    pub uid: String,
    pub title: String,
    pub description: String,
    pub location: String,
    pub url: Option<String>,
    pub starts_ms: i64,
    pub ends_ms: i64,
    pub updated_ms: i64,
    pub cancelled: bool,
}

/// An event as `viewer` may see it: no location when it is locked to them,
/// the join link only when they are booked, and a waiting-list place said so.
pub fn entry(tenant: &str, m: &Meetup, booking: Option<Booking>, member: bool) -> Entry {
    let locked = m.members_only() && !member;
    let booked = booking == Some(Booking::Booked);
    let place = match &m.venue {
        Some(v) if !locked => [v.name.as_str(), v.address.as_str(), v.city.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    };
    let location = match (locked, m.location.is_empty(), place.is_empty()) {
        (true, _, _) => String::new(),
        (false, false, true) => m.location.clone(),
        (false, false, false) => format!("{}, {place}", m.location),
        (false, true, _) => place,
    };
    let url = (booked && !locked && !m.join_url.is_empty()).then(|| m.join_url.clone());
    let location = if location.is_empty() && m.kind == "online" {
        url.clone().unwrap_or_else(|| "Online".into())
    } else {
        location
    };
    let title = match booking {
        Some(Booking::Waiting(n)) => format!("{} (waiting list, number {n})", m.title),
        _ => m.title.clone(),
    };
    let mut description = m.description.clone();
    if let Some(u) = &url {
        description = if description.is_empty() {
            format!("Join online: {u}")
        } else {
            format!("{description}\n\nJoin online: {u}")
        };
    }
    Entry {
        uid: format!("event-{}@{tenant}.talyon-hub", m.id),
        title,
        description,
        location,
        url,
        starts_ms: m.starts_ms,
        ends_ms: m.ends_ms,
        updated_ms: m.updated_ms,
        cancelled: m.status == "cancelled",
    }
}

/// A VCALENDAR of `entries`, named `name`.
pub fn calendar(name: &str, entries: &[Entry], now: i64) -> String {
    let mut out = String::new();
    for l in [
        "BEGIN:VCALENDAR",
        "VERSION:2.0",
        "PRODID:-//talyon-hub//events//EN",
        "CALSCALE:GREGORIAN",
        "METHOD:PUBLISH",
    ] {
        line(&mut out, l);
    }
    line(&mut out, &format!("X-WR-CALNAME:{}", text(name)));
    line(&mut out, "REFRESH-INTERVAL;VALUE=DURATION:PT1H");
    line(&mut out, "X-PUBLISHED-TTL:PT1H");
    for e in entries {
        line(&mut out, "BEGIN:VEVENT");
        line(&mut out, &format!("UID:{}", e.uid));
        line(&mut out, &format!("DTSTAMP:{}", utc_stamp(now)));
        line(
            &mut out,
            &format!("LAST-MODIFIED:{}", utc_stamp(e.updated_ms)),
        );
        line(&mut out, &format!("DTSTART:{}", utc_stamp(e.starts_ms)));
        line(&mut out, &format!("DTEND:{}", utc_stamp(e.ends_ms)));
        line(&mut out, &format!("SUMMARY:{}", text(&e.title)));
        if !e.description.is_empty() {
            line(&mut out, &format!("DESCRIPTION:{}", text(&e.description)));
        }
        if !e.location.is_empty() {
            line(&mut out, &format!("LOCATION:{}", text(&e.location)));
        }
        if let Some(u) = &e.url {
            line(&mut out, &format!("URL:{u}"));
        }
        line(
            &mut out,
            if e.cancelled {
                "STATUS:CANCELLED"
            } else {
                "STATUS:CONFIRMED"
            },
        );
        line(&mut out, "END:VEVENT");
    }
    line(&mut out, "END:VCALENDAR");
    out
}

// ---- the member's feed ----------------------------------------------------------------

fn sha(token: &str) -> String {
    crate::auth::sha256(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// When `user`'s feed link was made, if they have one.
pub fn feed(c: &Connection, user: i64) -> crate::storage::Result<Option<i64>> {
    c.query_row(
        q(
            "SELECT created_ms FROM calendar_feeds WHERE user_id = ?1",
            "SELECT VALUE created_ms FROM calendar_feeds WHERE user_id = $p1",
        ),
        [user],
        |r| r.get(0),
    )
    .optional()
}

/// A new feed link for `user`; the old one stops working. Returns its token.
pub fn new_feed(c: &Connection, user: &User, now: i64) -> crate::storage::Result<String> {
    let token = crate::auth::random_token(32);
    c.execute(
        q("INSERT INTO calendar_feeds (user_id, tenant_id, token_sha, created_ms) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(user_id) DO UPDATE SET token_sha = excluded.token_sha, created_ms = excluded.created_ms, used_ms = NULL",
          "LET $r = (SELECT VALUE id FROM calendar_feeds WHERE user_id = $p1)[0];
         IF $r = NONE {
             CREATE calendar_feeds SET user_id = $p1, tenant_id = $p2, token_sha = $p3, created_ms = $p4
         } ELSE {
             UPDATE $r SET token_sha = $p3, created_ms = $p4, used_ms = NONE
         }"),
        params![user.id, user.tenant_id, sha(&token), now],
    )?;
    Ok(token)
}

pub fn end_feed(c: &Connection, user: i64) -> crate::storage::Result<()> {
    c.execute(
        q(
            "DELETE FROM calendar_feeds WHERE user_id = ?1",
            "DELETE calendar_feeds WHERE user_id = $p1",
        ),
        [user],
    )
    .map(|_| ())
}

/// The feed behind `token`, as of `now`: None when there is no such link,
/// its member is not in good standing, or their brand has events off.
/// Holds their bookings and waiting-list places from 30 days ago on.
pub fn feed_for(c: &Connection, token: &str, now: i64) -> crate::storage::Result<Option<String>> {
    let row = c
        .query_row(
            q(
                "SELECT user_id, tenant_id FROM calendar_feeds WHERE token_sha = ?1",
                "SELECT VALUE [user_id, tenant_id] FROM calendar_feeds WHERE token_sha = $p1",
            ),
            [sha(token)],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    let Some((user_id, tenant)) = row else {
        return Ok(None);
    };
    let Some(user) = store::user_in(c, &tenant, user_id)? else {
        return Ok(None);
    };
    if !crate::charts::in_good_standing(&user)
        || !crate::community::enabled(c, &tenant, crate::community::Feature::HubsAndEvents)?
    {
        return Ok(None);
    }
    let Some(brand) = store::tenant(c, &tenant)? else {
        return Ok(None);
    };
    if brand.status != "active" {
        return Ok(None);
    }
    c.execute(
        q(
            "UPDATE calendar_feeds SET used_ms = ?2 WHERE user_id = ?1",
            "UPDATE calendar_feeds SET used_ms = $p2 WHERE user_id = $p1",
        ),
        params![user_id, now],
    )?;
    let member = meetups::member(c, &user)?;
    let range = meetups::Range {
        from: now - 30 * 86_400_000,
        to: now + 400 * 86_400_000,
        venue: None,
        viewer: Some(user.id),
        mine: true,
        all: false,
        limit: meetups::MAX_LIST,
    };
    let mut entries = Vec::new();
    for m in meetups::meetups_between(c, &tenant, &range)? {
        let booking = meetups::booking(c, m.id, user.id)?.map(|(b, _)| b);
        entries.push(entry(&tenant, &m, booking, member));
    }
    Ok(Some(calendar(
        &format!("{} events", brand.name),
        &entries,
        now,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_utc() {
        // 2026-10-03 18:30:05 UTC.
        assert_eq!(utc_stamp(1_791_052_205_000), "20261003T183005Z");
        assert_eq!(utc_iso(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn text_is_escaped_and_lines_fold_at_75_octets_on_character_boundaries() {
        assert_eq!(text("a,b;c\\d\r\ne"), "a\\,b\\;c\\\\d\\ne");
        let mut out = String::new();
        line(&mut out, &format!("SUMMARY:{}", "é".repeat(60)));
        for l in out.split("\r\n").filter(|l| !l.is_empty()) {
            assert!(l.len() <= 75, "{} octets", l.len());
        }
        assert!(out.contains("\r\n "), "folded");
        let unfolded = out.replace("\r\n ", "");
        assert_eq!(unfolded, format!("SUMMARY:{}\r\n", "é".repeat(60)));
    }

    #[test]
    fn a_calendar_has_one_vevent_per_entry_and_marks_cancellations() {
        let e = |cancelled| Entry {
            uid: "event-1@tmt.talyon-hub".into(),
            title: "Meet-up, London".into(),
            description: String::new(),
            location: "1 Gold St".into(),
            url: None,
            starts_ms: 0,
            ends_ms: 3_600_000,
            updated_ms: 0,
            cancelled,
        };
        let cal = calendar("TMT events", &[e(false), e(true)], 0);
        assert!(cal.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"));
        assert!(cal.ends_with("END:VCALENDAR\r\n"));
        assert_eq!(cal.matches("BEGIN:VEVENT").count(), 2);
        assert!(cal.contains("SUMMARY:Meet-up\\, London\r\n"));
        assert!(cal.contains("DTEND:19700101T010000Z\r\n"));
        assert!(cal.contains("STATUS:CANCELLED\r\n"));
        assert!(!cal.contains("\n\n"));
    }
}
