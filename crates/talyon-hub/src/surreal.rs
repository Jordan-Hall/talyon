//! Platform stage 1b: brands, people and registered MT5 accounts copied into
//! SurrealDB as the hub changes them (docs/superpowers/specs/2026-09-30-trader-platform-design.md).
//!
//! SQLite stays the source of truth. A change only notes *which* brand or
//! user changed ([`Key`]); a background worker reads that row back from
//! SQLite after the request's write and UPSERTs the matching records and
//! relations, with the same natural keys as `tools/hub_to_surreal.py`:
//! `brand:<tenant id>`, `user` on (brand, email), `mt5_account` on
//! (server, login), and `parent_of` / `uses` edges.
//!
//! Every write is idempotent, so the worker can repeat any of them:
//!
//! - a noted key goes into a bounded queue; a full queue drops the key and
//!   asks for a full resync instead of blocking the request;
//! - each write is tried a few times with a growing pause; if SurrealDB is
//!   still unreachable the key is kept and the worker waits (5 s doubling to
//!   5 min) before trying again, so an outage costs one attempt per wait;
//! - at start-up and every reconcile interval every brand and user is sent
//!   again, which also covers CLI changes and role capability edits.
//!
//! Never sent: password hashes, second-factor secrets, recovery codes,
//! tokens, native profiles. The mapping below reads no such column, and the
//! schema is SCHEMAFULL, so an unknown field would be refused anyway.
//!
//! Off unless configured by environment (see [`SurrealConfig::from_env`]).

use std::collections::BTreeSet;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use crate::storage::{Connection, OptionalExtension, params};
use async_trait::async_trait;
use serde::Serialize;
use tokio::sync::{Notify, mpsc};
use tokio::time::Instant;

use crate::hub::Hub;

// ---- configuration ---------------------------------------------------------

/// Where and as whom the hub writes. `Debug` never shows the password.
#[derive(Clone)]
pub struct SurrealConfig {
    /// The HTTP base URL; `/sql` is appended.
    pub url: String,
    pub ns: String,
    pub db: String,
    /// A namespace-level system user (the hub user), never root.
    pub user: String,
    pub pass: String,
    /// How often every brand and user is sent again.
    pub reconcile: Duration,
    /// Prepended to every brand slug. Empty in service; `test-` in the
    /// integration test so it never touches a real brand.
    pub slug_prefix: String,
}

impl fmt::Debug for SurrealConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SurrealConfig")
            .field("url", &self.url)
            .field("ns", &self.ns)
            .field("db", &self.db)
            .field("user", &self.user)
            .field("reconcile", &self.reconcile)
            .field("slug_prefix", &self.slug_prefix)
            .finish_non_exhaustive()
    }
}

impl SurrealConfig {
    /// From the environment:
    ///
    /// - `SURREAL_URL` (or `SURREAL_HTTP`): the server; `ws(s)://…/rpc` is
    ///   turned into its `http(s)://` base;
    /// - `SURREAL_NS`, `SURREAL_DB`;
    /// - `SURREAL_HUB_USER`, `SURREAL_HUB_PASS`: the hub's system user;
    /// - `GD_HUB_SURREAL_RECONCILE_SECS`: optional, default 900, at least 60.
    ///
    /// `Ok(None)` when none of them is set (the mirror is off); an error
    /// names what is missing or wrong, never a value.
    pub fn from_env() -> Result<Option<Self>, String> {
        Self::from_lookup(|k| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        })
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, String> {
        let url = get("SURREAL_HTTP").or_else(|| get("SURREAL_URL"));
        let fields = [
            ("SURREAL_NS", get("SURREAL_NS")),
            ("SURREAL_DB", get("SURREAL_DB")),
            ("SURREAL_HUB_USER", get("SURREAL_HUB_USER")),
            ("SURREAL_HUB_PASS", get("SURREAL_HUB_PASS")),
        ];
        if url.is_none() && fields.iter().all(|(_, v)| v.is_none()) {
            return Ok(None);
        }
        let mut missing: Vec<&str> = fields
            .iter()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| *k)
            .collect();
        if url.is_none() {
            missing.insert(0, "SURREAL_URL");
        }
        if !missing.is_empty() {
            return Err(format!(
                "SurrealDB mirror is partly configured; missing {}",
                missing.join(", ")
            ));
        }
        let [ns, db, user, pass] = fields.map(|(_, v)| v.unwrap());
        if user.eq_ignore_ascii_case("root") {
            return Err("SURREAL_HUB_USER must be the hub's own user, not root".into());
        }
        let reconcile = match get("GD_HUB_SURREAL_RECONCILE_SECS") {
            None => 900,
            Some(s) => s
                .parse::<u64>()
                .map_err(|_| "GD_HUB_SURREAL_RECONCILE_SECS must be a number of seconds")?
                .max(60),
        };
        Ok(Some(Self {
            url: http_base(&url.unwrap())?,
            ns,
            db,
            user,
            pass,
            reconcile: Duration::from_secs(reconcile),
            slug_prefix: String::new(),
        }))
    }
}

/// `wss://host/rpc` -> `https://host`; an http(s) URL loses a trailing `/`.
fn http_base(url: &str) -> Result<String, String> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or("SURREAL_URL must start with http://, https://, ws:// or wss://")?;
    let scheme = match scheme.to_ascii_lowercase().as_str() {
        "http" | "ws" => "http",
        "https" | "wss" => "https",
        _ => return Err("SURREAL_URL must start with http://, https://, ws:// or wss://".into()),
    };
    if rest.split('/').next().unwrap_or("").contains('@') {
        return Err(
            "SURREAL_URL must not carry credentials; use SURREAL_HUB_USER and SURREAL_HUB_PASS"
                .into(),
        );
    }
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix("/rpc").unwrap_or(rest);
    Ok(format!("{scheme}://{rest}"))
}

// ---- what changed ------------------------------------------------------------

/// A brand (tenant id), a user (the hub's users.id), a live call, hub,
/// event or trader profile (their hub ids), or a brand's policy for one
/// channel (tenant id, channel id) to send again. Brands sort
/// first, then users, so a resync writes every record before what points at
/// it. A journal has no key: it is never sent (see `journal`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    Brand(String),
    User(i64),
    LiveSession(i64),
    Venue(i64),
    Meetup(i64),
    Trader(i64),
    ChannelPolicy(String, i64),
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Brand(id) => write!(f, "brand {id}"),
            Key::User(id) => write!(f, "user {id}"),
            Key::LiveSession(id) => write!(f, "live call {id}"),
            Key::Venue(id) => write!(f, "hub {id}"),
            Key::Meetup(id) => write!(f, "event {id}"),
            Key::Trader(id) => write!(f, "trader profile {id}"),
            Key::ChannelPolicy(tenant, channel) => {
                write!(f, "channel {channel} policy of {tenant}")
            }
        }
    }
}

// ---- mapping: SQLite rows to SurrealQL ---------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct BrandRec {
    pub slug: String,
    pub name: String,
    pub accent: String,
    pub status: String,
    pub registration: String,
    pub platform: bool,
    pub created_ms: i64,
    /// The owner's chart markup switches (`brand.switches.*`).
    pub switches: crate::store::Switches,
    /// `brand.switches.tradingview_snapshots`.
    pub tradingview_snapshots: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AccountRec {
    pub login: i64,
    pub server: String,
    pub broker: String,
    pub mode: String,
    pub created_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UserRec {
    pub brand_slug: String,
    pub hub_id: i64,
    pub email: String,
    pub name: String,
    /// member / staff / owner.
    pub role: String,
    pub hub_role: String,
    /// active / disabled.
    pub status: String,
    pub created_ms: i64,
    /// Marks charts as a provider (`user.provider`, the hub's users.provider).
    pub provider: bool,
    /// Reminders before live calls are on (`user.live_alerts`).
    pub live_alerts: bool,
    pub accounts: Vec<AccountRec>,
}

/// The platform role for a hub role key; a custom role with capabilities is staff.
pub fn role_of(hub_role: &str, has_caps: bool) -> &'static str {
    match hub_role {
        "owner" => "owner",
        "admin" | "staff" => "staff",
        "customer" => "member",
        _ if has_caps => "staff",
        _ => "member",
    }
}

