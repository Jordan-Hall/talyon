//! Chart scripts and marketplace, stored per brand: a member's own scripts
//! (Pine Script v4/v5/v6 or Rhai) with their version history, shared as their
//! owner chooses, protected/paid IP tiers, boosts/ratings, server-verified
//! backtest badges, copied ("forked") into another member's own scripts, and
//! installed on a member's charts.
//!
//! Every source is compiled before it is stored, so a script that does not
//! compile is refused with its line.
//!
//! Who sees a script is decided on every read, from the database as it is
//! now ([`can_see`]), in the same way as a chart (see charts.rs):
//! - its owner, always;
//! - nobody else unless the owner may share now ([`charts::may_share`]) and
//!   the viewer is an active member in good standing;
//! - `brand` and `public`: every such member of the owner's brand;
//! - `followers`: those of them who follow the owner;
//! - `private`: only the owner.

use crate::storage::{Connection, OptionalExtension, Q, Row, params, q};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::charts::{self, Owner, Refused};
use crate::store::{self, User};

pub type Result<T> = crate::storage::Result<T>;
pub type Change<T> = std::result::Result<T, Refused>;

/// A script's source, at most (gd-core's limit).
pub const MAX_SOURCE_BYTES: usize = talyon_core::scripts::MAX_SOURCE_BYTES;
pub const MAX_NAME_CHARS: usize = 60;
pub const MAX_DESCRIPTION_CHARS: usize = 500;
pub const MAX_CATEGORY_CHARS: usize = 32;
pub const MAX_TAGS_CHARS: usize = 160;
pub const MAX_REVIEW_CHARS: usize = 300;
pub const MAX_SCRIPTS_PER_USER: i64 = 100;
pub const MAX_INSTALLS_PER_USER: i64 = 50;
/// Versions of a script's source kept; older ones are dropped.
pub const VERSIONS_KEPT: i64 = 50;
/// A member's input values for one installed script, as JSON, at most.
pub const MAX_INPUTS_BYTES: usize = 4096;
/// Script writes, copies and installs together, per user.
pub const WRITES_PER_MINUTE: u32 = 30;
/// Scripts one listing returns, at most.
pub const LIST_LIMIT: usize = 100;

