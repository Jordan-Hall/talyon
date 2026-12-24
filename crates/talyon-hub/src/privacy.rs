//! UK GDPR: a member's copy of their data, erasure, and the retention timer.
//! The policy these implement is docs/DATA_RETENTION.md; a change here is a
//! change there.
//!
//! - [`export`]: everything the hub holds about one user, as JSON. Secrets
//!   (password hash, second-factor secret, code and token hashes, push keys,
//!   calendar link hashes) are left out: they are ours to check, not data
//!   about the person, and handing them out would weaken the account.
//! - [`erase`]: deletes the user's own data in every table and anonymises the
//!   `users` row in place. The row is kept (no email, no name, no password,
//!   `erased_ms` set) because immutable Academy authoring receipts, reviews
//!   and approvals reference staff by id, and because a reused id would point
//!   another person at the erased one's history. Kept, without identity:
//!   IB rebates (financial records) and the brand's broker IB list rows
//!   (their email and name are blanked); order-flow licence usage months.
//!   Every IB feature is gone (Nov 2026) and nothing writes those tables or
//!   the MT5 accounts' old ib_* columns any more, but rows from before may
//!   exist, so export, erasure and retention still cover them.
//!   The SurrealDB mirror deletes the user and everything hanging off them
//!   (see `surreal::erased_user_sql`), and repeats it on every reconcile.
//! - [`run_retention`]: removes what has outlived its purpose; spawned
//!   hourly by [`Hub::spawn_retention`].

use crate::storage::{Connection, OptionalExtension, Value as Cell, params, q};
use base64::Engine as _;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::hub::Hub;
use crate::store;

const DAY: i64 = 86_400_000;

/// How long each kind of record is kept once it has served its purpose.
pub mod keep {
    use super::DAY;
    /// Refresh tokens after they expire (reuse detection needs a short tail).
    pub const EXPIRED_SESSIONS: i64 = 7 * DAY;
    /// Revoked sessions, from when they were made.
    pub const REVOKED_SESSIONS: i64 = 30 * DAY;
    /// One-time sign-in codes and second-factor challenges after expiry.
    pub const CODES: i64 = DAY;
    /// Who the alert backstop told of each price-alert firing.
    pub const ALERT_FIRINGS: i64 = 90 * DAY;
    /// Live-call and event reminder records, after the start they were for.
    pub const REMINDERS: i64 = 30 * DAY;
    /// Telegram group memberships after the bot took the member out.
    pub const TELEGRAM_REMOVED: i64 = 30 * DAY;
    /// Raw IB portal captures (the newest two per brand are always kept:
    /// they are what the next capture is compared with).
    pub const IB_CAPTURES: i64 = 90 * DAY;
    /// IB rebate reports: financial records, six years (HMRC).
    pub const IB_REBATES: i64 = 6 * 366 * DAY;
    /// Order-flow licence usage, by month, for the exchange's reports.
    pub const ORDERFLOW_USAGE_MONTHS: i64 = 24;
    /// The audit log.
    pub const AUDIT: i64 = 2 * 366 * DAY;
}

/// One part of an export: rows of one table chosen by user id (`?1`) and
/// tenant (`?2`), with the columns that are never handed out.
struct Part {
    name: &'static str,
    /// The table it reads; the coverage test checks every user table has one.
    table: &'static str,
    sql: &'static str,
    /// The SurrealQL twin (`$p1` user, `$p2` tenant). It returns objects; a
    /// `SELECT *` twin gets the table's every column back (see `surreal_row`).
    surreal: &'static str,
    /// The columns of a twin that names them (empty: every column of `table`).
    cols: &'static [&'static str],
    omit: &'static [&'static str],
}

const fn part(
    name: &'static str,
    table: &'static str,
    sql: &'static str,
    surreal: &'static str,
    omit: &'static [&'static str],
) -> Part {
    Part {
        name,
        table,
        sql,
        surreal,
        cols: &[],
        omit,
    }
}

impl Part {
    const fn named(mut self, cols: &'static [&'static str]) -> Part {
        self.cols = cols;
        self
    }
}

