//! Rows and the queries over them. Plain functions over a connection, so the
//! same code serves the API, the CLI and the tests.
//!
//! Every query over tenant-owned rows takes the tenant and filters on it; a
//! row id from another tenant reads as "not there". The only unscoped reads
//! are by user id for authentication (the token names the user) and the
//! platform's own tables (tenants, channels, events).

use crate::storage::{Connection, OptionalExtension, Row, params, q};
use serde::{Deserialize, Serialize};

use crate::caps::{self, Cap};
use crate::db::now_ms;

pub type Result<T> = crate::storage::Result<T>;

// ---- tenants ---------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Tenant {
    pub id: String,
    pub name: String,
    pub accent: String,
    pub status: String,
    pub registration: String,
    /// The master tenant: its roles may hold platform capabilities.
    pub platform: bool,
    pub has_logo: bool,
    /// Brand switch: TradingView snapshots posted with signals are fetched
    /// and shown to this brand's members. Off by default.
    pub tradingview_snapshots: bool,
    pub created_ms: i64,
    pub switches: Switches,
}

/// The brand owner's switches (SurrealDB `brand.switches`). All off by default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switches {
    /// Providers may share chart markup.
    pub providers_can_share: bool,
    /// Every member may share chart markup.
    pub members_can_share: bool,
    /// Shared charts marked live stream every change to their viewers.
    pub live_streaming: bool,
    /// Members may mirror a shared chart onto their own.
    pub copy_markup: bool,
    /// Scripts marked public may later be published beyond the brand. Only
    /// the flag for now: a public script is seen by the whole brand, as a
    /// brand one is (see scripts.rs).
    #[serde(default)]
    pub public_scripts: bool,
    /// Members keep a trade journal in the hub (journal.rs). Private to each member.
    #[serde(default)]
    pub journal: bool,
    /// Weekly live calls: the schedule, join links and reminders (live.rs).
    #[serde(default)]
    pub live_calls: bool,
    /// Physical hubs and events with RSVP (meetups.rs).
    #[serde(default)]
    pub hubs_and_events: bool,
    /// "Meet the traders": providers' profiles and learning paths (traders.rs).
    #[serde(default)]
    pub trader_profiles: bool,
    /// Order flow for BTC from public exchange feeds (orderflow.rs).
    #[serde(default)]
    pub orderflow: bool,
    /// Gold order flow from the brand's own licensed futures feed. Only a
    /// brand that holds its own exchange licence turns this on.
    #[serde(default)]
    pub orderflow_gold_hub: bool,
}

impl Tenant {
    pub fn active(&self) -> bool {
        self.status == "active"
    }
}

fn tenant_row(r: &Row) -> Result<Tenant> {
    Ok(Tenant {
        id: r.get("id")?,
        name: r.get("name")?,
        accent: r.get("accent")?,
        status: r.get("status")?,
        registration: r.get("registration")?,
        platform: r.get("platform")?,
        has_logo: r.get::<_, Option<String>>("logo_type")?.is_some(),
        tradingview_snapshots: r.get("tradingview_snapshots")?,
        created_ms: r.get("created_ms")?,
        switches: Switches {
            providers_can_share: r.get("providers_can_share")?,
            members_can_share: r.get("members_can_share")?,
            live_streaming: r.get("live_streaming")?,
            copy_markup: r.get("copy_markup")?,
            public_scripts: r.get("public_scripts")?,
            journal: r.get("journal")?,
            live_calls: r.get("live_calls")?,
            hubs_and_events: r.get("hubs_and_events")?,
            trader_profiles: r.get("trader_profiles")?,
            orderflow: r.get("orderflow")?,
            orderflow_gold_hub: r.get("orderflow_gold_hub")?,
        },
    })
}

const TENANT_COLS: &str = "id, name, accent, status, registration, platform, logo_type, tradingview_snapshots, created_ms,
    providers_can_share, members_can_share, live_streaming, copy_markup, public_scripts,
    journal, live_calls, hubs_and_events, trader_profiles, orderflow, orderflow_gold_hub";

