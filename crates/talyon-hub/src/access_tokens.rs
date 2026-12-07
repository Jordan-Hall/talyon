//! Access tokens: a member's own keys for tools that speak MCP (`api/mcp.rs`).
//!
//! A token opens `/v1/mcp` and nothing else, except that a paired computer's
//! also opens `/v1/computer/ws` (`computers`). Only its SHA-256 is stored; the
//! token itself is shown once. Changing the password, signing out everywhere,
//! a reset and a ban all delete a member's tokens (`store`).

use serde::Serialize;

use crate::storage::{Connection, OptionalExtension, Result, params, q};
use crate::store::{self, User};

pub const PREFIX: &str = "gdt_";
pub const MAX_PER_USER: usize = 10;
pub const MAX_DAYS: i64 = 365;
pub const CALLS_PER_MINUTE: u32 = 120;
pub const CHANGES_PER_HOUR: u32 = 20;
const DAY_MS: i64 = 86_400_000;

/// What a token may do, in the order the website lists them.
pub const SCOPES: &[&str] = &["read", "settings", "views", "alerts", "disarm"];

#[derive(Debug, Clone, Serialize)]
pub struct AccessToken {
    pub id: i64,
    pub name: String,
    pub scopes: Vec<String>,
    pub created_ms: i64,
    pub expires_ms: i64,
    pub last_used_ms: Option<i64>,
}

/// Who a presented token belongs to.
#[derive(Debug, Clone)]
pub struct Holder {
    pub user: User,
    pub token: AccessToken,
}

impl Holder {
    pub fn may(&self, scope: &str) -> bool {
        self.token.scopes.iter().any(|s| s == scope)
    }
}

type Raw = (i64, String, String, i64, i64, Option<i64>);

fn token((id, name, scopes, created_ms, expires_ms, last_used_ms): Raw) -> AccessToken {
    AccessToken {
        id,
        name,
        scopes: scopes.split(',').map(str::to_string).collect(),
        created_ms,
        expires_ms,
        last_used_ms,
    }
}

/// A member's live tokens, newest first.
pub fn list(c: &Connection, user: i64, now_ms: i64) -> Result<Vec<AccessToken>> {
    let mut st = c.prepare(q(
        "SELECT id, name, scopes, created_ms, expires_ms, last_used_ms FROM access_tokens WHERE user_id = ?1 AND expires_ms > ?2 ORDER BY id DESC",
        "SELECT VALUE [id, name, scopes, created_ms, expires_ms, last_used_ms] FROM access_tokens WHERE user_id = $p1 AND expires_ms > $p2 ORDER BY id DESC",
    ))?;
    let rows = st.query_map(params![user, now_ms], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
        ))
    })?;
    rows.map(|r| r.map(token)).collect()
}

/// The new token (shown once) and its id; `Err(reason)` inside when refused.
pub fn create(
    c: &Connection,
    user: &User,
    name: &str,
    scopes: &[String],
    days: i64,
    now_ms: i64,
) -> Result<std::result::Result<(String, i64), String>> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Ok(Err("give the token a name of up to 60 letters".into()));
    }
    if !(1..=MAX_DAYS).contains(&days) {
        return Ok(Err(format!("a token lasts 1 to {MAX_DAYS} days")));
    }
    if let Some(bad) = scopes.iter().find(|s| !SCOPES.contains(&s.as_str())) {
        return Ok(Err(format!("unknown permission: {bad}")));
    }
    let wanted: Vec<&str> = SCOPES
        .iter()
        .copied()
        .filter(|s| *s == "read" || scopes.iter().any(|w| w == s))
        .collect();
    if list(c, user.id, now_ms)?.len() >= MAX_PER_USER {
        return Ok(Err(format!(
            "you have {MAX_PER_USER} access tokens; delete one first"
        )));
    }
    insert(c, user, name, &wanted, days, now_ms).map(Ok)
}

