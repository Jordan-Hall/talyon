//! Sign-up, sign-in, token refresh, sign-out, password change. Reset and
//! second factors are in `security`.
//!
//! Sign-in is per tenant: the app sends its brand id (baked into the build)
//! with the email, and the same email may hold separate logins at two brands.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, Query, State as AxState};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::site::{brand_for_host, request_host, sso_cookie_domain};
use super::{ApiError, ApiResult, Caller, State, client_ip};
use crate::auth::{self as a, Claims};
use crate::caps::Cap;
use crate::store::{self, Refresh, Tenant, User};

fn sso_cookie_name(tenant_id: &str) -> String {
    let clean: String = tenant_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    format!("gd_sso_{clean}")
}

fn effective_host(uri: &Uri, headers: &HeaderMap) -> Option<String> {
    if let Some(fwd) = headers
        .get("x-forwarded-host")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').next().unwrap_or("").trim())
        .filter(|s| !s.is_empty())
    {
        let host = match fwd.rsplit_once(':') {
            Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
            _ => fwd,
        };
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if !host.is_empty() {
            return Some(host);
        }
    }
    request_host(uri, headers)
}

fn is_https_request(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("https"))
}

fn read_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(raw) = value.to_str() else { continue };
        for part in raw.split(';') {
            let Some((k, v)) = part.trim().split_once('=') else {
                continue;
            };
            if k.trim() == name && !v.trim().is_empty() {
                return Some(v.trim());
            }
        }
    }
    None
}

/// Build the HttpOnly brand-scoped cross-subdomain SSO cookie header.
pub(crate) fn build_sso_cookie(
    hub: &State,
    uri: &Uri,
    headers: &HeaderMap,
    user_id: i64,
    tenant_id: &str,
    family: &str,
    max_age_secs: i64,
) -> Option<HeaderValue> {
    let now = hub.now_ms();
    let token = hub.signer.sign(&Claims {
        sub: user_id,
        fam: family.to_string(),
        exp_ms: now + max_age_secs * 1000,
    });
    let name = sso_cookie_name(tenant_id);
    let mut parts = vec![
        format!("{name}={token}"),
        "Path=/".to_string(),
        "HttpOnly".to_string(),
        "SameSite=Lax".to_string(),
        format!("Max-Age={max_age_secs}"),
    ];
    if let Some(host) = effective_host(uri, headers) {
        if let Some(domain) = sso_cookie_domain(hub, &host, tenant_id) {
            parts.push(format!("Domain=.{domain}"));
        }
    }
    if is_https_request(headers) {
        parts.push("Secure".to_string());
    }
    HeaderValue::from_str(&parts.join("; ")).ok()
}

pub(crate) fn clear_sso_cookie(
    hub: &State,
    uri: &Uri,
    headers: &HeaderMap,
    tenant_id: &str,
) -> Option<HeaderValue> {
    let name = sso_cookie_name(tenant_id);
    let mut parts = vec![
        format!("{name}="),
        "Path=/".to_string(),
        "HttpOnly".to_string(),
        "SameSite=Lax".to_string(),
        "Max-Age=0".to_string(),
    ];
    if let Some(host) = effective_host(uri, headers) {
        if let Some(domain) = sso_cookie_domain(hub, &host, tenant_id) {
            parts.push(format!("Domain=.{domain}"));
        }
    }
    if is_https_request(headers) {
        parts.push("Secure".to_string());
    }
    HeaderValue::from_str(&parts.join("; ")).ok()
}

