//! What the journal, live calls, hubs and events, and trader profiles share:
//! the brand switch each sits behind, who counts as a member, and the checks
//! on the text, links and images people send.
//!
//! **Switches.** Each feature is off until the brand's owner turns it on
//! (`PATCH /v1/admin/branding {switches}`). While it is off every member
//! route of that feature answers 404, as if it did not exist, and no reminder
//! goes out. Staff routes keep working, so a brand can prepare its calls,
//! events and profiles before it launches them.
//!
//! **Members.** Some calls, hubs and events are for members only. A member is
//! someone in good standing (active, not removed by staff) who gets at least
//! one of their brand's channels (a grant from staff, see entitle.rs), holds
//! `signals.view_all`, or holds the capability that manages that feature. The rule is [`is_member`], and
//! nothing else decides it.

use crate::storage::Connection;

use crate::caps::Cap;
use crate::charts::{self, Refused};
use crate::store::{self, User};

/// A feature behind a brand switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    Journal,
    LiveCalls,
    HubsAndEvents,
    TraderProfiles,
    /// BTC order flow from public exchange feeds (orderflow.rs).
    Orderflow,
    /// Gold order flow from the brand's own licensed feed.
    OrderflowGoldHub,
}

/// Whether `tenant` has `feature` switched on now.
pub fn enabled(c: &Connection, tenant: &str, feature: Feature) -> crate::storage::Result<bool> {
    let Some(t) = store::tenant(c, tenant)? else {
        return Ok(false);
    };
    let s = t.switches;
    Ok(match feature {
        Feature::Journal => s.journal,
        Feature::LiveCalls => s.live_calls,
        Feature::HubsAndEvents => s.hubs_and_events,
        Feature::TraderProfiles => s.trader_profiles,
        Feature::Orderflow => s.orderflow,
        Feature::OrderflowGoldHub => s.orderflow_gold_hub,
    })
}

/// The feature is on for the caller's brand, or the route is not there.
pub fn require(c: &Connection, user: &User, feature: Feature) -> Result<(), Refused> {
    if enabled(c, &user.tenant_id, feature)? {
        Ok(())
    } else {
        Err(Refused::NotFound)
    }
}

/// Whether `user` may see what is for members only (see the module docs).
/// `manage` is the capability that runs the feature in question.
pub fn is_member(c: &Connection, user: &User, manage: Cap) -> crate::storage::Result<bool> {
    if !charts::in_good_standing(user) {
        return Ok(false);
    }
    let caps = store::caps_of_user(c, user)?;
    if caps.contains(&manage) || caps.contains(&Cap::SignalsViewAll) {
        return Ok(true);
    }
    Ok(!crate::entitle::channels_for(c, user.id)?.is_empty())
}

// ---- checks on what comes in ---------------------------------------------------

/// One line of plain text, trimmed; `min` 1 makes it required.
pub fn line(text: &str, min: usize, max: usize, what: &str) -> Result<String, String> {
    let t = text.trim();
    if t.chars().count() < min {
        return Err(format!("{what} is required"));
    }
    charts::check_text(t, max).map_err(|e| format!("{what}: {e}"))?;
    Ok(t.to_string())
}

/// Plain text over several lines: line breaks allowed, other control and
/// text-reordering characters not.
pub fn lines(text: &str, max: usize, what: &str) -> Result<String, String> {
    let t = text.trim();
    if t.chars().count() > max {
        return Err(format!("{what} is at most {max} characters"));
    }
    for l in t.split('\n') {
        charts::check_text(l.trim_end_matches('\r'), max).map_err(|e| format!("{what}: {e}"))?;
    }
    Ok(t.to_string())
}

/// Short labels (tags, emotions, specialities): trimmed, de-duplicated
/// ignoring case, each 1 to `len` characters, at most `count` of them.
pub fn labels(
    items: &[String],
    count: usize,
    len: usize,
    what: &str,
) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for i in items {
        let l = line(i, 1, len, what)?;
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&l)) {
            out.push(l);
        }
    }
    if out.len() > count {
        return Err(format!("at most {count} {what}"));
    }
    Ok(out)
}

