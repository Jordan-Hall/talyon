//! A brand's administration: users and their roles, custom roles, MT5
//! accounts, grants, channel labels,
//! native profiles, push devices, branding and the audit log.
//!
//! The capability each endpoint needs is declared in `api::routes` and
//! checked before the handler runs; the handler gets an [`Actor`] naming the
//! one tenant it acts on, and every query is scoped to it (an id from another
//! brand reads as "not found"). On top of the capability, the rules that
//! stop privilege escalation live here: nobody touches a user or role above
//! their own, hands out a capability they lack, or removes the last owner.
//! Every change goes in the brand's audit log; no secret is ever put there.

use crate::storage::Connection;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State as AxState};
use axum::http::HeaderMap;
use axum::response::Html;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Actor, ApiError, ApiResult, State, make_user};
use crate::caps::{self, Cap, Scope};
use crate::store::{self, RoleRow, User};
use crate::surreal::Key;
use crate::{entitle, profiles};

#[derive(Deserialize)]
pub struct Search {
    #[serde(default)]
    q: String,
}

/// A user of the acting tenant that the actor may change: not above them.
pub(super) fn touchable(c: &Connection, a: &Actor, id: i64) -> ApiResult<(User, RoleRow)> {
    let user = store::user_in(c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    let role = store::role_by_id(c, user.role_id)?.ok_or_else(ApiError::not_found)?;
    if caps::above(&role.capabilities, role.is_owner(), &a.holder()) {
        return Err(ApiError::forbid("that user's role is above yours"));
    }
    Ok((user, role))
}

/// A role of the acting tenant the actor may hand out or edit.
fn usable_role(c: &Connection, a: &Actor, key: &str) -> ApiResult<RoleRow> {
    let role = store::role_by_key(c, &a.tenant, key)?
        .ok_or_else(|| ApiError::bad(format!("no role {key}")))?;
    if caps::above(&role.capabilities, role.is_owner(), &a.holder()) {
        return Err(ApiError::forbid("that role is above yours"));
    }
    Ok(role)
}

fn last_owner_guard(c: &Connection, tenant: &str, user: &User) -> ApiResult<()> {
    if user.is_owner() && user.active() && store::count_owners(c, tenant)? <= 1 {
        return Err(ApiError::conflict(
            "the brand's last owner cannot be demoted or disabled",
        ));
    }
    Ok(())
}

pub async fn users(
    AxState(hub): AxState<State>,
    a: Actor,
    Query(q): Query<Search>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"users": store::list_users(&c, &a.tenant, &q.q)?}),
    ))
}