pub(crate) fn with_sso_cookie(
    hub: &State,
    uri: &Uri,
    headers: &HeaderMap,
    tokens: &Tokens,
    family: &str,
    body: Value,
) -> Response {
    let mut resp = Json(body).into_response();
    if let Some(cookie) = build_sso_cookie(
        hub,
        uri,
        headers,
        tokens.user.id,
        &tokens.user.tenant_id,
        family,
        tokens.refresh_expires_in,
    ) {
        resp.headers_mut().append(header::SET_COOKIE, cookie);
    }
    resp
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Register {
    /// The brand id the app was built for, e.g. "talyon".
    tenant: String,
    email: String,
    password: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    device: String,
    #[serde(default)]
    whatsapp: String,
    #[serde(default)]
    telegram: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    tenant: String,
    email: String,
    password: String,
    /// A label for the session ("Pixel 8"), shown to staff.
    #[serde(default)]
    device: String,
}

#[derive(Clone, Serialize)]
pub struct Tokens {
    pub(crate) access_token: String,
    /// Seconds.
    pub(crate) access_expires_in: i64,
    pub(crate) refresh_token: String,
    pub(crate) refresh_expires_in: i64,
    pub(crate) user: User,
    pub(crate) tenant: Option<Tenant>,
    #[serde(skip)]
    pub(crate) family: String,
}

/// Mint an access token and a refresh token in `family` (a new one at login).
pub fn issue(hub: &State, user: User, family: Option<String>, device: &str) -> ApiResult<Tokens> {
    let family = family.unwrap_or_else(|| a::random_token(16));
    let now = hub.now_ms();
    let access_ms = hub.cfg.access_token_minutes * 60_000;
    let refresh_ms = hub.cfg.refresh_token_days * 86_400_000;
    let refresh = a::random_token(32);
    let tenant = {
        let c = hub.db.lock().unwrap();
        store::insert_refresh(
            &c,
            user.id,
            &family,
            &a::sha256(refresh.as_bytes()),
            now + refresh_ms,
            &device.chars().take(80).collect::<String>(),
        )?;
        store::tenant(&c, &user.tenant_id)?
    };
    let access = hub.signer.sign(&Claims {
        sub: user.id,
        fam: family.clone(),
        exp_ms: now + access_ms,
    });
    Ok(Tokens {
        access_token: access,
        access_expires_in: access_ms / 1000,
        refresh_token: refresh,
        refresh_expires_in: refresh_ms / 1000,
        user,
        tenant,
        family,
    })
}

pub async fn register(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    Json(req): Json<Register>,
) -> ApiResult<Response> {
    if !hub
        .limits
        .register_ip
        .allow(&client_ip(&hub, &headers, peer))
    {
        return Err(ApiError::too_many());
    }
    {
        let c = hub.db.lock().unwrap();
        let t = store::tenant(&c, &req.tenant)?.ok_or_else(ApiError::not_found)?;
        if !t.active() || t.registration != "open" {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                "sign-up is closed for this brand; ask its staff for a login".into(),
            ));
        }
    }
    let email = store::normalise_email(&req.email)
        .ok_or_else(|| ApiError::bad("a valid email is required"))?;
    crate::members::normalise_whatsapp(&req.whatsapp).ok_or_else(|| {
        ApiError::bad("WhatsApp needs the full international number, e.g. +44 7700 900123")
    })?;
    crate::members::normalise_telegram(&req.telegram)
        .ok_or_else(|| ApiError::bad("a Telegram username is 5-32 letters, digits or _"))?;
    a::check_password_rules(&req.password).map_err(ApiError::bad)?;
    let name: String = req.name.trim().chars().take(120).collect();
    let password = req.password;
    let hash = tokio::task::spawn_blocking(move || a::hash_password(&password))
        .await
        .map_err(|_| ApiError::bad("could not hash"))?
        .map_err(ApiError::bad)?;
    let user = {
        let c = hub.db.lock().unwrap();
        // Sign-up only ever makes a customer; staff and admins are made by admins.
        let id = store::create_user(&c, &req.tenant, &email, &name, &hash, crate::caps::CUSTOMER)
            .map_err(|e| match ApiError::from(e) {
            e if e.0 == StatusCode::CONFLICT => {
                ApiError::conflict("that email already has an account")
            }
            e => e,
        })?;
        let contacts = crate::members::Profile {
            whatsapp: Some(req.whatsapp.clone()),
            telegram: Some(req.telegram.clone()),
            ..Default::default()
        };
        crate::members::set_profile(&c, &req.tenant, id, &contacts).map_err(ApiError::bad)?;
        store::audit(
            &c,
            &req.tenant,
            Some(id),
            "user.register",
            &format!("user:{id}"),
            json!({}),
        )?;
        hub.mirror.note(crate::surreal::Key::User(id));
        store::user_by_id(&c, id)?.ok_or_else(ApiError::not_found)?
    };
    let issued = issue(&hub, user, None, &req.device)?;
    let body = serde_json::to_value(&issued).unwrap();
    Ok(with_sso_cookie(
        &hub,
        &uri,
        &headers,
        &issued,
        &issued.family,
        body,
    ))
}