/// A paired computer's token: it reads, and it waits to be asked. Only pairing makes one.
pub fn create_computer(
    c: &Connection,
    user: &User,
    name: &str,
    now_ms: i64,
) -> Result<std::result::Result<(String, i64), String>> {
    if list(c, user.id, now_ms)?.len() >= MAX_PER_USER {
        return Ok(Err(format!(
            "you have {MAX_PER_USER} access tokens; delete one first"
        )));
    }
    insert(
        c,
        user,
        name,
        &["read", crate::computers::SCOPE],
        MAX_DAYS,
        now_ms,
    )
    .map(Ok)
}

fn insert(
    c: &Connection,
    user: &User,
    name: &str,
    wanted: &[&str],
    days: i64,
    now_ms: i64,
) -> Result<(String, i64)> {
    let secret = format!("{PREFIX}{}", crate::auth::random_token(32));
    c.execute(
        q("INSERT INTO access_tokens (user_id, tenant_id, token_hash, name, scopes, created_ms, expires_ms) VALUES (?1,?2,?3,?4,?5,?6,?7)",
          "CREATE type::record('access_tokens', $id) SET user_id = $p1, tenant_id = $p2, token_hash = $p3, name = $p4, scopes = $p5, created_ms = $p6, expires_ms = $p7")
        .new_id("access_tokens"),
        params![user.id, user.tenant_id, crate::auth::sha256(secret.as_bytes()), name, wanted.join(","), now_ms, now_ms + days * DAY_MS],
    )?;
    let id = list(c, user.id, now_ms)?.first().map(|t| t.id).unwrap_or(0);
    Ok((secret, id))
}

pub fn delete(c: &Connection, user: i64, id: i64) -> Result<bool> {
    Ok(c.execute(
        q("DELETE FROM access_tokens WHERE id = ?1 AND user_id = ?2",
          "DELETE access_tokens WHERE id = type::record('access_tokens', $p1) AND user_id = $p2 RETURN BEFORE"),
        params![id, user],
    )? > 0)
}

pub fn delete_all(c: &Connection, user: i64) -> Result<()> {
    c.execute(
        q(
            "DELETE FROM access_tokens WHERE user_id = ?1",
            "DELETE access_tokens WHERE user_id = $p1 RETURN BEFORE",
        ),
        [user],
    )?;
    Ok(())
}

/// Tokens past their date, for the retention timer.
pub fn delete_expired(c: &Connection, now_ms: i64) -> Result<usize> {
    c.execute(
        q(
            "DELETE FROM access_tokens WHERE expires_ms <= ?1",
            "DELETE access_tokens WHERE expires_ms <= $p1 RETURN BEFORE",
        ),
        [now_ms],
    )
}

/// The member behind a presented token, as the database stands now: the token
/// live, the member active with their own password, their brand active.
pub fn holder(c: &Connection, presented: &str, now_ms: i64) -> Result<Option<Holder>> {
    if !presented.starts_with(PREFIX) || presented.len() > 200 {
        return Ok(None);
    }
    let found = c
        .query_row(
            q("SELECT user_id, id, name, scopes, created_ms, expires_ms, last_used_ms FROM access_tokens WHERE token_hash = ?1 AND expires_ms > ?2",
              "SELECT VALUE [user_id, id, name, scopes, created_ms, expires_ms, last_used_ms] FROM access_tokens WHERE token_hash = $p1 AND expires_ms > $p2"),
            params![crate::auth::sha256(presented.as_bytes()), now_ms],
            |r| Ok((r.get::<_, i64>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))),
        )
        .optional()?;
    let Some((user, raw)) = found else {
        return Ok(None);
    };
    let token = token(raw);
    let Some(user) = store::user_by_id(c, user)?.filter(|u| u.active() && !u.must_change_password)
    else {
        return Ok(None);
    };
    if !store::tenant(c, &user.tenant_id)?.is_some_and(|t| t.active()) {
        return Ok(None);
    }
    // Once a minute is enough to show when it was last used.
    if token.last_used_ms.map_or(true, |t| now_ms - t >= 60_000) {
        c.execute(
            q("UPDATE access_tokens SET last_used_ms = ?1 WHERE id = ?2", "UPDATE access_tokens SET last_used_ms = $p1 WHERE id = type::record('access_tokens', $p2)"),
            params![now_ms, token.id],
        )?;
    }
    Ok(Some(Holder { user, token }))
}