/// A link people open: https, no spaces, at most 500 characters. Blank clears it.
pub fn url(u: &str, what: &str) -> Result<String, String> {
    let u = u.trim();
    if u.is_empty() {
        return Ok(String::new());
    }
    let ok = u.len() <= 500
        && u.starts_with("https://")
        && u.len() > "https://".len()
        && !u
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '<' || c == '>');
    if ok {
        Ok(u.to_string())
    } else {
        Err(format!(
            "{what} must be an https:// link of at most 500 characters"
        ))
    }
}

/// A PNG, JPEG or WebP image of at most `max` bytes whose declared type (if
/// any) matches what it is. Returns its type.
pub fn image(bytes: &[u8], declared: &str, max: usize) -> Result<&'static str, String> {
    let sniffed =
        crate::snapshot::sniff_image(bytes).ok_or("the image must be a PNG, JPEG or WebP")?;
    let declared = declared
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let declared = if declared == "image/jpg" {
        "image/jpeg".to_string()
    } else {
        declared
    };
    if !declared.is_empty() && declared != sniffed {
        return Err("the content-type does not match the image".into());
    }
    if bytes.len() > max {
        return Err(format!("the image must be at most {} KB", max / 1024));
    }
    Ok(sniffed)
}

/// For a PATCH field that may be set to null: absent is `None`, `null` is
/// `Some(None)`. Use with `#[serde(default, deserialize_with = "nullable")]`.
pub fn nullable<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    use serde::Deserialize;
    Ok(Some(Option::<T>::deserialize(d)?))
}