/// Tokens, or `{"mfa_required": true, "mfa_token", "methods"}` when the
/// account has a second factor (answered at `/v1/auth/mfa`).
pub async fn login(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    Json(req): Json<Login>,
) -> ApiResult<Response> {
    let email = store::normalise_email(&req.email).unwrap_or_default();
    let mut span = talyon_otel::SpanBuilder::start("hub.auth.login", talyon_otel::SpanKind::Server)
        .attr("tenant.id", &req.tenant)
        .attr("auth.email", &email)
        .attr("auth.device", &req.device);
    let ip = client_ip(&hub, &headers, peer);
    if !hub.limits.login_ip.allow(&ip)
        || !hub
            .limits
            .login_email
            .allow(&format!("{}\u{0}{email}", req.tenant))
    {
        span.set_attr("auth.outcome", "rate_limited");
        super::telemetry::emit_hub_span(
            &hub,
            span.error("rate_limited"),
            &req.tenant,
            None,
            Some(&email),
        );
        return Err(ApiError::too_many());
    }
    let (user, tenant_ok) = {
        let c = hub.db.lock().unwrap();
        let tenant_ok = store::tenant(&c, &req.tenant)?.is_some_and(|t| t.active());
        (store::user_by_email(&c, &req.tenant, &email)?, tenant_ok)
    };
    let stored = user
        .as_ref()
        .map(|u| u.password_hash.clone())
        .unwrap_or_else(|| a::decoy_hash().to_string());
    let password = req.password;
    let ok = tokio::task::spawn_blocking(move || a::verify_password(&password, &stored))
        .await
        .unwrap_or(false);
    match user {
        Some(u) if ok && u.active() && tenant_ok => {
            let uid = u.id;
            let utenant = u.tenant_id.clone();
            let uemail = u.email.clone();
            {
                let c = hub.db.lock().unwrap();
                store::audit(
                    &c,
                    &utenant,
                    Some(uid),
                    "user.password_ok",
                    &format!("user:{uid}"),
                    json!({"ip": ip}),
                )?;
            }
            let (out, issued) = super::security::after_password(&hub, u, &req.device)?;
            let outcome = if out.get("mfa_required").and_then(Value::as_bool) == Some(true) {
                "mfa_required"
            } else {
                "ok"
            };
            span.set_attr("auth.outcome", outcome);
            super::telemetry::emit_hub_span(&hub, span.ok(), &utenant, Some(uid), Some(&uemail));
            if let Some(toks) = issued {
                Ok(with_sso_cookie(
                    &hub,
                    &uri,
                    &headers,
                    &toks,
                    &toks.family,
                    out,
                ))
            } else {
                Ok(Json(out).into_response())
            }
        }
        _ => {
            span.set_attr("auth.outcome", "invalid_credentials");
            super::telemetry::emit_hub_span(
                &hub,
                span.error("email or password is wrong"),
                &req.tenant,
                None,
                Some(&email),
            );
            Err(ApiError(
                StatusCode::UNAUTHORIZED,
                "email or password is wrong".into(),
            ))
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefreshReq {
    refresh_token: String,
    /// Optional client-generated idempotency key for this rotation attempt.
    /// Re-presenting the same `(refresh_token, attempt_id)` within the short
    /// grace window returns the already-minted replacement tokens instead of
    /// revoking the session when a mobile response drops in transit.
    #[serde(default)]
    attempt_id: Option<String>,
}

const REFRESH_RETRY_GRACE_MS: i64 = 90_000;
const REFRESH_RETRY_MAX_ENTRIES: usize = 4096;

fn valid_attempt_id(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if (16..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()) {
        Some(s.to_string())
    } else {
        None
    }
}

pub async fn refresh(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    Json(req): Json<RefreshReq>,
) -> ApiResult<Response> {
    if !hub
        .limits
        .refresh_ip
        .allow(&client_ip(&hub, &headers, peer))
    {
        return Err(ApiError::too_many());
    }
    let token_hash = a::sha256(req.refresh_token.as_bytes());
    let attempt_id = valid_attempt_id(req.attempt_id.as_deref());
    let now = hub.now_ms();

    // Idempotent retry for a dropped mobile response: only matches the exact
    // same `(refresh_token, attempt_id)` within 90 s while the family is still
    // live and unrevoked. Any replay without the matching attempt_id falls
    // through to normal reuse detection and revokes the family.
    if let Some(ref aid) = attempt_id {
        let cached = {
            let mut cache = hub.refresh_retries.lock().unwrap();
            cache.retain(|_, (_, _, exp, _)| *exp > now);
            cache
                .get(&token_hash)
                .and_then(|(saved_aid, fam, _, toks)| {
                    if saved_aid == aid {
                        Some((fam.clone(), toks.clone()))
                    } else {
                        None
                    }
                })
        };
        if let Some((fam, toks)) = cached {
            let still_live = {
                let c = hub.db.lock().unwrap();
                store::family_live(&c, &fam)?
                    && store::user_by_id(&c, toks.user.id)?.is_some_and(|u| u.active())
                    && store::tenant(&c, &toks.user.tenant_id)?.is_some_and(|t| t.active())
            };
            if still_live {
                let body = serde_json::to_value(&toks).unwrap();
                return Ok(with_sso_cookie(&hub, &uri, &headers, &toks, &fam, body));
            }
            hub.refresh_retries.lock().unwrap().remove(&token_hash);
            return Err(ApiError::unauthorized());
        }
    }

    let (user, family, device) = {
        let c = hub.db.lock().unwrap();
        match store::spend_refresh(&c, &token_hash)? {
            Refresh::Valid(uid, fam, device) => {
                let u = store::user_by_id(&c, uid)?
                    .filter(User::active)
                    .ok_or_else(ApiError::unauthorized)?;
                if !store::tenant(&c, &u.tenant_id)?.is_some_and(|t| t.active()) {
                    return Err(ApiError::unauthorized());
                }
                (u, fam, device)
            }
            // Reuse has already revoked the whole family; its streams close too.
            Refresh::Reused(uid, fam) => {
                hub.fanout.disconnect_family(uid, &fam);
                return Err(ApiError::unauthorized());
            }
            Refresh::Invalid => return Err(ApiError::unauthorized()),
        }
    };
    let issued = issue(&hub, user, Some(family.clone()), &device)?;
    if let Some(aid) = attempt_id {
        let mut cache = hub.refresh_retries.lock().unwrap();
        cache.retain(|_, (_, _, exp, _)| *exp > now);
        if cache.len() >= REFRESH_RETRY_MAX_ENTRIES {
            cache.clear();
        }
        cache.insert(
            token_hash,
            (
                aid,
                family.clone(),
                now + REFRESH_RETRY_GRACE_MS,
                issued.clone(),
            ),
        );
    }
    let body = serde_json::to_value(&issued).unwrap();
    Ok(with_sso_cookie(
        &hub, &uri, &headers, &issued, &family, body,
    ))
}

/// Ends the session the refresh token belongs to: its tokens, the push
/// devices it registered, the shared brand SSO cookie, and the open streams.
pub async fn logout(
    AxState(hub): AxState<State>,
    uri: Uri,
    headers: HeaderMap,
    Json(req): Json<RefreshReq>,
) -> ApiResult<Response> {
    let mut cleared_tenant: Option<String> = None;
    {
        let c = hub.db.lock().unwrap();
        let hash = a::sha256(req.refresh_token.as_bytes());
        if let Some((user_id, fam)) = store::refresh_session(&c, &hash)? {
            store::revoke_family(&c, &fam)?;
            hub.fanout.disconnect_family(user_id, &fam);
            cleared_tenant = store::user_by_id(&c, user_id)?.map(|u| u.tenant_id);
        }
        if cleared_tenant.is_none() {
            if let Some(host) = effective_host(&uri, &headers) {
                if let Some(brand) = brand_for_host(&hub, &host)? {
                    cleared_tenant = Some(brand.id);
                }
            }
        }
        // Also revoke the family bound to the SSO cookie if it differs (e.g.
        // minted via sso/exchange on a sibling subdomain).
        if let Some(ref tid) = cleared_tenant {
            if let Some(raw) = read_cookie(&headers, &sso_cookie_name(tid)) {
                if let Some(claims) = hub.signer.verify(raw, hub.now_ms()) {
                    let _ = store::revoke_family(&c, &claims.fam);
                    hub.fanout.disconnect_family(claims.sub, &claims.fam);
                }
            }
        }
    }
    let mut resp = Json(json!({"ok": true})).into_response();
    if let Some(tid) = cleared_tenant {
        if let Some(cookie) = clear_sso_cookie(&hub, &uri, &headers, &tid) {
            resp.headers_mut().append(header::SET_COOKIE, cookie);
        }
    }
    Ok(resp)
}

/// Full logout: revokes EVERY refresh session for this user across all browsers,
/// subdomains, and phones, disconnects live streams/trading sessions, and clears
/// the brand-scoped SSO cookie.
pub async fn logout_all(
    AxState(hub): AxState<State>,
    caller: super::Caller,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    {
        let c = hub.db.lock().unwrap();
        store::revoke_user_sessions(&c, caller.user.id)?;
        hub.fanout.disconnect(caller.user.id);
        let _ = store::audit(
            &c,
            &caller.user.tenant_id,
            Some(caller.user.id),
            "user.logout_all",
            &format!("user:{}", caller.user.id),
            json!({}),
        );
    }
    let mut resp = Json(json!({"ok": true})).into_response();
    if let Some(cookie) = clear_sso_cookie(&hub, &uri, &headers, &caller.user.tenant_id) {
        resp.headers_mut().append(header::SET_COOKIE, cookie);
    }
    Ok(resp)
}

#[derive(Deserialize, Default)]
pub struct SsoExchangeReq {
    #[serde(default)]
    tenant: Option<String>,
    #[serde(default)]
    device: Option<String>,
}

/// Exchanges the brand-scoped HttpOnly cross-subdomain SSO cookie for a fresh,
/// dedicated per-origin refresh session (so every subdomain of a white-label
/// brand shares one login without refresh-token rotation collisions).
pub async fn sso_exchange(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    body: Option<Json<SsoExchangeReq>>,
) -> ApiResult<Response> {
    if !hub
        .limits
        .refresh_ip
        .allow(&client_ip(&hub, &headers, peer))
    {
        return Err(ApiError::too_many());
    }
    let req = body.map(|b| b.0).unwrap_or_default();
    let host_brand = match effective_host(&uri, &headers) {
        Some(h) => brand_for_host(&hub, &h)?,
        None => None,
    };
    let tenant_id = match (host_brand, req.tenant) {
        (Some(t), _) => t.id,
        (None, Some(t)) if !t.trim().is_empty() => t.trim().to_string(),
        _ => return Err(ApiError::unauthorized()),
    };
    let cookie_val =
        read_cookie(&headers, &sso_cookie_name(&tenant_id)).ok_or_else(ApiError::unauthorized)?;
    let claims = hub
        .signer
        .verify(cookie_val, hub.now_ms())
        .ok_or_else(ApiError::unauthorized)?;
    let user = {
        let c = hub.db.lock().unwrap();
        if !store::family_live(&c, &claims.fam)? {
            return Err(ApiError::unauthorized());
        }
        let u = store::user_by_id(&c, claims.sub)?
            .filter(User::active)
            .ok_or_else(ApiError::unauthorized)?;
        if u.tenant_id != tenant_id {
            return Err(ApiError::unauthorized());
        }
        if !store::tenant(&c, &u.tenant_id)?.is_some_and(|t| t.active()) {
            return Err(ApiError::unauthorized());
        }
        u
    };
    let device = req
        .device
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Website SSO");
    let issued = issue(&hub, user, None, device)?;
    let json_body = serde_json::to_value(&issued).unwrap();
    // Keep the shared SSO cookie bound to the original root family so logout
    // on any subdomain invalidates the whole browser SSO session cleanly.
    Ok(with_sso_cookie(
        &hub,
        &uri,
        &headers,
        &issued,
        &claims.fam,
        json_body,
    ))
}

#[derive(Deserialize, Default)]
pub struct ForwardQuery {
    #[serde(default)]
    require: Option<String>,
    #[serde(default)]
    tenant: Option<String>,
    #[serde(default)]
    redirect_login: Option<u8>,
}

/// Traefik ForwardAuth & external-service SSO verification endpoint.
/// Accepts the brand-scoped HttpOnly SSO cookie OR `Authorization: Bearer ...`,
/// verifies session liveness + optional capability (`require=monitor`), and
/// returns `200 OK` with `X-Auth-*` identity headers for downstream services
/// (e.g. Jaeger `/telemetry/` and `training.<brand-domain>`).
pub async fn forward_auth(
    AxState(hub): AxState<State>,
    uri: Uri,
    headers: HeaderMap,
    Query(q): Query<ForwardQuery>,
) -> Response {
    let host = effective_host(&uri, &headers);
    let host_brand = host
        .as_deref()
        .and_then(|h| brand_for_host(&hub, h).ok().flatten());
    let expected_tenant = host_brand.map(|t| t.id).or(q.tenant);

    // Try Bearer token first, then brand-scoped HttpOnly SSO cookie.
    let raw_token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| {
            s.strip_prefix("Bearer ")
                .or_else(|| s.strip_prefix("bearer "))
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            expected_tenant
                .as_deref()
                .and_then(|tid| read_cookie(&headers, &sso_cookie_name(tid)))
        });

    let unauth = || {
        let wants_html = headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|a| a.contains("text/html"));
        if q.redirect_login == Some(1) && wants_html {
            if let Some(ref h) = host {
                let loc = format!("https://{h}/sign-in");
                if let Ok(val) = HeaderValue::from_str(&loc) {
                    return (StatusCode::FOUND, [(header::LOCATION, val)]).into_response();
                }
            }
        }
        ApiError::unauthorized().into_response()
    };

    let Some(token) = raw_token else {
        return unauth();
    };
    let Some(claims) = hub.signer.verify(token, hub.now_ms()) else {
        return unauth();
    };
    let (user, role_caps, is_platform_tenant) = {
        let c = hub.db.lock().unwrap();
        let live = store::family_live(&c, &claims.fam).unwrap_or(false);
        if !live {
            return unauth();
        }
        let Ok(Some(u)) = store::user_by_id(&c, claims.sub) else {
            return unauth();
        };
        if !u.active() {
            return unauth();
        }
        let Ok(Some(own)) = store::tenant(&c, &u.tenant_id) else {
            return unauth();
        };
        if !own.active() {
            return unauth();
        }
        let Ok(caps_list) = store::caps_of_user(&c, &u) else {
            return unauth();
        };
        (u, caps_list, own.platform)
    };

    // Enforce brand isolation unless caller is a platform super-admin.
    let is_super = is_platform_tenant && role_caps.contains(&Cap::TenantsManage);
    if let Some(ref tid) = expected_tenant {
        if &user.tenant_id != tid && !is_super {
            return ApiError::forbidden().into_response();
        }
    }

    if q.require.as_deref() == Some("monitor") {
        let allowed = is_platform_tenant
            && (role_caps.contains(&Cap::ChannelsManage)
                || role_caps.contains(&Cap::TenantsManage)
                || role_caps.contains(&Cap::AuditViewAll));
        if !allowed {
            return ApiError::forbidden().into_response();
        }
    }

    let mut resp = (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "user_id": user.id,
            "email": user.email,
            "name": user.name,
            "tenant_id": user.tenant_id,
            "role": user.role,
        })),
    )
        .into_response();
    let rh = resp.headers_mut();
    let _ = HeaderValue::from_str(&user.id.to_string()).map(|v| rh.insert("x-auth-user-id", v));
    let _ = HeaderValue::from_str(&user.email).map(|v| rh.insert("x-auth-email", v));
    let _ = HeaderValue::from_str(&user.name).map(|v| rh.insert("x-auth-name", v));
    let _ = HeaderValue::from_str(&user.tenant_id).map(|v| rh.insert("x-auth-tenant", v));
    let _ = HeaderValue::from_str(&user.role).map(|v| rh.insert("x-auth-role", v));
    resp
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangePassword {
    current: String,
    new: String,
}

