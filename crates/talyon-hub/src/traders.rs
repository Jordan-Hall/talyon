//! "Meet the traders": a provider's profile (headline, bio, specialities,
//! avatar, learning notes) and their learning path, an ordered list of
//! courses, lessons, links and notes. Follow is the existing `/v1/follows`.
//!
//! A trader is a user staff marked `provider` (`PATCH /v1/admin/users/{id}
//! {provider: true}`), active and not removed. Members of their brand see
//! them; nobody else does. A provider edits their own profile; holders of
//! `traders.manage` edit anyone's in their brand (a profile may be prepared
//! before its user is made a provider; it shows once they are).

use crate::storage::{Connection, OptionalExtension, params, q};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::charts::{self, Change, Refused};
use crate::community;
use crate::store::{self, User};

pub const MAX_AVATAR: usize = 512 * 1024;
pub const MAX_PATH_ITEMS: usize = 30;
pub const MAX_SPECIALITIES: usize = 8;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Profile {
    pub headline: String,
    pub bio: String,
    pub specialities: Vec<String>,
    pub learning_notes: String,
    pub has_avatar: bool,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathItem {
    /// course, lesson, link or note.
    pub kind: String,
    pub title: String,
    /// An https link (for a link, or a course or lesson outside the hub).
    #[serde(default)]
    pub url: String,
    /// A hub course or lesson id, once learning is in the hub.
    #[serde(default)]
    pub course_id: String,
    #[serde(default)]
    pub note: String,
}

pub fn profile(c: &Connection, user: i64) -> crate::storage::Result<Option<Profile>> {
    c.query_row(
        q("SELECT headline, bio, specialities, learning_notes, avatar IS NOT NULL, updated_ms FROM trader_profiles WHERE user_id = ?1",
          "SELECT VALUE [headline, bio, specialities, learning_notes, avatar != NONE, updated_ms] FROM trader_profiles WHERE user_id = $p1"),
        [user],
        |r| {
            Ok(Profile {
                headline: r.get(0)?,
                bio: r.get(1)?,
                specialities: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                learning_notes: r.get(3)?,
                has_avatar: r.get(4)?,
                updated_ms: r.get(5)?,
            })
        },
    )
    .optional()
}

pub fn path(c: &Connection, user: i64) -> crate::storage::Result<Vec<PathItem>> {
    let mut st = c.prepare(q(
        "SELECT kind, title, url, course_id, note FROM trader_path WHERE user_id = ?1 ORDER BY position",
        "SELECT VALUE [kind, title, url, course_id, note] FROM trader_path WHERE user_id = $p1 ORDER BY position",
    ))?;
    let rows = st.query_map([user], |r| {
        Ok(PathItem {
            kind: r.get(0)?,
            title: r.get(1)?,
            url: r.get(2)?,
            course_id: r.get(3)?,
            note: r.get(4)?,
        })
    })?;
    rows.collect()
}

fn avatar_url(id: i64) -> String {
    format!("/v1/traders/{id}/avatar")
}

/// A trader as members see them. `full` adds the bio, notes and path.
pub fn view(c: &Connection, viewer: &User, t: &User, full: bool) -> crate::storage::Result<Value> {
    let p = profile(c, t.id)?.unwrap_or_default();
    let mut v = json!({
        "id": t.id,
        "name": t.name,
        "headline": p.headline,
        "specialities": p.specialities,
        "avatar_url": p.has_avatar.then(|| avatar_url(t.id)),
        "followers": charts::follower_count(c, t.id)?,
        "following": charts::follows(c, viewer.id, t.id)?,
    });
    if full {
        v["bio"] = json!(p.bio);
        v["learning_notes"] = json!(p.learning_notes);
        v["path"] = json!(path(c, t.id)?);
        v["updated_ms"] = json!(p.updated_ms);
    }
    Ok(v)
}

fn is_trader(u: &User) -> bool {
    u.provider && charts::in_good_standing(u)
}

/// The traders of `viewer`'s brand, by name.
pub fn list(c: &Connection, viewer: &User) -> crate::storage::Result<Vec<Value>> {
    let mut st = c.prepare(q(
        "SELECT id FROM users WHERE tenant_id = ?1 AND provider = 1 ORDER BY name, id",
        "SELECT VALUE id FROM users WHERE tenant_id = $p1 AND provider = 1 ORDER BY name, id",
    ))?;
    let ids = st
        .query_map([&viewer.tenant_id], |r| r.get::<_, i64>(0))?
        .collect::<crate::storage::Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for id in ids {
        let Some(u) = store::user_in(c, &viewer.tenant_id, id)? else {
            continue;
        };
        if is_trader(&u) {
            out.push(view(c, viewer, &u, false)?);
        }
    }
    Ok(out)
}

/// One trader of `viewer`'s brand, or not found.
pub fn trader(c: &Connection, viewer: &User, id: i64) -> Change<User> {
    store::user_in(c, &viewer.tenant_id, id)?
        .filter(is_trader)
        .ok_or(Refused::NotFound)
}

pub fn avatar(
    c: &Connection,
    tenant: &str,
    id: i64,
) -> crate::storage::Result<Option<(String, Vec<u8>)>> {
    c.query_row(
        q("SELECT avatar_type, avatar FROM trader_profiles WHERE user_id = ?1 AND tenant_id = ?2 AND avatar IS NOT NULL",
          "SELECT VALUE [avatar_type, avatar] FROM trader_profiles WHERE user_id = $p1 AND tenant_id = $p2 AND avatar != NONE"),
        params![id, tenant],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

// ---- changes -----------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilePatch {
    pub headline: Option<String>,
    pub bio: Option<String>,
    pub specialities: Option<Vec<String>>,
    pub learning_notes: Option<String>,
    /// The whole path, in order; replaces the one there.
    pub path: Option<Vec<PathItem>>,
}

fn ensure(c: &Connection, tenant: &str, user: i64) -> crate::storage::Result<()> {
    c.execute(
        q("INSERT OR IGNORE INTO trader_profiles (user_id, tenant_id, updated_ms) VALUES (?1, ?2, ?3)",
          "IF count(SELECT VALUE id FROM trader_profiles WHERE user_id = $p1) = 0 {
               CREATE trader_profiles SET user_id = $p1, tenant_id = $p2, updated_ms = $p3
           } ELSE { [] }"),
        params![user, tenant, crate::db::now_ms()],
    )?;
    Ok(())
}

fn check_item(i: PathItem) -> Result<PathItem, String> {
    let kind = i.kind.trim().to_ascii_lowercase();
    if !matches!(kind.as_str(), "course" | "lesson" | "link" | "note") {
        return Err("a path item's kind is course, lesson, link or note".into());
    }
    let url = community::url(&i.url, "a path item's url")?;
    if kind == "link" && url.is_empty() {
        return Err("a link needs its url".into());
    }
    let course_id = i.course_id.trim().to_string();
    if course_id.len() > 64
        || !course_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("a course_id is up to 64 letters, digits, - or _".into());
    }
    Ok(PathItem {
        kind,
        title: community::line(&i.title, 1, 120, "a path item's title")?,
        url,
        course_id,
        note: community::lines(&i.note, 1000, "a path item's note")?,
    })
}

/// Change `user`'s profile (a member of `tenant`).
pub fn update(c: &Connection, tenant: &str, user: i64, p: ProfilePatch) -> Change<()> {
    store::user_in(c, tenant, user)?.ok_or(Refused::NotFound)?;
    let bad = Refused::Bad;
    let headline = p
        .headline
        .map(|t| community::line(&t, 0, 120, "a headline"))
        .transpose()
        .map_err(bad)?;
    let bio = p
        .bio
        .map(|t| community::lines(&t, 4000, "a bio"))
        .transpose()
        .map_err(bad)?;
    let specialities = p
        .specialities
        .map(|s| community::labels(&s, MAX_SPECIALITIES, 30, "specialities"))
        .transpose()
        .map_err(bad)?
        .map(|s| serde_json::to_string(&s).expect("a list serialises"));
    let notes = p
        .learning_notes
        .map(|t| community::lines(&t, 8000, "learning notes"))
        .transpose()
        .map_err(bad)?;
    let path = match p.path {
        Some(items) if items.len() > MAX_PATH_ITEMS => {
            return Err(Refused::Bad(format!(
                "a path is at most {MAX_PATH_ITEMS} items"
            )));
        }
        Some(items) => Some(
            items
                .into_iter()
                .map(check_item)
                .collect::<Result<Vec<_>, _>>()
                .map_err(bad)?,
        ),
        None => None,
    };
    ensure(c, tenant, user)?;
    c.execute(
        q("UPDATE trader_profiles SET headline = COALESCE(?2, headline), bio = COALESCE(?3, bio), specialities = COALESCE(?4, specialities),
            learning_notes = COALESCE(?5, learning_notes), updated_ms = ?6 WHERE user_id = ?1",
          "UPDATE trader_profiles SET headline = $p2 ?? headline, bio = $p3 ?? bio, specialities = $p4 ?? specialities,
            learning_notes = $p5 ?? learning_notes, updated_ms = $p6 WHERE user_id = $p1"),
        params![user, headline, bio, specialities, notes, crate::db::now_ms()],
    )?;
    if let Some(items) = path {
        c.execute(
            q(
                "DELETE FROM trader_path WHERE user_id = ?1",
                "DELETE trader_path WHERE user_id = $p1",
            ),
            [user],
        )?;
        for (i, it) in items.iter().enumerate() {
            c.execute(
                q("INSERT INTO trader_path (user_id, position, kind, title, url, course_id, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                  "CREATE trader_path SET user_id = $p1, position = $p2, kind = $p3, title = $p4, url = $p5, course_id = $p6, note = $p7"),
                params![user, i as i64, it.kind, it.title, it.url, it.course_id, it.note],
            )?;
        }
    }
    Ok(())
}

pub fn set_avatar(
    c: &Connection,
    tenant: &str,
    user: i64,
    bytes: &[u8],
    declared: &str,
) -> Change<String> {
    store::user_in(c, tenant, user)?.ok_or(Refused::NotFound)?;
    let kind = community::image(bytes, declared, MAX_AVATAR).map_err(Refused::Bad)?;
    ensure(c, tenant, user)?;
    c.execute(
        q("UPDATE trader_profiles SET avatar_type = ?2, avatar = ?3, updated_ms = ?4 WHERE user_id = ?1",
          "UPDATE trader_profiles SET avatar_type = $p2, avatar = $p3, updated_ms = $p4 WHERE user_id = $p1"),
        params![user, kind, bytes, crate::db::now_ms()],
    )?;
    Ok(avatar_url(user))
}

pub fn remove_avatar(c: &Connection, tenant: &str, user: i64) -> Change<()> {
    store::user_in(c, tenant, user)?.ok_or(Refused::NotFound)?;
    c.execute(
        q("UPDATE trader_profiles SET avatar_type = NULL, avatar = NULL, updated_ms = ?2 WHERE user_id = ?1",
          "UPDATE trader_profiles SET avatar_type = NONE, avatar = NONE, updated_ms = $p2 WHERE user_id = $p1"),
        params![user, crate::db::now_ms()],
    )?;
    Ok(())
}

/// A profile as its owner or staff edit it: everything, with whether it shows.
pub fn editable(c: &Connection, t: &User) -> crate::storage::Result<Value> {
    let p = profile(c, t.id)?.unwrap_or_default();
    Ok(json!({
        "id": t.id,
        "name": t.name,
        "provider": t.provider,
        "listed": is_trader(t),
        "headline": p.headline,
        "bio": p.bio,
        "specialities": p.specialities,
        "learning_notes": p.learning_notes,
        "avatar_url": p.has_avatar.then(|| avatar_url(t.id)),
        "path": path(c, t.id)?,
        "updated_ms": p.updated_ms,
    }))
}