/// A time in unix milliseconds between 2000 and 2100.
pub fn time_ms(ms: i64, what: &str) -> Result<i64, String> {
    if (946_684_800_000..=4_102_444_800_000).contains(&ms) {
        Ok(ms)
    } else {
        Err(format!(
            "{what} must be unix milliseconds between 2000 and 2100"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{params, q};

    #[test]
    fn labels_are_trimmed_deduplicated_and_bounded() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            labels(&v(&[" Breakout ", "breakout", "FOMO"]), 5, 20, "tags").unwrap(),
            vec!["Breakout", "FOMO"]
        );
        assert!(labels(&v(&["a", "b", "c"]), 2, 20, "tags").is_err());
        assert!(labels(&v(&[""]), 2, 20, "tags").is_err());
        assert!(labels(&v(&["x\u{202E}y"]), 2, 20, "tags").is_err());
    }

    #[test]
    fn links_are_https_only() {
        assert_eq!(url("", "a link").unwrap(), "");
        assert!(url("https://zoom.us/j/1?pwd=x", "a link").is_ok());
        assert!(url("http://zoom.us/j/1", "a link").is_err());
        assert!(url("javascript:alert(1)", "a link").is_err());
        assert!(url("https://a b", "a link").is_err());
        assert!(url("https://", "a link").is_err());
    }

    #[test]
    fn several_lines_but_no_control_characters() {
        assert_eq!(
            lines(" one\ntwo\r\nthree ", 100, "notes").unwrap(),
            "one\ntwo\r\nthree"
        );
        assert!(lines("bell\u{7}", 100, "notes").is_err());
        assert!(lines(&"x".repeat(101), 100, "notes").is_err());
    }
}

/// The database's own rules for community, charts, scripts, the journal and
/// price alerts: each refuses on every backend (SQLite triggers, indexes and
/// CHECKs; SurrealDB events in surreal/012 and 013), whatever writes the row.
#[cfg(test)]
mod rules {
    use crate::storage::{Connection, Q, ToSql, params, q};

    fn db() -> (Connection, i64, i64, i64) {
        let c = crate::db::open_in_memory().unwrap();
        crate::store::create_tenant(&c, "tmt", "TMT", "#112233").unwrap();
        let user =
            |t: &str, e: &str| crate::store::create_user(&c, t, e, "M", "x", "customer").unwrap();
        let (a, a2, b) = (
            user("talyon", "a@x.test"),
            user("talyon", "a2@x.test"),
            user("tmt", "b@x.test"),
        );
        (c, a, a2, b)
    }

    fn ok(c: &Connection, s: Q<'_>, p: &[&dyn ToSql]) -> i64 {
        c.execute(s, p).unwrap();
        c.last_insert_rowid()
    }

    fn refused(c: &Connection, s: Q<'_>, p: &[&dyn ToSql], why: &str) {
        match c.execute(s, p) {
            Err(e) => assert!(
                e.is_constraint() && e.to_string().contains(why),
                "{why}: {e}"
            ),
            Ok(n) => panic!("{why}: written ({n})"),
        }
    }

    fn chart<'a>() -> Q<'a> {
        q("INSERT INTO charts (tenant_id, owner_id, symbol, created_ms, updated_ms) VALUES (?1, ?2, 'XAUUSD', 0, 0)",
          "CREATE type::record('charts', $id) SET tenant_id = $p1, owner_id = $p2, symbol = 'XAUUSD', created_ms = 0, updated_ms = 0")
        .new_id("charts")
    }

    fn script<'a>() -> Q<'a> {
        q("INSERT INTO scripts (tenant_id, owner_id, name, forked_from, created_ms, updated_ms) VALUES (?1, ?2, ?3, ?4, 0, 0)",
          "CREATE type::record('scripts', $id) SET tenant_id = $p1, owner_id = $p2, name = $p3, forked_from = $p4, created_ms = 0, updated_ms = 0")
        .new_id("scripts")
    }

    fn journal<'a>() -> Q<'a> {
        q("INSERT INTO journal_entries (tenant_id, user_id, source, account, ticket, symbol, side, opened_ms, created_ms, updated_ms)
           VALUES (?1, ?2, ?3, ?4, ?5, 'XAUUSD', 'buy', 0, 0, 0)",
          "CREATE type::record('journal_entries', $id) SET tenant_id = $p1, user_id = $p2, source = $p3, account = $p4, ticket = $p5,
           symbol = 'XAUUSD', side = 'buy', opened_ms = 0, created_ms = 0, updated_ms = 0")
        .new_id("journal_entries")
    }

    fn meetup<'a>() -> Q<'a> {
        q("INSERT INTO meetups (tenant_id, venue_id, title, starts_ms, ends_ms, capacity, created_ms, updated_ms) VALUES (?1, ?2, 'Meet', 1, 2, ?3, 0, 0)",
          "CREATE type::record('meetups', $id) SET tenant_id = $p1, venue_id = $p2, title = 'Meet', starts_ms = 1, ends_ms = 2, capacity = $p3,
           created_ms = 0, updated_ms = 0")
        .new_id("meetups")
    }

    fn rsvp<'a>() -> Q<'a> {
        q(
            "INSERT INTO meetup_rsvps (meetup_id, user_id, created_ms, state) VALUES (?1, ?2, 0, ?3)",
            "CREATE meetup_rsvps SET meetup_id = $p1, user_id = $p2, created_ms = 0, state = $p3",
        )
    }

    #[test]
    fn nothing_crosses_brands() {
        let (c, a, _, b) = db();
        let none: Option<i64> = None;
        refused(
            &c,
            q(
                "INSERT INTO follows (follower_id, provider_id, created_ms) VALUES (?1, ?2, 0)",
                "CREATE follows SET follower_id = $p1, provider_id = $p2, created_ms = 0",
            ),
            params![a, b],
            "a follow never crosses brands",
        );
        refused(
            &c,
            chart(),
            params!["tmt", a],
            "a chart belongs to its owner's brand",
        );
        ok(&c, chart(), params!["talyon", a]);

        refused(
            &c,
            script(),
            params!["tmt", a, "s0", none],
            "a script belongs to its owner's brand",
        );
        let sa = ok(&c, script(), params!["talyon", a, "s1", none]);
        ok(&c, script(), params!["tmt", b, "s2", none]);
        refused(
            &c,
            script(),
            params!["tmt", b, "s3", Some(sa)],
            "a copy never crosses brands",
        );
        let install = || {
            q(
                "INSERT INTO script_installs (user_id, script_id, created_ms, updated_ms) VALUES (?1, ?2, 0, 0)",
                "CREATE script_installs SET user_id = $p1, script_id = $p2, created_ms = 0, updated_ms = 0",
            )
        };
        refused(
            &c,
            install(),
            params![b, sa],
            "an install never crosses brands",
        );
        ok(&c, install(), params![a, sa]);

        refused(
            &c,
            journal(),
            params!["tmt", a, "manual", none, none],
            "a journal belongs to its member's brand",
        );
        refused(
            &c,
            q(
                "INSERT INTO journal_shares (owner_id, viewer_id, created_ms) VALUES (?1, ?2, 0)",
                "CREATE journal_shares SET owner_id = $p1, viewer_id = $p2, created_ms = 0",
            ),
            params![a, b],
            "a share never crosses brands",
        );

        let call = q("INSERT INTO live_sessions (tenant_id, educator_id, title, starts_ms, duration_min, created_ms, updated_ms) VALUES (?1, ?2, 'Call', 0, 60, 0, 0)",
                     "CREATE type::record('live_sessions', $id) SET tenant_id = $p1, educator_id = $p2, title = 'Call', starts_ms = 0, duration_min = 60,
                      created_ms = 0, updated_ms = 0")
            .new_id("live_sessions");
        refused(
            &c,
            call.clone(),
            params!["talyon", b],
            "an educator belongs to the call's brand",
        );
        let ls = ok(&c, call, params!["talyon", a]);
        refused(
            &c,
            q(
                "UPDATE live_sessions SET educator_id = ?2 WHERE id = ?1",
                "UPDATE live_sessions SET educator_id = $p2 WHERE id = type::record('live_sessions', $p1)",
            ),
            params![ls, b],
            "an educator belongs to the call's brand",
        );

        let hub = ok(&c, q("INSERT INTO venues (tenant_id, name, created_ms, updated_ms) VALUES (?1, 'Hub', 0, 0)",
                           "CREATE type::record('venues', $id) SET tenant_id = $p1, name = 'Hub', created_ms = 0, updated_ms = 0").new_id("venues"), params!["tmt"]);
        refused(
            &c,
            meetup(),
            params!["talyon", Some(hub), none],
            "a hub belongs to the event's brand",
        );
        let m = ok(&c, meetup(), params!["talyon", none, none]);
        refused(
            &c,
            q(
                "UPDATE meetups SET venue_id = ?2 WHERE id = ?1",
                "UPDATE meetups SET venue_id = $p2 WHERE id = type::record('meetups', $p1)",
            ),
            params![m, hub],
            "a hub belongs to the event's brand",
        );
        refused(
            &c,
            rsvp(),
            params![m, b, "booked"],
            "an RSVP never crosses brands",
        );

        refused(
            &c,
            q(
                "INSERT INTO trader_profiles (user_id, tenant_id, updated_ms) VALUES (?1, ?2, 0)",
                "CREATE trader_profiles SET user_id = $p1, tenant_id = $p2, updated_ms = 0",
            ),
            params![a, "tmt"],
            "a profile belongs to its trader's brand",
        );
        refused(
            &c,
            q(
                "INSERT INTO price_alerts (user_id, id, tenant_id, symbol, market, rule, version, created_ms, updated_ms) VALUES (?1, 'p', ?2, 'X', 'X', '{}', 1, 0, 0)",
                "CREATE price_alerts SET user_id = $p1, ident = 'p', tenant_id = $p2, symbol = 'X', market = 'X', rule = '{}', version = 1, created_ms = 0, updated_ms = 0",
            ),
            params![a, "tmt"],
            "a price alert belongs to its member's brand",
        );
    }

    #[test]
    fn an_event_never_books_beyond_its_capacity() {
        let (c, a, a2, _) = db();
        let none: Option<i64> = None;
        let m = ok(&c, meetup(), params!["talyon", none, Some(1)]);
        ok(&c, rsvp(), params![m, a, "booked"]);
        refused(&c, rsvp(), params![m, a2, "booked"], "this event is full");
        ok(&c, rsvp(), params![m, a2, "waiting"]);
        refused(
            &c,
            q(
                "UPDATE meetup_rsvps SET state = 'booked' WHERE meetup_id = ?1 AND user_id = ?2",
                "UPDATE meetup_rsvps SET state = 'booked' WHERE meetup_id = $p1 AND user_id = $p2",
            ),
            params![m, a2],
            "this event is full",
        );
        let booked: i64 = c
            .query_row(q("SELECT COUNT(*) FROM meetup_rsvps WHERE meetup_id = ?1 AND state = 'booked'",
                         "RETURN count(SELECT VALUE id FROM meetup_rsvps WHERE meetup_id = $p1 AND state = 'booked')"), [m], |r| r.get(0))
            .unwrap();
        assert_eq!(booked, 1);
    }

    /// Capacity binds a booking as it is made: staff may lower it below the
    /// places held, and a copy to SurrealDB brings those bookings across.
    #[test]
    fn a_copy_keeps_bookings_above_a_lowered_capacity() {
        let c = crate::db::open_sqlite_in_memory().unwrap();
        let user =
            |e: &str| crate::store::create_user(&c, "talyon", e, "M", "x", "customer").unwrap();
        let (a, a2) = (user("a@x.test"), user("a2@x.test"));
        let none: Option<i64> = None;
        let m = ok(&c, meetup(), params!["talyon", none, Some(2)]);
        ok(&c, rsvp(), params![m, a, "booked"]);
        ok(&c, rsvp(), params![m, a2, "booked"]);
        c.execute(
            q(
                "UPDATE meetups SET capacity = 1 WHERE id = ?1",
                "UPDATE meetups SET capacity = 1 WHERE id = type::record('meetups', $p1)",
            ),
            [m],
        )
        .unwrap();
        let dst =
            crate::storage::surreal::SurrealConn::open(&crate::storage::surreal::Target::memory())
                .unwrap();
        crate::storage::migrate::copy(c.sqlite().unwrap(), &dst).unwrap();
        let booked = dst
            .raw(
                "RETURN count(SELECT VALUE id FROM meetup_rsvps WHERE state = 'booked');",
                Default::default(),
            )
            .unwrap();
        let booked = crate::storage::surreal::from_surreal(booked.last().unwrap().clone()).unwrap();
        assert_eq!(booked, crate::storage::Value::Integer(2));
    }

    #[test]
    fn a_synced_trade_is_stored_once_and_manual_entries_are_free() {
        let (c, a, a2, _) = db();
        let none: Option<i64> = None;
        ok(
            &c,
            journal(),
            params!["talyon", a, "trade", Some(7), Some(42)],
        );
        refused(
            &c,
            journal(),
            params!["talyon", a, "trade", Some(7), Some(42)],
            "UNIQUE constraint failed",
        );
        // Another account, another member: other trades.
        ok(
            &c,
            journal(),
            params!["talyon", a, "trade", Some(8), Some(42)],
        );
        ok(
            &c,
            journal(),
            params!["talyon", a2, "trade", Some(7), Some(42)],
        );
        // Entries without a ticket are not bound by it.
        ok(&c, journal(), params!["talyon", a, "manual", Some(7), none]);
        ok(&c, journal(), params!["talyon", a, "manual", Some(7), none]);
        // Nor may an update move a trade onto another's ticket.
        let other = ok(
            &c,
            journal(),
            params!["talyon", a, "trade", Some(7), Some(43)],
        );
        refused(
            &c,
            q(
                "UPDATE journal_entries SET ticket = 42 WHERE id = ?1",
                "UPDATE journal_entries SET ticket = 42 WHERE id = type::record('journal_entries', $p1)",
            ),
            params![other],
            "UNIQUE constraint failed",
        );
    }

    #[test]
    fn one_firing_is_claimed_once() {
        let (c, a, _, _) = db();
        let claim = || {
            q("INSERT INTO price_alert_triggers (user_id, trigger_id, alert_id, version, at_ms, claimed_ms, source, notified)
                          VALUES (?1, ?2, 'p', 1, 0, 0, 'device', 1)",
                         "CREATE price_alert_triggers SET user_id = $p1, trigger_id = $p2, alert_id = 'p', version = 1, at_ms = 0, claimed_ms = 0,
                          source = 'device', notified = 1")
        };
        ok(&c, claim(), params![a, "a:1:1000"]);
        refused(&c, claim(), params![a, "a:1:1000"], "price_alert_triggers");
        ok(&c, claim(), params![a, "a:1:2000"]);
    }
}