pub async fn change_password(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<ChangePassword>,
) -> ApiResult<Json<Value>> {
    a::check_password_rules(&req.new).map_err(ApiError::bad)?;
    if !hub.limits.login_email.allow(&format!(
        "{}\u{0}{}",
        caller.user.tenant_id, caller.user.email
    )) {
        return Err(ApiError::too_many());
    }
    let stored = caller.user.password_hash.clone();
    let (current, new) = (req.current, req.new);
    let hash = tokio::task::spawn_blocking(move || {
        a::verify_password(&current, &stored).then(|| a::hash_password(&new))
    })
    .await
    .map_err(|_| ApiError::bad("could not hash"))?
    .ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "current password is wrong".into()))?
    .map_err(ApiError::bad)?;
    let c = hub.db.lock().unwrap();
    store::set_password(&c, caller.user.id, &hash)?;
    // Every other session ends, streams and push devices too; this one keeps its family.
    store::revoke_sessions_except(&c, caller.user.id, Some(&caller.claims.fam))?;
    hub.fanout
        .disconnect_except(caller.user.id, Some(&caller.claims.fam));
    store::audit(
        &c,
        &caller.user.tenant_id,
        Some(caller.user.id),
        "user.password_changed",
        &format!("user:{}", caller.user.id),
        json!({}),
    )?;
    Ok(Json(json!({"ok": true})))
}