pub async fn user(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let user = store::user_in(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({
        "user": user,
        "capabilities": store::caps_of_user(&c, &user)?,
        "accounts": store::accounts_of(&c, id)?,
        "grants": store::grants_of(&c, id)?,
        "entitled_channels": entitle::channels_for(&c, id)?,
        "connected_streams": hub.fanout.connected(id),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewUser {
    email: String,
    #[serde(default)]
    name: String,
    /// A role key; customer when absent. Anything else needs users.promote.
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    telegram: String,
}

/// Make a login in this tenant. The answer carries a one-time password for
/// staff to hand over; the user changes it with `/v1/me/password`.
pub async fn create_user(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(req): Json<NewUser>,
) -> ApiResult<Json<Value>> {
    let key = req.role.clone().unwrap_or_else(|| caps::CUSTOMER.into());
    {
        let c = hub.db.lock().unwrap();
        if key != caps::CUSTOMER && !a.has(Cap::UsersPromote) {
            return Err(ApiError::forbid(
                "giving a new user a role other than customer needs users.promote",
            ));
        }
        usable_role(&c, &a, &key)?;
    }
    let (id, temporary) = make_user(&hub, &a.tenant, &req.email, &req.name, &key).await?;
    let c = hub.db.lock().unwrap();
    if !req.telegram.is_empty() {
        store::set_user_fields(&c, &a.tenant, id, None, None, Some(req.telegram.trim()))?;
    }
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "user.create",
        &format!("user:{id}"),
        json!({"email": req.email, "role": key}),
    )?;
    Ok(Json(
        json!({"user": store::user_in(&c, &a.tenant, id)?, "temporary_password": temporary}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserPatch {
    name: Option<String>,
    /// "active" | "disabled"
    status: Option<String>,
    telegram: Option<String>,
    /// A provider marks charts under the brand's "providers can share" switch.
    provider: Option<bool>,
}

/// Rename, disable or re-enable a user no higher than yourself, or make them
/// a provider. A role change is `PUT /v1/admin/users/{id}/role`.
pub async fn update_user(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(p): Json<UserPatch>,
) -> ApiResult<Json<Value>> {
    if let Some(st) = &p.status {
        if !matches!(st.as_str(), "active" | "disabled") {
            return Err(ApiError::bad("status must be active or disabled"));
        }
    }
    let c = hub.db.lock().unwrap();
    let (target, _) = touchable(&c, &a, id)?;
    if p.status.as_deref() == Some("disabled") {
        last_owner_guard(&c, &a.tenant, &target)?;
    }
    store::set_user_fields(
        &c,
        &a.tenant,
        id,
        p.name.as_deref().map(str::trim),
        p.status.as_deref(),
        p.telegram.as_deref().map(str::trim),
    )?;
    if let Some(provider) = p.provider {
        store::set_user_provider(&c, &a.tenant, id, provider)?;
    }
    if p.status.as_deref() == Some("disabled") {
        store::revoke_user_sessions(&c, id)?;
        hub.fanout.disconnect(id);
    }
    hub.mirror.note(Key::User(id));
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "user.update",
        &format!("user:{id}"),
        json!({"name": p.name, "status": p.status, "telegram": p.telegram, "provider": p.provider}),
    )?;
    Ok(Json(json!({"user": store::user_in(&c, &a.tenant, id)?})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleAssign {
    role: String,
}

/// Email a user a password reset code. Only for users no higher than you.
pub async fn send_reset(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let target = {
        let c = hub.db.lock().unwrap();
        touchable(&c, &a, id)?.0
    };
    super::security::admin_send_reset(&hub, &target, a.id()).await?;
    Ok(Json(json!({"ok": true})))
}

/// Turn off a user's two-step sign-in (a lost phone). Only for users no
/// higher than you; a platform owner is reset from the command line.
pub async fn reset_two_factor(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let target = {
        let c = hub.db.lock().unwrap();
        let (target, role) = touchable(&c, &a, id)?;
        if role.is_owner()
            && target.tenant_id == store::platform_tenant(&c)?.id
            && target.id != a.id()
        {
            return Err(ApiError::forbid(
                "a platform owner's two-step sign-in is reset from the hub's command line",
            ));
        }
        target
    };
    super::security::admin_clear_two_factor(&hub, &target, a.id())?;
    Ok(Json(json!({"ok": true})))
}

/// Promote or demote: give a user no higher than you a role no higher than
/// yours. Takes effect on the user's next request.
pub async fn assign_role(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(r): Json<RoleAssign>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let (target, from) = touchable(&c, &a, id)?;
    let to = usable_role(&c, &a, &r.role)?;
    if from.id != to.id && !to.is_owner() {
        last_owner_guard(&c, &a.tenant, &target)?;
    }
    store::set_user_role(&c, &a.tenant, id, to.id)?;
    hub.mirror.note(Key::User(id));
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "user.role",
        &format!("user:{id}"),
        json!({"from": from.key, "to": to.key}),
    )?;
    Ok(Json(
        json!({"user": store::user_in(&c, &a.tenant, id)?, "capabilities": to.capabilities}),
    ))
}

pub async fn revoke_sessions(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    touchable(&c, &a, id)?;
    store::revoke_user_sessions(&c, id)?;
    hub.fanout.disconnect(id);
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "user.sessions_revoked",
        &format!("user:{id}"),
        json!({}),
    )?;
    Ok(Json(json!({"ok": true})))
}

pub async fn grants(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    store::user_in(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(
        json!({"grants": store::grants_of(&c, id)?, "entitled_channels": entitle::channels_for(&c, id)?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantReq {
    /// true grants the channel; false takes it away.
    allow: bool,
}

pub async fn set_grant(
    AxState(hub): AxState<State>,
    a: Actor,
    Path((id, channel)): Path<(i64, i64)>,
    Json(g): Json<GrantReq>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    store::user_in(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    // Only a channel the platform offers this tenant can be handed out.
    store::offer_of(&c, &a.tenant, channel)?.ok_or_else(ApiError::not_found)?;
    store::set_grant(&c, id, channel, g.allow)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        if g.allow { "grant.allow" } else { "grant.deny" },
        &format!("user:{id}"),
        json!({"channel": channel}),
    )?;
    Ok(Json(
        json!({"entitled_channels": entitle::channels_for(&c, id)?}),
    ))
}

pub async fn remove_grant(
    AxState(hub): AxState<State>,
    a: Actor,
    Path((id, channel)): Path<(i64, i64)>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    store::user_in(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    store::remove_grant(&c, id, channel)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "grant.remove",
        &format!("user:{id}"),
        json!({"channel": channel}),
    )?;
    Ok(Json(
        json!({"entitled_channels": entitle::channels_for(&c, id)?}),
    ))
}

pub async fn devices(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    store::user_in(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({"devices": store::devices_of(&c, id)?})))
}

/// What a member's phone saw, newest first (crate::device_logs).
pub async fn device_logs(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Query(f): Query<crate::device_logs::Filter>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    store::user_in(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({"logs": crate::device_logs::list(&c, id, &f)?})))
}

pub async fn delete_device(
    AxState(hub): AxState<State>,
    a: Actor,
    Path((id, device)): Path<(i64, i64)>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    store::user_in(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    if !store::devices_of(&c, id)?.iter().any(|d| d.id == device) {
        return Err(ApiError::not_found());
    }
    store::delete_device(&c, device)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "device.delete",
        &format!("user:{id}"),
        json!({"device": device}),
    )?;
    Ok(Json(json!({"ok": true})))
}

// ---- roles -----------------------------------------------------------------

pub async fn roles(AxState(hub): AxState<State>, a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let list: Vec<Value> = store::roles_of(&c, &a.tenant)?
        .into_iter()
        .map(|r| {
            let editable = !r.is_owner() && !caps::above(&r.capabilities, false, &a.holder());
            let users = store::users_with_role(&c, r.id).unwrap_or(0);
            json!({"key": r.key, "name": r.name, "builtin": r.builtin, "capabilities": r.capabilities, "users": users, "editable_by_you": editable})
        })
        .collect();
    Ok(Json(json!({"roles": list})))
}

/// Capabilities named in a request, each one the actor holds and the
/// acting tenant may hold.
fn grantable(c: &Connection, a: &Actor, names: &[String]) -> ApiResult<Vec<Cap>> {
    let platform = store::tenant(c, &a.tenant)?.is_some_and(|t| t.platform);
    let mut out = Vec::new();
    for n in names {
        let cap = Cap::parse(n).ok_or_else(|| ApiError::bad(format!("unknown capability {n}")))?;
        if !a.has(cap) {
            return Err(ApiError::forbid(format!(
                "you cannot grant {n}, which you do not hold"
            )));
        }
        if cap.scope() == Scope::Platform && !platform {
            return Err(ApiError::bad(format!(
                "{n} is a platform capability; only the platform's roles may hold it"
            )));
        }
        if !out.contains(&cap) {
            out.push(cap);
        }
    }
    out.sort();
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRole {
    key: String,
    name: String,
    capabilities: Vec<String>,
}

pub async fn create_role(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(r): Json<NewRole>,
) -> ApiResult<Json<Value>> {
    let key = r.key.trim().to_lowercase();
    if !(2..=40).contains(&key.len())
        || !key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(ApiError::bad(
            "key must be 2-40 lowercase letters, digits or _",
        ));
    }
    let name = r.name.trim();
    if name.is_empty() || name.len() > 60 {
        return Err(ApiError::bad("a name of at most 60 characters is required"));
    }
    let c = hub.db.lock().unwrap();
    let caps = grantable(&c, &a, &r.capabilities)?;
    store::create_role(&c, &a.tenant, &key, name, &caps, false)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "role.create",
        &format!("role:{key}"),
        json!({"name": name, "capabilities": caps}),
    )?;
    Ok(Json(
        json!({"role": store::role_by_key(&c, &a.tenant, &key)?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RolePatch {
    name: Option<String>,
    capabilities: Option<Vec<String>>,
}

/// Rename a role or change its capabilities. The owner role cannot be
/// edited; any other role only by someone it is not above, and only with
/// capabilities they hold.
pub async fn update_role(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(key): Path<String>,
    Json(p): Json<RolePatch>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let role = store::role_by_key(&c, &a.tenant, &key)?.ok_or_else(ApiError::not_found)?;
    if role.is_owner() {
        return Err(ApiError::forbid(
            "the owner role always holds everything and cannot be edited",
        ));
    }
    if caps::above(&role.capabilities, false, &a.holder()) {
        return Err(ApiError::forbid("that role is above yours"));
    }
    // Sign-up hands out the customer role to anyone, so a capability put on
    // it would go to every stranger who registers.
    if role.builtin && role.key == caps::CUSTOMER && p.capabilities.is_some() {
        return Err(ApiError::forbid(
            "the customer role has no capabilities: anyone who signs up gets it; make a custom role instead",
        ));
    }
    if let Some(name) = &p.name {
        let name = name.trim();
        if name.is_empty() || name.len() > 60 {
            return Err(ApiError::bad("a name of at most 60 characters is required"));
        }
        store::rename_role(&c, role.id, name)?;
    }
    let mut detail = json!({"name": p.name, "from": role.capabilities});
    if let Some(names) = &p.capabilities {
        let caps = grantable(&c, &a, names)?;
        store::set_role_caps(&c, role.id, &caps)?;
        // Whether a custom role counts as staff turns on its capabilities.
        hub.mirror.resync();
        detail["to"] = json!(caps);
    }
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "role.update",
        &format!("role:{key}"),
        detail,
    )?;
    Ok(Json(
        json!({"role": store::role_by_key(&c, &a.tenant, &key)?}),
    ))
}

pub async fn delete_role(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(key): Path<String>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let role = store::role_by_key(&c, &a.tenant, &key)?.ok_or_else(ApiError::not_found)?;
    if role.builtin {
        return Err(ApiError::forbid("built-in roles cannot be deleted"));
    }
    if caps::above(&role.capabilities, false, &a.holder()) {
        return Err(ApiError::forbid("that role is above yours"));
    }
    if store::users_with_role(&c, role.id)? > 0 {
        return Err(ApiError::conflict("move its users to another role first"));
    }
    store::delete_role(&c, role.id)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "role.delete",
        &format!("role:{key}"),
        json!({"capabilities": role.capabilities}),
    )?;
    Ok(Json(json!({"ok": true})))
}

// ---- MT5 accounts -------------------------------------------------------------

/// The brand's registered MT5 accounts. An old `?state=` filter is ignored.
pub async fn accounts(AxState(hub): AxState<State>, a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"accounts": store::list_accounts(&c, &a.tenant)?}),
    ))
}

// ---- channels, profiles, branding, audit -----------------------------------

/// The channels the platform offers this tenant, and how each is handed out.
pub async fn channels(AxState(hub): AxState<State>, a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(json!({"channels": store::offers(&c, &a.tenant)?})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelReq {
    /// Only "grant" (customers granted it). The old "ib" is accepted from
    /// older apps and saved as "grant".
    access: Option<String>,
    /// The name this brand's customers see; blank keeps the channel's own.
    label: Option<String>,
}

pub async fn set_channel(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(r): Json<ChannelReq>,
) -> ApiResult<Json<Value>> {
    if r.access
        .as_deref()
        .is_some_and(|a| !matches!(a, "grant" | "ib"))
    {
        return Err(ApiError::bad("access must be grant"));
    }
    let c = hub.db.lock().unwrap();
    let cur = store::offer_of(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    let access = "grant";
    let label: String = r
        .label
        .unwrap_or(cur.label)
        .trim()
        .chars()
        .take(80)
        .collect();
    store::offer(&c, &a.tenant, id, access, &label)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "channel.set",
        &format!("channel:{id}"),
        json!({"access": access, "label": label}),
    )?;
    Ok(Json(
        json!({"channel": store::offer_of(&c, &a.tenant, id)?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrailingReq {
    trailing_allowed: bool,
}

/// `PUT /v1/admin/channels/:id/trailing`: allow or forbid trailing stops on
/// one of the caller's brand's channels. Off: members' phones lock their
/// trailing controls for that channel's trades and the engine never trails
/// them. Another brand's policy for the same channel is its own.
pub async fn set_trailing(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(r): Json<TrailingReq>,
) -> ApiResult<Json<Value>> {
    {
        let c = hub.db.lock().unwrap();
        if !store::set_trailing_allowed(&c, &a.tenant, id, r.trailing_allowed)? {
            return Err(ApiError::not_found());
        }
        store::audit(
            &c,
            &a.tenant,
            Some(a.id()),
            "channel.trailing",
            &format!("channel:{id}"),
            json!({"trailing_allowed": r.trailing_allowed}),
        )?;
    }
    hub.mirror.note(Key::ChannelPolicy(a.tenant.clone(), id));
    Ok(Json(
        json!({"channel_id": id, "trailing_allowed": r.trailing_allowed}),
    ))
}

pub async fn profiles(AxState(hub): AxState<State>, a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"profiles": store::list_profiles(&c, &a.tenant)?}),
    ))
}

/// Store a native profile for a server, for this tenant: a template
/// `{server, address, client_build, server_build, environment, broker?}` or a
/// bundle exported on the desk `{address, profile}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilePutReview {
    expected_updated_ms: Option<i64>,
    expect_absent: Option<bool>,
}

pub async fn put_profile(
    AxState(hub): AxState<State>,
    a: Actor,
    Query(review): Query<ProfilePutReview>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    if !matches!(
        (review.expect_absent, review.expected_updated_ms),
        (Some(true), None) | (None, Some(0..))
    ) {
        return Err(ApiError::bad(
            "Review an absent profile or its exact update timestamp before importing",
        ));
    }
    let (server, t) = profiles::from_upload(&v).map_err(ApiError::bad)?;
    let broker = v
        .get("broker")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let (nonce, ct) =
        profiles::seal(&hub.profile_key, &a.tenant, &server, &t).map_err(ApiError::bad)?;
    let c = hub.db.lock().unwrap();
    if !store::put_profile_reviewed(
        &c,
        &a.tenant,
        &server,
        &broker,
        &nonce,
        &ct,
        a.id(),
        review.expected_updated_ms,
    )? {
        return Err(ApiError::conflict(
            "The broker profile changed. Refresh and review the import again.",
        ));
    }
    Ok(Json(json!({"server": server, "broker": broker})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileDeleteReview {
    expected_updated_ms: i64,
}

pub async fn delete_profile(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(server): Path<String>,
    Query(review): Query<ProfileDeleteReview>,
) -> ApiResult<Json<Value>> {
    if review.expected_updated_ms < 0 {
        return Err(ApiError::bad("Invalid profile review timestamp"));
    }
    let c = hub.db.lock().unwrap();
    if !store::delete_profile(&c, &a.tenant, &server, review.expected_updated_ms, a.id())? {
        return Err(ApiError::conflict(
            "The broker profile changed or was removed. Refresh and review it again.",
        ));
    }
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrandingPatch {
    name: Option<String>,
    accent: Option<String>,
    /// "open" | "closed": whether the brand's app may create customer logins.
    registration: Option<String>,
    /// The brand's switches, whole. Only an owner sets them. A set without a
    /// switch that came later (an app from before) keeps that one as it is.
    switches: Option<Value>,
    /// Brand switch: fetch TradingView snapshots posted with signals and show
    /// them to the brand's members. Off until the owner turns it on.
    tradingview_snapshots: Option<bool>,
}

pub async fn update_branding(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(r): Json<BrandingPatch>,
) -> ApiResult<Json<Value>> {
    if r.accent.as_deref().is_some_and(|x| !store::valid_accent(x)) {
        return Err(ApiError::bad("accent must be a #rrggbb colour"));
    }
    if r.registration
        .as_deref()
        .is_some_and(|s| !matches!(s, "open" | "closed"))
    {
        return Err(ApiError::bad("registration must be open or closed"));
    }
    if r.name
        .as_deref()
        .is_some_and(|n| n.trim().is_empty() || n.len() > 80)
    {
        return Err(ApiError::bad("a name of at most 80 characters is required"));
    }
    if r.switches.is_some() && !a.is_owner {
        return Err(ApiError::forbid("only the brand's owner sets its switches"));
    }
    let c = hub.db.lock().unwrap();
    let switches = match &r.switches {
        Some(v) => {
            // Apps from before 11 Nov 2026 still send the retired Academy switch: drop it.
            let mut v = v.clone();
            if let Some(o) = v.as_object_mut() {
                o.remove("academy");
            }
            let mut sw: store::Switches = serde_json::from_value(v.clone())
                .map_err(|e| ApiError::bad(format!("switches: {e}")))?;
            // Switches added later are kept as they are when an older app leaves them out.
            if v.get("orderflow").is_none() || v.get("orderflow_gold_hub").is_none() {
                let now = store::tenant(&c, &a.tenant)?
                    .ok_or_else(ApiError::not_found)?
                    .switches;
                if v.get("orderflow").is_none() {
                    sw.orderflow = now.orderflow;
                }
                if v.get("orderflow_gold_hub").is_none() {
                    sw.orderflow_gold_hub = now.orderflow_gold_hub;
                }
            }
            Some(sw)
        }
        None => None,
    };
    store::update_tenant(
        &c,
        &a.tenant,
        r.name.as_deref().map(str::trim),
        r.accent.as_deref(),
        None,
        r.registration.as_deref(),
    )?;
    if let Some(sw) = &switches {
        store::set_switches(&c, &a.tenant, sw)?;
    }
    if let Some(on) = r.tradingview_snapshots {
        store::set_tradingview_snapshots(&c, &a.tenant, on)?;
    }
    hub.mirror.note(Key::Brand(a.tenant.clone()));
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "branding.update",
        &format!("tenant:{}", a.tenant),
        json!({"name": r.name, "accent": r.accent, "registration": r.registration, "switches": switches,
               "tradingview_snapshots": r.tradingview_snapshots}),
    )?;
    Ok(Json(json!({"tenant": store::tenant(&c, &a.tenant)?})))
}

/// The brand's logo: PNG, JPEG or WebP, at most 256 KB. (No SVG: it is served
/// from this origin, and an SVG can carry script.)
pub async fn put_logo(
    AxState(hub): AxState<State>,
    a: Actor,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let kind = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let sniffed = crate::snapshot::sniff_image(&body)
        .ok_or_else(|| ApiError::bad("the logo must be a PNG, JPEG or WebP image"))?;
    if !kind.is_empty() && kind != sniffed {
        return Err(ApiError::bad("the content-type does not match the image"));
    }
    if body.len() > 256 * 1024 {
        return Err(ApiError::bad("the logo must be at most 256 KB"));
    }
    let c = hub.db.lock().unwrap();
    store::set_logo(&c, &a.tenant, sniffed, &body)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "branding.logo",
        &format!("tenant:{}", a.tenant),
        json!({"bytes": body.len(), "type": sniffed}),
    )?;
    Ok(Json(
        json!({"logo_url": format!("/v1/tenants/{}/logo", a.tenant)}),
    ))
}

#[derive(Deserialize)]
pub struct AuditQuery {
    pub before: Option<i64>,
    pub limit: Option<usize>,
}

pub async fn audit(
    AxState(hub): AxState<State>,
    a: Actor,
    Query(q): Query<AuditQuery>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"audit": store::audit_log(&c, Some(&a.tenant), q.before, q.limit.unwrap_or(100).clamp(1, 500))?}),
    ))
}

/// A small staff page over the admin API. It holds the access token in
/// memory only; closing the tab signs out.
pub async fn page() -> Html<&'static str> {
    Html(include_str!("admin.html"))
}