/// The schema's brand slug rule: `^[a-z0-9][a-z0-9-]{1,59}$`.
pub fn valid_slug(s: &str) -> bool {
    (2..=60).contains(&s.len())
        && s.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A SurrealQL string literal (a JSON string parses as one).
fn lit(s: &str) -> String {
    serde_json::to_string(s).expect("a string serialises")
}

fn brand_ref(slug: &str) -> String {
    debug_assert!(valid_slug(slug));
    format!("brand:`{slug}`")
}

/// `<datetime>"…Z"` for Unix milliseconds (UTC).
pub fn when(ms: i64) -> String {
    let ms = ms.max(0);
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let (h, mi, s, milli) = (
        rem / 3_600_000,
        rem / 60_000 % 60,
        rem / 1000 % 60,
        rem % 1000,
    );
    format!("<datetime>\"{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{milli:03}Z\"")
}

fn brand_upsert(b: &BrandRec) -> String {
    // Domain, logo and can_resell are kept in SurrealDB: never overwritten
    // here. The switches the hub holds are set one by one, so the others stay.
    // The retired Academy switches stay in the SCHEMAFULL brand table as
    // `bool`; brands created before those fields existed hold NONE there and
    // every UPDATE was refused, so they are written as false.
    let s = &b.switches;
    format!(
        "UPSERT {r} MERGE {{ name: {}, slug: {}, colours: {{ primary: {} }}, status: {}, registration: {}, platform: {}, created: {} }} RETURN NONE;\n\
         UPDATE {r} SET switches.providers_can_share = {}, switches.members_can_share = {}, switches.live_streaming = {}, \
         switches.copy_markup = {}, switches.tradingview_snapshots = {}, switches.public_scripts = {}, switches.journal = {}, \
         switches.live_calls = {}, switches.hubs_and_events = {}, switches.trader_profiles = {}, \
         switches.orderflow = {}, switches.orderflow_gold_hub = {}, switches.academy = false, switches.academy_risk_gate = false RETURN NONE;",
        lit(&b.name),
        lit(&b.slug),
        lit(&b.accent),
        lit(&b.status),
        lit(&b.registration),
        b.platform,
        when(b.created_ms),
        s.providers_can_share,
        s.members_can_share,
        s.live_streaming,
        s.copy_markup,
        b.tradingview_snapshots,
        s.public_scripts,
        s.journal,
        s.live_calls,
        s.hubs_and_events,
        s.trader_profiles,
        s.orderflow,
        s.orderflow_gold_hub,
        r = brand_ref(&b.slug),
    )
}

/// A brand, and for a non-platform brand its parent (the platform brand,
/// written too so the edge always has both ends) and the parent_of edge.
pub fn brand_sql(b: &BrandRec, parent: Option<&BrandRec>) -> String {
    let mut out = vec!["BEGIN;".to_string()];
    if let Some(p) = parent {
        out.push(brand_upsert(p));
    }
    out.push(brand_upsert(b));
    if let Some(p) = parent {
        let (p, ch) = (brand_ref(&p.slug), brand_ref(&b.slug));
        out.push(format!("IF count(SELECT id FROM parent_of WHERE out = {ch}) = 0 {{ RELATE {p}->parent_of->{ch} SET fee_share = 0dec RETURN NONE; }};"));
    }
    out.push("COMMIT;".into());
    out.join("\n")
}

/// One user and the MT5 accounts they registered, as one transaction.
/// An account with no server yet (an old row added by login alone)
/// waits until it has one: the schema needs both halves of the key.
pub fn user_sql(u: &UserRec) -> String {
    let b = brand_ref(&u.brand_slug);
    let email = lit(&u.email);
    let mut out = vec![
        "BEGIN;".to_string(),
        format!(
            "LET $u = (UPSERT user SET brand = {b}, email = {email}, name = {}, role = {}, hub_role = {}, hub_id = {}, status = {}, provider = {}, live_alerts = {}, created = {} WHERE brand = {b} AND email = {email} RETURN id)[0].id;",
            lit(&u.name),
            lit(&u.role),
            lit(&u.hub_role),
            u.hub_id,
            lit(&u.status),
            u.provider,
            u.live_alerts,
            when(u.created_ms)
        ),
    ];
    for a in u
        .accounts
        .iter()
        .filter(|a| a.login > 0 && !a.server.is_empty())
    {
        let t = when(a.created_ms);
        let server = lit(&a.server);
        out.push(format!(
            "LET $a = (UPSERT mt5_account SET login = {login}, server = {server}, broker = {}, mode = {}, \
             first_seen = IF first_seen = NONE OR first_seen > {t} THEN {t} ELSE first_seen END, \
             last_seen = IF last_seen = NONE OR last_seen < {t} THEN {t} ELSE last_seen END \
             WHERE server = {server} AND login = {login} RETURN id)[0].id;",
            lit(&a.broker), lit(&a.mode), login = a.login
        ));
        out.push(format!(
            "IF count(SELECT id FROM uses WHERE in = $u AND out = $a) = 0 {{ RELATE $u->uses->$a SET first_seen = {t}, last_seen = {t} RETURN NONE; }};"
        ));
    }
    out.push("COMMIT;".into());
    out.join("\n")
}

// ---- reading SQLite ------------------------------------------------------------

fn brand_rec(c: &Connection, id: &str, prefix: &str) -> crate::storage::Result<Option<BrandRec>> {
    c.query_row(
        crate::storage::q("SELECT id, name, accent, status, registration, platform, created_ms,
                providers_can_share, members_can_share, live_streaming, copy_markup, tradingview_snapshots, public_scripts,
                journal, live_calls, hubs_and_events, trader_profiles, orderflow, orderflow_gold_hub
         FROM tenants WHERE id = ?1",
          "SELECT VALUE [id, name, accent, status, registration, platform, created_ms,
                providers_can_share, members_can_share, live_streaming, copy_markup, tradingview_snapshots, public_scripts,
                journal, live_calls, hubs_and_events, trader_profiles, orderflow, orderflow_gold_hub]
         FROM tenants WHERE id = type::record('tenants', $p1)"),
        [id],
        |r| {
            Ok(BrandRec {
                slug: format!("{prefix}{}", r.get::<_, String>(0)?),
                name: format!("{}{}", if prefix.is_empty() { "" } else { "TEST " }, r.get::<_, String>(1)?),
                accent: r.get(2)?,
                status: r.get(3)?,
                registration: r.get(4)?,
                platform: r.get(5)?,
                created_ms: r.get(6)?,
                switches: crate::store::Switches {
                    providers_can_share: r.get(7)?,
                    members_can_share: r.get(8)?,
                    live_streaming: r.get(9)?,
                    copy_markup: r.get(10)?,
                    public_scripts: r.get(12)?,
                    journal: r.get(13)?,
                    live_calls: r.get(14)?,
                    hubs_and_events: r.get(15)?,
                    trader_profiles: r.get(16)?,
                    orderflow: r.get(17)?,
                    orderflow_gold_hub: r.get(18)?,
                },
                tradingview_snapshots: r.get(11)?,
            })
        },
    )
    .optional()
}

/// The user and their accounts. Selects no secret column.
pub fn user_rec(c: &Connection, id: i64, prefix: &str) -> crate::storage::Result<Option<UserRec>> {
    let Some(mut u) = c
        .query_row(
            crate::storage::q("SELECT u.id, u.tenant_id, u.email, u.name, u.status, u.member_status, u.created_ms, r.key,
                    EXISTS (SELECT 1 FROM role_caps rc WHERE rc.role_id = r.id), u.provider,
                    EXISTS (SELECT 1 FROM live_alerts la WHERE la.user_id = u.id)
             FROM users u JOIN roles r ON r.id = u.role_id WHERE u.id = ?1",
              "SELECT VALUE [id, tenant_id, email, name, status, member_status, created_ms, type::record('roles', role_id).key,
                    count(SELECT VALUE id FROM role_caps WHERE role_id = $parent.role_id LIMIT 1) > 0, provider,
                    count(SELECT VALUE id FROM live_alerts WHERE user_id = $p1 LIMIT 1) > 0]
             FROM users WHERE id = type::record('users', $p1) AND record::exists(type::record('roles', role_id))"),
            [id],
            |r| {
                let hub_role: String = r.get(7)?;
                let status: String = r.get(4)?;
                let member_status: String = r.get(5)?;
                Ok(UserRec {
                    hub_id: r.get(0)?,
                    brand_slug: format!("{prefix}{}", r.get::<_, String>(1)?),
                    email: r.get::<_, String>(2)?.trim().to_lowercase(),
                    name: r.get(3)?,
                    role: role_of(&hub_role, r.get(8)?).into(),
                    hub_role,
                    status: if status == "disabled" || member_status == "removed" { "disabled" } else { "active" }.into(),
                    created_ms: r.get(6)?,
                    provider: r.get(9)?,
                    live_alerts: r.get(10)?,
                    accounts: Vec::new(),
                })
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    let mut st = c.prepare(crate::storage::q(
        "SELECT login, server, broker, mode, created_ms FROM mt5_accounts WHERE user_id = ?1 ORDER BY id",
        "SELECT VALUE [login, server, broker, mode, created_ms] FROM mt5_accounts WHERE user_id = $p1 ORDER BY id",
    ))?;
    u.accounts = st
        .query_map(params![id], |r| {
            Ok(AccountRec {
                login: r.get(0)?,
                server: r.get(1)?,
                broker: r.get(2)?,
                mode: r.get(3)?,
                created_ms: r.get(4)?,
            })
        })?
        .collect::<crate::storage::Result<_>>()?;
    Ok(Some(u))
}

/// The SurrealQL that brings `key` up to date, or None when the row is gone
/// (nothing is deleted from SurrealDB: MT5 account history is kept), except
/// for a user erased under UK GDPR, whose records are deleted ([`erased_user_sql`]).
pub fn sql_for(c: &Connection, key: &Key, prefix: &str) -> Result<Option<String>, String> {
    let e = |e: crate::storage::Error| e.to_string();
    match key {
        Key::Brand(id) => {
            let Some(b) = brand_rec(c, id, prefix).map_err(e)? else {
                return Ok(None);
            };
            if !valid_slug(&b.slug) {
                return Err(format!("{key}: not a brand slug"));
            }
            let parent = if b.platform {
                None
            } else {
                // The brand's own parent (a reseller's sub-brand), else the platform.
                let pid: Option<String> = c
                    .query_row(
                        crate::storage::q(
                            "SELECT COALESCE(parent_id, (SELECT id FROM tenants WHERE platform = 1)) FROM tenants WHERE id = ?1",
                            "SELECT VALUE parent_id ?? (SELECT VALUE record::id(id) FROM tenants WHERE platform = 1)[0] FROM tenants WHERE id = type::record('tenants', $p1)",
                        ),
                        [id],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(e)?
                    .flatten();
                match pid {
                    Some(pid) => brand_rec(c, &pid, prefix).map_err(e)?,
                    None => None,
                }
            };
            Ok(Some(brand_sql(&b, parent.as_ref())))
        }
        Key::User(id) => {
            // Erased (UK GDPR): delete them and everything of theirs, on every
            // reconcile, so an outage during the erasure cannot leave a copy.
            let erased: Option<(String, Option<i64>)> = c
                .query_row(
                    crate::storage::q(
                        "SELECT tenant_id, erased_ms FROM users WHERE id = ?1",
                        "SELECT VALUE [tenant_id, erased_ms] FROM users WHERE id = type::record('users', $p1)",
                    ),
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(e)?;
            if let Some((tenant, Some(_))) = erased {
                let slug = format!("{prefix}{tenant}");
                if !valid_slug(&slug) {
                    return Err(format!("{key}: not a brand slug"));
                }
                return Ok(Some(erased_user_sql(&slug, *id)));
            }
            let Some(u) = user_rec(c, *id, prefix).map_err(e)? else {
                return Ok(None);
            };
            if !valid_slug(&u.brand_slug) {
                return Err(format!("{key}: not a brand slug"));
            }
            Ok(Some(user_sql(&u)))
        }
        Key::LiveSession(id) => live_session_sql(c, *id, prefix).map_err(e),
        Key::Venue(id) => venue_sql(c, *id, prefix).map_err(e),
        Key::Meetup(id) => meetup_sql(c, *id, prefix).map_err(e),
        Key::Trader(id) => trader_sql(c, *id, prefix).map_err(e),
        Key::ChannelPolicy(tenant, channel) => {
            channel_policy_sql(c, tenant, *channel, prefix).map_err(e)
        }
    }
}

/// An erased user (privacy::erase): the `user` record matched by brand and
/// hub id, every record and edge hanging off it, and the MT5 accounts nobody
/// else uses. Idempotent: run again it finds nothing.
pub fn erased_user_sql(brand_slug: &str, hub_id: i64) -> String {
    let b = brand_ref(brand_slug);
    [
        "BEGIN;".to_string(),
        format!("LET $u = SELECT VALUE id FROM user WHERE brand = {b} AND hub_id = {hub_id};"),
        "LET $a = array::distinct(SELECT VALUE out FROM uses WHERE in IN $u);".into(),
        "LET $kept = SELECT VALUE out FROM uses WHERE out IN $a AND in NOT IN $u;".into(),
        "LET $gone = array::complement($a, $kept);".into(),
        "DELETE markup WHERE chart.owner IN $u RETURN NONE;".into(),
        "DELETE copies WHERE in IN $u OR out.owner IN $u RETURN NONE;".into(),
        "DELETE chart WHERE owner IN $u RETURN NONE;".into(),
        "DELETE installs WHERE in IN $u OR out.owner IN $u RETURN NONE;".into(),
        "DELETE script_version WHERE script.owner IN $u RETURN NONE;".into(),
        "DELETE script WHERE owner IN $u RETURN NONE;".into(),
        "DELETE attends WHERE in IN $u RETURN NONE;".into(),
        "DELETE follows WHERE in IN $u OR out IN $u RETURN NONE;".into(),
        "DELETE provides WHERE in IN $u RETURN NONE;".into(),
        "DELETE journal_share_of WHERE in IN $u OR out IN $u RETURN NONE;".into(),
        "DELETE journal_image WHERE user IN $u RETURN NONE;".into(),
        "DELETE journal_entry WHERE user IN $u RETURN NONE;".into(),
        "DELETE journal_account WHERE user IN $u RETURN NONE;".into(),
        "DELETE trader_profile WHERE user IN $u RETURN NONE;".into(),
        "DELETE academy_saved_lesson WHERE user IN $u RETURN NONE;".into(),
        "DELETE price_alert_trigger WHERE user IN $u RETURN NONE;".into(),
        "DELETE price_alert WHERE user IN $u RETURN NONE;".into(),
        "UPDATE live_session SET educator = NONE WHERE educator IN $u RETURN NONE;".into(),
        "UPDATE signal SET provider = NONE WHERE provider IN $u RETURN NONE;".into(),
        "DELETE uses WHERE in IN $u RETURN NONE;".into(),
        "DELETE mt5_account WHERE id IN $gone RETURN NONE;".into(),
        "DELETE user WHERE id IN $u RETURN NONE;".into(),
        "COMMIT;".into(),
    ]
    .join("\n")
}

// ---- live calls, hubs, events and trader profiles ---------------------------------
//
// Record ids are the hub's ids (`live_session:`<prefix><id>``), so a row
// deleted in the hub is deleted here by its key alone. Never sent: a call's
// join link (only its entitled members see it), avatar images, and anything
// of the journal.

fn rec(table: &str, prefix: &str, id: i64) -> String {
    format!("{table}:`{prefix}{id}`")
}

/// The SurrealDB user a hub user id became, or NONE until it is written.
fn user_of(brand: &str, id: Option<i64>) -> String {
    match id {
        Some(id) => {
            format!("(SELECT VALUE id FROM user WHERE brand = {brand} AND hub_id = {id})[0]")
        }
        None => "NONE".into(),
    }
}

fn brand_of(tenant: &str, prefix: &str) -> Result<String, crate::storage::Error> {
    let slug = format!("{prefix}{tenant}");
    if !valid_slug(&slug) {
        return Err(crate::storage::Error::InvalidParameterName(format!(
            "{slug}: not a brand slug"
        )));
    }
    Ok(brand_ref(&slug))
}

fn in_tx(stmts: Vec<String>) -> Option<String> {
    Some(format!("BEGIN;\n{}\nCOMMIT;", stmts.join("\n")))
}

pub fn live_session_sql(
    c: &Connection,
    id: i64,
    prefix: &str,
) -> crate::storage::Result<Option<String>> {
    let r = rec("live_session", prefix, id);
    let row = c
        .query_row(
            crate::storage::q("SELECT tenant_id, educator_id, title, description, starts_ms, duration_min, recording_url <> '', members_only, status, created_ms, updated_ms
             FROM live_sessions WHERE id = ?1",
              "SELECT VALUE [tenant_id, educator_id, title, description, starts_ms, duration_min, recording_url != '', members_only, status, created_ms, updated_ms]
             FROM live_sessions WHERE id = type::record('live_sessions', $p1)"),
            [id],
            |x| {
                Ok((
                    x.get::<_, String>(0)?, x.get::<_, Option<i64>>(1)?, x.get::<_, String>(2)?, x.get::<_, String>(3)?, x.get::<_, i64>(4)?,
                    x.get::<_, i64>(5)?, x.get::<_, bool>(6)?, x.get::<_, bool>(7)?, x.get::<_, String>(8)?, x.get::<_, i64>(9)?, x.get::<_, i64>(10)?,
                ))
            },
        )
        .optional()?;
    let Some((
        tenant,
        educator,
        title,
        description,
        starts,
        duration,
        recording,
        members_only,
        status,
        created,
        updated,
    )) = row
    else {
        return Ok(in_tx(vec![format!("DELETE {r} RETURN NONE;")]));
    };
    let b = brand_of(&tenant, prefix)?;
    Ok(in_tx(vec![format!(
        "UPSERT {r} CONTENT {{ brand: {b}, hub_id: {id}, educator: {}, title: {}, description: {}, starts: {}, duration_min: {duration}, \
         has_recording: {recording}, members_only: {members_only}, status: {}, created: {}, updated: {} }} RETURN NONE;",
        user_of(&b, educator),
        lit(&title),
        lit(&description),
        when(starts),
        lit(&status),
        when(created),
        when(updated)
    )]))
}

pub fn venue_sql(c: &Connection, id: i64, prefix: &str) -> crate::storage::Result<Option<String>> {
    let r = rec("venue", prefix, id);
    let row = c
        .query_row(
            crate::storage::q("SELECT tenant_id, name, city, address, description, members_only, created_ms, updated_ms FROM venues WHERE id = ?1",
              "SELECT VALUE [tenant_id, name, city, address, description, members_only, created_ms, updated_ms] FROM venues WHERE id = type::record('venues', $p1)"),
            [id],
            |x| {
                Ok((
                    x.get::<_, String>(0)?, x.get::<_, String>(1)?, x.get::<_, String>(2)?, x.get::<_, String>(3)?, x.get::<_, String>(4)?,
                    x.get::<_, bool>(5)?, x.get::<_, i64>(6)?, x.get::<_, i64>(7)?,
                ))
            },
        )
        .optional()?;
    let Some((tenant, name, city, address, description, members_only, created, updated)) = row
    else {
        return Ok(in_tx(vec![format!("DELETE {r} RETURN NONE;")]));
    };
    let b = brand_of(&tenant, prefix)?;
    Ok(in_tx(vec![format!(
        "UPSERT {r} CONTENT {{ brand: {b}, hub_id: {id}, name: {}, city: {}, address: {}, description: {}, members_only: {members_only}, \
         created: {}, updated: {} }} RETURN NONE;",
        lit(&name),
        lit(&city),
        lit(&address),
        lit(&description),
        when(created),
        when(updated)
    )]))
}

/// An event and who is going (`user->attends->event`).
pub fn meetup_sql(c: &Connection, id: i64, prefix: &str) -> crate::storage::Result<Option<String>> {
    let r = rec("event", prefix, id);
    let row = c
        .query_row(
            crate::storage::q("SELECT tenant_id, venue_id, title, description, location, starts_ms, ends_ms, capacity, members_only, status, created_ms, updated_ms,
                kind, cutoff_min, series_id, repeat_every
             FROM meetups WHERE id = ?1",
              "SELECT VALUE [tenant_id, venue_id, title, description, location, starts_ms, ends_ms, capacity, members_only, status, created_ms, updated_ms,
                kind, cutoff_min, series_id, repeat_every]
             FROM meetups WHERE id = type::record('meetups', $p1)"),
            [id],
            |x| {
                Ok((
                    (x.get::<_, String>(0)?, x.get::<_, Option<i64>>(1)?, x.get::<_, String>(2)?, x.get::<_, String>(3)?, x.get::<_, String>(4)?),
                    (x.get::<_, i64>(5)?, x.get::<_, i64>(6)?, x.get::<_, Option<i64>>(7)?, x.get::<_, bool>(8)?, x.get::<_, String>(9)?),
                    (x.get::<_, i64>(10)?, x.get::<_, i64>(11)?),
                    (x.get::<_, String>(12)?, x.get::<_, Option<i64>>(13)?, x.get::<_, Option<i64>>(14)?, x.get::<_, Option<String>>(15)?),
                ))
            },
        )
        .optional()?;
    // The join link is never sent: like a live call's, it stays in the hub.
    let Some((
        (tenant, venue, title, description, location),
        (starts, ends, capacity, members_only, status),
        (created, updated),
        (kind, cutoff, series, every),
    )) = row
    else {
        return Ok(in_tx(vec![
            format!("DELETE attends WHERE out = {r} RETURN NONE;"),
            format!("DELETE {r} RETURN NONE;"),
        ]));
    };
    let b = brand_of(&tenant, prefix)?;
    let mut out = vec![format!(
        "UPSERT {r} CONTENT {{ brand: {b}, hub_id: {id}, venue: {}, title: {}, description: {}, location: {}, starts: {}, ends: {}, \
         capacity: {}, members_only: {members_only}, status: {}, created: {}, updated: {}, kind: {}, cutoff_min: {}, series: {}, \
         repeat_every: {} }} RETURN NONE;",
        venue
            .map(|v| rec("venue", prefix, v))
            .unwrap_or_else(|| "NONE".into()),
        lit(&title),
        lit(&description),
        lit(&location),
        when(starts),
        when(ends),
        capacity
            .map(|n| n.to_string())
            .unwrap_or_else(|| "NONE".into()),
        lit(&status),
        when(created),
        when(updated),
        lit(&kind),
        cutoff
            .map(|n| n.to_string())
            .unwrap_or_else(|| "NONE".into()),
        series
            .map(|n| n.to_string())
            .unwrap_or_else(|| "NONE".into()),
        every.as_deref().map(lit).unwrap_or_else(|| "NONE".into())
    )];
    out.push(format!("DELETE attends WHERE out = {r} RETURN NONE;"));
    let mut st = c.prepare(crate::storage::q(
        "SELECT user_id, created_ms, state, seq, attended_ms FROM meetup_rsvps WHERE meetup_id = ?1 ORDER BY user_id",
        "SELECT VALUE [user_id, created_ms, state, seq, attended_ms] FROM meetup_rsvps WHERE meetup_id = $p1 ORDER BY user_id",
    ))?;
    let rows = st
        .query_map([id], |x| {
            Ok((
                x.get::<_, i64>(0)?,
                x.get::<_, i64>(1)?,
                x.get::<_, String>(2)?,
                x.get::<_, i64>(3)?,
                x.get::<_, Option<i64>>(4)?,
            ))
        })?
        .collect::<crate::storage::Result<Vec<_>>>()?;
    for (user, at, state, seq, attended) in rows {
        out.push(format!(
            "LET $u = {}; IF $u != NONE {{ RELATE $u->attends->{r} SET created = {}, state = {}, seq = {seq}, attended = {} RETURN NONE; }};",
            user_of(&b, Some(user)), when(at), lit(&state), attended.map(when).unwrap_or_else(|| "NONE".into())
        ));
    }
    Ok(in_tx(out))
}

pub fn trader_sql(
    c: &Connection,
    user: i64,
    prefix: &str,
) -> crate::storage::Result<Option<String>> {
    let r = rec("trader_profile", prefix, user);
    let row = c
        .query_row(
            crate::storage::q("SELECT tenant_id, headline, bio, specialities, learning_notes, avatar IS NOT NULL, updated_ms FROM trader_profiles WHERE user_id = ?1",
              "SELECT VALUE [tenant_id, headline, bio, specialities, learning_notes, avatar != NONE, updated_ms] FROM trader_profiles WHERE user_id = $p1"),
            [user],
            |x| {
                Ok((
                    x.get::<_, String>(0)?, x.get::<_, String>(1)?, x.get::<_, String>(2)?, x.get::<_, String>(3)?, x.get::<_, String>(4)?,
                    x.get::<_, bool>(5)?, x.get::<_, i64>(6)?,
                ))
            },
        )
        .optional()?;
    let Some((tenant, headline, bio, specialities, notes, has_avatar, updated)) = row else {
        return Ok(in_tx(vec![format!("DELETE {r} RETURN NONE;")]));
    };
    let b = brand_of(&tenant, prefix)?;
    let specialities: Vec<String> = serde_json::from_str(&specialities).unwrap_or_default();
    let path = serde_json::to_string(&crate::traders::path(c, user)?).expect("a path serialises");
    Ok(in_tx(vec![format!(
        "UPSERT {r} CONTENT {{ brand: {b}, hub_id: {user}, user: {}, headline: {}, bio: {}, specialities: {}, learning_notes: {}, \
         has_avatar: {has_avatar}, path: {path}, updated: {} }} RETURN NONE;",
        user_of(&b, Some(user)),
        lit(&headline),
        lit(&bio),
        serde_json::to_string(&specialities).expect("a list serialises"),
        lit(&notes),
        when(updated)
    )]))
}

/// A brand's policy for one channel it is offered (surreal/006_channel_policy.surql).
/// Record id: `channel_policy:`<brand slug>_<channel id>``. Withdrawn: deleted.
pub fn channel_policy_sql(
    c: &Connection,
    tenant: &str,
    channel: i64,
    prefix: &str,
) -> crate::storage::Result<Option<String>> {
    let b = brand_of(tenant, prefix)?;
    let r = format!("channel_policy:`{prefix}{tenant}_{channel}`");
    let row = c
        .query_row(
            crate::storage::q("SELECT trailing_allowed FROM tenant_channels WHERE tenant_id = ?1 AND channel_id = ?2",
              "SELECT VALUE trailing_allowed FROM tenant_channels WHERE tenant_id = $p1 AND channel_id = $p2"),
            params![tenant, channel],
            |x| x.get::<_, bool>(0),
        )
        .optional()?;
    let Some(trailing) = row else {
        return Ok(in_tx(vec![format!("DELETE {r} RETURN NONE;")]));
    };
    Ok(in_tx(vec![format!(
        "UPSERT {r} CONTENT {{ brand: {b}, channel_id: {channel}, trailing_allowed: {trailing}, updated: time::now() }} RETURN NONE;"
    )]))
}

/// Every brand, user, live call, hub, event, trader profile and channel policy, for a full resync.
pub fn all_keys(c: &Connection) -> crate::storage::Result<Vec<Key>> {
    let ids =
        |q: crate::storage::Q<'static>, f: fn(i64) -> Key| -> crate::storage::Result<Vec<Key>> {
            c.prepare(q)?
                .query_map([], |r| r.get(0))?
                .map(|r| r.map(f))
                .collect()
        };
    use crate::storage::q;
    let mut keys: Vec<Key> = c
        .prepare(q(
            "SELECT id FROM tenants ORDER BY platform DESC, id",
            "SELECT VALUE id FROM tenants ORDER BY platform DESC, id",
        ))?
        .query_map([], |r| r.get(0))?
        .map(|r| r.map(Key::Brand))
        .collect::<crate::storage::Result<_>>()?;
    keys.extend(ids(
        q(
            "SELECT id FROM users ORDER BY id",
            "SELECT VALUE id FROM users ORDER BY id",
        ),
        Key::User,
    )?);
    keys.extend(ids(
        q(
            "SELECT id FROM live_sessions ORDER BY id",
            "SELECT VALUE id FROM live_sessions ORDER BY id",
        ),
        Key::LiveSession,
    )?);
    keys.extend(ids(
        q(
            "SELECT id FROM venues ORDER BY id",
            "SELECT VALUE id FROM venues ORDER BY id",
        ),
        Key::Venue,
    )?);
    keys.extend(ids(
        q(
            "SELECT id FROM meetups ORDER BY id",
            "SELECT VALUE id FROM meetups ORDER BY id",
        ),
        Key::Meetup,
    )?);
    keys.extend(ids(
        q(
            "SELECT user_id FROM trader_profiles ORDER BY user_id",
            "SELECT VALUE user_id FROM trader_profiles ORDER BY user_id",
        ),
        Key::Trader,
    )?);
    let mut st = c.prepare(q(
        "SELECT tenant_id, channel_id FROM tenant_channels ORDER BY tenant_id, channel_id",
        "SELECT VALUE [tenant_id, channel_id] FROM tenant_channels ORDER BY tenant_id, channel_id",
    ))?;
    keys.extend(
        st.query_map([], |r| Ok(Key::ChannelPolicy(r.get(0)?, r.get(1)?)))?
            .collect::<crate::storage::Result<Vec<_>>>()?,
    );
    Ok(keys)
}

// ---- the two ends: where rows come from, where SurrealQL goes ------------------

/// Reads the current state of a key.
pub trait Source: Send + Sync + 'static {
    fn sql(&self, key: &Key) -> Result<Option<String>, String>;
    fn keys(&self) -> Result<Vec<Key>, String>;
}

/// The hub's own SQLite store. Weak, so the worker never keeps the hub alive.
pub struct HubSource {
    pub hub: Weak<Hub>,
    pub prefix: String,
}

impl Source for HubSource {
    fn sql(&self, key: &Key) -> Result<Option<String>, String> {
        let hub = self.hub.upgrade().ok_or("hub stopped")?;
        let c = hub.db.lock().unwrap();
        sql_for(&c, key, &self.prefix)
    }
    fn keys(&self) -> Result<Vec<Key>, String> {
        let hub = self.hub.upgrade().ok_or("hub stopped")?;
        let c = hub.db.lock().unwrap();
        all_keys(&c).map_err(|e| e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SinkError {
    /// Worth trying again: unreachable, timed out, 5xx, refused credentials.
    Transient(String),
    /// SurrealDB ran the request and refused it; the same request would be
    /// refused again, so it waits for the next reconcile.
    Rejected(String),
}

#[async_trait]
pub trait Sink: Send + Sync + 'static {
    async fn run(&self, sql: &str) -> Result<(), SinkError>;
}

/// POSTs to SurrealDB's `/sql` as the hub user.
pub struct HttpSink {
    client: reqwest::Client,
    url: String,
    cfg: SurrealConfig,
}

impl HttpSink {
    pub fn new(cfg: SurrealConfig) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(5))
            .build()
            .expect("http client");
        Self {
            client,
            url: format!("{}/sql", cfg.url),
            cfg,
        }
    }

    /// Every statement's result; Rejected names the first statement that failed.
    pub async fn query(&self, sql: &str) -> Result<Vec<serde_json::Value>, SinkError> {
        let resp = self
            .client
            .post(&self.url)
            .basic_auth(&self.cfg.user, Some(&self.cfg.pass))
            .header("Accept", "application/json")
            .header("Surreal-Auth-NS", &self.cfg.ns)
            .header("Surreal-NS", &self.cfg.ns)
            .header("Surreal-DB", &self.cfg.db)
            .body(sql.to_string())
            .send()
            .await
            // reqwest's error names the URL, which carries no credentials.
            .map_err(|e| SinkError::Transient(e.without_url().to_string()))?;
        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| SinkError::Transient(e.without_url().to_string()))?;
        if !status.is_success() {
            let msg = format!("HTTP {}: {}", status.as_u16(), clip(&body));
            let permanent =
                status.is_client_error() && !matches!(status.as_u16(), 401 | 403 | 408 | 429);
            return Err(if permanent {
                SinkError::Rejected(msg)
            } else {
                SinkError::Transient(msg)
            });
        }
        let out: Vec<serde_json::Value> = serde_json::from_str(&body)
            .map_err(|_| SinkError::Transient(format!("unreadable answer: {}", clip(&body))))?;
        if let Some((i, msg)) = first_failure(&out) {
            return Err(SinkError::Rejected(format!(
                "statement {}: {}",
                i + 1,
                clip(&msg)
            )));
        }
        Ok(out.into_iter().map(|mut r| r["result"].take()).collect())
    }
}

/// The statement that failed and why. Inside a transaction every other
/// statement answers "not executed due to a failed transaction", so the one
/// with its own reason is named first; that knock-on message only when no
/// statement gives a reason.
fn first_failure(out: &[serde_json::Value]) -> Option<(usize, String)> {
    let failed: Vec<(usize, String)> = out
        .iter()
        .enumerate()
        .filter(|(_, r)| r.get("status").and_then(|s| s.as_str()) != Some("OK"))
        .map(|(i, r)| {
            (
                i,
                r.get("result")
                    .map(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| v.to_string())
                    })
                    .unwrap_or_default(),
            )
        })
        .collect();
    let knock_on = |m: &str| m.contains("failed transaction");
    failed
        .iter()
        .find(|(_, m)| !knock_on(m))
        .or(failed.first())
        .cloned()
}

#[async_trait]
impl Sink for HttpSink {
    async fn run(&self, sql: &str) -> Result<(), SinkError> {
        self.query(sql).await.map(|_| ())
    }
}

fn clip(s: &str) -> String {
    let s = s.trim();
    match s.char_indices().nth(240) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

// ---- the queue -------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Tuning {
    /// Keys waiting to be read; beyond this a change is dropped and a full
    /// resync is asked for instead.
    pub queue: usize,
    /// Tries per write before SurrealDB counts as down.
    pub attempts: u32,
    /// The pause after the first failed try; doubles each try.
    pub retry: Duration,
    /// How long to leave SurrealDB alone once it is down; doubles to `outage_max`.
    pub outage_min: Duration,
    pub outage_max: Duration,
    /// How often everything is sent again.
    pub reconcile: Duration,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            queue: 1024,
            attempts: 3,
            retry: Duration::from_millis(500),
            outage_min: Duration::from_secs(5),
            outage_max: Duration::from_secs(300),
            reconcile: Duration::from_secs(900),
        }
    }
}