#[cfg(test)]
mod sso_tests {
    use super::*;

    fn test_hub_with_domains() -> State {
        let mut cfg = crate::config::Config::default();
        cfg.web
            .domains
            .insert("talyon.example".into(), "talyon".into());
        cfg.web
            .domains
            .insert("acmetrading.com".into(), "acme".into());
        let conn = crate::db::open_in_memory().unwrap();
        store::create_tenant(&conn, "acme", "Acme Trading", "#22aa88").unwrap();
        crate::build(
            cfg,
            conn,
            [9; 32],
            [8; 32],
            Some("test-ingest-token-1234567890"),
            std::sync::Arc::new(crate::push::Dispatcher {
                webpush: None,
                apns: Default::default(),
            }),
            std::sync::Arc::new(crate::mail::NoMail),
            std::sync::Arc::new(crate::snapshot::NoFetch),
            None,
            vec![],
        )
    }

    #[test]
    fn wildcard_subdomain_brand_and_cookie_domain_are_brand_isolated() {
        let hub = test_hub_with_domains();
        assert_eq!(
            brand_for_host(&hub, "talyon.example").unwrap().unwrap().id,
            "talyon"
        );
        assert_eq!(
            brand_for_host(&hub, "live.talyon.example")
                .unwrap()
                .unwrap()
                .id,
            "talyon"
        );
        assert_eq!(
            brand_for_host(&hub, "monitoring.talyon.example")
                .unwrap()
                .unwrap()
                .id,
            "talyon"
        );
        assert_eq!(
            brand_for_host(&hub, "training.acmetrading.com")
                .unwrap()
                .unwrap()
                .id,
            "acme"
        );
        assert!(
            brand_for_host(&hub, "eviltalyon.example")
                .unwrap()
                .is_none()
        );

        assert_eq!(
            sso_cookie_domain(&hub, "live.talyon.example", "talyon").as_deref(),
            Some("talyon.example")
        );
        assert_eq!(
            sso_cookie_domain(&hub, "live.acmetrading.com", "acme").as_deref(),
            Some("acmetrading.com")
        );
        assert!(sso_cookie_domain(&hub, "live.acmetrading.com", "talyon").is_none());
    }