const PARTS: &[Part] = &[
    part("account", "users", "SELECT * FROM users WHERE id = ?1 AND tenant_id = ?2",
        "SELECT * FROM users WHERE id = type::record('users', $p1) AND tenant_id = $p2",
        &["password_hash", "totp_nonce", "totp_secret", "totp_last_step"]),
    part("mt5_accounts", "mt5_accounts", "SELECT * FROM mt5_accounts WHERE user_id = ?1",
        "SELECT * FROM mt5_accounts WHERE user_id = $p1",
        &[]),
    part("sessions", "refresh_tokens", "SELECT * FROM refresh_tokens WHERE user_id = ?1",
        "SELECT * FROM refresh_tokens WHERE user_id = $p1",
        &["token_hash", "family"]),
    part("push_devices", "devices", "SELECT * FROM devices WHERE user_id = ?1",
        "SELECT * FROM devices WHERE user_id = $p1",
        &["address", "p256dh", "auth", "family"]),
    part("channel_grants", "grants", "SELECT * FROM grants WHERE user_id = ?1",
        "SELECT * FROM grants WHERE user_id = $p1",
        &[]),
    part("sign_in_codes", "auth_codes", "SELECT * FROM auth_codes WHERE user_id = ?1",
        "SELECT * FROM auth_codes WHERE user_id = $p1",
        &["code_hash"]),
    part("recovery_codes", "recovery_codes", "SELECT * FROM recovery_codes WHERE user_id = ?1",
        "SELECT * FROM recovery_codes WHERE user_id = $p1",
        &["code_hash"]),
    part("second_factor_challenges", "mfa_challenges", "SELECT * FROM mfa_challenges WHERE user_id = ?1",
        "SELECT * FROM mfa_challenges WHERE user_id = $p1",
        &["token_hash"]),
    part("partner_applications", "partner_applications", "SELECT * FROM partner_applications WHERE owner_user = ?1",
        "SELECT * FROM partner_applications WHERE owner_user = $p1",
        &["token_hash", "code_hash"]),
    part("access_tokens", "access_tokens", "SELECT * FROM access_tokens WHERE user_id = ?1",
        "SELECT * FROM access_tokens WHERE user_id = $p1",
        &["token_hash"]),
    part("social_identities", "social_identities", "SELECT * FROM social_identities WHERE user_id = ?1",
        "SELECT * FROM social_identities WHERE user_id = $p1",
        &[]),
    part("account_leases", "account_leases", "SELECT * FROM account_leases WHERE user_id = ?1",
        "SELECT * FROM account_leases WHERE user_id = $p1",
        &[]),
    part("account_configs", "account_configs", "SELECT * FROM account_configs WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM account_configs WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("chart_workspaces", "chart_workspaces", "SELECT * FROM chart_workspaces WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM chart_workspaces WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("shared_chart_views", "shared_chart_views", "SELECT * FROM shared_chart_views WHERE owner_user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM shared_chart_views WHERE owner_user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("training_states", "training_states", "SELECT * FROM training_states WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM training_states WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("device_logs", "device_logs", "SELECT * FROM device_logs WHERE user_id = ?1",
        "SELECT * FROM device_logs WHERE user_id = $p1",
        &[]),
    part("speed_samples", "speed_samples", "SELECT * FROM speed_samples WHERE user_id = ?1",
        "SELECT * FROM speed_samples WHERE user_id = $p1",
        &[]),
    part("telegram_link_codes", "telegram_links", "SELECT * FROM telegram_links WHERE user_id = ?1",
        "SELECT * FROM telegram_links WHERE user_id = $p1",
        &["code_hash"]),
    part("telegram_groups", "telegram_members", "SELECT * FROM telegram_members WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM telegram_members WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("follows", "follows", "SELECT * FROM follows WHERE follower_id = ?1",
        "SELECT * FROM follows WHERE follower_id = $p1",
        &[]),
    part("charts", "charts", "SELECT * FROM charts WHERE owner_id = ?1",
        "SELECT * FROM charts WHERE owner_id = $p1",
        &[]),
    part("chart_markup", "markup", "SELECT m.* FROM markup m JOIN charts ch ON ch.id = m.chart_id WHERE ch.owner_id = ?1",
        "SELECT * FROM markup WHERE chart_id IN (SELECT VALUE record::id(id) FROM charts WHERE owner_id = $p1)",
        &[]),
    part("chart_copies", "chart_copies", "SELECT * FROM chart_copies WHERE user_id = ?1",
        "SELECT * FROM chart_copies WHERE user_id = $p1",
        &[]),
    part("scripts", "scripts", "SELECT * FROM scripts WHERE owner_id = ?1",
        "SELECT * FROM scripts WHERE owner_id = $p1",
        &[]),
    part("script_versions", "script_versions", "SELECT v.* FROM script_versions v JOIN scripts s ON s.id = v.script_id WHERE s.owner_id = ?1",
        "SELECT * FROM script_versions WHERE script_id IN (SELECT VALUE record::id(id) FROM scripts WHERE owner_id = $p1)",
        &[]),
    part("script_installs", "script_installs", "SELECT * FROM script_installs WHERE user_id = ?1",
        "SELECT * FROM script_installs WHERE user_id = $p1",
        &[]),
    part("script_boosts", "script_boosts", "SELECT * FROM script_boosts WHERE user_id = ?1",
        "SELECT * FROM script_boosts WHERE user_id = $p1",
        &[]),
    part("script_entitlements", "script_entitlements", "SELECT * FROM script_entitlements WHERE user_id = ?1",
        "SELECT * FROM script_entitlements WHERE user_id = $p1",
        &[]),
    part("journal_entries", "journal_entries", "SELECT * FROM journal_entries WHERE user_id = ?1",
        "SELECT * FROM journal_entries WHERE user_id = $p1",
        &[]),
    part("journal_images", "journal_images", "SELECT * FROM journal_images WHERE user_id = ?1",
        "SELECT * FROM journal_images WHERE user_id = $p1",
        &[]),
    part("journal_accounts", "journal_accounts", "SELECT * FROM journal_accounts WHERE user_id = ?1",
        "SELECT * FROM journal_accounts WHERE user_id = $p1",
        &[]),
    part("journal_shares", "journal_shares", "SELECT * FROM journal_shares WHERE owner_id = ?1 OR viewer_id = ?1",
        "SELECT * FROM journal_shares WHERE owner_id = $p1 OR viewer_id = $p1",
        &[]),
    part("live_call_alerts", "live_alerts", "SELECT * FROM live_alerts WHERE user_id = ?1",
        "SELECT * FROM live_alerts WHERE user_id = $p1",
        &[]),
    part("live_calls_hosted", "live_sessions", "SELECT * FROM live_sessions WHERE educator_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM live_sessions WHERE educator_id = $p1 AND tenant_id = $p2",
        &[]),
    part("event_bookings", "meetup_rsvps", "SELECT * FROM meetup_rsvps WHERE user_id = ?1",
        "SELECT * FROM meetup_rsvps WHERE user_id = $p1",
        &[]),
    part("calendar_feed", "calendar_feeds", "SELECT * FROM calendar_feeds WHERE user_id = ?1",
        "SELECT * FROM calendar_feeds WHERE user_id = $p1",
        &["token_sha"]),
    part("trader_profile", "trader_profiles", "SELECT * FROM trader_profiles WHERE user_id = ?1",
        "SELECT * FROM trader_profiles WHERE user_id = $p1",
        &[]),
    part("trader_path", "trader_path", "SELECT * FROM trader_path WHERE user_id = ?1",
        "SELECT * FROM trader_path WHERE user_id = $p1",
        &[]),
    part("paper_accounts", "paper_accounts", "SELECT * FROM paper_accounts WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM paper_accounts WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("paper_positions", "paper_positions", "SELECT * FROM paper_positions WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM paper_positions WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("paper_orders", "paper_orders", "SELECT * FROM paper_orders WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM paper_orders WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("paper_trades", "paper_trades", "SELECT * FROM paper_trades WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM paper_trades WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    // The Academy was removed on 11 Nov 2026 but its tables, and what people
    // put in them, are still there: export and erase keep covering them.
    part("academy_identity", "academy_identities", "SELECT * FROM academy_identities WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM academy_identities WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("academy_learner", "academy_learners", "SELECT * FROM academy_learners WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM academy_learners WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    // Assessments: what the member was shown as their result, never the
    // question presentation or the answer key recorded with the grade (not
    // data about them, and it would let a risk check be passed by copying).
    part(
        "academy_learner_facts",
        "academy_learner_facts",
        "SELECT tenant_id, user_id, kind, source_id, CASE WHEN kind IN ('progress', 'override') THEN payload END AS payload
         FROM academy_learner_facts WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT tenant_id, user_id, kind, source_id, IF kind IN ['progress', 'override'] { payload } ELSE { NONE } AS payload
         FROM academy_learner_facts WHERE user_id = $p1 AND tenant_id = $p2",
        &[],
    )
    .named(&["tenant_id", "user_id", "kind", "source_id", "payload"]),
    part("academy_progress", "academy_progress", "SELECT * FROM academy_progress WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM academy_progress WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("academy_attempts", "academy_attempts", "SELECT * FROM academy_attempts WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM academy_attempts WHERE user_id = $p1 AND tenant_id = $p2",
        &["snapshot"]),
    part("academy_live_facts", "academy_live_facts", "SELECT * FROM academy_live_facts WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM academy_live_facts WHERE user_id = $p1 AND tenant_id = $p2",
        &["payload"]),
    part("academy_chart_attempts", "academy_chart_attempts", "SELECT * FROM academy_chart_attempts WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM academy_chart_attempts WHERE user_id = $p1 AND tenant_id = $p2",
        &["snapshot", "evidence"]),
    part("academy_risk_reviews", "academy_risk_reviews", "SELECT * FROM academy_risk_reviews WHERE user_id = ?1 AND tenant_id = ?2",
        "SELECT * FROM academy_risk_reviews WHERE user_id = $p1 AND tenant_id = $p2",
        &[]),
    part("academy_saved_lessons", "academy_saved_lessons", "SELECT * FROM academy_saved_lessons WHERE user_id = ?1",
        "SELECT * FROM academy_saved_lessons WHERE user_id = $p1",
        &[]),
    part("orderflow_certification", "orderflow_certifications", "SELECT * FROM orderflow_certifications WHERE user_id = ?1",
        "SELECT * FROM orderflow_certifications WHERE user_id = $p1",
        &[]),
    part("orderflow_usage", "orderflow_usage", "SELECT * FROM orderflow_usage WHERE user_id = ?1",
        "SELECT * FROM orderflow_usage WHERE user_id = $p1",
        &[]),
    part("price_alerts", "price_alerts", "SELECT * FROM price_alerts WHERE user_id = ?1",
        "SELECT * FROM price_alerts WHERE user_id = $p1",
        &[]),
    part("price_alert_firings", "price_alert_triggers", "SELECT * FROM price_alert_triggers WHERE user_id = ?1",
        "SELECT * FROM price_alert_triggers WHERE user_id = $p1",
        &[]),
    part(
        "ib_client_list",
        "ib_clients",
        "SELECT * FROM ib_clients WHERE tenant_id = ?2 AND (login IN (SELECT login FROM mt5_accounts WHERE user_id = ?1)
            OR (email <> '' AND email = (SELECT email FROM users WHERE id = ?1)))",
        "SELECT * FROM ib_clients WHERE tenant_id = $p2 AND (login IN (SELECT VALUE login FROM mt5_accounts WHERE user_id = $p1)
            OR (email != '' AND email = (SELECT VALUE email FROM ONLY type::record('users', $p1))))",
        &[],
    ),
    part("ib_rebates", "ib_rebates", "SELECT * FROM ib_rebates WHERE tenant_id = ?2 AND user_id = ?1",
        "SELECT * FROM ib_rebates WHERE tenant_id = $p2 AND user_id = $p1",
        &[]),
    part("audit_about_you", "audit", "SELECT * FROM audit WHERE tenant_id = ?2 AND target = 'user:' || ?1",
        "SELECT * FROM audit WHERE tenant_id = $p2 AND target = 'user:' + <string> $p1",
        &[]),
    // What they did as staff: when and what, not the details (which can be
    // other people's).
    part("audit_by_you", "audit", "SELECT id, at_ms, action FROM audit WHERE actor = ?1", "SELECT id, at_ms, action FROM audit WHERE actor = $p1", &[])
        .named(&["id", "at_ms", "action"]),
];

/// Tables that name a user but are not exported, and why. A test fails on a
/// user-referencing table that is in neither list.
pub const NOT_EXPORTED: &[(&str, &str)] = &[
    (
        "academy_cms_commands",
        "staff authoring receipts: about content, not the person",
    ),
    (
        "academy_media_uploads",
        "staff authoring uploads: about content",
    ),
    (
        "academy_media_upload_commands",
        "staff authoring receipts: about content",
    ),
    (
        "academy_course_shares",
        "a brand's course sharing, done by staff",
    ),
    (
        "academy_course_offers",
        "a brand's course offers, done by staff",
    ),
    (
        "academy_instruments",
        "approved safeguarding instruments: about content",
    ),
    (
        "native_profiles",
        "a brand's broker profile, encrypted; only who last updated it",
    ),
    (
        "meetups",
        "events staff created: about the event; the creator id is cleared on erasure",
    ),
    (
        "training_cms_courses",
        "staff-authored training courses: about content; the author id is cleared on erasure",
    ),
    (
        "tenant_domains",
        "a brand's custom CNAME domains, configured by platform staff",
    ),
];

/// Everything about `user` in `tenant`, or None when there is no such user.
pub fn export(
    c: &Connection,
    tenant: &str,
    user: i64,
    now_ms: i64,
) -> crate::storage::Result<Option<Value>> {
    if store::user_in(c, tenant, user)?.is_none() {
        return Ok(None);
    }
    let mut out = Map::new();
    for p in PARTS {
        let stmt = q(p.sql, p.surreal);
        let rows = if p.sql.contains("?2") {
            c.rows(stmt, params![user, tenant])?
        } else {
            c.rows(stmt, params![user])?
        };
        let mut list = Vec::new();
        for r in rows {
            let pairs: Vec<(String, Cell)> = if r.is_object() {
                surreal_row(p, &r)
            } else {
                r.names()
                    .iter()
                    .cloned()
                    .zip(r.values().iter().cloned())
                    .collect()
            };
            let mut o = Map::new();
            for (name, v) in pairs {
                if !p.omit.contains(&name.as_str()) {
                    o.insert(name, cell(&v));
                }
            }
            list.push(Value::Object(o));
        }
        out.insert(p.name.into(), Value::Array(list));
    }
    Ok(Some(json!({
        "format": "talyon-hub personal data export v1",
        "generated_ms": now_ms,
        "user_id": user,
        "brand": tenant,
        "note": "Every record the hub holds about you. Passwords, second-factor secrets and token hashes are never included. \
                 Binary columns (images) are base64. Your trading desk and phone keep their own records of your trades.",
        "data": out,
    })))
}

/// A SurrealDB record as the SQLite row would read: the table's columns
/// (an empty field is NULL), the store's `ident` field back under its column
/// name `id`, and no record id where the table has no `id` column.
fn surreal_row(p: &Part, r: &crate::storage::Row) -> Vec<(String, Cell)> {
    let shape = crate::storage::schema::shape(p.table);
    let cols: Vec<String> = if p.cols.is_empty() {
        shape.columns.clone()
    } else {
        p.cols.iter().map(|c| c.to_string()).collect()
    };
    let mut have: std::collections::BTreeMap<String, Cell> = std::collections::BTreeMap::new();
    for (name, v) in r.names().iter().zip(r.values()) {
        let col = if name == crate::storage::schema::ID_FIELD {
            "id".to_string()
        } else {
            name.clone()
        };
        if name == "id" && !shape.record_id && p.cols.is_empty() {
            continue;
        }
        have.insert(col, v.clone());
    }
    cols.into_iter()
        .map(|c| {
            let v = have.remove(&c).unwrap_or(Cell::Null);
            (c, v)
        })
        .collect()
}

fn cell(v: &Cell) -> Value {
    match v {
        Cell::Null => Value::Null,
        Cell::Integer(i) => json!(i),
        Cell::Real(f) => json!(f),
        Cell::Text(t) => Value::String(t.clone()),
        Cell::Blob(b) => json!({"base64": base64::engine::general_purpose::STANDARD.encode(b)}),
    }
}

/// Who asked for an erasure (written to the audit log, never a name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    TheMember,
    Staff,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Erased {
    /// Rows deleted or changed.
    pub rows: usize,
    /// Mirror keys to send again: events they were booked on, calls they hosted.
    #[serde(skip)]
    pub meetups: Vec<i64>,
    #[serde(skip)]
    pub live_sessions: Vec<i64>,
}

#[derive(Debug, PartialEq)]
pub enum EraseError {
    NotFound,
    LastOwner,
    Db(String),
}

impl From<crate::storage::Error> for EraseError {
    fn from(e: crate::storage::Error) -> Self {
        EraseError::Db(e.to_string())
    }
}

/// Erase `user` of `tenant`: one transaction. See the module docs for what
/// is deleted and what is kept.
pub fn erase(
    c: &Connection,
    tenant: &str,
    user: i64,
    by: By,
    actor: Option<i64>,
    now_ms: i64,
) -> Result<Erased, EraseError> {
    let u = store::user_in(c, tenant, user)?.ok_or(EraseError::NotFound)?;
    if u.is_owner() && u.active() && store::count_owners(c, tenant)? <= 1 {
        return Err(EraseError::LastOwner);
    }
    let tx = c.unchecked_transaction()?;
    let mut done = Erased::default();
    let ids = |stmt: crate::storage::Q<'static>| -> crate::storage::Result<Vec<i64>> {
        tx.prepare(stmt)?.query_map([user], |r| r.get(0))?.collect()
    };
    done.meetups = ids(q(
        "SELECT meetup_id FROM meetup_rsvps WHERE user_id = ?1",
        "SELECT VALUE meetup_id FROM meetup_rsvps WHERE user_id = $p1",
    ))?;
    done.live_sessions = ids(q(
        "SELECT id FROM live_sessions WHERE educator_id = ?1",
        "SELECT VALUE id FROM live_sessions WHERE educator_id = $p1",
    ))?;
    // A booked place goes to the next on the waiting list, as a cancellation would.
    for &m in &done.meetups {
        crate::meetups::cancel(&tx, &u, m, now_ms).map_err(|e| EraseError::Db(format!("{e:?}")))?;
        done.rows += 1;
    }
    let mut run = |sql: &str, surreal: &str| -> crate::storage::Result<()> {
        // Each statement binds exactly the parameters it names.
        let stmt = q(sql, surreal);
        done.rows += if sql.contains("?3") {
            tx.execute(stmt, params![user, tenant, now_ms])?
        } else if sql.contains("?2") {
            tx.execute(stmt, params![user, tenant])?
        } else {
            tx.execute(stmt, params![user])?
        };
        Ok(())
    };
    // Kept for the law, without the person: blank the brand's broker list
    // identity first (it is matched by their logins), unlink rebates.
    run(
        "UPDATE ib_clients SET email = '', name = '' WHERE tenant_id = ?2
         AND (login IN (SELECT login FROM mt5_accounts WHERE user_id = ?1)
              OR (email <> '' AND email = (SELECT email FROM users WHERE id = ?1)))",
        "UPDATE ib_clients SET email = '', name = '' WHERE tenant_id = $p2
         AND (login IN (SELECT VALUE login FROM mt5_accounts WHERE user_id = $p1)
              OR (email != '' AND email = (SELECT VALUE email FROM ONLY type::record('users', $p1))))",
    )?;
    run(
        "UPDATE ib_rebates SET user_id = 0 WHERE tenant_id = ?2 AND user_id = ?1",
        "UPDATE ib_rebates SET user_id = 0 WHERE tenant_id = $p2 AND user_id = $p1",
    )?;
    for (sql, surreal) in [
        ("DELETE FROM mt5_accounts WHERE user_id = ?1", "DELETE mt5_accounts WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM refresh_tokens WHERE user_id = ?1", "DELETE refresh_tokens WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM devices WHERE user_id = ?1", "DELETE devices WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM grants WHERE user_id = ?1", "DELETE grants WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM auth_codes WHERE user_id = ?1", "DELETE auth_codes WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM recovery_codes WHERE user_id = ?1", "DELETE recovery_codes WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM mfa_challenges WHERE user_id = ?1", "DELETE mfa_challenges WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM speed_samples WHERE user_id = ?1", "DELETE speed_samples WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM device_logs WHERE user_id = ?1", "DELETE device_logs WHERE user_id = $p1 RETURN BEFORE"),
        ("UPDATE partner_applications SET contact = '', email = '', website = '', message = '', introduced_by = '' WHERE owner_user = ?1",
            "UPDATE partner_applications SET contact = '', email = '', website = '', message = '', introduced_by = '' WHERE owner_user = $p1"),
        ("DELETE FROM access_tokens WHERE user_id = ?1", "DELETE access_tokens WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM social_identities WHERE user_id = ?1", "DELETE social_identities WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM account_leases WHERE user_id = ?1", "DELETE account_leases WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM account_configs WHERE user_id = ?1", "DELETE account_configs WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM chart_workspaces WHERE user_id = ?1", "DELETE chart_workspaces WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM shared_chart_views WHERE owner_user_id = ?1", "DELETE shared_chart_views WHERE owner_user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM telegram_links WHERE user_id = ?1", "DELETE telegram_links WHERE user_id = $p1 RETURN BEFORE"),
        // Still in a group: kept until the bot takes them out (telegram::reconcile),
        // then removed by the retention timer.
        ("DELETE FROM telegram_members WHERE user_id = ?1 AND removed_ms IS NOT NULL", "DELETE telegram_members WHERE user_id = $p1 AND removed_ms != NONE RETURN BEFORE"),
        ("DELETE FROM follows WHERE follower_id = ?1 OR provider_id = ?1", "DELETE follows WHERE follower_id = $p1 OR provider_id = $p1 RETURN BEFORE"),
        ("DELETE FROM chart_copies WHERE user_id = ?1", "DELETE chart_copies WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM charts WHERE owner_id = ?1", "DELETE charts WHERE owner_id = $p1 RETURN BEFORE"),
        ("DELETE FROM script_installs WHERE user_id = ?1", "DELETE script_installs WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM script_boosts WHERE user_id = ?1", "DELETE script_boosts WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM script_entitlements WHERE user_id = ?1", "DELETE script_entitlements WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM scripts WHERE owner_id = ?1", "DELETE scripts WHERE owner_id = $p1 RETURN BEFORE"),
        ("DELETE FROM journal_images WHERE user_id = ?1", "DELETE journal_images WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM journal_entries WHERE user_id = ?1", "DELETE journal_entries WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM journal_accounts WHERE user_id = ?1", "DELETE journal_accounts WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM journal_shares WHERE owner_id = ?1 OR viewer_id = ?1", "DELETE journal_shares WHERE owner_id = $p1 OR viewer_id = $p1 RETURN BEFORE"),
        ("DELETE FROM live_alerts WHERE user_id = ?1", "DELETE live_alerts WHERE user_id = $p1 RETURN BEFORE"),
        ("UPDATE live_sessions SET educator_id = NULL WHERE educator_id = ?1", "UPDATE live_sessions SET educator_id = NONE WHERE educator_id = $p1"),
        ("UPDATE live_sessions SET created_by = NULL WHERE created_by = ?1", "UPDATE live_sessions SET created_by = NONE WHERE created_by = $p1"),
        ("UPDATE meetups SET created_by = NULL WHERE created_by = ?1", "UPDATE meetups SET created_by = NONE WHERE created_by = $p1"),
        ("DELETE FROM meetup_rsvps WHERE user_id = ?1", "DELETE meetup_rsvps WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM calendar_feeds WHERE user_id = ?1", "DELETE calendar_feeds WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM trader_path WHERE user_id = ?1", "DELETE trader_path WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM trader_profiles WHERE user_id = ?1", "DELETE trader_profiles WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM training_states WHERE user_id = ?1", "DELETE training_states WHERE user_id = $p1 RETURN BEFORE"),
        ("UPDATE training_cms_courses SET updated_by = NULL WHERE updated_by = ?1", "UPDATE training_cms_courses SET updated_by = NONE WHERE updated_by = $p1"),
        ("DELETE FROM paper_trades WHERE user_id = ?1", "DELETE paper_trades WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM paper_orders WHERE user_id = ?1", "DELETE paper_orders WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM paper_positions WHERE user_id = ?1", "DELETE paper_positions WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM paper_accounts WHERE user_id = ?1", "DELETE paper_accounts WHERE user_id = $p1 RETURN BEFORE"),
        // The Academy's tables remain after its removal (11 Nov 2026). Facts,
        // progress, attempts, chart attempts and reviews go with the learner.
        ("DELETE FROM academy_learners WHERE user_id = ?1", "DELETE academy_learners WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM academy_identities WHERE user_id = ?1", "DELETE academy_identities WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM academy_saved_lessons WHERE user_id = ?1", "DELETE academy_saved_lessons WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM orderflow_certifications WHERE user_id = ?1", "DELETE orderflow_certifications WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM price_alert_triggers WHERE user_id = ?1", "DELETE price_alert_triggers WHERE user_id = $p1 RETURN BEFORE"),
        ("DELETE FROM price_alerts WHERE user_id = ?1", "DELETE price_alerts WHERE user_id = $p1 RETURN BEFORE"),
        // The audit trail stays; what it says of them is reduced to ids.
        (
            "UPDATE audit SET detail = json_remove(detail, '$.email', '$.name', '$.telegram', '$.whatsapp')
         WHERE target = 'user:' || ?1 AND json_valid(detail)",
            "FOR $r IN (SELECT id, detail FROM audit WHERE target = 'user:' + <string> $p1) {
                 LET $d = encoding::json::decode($r.detail);
                 IF type::is_object($d) { UPDATE $r.id SET detail = encoding::json::encode(object::remove(object::remove(object::remove(object::remove($d, 'email'), 'name'), 'telegram'), 'whatsapp')) };
             }",
        ),
        (
            "UPDATE users SET email = 'erased-' || id || '@erased.invalid', name = '', password_hash = '!erased',
                 status = 'disabled', member_status = 'removed', telegram = '', whatsapp = '', telegram_id = NULL,
                 vantage_user_id = NULL, totp_nonce = NULL, totp_secret = NULL, totp_enabled = 0, totp_last_step = 0,
                 email_codes = 0, provider = 0, erased_ms = ?3,
                 -- A built-in role, so a brand can still delete the custom role they had.
                 role_id = (SELECT id FROM roles WHERE tenant_id = ?2 AND builtin = 1 AND key = 'customer')
             WHERE id = ?1 AND tenant_id = ?2",
            "UPDATE users SET email = 'erased-' + <string> $p1 + '@erased.invalid', name = '', password_hash = '!erased',
             status = 'disabled', member_status = 'removed', telegram = '', whatsapp = '', telegram_id = NONE,
             vantage_user_id = NONE, totp_nonce = NONE, totp_secret = NONE, totp_enabled = 0, totp_last_step = 0,
             email_codes = 0, provider = 0, erased_ms = $p3,
             role_id = (SELECT VALUE record::id(id) FROM roles WHERE tenant_id = $p2 AND builtin = 1 AND key = 'customer')[0]
         WHERE id = type::record('users', $p1) AND tenant_id = $p2",
        ),
    ] {
        run(sql, surreal)?;
    }
    let who = match by {
        By::TheMember => "member",
        By::Staff => "staff",
    };
    store::audit(
        &tx,
        tenant,
        actor,
        "account.erase",
        &format!("user:{user}"),
        json!({"by": who, "rows": done.rows}),
    )?;
    tx.commit()?;
    Ok(done)
}

/// What one retention pass removed, per kind.
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Retention {
    pub sessions: usize,
    pub devices: usize,
    pub codes: usize,
    pub alert_firings: usize,
    pub reminders: usize,
    pub telegram: usize,
    pub ib_captures: usize,
    pub ib_rebates: usize,
    pub orderflow_usage: usize,
    pub audit: usize,
    /// Phone logs (device_logs.rs), 30 days after they arrived.
    pub device_logs: usize,
    /// White-label applications never confirmed, or turned down (partners.rs).
    pub partners: usize,
}

impl Retention {
    pub fn total(&self) -> usize {
        self.sessions
            + self.devices
            + self.codes
            + self.alert_firings
            + self.reminders
            + self.telegram
            + self.ib_captures
            + self.ib_rebates
            + self.orderflow_usage
            + self.audit
            + self.device_logs
            + self.partners
    }
}

/// The month (`YYYY-MM`) `months` before the one `now_ms` is in.
fn month_before(now_ms: i64, months: i64) -> String {
    let days = now_ms.div_euclid(DAY);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    let total = y * 12 + (m - 1) - months;
    format!(
        "{:04}-{:02}",
        total.div_euclid(12),
        total.rem_euclid(12) + 1
    )
}

/// One pass of the retention policy at `now_ms`.
pub fn run_retention(c: &Connection, now_ms: i64) -> crate::storage::Result<Retention> {
    let tx = c.unchecked_transaction()?;
    let n = |sql: &str, surreal: &str, cut: i64| tx.execute(q(sql, surreal), params![cut]);
    let mut r = Retention::default();
    r.sessions = n(
        "DELETE FROM refresh_tokens WHERE expires_ms < ?1",
        "DELETE refresh_tokens WHERE expires_ms < $p1 RETURN BEFORE",
        now_ms - keep::EXPIRED_SESSIONS,
    )? + n(
        "DELETE FROM refresh_tokens WHERE revoked = 1 AND created_ms < ?1",
        "DELETE refresh_tokens WHERE revoked = 1 AND created_ms < $p1 RETURN BEFORE",
        now_ms - keep::REVOKED_SESSIONS,
    )?;
    // A push device belongs to its session: once no live token is left in
    // that family, nothing may wake it again.
    r.devices = n(
        "DELETE FROM devices WHERE family IS NULL OR NOT EXISTS (SELECT 1 FROM refresh_tokens t
           WHERE t.family = devices.family AND t.revoked = 0 AND t.expires_ms > ?1)",
        "LET $live = SELECT VALUE family FROM refresh_tokens WHERE revoked = 0 AND expires_ms > $p1;
         DELETE devices WHERE family = NONE OR family NOT IN $live RETURN BEFORE",
        now_ms,
    )?;
    let codes = now_ms - keep::CODES;
    r.codes = n(
        "DELETE FROM auth_codes WHERE expires_ms < ?1",
        "DELETE auth_codes WHERE expires_ms < $p1 RETURN BEFORE",
        codes,
    )? + n(
        "DELETE FROM mfa_challenges WHERE expires_ms < ?1",
        "DELETE mfa_challenges WHERE expires_ms < $p1 RETURN BEFORE",
        codes,
    )? + n(
        "DELETE FROM telegram_links WHERE expires_ms < ?1",
        "DELETE telegram_links WHERE expires_ms < $p1 RETURN BEFORE",
        codes,
    )?;
    r.alert_firings = n(
        "DELETE FROM price_alert_triggers WHERE claimed_ms < ?1",
        "DELETE price_alert_triggers WHERE claimed_ms < $p1 RETURN BEFORE",
        now_ms - keep::ALERT_FIRINGS,
    )?;
    let rem = now_ms - keep::REMINDERS;
    r.reminders = n(
        "DELETE FROM live_reminders WHERE starts_ms < ?1",
        "DELETE live_reminders WHERE starts_ms < $p1 RETURN BEFORE",
        rem,
    )? + n(
        "DELETE FROM meetup_reminders WHERE starts_ms < ?1",
        "DELETE meetup_reminders WHERE starts_ms < $p1 RETURN BEFORE",
        rem,
    )?;
    r.telegram = n(
        "DELETE FROM telegram_members WHERE removed_ms IS NOT NULL AND removed_ms < ?1",
        "DELETE telegram_members WHERE removed_ms != NONE AND removed_ms < $p1 RETURN BEFORE",
        now_ms - keep::TELEGRAM_REMOVED,
    )?;
    r.ib_captures = n(
        "DELETE FROM ib_captures WHERE taken_ms < ?1 AND id NOT IN (
           SELECT id FROM (SELECT id, ROW_NUMBER() OVER (PARTITION BY tenant_id ORDER BY taken_ms DESC, id DESC) AS k FROM ib_captures) WHERE k <= 2)",
        "LET $brands = array::distinct(SELECT VALUE tenant_id FROM ib_captures);
         LET $keep = array::flatten(array::map($brands, |$t| (SELECT VALUE id FROM ib_captures WHERE tenant_id = $t ORDER BY taken_ms DESC, id DESC LIMIT 2)));
         DELETE ib_captures WHERE taken_ms < $p1 AND id NOT IN $keep RETURN BEFORE",
        now_ms - keep::IB_CAPTURES,
    )?;
    r.ib_rebates = n(
        "DELETE FROM ib_rebates WHERE taken_ms < ?1",
        "DELETE ib_rebates WHERE taken_ms < $p1 RETURN BEFORE",
        now_ms - keep::IB_REBATES,
    )? + n(
        "DELETE FROM ib_rebate_days WHERE taken_ms < ?1",
        "DELETE ib_rebate_days WHERE taken_ms < $p1 RETURN BEFORE",
        now_ms - keep::IB_REBATES,
    )?;
    crate::access_tokens::delete_expired(&tx, now_ms)?;
    r.orderflow_usage = tx.execute(
        q(
            "DELETE FROM orderflow_usage WHERE month < ?1",
            "DELETE orderflow_usage WHERE month < $p1 RETURN BEFORE",
        ),
        [month_before(now_ms, keep::ORDERFLOW_USAGE_MONTHS)],
    )?;
    r.audit = n(
        "DELETE FROM audit WHERE at_ms < ?1",
        "DELETE audit WHERE at_ms < $p1 RETURN BEFORE",
        now_ms - keep::AUDIT,
    )?;
    r.partners =
        crate::partners::forget_old(&tx, now_ms)? + crate::affiliates::forget_old(&tx, now_ms)?;
    r.device_logs = n(
        "DELETE FROM device_logs WHERE received_ms < ?1",
        "DELETE device_logs WHERE received_ms < $p1 RETURN BEFORE",
        now_ms - crate::device_logs::KEEP_MS,
    )?;
    tx.commit()?;
    Ok(r)
}