pub fn valid_tenant_id(id: &str) -> bool {
    (2..=40).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

pub fn valid_accent(accent: &str) -> bool {
    accent.len() == 7
        && accent.starts_with('#')
        && accent[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// A new brand, with its built-in roles.
pub fn create_tenant(c: &Connection, id: &str, name: &str, accent: &str) -> Result<()> {
    c.execute(
        q(
            "INSERT INTO tenants (id, name, accent, created_ms) VALUES (?1, ?2, ?3, ?4)",
            "CREATE type::record('tenants', $p1) SET name = $p2, accent = $p3, created_ms = $p4",
        ),
        params![id, name, accent, now_ms()],
    )?;
    seed_roles(c, id, false)
}

/// A new brand under `parent` (a reseller's sub-brand), with its built-in roles.
pub fn create_child_tenant(
    c: &Connection,
    id: &str,
    name: &str,
    accent: &str,
    parent: &str,
) -> Result<()> {
    c.execute(
        q("INSERT INTO tenants (id, name, accent, created_ms, parent_id) VALUES (?1, ?2, ?3, ?4, ?5)",
          "CREATE type::record('tenants', $p1) SET name = $p2, accent = $p3, created_ms = $p4, parent_id = $p5"),
        params![id, name, accent, now_ms(), parent],
    )?;
    seed_roles(c, id, false)
}

/// The brand directly above `id`; None for the platform.
pub fn tenant_parent(c: &Connection, id: &str) -> Result<Option<String>> {
    Ok(c.query_row(
        q(
            "SELECT parent_id FROM tenants WHERE id = ?1",
            "SELECT VALUE parent_id FROM tenants WHERE id = type::record('tenants', $p1)",
        ),
        [id],
        |r| r.get(0),
    )
    .optional()?
    .flatten())
}

pub fn tenant(c: &Connection, id: &str) -> Result<Option<Tenant>> {
    c.query_row(
        q(
            format!("SELECT {TENANT_COLS} FROM tenants WHERE id = ?1"),
            format!("SELECT {TENANT_COLS} FROM tenants WHERE id = type::record('tenants', $p1)"),
        ),
        [id],
        tenant_row,
    )
    .optional()
}

pub fn platform_tenant(c: &Connection) -> Result<Tenant> {
    c.query_row(
        q(
            format!("SELECT {TENANT_COLS} FROM tenants WHERE platform = 1"),
            format!("SELECT {TENANT_COLS} FROM tenants WHERE platform = 1"),
        ),
        [],
        tenant_row,
    )
}

pub fn list_tenants(c: &Connection) -> Result<Vec<Tenant>> {
    let sql = format!("SELECT {TENANT_COLS} FROM tenants ORDER BY platform DESC, id");
    let mut st = c.prepare(q(sql.clone(), sql))?;
    let rows = st.query_map([], tenant_row)?;
    rows.collect()
}

pub fn update_tenant(
    c: &Connection,
    id: &str,
    name: Option<&str>,
    accent: Option<&str>,
    status: Option<&str>,
    registration: Option<&str>,
) -> Result<()> {
    if let Some(v) = name {
        c.execute(
            q(
                "UPDATE tenants SET name = ?1 WHERE id = ?2",
                "UPDATE tenants SET name = $p1 WHERE id = type::record('tenants', $p2)",
            ),
            params![v, id],
        )?;
    }
    if let Some(v) = accent {
        c.execute(
            q(
                "UPDATE tenants SET accent = ?1 WHERE id = ?2",
                "UPDATE tenants SET accent = $p1 WHERE id = type::record('tenants', $p2)",
            ),
            params![v, id],
        )?;
    }
    if let Some(v) = status {
        c.execute(
            q(
                "UPDATE tenants SET status = ?1 WHERE id = ?2",
                "UPDATE tenants SET status = $p1 WHERE id = type::record('tenants', $p2)",
            ),
            params![v, id],
        )?;
    }
    if let Some(v) = registration {
        c.execute(
            q(
                "UPDATE tenants SET registration = ?1 WHERE id = ?2",
                "UPDATE tenants SET registration = $p1 WHERE id = type::record('tenants', $p2)",
            ),
            params![v, id],
        )?;
    }
    Ok(())
}

pub fn set_switches(c: &Connection, id: &str, s: &Switches) -> Result<()> {
    c.execute(
        q("UPDATE tenants SET providers_can_share = ?1, members_can_share = ?2, live_streaming = ?3, copy_markup = ?4,
         public_scripts = ?5, journal = ?6, live_calls = ?7, hubs_and_events = ?8, trader_profiles = ?9,
         orderflow = ?10, orderflow_gold_hub = ?11 WHERE id = ?12",
          "UPDATE tenants SET providers_can_share = $p1, members_can_share = $p2, live_streaming = $p3, copy_markup = $p4,
         public_scripts = $p5, journal = $p6, live_calls = $p7, hubs_and_events = $p8, trader_profiles = $p9,
         orderflow = $p10, orderflow_gold_hub = $p11 WHERE id = type::record('tenants', $p12)"),
        params![s.providers_can_share, s.members_can_share, s.live_streaming, s.copy_markup, s.public_scripts,
                s.journal, s.live_calls, s.hubs_and_events, s.trader_profiles, s.orderflow, s.orderflow_gold_hub, id],
    )?;
    Ok(())
}

pub fn set_tradingview_snapshots(c: &Connection, id: &str, on: bool) -> Result<()> {
    c.execute(q("UPDATE tenants SET tradingview_snapshots = ?1 WHERE id = ?2", "UPDATE tenants SET tradingview_snapshots = $p1 WHERE id = type::record('tenants', $p2)"), params![on, id])?;
    Ok(())
}

pub fn set_logo(c: &Connection, id: &str, content_type: &str, bytes: &[u8]) -> Result<()> {
    c.execute(q("UPDATE tenants SET logo_type = ?1, logo = ?2 WHERE id = ?3", "UPDATE tenants SET logo_type = $p1, logo = $p2 WHERE id = type::record('tenants', $p3)"), params![content_type, bytes, id])?;
    Ok(())
}

pub fn logo(c: &Connection, id: &str) -> Result<Option<(String, Vec<u8>)>> {
    c.query_row(q("SELECT logo_type, logo FROM tenants WHERE id = ?1 AND logo IS NOT NULL", "SELECT VALUE [logo_type, logo] FROM tenants WHERE id = type::record('tenants', $p1) AND logo != NONE"), [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
}

// ---- roles -----------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct RoleRow {
    pub id: i64,
    pub tenant_id: String,
    pub key: String,
    pub name: String,
    pub builtin: bool,
    pub capabilities: Vec<Cap>,
}

impl RoleRow {
    pub fn is_owner(&self) -> bool {
        self.builtin && self.key == caps::OWNER
    }
}

fn caps_of_role(c: &Connection, role: i64) -> Result<Vec<Cap>> {
    let mut st = c.prepare(q(
        "SELECT cap FROM role_caps WHERE role_id = ?1",
        "SELECT VALUE cap FROM role_caps WHERE role_id = $p1",
    ))?;
    let names = st
        .query_map([role], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>>>()?;
    let mut caps: Vec<Cap> = names.iter().filter_map(|n| Cap::parse(n)).collect();
    caps.sort();
    Ok(caps)
}

fn role_from(c: &Connection, r: (i64, String, String, String, bool)) -> Result<RoleRow> {
    Ok(RoleRow {
        capabilities: caps_of_role(c, r.0)?,
        id: r.0,
        tenant_id: r.1,
        key: r.2,
        name: r.3,
        builtin: r.4,
    })
}

const ROLE_COLS: &str = "id, tenant_id, key, name, builtin";

fn role_tuple(r: &Row) -> Result<(i64, String, String, String, bool)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
}

pub fn role_by_key(c: &Connection, tenant: &str, key: &str) -> Result<Option<RoleRow>> {
    let t = c
        .query_row(
            q(
                format!("SELECT {ROLE_COLS} FROM roles WHERE tenant_id = ?1 AND key = ?2"),
                format!(
                    "SELECT VALUE [{ROLE_COLS}] FROM roles WHERE tenant_id = $p1 AND key = $p2"
                ),
            ),
            params![tenant, key],
            role_tuple,
        )
        .optional()?;
    t.map(|t| role_from(c, t)).transpose()
}

pub fn role_by_id(c: &Connection, id: i64) -> Result<Option<RoleRow>> {
    let t = c
        .query_row(
            q(
                format!("SELECT {ROLE_COLS} FROM roles WHERE id = ?1"),
                format!(
                    "SELECT VALUE [{ROLE_COLS}] FROM roles WHERE id = type::record('roles', $p1)"
                ),
            ),
            [id],
            role_tuple,
        )
        .optional()?;
    t.map(|t| role_from(c, t)).transpose()
}

pub fn roles_of(c: &Connection, tenant: &str) -> Result<Vec<RoleRow>> {
    let mut st = c.prepare(q(
        format!("SELECT {ROLE_COLS} FROM roles WHERE tenant_id = ?1 ORDER BY builtin DESC, id"),
        format!(
            "SELECT VALUE [{ROLE_COLS}] FROM roles WHERE tenant_id = $p1 ORDER BY builtin DESC, id"
        ),
    ))?;
    let rows = st
        .query_map([tenant], role_tuple)?
        .collect::<Result<Vec<_>>>()?;
    rows.into_iter().map(|t| role_from(c, t)).collect()
}

pub fn set_role_caps(c: &Connection, role: i64, caps: &[Cap]) -> Result<()> {
    c.execute(
        q(
            "DELETE FROM role_caps WHERE role_id = ?1",
            "DELETE role_caps WHERE role_id = $p1",
        ),
        [role],
    )?;
    for cap in caps {
        c.execute(
            q("INSERT OR IGNORE INTO role_caps (role_id, cap) VALUES (?1, ?2)", "IF count(SELECT VALUE id FROM role_caps WHERE role_id = $p1 AND cap = $p2) = 0 { CREATE role_caps SET role_id = $p1, cap = $p2 } ELSE { [] }"),
            params![role, cap.name()],
        )?;
    }
    Ok(())
}

pub fn create_role(
    c: &Connection,
    tenant: &str,
    key: &str,
    name: &str,
    caps: &[Cap],
    builtin: bool,
) -> Result<i64> {
    c.execute(
        q("INSERT INTO roles (tenant_id, key, name, builtin, created_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
          "CREATE type::record('roles', $id) SET tenant_id = $p1, key = $p2, name = $p3, builtin = $p4, created_ms = $p5")
        .new_id("roles"),
        params![tenant, key, name, builtin, now_ms()],
    )?;
    let id = c.last_insert_rowid();
    set_role_caps(c, id, caps)?;
    Ok(id)
}

pub fn rename_role(c: &Connection, id: i64, name: &str) -> Result<()> {
    c.execute(
        q(
            "UPDATE roles SET name = ?1 WHERE id = ?2",
            "UPDATE roles SET name = $p1 WHERE id = type::record('roles', $p2)",
        ),
        params![name, id],
    )?;
    Ok(())
}

pub fn delete_role(c: &Connection, id: i64) -> Result<()> {
    c.execute(
        q(
            "DELETE FROM roles WHERE id = ?1 AND builtin = 0",
            "DELETE roles WHERE id = type::record('roles', $p1) AND builtin = 0",
        ),
        [id],
    )?;
    Ok(())
}

pub fn users_with_role(c: &Connection, role: i64) -> Result<i64> {
    c.query_row(
        q(
            "SELECT COUNT(*) FROM users WHERE role_id = ?1",
            "RETURN count(SELECT VALUE id FROM users WHERE role_id = $p1)",
        ),
        [role],
        |r| r.get(0),
    )
}

fn seed_roles(c: &Connection, tenant: &str, platform: bool) -> Result<()> {
    for (key, name, caps) in caps::builtin(platform) {
        if role_by_key(c, tenant, key)?.is_none() {
            create_role(c, tenant, key, name, &caps, true)?;
        }
    }
    Ok(())
}

/// Every tenant has the built-in roles, and every owner role holds every
/// capability its tenant may hold (new capabilities reach owners on start).
/// Platform capabilities are removed from any role outside the platform
/// tenant. Idempotent.
pub fn ensure_builtin_roles(c: &Connection) -> Result<()> {
    for t in list_tenants(c)? {
        seed_roles(c, &t.id, t.platform)?;
        let owner = role_by_key(c, &t.id, caps::OWNER)?.expect("seeded");
        set_role_caps(c, owner.id, &caps::owner_caps(t.platform))?;
        // Sign-up gives anyone the customer role: it holds nothing.
        let customer = role_by_key(c, &t.id, caps::CUSTOMER)?.expect("seeded");
        set_role_caps(c, customer.id, &[])?;
        if !t.platform {
            for r in roles_of(c, &t.id)? {
                let kept: Vec<Cap> = r
                    .capabilities
                    .iter()
                    .copied()
                    .filter(|c| c.scope() == caps::Scope::Tenant)
                    .collect();
                if kept.len() != r.capabilities.len() {
                    set_role_caps(c, r.id, &kept)?;
                }
            }
        }
    }
    Ok(())
}

// ---- users -----------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub id: i64,
    pub tenant_id: String,
    pub email: String,
    pub name: String,
    /// The role's key: owner, admin, staff, customer, or a custom one.
    pub role: String,
    pub role_name: String,
    #[serde(skip)]
    pub role_id: i64,
    #[serde(skip)]
    pub role_builtin: bool,
    pub status: String,
    pub telegram: String,
    pub whatsapp: String,
    pub telegram_id: Option<i64>,
    /// "active", or "removed" by staff.
    pub member_status: String,
    /// Marks charts as a provider (see `charts::may_share`).
    pub provider: bool,
    pub created_ms: i64,
    /// Signed in with a one-time password from staff: must choose their own
    /// before anything else (`api::guard`).
    pub must_change_password: bool,
    #[serde(skip)]
    pub password_hash: String,
}

impl User {
    pub fn active(&self) -> bool {
        self.status == "active"
    }
    pub fn is_owner(&self) -> bool {
        self.role_builtin && self.role == caps::OWNER
    }
}

const USER_SELECT: &str =
    "SELECT u.id, u.tenant_id, u.email, u.name, r.key AS role, r.name AS role_name, u.role_id,
    r.builtin AS role_builtin, u.status, u.telegram, u.whatsapp, u.telegram_id, u.member_status,
    u.provider, u.created_ms, u.must_change_password, u.password_hash
    FROM users u JOIN roles r ON r.id = u.role_id";

/// The same in SurrealQL: the role read through the user's `role_id`.
const USER_SELECT_S: &str = "SELECT id, tenant_id, email, name, type::record('roles', role_id).key AS role,
    type::record('roles', role_id).name AS role_name, role_id, type::record('roles', role_id).builtin AS role_builtin,
    status, telegram, whatsapp, telegram_id, member_status, provider, created_ms, must_change_password, password_hash
    FROM users";

fn user_row(r: &Row) -> Result<User> {
    Ok(User {
        id: r.get("id")?,
        tenant_id: r.get("tenant_id")?,
        email: r.get("email")?,
        name: r.get("name")?,
        role: r.get("role")?,
        role_name: r.get("role_name")?,
        role_id: r.get("role_id")?,
        role_builtin: r.get("role_builtin")?,
        status: r.get("status")?,
        telegram: r.get("telegram")?,
        whatsapp: r.get("whatsapp")?,
        telegram_id: r.get("telegram_id")?,
        member_status: r.get("member_status")?,
        provider: r.get("provider")?,
        created_ms: r.get("created_ms")?,
        must_change_password: r.get("must_change_password")?,
        password_hash: r.get("password_hash")?,
    })
}

pub fn normalise_email(email: &str) -> Option<String> {
    let e = email.trim().to_lowercase();
    let ok = e.len() <= 254
        && e.split_once('@').is_some_and(|(a, d)| {
            !a.is_empty() && d.contains('.') && !d.starts_with('.') && !d.ends_with('.')
        })
        && !e.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then_some(e)
}

/// A user with the tenant's role `role_key`.
pub fn create_user(
    c: &Connection,
    tenant: &str,
    email: &str,
    name: &str,
    password_hash: &str,
    role_key: &str,
) -> Result<i64> {
    let role =
        role_by_key(c, tenant, role_key)?.ok_or(crate::storage::Error::QueryReturnedNoRows)?;
    c.execute(
        q("INSERT INTO users (tenant_id, email, name, password_hash, role_id, created_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
          "CREATE type::record('users', $id) SET tenant_id = $p1, email = $p2, name = $p3, password_hash = $p4, role_id = $p5, created_ms = $p6")
        .new_id("users"),
        params![tenant, email, name, password_hash, role.id, now_ms()],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn user_by_email(c: &Connection, tenant: &str, email: &str) -> Result<Option<User>> {
    // Emails compare without case, as SQLite's NOCASE column did.
    c.query_row(
        q(format!("{USER_SELECT} WHERE u.tenant_id = ?1 AND u.email = ?2 AND u.erased_ms IS NULL"),
          format!("{USER_SELECT_S} WHERE tenant_id = $p1 AND string::lowercase(email) = string::lowercase($p2) AND erased_ms = NONE")),
        params![tenant, email],
        user_row,
    )
    .optional()
}

/// All non-erased accounts matching `email` across tenants, ordered by id.
/// Used on the shared platform domain so members of any active brand can sign
/// in or reset their password from one address.
pub fn users_by_email(c: &Connection, email: &str) -> Result<Vec<User>> {
    let mut st = c.prepare(q(
        format!("{USER_SELECT} WHERE u.email = ?1 AND u.erased_ms IS NULL ORDER BY u.id"),
        format!("{USER_SELECT_S} WHERE string::lowercase(email) = string::lowercase($p1) AND erased_ms = NONE ORDER BY id"),
    ))?;
    let rows = st.query_map([email], user_row)?;
    rows.collect()
}

/// By id alone: authentication only (the signed token names the user).
pub fn user_by_id(c: &Connection, id: i64) -> Result<Option<User>> {
    c.query_row(
        q(
            format!("{USER_SELECT} WHERE u.id = ?1 AND u.erased_ms IS NULL"),
            format!("{USER_SELECT_S} WHERE id = type::record('users', $p1) AND erased_ms = NONE"),
        ),
        [id],
        user_row,
    )
    .optional()
}

pub fn user_in(c: &Connection, tenant: &str, id: i64) -> Result<Option<User>> {
    c.query_row(
        q(format!("{USER_SELECT} WHERE u.id = ?1 AND u.tenant_id = ?2 AND u.erased_ms IS NULL"),
          format!("{USER_SELECT_S} WHERE id = type::record('users', $p1) AND tenant_id = $p2 AND erased_ms = NONE")),
        params![id, tenant],
        user_row,
    )
    .optional()
}

/// A user's capabilities as they are now.
pub fn caps_of_user(c: &Connection, user: &User) -> Result<Vec<Cap>> {
    caps_of_role(c, user.role_id)
}

pub fn list_users(c: &Connection, tenant: &str, query: &str) -> Result<Vec<User>> {
    let like = format!("%{}%", query.trim());
    // SQLite's LIKE ignores ASCII case; `like` is `%query%`.
    let mut st = c.prepare(q(
        format!("{USER_SELECT} WHERE u.tenant_id = ?1 AND u.erased_ms IS NULL AND (u.email LIKE ?2 OR u.name LIKE ?2 OR u.telegram LIKE ?2) ORDER BY u.id LIMIT 500"),
        format!(
            "LET $q = string::lowercase(string::replace($p2, '%', ''));
             {USER_SELECT_S} WHERE tenant_id = $p1 AND erased_ms = NONE AND (string::contains(string::lowercase(email), $q)
               OR string::contains(string::lowercase(name), $q) OR string::contains(string::lowercase(telegram), $q)) ORDER BY id LIMIT 500"
        ),
    ))?;
    let rows = st.query_map(params![tenant, like], user_row)?;
    rows.collect()
}

/// Active owners of a tenant.
pub fn count_owners(c: &Connection, tenant: &str) -> Result<i64> {
    c.query_row(
        q("SELECT COUNT(*) FROM users u JOIN roles r ON r.id = u.role_id
         WHERE u.tenant_id = ?1 AND r.builtin = 1 AND r.key = 'owner' AND u.status = 'active'",
          "RETURN count(SELECT VALUE id FROM users WHERE tenant_id = $p1 AND status = 'active'
             AND type::record('roles', role_id).builtin = 1 AND type::record('roles', role_id).key = 'owner')"),
        [tenant],
        |r| r.get(0),
    )
}

pub fn set_user_fields(
    c: &Connection,
    tenant: &str,
    id: i64,
    name: Option<&str>,
    status: Option<&str>,
    telegram: Option<&str>,
) -> Result<()> {
    let set = |col: &str, v: &dyn crate::storage::ToSql| {
        c.execute(
            q(format!("UPDATE users SET {col} = ?1 WHERE id = ?2 AND tenant_id = ?3"), format!("UPDATE users SET {col} = $p1 WHERE id = type::record('users', $p2) AND tenant_id = $p3")),
            params![v, id, tenant],
        )
    };
    if let Some(v) = name {
        set("name", &v)?;
    }
    if let Some(v) = status {
        set("status", &v)?;
    }
    if let Some(v) = telegram {
        set("telegram", &v)?;
    }
    Ok(())
}

pub fn set_user_provider(c: &Connection, tenant: &str, id: i64, provider: bool) -> Result<()> {
    c.execute(q("UPDATE users SET provider = ?1 WHERE id = ?2 AND tenant_id = ?3", "UPDATE users SET provider = $p1 WHERE id = type::record('users', $p2) AND tenant_id = $p3"), params![provider, id, tenant])?;
    Ok(())
}

pub fn set_user_role(c: &Connection, tenant: &str, id: i64, role: i64) -> Result<()> {
    c.execute(q("UPDATE users SET role_id = ?1 WHERE id = ?2 AND tenant_id = ?3", "UPDATE users SET role_id = $p1 WHERE id = type::record('users', $p2) AND tenant_id = $p3"), params![role, id, tenant])?;
    Ok(())
}

/// The user's own new password: any one-time password is spent with it.
pub fn set_password(c: &Connection, id: i64, hash: &str) -> Result<()> {
    c.execute(
        q("UPDATE users SET password_hash = ?1, must_change_password = 0 WHERE id = ?2",
          "UPDATE users SET password_hash = $p1, must_change_password = 0 WHERE id = type::record('users', $p2)"),
        params![hash, id],
    )?;
    crate::access_tokens::delete_all(c, id)
}

/// A one-time password from staff: the user must replace it at their first sign-in.
pub fn require_password_change(c: &Connection, id: i64) -> Result<()> {
    c.execute(
        q(
            "UPDATE users SET must_change_password = 1 WHERE id = ?1",
            "UPDATE users SET must_change_password = 1 WHERE id = type::record('users', $p1)",
        ),
        params![id],
    )?;
    crate::social::disconnect_all(c, id)?;
    crate::access_tokens::delete_all(c, id)
}

// ---- refresh tokens --------------------------------------------------------

pub fn insert_refresh(
    c: &Connection,
    user: i64,
    family: &str,
    hash: &[u8],
    expires_ms: i64,
    device: &str,
) -> Result<()> {
    c.execute(
        q("INSERT INTO refresh_tokens (user_id, family, token_hash, expires_ms, device, created_ms) VALUES (?1,?2,?3,?4,?5,?6)",
          "CREATE type::record('refresh_tokens', $id) SET user_id = $p1, family = $p2, token_hash = $p3, expires_ms = $p4, device = $p5, created_ms = $p6")
        .new_id("refresh_tokens"),
        params![user, family, hash, expires_ms, device, now_ms()],
    )?;
    Ok(())
}

pub enum Refresh {
    /// Valid: rotate it. (user, family, device)
    Valid(i64, String, String),
    /// Seen before: the family has been revoked. (user, family)
    Reused(i64, String),
    Invalid,
}

/// Spend a refresh token. A token presented twice means two holders, so its
/// whole family is revoked and both must sign in again.
pub fn spend_refresh(c: &Connection, hash: &[u8]) -> Result<Refresh> {
    let row: Option<(i64, i64, String, i64, bool, bool, String)> = c
        .query_row(
            q("SELECT id, user_id, family, expires_ms, used, revoked, device FROM refresh_tokens WHERE token_hash = ?1",
              "SELECT VALUE [id, user_id, family, expires_ms, used, revoked, device] FROM refresh_tokens WHERE token_hash = $p1"),
            [hash],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()?;
    let Some((id, user, family, expires, used, revoked, device)) = row else {
        return Ok(Refresh::Invalid);
    };
    if used {
        revoke_family(c, &family)?;
        return Ok(Refresh::Reused(user, family));
    }
    if revoked || expires <= now_ms() {
        return Ok(Refresh::Invalid);
    }
    c.execute(
        q(
            "UPDATE refresh_tokens SET used = 1 WHERE id = ?1",
            "UPDATE refresh_tokens SET used = 1 WHERE id = type::record('refresh_tokens', $p1)",
        ),
        [id],
    )?;
    Ok(Refresh::Valid(user, family, device))
}

/// The (user, family) a refresh token belongs to, spent or not.
pub fn refresh_session(c: &Connection, hash: &[u8]) -> Result<Option<(i64, String)>> {
    c.query_row(
        q(
            "SELECT user_id, family FROM refresh_tokens WHERE token_hash = ?1",
            "SELECT VALUE [user_id, family] FROM refresh_tokens WHERE token_hash = $p1",
        ),
        [hash],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

/// Whether the session (refresh family) still has a live token.
pub fn session_live(c: &Connection, user: i64, family: &str, now_ms: i64) -> Result<bool> {
    c.query_row(
        q("SELECT EXISTS(SELECT 1 FROM refresh_tokens WHERE user_id=?1 AND family=?2 AND revoked=0 AND expires_ms>?3)",
          "RETURN count(SELECT VALUE id FROM refresh_tokens WHERE user_id = $p1 AND family = $p2 AND revoked = 0 AND expires_ms > $p3 LIMIT 1) > 0"),
        params![user, family, now_ms],
        |r| r.get(0),
    )
}

/// End one session. The push devices it registered go with it: a phone
/// that signed out is never woken with a signal again.
pub fn revoke_family(c: &Connection, family: &str) -> Result<()> {
    c.execute(
        q(
            "UPDATE refresh_tokens SET revoked = 1 WHERE family = ?1",
            "UPDATE refresh_tokens SET revoked = 1 WHERE family = $p1",
        ),
        [family],
    )?;
    c.execute(
        q(
            "DELETE FROM devices WHERE family = ?1",
            "DELETE devices WHERE family = $p1",
        ),
        [family],
    )?;
    Ok(())
}

pub fn family_live(c: &Connection, family: &str) -> Result<bool> {
    c.query_row(
        q(
            "SELECT COUNT(*) FROM refresh_tokens WHERE family = ?1 AND revoked = 0",
            "RETURN count(SELECT VALUE id FROM refresh_tokens WHERE family = $p1 AND revoked = 0)",
        ),
        [family],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n > 0)
}

/// End every session of a user and every access token, and forget all their push devices.
pub fn revoke_user_sessions(c: &Connection, user: i64) -> Result<()> {
    c.execute(
        q(
            "UPDATE refresh_tokens SET revoked = 1 WHERE user_id = ?1",
            "UPDATE refresh_tokens SET revoked = 1 WHERE user_id = $p1",
        ),
        [user],
    )?;
    c.execute(
        q(
            "DELETE FROM devices WHERE user_id = ?1",
            "DELETE devices WHERE user_id = $p1",
        ),
        [user],
    )?;
    crate::access_tokens::delete_all(c, user)
}

// ---- MT5 accounts ----------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Account {
    pub id: i64,
    pub tenant_id: String,
    pub user_id: i64,
    pub login: i64,
    pub server: String,
    pub broker: String,
    pub mode: String,
    pub created_ms: i64,
}

fn account_row(r: &Row) -> Result<Account> {
    Ok(Account {
        id: r.get("id")?,
        tenant_id: r.get("tenant_id")?,
        user_id: r.get("user_id")?,
        login: r.get("login")?,
        server: r.get("server")?,
        broker: r.get("broker")?,
        mode: r.get("mode")?,
        created_ms: r.get("created_ms")?,
    })
}

pub fn add_account(
    c: &Connection,
    tenant: &str,
    user: i64,
    login: i64,
    server: &str,
    broker: &str,
    mode: &str,
) -> Result<i64> {
    let n = c.execute(
        q("INSERT INTO mt5_accounts (tenant_id, user_id, login, server, broker, mode, created_ms)
         SELECT ?1, id, ?3, ?4, ?5, ?6, ?7 FROM users WHERE id = ?2 AND tenant_id = ?1",
          "IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $p2) AND tenant_id = $p1) > 0 {
               CREATE type::record('mt5_accounts', $id) SET tenant_id = $p1, user_id = $p2, login = $p3, server = $p4, broker = $p5, mode = $p6, created_ms = $p7
           } ELSE { [] }")
        .new_id("mt5_accounts"),
        params![tenant, user, login, server, broker, mode, now_ms()],
    )?;
    if n == 0 {
        // The user is not in this tenant.
        return Err(crate::storage::Error::QueryReturnedNoRows);
    }
    Ok(c.last_insert_rowid())
}

pub fn account_in(c: &Connection, tenant: &str, id: i64) -> Result<Option<Account>> {
    c.query_row(
        q("SELECT * FROM mt5_accounts WHERE id = ?1 AND tenant_id = ?2", "SELECT * FROM mt5_accounts WHERE id = type::record('mt5_accounts', $p1) AND tenant_id = $p2"),
        params![id, tenant],
        account_row,
    )
    .optional()
}

pub fn accounts_of(c: &Connection, user: i64) -> Result<Vec<Account>> {
    let mut st = c.prepare(q(
        "SELECT * FROM mt5_accounts WHERE user_id = ?1 ORDER BY id",
        "SELECT * FROM mt5_accounts WHERE user_id = $p1 ORDER BY id",
    ))?;
    let rows = st.query_map([user], account_row)?;
    rows.collect()
}

pub fn list_accounts(c: &Connection, tenant: &str) -> Result<Vec<Account>> {
    let mut st = c.prepare(q(
        "SELECT * FROM mt5_accounts WHERE tenant_id = ?1 ORDER BY id LIMIT 2000",
        "SELECT * FROM mt5_accounts WHERE tenant_id = $p1 ORDER BY id LIMIT 2000",
    ))?;
    let rows = st.query_map(params![tenant], account_row)?;
    rows.collect()
}

pub fn delete_account(c: &Connection, tenant: &str, id: i64) -> Result<()> {
    c.execute(
        q(
            "DELETE FROM mt5_accounts WHERE id = ?1 AND tenant_id = ?2",
            "DELETE mt5_accounts WHERE id = type::record('mt5_accounts', $p1) AND tenant_id = $p2",
        ),
        params![id, tenant],
    )?;
    Ok(())
}

pub fn accounts_with_login(c: &Connection, tenant: &str, login: i64) -> Result<Vec<Account>> {
    let mut st = c.prepare(q(
        "SELECT * FROM mt5_accounts WHERE tenant_id = ?1 AND login = ?2",
        "SELECT * FROM mt5_accounts WHERE tenant_id = $p1 AND login = $p2 ORDER BY id",
    ))?;
    let rows = st.query_map(params![tenant, login], account_row)?;
    rows.collect()
}

// ---- channels (the platform's) and what each tenant is offered -------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Channel {
    pub id: i64,
    pub name: String,
    pub default_symbol: String,
    /// gd-core's `Dialect` as JSON, passed to the reader unchanged.
    pub dialect: serde_json::Value,
    pub enabled: bool,
}

fn channel_row(r: &Row) -> Result<Channel> {
    let dialect: String = r.get("dialect")?;
    Ok(Channel {
        id: r.get("id")?,
        name: r.get("name")?,
        default_symbol: r.get("default_symbol")?,
        dialect: serde_json::from_str(&dialect).unwrap_or(serde_json::json!({})),
        enabled: r.get("enabled")?,
    })
}

pub fn channel(c: &Connection, id: i64) -> Result<Option<Channel>> {
    c.query_row(
        q(
            "SELECT * FROM channels WHERE id = ?1",
            "SELECT * FROM channels WHERE id = type::record('channels', $p1)",
        ),
        [id],
        channel_row,
    )
    .optional()
}

/// Every channel the platform carries, leaving out the ones it removed.
pub fn list_channels(c: &Connection) -> Result<Vec<Channel>> {
    Ok(list_channel_listings(c)?
        .into_iter()
        .map(|l| l.channel)
        .collect())
}

/// A channel as the platform's list shows it: a forum topic says which group
/// and topic it is (gd-core `signals::topics`), with the topic's title.
#[derive(Debug, Clone, Serialize)]
pub struct ChannelListing {
    #[serde(flatten)]
    pub channel: Channel,
    /// The forum group a topic belongs to; none for any other channel.
    pub parent_id: Option<i64>,
    pub topic_id: Option<i64>,
    /// The topic's title as Telegram gives it; empty when unknown or no topic.
    pub topic: String,
}

pub fn list_channel_listings(c: &Connection) -> Result<Vec<ChannelListing>> {
    let mut st = c.prepare(q(
        "SELECT * FROM channels WHERE removed_ms = 0 ORDER BY name, id",
        "SELECT * FROM channels WHERE (removed_ms ?? 0) = 0 ORDER BY name, id",
    ))?;
    let rows = st.query_map([], |r| {
        let channel = channel_row(r)?;
        let topic: Option<String> = r.get("topic")?;
        let (parent, topic_id) = talyon_core::signals::topics::split(channel.id);
        Ok(ChannelListing {
            parent_id: topic_id.map(|_| parent),
            topic_id,
            topic: topic.unwrap_or_default(),
            channel,
        })
    })?;
    rows.collect()
}

/// Whether the platform removed this channel (see `remove_channel`).
pub fn channel_removed(c: &Connection, id: i64) -> Result<bool> {
    let removed = c
        .query_row(
            q(
                "SELECT removed_ms FROM channels WHERE id = ?1",
                "SELECT removed_ms FROM channels WHERE id = type::record('channels', $p1)",
            ),
            [id],
            |r| r.get::<_, Option<i64>>("removed_ms"),
        )
        .optional()?;
    Ok(removed.flatten().unwrap_or(0) > 0)
}

/// Remove a channel the platform no longer carries: switched off and listed
/// nowhere, its posts, offers and grants kept as they were. Posting again
/// does not bring it back (`note_channel` leaves an existing row alone, and
/// the ingest ignores a removed channel). False when there is no such
/// channel or it was already removed.
pub fn remove_channel(c: &Connection, id: i64) -> Result<bool> {
    if channel(c, id)?.is_none() || channel_removed(c, id)? {
        return Ok(false);
    }
    c.execute(
        q(
            "UPDATE channels SET removed_ms = ?2, enabled = 0 WHERE id = ?1",
            "UPDATE type::record('channels', $p1) SET removed_ms = $p2, enabled = 0",
        ),
        params![id, now_ms()],
    )?;
    Ok(true)
}

/// A forum topic posting under `key` (gd-core `signals::topics`): recorded,
/// the first time, as a channel of its own beside its group, switched off,
/// read as its group is, and named "<title> — <group>" ("Topic N — <group>"
/// until the title is known). Its group's own row is from then on the
/// group's General. A title arriving later names a topic still unnamed.
pub fn note_topic_channel(
    c: &Connection,
    key: i64,
    title: Option<&str>,
    group_name: &str,
) -> Result<()> {
    use talyon_core::signals::topics;
    let (parent, Some(topic_id)) = topics::split(key) else {
        return Ok(());
    };
    let title = title.map(str::trim).filter(|t| !t.is_empty());
    let group = channel(c, parent)?;
    let base = group
        .as_ref()
        .map(|g| g.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| group_name.to_string());
    let base = base.strip_prefix("General — ").unwrap_or(&base).to_string();
    match channel(c, key)? {
        None => {
            let (default_symbol, dialect) = group
                .as_ref()
                .map(|g| (g.default_symbol.clone(), g.dialect.clone()))
                .unwrap_or_else(|| ("XAUUSD".into(), serde_json::json!({})));
            c.execute(
                q("INSERT OR IGNORE INTO channels (id, name, default_symbol, dialect, enabled, created_ms, topic) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
                  "IF !record::exists(type::record('channels', $p1)) { CREATE type::record('channels', $p1) SET name = $p2, default_symbol = $p3, dialect = $p4, enabled = 0, created_ms = $p5, topic = $p6 } ELSE { [] }"),
                params![key, topics::topic_name(title, topic_id, &base), default_symbol, dialect.to_string(), now_ms(), title.unwrap_or("")],
            )?;
            if group.is_some_and(|g| !g.name.starts_with("General — ")) {
                c.execute(
                    q(
                        "UPDATE channels SET name = ?2 WHERE id = ?1",
                        "UPDATE type::record('channels', $p1) SET name = $p2",
                    ),
                    params![parent, topics::general_name(&base)],
                )?;
            }
        }
        Some(row) => {
            if let Some(title) = title {
                if topics::is_placeholder_name(&row.name, topic_id) {
                    c.execute(
                        q(
                            "UPDATE channels SET name = ?2 WHERE id = ?1",
                            "UPDATE type::record('channels', $p1) SET name = $p2",
                        ),
                        params![key, topics::topic_name(Some(title), topic_id, &base)],
                    )?;
                }
                c.execute(q("UPDATE channels SET topic = ?2 WHERE id = ?1 AND topic = ''",
                    "UPDATE type::record('channels', $p1) SET topic = $p2 WHERE (topic ?? '') = ''"), params![key, title])?;
            }
        }
    }
    Ok(())
}

pub fn put_channel(c: &Connection, ch: &Channel) -> Result<()> {
    c.execute(
        q("INSERT INTO channels (id, name, default_symbol, dialect, enabled, created_ms) VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, default_symbol = excluded.default_symbol,
         dialect = excluded.dialect, enabled = excluded.enabled",
          "UPSERT type::record('channels', $p1) SET name = $p2, default_symbol = $p3, dialect = $p4, enabled = $p5, created_ms = created_ms ?? $p6"),
        params![ch.id, ch.name, ch.default_symbol, ch.dialect.to_string(), ch.enabled, now_ms()],
    )?;
    Ok(())
}

/// The owners' channel for the desk's own health, on and offered to no brand,
/// so only holders of `channels.manage` receive it.
pub fn ensure_status_channel(c: &Connection) -> Result<()> {
    c.execute(
        q("INSERT OR IGNORE INTO channels (id, name, enabled, created_ms) VALUES (?1, ?2, 1, ?3)",
          "IF !record::exists(type::record('channels', $p1)) { CREATE type::record('channels', $p1) SET name = $p2, enabled = 1, created_ms = $p3 } ELSE { [] }"),
        params![crate::ops::STATUS_CHANNEL, crate::ops::STATUS_CHANNEL_NAME, now_ms()],
    )?;
    Ok(())
}

/// Delete a channel the hub no longer carries, with everything posted on it:
/// who it was offered and granted to, its posts, their outcomes and images.
/// Each table explicitly, as SurrealDB has no cascades. Running it again
/// finds nothing and changes nothing. Returns (channels, posts) deleted.
pub fn retire_channel(c: &Connection, id: i64) -> Result<(usize, usize)> {
    c.execute(
        q("DELETE FROM event_snapshots WHERE event_id IN (SELECT id FROM events WHERE channel_id = ?1)",
          "DELETE event_snapshots WHERE event_id IN (SELECT VALUE record::id(id) FROM events WHERE channel_id = $p1)"),
        [id],
    )?;
    c.execute(
        q(
            "DELETE FROM call_outcomes WHERE channel_id = ?1",
            "DELETE call_outcomes WHERE channel_id = $p1",
        ),
        [id],
    )?;
    let posts = c.execute(
        q(
            "DELETE FROM events WHERE channel_id = ?1",
            "DELETE events WHERE channel_id = $p1 RETURN BEFORE",
        ),
        [id],
    )?;
    c.execute(
        q(
            "DELETE FROM grants WHERE channel_id = ?1",
            "DELETE grants WHERE channel_id = $p1",
        ),
        [id],
    )?;
    c.execute(
        q(
            "DELETE FROM tenant_channels WHERE channel_id = ?1",
            "DELETE tenant_channels WHERE channel_id = $p1",
        ),
        [id],
    )?;
    let channels = c.execute(
        q(
            "DELETE FROM channels WHERE id = ?1",
            "DELETE channels WHERE id = type::record('channels', $p1) RETURN BEFORE",
        ),
        [id],
    )?;
    Ok((channels, posts))
}

/// A channel first seen on the wire: recorded, switched off, for the platform to name.
pub fn note_channel(c: &Connection, id: i64, name: &str) -> Result<()> {
    c.execute(
        q("INSERT OR IGNORE INTO channels (id, name, created_ms) VALUES (?1, ?2, ?3)",
          "IF !record::exists(type::record('channels', $p1)) { CREATE type::record('channels', $p1) SET name = $p2, created_ms = $p3 } ELSE { [] }"),
        params![id, name, now_ms()],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct Offer {
    pub channel_id: i64,
    /// What this tenant's customers see: the tenant's label, or the channel's name.
    pub name: String,
    pub label: String,
    /// Always "grant": only customers granted it. Kept for older apps. The
    /// old "ib" access (every IB-verified customer) was removed; an offer
    /// still stored with it reads as "grant", the most restrictive mode.
    pub access: String,
    pub default_symbol: String,
    /// The platform has the channel switched on.
    pub live: bool,
    /// The brand lets members' phones trail stops on this channel's trades.
    pub trailing_allowed: bool,
}

pub fn offer(c: &Connection, tenant: &str, channel: i64, access: &str, label: &str) -> Result<()> {
    c.execute(
        q("INSERT INTO tenant_channels (tenant_id, channel_id, access, label, created_ms) VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT (tenant_id, channel_id) DO UPDATE SET access = excluded.access, label = excluded.label",
          "LET $r = (SELECT VALUE id FROM tenant_channels WHERE tenant_id = $p1 AND channel_id = $p2)[0];
           IF $r = NONE { CREATE tenant_channels SET tenant_id = $p1, channel_id = $p2, access = $p3, label = $p4, created_ms = created_ms ?? $p5 } ELSE { UPDATE $r SET tenant_id = $p1, channel_id = $p2, access = $p3, label = $p4, created_ms = created_ms ?? $p5 }"),
        params![tenant, channel, access, label, now_ms()],
    )?;
    Ok(())
}

/// Stop offering a channel to a tenant; the tenant's grants for it go too.
pub fn withdraw(c: &Connection, tenant: &str, channel: i64) -> Result<bool> {
    c.execute(
        q("DELETE FROM grants WHERE channel_id = ?1 AND user_id IN (SELECT id FROM users WHERE tenant_id = ?2)",
          "DELETE grants WHERE channel_id = $p1 AND user_id IN (SELECT VALUE record::id(id) FROM users WHERE tenant_id = $p2)"),
        params![channel, tenant],
    )?;
    Ok(c.execute(
        q(
            "DELETE FROM tenant_channels WHERE tenant_id = ?1 AND channel_id = ?2",
            "DELETE tenant_channels WHERE tenant_id = $p1 AND channel_id = $p2 RETURN BEFORE",
        ),
        params![tenant, channel],
    )? > 0)
}

pub fn offers(c: &Connection, tenant: &str) -> Result<Vec<Offer>> {
    let mut st = c.prepare(
        q("SELECT tc.channel_id, ch.name, tc.label, tc.access, ch.default_symbol, ch.enabled, tc.trailing_allowed
         FROM tenant_channels tc JOIN channels ch ON ch.id = tc.channel_id
         WHERE tc.tenant_id = ?1 AND ch.removed_ms = 0 ORDER BY ch.name, ch.id",
          "SELECT VALUE [channel_id, ch_name, label, access, ch_symbol, ch_enabled, trailing_allowed] FROM (
             SELECT channel_id, label, access, trailing_allowed, type::record('channels', channel_id).name AS ch_name,
               type::record('channels', channel_id).default_symbol AS ch_symbol, type::record('channels', channel_id).enabled AS ch_enabled
             FROM tenant_channels WHERE tenant_id = $p1 AND (type::record('channels', channel_id).removed_ms ?? 0) = 0) ORDER BY ch_name, channel_id"),
    )?;
    let rows = st.query_map([tenant], |r| {
        let name: String = r.get(1)?;
        let label: String = r.get(2)?;
        Ok(Offer {
            channel_id: r.get(0)?,
            name: crate::db::channel_name_for(tenant, &label, &name),
            label,
            access: grant_only(r.get(3)?),
            default_symbol: r.get(4)?,
            live: r.get(5)?,
            trailing_allowed: r.get(6)?,
        })
    })?;
    rows.collect()
}

/// Every offer is grant-only now; any stored access ("grant", the old "ib",
/// anything unknown) reads as "grant".
fn grant_only(_stored: String) -> String {
    "grant".into()
}

pub fn offer_of(c: &Connection, tenant: &str, channel: i64) -> Result<Option<Offer>> {
    Ok(offers(c, tenant)?
        .into_iter()
        .find(|o| o.channel_id == channel))
}

/// Allow or forbid trailing stops on a channel this tenant is offered.
/// False when the channel is not offered to it.
pub fn set_trailing_allowed(
    c: &Connection,
    tenant: &str,
    channel: i64,
    allowed: bool,
) -> Result<bool> {
    Ok(c.execute(
        q("UPDATE tenant_channels SET trailing_allowed = ?3 WHERE tenant_id = ?1 AND channel_id = ?2",
          "UPDATE tenant_channels SET trailing_allowed = $p3 WHERE tenant_id = $p1 AND channel_id = $p2"),
        params![tenant, channel, allowed],
    )? > 0)
}

/// Which tenants call a channel what, for white-labelling an event.
pub fn labels(c: &Connection, channel: i64) -> Result<std::collections::HashMap<String, String>> {
    let mut st = c.prepare(q(
        "SELECT tenant_id, label FROM tenant_channels WHERE channel_id = ?1 AND label != ''",
        "SELECT VALUE [tenant_id, label] FROM tenant_channels WHERE channel_id = $p1 AND label != ''",
    ))?;
    let rows = st.query_map([channel], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

pub fn set_grant(c: &Connection, user: i64, channel: i64, allow: bool) -> Result<()> {
    c.execute(
        q("INSERT INTO grants (user_id, channel_id, allow, created_ms) VALUES (?1,?2,?3,?4)
         ON CONFLICT (user_id, channel_id) DO UPDATE SET allow = excluded.allow",
          "LET $r = (SELECT VALUE id FROM grants WHERE user_id = $p1 AND channel_id = $p2)[0];
           IF $r = NONE { CREATE grants SET user_id = $p1, channel_id = $p2, allow = $p3, created_ms = created_ms ?? $p4 } ELSE { UPDATE $r SET user_id = $p1, channel_id = $p2, allow = $p3, created_ms = created_ms ?? $p4 }"),
        params![user, channel, allow, now_ms()],
    )?;
    Ok(())
}

pub fn remove_grant(c: &Connection, user: i64, channel: i64) -> Result<()> {
    c.execute(
        q(
            "DELETE FROM grants WHERE user_id = ?1 AND channel_id = ?2",
            "DELETE grants WHERE user_id = $p1 AND channel_id = $p2",
        ),
        params![user, channel],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct Grant {
    pub channel_id: i64,
    pub allow: bool,
}

pub fn grants_of(c: &Connection, user: i64) -> Result<Vec<Grant>> {
    let mut st = c.prepare(q(
        "SELECT channel_id, allow FROM grants WHERE user_id = ?1 ORDER BY channel_id",
        "SELECT VALUE [channel_id, allow] FROM grants WHERE user_id = $p1 ORDER BY channel_id",
    ))?;
    let rows = st.query_map([user], |r| {
        Ok(Grant {
            channel_id: r.get(0)?,
            allow: r.get(1)?,
        })
    })?;
    rows.collect()
}

// ---- events ----------------------------------------------------------------

pub fn last_event_for(c: &Connection, channel: i64, message: i64) -> Result<Option<Vec<u8>>> {
    c.query_row(
        q("SELECT text_hash FROM events WHERE channel_id = ?1 AND message_id = ?2 ORDER BY id DESC LIMIT 1",
          "SELECT VALUE text_hash FROM events WHERE channel_id = $p1 AND message_id = $p2 ORDER BY id DESC LIMIT 1"),
        params![channel, message],
        |r| r.get(0),
    )
    .optional()
}

#[allow(clippy::too_many_arguments)]
pub fn insert_event(
    c: &Connection,
    channel: i64,
    message: i64,
    edited: bool,
    text_hash: &[u8],
    kind: &str,
    body: &str,
    received_ms: i64,
) -> Result<i64> {
    c.execute(
        q("INSERT INTO events (channel_id, message_id, edited, text_hash, kind, body, received_ms) VALUES (?1,?2,?3,?4,?5,?6,?7)",
          "CREATE type::record('events', $id) SET channel_id = $p1, message_id = $p2, edited = $p3, text_hash = $p4, kind = $p5, body = $p6, received_ms = $p7")
        .new_id("events"),
        params![channel, message, edited, text_hash, kind, body, received_ms],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn set_event_body(c: &Connection, id: i64, body: &str) -> Result<()> {
    c.execute(
        q(
            "UPDATE events SET body = ?1 WHERE id = ?2",
            "UPDATE events SET body = $p1 WHERE id = type::record('events', $p2)",
        ),
        params![body, id],
    )?;
    Ok(())
}

/// Events after `since` on the given channels, oldest first. (id, channel, body)
pub fn events_since(
    c: &Connection,
    since: i64,
    channels: &[i64],
    limit: usize,
) -> Result<Vec<(i64, i64, String)>> {
    if channels.is_empty() {
        return Ok(Vec::new());
    }
    let list = channels
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    // `list` is integers we formatted ourselves, not user text.
    let sql = format!(
        "SELECT id, channel_id, body FROM events WHERE id > ?1 AND kind != 'none' AND channel_id IN ({list}) ORDER BY id LIMIT ?2"
    );
    let surql = format!(
        "SELECT VALUE [id, channel_id, body] FROM events WHERE id > type::record('events', $p1) AND kind != 'none' AND channel_id IN [{list}] ORDER BY id LIMIT $p2"
    );
    let mut st = c.prepare(q(sql, surql))?;
    let rows = st.query_map(params![since, limit as i64], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    rows.collect()
}

/// One stored event's body.
pub fn event_body(c: &Connection, id: i64) -> Result<Option<String>> {
    c.query_row(
        q(
            "SELECT body FROM events WHERE id = ?1",
            "SELECT VALUE body FROM events WHERE id = type::record('events', $p1)",
        ),
        [id],
        |r| r.get(0),
    )
    .optional()
}

/// Newest first: the events before `before` (every event when it is None),
/// for a history page. Same filter as [`events_since`].
pub fn events_before(
    c: &Connection,
    before: Option<i64>,
    channels: &[i64],
    limit: usize,
) -> Result<Vec<(i64, i64, String)>> {
    if channels.is_empty() {
        return Ok(Vec::new());
    }
    let list = channels
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    // `list` is integers we formatted ourselves, not user text.
    let sql = format!(
        "SELECT id, channel_id, body FROM events WHERE id < ?1 AND kind != 'none' AND channel_id IN ({list}) ORDER BY id DESC LIMIT ?2"
    );
    let surql = format!(
        "SELECT VALUE [id, channel_id, body] FROM events WHERE id < type::record('events', $p1) AND kind != 'none' AND channel_id IN [{list}] ORDER BY id DESC LIMIT $p2"
    );
    let mut st = c.prepare(q(sql, surql))?;
    let rows = st.query_map(params![before.unwrap_or(i64::MAX), limit as i64], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    rows.collect()
}

pub fn latest_event_id(c: &Connection) -> Result<i64> {
    c.query_row(
        q(
            "SELECT COALESCE(MAX(id), 0) FROM events",
            "RETURN (SELECT VALUE id FROM events ORDER BY id DESC LIMIT 1)[0] ?? 0",
        ),
        [],
        |r| r.get(0),
    )
}

// ---- devices ---------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Device {
    pub id: i64,
    pub tenant_id: String,
    pub user_id: i64,
    pub kind: String,
    #[serde(skip)]
    pub address: String,
    #[serde(skip)]
    pub p256dh: String,
    #[serde(skip)]
    pub auth: String,
    pub created_ms: i64,
}

fn device_row(r: &Row) -> Result<Device> {
    Ok(Device {
        id: r.get("id")?,
        tenant_id: r.get("tenant_id")?,
        user_id: r.get("user_id")?,
        kind: r.get("kind")?,
        address: r.get("address")?,
        p256dh: r.get("p256dh")?,
        auth: r.get("auth")?,
        created_ms: r.get("created_ms")?,
    })
}

/// A device address belongs to whoever in its brand registered it last, and
/// to the session (refresh family) that registered it: it is woken only while
/// that session lasts. An address held in another brand is never moved: that
/// is a conflict.
#[allow(clippy::too_many_arguments)]
pub fn put_device(
    c: &Connection,
    tenant: &str,
    user: i64,
    family: &str,
    kind: &str,
    address: &str,
    p256dh: &str,
    auth: &str,
) -> Result<i64> {
    let n = c.execute(
        q("INSERT INTO devices (tenant_id, user_id, family, kind, address, p256dh, auth, created_ms) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT (kind, address) DO UPDATE SET user_id = excluded.user_id, family = excluded.family,
         p256dh = excluded.p256dh, auth = excluded.auth
         WHERE devices.tenant_id = excluded.tenant_id",
          "LET $d = (SELECT id, tenant_id FROM devices WHERE kind = $p4 AND address = $p5)[0];
           IF $d = NONE {
               CREATE type::record('devices', $id) SET tenant_id = $p1, user_id = $p2, family = $p3, kind = $p4, address = $p5, p256dh = $p6, auth = $p7, created_ms = $p8
           } ELSE IF $d.tenant_id = $p1 {
               UPDATE $d.id SET user_id = $p2, family = $p3, p256dh = $p6, auth = $p7
           } ELSE { [] }")
        .new_id("devices"),
        params![tenant, user, family, kind, address, p256dh, auth, now_ms()],
    )?;
    if n == 0 {
        return Err(crate::storage::Error::Constraint(
            "device registered in another brand".into(),
        ));
    }
    c.query_row(
        q(
            "SELECT id FROM devices WHERE kind = ?1 AND address = ?2",
            "SELECT VALUE id FROM devices WHERE kind = $p1 AND address = $p2",
        ),
        params![kind, address],
        |r| r.get(0),
    )
}

pub fn devices_of(c: &Connection, user: i64) -> Result<Vec<Device>> {
    let mut st = c.prepare(q(
        "SELECT * FROM devices WHERE user_id = ?1 ORDER BY id",
        "SELECT * FROM devices WHERE user_id = $p1 ORDER BY id",
    ))?;
    let rows = st.query_map([user], device_row)?;
    rows.collect()
}

/// The devices of `user` that may be woken now: those whose session is still
/// signed in (an unspent, unrevoked, unexpired refresh token in its family).
/// A signed-out, revoked or lapsed session's phone gets nothing.
pub fn live_devices_of(c: &Connection, user: i64, now_ms: i64) -> Result<Vec<Device>> {
    let mut st = c.prepare(
        q("SELECT d.* FROM devices d WHERE d.user_id = ?1 AND d.family IS NOT NULL AND EXISTS (
             SELECT 1 FROM refresh_tokens r WHERE r.family = d.family AND r.user_id = d.user_id
             AND r.used = 0 AND r.revoked = 0 AND r.expires_ms > ?2)
         ORDER BY d.id",
          "SELECT * FROM devices WHERE user_id = $p1 AND family != NONE AND count(
             SELECT VALUE id FROM refresh_tokens WHERE family = $parent.family AND user_id = $parent.user_id
             AND used = 0 AND revoked = 0 AND expires_ms > $p2 LIMIT 1) > 0
           ORDER BY id"),
    )?;
    let rows = st.query_map(params![user, now_ms], device_row)?;
    rows.collect()
}

pub fn delete_device(c: &Connection, id: i64) -> Result<()> {
    c.execute(
        q(
            "DELETE FROM devices WHERE id = ?1",
            "DELETE devices WHERE id = type::record('devices', $p1)",
        ),
        [id],
    )?;
    Ok(())
}

// ---- native profiles -------------------------------------------------------

pub fn put_profile_reviewed(
    c: &Connection,
    tenant: &str,
    server: &str,
    broker: &str,
    nonce: &[u8],
    ciphertext: &[u8],
    by: i64,
    expected_updated_ms: Option<i64>,
) -> Result<bool> {
    let transaction = c.unchecked_transaction()?;
    transaction.execute(
        q("UPDATE native_profile_clock SET updated_ms=MAX(?1, updated_ms+1, COALESCE((SELECT MAX(updated_ms)+1 FROM native_profiles), 0)) WHERE id=1",
          "LET $m = (SELECT VALUE updated_ms FROM native_profiles ORDER BY updated_ms DESC LIMIT 1)[0];
           UPDATE native_profile_clock:1 SET updated_ms = math::max([$p1, updated_ms + 1, IF $m = NONE { 0 } ELSE { $m + 1 }])"),
        [now_ms()],
    )?;
    let version: i64 = transaction.query_row(
        q(
            "SELECT updated_ms FROM native_profile_clock WHERE id=1",
            "SELECT VALUE updated_ms FROM native_profile_clock:1",
        ),
        [],
        |row| row.get(0),
    )?;
    let changed = if let Some(expected) = expected_updated_ms {
        transaction.execute(
            q("UPDATE native_profiles SET broker=?3, nonce=?4, ciphertext=?5, updated_ms=?6, updated_by=?7 WHERE tenant_id=?1 AND server=?2 AND updated_ms=?8",
              "UPDATE native_profiles SET broker = $p3, nonce = $p4, ciphertext = $p5, updated_ms = $p6, updated_by = $p7 WHERE tenant_id = $p1 AND server = $p2 AND updated_ms = $p8"),
            params![tenant,server,broker,nonce,ciphertext,version,by,expected],
        )?
    } else {
        transaction.execute(
            q("INSERT INTO native_profiles (tenant_id,server,broker,nonce,ciphertext,updated_ms,updated_by) SELECT ?1,?2,?3,?4,?5,?6,?7 WHERE NOT EXISTS (SELECT 1 FROM native_profiles WHERE tenant_id=?1 AND server=?2)",
              "IF count(SELECT VALUE id FROM native_profiles WHERE tenant_id = $p1 AND server = $p2) = 0 {
                   CREATE native_profiles SET tenant_id = $p1, server = $p2, broker = $p3, nonce = $p4, ciphertext = $p5, updated_ms = $p6, updated_by = $p7
               } ELSE { [] }"),
            params![tenant,server,broker,nonce,ciphertext,version,by],
        )?
    };
    if changed == 0 {
        return Ok(false);
    }
    audit(
        &transaction,
        tenant,
        Some(by),
        "native_profile.put",
        &format!("server:{server}"),
        serde_json::json!({"broker":broker}),
    )?;
    transaction.commit()?;
    Ok(true)
}

pub fn get_profile(
    c: &Connection,
    tenant: &str,
    server: &str,
) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
    c.query_row(
        q("SELECT nonce, ciphertext FROM native_profiles WHERE tenant_id = ?1 AND server = ?2",
          "SELECT VALUE [nonce, ciphertext] FROM native_profiles WHERE tenant_id = $p1 AND server = $p2"),
        params![tenant, server],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileMeta {
    pub server: String,
    pub broker: String,
    pub updated_ms: i64,
    pub updated_by: i64,
}

pub fn list_profiles(c: &Connection, tenant: &str) -> Result<Vec<ProfileMeta>> {
    let mut st = c.prepare(q(
        "SELECT server, broker, updated_ms, updated_by FROM native_profiles WHERE tenant_id = ?1 ORDER BY server",
        "SELECT VALUE [server, broker, updated_ms, updated_by] FROM native_profiles WHERE tenant_id = $p1 ORDER BY server",
    ))?;
    let rows = st.query_map([tenant], |r| {
        Ok(ProfileMeta {
            server: r.get(0)?,
            broker: r.get(1)?,
            updated_ms: r.get(2)?,
            updated_by: r.get(3)?,
        })
    })?;
    rows.collect()
}

pub fn delete_profile(
    c: &Connection,
    tenant: &str,
    server: &str,
    expected_updated_ms: i64,
    actor: i64,
) -> Result<bool> {
    let transaction = c.unchecked_transaction()?;
    if transaction.execute(
        q("DELETE FROM native_profiles WHERE tenant_id = ?1 AND server = ?2 AND updated_ms = ?3",
          "DELETE native_profiles WHERE tenant_id = $p1 AND server = $p2 AND updated_ms = $p3 RETURN BEFORE"),
        params![tenant, server, expected_updated_ms],
    )? == 0 {
        return Ok(false);
    }
    audit(
        &transaction,
        tenant,
        Some(actor),
        "native_profile.delete",
        &format!("server:{server}"),
        serde_json::json!({"reviewed_updated_ms": expected_updated_ms}),
    )?;
    transaction.commit()?;
    Ok(true)
}

#[cfg(test)]
mod profile_review_tests {
    use super::*;

    #[test]
    fn recreated_profile_rejects_review_from_before_deletion_even_if_clock_moves_backwards() {
        let c = crate::db::open_in_memory().unwrap();
        let future = now_ms() + 86_400_000;
        c.execute(
            q(
                "UPDATE native_profile_clock SET updated_ms=?1",
                "UPDATE native_profile_clock SET updated_ms = $p1",
            ),
            [future],
        )
        .unwrap();
        assert!(put_profile_reviewed(&c, "talyon", "Live", "Broker", &[1], &[2], 1, None).unwrap());
        let original = list_profiles(&c, "talyon").unwrap()[0].updated_ms;
        assert!(delete_profile(&c, "talyon", "Live", original, 1).unwrap());
        assert!(put_profile_reviewed(&c, "talyon", "Live", "New", &[3], &[4], 1, None).unwrap());
        let recreated = list_profiles(&c, "talyon").unwrap()[0].updated_ms;
        assert!(recreated > original);
        assert!(!delete_profile(&c, "talyon", "Live", original, 1).unwrap());
        assert!(
            !put_profile_reviewed(&c, "talyon", "Live", "Stale", &[5], &[6], 1, Some(original))
                .unwrap()
        );
        assert_eq!(
            get_profile(&c, "talyon", "Live").unwrap(),
            Some((vec![3], vec![4]))
        );
        let clock: i64 = c
            .query_row(
                q(
                    "SELECT updated_ms FROM native_profile_clock WHERE id=1",
                    "SELECT VALUE updated_ms FROM native_profile_clock:1",
                ),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            clock, recreated,
            "refused writes must not commit a new review version"
        );
    }

    fn put_profile(
        c: &Connection,
        tenant: &str,
        server: &str,
        broker: &str,
        nonce: &[u8],
        ciphertext: &[u8],
        by: i64,
    ) -> Result<()> {
        let expected = list_profiles(c, tenant)?
            .into_iter()
            .find(|row| row.server == server)
            .map(|row| row.updated_ms);
        assert!(put_profile_reviewed(
            c, tenant, server, broker, nonce, ciphertext, by, expected
        )?);
        Ok(())
    }

    #[test]
    fn reviewed_import_refuses_concurrent_creation_replacement_and_cross_brand_match() {
        let c = crate::db::open_in_memory().unwrap();
        assert!(put_profile_reviewed(&c, "talyon", "Live", "Broker", &[1], &[2], 1, None).unwrap());
        let original = list_profiles(&c, "talyon").unwrap()[0].updated_ms;
        assert!(!put_profile_reviewed(&c, "talyon", "Live", "Other", &[3], &[4], 1, None).unwrap());
        assert!(
            put_profile_reviewed(
                &c,
                "talyon",
                "Live",
                "Changed",
                &[3],
                &[4],
                1,
                Some(original)
            )
            .unwrap()
        );
        assert!(
            !put_profile_reviewed(&c, "talyon", "Live", "Stale", &[5], &[6], 1, Some(original))
                .unwrap()
        );
        assert!(
            !put_profile_reviewed(&c, "tmt", "Live", "Stale", &[5], &[6], 1, Some(original))
                .unwrap()
        );
        assert_eq!(
            get_profile(&c, "talyon", "Live").unwrap(),
            Some((vec![3], vec![4]))
        );
        assert_eq!(audit_log(&c, Some("talyon"), None, 10).unwrap().len(), 2);
    }

    #[test]
    fn replacement_advances_review_version_and_stale_delete_preserves_it() {
        let c = crate::db::open_in_memory().unwrap();
        put_profile(&c, "talyon", "Broker/Live", "Broker", &[1], &[2], 1).unwrap();
        let original = list_profiles(&c, "talyon").unwrap()[0].updated_ms;
        put_profile(&c, "talyon", "Broker/Live", "Changed", &[3], &[4], 1).unwrap();
        let replacement = list_profiles(&c, "talyon").unwrap()[0].updated_ms;
        assert!(replacement > original);
        assert!(!delete_profile(&c, "talyon", "Broker/Live", original, 1).unwrap());
        assert!(!delete_profile(&c, "tmt", "Broker/Live", replacement, 1).unwrap());
        assert_eq!(
            get_profile(&c, "talyon", "Broker/Live").unwrap(),
            Some((vec![3], vec![4]))
        );
        assert!(delete_profile(&c, "talyon", "Broker/Live", replacement, 1).unwrap());
        assert!(!delete_profile(&c, "talyon", "Broker/Live", replacement, 1).unwrap());
        assert_eq!(
            audit_log(&c, Some("talyon"), None, 10)
                .unwrap()
                .iter()
                .filter(|row| row.action == "native_profile.delete")
                .count(),
            1
        );
    }

    #[test]
    fn audit_failure_rolls_back_reviewed_profile_deletion_and_retry_records_once() {
        let c = crate::db::open_in_memory().unwrap();
        put_profile(&c, "talyon", "Broker-Live", "Broker", &[1], &[2], 1).unwrap();
        let reviewed = list_profiles(&c, "talyon").unwrap()[0].updated_ms;
        c.execute_batch(q(
            "CREATE TEMP TRIGGER reject_profile_audit BEFORE INSERT ON audit WHEN NEW.action = 'native_profile.delete' BEGIN SELECT RAISE(ABORT, 'forced audit failure'); END;",
            "DEFINE EVENT reject_profile_audit ON TABLE audit WHEN $event = 'CREATE' AND $after.action = 'native_profile.delete' THEN { THROW 'forced audit failure' }",
        ))
        .unwrap();
        assert!(delete_profile(&c, "talyon", "Broker-Live", reviewed, 1).is_err());
        assert_eq!(
            get_profile(&c, "talyon", "Broker-Live").unwrap(),
            Some((vec![1], vec![2]))
        );
        assert_eq!(list_profiles(&c, "talyon").unwrap()[0].updated_ms, reviewed);
        assert!(
            audit_log(&c, Some("talyon"), None, 10)
                .unwrap()
                .iter()
                .all(|row| row.action != "native_profile.delete")
        );
        c.execute_batch(q(
            "DROP TRIGGER reject_profile_audit",
            "REMOVE EVENT reject_profile_audit ON TABLE audit",
        ))
        .unwrap();
        assert!(delete_profile(&c, "talyon", "Broker-Live", reviewed, 1).unwrap());
        assert!(!delete_profile(&c, "talyon", "Broker-Live", reviewed, 1).unwrap());
        let audit: Vec<_> = audit_log(&c, Some("talyon"), None, 10)
            .unwrap()
            .into_iter()
            .filter(|row| row.action == "native_profile.delete")
            .collect();
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].actor, Some(1));
        assert_eq!(audit[0].target, "server:Broker-Live");
        assert_eq!(
            audit[0].detail,
            serde_json::json!({"reviewed_updated_ms": reviewed})
        );
    }

    #[test]
    fn profile_import_audit_failure_preserves_existing_content_and_refuses_new_content() {
        let c = crate::db::open_in_memory().unwrap();
        put_profile(&c, "talyon", "Existing", "Broker", &[1], &[2], 1).unwrap();
        let original = list_profiles(&c, "talyon").unwrap()[0].updated_ms;
        c.execute_batch(q(
            "CREATE TEMP TRIGGER reject_profile_import_audit BEFORE INSERT ON audit WHEN NEW.action = 'native_profile.put' BEGIN SELECT RAISE(ABORT, 'forced import audit failure'); END;",
            "DEFINE EVENT reject_profile_import_audit ON TABLE audit WHEN $event = 'CREATE' AND $after.action = 'native_profile.put' THEN { THROW 'forced import audit failure' }",
        ))
        .unwrap();
        assert!(put_profile(&c, "talyon", "Existing", "Changed", &[3], &[4], 2).is_err());
        assert!(put_profile(&c, "talyon", "New", "Broker", &[5], &[6], 2).is_err());
        assert_eq!(
            get_profile(&c, "talyon", "Existing").unwrap(),
            Some((vec![1], vec![2]))
        );
        assert!(get_profile(&c, "talyon", "New").unwrap().is_none());
        let metadata = list_profiles(&c, "talyon").unwrap();
        assert_eq!(metadata.len(), 1);
        assert_eq!(metadata[0].updated_ms, original);
        assert_eq!(metadata[0].broker, "Broker");
        assert_eq!(metadata[0].updated_by, 1);
        let clock: i64 = c
            .query_row(
                q(
                    "SELECT updated_ms FROM native_profile_clock WHERE id=1",
                    "SELECT VALUE updated_ms FROM native_profile_clock:1",
                ),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            clock, original,
            "audit failure rolls back the review clock too"
        );
        assert_eq!(audit_log(&c, Some("talyon"), None, 10).unwrap().len(), 1);
        c.execute_batch(q(
            "DROP TRIGGER reject_profile_import_audit",
            "REMOVE EVENT reject_profile_import_audit ON TABLE audit",
        ))
        .unwrap();
        put_profile(&c, "talyon", "Existing", "Changed", &[3], &[4], 2).unwrap();
        let audit = audit_log(&c, Some("talyon"), None, 10).unwrap();
        assert_eq!(audit.len(), 2);
        assert_eq!(audit[0].detail, serde_json::json!({"broker":"Changed"}));
    }
}

// ---- audit -----------------------------------------------------------------

/// Record something done, under the tenant it was done to. `detail` must
/// never carry a secret.
pub fn audit(
    c: &Connection,
    tenant: &str,
    actor: Option<i64>,
    action: &str,
    target: &str,
    detail: serde_json::Value,
) -> Result<()> {
    c.execute(
        q("INSERT INTO audit (tenant_id, at_ms, actor, action, target, detail) VALUES (?1,?2,?3,?4,?5,?6)",
          "CREATE type::record('audit', $id) SET tenant_id = $p1, at_ms = $p2, actor = $p3, action = $p4, target = $p5, detail = $p6")
        .new_id("audit"),
        params![tenant, now_ms(), actor, action, target, detail.to_string()],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditRow {
    pub id: i64,
    pub tenant_id: String,
    pub at_ms: i64,
    pub actor: Option<i64>,
    pub action: String,
    pub target: String,
    pub detail: serde_json::Value,
}

/// One tenant's audit trail, or every tenant's (`None`, the platform's view).
pub fn audit_log(
    c: &Connection,
    tenant: Option<&str>,
    before: Option<i64>,
    limit: usize,
) -> Result<Vec<AuditRow>> {
    let mut st = c.prepare(
        q("SELECT id, tenant_id, at_ms, actor, action, target, detail FROM audit
         WHERE (?1 IS NULL OR tenant_id = ?1) AND (?2 IS NULL OR id < ?2) ORDER BY id DESC LIMIT ?3",
          "SELECT VALUE [id, tenant_id, at_ms, actor, action, target, detail] FROM audit
         WHERE ($p1 = NONE OR tenant_id = $p1) AND id < type::record('audit', $p2 ?? 9223372036854775807) ORDER BY id DESC LIMIT $p3"),
    )?;
    let rows = st.query_map(params![tenant, before, limit as i64], |r| {
        let d: String = r.get(6)?;
        Ok(AuditRow {
            id: r.get(0)?,
            tenant_id: r.get(1)?,
            at_ms: r.get(2)?,
            actor: r.get(3)?,
            action: r.get(4)?,
            target: r.get(5)?,
            detail: serde_json::from_str(&d).unwrap_or_default(),
        })
    })?;
    rows.collect()
}

// ---- second factors and one-time codes ------------------------------------

/// A user's two-factor state.
pub struct Security {
    pub totp_enabled: bool,
    /// (nonce, ciphertext) of the authenticator secret, enabled or pending.
    pub totp_sealed: Option<(Vec<u8>, Vec<u8>)>,
    pub totp_last_step: i64,
    pub email_codes: bool,
    pub recovery_left: i64,
}

impl Security {
    pub fn two_factor(&self) -> bool {
        self.totp_enabled || self.email_codes
    }
}

pub fn security(c: &Connection, user: i64) -> Result<Security> {
    let (enabled, nonce, secret, last, email): (i64, Option<Vec<u8>>, Option<Vec<u8>>, i64, i64) = c.query_row(
        q("SELECT totp_enabled, totp_nonce, totp_secret, totp_last_step, email_codes FROM users WHERE id = ?1",
          "SELECT VALUE [totp_enabled, totp_nonce, totp_secret, totp_last_step, email_codes] FROM users WHERE id = type::record('users', $p1)"),
        [user],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    let recovery_left = c.query_row(
        q("SELECT COUNT(*) FROM recovery_codes WHERE user_id = ?1 AND used_ms IS NULL", "RETURN count(SELECT VALUE id FROM recovery_codes WHERE user_id = $p1 AND used_ms = NONE)"),
        [user],
        |r| r.get(0),
    )?;
    Ok(Security {
        totp_enabled: enabled != 0,
        totp_sealed: nonce.zip(secret),
        totp_last_step: last,
        email_codes: email != 0,
        recovery_left,
    })
}

/// A new authenticator secret, not yet in force.
pub fn set_pending_totp(c: &Connection, user: i64, nonce: &[u8], sealed: &[u8]) -> Result<()> {
    c.execute(
        q("UPDATE users SET totp_nonce = ?1, totp_secret = ?2, totp_enabled = 0, totp_last_step = 0 WHERE id = ?3",
          "UPDATE users SET totp_nonce = $p1, totp_secret = $p2, totp_enabled = 0, totp_last_step = 0 WHERE id = type::record('users', $p3)"),
        params![nonce, sealed, user],
    )?;
    Ok(())
}

pub fn enable_totp(c: &Connection, user: i64, step: i64) -> Result<()> {
    c.execute(
        q("UPDATE users SET totp_enabled = 1, totp_last_step = ?1 WHERE id = ?2", "UPDATE users SET totp_enabled = 1, totp_last_step = $p1 WHERE id = type::record('users', $p2)"),
        params![step, user],
    )?;
    Ok(())
}

/// Records the step of an accepted code; false when a code for that step
/// (or a later one) was already used, so two racing sign-ins cannot both pass.
pub fn spend_totp_step(c: &Connection, user: i64, step: i64) -> Result<bool> {
    Ok(c.execute(
        q("UPDATE users SET totp_last_step = ?1 WHERE id = ?2 AND totp_last_step < ?1",
          "UPDATE users SET totp_last_step = $p1 WHERE id = type::record('users', $p2) AND totp_last_step < $p1"),
        params![step, user],
    )? == 1)
}

pub fn disable_totp(c: &Connection, user: i64) -> Result<()> {
    c.execute(
        q("UPDATE users SET totp_enabled = 0, totp_nonce = NULL, totp_secret = NULL, totp_last_step = 0 WHERE id = ?1",
          "UPDATE users SET totp_enabled = 0, totp_nonce = NONE, totp_secret = NONE, totp_last_step = 0 WHERE id = type::record('users', $p1)"),
        [user],
    )?;
    Ok(())
}

pub fn set_email_codes(c: &Connection, user: i64, on: bool) -> Result<()> {
    c.execute(
        q(
            "UPDATE users SET email_codes = ?1 WHERE id = ?2",
            "UPDATE users SET email_codes = $p1 WHERE id = type::record('users', $p2)",
        ),
        params![on as i64, user],
    )?;
    Ok(())
}

/// Off with every second factor and every recovery code: an admin's reset.
pub fn clear_two_factor(c: &Connection, user: i64) -> Result<()> {
    disable_totp(c, user)?;
    set_email_codes(c, user, false)?;
    c.execute(
        q(
            "DELETE FROM recovery_codes WHERE user_id = ?1",
            "DELETE recovery_codes WHERE user_id = $p1",
        ),
        [user],
    )?;
    Ok(())
}

pub fn set_recovery_codes(c: &Connection, user: i64, hashes: &[Vec<u8>]) -> Result<()> {
    c.execute(
        q(
            "DELETE FROM recovery_codes WHERE user_id = ?1",
            "DELETE recovery_codes WHERE user_id = $p1",
        ),
        [user],
    )?;
    for h in hashes {
        c.execute(
            q(
                "INSERT INTO recovery_codes (user_id, code_hash) VALUES (?1, ?2)",
                "CREATE type::record('recovery_codes', $id) SET user_id = $p1, code_hash = $p2",
            )
            .new_id("recovery_codes"),
            params![user, h],
        )?;
    }
    Ok(())
}

/// Uses a recovery code once; false when it is not one of the user's unused codes.
pub fn spend_recovery_code(c: &Connection, user: i64, hash: &[u8], now_ms: i64) -> Result<bool> {
    Ok(c.execute(
        q("UPDATE recovery_codes SET used_ms = ?1 WHERE user_id = ?2 AND code_hash = ?3 AND used_ms IS NULL",
          "UPDATE recovery_codes SET used_ms = $p1 WHERE user_id = $p2 AND code_hash = $p3 AND used_ms = NONE"),
        params![now_ms, user, hash],
    )? == 1)
}

/// A new emailed code; any earlier unused code of the same purpose stops working.
pub fn issue_code(
    c: &Connection,
    user: i64,
    purpose: &str,
    hash: &[u8],
    expires_ms: i64,
    now_ms: i64,
) -> Result<()> {
    c.execute(
        q(
            "UPDATE auth_codes SET used = 1 WHERE user_id = ?1 AND purpose = ?2 AND used = 0",
            "UPDATE auth_codes SET used = 1 WHERE user_id = $p1 AND purpose = $p2 AND used = 0",
        ),
        params![user, purpose],
    )?;
    c.execute(
        q("INSERT INTO auth_codes (user_id, purpose, code_hash, expires_ms, created_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
          "CREATE type::record('auth_codes', $id) SET user_id = $p1, purpose = $p2, code_hash = $p3, expires_ms = $p4, created_ms = $p5")
        .new_id("auth_codes"),
        params![user, purpose, hash, expires_ms, now_ms],
    )?;
    Ok(())
}

pub const CODE_ATTEMPTS: i64 = 5;

/// Checks the latest unused code of a purpose, counting wrong tries; five
/// wrong tries end it. Wrong, expired, used, locked and never sent all
/// answer false alike.
pub fn check_code(
    c: &Connection,
    user: i64,
    purpose: &str,
    hash: &[u8],
    now_ms: i64,
) -> Result<bool> {
    let row: Option<(i64, Vec<u8>, i64, i64)> = c
        .query_row(
            q("SELECT id, code_hash, expires_ms, attempts FROM auth_codes WHERE user_id = ?1 AND purpose = ?2 AND used = 0 ORDER BY id DESC LIMIT 1",
              "SELECT VALUE [id, code_hash, expires_ms, attempts] FROM auth_codes WHERE user_id = $p1 AND purpose = $p2 AND used = 0 ORDER BY id DESC LIMIT 1"),
            params![user, purpose],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((id, stored, expires, attempts)) = row else {
        return Ok(false);
    };
    let used = || {
        q(
            "UPDATE auth_codes SET used = 1 WHERE id = ?1",
            "UPDATE auth_codes SET used = 1 WHERE id = type::record('auth_codes', $p1)",
        )
    };
    if expires <= now_ms || attempts >= CODE_ATTEMPTS {
        c.execute(used(), [id])?;
        return Ok(false);
    }
    if crate::auth::same(&stored, hash) {
        c.execute(used(), [id])?;
        Ok(true)
    } else {
        c.execute(
            q("UPDATE auth_codes SET attempts = attempts + 1 WHERE id = ?1", "UPDATE auth_codes SET attempts = attempts + 1 WHERE id = type::record('auth_codes', $p1)"),
            [id],
        )?;
        Ok(false)
    }
}

pub fn new_challenge(
    c: &Connection,
    user: i64,
    token_hash: &[u8],
    device: &str,
    expires_ms: i64,
) -> Result<()> {
    c.execute(
        q("INSERT INTO mfa_challenges (token_hash, user_id, device, expires_ms) VALUES (?1, ?2, ?3, ?4)",
          "CREATE mfa_challenges SET token_hash = $p1, user_id = $p2, device = $p3, expires_ms = $p4"),
        params![token_hash, user, device, expires_ms],
    )?;
    Ok(())
}

/// The user and device of a live challenge, counting this as one try; None
/// once it has expired, been answered or had five tries.
pub fn take_challenge_try(
    c: &Connection,
    token_hash: &[u8],
    now_ms: i64,
) -> Result<Option<(i64, String)>> {
    let row: Option<(i64, String, i64, i64, i64)> = c
        .query_row(
            q("SELECT user_id, device, expires_ms, attempts, done FROM mfa_challenges WHERE token_hash = ?1",
              "SELECT VALUE [user_id, device, expires_ms, attempts, done] FROM mfa_challenges WHERE token_hash = $p1"),
            [token_hash],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((user, device, expires, attempts, done)) = row else {
        return Ok(None);
    };
    if done != 0 || expires <= now_ms || attempts >= CODE_ATTEMPTS {
        return Ok(None);
    }
    c.execute(
        q(
            "UPDATE mfa_challenges SET attempts = attempts + 1 WHERE token_hash = ?1",
            "UPDATE mfa_challenges SET attempts = attempts + 1 WHERE token_hash = $p1",
        ),
        [token_hash],
    )?;
    Ok(Some((user, device)))
}

/// The challenge's user without counting a try (asking for an email code).
pub fn peek_challenge(c: &Connection, token_hash: &[u8], now_ms: i64) -> Result<Option<i64>> {
    c.query_row(
        q("SELECT user_id FROM mfa_challenges WHERE token_hash = ?1 AND done = 0 AND expires_ms > ?2 AND attempts < ?3",
          "SELECT VALUE user_id FROM mfa_challenges WHERE token_hash = $p1 AND done = 0 AND expires_ms > $p2 AND attempts < $p3"),
        params![token_hash, now_ms, CODE_ATTEMPTS],
        |r| r.get(0),
    )
    .optional()
}

/// The device a sign-in challenge was opened from.
pub fn challenge_device(c: &Connection, token_hash: &[u8]) -> Result<Option<String>> {
    c.query_row(
        q(
            "SELECT device FROM mfa_challenges WHERE token_hash = ?1",
            "SELECT VALUE device FROM mfa_challenges WHERE token_hash = $p1",
        ),
        [token_hash],
        |r| r.get(0),
    )
    .optional()
}

pub fn finish_challenge(c: &Connection, token_hash: &[u8]) -> Result<()> {
    c.execute(
        q(
            "UPDATE mfa_challenges SET done = 1 WHERE token_hash = ?1",
            "UPDATE mfa_challenges SET done = 1 WHERE token_hash = $p1",
        ),
        [token_hash],
    )?;
    Ok(())
}

/// Ends every session of a user but `keep` (the caller's own refresh
/// family), with the push devices those sessions registered.
pub fn revoke_sessions_except(c: &Connection, user: i64, keep: Option<&str>) -> Result<()> {
    let keep = keep.unwrap_or("");
    c.execute(
        q(
            "UPDATE refresh_tokens SET revoked = 1 WHERE user_id = ?1 AND family != ?2",
            "UPDATE refresh_tokens SET revoked = 1 WHERE user_id = $p1 AND family != $p2",
        ),
        params![user, keep],
    )?;
    c.execute(
        q(
            "DELETE FROM devices WHERE user_id = ?1 AND (family IS NULL OR family != ?2)",
            "DELETE devices WHERE user_id = $p1 AND (family = NONE OR family != $p2)",
        ),
        params![user, keep],
    )?;
    Ok(())
}