#[derive(Debug, Default)]
pub struct Stats {
    pub written: AtomicU64,
    /// Tries that failed and were tried again.
    pub retries: AtomicU64,
    /// Writes given up on while SurrealDB was unreachable (kept, sent later).
    pub failed: AtomicU64,
    /// Writes SurrealDB refused (sent again at the next reconcile).
    pub rejected: AtomicU64,
    /// Changes dropped because the queue was full (a full resync follows).
    pub dropped: AtomicU64,
    pub resyncs: AtomicU64,
    /// Keys waiting in the worker.
    pub pending: AtomicU64,
    pub down: AtomicBool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct StatsView {
    pub enabled: bool,
    pub written: u64,
    pub retries: u64,
    pub failed: u64,
    pub rejected: u64,
    pub dropped: u64,
    pub resyncs: u64,
    pub pending: u64,
    pub down: bool,
}

/// The handle the hub notes changes on. Off until [`Mirror::start`].
#[derive(Default)]
pub struct Mirror {
    tx: OnceLock<mpsc::Sender<Key>>,
    stats: Arc<Stats>,
    resync: Arc<AtomicBool>,
    wake: Arc<Notify>,
}

impl Mirror {
    /// Queue `key` to be sent; never blocks and never fails the caller.
    pub fn note(&self, key: Key) {
        let Some(tx) = self.tx.get() else { return };
        if let Err(mpsc::error::TrySendError::Full(_)) = tx.try_send(key) {
            self.stats.dropped.fetch_add(1, Ordering::Relaxed);
            self.resync.store(true, Ordering::Relaxed);
        }
    }