impl Hub {
    /// Hourly: the retention policy (docs/DATA_RETENTION.md). The first pass
    /// runs a minute after start.
    pub fn spawn_retention(self: &std::sync::Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            loop {
                let pass = {
                    let c = hub.db.lock().unwrap();
                    run_retention(&c, hub.now_ms())
                };
                match pass {
                    Ok(r) if r.total() > 0 => {
                        tracing::info!("retention: removed {} rows ({r:?})", r.total())
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!("retention: {e}"),
                }
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            }
        });
    }
}

/// When the user was erased, if they were.
pub fn erased_ms(c: &Connection, user: i64) -> crate::storage::Result<Option<i64>> {
    Ok(c.query_row(
        q(
            "SELECT erased_ms FROM users WHERE id = ?1",
            "SELECT VALUE erased_ms FROM users WHERE id = type::record('users', $p1)",
        ),
        [user],
        |r| r.get::<_, Option<i64>>(0),
    )
    .optional()?
    .flatten())
}

/// After the bot has taken an erased member out of the brand's groups, the
/// memberships go too.
pub fn forget_removed_members(c: &Connection, tenant: &str) -> crate::storage::Result<usize> {
    c.execute(
        q("DELETE FROM telegram_members WHERE tenant_id = ?1 AND removed_ms IS NOT NULL
           AND user_id IN (SELECT id FROM users WHERE tenant_id = ?1 AND erased_ms IS NOT NULL)",
          "DELETE telegram_members WHERE tenant_id = $p1 AND removed_ms != NONE
           AND user_id IN (SELECT VALUE record::id(id) FROM users WHERE tenant_id = $p1 AND erased_ms != NONE) RETURN BEFORE"),
        [tenant],
    )
}

/// Whether this user lets their closed trades count in the anonymised platform
/// figures. On unless they turned it off; a user that cannot be read counts as
/// on, as before.
pub fn stats_consent(c: &Connection, user: i64) -> bool {
    let raw: Option<i64> = c
        .query_row(
            q(
                "SELECT COALESCE(share_anonymized_stats, 1) FROM users WHERE id = ?1",
                "SELECT VALUE share_anonymized_stats ?? 1 FROM ONLY type::record('users', $p1)",
            ),
            [user],
            |r| r.get(0),
        )
        .ok();
    raw.unwrap_or(1) != 0
}

pub fn set_stats_consent(c: &Connection, user: i64, share: bool) -> crate::storage::Result<()> {
    c.execute(
        q(
            "UPDATE users SET share_anonymized_stats = ?1 WHERE id = ?2",
            "UPDATE type::record('users', $p2) SET share_anonymized_stats = $p1",
        ),
        params![if share { 1i64 } else { 0i64 }, user],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