    #[tokio::test]
    async fn unified_sso_cookie_exchanges_across_subdomains_and_enforces_forward_auth() {
        let hub = test_hub_with_domains();
        let pass_hash = a::hash_password("correct horse battery staple").unwrap();
        {
            let c = hub.db.lock().unwrap();
            store::create_user(
                &c,
                "talyon",
                "owner@talyon.test",
                "Jordan",
                &pass_hash,
                crate::caps::OWNER,
            )
            .unwrap();
            store::create_user(
                &c,
                "talyon",
                "member@talyon.test",
                "Sam",
                &pass_hash,
                crate::caps::CUSTOMER,
            )
            .unwrap();
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = crate::api::router(hub.clone());
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let base = format!("http://{addr}");
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        // 1. Owner signs in on root domain -> receives brand-scoped HttpOnly SSO cookie
        let login_res = http
            .post(format!("{base}/v1/auth/login"))
            .header("x-forwarded-host", "talyon.example")
            .header("x-forwarded-proto", "https")
            .json(&json!({"tenant":"talyon","email":"owner@talyon.test","password":"correct horse battery staple","device":"Web"}))
            .send()
            .await
            .unwrap();
        assert_eq!(login_res.status(), StatusCode::OK);
        let set_cookie = login_res
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(set_cookie.contains("gd_sso_talyon="));
        assert!(set_cookie.contains("Domain=.talyon.example"));
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("Secure"));
        let cookie_pair = set_cookie.split(';').next().unwrap().to_string();
        let login_json: Value = login_res.json().await.unwrap();
        let rt = login_json["refresh_token"].as_str().unwrap().to_string();

        // 2. Visiting live.talyon.example exchanges the cookie for a fresh local session
        let ex_res = http
            .post(format!("{base}/v1/auth/sso/exchange"))
            .header("x-forwarded-host", "live.talyon.example")
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(ex_res.status(), StatusCode::OK);

        // 3. ForwardAuth on monitoring.talyon.example?require=monitor succeeds for super-admin
        let fwd_ok = http
            .get(format!("{base}/v1/auth/forward?require=monitor"))
            .header("x-forwarded-host", "monitoring.talyon.example")
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(fwd_ok.status(), StatusCode::OK);
        assert_eq!(
            fwd_ok.headers().get("x-auth-email").unwrap(),
            "owner@talyon.test"
        );
        assert_eq!(fwd_ok.headers().get("x-auth-tenant").unwrap(), "talyon");

        // 4. Customer cookie works on training.* ForwardAuth, but is FORBIDDEN on ?require=monitor
        let cust_login = http
            .post(format!("{base}/v1/auth/login"))
            .header("x-forwarded-host", "live.talyon.example")
            .json(&json!({"tenant":"talyon","email":"member@talyon.test","password":"correct horse battery staple","device":"Web"}))
            .send()
            .await
            .unwrap();
        let cust_cookie = cust_login
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        let fwd_train = http
            .get(format!("{base}/v1/auth/forward"))
            .header("x-forwarded-host", "training.talyon.example")
            .header(header::COOKIE, &cust_cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(fwd_train.status(), StatusCode::OK);
        let fwd_mon_denied = http
            .get(format!("{base}/v1/auth/forward?require=monitor"))
            .header("x-forwarded-host", "monitoring.talyon.example")
            .header(header::COOKIE, &cust_cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(fwd_mon_denied.status(), StatusCode::FORBIDDEN);

        // 5. Logout revokes the family and clears the cookie -> subsequent exchange fails with 401
        let logout_res = http
            .post(format!("{base}/v1/auth/logout"))
            .header("x-forwarded-host", "live.talyon.example")
            .header(header::COOKIE, &cookie_pair)
            .json(&json!({"refresh_token": rt}))
            .send()
            .await
            .unwrap();
        assert_eq!(logout_res.status(), StatusCode::OK);
        assert!(
            logout_res
                .headers()
                .get(header::SET_COOKIE)
                .unwrap()
                .to_str()
                .unwrap()
                .contains("Max-Age=0")
        );

        let ex_after_logout = http
            .post(format!("{base}/v1/auth/sso/exchange"))
            .header("x-forwarded-host", "monitoring.talyon.example")
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(ex_after_logout.status(), StatusCode::UNAUTHORIZED);
        server.abort();
    }
}