    /// Send everything again soon (after a change that touches many users,
    /// such as a role's capabilities).
    pub fn resync(&self) {
        if self.enabled() {
            self.resync.store(true, Ordering::Relaxed);
            self.wake.notify_one();
        }
    }

    pub fn enabled(&self) -> bool {
        self.tx.get().is_some()
    }

    pub fn stats(&self) -> StatsView {
        let s = &self.stats;
        let n = |a: &AtomicU64| a.load(Ordering::Relaxed);
        StatsView {
            enabled: self.enabled(),
            written: n(&s.written),
            retries: n(&s.retries),
            failed: n(&s.failed),
            rejected: n(&s.rejected),
            dropped: n(&s.dropped),
            resyncs: n(&s.resyncs),
            pending: n(&s.pending),
            down: s.down.load(Ordering::Relaxed),
        }
    }

    /// Start the worker (once; later calls do nothing). It resyncs
    /// everything first, then follows noted changes.
    pub fn start(
        &self,
        source: Arc<dyn Source>,
        sink: Arc<dyn Sink>,
        tuning: Tuning,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let (tx, rx) = mpsc::channel(tuning.queue.max(1));
        self.tx.set(tx).ok()?;
        self.resync.store(true, Ordering::Relaxed);
        Some(tokio::spawn(work(
            rx,
            source,
            sink,
            tuning,
            self.stats.clone(),
            self.resync.clone(),
            self.wake.clone(),
        )))
    }
}

/// Start copying the hub's brands, users and accounts to SurrealDB.
pub fn spawn(hub: &Arc<Hub>, cfg: SurrealConfig) {
    let tuning = Tuning {
        reconcile: cfg.reconcile,
        ..Tuning::default()
    };
    let source = Arc::new(HubSource {
        hub: Arc::downgrade(hub),
        prefix: cfg.slug_prefix.clone(),
    });
    tracing::info!(
        "surreal mirror: on, writing to {} ({}/{}) as {}",
        cfg.url,
        cfg.ns,
        cfg.db,
        cfg.user
    );
    hub.mirror
        .start(source, Arc::new(HttpSink::new(cfg)), tuning);
}

async fn work(
    mut rx: mpsc::Receiver<Key>,
    source: Arc<dyn Source>,
    sink: Arc<dyn Sink>,
    t: Tuning,
    stats: Arc<Stats>,
    resync: Arc<AtomicBool>,
    wake: Arc<Notify>,
) {
    let mut pending: BTreeSet<Key> = BTreeSet::new();
    let mut next_reconcile = Instant::now() + t.reconcile;
    let mut outage = t.outage_min;
    let mut down_until: Option<Instant> = None;
    loop {
        while let Ok(k) = rx.try_recv() {
            pending.insert(k);
        }
        let now = Instant::now();
        if resync.swap(false, Ordering::Relaxed) || now >= next_reconcile {
            match source.keys() {
                Ok(keys) => {
                    stats.resyncs.fetch_add(1, Ordering::Relaxed);
                    pending.extend(keys);
                }
                Err(e) => tracing::warn!("surreal mirror: could not list brands and users: {e}"),
            }
            next_reconcile = now + t.reconcile;
        }
        stats.pending.store(pending.len() as u64, Ordering::Relaxed);
        let wait = match down_until {
            _ if pending.is_empty() => Some(next_reconcile),
            Some(d) if d > now => Some(d.min(next_reconcile)),
            _ => None,
        };
        if let Some(until) = wait {
            tokio::select! {
                k = rx.recv() => match k {
                    Some(k) => { pending.insert(k); }
                    None => return, // the hub is gone
                },
                _ = wake.notified() => {}
                _ = tokio::time::sleep_until(until) => {}
            }
            continue;
        }
        let key = pending.pop_first().expect("not empty");
        match send(&*source, &*sink, &key, &t, &stats).await {
            Ok(wrote) => {
                if wrote {
                    stats.written.fetch_add(1, Ordering::Relaxed);
                }
                if down_until.take().is_some() {
                    tracing::info!("surreal mirror: SurrealDB answers again");
                }
                stats.down.store(false, Ordering::Relaxed);
                outage = t.outage_min;
            }
            Err(SinkError::Rejected(msg)) => {
                stats.rejected.fetch_add(1, Ordering::Relaxed);
                tracing::warn!("surreal mirror: {key} refused: {msg}");
            }
            Err(SinkError::Transient(msg)) => {
                stats.failed.fetch_add(1, Ordering::Relaxed);
                stats.down.store(true, Ordering::Relaxed);
                tracing::warn!(
                    "surreal mirror: {key} not written, trying again in {}s: {msg}",
                    outage.as_secs()
                );
                pending.insert(key);
                down_until = Some(Instant::now() + outage);
                outage = (outage * 2).min(t.outage_max);
            }
        }
    }
}

/// One key, tried up to `attempts` times. Ok(false): the row is gone.
async fn send(
    source: &dyn Source,
    sink: &dyn Sink,
    key: &Key,
    t: &Tuning,
    stats: &Stats,
) -> Result<bool, SinkError> {
    let Some(sql) = source.sql(key).map_err(SinkError::Rejected)? else {
        return Ok(false);
    };
    let mut pause = t.retry;
    for attempt in 1..=t.attempts.max(1) {
        match sink.run(&sql).await {
            Ok(()) => return Ok(true),
            Err(SinkError::Transient(e)) if attempt < t.attempts => {
                stats.retries.fetch_add(1, Ordering::Relaxed);
                tracing::debug!("surreal mirror: {key} try {attempt} failed: {e}");
                tokio::time::sleep(pause).await;
                pause *= 2;
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!("the last try returns")
}

// ---- tests -------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    #[test]
    fn datetime_literal() {
        assert_eq!(when(0), "<datetime>\"1970-01-01T00:00:00.000Z\"");
        assert_eq!(
            when(1_790_000_000_000),
            "<datetime>\"2026-09-21T14:13:20.000Z\""
        );
        assert_eq!(
            when(951_782_400_123),
            "<datetime>\"2000-02-29T00:00:00.123Z\""
        );
    }

    #[test]
    fn roles_map_like_the_copy_tool() {
        assert_eq!(role_of("owner", true), "owner");
        assert_eq!(role_of("admin", true), "staff");
        assert_eq!(role_of("staff", false), "staff");
        assert_eq!(role_of("customer", false), "member");
        assert_eq!(role_of("analyst", true), "staff");
        assert_eq!(role_of("fan", false), "member");
    }

    #[test]
    fn config_from_env() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert!(SurrealConfig::from_lookup(env(&[])).unwrap().is_none());
        let err = SurrealConfig::from_lookup(env(&[("SURREAL_NS", "talyon")])).unwrap_err();
        assert!(
            err.contains("SURREAL_URL") && err.contains("SURREAL_HUB_PASS"),
            "{err}"
        );
        let full: &[(&str, &str)] = &[
            ("SURREAL_URL", "wss://db.example.com/rpc"),
            ("SURREAL_NS", "talyon"),
            ("SURREAL_DB", "hub"),
            ("SURREAL_HUB_USER", "hub"),
            ("SURREAL_HUB_PASS", "sekrit-pass"),
        ];
        let c = SurrealConfig::from_lookup(env(full)).unwrap().unwrap();
        assert_eq!(c.url, "https://db.example.com");
        assert_eq!(c.reconcile, Duration::from_secs(900));
        assert!(!format!("{c:?}").contains("sekrit"));
        let root: &[(&str, &str)] = &[
            ("SURREAL_HTTP", "http://127.0.0.1:8000/"),
            ("SURREAL_NS", "n"),
            ("SURREAL_DB", "d"),
            ("SURREAL_HUB_USER", "root"),
            ("SURREAL_HUB_PASS", "x"),
        ];
        assert!(
            SurrealConfig::from_lookup(env(root))
                .unwrap_err()
                .contains("root")
        );
        assert!(http_base("https://u:p@db.example.com").is_err());
        assert_eq!(
            http_base("http://127.0.0.1:8000/").unwrap(),
            "http://127.0.0.1:8000"
        );
    }

    fn hub_db() -> Connection {
        let c = crate::db::open_in_memory().unwrap();
        crate::store::create_tenant(&c, "tmt", "Taylor \"Made\" Trades", "#3366FF").unwrap();
        c
    }

    #[test]
    fn brand_maps_with_its_parent() {
        let c = hub_db();
        let sql = sql_for(&c, &Key::Brand("tmt".into()), "").unwrap().unwrap();
        assert!(sql.starts_with("BEGIN;") && sql.ends_with("COMMIT;"));
        assert!(
            sql.contains("UPSERT brand:`talyon` MERGE { name: \"Talyon\", slug: \"talyon\""),
            "{sql}"
        );
        assert!(sql.contains("UPSERT brand:`tmt` MERGE { name: \"Taylor \\\"Made\\\" Trades\", slug: \"tmt\", colours: { primary: \"#3366FF\" }, status: \"active\", registration: \"open\", platform: false"), "{sql}");
        assert!(sql.contains("RELATE brand:`talyon`->parent_of->brand:`tmt` SET fee_share = 0dec"));
        let platform = sql_for(&c, &Key::Brand("talyon".into()), "")
            .unwrap()
            .unwrap();
        assert!(!platform.contains("parent_of") && platform.contains("platform: true"));
        let test = sql_for(&c, &Key::Brand("tmt".into()), "test-")
            .unwrap()
            .unwrap();
        assert!(
            test.contains("brand:`test-tmt`")
                && test.contains("name: \"TEST Taylor")
                && test.contains("brand:`test-talyon`->parent_of")
        );
        assert_eq!(sql_for(&c, &Key::Brand("nope".into()), "").unwrap(), None);
    }

    #[test]
    fn brand_switches_are_set_one_by_one() {
        let c = hub_db();
        let off = sql_for(&c, &Key::Brand("tmt".into()), "").unwrap().unwrap();
        assert!(off.contains("UPDATE brand:`tmt` SET switches.providers_can_share = false, switches.members_can_share = false, switches.live_streaming = false, switches.copy_markup = false, switches.tradingview_snapshots = false, switches.public_scripts = false, switches.journal = false, switches.live_calls = false, switches.hubs_and_events = false, switches.trader_profiles = false, switches.orderflow = false, switches.orderflow_gold_hub = false, switches.academy = false, switches.academy_risk_gate = false RETURN NONE;"), "{off}");
        let on = crate::store::Switches {
            providers_can_share: true,
            members_can_share: false,
            live_streaming: true,
            copy_markup: false,
            public_scripts: false,
            journal: true,
            hubs_and_events: true,
            ..Default::default()
        };
        crate::store::set_switches(&c, "tmt", &on).unwrap();
        crate::store::set_tradingview_snapshots(&c, "tmt", true).unwrap();
        let sql = sql_for(&c, &Key::Brand("tmt".into()), "").unwrap().unwrap();
        assert!(sql.contains("UPDATE brand:`tmt` SET switches.providers_can_share = true, switches.members_can_share = false, switches.live_streaming = true, switches.copy_markup = false, switches.tradingview_snapshots = true, switches.public_scripts = false, switches.journal = true, switches.live_calls = false, switches.hubs_and_events = true, switches.trader_profiles = false, switches.orderflow = false, switches.orderflow_gold_hub = false, switches.academy = false, switches.academy_risk_gate = false RETURN NONE;"), "{sql}");
        // can_resell is SurrealDB's own: never written from here.
        assert!(
            !sql.contains("can_resell") && !sql.contains("switches: {"),
            "{sql}"
        );
    }

    #[test]
    fn a_channel_policy_follows_the_offer_and_goes_with_it() {
        let c = hub_db();
        crate::store::put_channel(
            &c,
            &crate::store::Channel {
                id: -100,
                name: "VIP".into(),
                default_symbol: "XAUUSD".into(),
                dialect: serde_json::json!({}),
                enabled: true,
            },
        )
        .unwrap();
        crate::store::offer(&c, "tmt", -100, "grant", "").unwrap();
        let key = Key::ChannelPolicy("tmt".into(), -100);
        assert!(all_keys(&c).unwrap().contains(&key));
        let on = sql_for(&c, &key, "test-").unwrap().unwrap();
        assert!(on.contains("UPSERT channel_policy:`test-tmt_-100` CONTENT { brand: brand:`test-tmt`, channel_id: -100, trailing_allowed: true,"), "{on}");
        assert!(crate::store::set_trailing_allowed(&c, "tmt", -100, false).unwrap());
        assert!(
            sql_for(&c, &key, "")
                .unwrap()
                .unwrap()
                .contains("trailing_allowed: false")
        );
        crate::store::withdraw(&c, "tmt", -100).unwrap();
        assert_eq!(
            sql_for(&c, &key, "").unwrap().unwrap(),
            "BEGIN;
DELETE channel_policy:`tmt_-100` RETURN NONE;
COMMIT;"
        );
    }

    #[test]
    fn user_maps_without_secrets() {
        let c = hub_db();
        let id = crate::store::create_user(
            &c,
            "tmt",
            "Member@Example.Test",
            "Mem",
            "argon2-hash-must-not-leave",
            "customer",
        )
        .unwrap();
        c.execute(
            crate::storage::q(
                "UPDATE users SET totp_secret = x'deadbeef', totp_enabled = 1 WHERE id = ?1",
                "UPDATE users SET totp_secret = encoding::base64::decode('3q2+7w=='), totp_enabled = 1 WHERE id = type::record('users', $p1)",
            ),
            [id],
        )
        .unwrap();
        crate::store::add_account(&c, "tmt", id, 900001, "Vantage-Live", "Vantage", "real")
            .unwrap();
        crate::store::add_account(&c, "tmt", id, 900002, "", "Vantage", "real").unwrap();
        crate::members::remove(&c, "tmt", id).unwrap();
        let u = user_rec(&c, id, "").unwrap().unwrap();
        assert_eq!(
            (
                u.email.as_str(),
                u.role.as_str(),
                u.hub_role.as_str(),
                u.status.as_str()
            ),
            ("member@example.test", "member", "customer", "disabled")
        );
        let sql = user_sql(&u);
        assert!(sql.contains(&format!("UPSERT user SET brand = brand:`tmt`, email = \"member@example.test\", name = \"Mem\", role = \"member\", hub_role = \"customer\", hub_id = {id}, status = \"disabled\"")), "{sql}");
        assert!(sql.contains("WHERE brand = brand:`tmt` AND email = \"member@example.test\""));
        assert!(sql.contains("WHERE server = \"Vantage-Live\" AND login = 900001"));
        assert!(sql.contains("RELATE $u->uses->$a"));
        // The login-only account waits for its server.
        assert!(!sql.contains("900002"));
        for secret in ["argon2", "hash", "totp", "deadbeef", "password", "token"] {
            assert!(!sql.to_lowercase().contains(secret), "{secret} in {sql}");
        }
        assert_eq!(sql_for(&c, &Key::User(9999), "").unwrap(), None);
        assert!(
            sql.contains("status = \"disabled\", provider = false,"),
            "{sql}"
        );
        crate::store::set_user_provider(&c, "tmt", id, true).unwrap();
        assert!(user_sql(&user_rec(&c, id, "").unwrap().unwrap()).contains("provider = true,"));
    }

    #[test]
    fn keys_list_brands_first() {
        let c = hub_db();
        let id = crate::store::create_user(&c, "tmt", "a@b.io", "", "h", "owner").unwrap();
        assert_eq!(
            all_keys(&c).unwrap(),
            vec![
                Key::Brand("talyon".into()),
                Key::Brand("tmt".into()),
                Key::User(id)
            ]
        );
        assert!(Key::Brand("zz".into()) < Key::User(0));
    }

    // ---- the queue against a fake sink ----

    struct FakeSource(Vec<Key>);
    impl Source for FakeSource {
        fn sql(&self, key: &Key) -> Result<Option<String>, String> {
            Ok(match key {
                Key::User(0) => None,
                k => Some(k.to_string()),
            })
        }
        fn keys(&self) -> Result<Vec<Key>, String> {
            Ok(self.0.clone())
        }
    }

    /// Answers from a script (then Ok), recording every request.
    #[derive(Default)]
    struct FakeSink {
        script: Mutex<VecDeque<Result<(), SinkError>>>,
        seen: Mutex<Vec<String>>,
        down: AtomicBool,
    }
    #[async_trait]
    impl Sink for FakeSink {
        async fn run(&self, sql: &str) -> Result<(), SinkError> {
            self.seen.lock().unwrap().push(sql.to_string());
            if self.down.load(Ordering::Relaxed) {
                return Err(SinkError::Transient("connection refused".into()));
            }
            self.script.lock().unwrap().pop_front().unwrap_or(Ok(()))
        }
    }

    fn quick() -> Tuning {
        Tuning {
            queue: 4,
            attempts: 3,
            retry: Duration::from_millis(1),
            outage_min: Duration::from_millis(20),
            outage_max: Duration::from_millis(40),
            reconcile: Duration::from_secs(3600),
        }
    }

    async fn until(what: &str, f: impl Fn() -> bool) {
        for _ in 0..500 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("timed out waiting for {what}");
    }

    #[tokio::test]
    async fn off_until_started() {
        let m = Mirror::default();
        m.note(Key::User(1));
        m.resync();
        assert_eq!(
            m.stats(),
            StatsView {
                enabled: false,
                written: 0,
                retries: 0,
                failed: 0,
                rejected: 0,
                dropped: 0,
                resyncs: 0,
                pending: 0,
                down: false
            }
        );
    }

    #[tokio::test]
    async fn resyncs_at_start_then_follows_changes() {
        let sink = Arc::new(FakeSink::default());
        let m = Mirror::default();
        m.start(
            Arc::new(FakeSource(vec![
                Key::User(2),
                Key::Brand("b".into()),
                Key::User(0),
            ])),
            sink.clone(),
            quick(),
        )
        .unwrap();
        until("start-up resync", || m.stats().written == 2).await;
        // Brands first; user 0 is gone, so nothing is sent for it.
        assert_eq!(*sink.seen.lock().unwrap(), vec!["brand b", "user 2"]);
        m.note(Key::User(7));
        until("the change", || m.stats().written == 3).await;
        assert_eq!(sink.seen.lock().unwrap().last().unwrap(), "user 7");
        assert_eq!(m.stats().resyncs, 1);
    }

    #[tokio::test]
    async fn retries_a_blip_then_succeeds() {
        let sink = Arc::new(FakeSink::default());
        sink.script.lock().unwrap().extend([
            Err(SinkError::Transient("reset".into())),
            Err(SinkError::Transient("reset".into())),
        ]);
        let m = Mirror::default();
        m.start(
            Arc::new(FakeSource(vec![Key::User(1)])),
            sink.clone(),
            quick(),
        )
        .unwrap();
        until("the write", || m.stats().written == 1).await;
        let s = m.stats();
        assert_eq!((s.retries, s.failed, s.down), (2, 0, false));
        assert_eq!(sink.seen.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn an_outage_keeps_changes_and_sends_them_when_back() {
        let sink = Arc::new(FakeSink::default());
        sink.down.store(true, Ordering::Relaxed);
        let m = Mirror::default();
        m.start(Arc::new(FakeSource(vec![])), sink.clone(), quick())
            .unwrap();
        m.note(Key::User(1));
        m.note(Key::User(2));
        until("SurrealDB marked down", || m.stats().down).await;
        // While down, one key is tried per wait; the others wait with it.
        m.note(Key::User(3));
        until("a second try", || m.stats().failed >= 2).await;
        assert!(sink.seen.lock().unwrap().iter().all(|s| s == "user 1"));
        sink.down.store(false, Ordering::Relaxed);
        until("everything sent", || m.stats().written == 3).await;
        assert!(!m.stats().down);
        let seen = sink.seen.lock().unwrap();
        for k in ["user 1", "user 2", "user 3"] {
            assert!(seen.iter().any(|s| s == k), "{k} never sent");
        }
    }

    #[test]
    fn the_real_reason_is_named_not_the_knock_on() {
        let out: Vec<serde_json::Value> = serde_json::from_str(r#"[
            {"status":"OK","result":null},
            {"status":"ERR","result":"The query was not executed due to a failed transaction"},
            {"status":"ERR","result":"Found field 'switches.orderflow', but no such field exists for table 'brand'"}
        ]"#).unwrap();
        let (i, msg) = first_failure(&out).unwrap();
        assert_eq!(i, 2);
        assert!(msg.contains("no such field"));
        let only: Vec<serde_json::Value> = serde_json::from_str(r#"[{"status":"ERR","result":"The query was not executed due to a failed transaction"}]"#).unwrap();
        assert_eq!(first_failure(&only).unwrap().0, 0);
        assert!(first_failure(&out[..1]).is_none());
    }

    #[tokio::test]
    async fn a_refused_write_is_counted_not_retried() {
        let sink = Arc::new(FakeSink::default());
        sink.script
            .lock()
            .unwrap()
            .push_back(Err(SinkError::Rejected("statement 2: bad email".into())));
        let m = Mirror::default();
        m.start(
            Arc::new(FakeSource(vec![Key::User(1), Key::User(2)])),
            sink.clone(),
            quick(),
        )
        .unwrap();
        until("both handled", || {
            m.stats().written == 1 && m.stats().rejected == 1
        })
        .await;
        assert_eq!(*sink.seen.lock().unwrap(), vec!["user 1", "user 2"]);
        assert!(!m.stats().down);
    }

    #[tokio::test]
    async fn a_full_queue_drops_and_asks_for_a_resync() {
        // A sink that never answers holds the worker, so the queue fills.
        struct Stuck;
        #[async_trait]
        impl Sink for Stuck {
            async fn run(&self, _: &str) -> Result<(), SinkError> {
                std::future::pending().await
            }
        }
        let m = Mirror::default();
        m.start(
            Arc::new(FakeSource(vec![Key::User(1)])),
            Arc::new(Stuck),
            quick(),
        )
        .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        for i in 10..30 {
            m.note(Key::User(i)); // never blocks
        }
        let s = m.stats();
        assert!(s.dropped >= 15, "{s:?}");
        assert!(m.resync.load(Ordering::Relaxed));
    }
}
