//! Across brands: creating and suspending brands and making their first
//! owners, the channels read from Telegram, and which brands each channel is
//! offered to. These need platform capabilities, which only roles in the
//! platform tenant (Talyon) can hold. A brand's own settings are changed
//! through its admin endpoints, which a platform owner reaches by naming the
//! brand in `X-Tenant`.

use axum::Json;
use axum::extract::{Path, Query, State as AxState};
use serde::Deserialize;
use serde_json::{Value, json};

use super::admin::AuditQuery;
use super::{Actor, ApiError, ApiResult, State, make_user};
use crate::caps;
use crate::store::{self, Channel};

fn platform_id(c: &crate::storage::Connection) -> ApiResult<String> {
    Ok(store::platform_tenant(c)?.id)
}

pub async fn tenants(AxState(hub): AxState<State>, _a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let list: Vec<Value> = store::list_tenants(&c)?
        .into_iter()
        .map(|t| {
            let offers = store::offers(&c, &t.id).unwrap_or_default();
            let parent = store::tenant_parent(&c, &t.id).unwrap_or_default();
            json!({"tenant": t, "parent": parent, "channels": offers})
        })
        .collect();
    Ok(Json(json!({"tenants": list})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewTenant {
    /// The brand id apps are built with: lowercase letters and digits.
    id: String,
    name: String,
    #[serde(default = "d_accent")]
    accent: String,
    /// The brand it is a sub-brand of (a reseller's); the platform when left out.
    #[serde(default)]
    parent: Option<String>,
}

fn d_accent() -> String {
    "#D9A441".into()
}

pub async fn create_tenant(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(t): Json<NewTenant>,
) -> ApiResult<Json<Value>> {
    if !store::valid_tenant_id(&t.id) {
        return Err(ApiError::bad("id must be 2-40 lowercase letters or digits"));
    }
    if !store::valid_accent(&t.accent) {
        return Err(ApiError::bad("accent must be a #rrggbb colour"));
    }
    let name = t.name.trim();
    if name.is_empty() || name.len() > 80 {
        return Err(ApiError::bad("a name of at most 80 characters is required"));
    }
    let c = hub.db.lock().unwrap();
    match t.parent.as_deref() {
        None => store::create_tenant(&c, &t.id, name, &t.accent)?,
        Some(parent) => {
            if store::tenant(&c, parent)?.is_none() {
                return Err(ApiError::bad("parent must be an existing brand"));
            }
            store::create_child_tenant(&c, &t.id, name, &t.accent, parent)?
        }
    }
    hub.mirror.note(crate::surreal::Key::Brand(t.id.clone()));
    let parent = store::tenant_parent(&c, &t.id)?;
    store::audit(
        &c,
        &platform_id(&c)?,
        Some(a.id()),
        "tenant.create",
        &format!("tenant:{}", t.id),
        json!({"name": name, "parent": parent}),
    )?;
    Ok(Json(
        json!({"tenant": store::tenant(&c, &t.id)?, "parent": parent}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TenantPatch {
    /// "active" | "suspended": a suspended brand's users cannot sign in and
    /// receive nothing.
    status: String,
}

pub async fn update_tenant(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<String>,
    Json(r): Json<TenantPatch>,
) -> ApiResult<Json<Value>> {
    if !matches!(r.status.as_str(), "active" | "suspended") {
        return Err(ApiError::bad("status must be active or suspended"));
    }
    let c = hub.db.lock().unwrap();
    let t = store::tenant(&c, &id)?.ok_or_else(ApiError::not_found)?;
    if t.platform {
        return Err(ApiError::forbid("the platform tenant cannot be suspended"));
    }
    store::update_tenant(&c, &id, None, None, Some(&r.status), None)?;
    if r.status == "suspended" {
        hub.fanout.trading.disconnect_tenant(&id);
    }
    hub.mirror.note(crate::surreal::Key::Brand(id.clone()));
    store::audit(
        &c,
        &platform_id(&c)?,
        Some(a.id()),
        "tenant.status",
        &format!("tenant:{id}"),
        json!({"status": r.status}),
    )?;
    Ok(Json(json!({"tenant": store::tenant(&c, &id)?})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewTenantUser {
    email: String,
    #[serde(default)]
    name: String,
    /// A role key of that brand; "owner" when absent.
    #[serde(default)]
    role: Option<String>,
}

/// A brand's first owner (or any role), with a one-time password.
pub async fn create_tenant_user(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<String>,
    Json(u): Json<NewTenantUser>,
) -> ApiResult<Json<Value>> {
    let role = u.role.unwrap_or_else(|| caps::OWNER.into());
    {
        let c = hub.db.lock().unwrap();
        store::tenant(&c, &id)?.ok_or_else(ApiError::not_found)?;
        let r = store::role_by_key(&c, &id, &role)?
            .ok_or_else(|| ApiError::bad(format!("no role {role}")))?;
        if caps::above(&r.capabilities, r.is_owner(), &a.holder()) {
            return Err(ApiError::forbid("that role is above yours"));
        }
    }
    let (uid, temporary) = make_user(&hub, &id, &u.email, &u.name, &role).await?;
    let c = hub.db.lock().unwrap();
    store::audit(
        &c,
        &id,
        Some(a.id()),
        "user.create",
        &format!("user:{uid}"),
        json!({"email": u.email, "role": role, "by": "platform"}),
    )?;
    Ok(Json(
        json!({"user": store::user_in(&c, &id, uid)?, "temporary_password": temporary}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewDomainReq {
    host: String,
}

/// Lists all custom CNAME domains (database + static config) attached to a brand.
pub async fn list_tenant_domains(
    AxState(hub): AxState<State>,
    _a: Actor,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    store::tenant(&c, &id)?.ok_or_else(ApiError::not_found)?;
    let domains = crate::domains::list_for_tenant(&c, &id)?;
    let config_domains: Vec<String> = hub
        .cfg
        .web
        .domains
        .iter()
        .filter(|(_, tid)| tid.as_str() == id)
        .map(|(h, _)| h.clone())
        .collect();
    let platform = store::platform_tenant(&c)?.id;
    let cname_target = hub
        .cfg
        .web
        .domains
        .iter()
        .filter(|(_, tid)| tid.as_str() == platform)
        .min_by_key(|(h, _)| h.len())
        .map(|(h, _)| h.clone());
    Ok(Json(json!({
        "tenant_id": id,
        "cname_target": cname_target,
        "domains": domains,
        "config_domains": config_domains,
    })))
}

/// Attaches a custom CNAME domain to a brand without restarting the hub.
pub async fn add_tenant_domain(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<String>,
    Json(req): Json<NewDomainReq>,
) -> ApiResult<Json<Value>> {
    let host = crate::domains::normalize_host(&req.host);
    if !crate::partners::valid_host(&host) {
        return Err(ApiError::bad(
            "host must be a valid DNS hostname (e.g. app.yourbrand.com)",
        ));
    }
    if let Some(owner) = hub.cfg.web.domains.get(&host) {
        if owner != &id {
            return Err(ApiError::conflict(
                "that domain is already assigned to another brand",
            ));
        }
    }
    let now = hub.now_ms();
    let c = hub.db.lock().unwrap();
    store::tenant(&c, &id)?.ok_or_else(ApiError::not_found)?;
    if let Some(existing) = crate::domains::get_domain(&c, &host)? {
        if existing.tenant_id == id {
            return Ok(Json(json!({"domain": existing})));
        }
        return Err(ApiError::conflict(
            "that domain is already assigned to another brand",
        ));
    }
    crate::domains::add_domain(&c, &host, &id, Some(a.id()), now)?;
    store::audit(
        &c,
        &platform_id(&c)?,
        Some(a.id()),
        "tenant.domain.add",
        &format!("tenant:{id}"),
        json!({"host": host}),
    )?;
    let saved = crate::domains::get_domain(&c, &host)?;
    Ok(Json(json!({"domain": saved})))
}

/// Checks live DNS resolution for a brand's custom CNAME domain and marks it verified.
pub async fn verify_tenant_domain(
    AxState(hub): AxState<State>,
    a: Actor,
    Path((id, raw_host)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let host = crate::domains::normalize_host(&raw_host);
    {
        let c = hub.db.lock().unwrap();
        let existing = crate::domains::get_domain(&c, &host)?.ok_or_else(ApiError::not_found)?;
        if existing.tenant_id != id {
            return Err(ApiError::not_found());
        }
    }
    let resolved: Vec<String> = match tokio::time::timeout(
        std::time::Duration::from_secs(6),
        tokio::net::lookup_host((host.as_str(), 443)),
    )
    .await
    {
        Ok(Ok(addrs)) => {
            let mut ips: Vec<String> = addrs.map(|s| s.ip().to_string()).collect();
            ips.sort();
            ips.dedup();
            ips
        }
        _ => Vec::new(),
    };
    if resolved.is_empty() {
        return Ok(Json(json!({
            "ok": false,
            "host": host,
            "verified_ms": null,
            "resolved_ips": [],
            "error": "DNS lookup returned no addresses yet. Point your CNAME record to the platform domain and retry.",
        })));
    }
    let now = hub.now_ms();
    let c = hub.db.lock().unwrap();
    crate::domains::mark_verified(&c, &host, &id, now)?;
    store::audit(
        &c,
        &platform_id(&c)?,
        Some(a.id()),
        "tenant.domain.verify",
        &format!("tenant:{id}"),
        json!({"host": host, "resolved_ips": resolved}),
    )?;
    Ok(Json(json!({
        "ok": true,
        "host": host,
        "verified_ms": now,
        "resolved_ips": resolved,
    })))
}

/// Detaches a custom CNAME domain from a brand.
pub async fn delete_tenant_domain(
    AxState(hub): AxState<State>,
    a: Actor,
    Path((id, raw_host)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let host = crate::domains::normalize_host(&raw_host);
    let c = hub.db.lock().unwrap();
    let deleted = crate::domains::delete_domain(&c, &host, &id)?;
    if deleted == 0 {
        return Err(ApiError::not_found());
    }
    store::audit(
        &c,
        &platform_id(&c)?,
        Some(a.id()),
        "tenant.domain.delete",
        &format!("tenant:{id}"),
        json!({"host": host}),
    )?;
    Ok(Json(json!({"ok": true, "deleted": host})))
}

pub async fn channels(AxState(hub): AxState<State>, _a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(json!({"channels": store::list_channel_listings(&c)?})))
}

/// Remove a channel the platform no longer carries ("Remove channel"):
/// listed nowhere and sent to no one, its history kept. Posting again does
/// not bring it back.
pub async fn remove_channel(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let ch = store::channel(&c, id)?.ok_or_else(ApiError::not_found)?;
    if store::remove_channel(&c, id)? {
        store::audit(
            &c,
            &platform_id(&c)?,
            Some(a.id()),
            "channel.removed",
            &format!("channel:{id}"),
            json!({"name": ch.name}),
        )?;
    }
    Ok(Json(json!({"ok": true, "removed": id})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelReq {
    name: Option<String>,
    default_symbol: Option<String>,
    dialect: Option<Value>,
    enabled: Option<bool>,
}

pub async fn put_channel(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(r): Json<ChannelReq>,
) -> ApiResult<Json<Value>> {
    if let Some(d) = &r.dialect {
        serde_json::from_value::<talyon_core::signals::parse::Dialect>(d.clone())
            .map_err(|e| ApiError::bad(format!("dialect: {e}")))?;
    }
    let c = hub.db.lock().unwrap();
    if store::channel_removed(&c, id)? {
        return Err(ApiError::bad("that channel was removed"));
    }
    let cur = store::channel(&c, id)?.unwrap_or(Channel {
        id,
        name: String::new(),
        default_symbol: "XAUUSD".into(),
        dialect: json!({}),
        enabled: false,
    });
    let ch = Channel {
        id,
        name: r.name.clone().unwrap_or(cur.name),
        default_symbol: r
            .default_symbol
            .clone()
            .unwrap_or(cur.default_symbol)
            .trim()
            .to_uppercase(),
        dialect: r.dialect.clone().unwrap_or(cur.dialect),
        enabled: r.enabled.unwrap_or(cur.enabled),
    };
    store::put_channel(&c, &ch)?;
    store::audit(
        &c,
        &platform_id(&c)?,
        Some(a.id()),
        "channel.put",
        &format!("channel:{id}"),
        json!({"name": ch.name, "enabled": ch.enabled, "default_symbol": ch.default_symbol}),
    )?;
    Ok(Json(json!({"channel": ch})))
}

/// Seed channels from the desk's settings (its whole settings JSON, or just
/// the `signal_channels` array): name, symbol and dialect come across; a
/// channel keeps whether it is switched on if it already exists.
pub async fn import_channels(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let list = v
        .get("signal_channels")
        .unwrap_or(&v)
        .as_array()
        .ok_or_else(|| ApiError::bad("expected the desk settings or its signal_channels array"))?;
    let c = hub.db.lock().unwrap();
    let mut n = 0;
    for item in list {
        let Some(id) = item.get("id").and_then(Value::as_i64) else {
            continue;
        };
        if store::channel_removed(&c, id)? {
            continue;
        }
        let dialect = item.get("dialect").cloned().unwrap_or(json!({}));
        if serde_json::from_value::<talyon_core::signals::parse::Dialect>(dialect.clone()).is_err()
        {
            continue;
        }
        let enabled = store::channel(&c, id)?.is_some_and(|c| c.enabled);
        let symbol = item
            .get("default_symbol")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("XAUUSD");
        store::put_channel(
            &c,
            &Channel {
                id,
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                default_symbol: symbol.to_uppercase(),
                dialect,
                enabled,
            },
        )?;
        n += 1;
    }
    store::audit(
        &c,
        &platform_id(&c)?,
        Some(a.id()),
        "channel.import",
        "channels",
        json!({"count": n}),
    )?;
    Ok(Json(
        json!({"imported": n, "channels": store::list_channel_listings(&c)?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfferReq {
    /// Only "grant" (customers granted it). The old "ib" is accepted from
    /// older apps and saved as "grant".
    #[serde(default = "d_grant")]
    access: String,
    #[serde(default)]
    label: String,
}

fn d_grant() -> String {
    "grant".into()
}

/// Offer a channel to a brand (the platform's own included).
pub async fn offer(
    AxState(hub): AxState<State>,
    a: Actor,
    Path((tenant, channel)): Path<(String, i64)>,
    Json(o): Json<OfferReq>,
) -> ApiResult<Json<Value>> {
    if !matches!(o.access.as_str(), "grant" | "ib") {
        return Err(ApiError::bad("access must be grant"));
    }
    let access = "grant";
    let c = hub.db.lock().unwrap();
    store::tenant(&c, &tenant)?.ok_or_else(ApiError::not_found)?;
    store::channel(&c, channel)?.ok_or_else(ApiError::not_found)?;
    if store::channel_removed(&c, channel)? {
        return Err(ApiError::not_found());
    }
    let label: String = o.label.trim().chars().take(80).collect();
    store::offer(&c, &tenant, channel, access, &label)?;
    store::audit(
        &c,
        &tenant,
        Some(a.id()),
        "channel.offer",
        &format!("channel:{channel}"),
        json!({"access": access, "label": label}),
    )?;
    hub.mirror
        .note(crate::surreal::Key::ChannelPolicy(tenant.clone(), channel));
    Ok(Json(
        json!({"channel": store::offer_of(&c, &tenant, channel)?}),
    ))
}

/// Stop offering a channel to a brand; its grants for the channel go too.
pub async fn withdraw(
    AxState(hub): AxState<State>,
    a: Actor,
    Path((tenant, channel)): Path<(String, i64)>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    if !store::withdraw(&c, &tenant, channel)? {
        return Err(ApiError::not_found());
    }
    store::audit(
        &c,
        &tenant,
        Some(a.id()),
        "channel.withdraw",
        &format!("channel:{channel}"),
        json!({}),
    )?;
    hub.mirror
        .note(crate::surreal::Key::ChannelPolicy(tenant, channel));
    Ok(Json(json!({"ok": true})))
}

/// Every brand's audit trail.
pub async fn audit(
    AxState(hub): AxState<State>,
    _a: Actor,
    Query(q): Query<AuditQuery>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"audit": store::audit_log(&c, None, q.before, q.limit.unwrap_or(100).clamp(1, 500))?}),
    ))
}

#[derive(Deserialize)]
pub struct Heartbeat {
    service: String,
    #[serde(default = "yes")]
    ok: bool,
    #[serde(default)]
    detail: String,
}

fn yes() -> bool {
    true
}

/// A service saying it is alive (and whether it is well), about once a minute.
pub async fn heartbeat(
    AxState(hub): AxState<State>,
    Json(beat): Json<Heartbeat>,
) -> ApiResult<Json<Value>> {
    let name = beat.service.trim();
    if name.is_empty() || name.len() > 40 {
        return Err(ApiError::bad("service must be 1-40 characters"));
    }
    hub.ops.check_in(name, beat.ok, &beat.detail, hub.now_ms());
    Ok(Json(json!({"ok": true})))
}

/// Each watched service: up or down, why, and when it was last heard from.
pub async fn status(AxState(hub): AxState<State>, _actor: Actor) -> Json<Value> {
    Json(json!({"services": hub.ops.status(hub.now_ms()), "surreal": hub.mirror.stats()}))
}

#[derive(Deserialize)]
pub struct SpeedQuery {
    #[serde(default = "one")]
    hours: i64,
}

fn one() -> i64 {
    1
}

/// Typical and worst timings over the last N hours: overall and per phone.
pub async fn speed(
    AxState(hub): AxState<State>,
    _actor: Actor,
    Query(q): Query<SpeedQuery>,
) -> ApiResult<Json<Value>> {
    let hours = q.hours.clamp(1, 168);
    let c = hub.db.lock().unwrap();
    let summaries = crate::speed::summaries(&c, hub.now_ms() - hours * 3_600_000)?;
    Ok(Json(json!({"hours": hours, "summaries": summaries})))
}

#[derive(Deserialize)]
pub struct DiagnosticsQuery {
    #[serde(default)]
    limit: Option<i64>,
    #[serde(default)]
    hours: Option<i64>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    anonymize: Option<bool>,
}

fn anonymize_trader_alias(user_id: i64, tenant_id: &str) -> String {
    // Deterministic non-reversible short handle so rows remain groupable without exposing identity.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in tenant_id.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    for b in user_id.to_le_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("Trader #{:04X}", (h & 0xFFFF) as u16)
}

fn mask_login_digits(login: i64) -> String {
    if login <= 0 {
        return "—".into();
    }
    let s = login.to_string();
    let tail: String = s
        .chars()
        .rev()
        .take(2)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("••••{tail}")
}

fn sanitize_incident_message(msg: &str) -> String {
    // Strip any email-like token when anonymized view is enabled.
    msg.split_whitespace()
        .map(|tok| {
            if tok.contains('@') && tok.contains('.') {
                "[redacted]"
            } else {
                tok
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn categorize_incident(kind: &str, level: &str, message: &str) -> &'static str {
    let m = message.to_ascii_lowercase();
    if kind == "mt5_login"
        || m.contains("login") && (level == "error" || m.contains("fail") || m.contains("reject"))
    {
        return "mt5_login_error";
    }
    if kind == "order_refused" {
        return "order_refused";
    }
    if m.contains("reconnected") || m.contains("link up") || m.contains("connected to broker") {
        return "reconnected";
    }
    if m.contains("os error 103")
        || m.contains("connection abort")
        || m.contains("broken pipe")
        || m.contains("connection reset")
    {
        return "mobile_handoff";
    }
    if m.contains("os error 101")
        || m.contains("network is unreachable")
        || m.contains("dns")
        || m.contains("no route")
    {
        return "network_lost";
    }
    if m.contains("timed out") || m.contains("timeout") {
        return "timeout";
    }
    if m.contains("server closed")
        || m.contains("eof")
        || m.contains("disconnected")
        || kind == "transport"
    {
        return "broker_closed";
    }
    if kind == "engine_warning" || level == "warning" {
        return "engine_warning";
    }
    "error"
}

fn extract_trace_id(detail_str: &str) -> Option<String> {
    let v: Value = serde_json::from_str(detail_str).ok()?;
    v.get("trace_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn build_diagnostics(
    c: &crate::storage::Connection,
    now_ms: i64,
    hours: i64,
    limit: i64,
    filter: &str,
    anonymize: bool,
) -> ApiResult<Value> {
    let Some(sq) = c.sqlite() else {
        return Ok(json!({
            "hours": hours,
            "anonymized": anonymize,
            "summary": {
                "total_accounts": 0,
                "active_sessions": 0,
                "revoked_sessions": 0,
                "active_leases": 0,
                "mt5_login_errors": 0,
                "broker_disconnects": 0,
                "order_refusals": 0
            },
            "accounts": [],
            "incidents": []
        }));
    };

    let since_ms = now_ms - hours * 3_600_000;
    let needle = filter.trim().to_ascii_lowercase();

    // 1. Every MT5 account across all brands + owner user + latest refresh session + live lease + 24h incident counts.
    let mut acct_stmt = sq
        .prepare(
            "SELECT
                a.id, a.tenant_id, a.user_id, a.login, a.server, a.broker, a.mode, a.created_ms,
                u.name, u.email, u.status,
                (SELECT CASE
                    WHEN EXISTS(SELECT 1 FROM refresh_tokens r WHERE r.user_id = u.id AND r.revoked = 0 AND r.used = 0 AND r.expires_ms > ?1) THEN 'active'
                    WHEN EXISTS(SELECT 1 FROM refresh_tokens r WHERE r.user_id = u.id AND r.revoked = 1) THEN 'revoked'
                    WHEN EXISTS(SELECT 1 FROM refresh_tokens r WHERE r.user_id = u.id) THEN 'expired'
                    ELSE 'none'
                 END) AS session_state,
                COALESCE((SELECT r.device FROM refresh_tokens r WHERE r.user_id = u.id ORDER BY r.id DESC LIMIT 1), '') AS last_device,
                (SELECT r.created_ms FROM refresh_tokens r WHERE r.user_id = u.id ORDER BY r.id DESC LIMIT 1) AS last_session_ms,
                (SELECT l.device_name FROM account_leases l WHERE l.tenant_id = a.tenant_id AND l.login = a.login AND l.server = a.server AND l.expires_ms > ?1 LIMIT 1) AS lease_device,
                (SELECT l.expires_ms FROM account_leases l WHERE l.tenant_id = a.tenant_id AND l.login = a.login AND l.server = a.server AND l.expires_ms > ?1 LIMIT 1) AS lease_expires_ms,
                (SELECT COUNT(*) FROM device_logs d WHERE d.user_id = u.id AND d.at_ms >= ?2 AND (d.account = a.login OR d.account = 0) AND d.kind = 'transport' AND d.level IN ('error','warning')) AS drops_window,
                (SELECT COUNT(*) FROM device_logs d WHERE d.user_id = u.id AND d.at_ms >= ?2 AND (d.account = a.login OR d.account = 0) AND d.kind = 'mt5_login' AND d.level IN ('error','warning')) AS login_errors_window,
                (SELECT COUNT(*) FROM device_logs d WHERE d.user_id = u.id AND d.at_ms >= ?2 AND (d.account = a.login OR d.account = 0) AND d.kind = 'order_refused') AS refusals_window,
                (SELECT d.at_ms FROM device_logs d WHERE d.user_id = u.id AND (d.account = a.login OR d.account = 0) ORDER BY d.at_ms DESC LIMIT 1) AS last_event_ms,
                (SELECT d.kind FROM device_logs d WHERE d.user_id = u.id AND (d.account = a.login OR d.account = 0) ORDER BY d.at_ms DESC LIMIT 1) AS last_event_kind,
                (SELECT d.level FROM device_logs d WHERE d.user_id = u.id AND (d.account = a.login OR d.account = 0) ORDER BY d.at_ms DESC LIMIT 1) AS last_event_level,
                (SELECT d.message FROM device_logs d WHERE d.user_id = u.id AND (d.account = a.login OR d.account = 0) ORDER BY d.at_ms DESC LIMIT 1) AS last_event_msg,
                (SELECT d.detail FROM device_logs d WHERE d.user_id = u.id AND (d.account = a.login OR d.account = 0) ORDER BY d.at_ms DESC LIMIT 1) AS last_event_detail,
                (SELECT d.app_version FROM device_logs d WHERE d.user_id = u.id ORDER BY d.at_ms DESC LIMIT 1) AS app_version
             FROM mt5_accounts a
             JOIN users u ON u.id = a.user_id
             ORDER BY a.id DESC",
        )
        .map_err(crate::storage::sqlite::error)?;

    let mut accounts = Vec::new();
    let mut active_sessions = 0i64;
    let mut revoked_sessions = 0i64;
    let mut active_leases = 0i64;

    let rows = acct_stmt
        .query_map(rusqlite::params![now_ms, since_ms], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, String>(11)?,
                r.get::<_, String>(12)?,
                r.get::<_, Option<i64>>(13)?,
                r.get::<_, Option<String>>(14)?,
                r.get::<_, Option<i64>>(15)?,
                r.get::<_, i64>(16)?,
                r.get::<_, i64>(17)?,
                r.get::<_, i64>(18)?,
                r.get::<_, Option<i64>>(19)?,
                r.get::<_, Option<String>>(20)?,
                r.get::<_, Option<String>>(21)?,
                r.get::<_, Option<String>>(22)?,
                r.get::<_, Option<String>>(23)?,
                r.get::<_, Option<String>>(24)?,
            ))
        })
        .map_err(crate::storage::sqlite::error)?;

    for row in rows {
        let (
            id,
            tenant_id,
            user_id,
            login,
            server,
            broker,
            mode,
            created_ms,
            user_name,
            user_email,
            user_status,
            session_state,
            last_device,
            last_session_ms,
            lease_device,
            lease_expires_ms,
            drops_window,
            login_errors_window,
            refusals_window,
            last_event_ms,
            last_event_kind,
            last_event_level,
            last_event_msg,
            last_event_detail,
            app_version,
        ) = row.map_err(crate::storage::sqlite::error)?;

        if session_state == "active" {
            active_sessions += 1;
        } else if session_state == "revoked" {
            revoked_sessions += 1;
        }
        if lease_expires_ms.is_some() {
            active_leases += 1;
        }

        let last_trace_id = last_event_detail.as_deref().and_then(extract_trace_id);
        let last_category = match (
            last_event_kind.as_deref(),
            last_event_level.as_deref(),
            last_event_msg.as_deref(),
        ) {
            (Some(k), Some(l), Some(m)) => Some(categorize_incident(k, l, m)),
            _ => None,
        };

        let diagnosis = if user_status != "active" {
            "User account is disabled".to_string()
        } else if session_state == "revoked" {
            "Hub session revoked (refresh-token reuse or sign-out) — update app & sign back in"
                .to_string()
        } else if login_errors_window > 0 {
            format!(
                "{} MT5 login failure{} in last {}h — check broker credentials/server profile",
                login_errors_window,
                if login_errors_window == 1 { "" } else { "s" },
                hours
            )
        } else if drops_window >= 3 {
            format!(
                "{} broker connection drops in last {}h (network handoff or broker close)",
                drops_window, hours
            )
        } else if lease_expires_ms.is_some() {
            format!(
                "Live execution lease active on {}",
                lease_device.as_deref().unwrap_or("device")
            )
        } else if last_event_ms.is_none() {
            "No device telemetry received yet for this account".to_string()
        } else if session_state == "expired" {
            "Hub session expired — waiting for user sign-in".to_string()
        } else {
            "Session healthy · idle".to_string()
        };

        let hay = format!(
            "{} {} {} {} {} {} {} {}",
            tenant_id, user_name, user_email, login, server, broker, last_device, diagnosis
        )
        .to_ascii_lowercase();
        if !needle.is_empty() && !hay.contains(&needle) {
            continue;
        }

        let display_name = if anonymize {
            anonymize_trader_alias(user_id, &tenant_id)
        } else {
            user_name
        };
        let display_email = if anonymize {
            "anonymised".to_string()
        } else {
            user_email
        };
        let display_login = if anonymize { 0 } else { login };
        let login_masked = mask_login_digits(login);
        let display_user_id = if anonymize { 0 } else { user_id };
        let display_msg = if anonymize {
            last_event_msg.map(|m| sanitize_incident_message(&m))
        } else {
            last_event_msg
        };

        accounts.push(json!({
            "id": id,
            "tenant_id": tenant_id,
            "user_id": display_user_id,
            "user_name": display_name,
            "user_email": display_email,
            "user_status": user_status,
            "login": display_login,
            "login_masked": login_masked,
            "server": server,
            "broker": broker,
            "mode": mode,
            "created_ms": created_ms,
            "session_state": session_state,
            "last_device": last_device,
            "last_session_ms": last_session_ms,
            "app_version": app_version.unwrap_or_default(),
            "lease_live": lease_expires_ms.is_some(),
            "lease_device": lease_device,
            "lease_expires_ms": lease_expires_ms,
            "drops_window": drops_window,
            "login_errors_window": login_errors_window,
            "refusals_window": refusals_window,
            "last_event_ms": last_event_ms,
            "last_event_kind": last_event_kind,
            "last_event_level": last_event_level,
            "last_event_message": display_msg,
            "last_category": last_category,
            "last_trace_id": last_trace_id,
            "diagnosis": diagnosis
        }));
    }

    // 2. Window summary counts across all brands.
    let (mt5_login_errors, broker_disconnects, order_refusals): (i64, i64, i64) = sq
        .query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN kind = 'mt5_login' AND level IN ('error','warning') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN kind = 'transport' AND level IN ('error','warning') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN kind = 'order_refused' THEN 1 ELSE 0 END), 0)
             FROM device_logs WHERE at_ms >= ?1",
            [since_ms],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(crate::storage::sqlite::error)?;

    // 3. Recent cross-brand disconnects, MT5 login failures, order refusals, and engine warnings.
    let mut inc_stmt = sq
        .prepare(
            "SELECT
                d.id, d.tenant_id, d.user_id, COALESCE(u.name, ''), COALESCE(u.email, ''),
                d.account, d.device_model, d.app_version, d.at_ms, d.level, d.kind, d.message, d.detail
             FROM device_logs d
             LEFT JOIN users u ON u.id = d.user_id
             WHERE d.level IN ('error','warning')
                OR d.kind IN ('mt5_login','transport','order_refused','engine_warning')
             ORDER BY d.at_ms DESC, d.id DESC
             LIMIT ?1",
        )
        .map_err(crate::storage::sqlite::error)?;

    let fetch_limit = if needle.is_empty() {
        limit
    } else {
        (limit * 4).min(500)
    };
    let mut incidents = Vec::new();
    let inc_rows = inc_stmt
        .query_map([fetch_limit], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, String>(11)?,
                r.get::<_, String>(12)?,
            ))
        })
        .map_err(crate::storage::sqlite::error)?;

    for row in inc_rows {
        let (
            id,
            tenant_id,
            user_id,
            user_name,
            user_email,
            account,
            device_model,
            app_version,
            at_ms,
            level,
            kind,
            message,
            detail_str,
        ) = row.map_err(crate::storage::sqlite::error)?;
        let category = categorize_incident(&kind, &level, &message);
        let trace_id = extract_trace_id(&detail_str);
        if !needle.is_empty() {
            let hay = format!(
                "{} {} {} {} {} {} {} {}",
                tenant_id, user_name, user_email, account, device_model, kind, category, message
            )
            .to_ascii_lowercase();
            if !hay.contains(&needle) {
                continue;
            }
        }
        let display_name = if anonymize {
            anonymize_trader_alias(user_id, &tenant_id)
        } else {
            user_name
        };
        let display_email = if anonymize {
            "anonymised".to_string()
        } else {
            user_email
        };
        let display_account = if anonymize { 0 } else { account };
        let account_masked = mask_login_digits(account);
        let display_user_id = if anonymize { 0 } else { user_id };
        let display_msg = if anonymize {
            sanitize_incident_message(&message)
        } else {
            message
        };

        incidents.push(json!({
            "id": id,
            "tenant_id": tenant_id,
            "user_id": display_user_id,
            "user_name": display_name,
            "user_email": display_email,
            "account": display_account,
            "account_masked": account_masked,
            "device_model": device_model,
            "app_version": app_version,
            "at_ms": at_ms,
            "level": level,
            "kind": kind,
            "category": category,
            "message": display_msg,
            "trace_id": trace_id,
        }));
        if incidents.len() >= limit as usize {
            break;
        }
    }

    Ok(json!({
        "hours": hours,
        "anonymized": anonymize,
        "summary": {
            "total_accounts": accounts.len(),
            "active_sessions": active_sessions,
            "revoked_sessions": revoked_sessions,
            "active_leases": active_leases,
            "mt5_login_errors": mt5_login_errors,
            "broker_disconnects": broker_disconnects,
            "order_refusals": order_refusals,
        },
        "accounts": accounts,
        "incidents": incidents,
    }))
}

/// Cross-brand MT5 connection, session health, disconnect & login failure diagnostics.
pub async fn diagnostics(
    AxState(hub): AxState<State>,
    _actor: Actor,
    Query(q): Query<DiagnosticsQuery>,
) -> ApiResult<Json<Value>> {
    let limit = q.limit.unwrap_or(60).clamp(1, 200);
    let hours = q.hours.unwrap_or(24).clamp(1, 168);
    let filter = q.q.unwrap_or_default();
    let anonymize = q.anonymize.unwrap_or(false);
    let c = hub.db.lock().unwrap();
    Ok(Json(build_diagnostics(
        &c,
        hub.now_ms(),
        hours,
        limit,
        &filter,
        anonymize,
    )?))
}

#[derive(Deserialize)]
pub struct PerformanceQuery {
    /// Window in days (0 = all time, default 30).
    #[serde(default)]
    days: Option<i64>,
    /// Optional brand filter (`"all"` or blank = across all brands).
    #[serde(default)]
    tenant: Option<String>,
    /// `"trade"` (default, live/demo broker-synced trades only) or `"all"` (includes manual journal entries).
    #[serde(default)]
    source: Option<String>,
}

/// Reference FX rate converting 1 unit of account currency to USD (including cent accounts).
pub fn currency_to_usd_rate(raw: &str) -> (String, f64) {
    let code = raw.trim().to_ascii_uppercase();
    match code.as_str() {
        "" | "USD" | "USDT" | "USDC" => ("USD".into(), 1.0),
        "GBP" => ("GBP".into(), 1.27),
        "EUR" => ("EUR".into(), 1.08),
        "AUD" => ("AUD".into(), 0.66),
        "CAD" => ("CAD".into(), 0.73),
        "CHF" => ("CHF".into(), 1.13),
        "NZD" => ("NZD".into(), 0.60),
        "JPY" => ("JPY".into(), 0.0066),
        "SGD" => ("SGD".into(), 0.74),
        "ZAR" => ("ZAR".into(), 0.055),
        "USC" | "USX" | "CENT" => ("USC".into(), 0.01),
        "GBX" | "GBC" => ("GBX".into(), 0.0127),
        "EUC" | "EURC" => ("EUC".into(), 0.0108),
        other => (other.to_string(), 1.0),
    }
}

#[derive(Default)]
struct CurrencyBucket {
    trades: i64,
    wins: i64,
    losses: i64,
    breakeven: i64,
    gross_won: f64,
    gross_lost: f64,
    net_pnl: f64,
    total_lots: f64,
    fx_to_usd: f64,
}

#[derive(Default)]
struct SymbolBucket {
    trades: i64,
    wins: i64,
    losses: i64,
    total_lots: f64,
    gross_won_usd: f64,
    gross_lost_usd: f64,
    net_pnl_usd: f64,
}

/// Strictly anonymised, opt-in-only platform trading performance aggregate with
/// per-currency raw totals, USD normalisation, and lot-size normalisation (weighted
/// per-lot and equal-weight 0.10 / 1.00 standard lot equivalents) for monitoring
/// and transparent promotional reporting. Zero PII is ever returned.
pub fn build_platform_performance(
    c: &crate::storage::Connection,
    now_ms: i64,
    days: i64,
    tenant_filter: &str,
    broker_only: bool,
) -> ApiResult<Value> {
    let Some(sq) = c.sqlite() else {
        return Ok(json!({
            "anonymized": true,
            "days": days,
            "broker_only": broker_only,
            "summary": {
                "trades": 0, "wins": 0, "losses": 0, "breakeven": 0, "win_rate_pct": 0.0,
                "total_won_usd": 0.0, "total_lost_usd": 0.0, "net_pnl_usd": 0.0, "profit_factor": 0.0,
                "total_lots": 0.0, "avg_lot_size": 0.0,
                "weighted_pnl_per_1_lot_usd": 0.0,
                "equal_weight_0_10_lot_won_usd": 0.0, "equal_weight_0_10_lot_lost_usd": 0.0,
                "equal_weight_0_10_lot_net_usd": 0.0, "equal_weight_1_00_lot_net_usd": 0.0,
                "r_tracked_trades": 0, "avg_r": 0.0, "net_r": 0.0
            },
            "by_currency": [],
            "by_symbol": [],
            "privacy": {
                "anonymized": true,
                "opted_in_users": 0,
                "opted_out_users": 0,
                "contributing_traders": 0,
                "fx_rates_note": "Reference FX rates used for cross-currency USD normalisation."
            }
        }));
    };

    let since_ms = if days > 0 {
        now_ms - days * 86_400_000
    } else {
        0
    };
    let tenant_norm = tenant_filter.trim().to_ascii_lowercase();
    let filter_tenant = !tenant_norm.is_empty() && tenant_norm != "all";

    let (opted_in_users, opted_out_users): (i64, i64) = sq
        .query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN COALESCE(share_anonymized_stats, 1) = 1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN COALESCE(share_anonymized_stats, 1) = 0 THEN 1 ELSE 0 END), 0)
             FROM users
             WHERE erased_ms IS NULL AND status = 'active'
               AND (?1 = '' OR LOWER(tenant_id) = ?1)",
            [if filter_tenant { tenant_norm.as_str() } else { "" }],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(crate::storage::sqlite::error)?;

    let mut stmt = sq
        .prepare(
            "SELECT
                je.user_id,
                UPPER(je.symbol),
                je.side,
                je.lots,
                je.profit,
                je.open_price,
                je.close_price,
                je.stop_loss,
                COALESCE(
                    NULLIF(TRIM(ja.currency), ''),
                    (SELECT NULLIF(TRIM(dl.currency), '') FROM device_logs dl
                      WHERE dl.user_id = je.user_id AND (je.account IS NULL OR dl.account = je.account)
                        AND TRIM(dl.currency) <> ''
                      ORDER BY dl.at_ms DESC LIMIT 1),
                    'USD'
                ) AS currency
             FROM journal_entries je
             JOIN users u ON u.id = je.user_id
             LEFT JOIN journal_accounts ja ON ja.user_id = je.user_id AND ja.account = je.account
             WHERE u.erased_ms IS NULL
               AND COALESCE(u.share_anonymized_stats, 1) = 1
               AND je.closed_ms IS NOT NULL
               AND je.profit IS NOT NULL
               AND (?1 = 0 OR je.closed_ms >= ?1)
               AND (?2 = '' OR LOWER(je.tenant_id) = ?2)
               AND (?3 = 0 OR je.source = 'trade')",
        )
        .map_err(crate::storage::sqlite::error)?;

    let rows = stmt
        .query_map(
            rusqlite::params![
                since_ms,
                if filter_tenant {
                    tenant_norm.as_str()
                } else {
                    ""
                },
                if broker_only { 1i64 } else { 0i64 }
            ],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, f64>(3)?,
                    r.get::<_, f64>(4)?,
                    r.get::<_, Option<f64>>(5)?,
                    r.get::<_, Option<f64>>(6)?,
                    r.get::<_, Option<f64>>(7)?,
                    r.get::<_, String>(8)?,
                ))
            },
        )
        .map_err(crate::storage::sqlite::error)?;

    let mut traders = std::collections::HashSet::<i64>::new();
    let mut by_currency = std::collections::BTreeMap::<String, CurrencyBucket>::new();
    let mut by_symbol = std::collections::BTreeMap::<String, SymbolBucket>::new();

    let mut trades = 0i64;
    let mut wins = 0i64;
    let mut losses = 0i64;
    let mut breakeven = 0i64;
    let mut total_won_usd = 0.0f64;
    let mut total_lost_usd = 0.0f64;
    let mut net_pnl_usd = 0.0f64;
    let mut total_lots = 0.0f64;
    let mut lot_tracked_trades = 0i64;
    let mut eq_010_won_usd = 0.0f64;
    let mut eq_010_lost_usd = 0.0f64;
    let mut eq_010_net_usd = 0.0f64;
    let mut r_tracked_trades = 0i64;
    let mut net_r = 0.0f64;

    for row in rows {
        let (uid, symbol, side, lots_raw, profit, open_px, close_px, sl_px, raw_ccy) =
            row.map_err(crate::storage::sqlite::error)?;
        if !profit.is_finite() {
            continue;
        }
        let lots = if lots_raw.is_finite() && lots_raw > 0.0 {
            lots_raw
        } else {
            0.0
        };
        let (ccy, fx) = currency_to_usd_rate(&raw_ccy);
        let profit_usd = profit * fx;

        traders.insert(uid);
        trades += 1;
        total_lots += lots;
        net_pnl_usd += profit_usd;

        let c_b = by_currency.entry(ccy).or_default();
        c_b.fx_to_usd = fx;
        c_b.trades += 1;
        c_b.net_pnl += profit;
        c_b.total_lots += lots;

        let s_b = by_symbol.entry(symbol).or_default();
        s_b.trades += 1;
        s_b.total_lots += lots;
        s_b.net_pnl_usd += profit_usd;

        if profit > 1e-6 {
            wins += 1;
            total_won_usd += profit_usd;
            c_b.wins += 1;
            c_b.gross_won += profit;
            s_b.wins += 1;
            s_b.gross_won_usd += profit_usd;
        } else if profit < -1e-6 {
            losses += 1;
            total_lost_usd += profit_usd.abs();
            c_b.losses += 1;
            c_b.gross_lost += profit.abs();
            s_b.losses += 1;
            s_b.gross_lost_usd += profit_usd.abs();
        } else {
            breakeven += 1;
            c_b.breakeven += 1;
        }

        if lots >= 0.001 {
            lot_tracked_trades += 1;
            let at_010 = (profit_usd / lots) * 0.10;
            eq_010_net_usd += at_010;
            if at_010 > 0.0 {
                eq_010_won_usd += at_010;
            } else if at_010 < 0.0 {
                eq_010_lost_usd += at_010.abs();
            }
        }

        if let (Some(op), Some(cp), Some(sl)) = (open_px, close_px, sl_px) {
            let risk_dist = (op - sl).abs();
            if op > 0.0 && cp > 0.0 && sl > 0.0 && risk_dist > 1e-9 {
                let sign = if side == "sell" { -1.0 } else { 1.0 };
                let r_val = ((cp - op) * sign) / risk_dist;
                if r_val.is_finite() && r_val.abs() <= 50.0 {
                    r_tracked_trades += 1;
                    net_r += r_val;
                }
            }
        }
    }

    let round2 = |v: f64| (v * 100.0).round() / 100.0;
    let round3 = |v: f64| (v * 1000.0).round() / 1000.0;

    let win_rate_pct = if trades > 0 {
        round2((wins as f64 / trades as f64) * 100.0)
    } else {
        0.0
    };
    let profit_factor = if total_lost_usd > 1e-6 {
        round2(total_won_usd / total_lost_usd)
    } else if total_won_usd > 0.0 {
        99.99
    } else {
        0.0
    };
    let avg_lot_size = if lot_tracked_trades > 0 {
        round3(total_lots / lot_tracked_trades as f64)
    } else {
        0.0
    };
    let weighted_pnl_per_1_lot_usd = if total_lots > 1e-6 {
        round2(net_pnl_usd / total_lots)
    } else {
        0.0
    };
    let avg_r = if r_tracked_trades > 0 {
        round2(net_r / r_tracked_trades as f64)
    } else {
        0.0
    };

    let currency_rows: Vec<Value> = by_currency
        .into_iter()
        .map(|(currency, b)| {
            let wr = if b.trades > 0 {
                round2((b.wins as f64 / b.trades as f64) * 100.0)
            } else {
                0.0
            };
            let pf = if b.gross_lost > 1e-6 {
                round2(b.gross_won / b.gross_lost)
            } else if b.gross_won > 0.0 {
                99.99
            } else {
                0.0
            };
            let avg_lot = if b.trades > 0 {
                round3(b.total_lots / b.trades as f64)
            } else {
                0.0
            };
            let per_lot = if b.total_lots > 1e-6 {
                round2(b.net_pnl / b.total_lots)
            } else {
                0.0
            };
            json!({
                "currency": currency,
                "fx_to_usd": b.fx_to_usd,
                "trades": b.trades,
                "wins": b.wins,
                "losses": b.losses,
                "breakeven": b.breakeven,
                "win_rate_pct": wr,
                "gross_won": round2(b.gross_won),
                "gross_lost": round2(b.gross_lost),
                "net_pnl": round2(b.net_pnl),
                "net_pnl_usd": round2(b.net_pnl * b.fx_to_usd),
                "profit_factor": pf,
                "total_lots": round3(b.total_lots),
                "avg_lot_size": avg_lot,
                "avg_pnl_per_lot": per_lot,
            })
        })
        .collect();

    let mut sym_vec: Vec<(String, SymbolBucket)> = by_symbol.into_iter().collect();
    sym_vec.sort_by(|a, b| b.1.trades.cmp(&a.1.trades));
    let symbol_rows: Vec<Value> = sym_vec
        .into_iter()
        .take(20)
        .map(|(symbol, b)| {
            let wr = if b.trades > 0 {
                round2((b.wins as f64 / b.trades as f64) * 100.0)
            } else {
                0.0
            };
            let per_lot = if b.total_lots > 1e-6 {
                round2(b.net_pnl_usd / b.total_lots)
            } else {
                0.0
            };
            json!({
                "symbol": symbol,
                "trades": b.trades,
                "wins": b.wins,
                "losses": b.losses,
                "win_rate_pct": wr,
                "total_lots": round3(b.total_lots),
                "gross_won_usd": round2(b.gross_won_usd),
                "gross_lost_usd": round2(b.gross_lost_usd),
                "net_pnl_usd": round2(b.net_pnl_usd),
                "avg_pnl_per_1_lot_usd": per_lot,
            })
        })
        .collect();

    Ok(json!({
        "anonymized": true,
        "days": days,
        "broker_only": broker_only,
        "summary": {
            "trades": trades,
            "wins": wins,
            "losses": losses,
            "breakeven": breakeven,
            "win_rate_pct": win_rate_pct,
            "total_won_usd": round2(total_won_usd),
            "total_lost_usd": round2(total_lost_usd),
            "net_pnl_usd": round2(net_pnl_usd),
            "profit_factor": profit_factor,
            "total_lots": round3(total_lots),
            "avg_lot_size": avg_lot_size,
            "weighted_pnl_per_1_lot_usd": weighted_pnl_per_1_lot_usd,
            "equal_weight_0_10_lot_won_usd": round2(eq_010_won_usd),
            "equal_weight_0_10_lot_lost_usd": round2(eq_010_lost_usd),
            "equal_weight_0_10_lot_net_usd": round2(eq_010_net_usd),
            "equal_weight_1_00_lot_net_usd": round2(eq_010_net_usd * 10.0),
            "r_tracked_trades": r_tracked_trades,
            "avg_r": avg_r,
            "net_r": round2(net_r),
        },
        "by_currency": currency_rows,
        "by_symbol": symbol_rows,
        "privacy": {
            "anonymized": true,
            "opted_in_users": opted_in_users,
            "opted_out_users": opted_out_users,
            "contributing_traders": traders.len(),
            "fx_rates_note": "Raw currency totals are preserved alongside USD-normalised and 0.10/1.00 lot-normalised figures. Opted-out accounts are excluded."
        }
    }))
}

/// Strictly anonymised platform win/loss performance aggregate (currency & lot-size normalised).
pub async fn performance(
    AxState(hub): AxState<State>,
    _actor: Actor,
    Query(q): Query<PerformanceQuery>,
) -> ApiResult<Json<Value>> {
    let days = q.days.unwrap_or(30).clamp(0, 3650);
    let tenant = q.tenant.unwrap_or_default();
    let broker_only = q.source.as_deref().unwrap_or("trade") != "all";
    let c = hub.db.lock().unwrap();
    Ok(Json(build_platform_performance(
        &c,
        hub.now_ms(),
        days,
        &tenant,
        broker_only,
    )?))
}

#[cfg(test)]
mod diagnostics_tests {
    use super::*;

    #[test]
    fn diagnostics_flags_revoked_sessions_and_categorizes_disconnects() {
        let c = crate::db::open_sqlite_in_memory().unwrap();
        let now = 1_795_870_000_000i64;
        store::create_tenant(&c, "tmt", "TMT", "#D9A441").unwrap();
        let uid =
            store::create_user(&c, "tmt", "alex@example.com", "Alex Taylor", "h", "owner").unwrap();
        store::add_account(
            &c,
            "tmt",
            uid,
            27685493,
            "VantageMarkets-Live 6",
            "Vantage",
            "real",
        )
        .unwrap();
        store::insert_refresh(
            &c,
            uid,
            "fam-alex",
            &[7; 32],
            now + 60_000,
            "samsung SM-A175F",
        )
        .unwrap();
        store::revoke_family(&c, "fam-alex").unwrap();

        let _ = crate::device_logs::record(
            &c,
            "tmt",
            uid,
            &crate::device_logs::Batch {
                device: crate::device_logs::DeviceIn {
                    id: "dev-1".into(),
                    model: "samsung SM-A175F".into(),
                    app_version: "1.0.1795866500".into(),
                },
                logs: vec![
                    crate::device_logs::LogIn {
                        id: "evt-1".into(),
                        at_ms: now - 120_000,
                        level: "error".into(),
                        kind: "mt5_login".into(),
                        message: "MT5 login failed: invalid credentials".into(),
                        detail: json!({"trace_id": "abc123trace"}),
                        account: 27685493,
                        currency: "GBP".into(),
                    },
                    crate::device_logs::LogIn {
                        id: "evt-2".into(),
                        at_ms: now - 60_000,
                        level: "warning".into(),
                        kind: "transport".into(),
                        message: "read: Software caused connection abort (os error 103)".into(),
                        detail: json!({}),
                        account: 27685493,
                        currency: "GBP".into(),
                    },
                ],
            },
            now,
        )
        .unwrap();

        let out = build_diagnostics(&c, now, 24, 50, "alex", false).unwrap();
        assert_eq!(out["summary"]["revoked_sessions"], 1);
        assert_eq!(out["summary"]["mt5_login_errors"], 1);
        assert_eq!(out["summary"]["broker_disconnects"], 1);
        let acct = &out["accounts"][0];
        assert_eq!(acct["session_state"], "revoked");
        assert!(acct["diagnosis"].as_str().unwrap().contains("revoked"));
        assert_eq!(out["incidents"][0]["category"], "mobile_handoff");
        assert_eq!(out["incidents"][1]["category"], "mt5_login_error");
        assert_eq!(out["incidents"][1]["trace_id"], "abc123trace");

        // Anonymized mode hides names, emails, and raw account logins
        let anon = build_diagnostics(&c, now, 24, 50, "", true).unwrap();
        assert_eq!(anon["anonymized"], true);
        let aa = &anon["accounts"][0];
        assert!(aa["user_name"].as_str().unwrap().starts_with("Trader #"));
        assert_eq!(aa["user_email"], "anonymised");
        assert_eq!(aa["login"], 0);
        assert_eq!(aa["login_masked"], "••••93");
    }

    #[test]
    fn platform_performance_respects_opt_out_and_normalises_currency_and_lots() {
        let c = crate::db::open_sqlite_in_memory().unwrap();
        let sq = c.sqlite().unwrap();
        let now = 1_795_870_000_000i64;
        let u1 = store::create_user(&c, "talyon", "a@test.io", "Alice", "h", "customer").unwrap();
        let u2 = store::create_user(&c, "talyon", "b@test.io", "Bob", "h", "customer").unwrap();
        let u3 =
            store::create_user(&c, "talyon", "optout@test.io", "Private", "h", "customer").unwrap();

        // User 3 opts out of anonymized platform stats
        sq.execute(
            "UPDATE users SET share_anonymized_stats = 0 WHERE id = ?1",
            [u3],
        )
        .unwrap();

        // Account currencies: u1 GBP, u2 USD, u3 USD
        sq.execute("INSERT INTO journal_accounts (user_id, account, starting_balance, currency, updated_ms) VALUES (?1, 1001, 5000, 'GBP', ?2)", rusqlite::params![u1, now]).unwrap();
        sq.execute("INSERT INTO journal_accounts (user_id, account, starting_balance, currency, updated_ms) VALUES (?1, 2002, 10000, 'USD', ?2)", rusqlite::params![u2, now]).unwrap();
        sq.execute("INSERT INTO journal_accounts (user_id, account, starting_balance, currency, updated_ms) VALUES (?1, 3003, 10000, 'USD', ?2)", rusqlite::params![u3, now]).unwrap();

        // u1 wins £100 on 0.20 lots XAUUSD (USD norm = $127; at 0.10 lot = $63.50)
        sq.execute(
            "INSERT INTO journal_entries (tenant_id, user_id, source, account, ticket, symbol, side, lots, open_price, close_price, stop_loss, opened_ms, closed_ms, profit, created_ms, updated_ms)
             VALUES ('talyon', ?1, 'trade', 1001, 1, 'XAUUSD', 'buy', 0.20, 3600.0, 3620.0, 3590.0, ?2, ?3, 100.0, ?2, ?3)",
            rusqlite::params![u1, now - 3600_000, now - 1000],
        ).unwrap();
        // u2 loses $50 on 0.50 lots EURUSD (USD norm = -$50; at 0.10 lot = -$10.00)
        sq.execute(
            "INSERT INTO journal_entries (tenant_id, user_id, source, account, ticket, symbol, side, lots, open_price, close_price, stop_loss, opened_ms, closed_ms, profit, created_ms, updated_ms)
             VALUES ('talyon', ?1, 'trade', 2002, 2, 'EURUSD', 'sell', 0.50, 1.1000, 1.1050, 1.1050, ?2, ?3, -50.0, ?2, ?3)",
            rusqlite::params![u2, now - 3600_000, now - 1000],
        ).unwrap();
        // u3 (opted out!) wins $99,999 — MUST BE EXCLUDED!
        sq.execute(
            "INSERT INTO journal_entries (tenant_id, user_id, source, account, ticket, symbol, side, lots, opened_ms, closed_ms, profit, created_ms, updated_ms)
             VALUES ('talyon', ?1, 'trade', 3003, 3, 'BTCUSD', 'buy', 10.0, ?2, ?3, 99999.0, ?2, ?3)",
            rusqlite::params![u3, now - 3600_000, now - 1000],
        ).unwrap();

        let perf = build_platform_performance(&c, now, 30, "", true).unwrap();
        assert_eq!(perf["anonymized"], true);
        assert_eq!(perf["summary"]["trades"], 2);
        assert_eq!(perf["summary"]["wins"], 1);
        assert_eq!(perf["summary"]["losses"], 1);
        assert_eq!(perf["summary"]["total_won_usd"], 127.0);
        assert_eq!(perf["summary"]["total_lost_usd"], 50.0);
        assert_eq!(perf["summary"]["net_pnl_usd"], 77.0);
        assert_eq!(perf["summary"]["total_lots"], 0.7);
        assert_eq!(perf["summary"]["equal_weight_0_10_lot_won_usd"], 63.5);
        assert_eq!(perf["summary"]["equal_weight_0_10_lot_lost_usd"], 10.0);
        assert_eq!(perf["summary"]["equal_weight_0_10_lot_net_usd"], 53.5);
        assert_eq!(perf["summary"]["equal_weight_1_00_lot_net_usd"], 535.0);
        assert_eq!(perf["privacy"]["opted_in_users"], 2);
        assert_eq!(perf["privacy"]["opted_out_users"], 1);
        assert_eq!(perf["privacy"]["contributing_traders"], 2);
        assert_eq!(perf["by_currency"].as_array().unwrap().len(), 2);
    }
}