// ---- the model ----------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    Private,
    Followers,
    Brand,
    Public,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Private => "private",
            Visibility::Followers => "followers",
            Visibility::Brand => "brand",
            Visibility::Public => "public",
        }
    }
    fn parse(s: &str) -> Visibility {
        match s {
            "followers" => Visibility::Followers,
            "brand" => Visibility::Brand,
            "public" => Visibility::Public,
            _ => Visibility::Private,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptLanguage {
    Pine,
    Rhai,
}

impl ScriptLanguage {
    pub fn as_str(self) -> &'static str {
        match self {
            ScriptLanguage::Pine => "pine",
            ScriptLanguage::Rhai => "rhai",
        }
    }
    pub fn parse(s: &str) -> ScriptLanguage {
        match s {
            "pine" => ScriptLanguage::Pine,
            _ => ScriptLanguage::Rhai,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptKind {
    Indicator,
    Strategy,
}

impl ScriptKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ScriptKind::Indicator => "indicator",
            ScriptKind::Strategy => "strategy",
        }
    }
    pub fn parse(s: &str) -> ScriptKind {
        match s {
            "strategy" => ScriptKind::Strategy,
            _ => ScriptKind::Indicator,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AccessTier {
    #[default]
    Open,
    Protected,
    Paid,
    InviteOnly,
}

impl AccessTier {
    pub fn as_str(self) -> &'static str {
        match self {
            AccessTier::Open => "open",
            AccessTier::Protected => "protected",
            AccessTier::Paid => "paid",
            AccessTier::InviteOnly => "invite_only",
        }
    }
    pub fn parse(s: &str) -> AccessTier {
        match s {
            "protected" => AccessTier::Protected,
            "paid" => AccessTier::Paid,
            "invite_only" => AccessTier::InviteOnly,
            _ => AccessTier::Open,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Script {
    pub id: i64,
    #[serde(skip)]
    pub tenant_id: String,
    pub owner: Owner,
    pub name: String,
    pub description: String,
    pub visibility: Visibility,
    pub language: ScriptLanguage,
    pub kind: ScriptKind,
    pub access_tier: AccessTier,
    pub price_cents: i64,
    pub trial_days: i64,
    pub category: String,
    pub tags: String,
    #[serde(skip)]
    pub verified_backtest: String,
    /// The latest source's version.
    pub version: i64,
    #[serde(skip)]
    pub forked_from: Option<i64>,
    #[serde(skip)]
    pub forked_version: Option<i64>,
    pub created_ms: i64,
    pub updated_ms: i64,
}

// ---- what comes in, and its checks -----------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewScript {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub source: String,
    #[serde(default)]
    pub visibility: Option<Visibility>,
    #[serde(default)]
    pub language: Option<ScriptLanguage>,
    #[serde(default)]
    pub kind: Option<ScriptKind>,
    #[serde(default)]
    pub access_tier: Option<AccessTier>,
    #[serde(default)]
    pub price_cents: Option<i64>,
    #[serde(default)]
    pub trial_days: Option<i64>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptPatch {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub visibility: Option<Visibility>,
    #[serde(default)]
    pub language: Option<ScriptLanguage>,
    #[serde(default)]
    pub kind: Option<ScriptKind>,
    #[serde(default)]
    pub access_tier: Option<AccessTier>,
    #[serde(default)]
    pub price_cents: Option<i64>,
    #[serde(default)]
    pub trial_days: Option<i64>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fork {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Install {
    #[serde(default)]
    pub inputs: Map<String, Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoostInput {
    #[serde(default = "default_rating")]
    pub rating: i64,
    #[serde(default)]
    pub review: String,
}

fn default_rating() -> i64 {
    5
}

pub fn detect_language(source: &str) -> ScriptLanguage {
    let s = source.trim();
    if s.contains("//@version=")
        || s.contains("indicator(")
        || s.contains("strategy(")
        || s.contains("study(")
        || s.contains("ta.")
        || s.contains("strategy.")
        || s.contains("request.security(")
        || s.contains("input.int(")
        || s.contains("input.float(")
        || s.contains("input.bool(")
        || s.contains("input.source(")
    {
        ScriptLanguage::Pine
    } else {
        ScriptLanguage::Rhai
    }
}

pub fn detect_kind(source: &str, lang: ScriptLanguage) -> ScriptKind {
    if lang == ScriptLanguage::Pine
        && (source.contains("strategy(") || source.contains("strategy.entry("))
    {
        ScriptKind::Strategy
    } else {
        ScriptKind::Indicator
    }
}

pub fn check_name(name: &str) -> std::result::Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a script needs a name".into());
    }
    charts::check_text(name, MAX_NAME_CHARS).map_err(|e| format!("a script's name: {e}"))?;
    Ok(name.to_string())
}

pub fn check_description(text: &str) -> std::result::Result<String, String> {
    let text = text.trim();
    if text.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(format!(
            "a description is at most {MAX_DESCRIPTION_CHARS} characters"
        ));
    }
    for line in text.split('\n') {
        charts::check_text(line.trim_end_matches('\r'), MAX_DESCRIPTION_CHARS)
            .map_err(|e| format!("a description: {e}"))?;
    }
    Ok(text.to_string())
}

pub fn check_category(cat: &str) -> std::result::Result<String, String> {
    let cat = cat.trim();
    if cat.is_empty() {
        return Ok("General".into());
    }
    charts::check_text(cat, MAX_CATEGORY_CHARS).map_err(|e| format!("category: {e}"))?;
    Ok(cat.to_string())
}

pub fn check_tags(tags: &str) -> std::result::Result<String, String> {
    let tags = tags.trim();
    if tags.is_empty() {
        return Ok(String::new());
    }
    charts::check_text(tags, MAX_TAGS_CHARS).map_err(|e| format!("tags: {e}"))?;
    Ok(tags.to_string())
}

/// A source within the size limit that compiles in its language.
pub fn check_source_lang(source: &str, lang: ScriptLanguage) -> std::result::Result<(), String> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(format!(
            "a script is at most {} KB",
            MAX_SOURCE_BYTES / 1024
        ));
    }
    if source.trim().is_empty() {
        return Err("a script needs some source".into());
    }
    match lang {
        ScriptLanguage::Pine => talyon_pine::check(source).map_err(|e| match (e.line, e.column) {
            (Some(l), Some(c)) => format!("line {l}, column {c}: {}", e.message),
            (Some(l), None) => format!("line {l}: {}", e.message),
            _ => e.message,
        }),
        ScriptLanguage::Rhai => {
            talyon_core::scripts::check(source).map_err(|e| match (e.line, e.column) {
                (Some(l), Some(c)) => format!("line {l}, column {c}: {}", e.message),
                (Some(l), None) => format!("line {l}: {}", e.message),
                _ => e.message,
            })
        }
    }
}

/// Auto-detecting source check (backwards compatible).
pub fn check_source(source: &str) -> std::result::Result<(), String> {
    check_source_lang(source, detect_language(source))
}

/// A member's input values: names and plain values only, and small.
pub fn check_inputs(inputs: &Map<String, Value>) -> std::result::Result<(), String> {
    if inputs.len() > 32 {
        return Err("at most 32 input values".into());
    }
    for (k, v) in inputs {
        charts::check_text(k, 40).map_err(|e| format!("an input's name: {e}"))?;
        match v {
            Value::Bool(_) => {}
            Value::Number(n) if n.as_f64().is_some_and(f64::is_finite) => {}
            Value::String(s) => charts::check_text(s, 40).map_err(|e| format!("input {k}: {e}"))?,
            _ => {
                return Err(format!(
                    "input {k} must be a number, true or false, or a colour"
                ));
            }
        }
    }
    if serde_json::to_string(inputs)
        .map(|s| s.len())
        .unwrap_or(usize::MAX)
        > MAX_INPUTS_BYTES
    {
        return Err("input values are too large".into());
    }
    Ok(())
}

// ---- who may see what --------------------------------------------------------------------

/// Whether `viewer` may see `script` in listings and metadata.
pub fn can_see(c: &Connection, viewer: &User, script: &Script) -> Result<bool> {
    if script.tenant_id != viewer.tenant_id {
        return Ok(false);
    }
    if script.owner.id == viewer.id {
        return Ok(true);
    }
    if !charts::in_good_standing(viewer) || script.visibility == Visibility::Private {
        return Ok(false);
    }
    let Some(owner) = store::user_in(c, &script.tenant_id, script.owner.id)? else {
        return Ok(false);
    };
    let switches = store::tenant(c, &script.tenant_id)?
        .map(|t| t.switches)
        .unwrap_or_default();
    if !charts::may_share(&switches, &owner) {
        return Ok(false);
    }
    Ok(match script.visibility {
        Visibility::Brand | Visibility::Public => true,
        Visibility::Followers => charts::follows(c, viewer.id, script.owner.id)?,
        Visibility::Private => false,
    })
}

/// Whether `viewer` may read the raw source code (protected/paid/invite-only scripts
/// hide their source from non-owners while still allowing server-side execution).
pub fn can_read_source(viewer: &User, script: &Script) -> bool {
    script.owner.id == viewer.id || script.access_tier == AccessTier::Open
}

/// Whether `viewer` is entitled to run / backtest / install `script`.
pub fn has_entitlement(
    c: &Connection,
    viewer: &User,
    script: &Script,
    now_ms: i64,
) -> Result<bool> {
    if script.owner.id == viewer.id {
        return Ok(true);
    }
    if matches!(script.access_tier, AccessTier::Open | AccessTier::Protected) {
        return Ok(true);
    }
    let exp: Option<i64> = c
        .query_row(
            q(
                "SELECT expires_ms FROM script_entitlements WHERE script_id = ?1 AND user_id = ?2",
                "SELECT VALUE expires_ms FROM script_entitlements WHERE script_id = $p1 AND user_id = $p2",
            ),
            params![script.id, viewer.id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(matches!(exp, Some(0)) || exp.is_some_and(|e| e > now_ms))
}

fn may_set(c: &Connection, user: &User, visibility: Visibility) -> Change<()> {
    if visibility == Visibility::Private {
        return Ok(());
    }
    let switches = store::tenant(c, &user.tenant_id)?
        .map(|t| t.switches)
        .unwrap_or_default();
    if charts::may_share(&switches, user) {
        Ok(())
    } else {
        Err(Refused::Forbidden(
            "your brand does not let you share scripts".into(),
        ))
    }
}

// ---- the store ------------------------------------------------------------------------------

const SELECT: &str = "SELECT s.id, s.tenant_id, s.owner_id, u.name AS owner_name, s.name, s.description, s.visibility,
    s.language, s.kind, s.access_tier, s.price_cents, s.trial_days, s.category, s.tags, s.verified_backtest,
    s.version, s.forked_from, s.forked_version, s.created_ms, s.updated_ms
    FROM scripts s JOIN users u ON u.id = s.owner_id";

const SELECT_S: &str = "SELECT id, tenant_id, owner_id, type::record('users', owner_id).name AS owner_name, name, description, visibility,
    language, kind, access_tier, price_cents, trial_days, category, tags, verified_backtest,
    version, forked_from, forked_version, created_ms, updated_ms FROM scripts";

fn row(r: &Row) -> Result<Script> {
    Ok(Script {
        id: r.get("id")?,
        tenant_id: r.get("tenant_id")?,
        owner: Owner {
            id: r.get("owner_id")?,
            name: r.get("owner_name")?,
        },
        name: r.get("name")?,
        description: r.get("description")?,
        visibility: Visibility::parse(&r.get::<_, String>("visibility")?),
        language: ScriptLanguage::parse(&r.get::<_, String>("language")?),
        kind: ScriptKind::parse(&r.get::<_, String>("kind")?),
        access_tier: AccessTier::parse(&r.get::<_, String>("access_tier")?),
        price_cents: r.get("price_cents")?,
        trial_days: r.get("trial_days")?,
        category: r.get("category")?,
        tags: r.get("tags")?,
        verified_backtest: r.get("verified_backtest")?,
        version: r.get("version")?,
        forked_from: r.get("forked_from")?,
        forked_version: r.get("forked_version")?,
        created_ms: r.get("created_ms")?,
        updated_ms: r.get("updated_ms")?,
    })
}

pub fn script(c: &Connection, tenant: &str, id: i64) -> Result<Option<Script>> {
    c.query_row(
        q(
            format!("{SELECT} WHERE s.id = ?1 AND s.tenant_id = ?2"),
            format!("{SELECT_S} WHERE id = type::record('scripts', $p1) AND tenant_id = $p2"),
        ),
        params![id, tenant],
        row,
    )
    .optional()
}

pub fn visible(c: &Connection, viewer: &User, id: i64) -> Change<Script> {
    let s = script(c, &viewer.tenant_id, id)?.ok_or(Refused::NotFound)?;
    if can_see(c, viewer, &s)? {
        Ok(s)
    } else {
        Err(Refused::NotFound)
    }
}

pub fn owned(c: &Connection, user: &User, id: i64) -> Change<Script> {
    let s = visible(c, user, id)?;
    if s.owner.id == user.id {
        Ok(s)
    } else {
        Err(Refused::Forbidden(
            "only the script's owner changes it".into(),
        ))
    }
}

pub fn source(c: &Connection, id: i64, version: i64) -> Result<Option<String>> {
    c.query_row(
        q(
            "SELECT source FROM script_versions WHERE script_id = ?1 AND version = ?2",
            "SELECT VALUE source FROM script_versions WHERE script_id = $p1 AND version = $p2",
        ),
        params![id, version],
        |r| r.get(0),
    )
    .optional()
}

pub fn versions(c: &Connection, id: i64) -> Result<Vec<Value>> {
    let mut st = c.prepare(q(
        "SELECT version, created_ms FROM script_versions WHERE script_id = ?1 ORDER BY version DESC",
        "SELECT VALUE [version, created_ms] FROM script_versions WHERE script_id = $p1 ORDER BY version DESC",
    ))?;
    let rows = st.query_map([id], |r| {
        Ok(json!({"version": r.get::<_, i64>(0)?, "created_ms": r.get::<_, i64>(1)?}))
    })?;
    rows.collect()
}

fn add_version(c: &Connection, id: i64, version: i64, source: &str) -> Result<()> {
    c.execute(
        q("INSERT INTO script_versions (script_id, version, source, created_ms) VALUES (?1, ?2, ?3, ?4)",
          "CREATE script_versions SET script_id = $p1, version = $p2, source = $p3, created_ms = $p4"),
        params![id, version, source, crate::db::now_ms()],
    )?;
    c.execute(
        q(
            "DELETE FROM script_versions WHERE script_id = ?1 AND version <= ?2",
            "DELETE script_versions WHERE script_id = $p1 AND version <= $p2 RETURN BEFORE",
        ),
        params![id, version - VERSIONS_KEPT],
    )?;
    Ok(())
}

pub fn installed(c: &Connection, user: i64, id: i64) -> Result<Option<Value>> {
    let inputs: Option<String> = c
        .query_row(
            q(
                "SELECT inputs FROM script_installs WHERE user_id = ?1 AND script_id = ?2",
                "SELECT VALUE inputs FROM script_installs WHERE user_id = $p1 AND script_id = $p2",
            ),
            params![user, id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(inputs.map(|s| serde_json::from_str(&s).unwrap_or_else(|_| json!({}))))
}

pub fn install_count(c: &Connection, id: i64) -> Result<i64> {
    c.query_row(
        q(
            "SELECT COUNT(*) FROM script_installs WHERE script_id = ?1",
            "RETURN count(SELECT VALUE id FROM script_installs WHERE script_id = $p1)",
        ),
        [id],
        |r| r.get(0),
    )
}

pub fn boost_stats(c: &Connection, id: i64) -> Result<(i64, f64)> {
    let mut st = c.prepare(q(
        "SELECT rating FROM script_boosts WHERE script_id = ?1",
        "SELECT VALUE rating FROM script_boosts WHERE script_id = $p1",
    ))?;
    let ratings: Vec<i64> = st
        .query_map([id], |r| r.get(0))?
        .collect::<Result<Vec<_>>>()?;
    let n = ratings.len() as i64;
    let avg = if n > 0 {
        ratings.iter().sum::<i64>() as f64 / n as f64
    } else {
        0.0
    };
    Ok((n, (avg * 100.0).round() / 100.0))
}

pub fn user_boosted(c: &Connection, user: i64, id: i64) -> Result<Option<i64>> {
    c.query_row(
        q(
            "SELECT rating FROM script_boosts WHERE script_id = ?1 AND user_id = ?2",
            "SELECT VALUE rating FROM script_boosts WHERE script_id = $p1 AND user_id = $p2",
        ),
        params![id, user],
        |r| r.get(0),
    )
    .optional()
}

pub fn origin(c: &Connection, viewer: &User, s: &Script) -> Result<Value> {
    let Some(version) = s.forked_version else {
        return Ok(Value::Null);
    };
    if let Some(from) = s.forked_from {
        if let Some(o) = script(c, &viewer.tenant_id, from)? {
            if can_see(c, viewer, &o)? {
                return Ok(
                    json!({"id": o.id, "name": o.name, "owner": o.owner, "version": version, "visible": true}),
                );
            }
        }
    }
    Ok(json!({"version": version, "visible": false}))
}

/// A script as a listing shows it to `viewer` (no source).
pub fn summary(c: &Connection, viewer: &User, s: &Script) -> Result<Value> {
    let mut v = json!(s);
    let (boosts, avg_rating) = boost_stats(c, s.id)?;
    let installs = install_count(c, s.id)?;
    let verified: Value = if s.verified_backtest.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&s.verified_backtest).unwrap_or(Value::Null)
    };
    v["mine"] = json!(s.owner.id == viewer.id);
    v["installed"] = json!(installed(c, viewer.id, s.id)?.is_some());
    v["can_read_source"] = json!(can_read_source(viewer, s));
    v["entitled"] = json!(has_entitlement(c, viewer, s, crate::db::now_ms())?);
    v["boosts"] = json!(boosts);
    v["avg_rating"] = json!(avg_rating);
    v["my_rating"] = json!(user_boosted(c, viewer.id, s.id)?);
    v["install_count"] = json!(installs);
    v["verified_backtest"] = verified;
    v["forked_from"] = origin(c, viewer, s)?;
    Ok(v)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    #[default]
    All,
    Mine,
    Installed,
}

pub fn list(
    c: &Connection,
    viewer: &User,
    scope: Scope,
    q_text: Option<&str>,
) -> Result<Vec<Script>> {
    let q_text = q_text
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(str::to_lowercase);
    let sql = format!(
        "{SELECT} WHERE s.tenant_id = ?1
         AND (CASE ?3 WHEN 'mine' THEN s.owner_id = ?2
                      WHEN 'installed' THEN EXISTS (SELECT 1 FROM script_installs i WHERE i.user_id = ?2 AND i.script_id = s.id)
                      ELSE (s.owner_id = ?2 OR s.visibility <> 'private') END)
         AND (?4 IS NULL OR instr(lower(s.name), ?4) > 0 OR instr(lower(s.description), ?4) > 0 OR instr(lower(s.tags), ?4) > 0)
         ORDER BY s.updated_ms DESC, s.id DESC LIMIT 1000"
    );
    let twin = format!(
        "{SELECT_S} WHERE tenant_id = $p1
         AND (($p3 = 'mine' AND owner_id = $p2)
              OR ($p3 = 'installed' AND count(SELECT VALUE id FROM script_installs WHERE user_id = $p2 AND script_id = record::id($parent.id) LIMIT 1) > 0)
              OR ($p3 NOT IN ['mine', 'installed'] AND (owner_id = $p2 OR visibility != 'private')))
         AND ($p4 = NONE OR string::contains(string::lowercase(name), $p4) OR string::contains(string::lowercase(description), $p4) OR string::contains(string::lowercase(tags), $p4))
         ORDER BY updated_ms DESC, id DESC LIMIT 1000"
    );
    let scope = match scope {
        Scope::All => "all",
        Scope::Mine => "mine",
        Scope::Installed => "installed",
    };
    let mut st = c.prepare(crate::storage::q(sql, twin))?;
    let all = st
        .query_map(params![viewer.tenant_id, viewer.id, scope, q_text], row)?
        .collect::<Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for s in all {
        if out.len() >= LIST_LIMIT {
            break;
        }
        if can_see(c, viewer, &s)? {
            out.push(s);
        }
    }
    Ok(out)
}

#[derive(Debug, Default, Deserialize)]
pub struct MarketplaceFilter {
    pub q: Option<String>,
    pub category: Option<String>,
    pub kind: Option<ScriptKind>,
    pub language: Option<ScriptLanguage>,
    pub access_tier: Option<AccessTier>,
    #[serde(default)]
    pub verified_only: bool,
    /// `trending` | `top_rated` | `most_installed` | `verified` | `newest`
    pub sort: Option<String>,
}

pub fn marketplace(c: &Connection, viewer: &User, f: &MarketplaceFilter) -> Result<Vec<Value>> {
    let raw = list(c, viewer, Scope::All, f.q.as_deref())?;
    let mut items: Vec<(Value, i64, f64, i64, bool, i64)> = Vec::new();
    for s in raw {
        if let Some(cat) = f
            .category
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case("all"))
        {
            if !s.category.eq_ignore_ascii_case(cat) {
                continue;
            }
        }
        if let Some(k) = f.kind {
            if s.kind != k {
                continue;
            }
        }
        if let Some(l) = f.language {
            if s.language != l {
                continue;
            }
        }
        if let Some(t) = f.access_tier {
            if s.access_tier != t {
                continue;
            }
        }
        let is_verified = !s.verified_backtest.trim().is_empty();
        if f.verified_only && !is_verified {
            continue;
        }
        let val = summary(c, viewer, &s)?;
        let boosts = val["boosts"].as_i64().unwrap_or(0);
        let avg = val["avg_rating"].as_f64().unwrap_or(0.0);
        let installs = val["install_count"].as_i64().unwrap_or(0);
        items.push((val, boosts, avg, installs, is_verified, s.updated_ms));
    }
    match f.sort.as_deref().unwrap_or("trending") {
        "top_rated" => items.sort_by(|a, b| {
            b.2.total_cmp(&a.2)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| b.5.cmp(&a.5))
        }),
        "most_installed" => items.sort_by(|a, b| {
            b.3.cmp(&a.3)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| b.5.cmp(&a.5))
        }),
        "verified" => items.sort_by(|a, b| {
            b.4.cmp(&a.4)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| b.5.cmp(&a.5))
        }),
        "newest" => items.sort_by(|a, b| b.5.cmp(&a.5)),
        _ => items.sort_by(|a, b| {
            let sa = a.1 * 3 + a.3 * 2 + if a.4 { 5 } else { 0 };
            let sb = b.1 * 3 + b.3 * 2 + if b.4 { 5 } else { 0 };
            sb.cmp(&sa).then_with(|| b.5.cmp(&a.5))
        }),
    }
    Ok(items.into_iter().map(|x| x.0).collect())
}

fn count(c: &Connection, sql: Q<'_>, user: i64) -> Result<i64> {
    c.query_row(sql, [user], |r| r.get(0))
}

fn name_taken(c: &Connection, owner: i64, name: &str, except: Option<i64>) -> Result<bool> {
    c.query_row(
        q("SELECT 1 FROM scripts WHERE owner_id = ?1 AND name = ?2 AND id IS NOT ?3",
          "SELECT VALUE 1 FROM scripts WHERE owner_id = $p1 AND name = $p2 AND record::id(id) != $p3"),
        params![owner, name, except],
        |_| Ok(()),
    )
    .optional()
    .map(|r| r.is_some())
}

#[allow(clippy::too_many_arguments)]
fn insert(
    c: &Connection,
    owner: &User,
    name: &str,
    description: &str,
    visibility: Visibility,
    language: ScriptLanguage,
    kind: ScriptKind,
    access_tier: AccessTier,
    price_cents: i64,
    trial_days: i64,
    category: &str,
    tags: &str,
    from: Option<(i64, i64)>,
    source: &str,
) -> Change<Script> {
    if count(
        c,
        q(
            "SELECT COUNT(*) FROM scripts WHERE owner_id = ?1",
            "RETURN count(SELECT VALUE id FROM scripts WHERE owner_id = $p1)",
        ),
        owner.id,
    )? >= MAX_SCRIPTS_PER_USER
    {
        return Err(Refused::Bad(format!(
            "at most {MAX_SCRIPTS_PER_USER} scripts each"
        )));
    }
    let now = crate::db::now_ms();
    c.execute(
        q("INSERT INTO scripts (tenant_id, owner_id, name, description, visibility, language, kind, access_tier, price_cents, trial_days, category, tags, verified_backtest, version, forked_from, forked_version, created_ms, updated_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, '', 1, ?13, ?14, ?15, ?15)",
          "CREATE type::record('scripts', $id) SET tenant_id = $p1, owner_id = $p2, name = $p3, description = $p4, visibility = $p5, language = $p6, kind = $p7, access_tier = $p8, price_cents = $p9, trial_days = $p10, category = $p11, tags = $p12, verified_backtest = '', version = 1,
         forked_from = $p13, forked_version = $p14, created_ms = $p15, updated_ms = $p15")
        .new_id("scripts"),
        params![
            owner.tenant_id,
            owner.id,
            name,
            description,
            visibility.as_str(),
            language.as_str(),
            kind.as_str(),
            access_tier.as_str(),
            price_cents.max(0),
            trial_days.clamp(0, 90),
            category,
            tags,
            from.map(|f| f.0),
            from.map(|f| f.1),
            now
        ],
    )?;
    let id = c.last_insert_rowid();
    add_version(c, id, 1, source)?;
    script(c, &owner.tenant_id, id)?.ok_or(Refused::NotFound)
}

// ---- changes -----------------------------------------------------------------------------------

pub fn create(c: &Connection, user: &User, new: NewScript) -> Change<Script> {
    let name = check_name(&new.name).map_err(Refused::Bad)?;
    let description = check_description(&new.description).map_err(Refused::Bad)?;
    let language = new.language.unwrap_or_else(|| detect_language(&new.source));
    let kind = new
        .kind
        .unwrap_or_else(|| detect_kind(&new.source, language));
    check_source_lang(&new.source, language).map_err(Refused::Bad)?;
    let visibility = new.visibility.unwrap_or(Visibility::Private);
    may_set(c, user, visibility)?;
    if name_taken(c, user.id, &name, None)? {
        return Err(Refused::Bad(format!(
            "you already have a script called {name}"
        )));
    }
    let access_tier = new.access_tier.unwrap_or(AccessTier::Open);
    let price_cents = new.price_cents.unwrap_or(0).clamp(0, 10_000_000);
    let trial_days = new.trial_days.unwrap_or(0).clamp(0, 90);
    let category =
        check_category(new.category.as_deref().unwrap_or("General")).map_err(Refused::Bad)?;
    let tags = check_tags(new.tags.as_deref().unwrap_or("")).map_err(Refused::Bad)?;
    insert(
        c,
        user,
        &name,
        &description,
        visibility,
        language,
        kind,
        access_tier,
        price_cents,
        trial_days,
        &category,
        &tags,
        None,
        &new.source,
    )
}

pub fn update(c: &Connection, user: &User, id: i64, patch: ScriptPatch) -> Change<Script> {
    let before = owned(c, user, id)?;
    let name = match &patch.name {
        Some(n) => check_name(n).map_err(Refused::Bad)?,
        None => before.name.clone(),
    };
    let description = match &patch.description {
        Some(d) => check_description(d).map_err(Refused::Bad)?,
        None => before.description.clone(),
    };
    let visibility = patch.visibility.unwrap_or(before.visibility);
    may_set(c, user, visibility)?;
    if name_taken(c, user.id, &name, Some(id))? {
        return Err(Refused::Bad(format!(
            "you already have a script called {name}"
        )));
    }
    let language = patch.language.unwrap_or_else(|| {
        patch
            .source
            .as_deref()
            .map(detect_language)
            .unwrap_or(before.language)
    });
    let kind = patch.kind.unwrap_or_else(|| {
        patch
            .source
            .as_deref()
            .map(|s| detect_kind(s, language))
            .unwrap_or(before.kind)
    });
    let access_tier = patch.access_tier.unwrap_or(before.access_tier);
    let price_cents = patch
        .price_cents
        .unwrap_or(before.price_cents)
        .clamp(0, 10_000_000);
    let trial_days = patch.trial_days.unwrap_or(before.trial_days).clamp(0, 90);
    let category = match &patch.category {
        Some(cat) => check_category(cat).map_err(Refused::Bad)?,
        None => before.category.clone(),
    };
    let tags = match &patch.tags {
        Some(t) => check_tags(t).map_err(Refused::Bad)?,
        None => before.tags.clone(),
    };
    let mut version = before.version;
    let mut verified_backtest = before.verified_backtest.clone();
    if let Some(src) = &patch.source {
        check_source_lang(src, language).map_err(Refused::Bad)?;
        if source(c, id, before.version)?.as_deref() != Some(src.as_str()) {
            version += 1;
            add_version(c, id, version, src)?;
            // Source changed: clear stale verified badge until re-verified.
            verified_backtest.clear();
        }
    }
    c.execute(
        q("UPDATE scripts SET name = ?1, description = ?2, visibility = ?3, language = ?4, kind = ?5, access_tier = ?6, price_cents = ?7, trial_days = ?8, category = ?9, tags = ?10, verified_backtest = ?11, version = ?12, updated_ms = ?13 WHERE id = ?14",
          "UPDATE scripts SET name = $p1, description = $p2, visibility = $p3, language = $p4, kind = $p5, access_tier = $p6, price_cents = $p7, trial_days = $p8, category = $p9, tags = $p10, verified_backtest = $p11, version = $p12, updated_ms = $p13 WHERE id = type::record('scripts', $p14)"),
        params![name, description, visibility.as_str(), language.as_str(), kind.as_str(), access_tier.as_str(), price_cents, trial_days, category, tags, verified_backtest, version, crate::db::now_ms(), id],
    )?;
    script(c, &user.tenant_id, id)?.ok_or(Refused::NotFound)
}

pub fn set_verified_backtest(c: &Connection, id: i64, badge_json: &str) -> Result<()> {
    c.execute(
        q("UPDATE scripts SET verified_backtest = ?1, updated_ms = ?2 WHERE id = ?3",
          "UPDATE scripts SET verified_backtest = $p1, updated_ms = $p2 WHERE id = type::record('scripts', $p3)"),
        params![badge_json, crate::db::now_ms(), id],
    )?;
    Ok(())
}

pub fn remove(c: &Connection, user: &User, id: i64) -> Change<()> {
    owned(c, user, id)?;
    c.execute(
        q(
            "DELETE FROM scripts WHERE id = ?1",
            "DELETE scripts WHERE id = type::record('scripts', $p1)",
        ),
        [id],
    )?;
    Ok(())
}

pub fn fork(c: &Connection, user: &User, id: i64, f: Fork) -> Change<Script> {
    let original = visible(c, user, id)?;
    if !can_read_source(user, &original) {
        return Err(Refused::Forbidden(
            "this script is protected; install or run it without copying the source".into(),
        ));
    }
    let src = source(c, id, original.version)?.ok_or(Refused::NotFound)?;
    let name = match &f.name {
        Some(n) => {
            let n = check_name(n).map_err(Refused::Bad)?;
            if name_taken(c, user.id, &n, None)? {
                return Err(Refused::Bad(format!(
                    "you already have a script called {n}"
                )));
            }
            n
        }
        None => free_name(c, user.id, &original.name)?,
    };
    insert(
        c,
        user,
        &name,
        &original.description,
        Visibility::Private,
        original.language,
        original.kind,
        AccessTier::Open,
        0,
        0,
        &original.category,
        &original.tags,
        Some((original.id, original.version)),
        &src,
    )
}

fn free_name(c: &Connection, owner: i64, name: &str) -> Change<String> {
    if !name_taken(c, owner, name, None)? {
        return Ok(name.to_string());
    }
    for n in 1..=MAX_SCRIPTS_PER_USER + 1 {
        let suffix = if n == 1 {
            " (copy)".to_string()
        } else {
            format!(" (copy {n})")
        };
        let base: String = name
            .chars()
            .take(MAX_NAME_CHARS - suffix.chars().count())
            .collect();
        let candidate = format!("{}{suffix}", base.trim_end());
        if !name_taken(c, owner, &candidate, None)? {
            return Ok(candidate);
        }
    }
    Err(Refused::Bad("choose a name for the copy".into()))
}

pub fn install(c: &Connection, user: &User, id: i64, i: Install) -> Change<Script> {
    let s = visible(c, user, id)?;
    if !has_entitlement(c, user, &s, crate::db::now_ms())? {
        return Err(Refused::Forbidden(
            "start a trial or unlock this script before installing it".into(),
        ));
    }
    check_inputs(&i.inputs).map_err(Refused::Bad)?;
    if installed(c, user.id, id)?.is_none()
        && count(
            c,
            q(
                "SELECT COUNT(*) FROM script_installs WHERE user_id = ?1",
                "RETURN count(SELECT VALUE id FROM script_installs WHERE user_id = $p1)",
            ),
            user.id,
        )? >= MAX_INSTALLS_PER_USER
    {
        return Err(Refused::Bad(format!(
            "at most {MAX_INSTALLS_PER_USER} scripts on your charts"
        )));
    }
    let now = crate::db::now_ms();
    c.execute(
        q("INSERT INTO script_installs (user_id, script_id, inputs, created_ms, updated_ms) VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT (user_id, script_id) DO UPDATE SET inputs = excluded.inputs, updated_ms = excluded.updated_ms",
          "LET $r = (SELECT VALUE id FROM script_installs WHERE user_id = $p1 AND script_id = $p2)[0];
         IF $r = NONE {
             CREATE script_installs SET user_id = $p1, script_id = $p2, inputs = $p3, created_ms = $p4, updated_ms = $p4
         } ELSE {
             UPDATE $r SET inputs = $p3, updated_ms = $p4
         }"),
        params![user.id, id, Value::Object(i.inputs).to_string(), now],
    )?;
    Ok(s)
}

pub fn uninstall(c: &Connection, user: &User, id: i64) -> Change<()> {
    c.execute(
        q(
            "DELETE FROM script_installs WHERE user_id = ?1 AND script_id = ?2",
            "DELETE script_installs WHERE user_id = $p1 AND script_id = $p2 RETURN BEFORE",
        ),
        params![user.id, id],
    )?;
    Ok(())
}

pub fn boost(c: &Connection, user: &User, id: i64, b: BoostInput) -> Change<Script> {
    let s = visible(c, user, id)?;
    if !(1..=5).contains(&b.rating) {
        return Err(Refused::Bad("rating must be between 1 and 5".into()));
    }
    let review = b.review.trim();
    if review.chars().count() > MAX_REVIEW_CHARS {
        return Err(Refused::Bad(format!(
            "review is at most {MAX_REVIEW_CHARS} characters"
        )));
    }
    if !review.is_empty() {
        charts::check_text(review, MAX_REVIEW_CHARS)
            .map_err(|e| Refused::Bad(format!("review: {e}")))?;
    }
    let now = crate::db::now_ms();
    c.execute(
        q("INSERT INTO script_boosts (script_id, user_id, rating, review, created_ms, updated_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?5)
         ON CONFLICT (script_id, user_id) DO UPDATE SET rating = excluded.rating, review = excluded.review, updated_ms = excluded.updated_ms",
          "LET $r = (SELECT VALUE id FROM script_boosts WHERE script_id = $p1 AND user_id = $p2)[0];
         IF $r = NONE {
             CREATE script_boosts SET script_id = $p1, user_id = $p2, rating = $p3, review = $p4, created_ms = $p5, updated_ms = $p5
         } ELSE {
             UPDATE $r SET rating = $p3, review = $p4, updated_ms = $p5
         }"),
        params![id, user.id, b.rating, review, now],
    )?;
    Ok(s)
}

pub fn unboost(c: &Connection, user: &User, id: i64) -> Change<()> {
    c.execute(
        q(
            "DELETE FROM script_boosts WHERE script_id = ?1 AND user_id = ?2",
            "DELETE script_boosts WHERE script_id = $p1 AND user_id = $p2 RETURN BEFORE",
        ),
        params![id, user.id],
    )?;
    Ok(())
}

pub fn start_trial(c: &Connection, user: &User, id: i64) -> Change<i64> {
    let s = visible(c, user, id)?;
    if s.trial_days <= 0 {
        return Err(Refused::Bad("this script does not offer a trial".into()));
    }
    let now = crate::db::now_ms();
    let expires_ms = now + s.trial_days * 86_400_000;
    c.execute(
        q("INSERT INTO script_entitlements (script_id, user_id, kind, expires_ms, created_ms) VALUES (?1, ?2, 'trial', ?3, ?4)
         ON CONFLICT (script_id, user_id) DO NOTHING",
          "LET $r = (SELECT VALUE id FROM script_entitlements WHERE script_id = $p1 AND user_id = $p2)[0];
         IF $r = NONE {
             CREATE script_entitlements SET script_id = $p1, user_id = $p2, kind = 'trial', expires_ms = $p3, created_ms = $p4
         }"),
        params![id, user.id, expires_ms, now],
    )?;
    Ok(expires_ms)
}

const BUILTIN_SCRIPT_TAGS: &str = "levels,zones,price-action";

/// Idempotently seed built-in price-action / level Pine scripts into every
/// brand's Script Marketplace (owned by that tenant's active owner, Brand
/// visibility, Open tier). The open-source build ships none.
pub fn seed_trader_marketplace(c: &Connection) -> Result<usize> {
    let mut added = 0usize;
    let tenants = store::list_tenants(c)?;
    let builtin = talyon_pine::trader_scripts::trader_scripts();
    for t in tenants {
        let users = store::list_users(c, &t.id, "")?;
        let Some(owner) = users
            .into_iter()
            .find(|u| u.is_owner() && u.status == "active")
        else {
            continue;
        };
        for s in &builtin {
            let name = match check_name(s.name) {
                Ok(n) => n,
                Err(_) => continue,
            };
            let desc = check_description(s.description).unwrap_or_default();
            if name_taken(c, owner.id, &name, None)? {
                continue;
            }
            let cat = check_category(s.category).unwrap_or_else(|_| "Smart Money".into());
            let kind = ScriptKind::parse(s.kind);
            if insert(
                c,
                &owner,
                &name,
                &desc,
                Visibility::Brand,
                ScriptLanguage::Pine,
                kind,
                AccessTier::Open,
                0,
                0,
                &cat,
                BUILTIN_SCRIPT_TAGS,
                None,
                s.source,
            )
            .is_ok()
            {
                added += 1;
            }
        }
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_descriptions_sources_and_inputs_are_checked() {
        assert_eq!(check_name("  EMA cross "), Ok("EMA cross".into()));
        assert!(check_name("").is_err());
        assert!(check_name(&"x".repeat(61)).is_err());
        assert!(check_name("a\u{202E}b").is_err());
        assert!(check_description("Two lines\nare fine").is_ok());
        assert!(check_description("bell\u{7}").is_err());
        assert!(check_description(&"x".repeat(501)).is_err());
        assert!(check_source("hline(4000.0);").is_ok());
        assert_eq!(
            check_source("let a = 1;\nlet b = (;")
                .unwrap_err()
                .split(',')
                .next(),
            Some("line 2")
        );
        assert!(
            check_source(&format!("//{}", "x".repeat(MAX_SOURCE_BYTES)))
                .unwrap_err()
                .contains("64 KB")
        );
        assert!(check_source("   ").is_err());
        assert_eq!(
            detect_language("//@version=5\nindicator('Test')\nplot(ta.ema(close, 20))"),
            ScriptLanguage::Pine
        );
        assert!(
            check_source("//@version=5\nindicator('Test', overlay=true)\nplot(ta.ema(close, 20))")
                .is_ok()
        );
        let ok: Map<String, Value> =
            serde_json::from_value(json!({"Length": 14, "Show": true, "Colour": "#E0B25C"}))
                .unwrap();
        assert!(check_inputs(&ok).is_ok());
        for bad in [
            json!({"x": [1]}),
            json!({"x": {"y": 1}}),
            json!({"x": null}),
            json!({"x": "a\nb"}),
        ] {
            let m: Map<String, Value> = serde_json::from_value(bad.clone()).unwrap();
            assert!(check_inputs(&m).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_visibilities_are_the_surreal_ones() {
        for v in [
            Visibility::Private,
            Visibility::Followers,
            Visibility::Brand,
            Visibility::Public,
        ] {
            assert_eq!(Visibility::parse(v.as_str()), v);
        }
        assert_eq!(
            Visibility::parse("everyone"),
            Visibility::Private,
            "anything unknown is private"
        );
    }
}
