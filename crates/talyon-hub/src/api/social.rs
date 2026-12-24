//! Sign in with Google, Facebook or X, and connecting them (`crate::social`).
//!
//! 1. `start` answers with the provider's address and sets a cookie.
//! 2. The provider sends the browser to `callback`, which finds out who it is
//!    and goes back to the site. No token is ever in an address.
//! 3. The page calls `finish`, whose cookie names the answer. It gives what
//!    `/v1/auth/login` gives, second step included.
//!
//! Connecting is the same trip, started and finished by a signed-in member
//! who gave their password first.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, Path, Query, State as AxState};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::auth::{allows_cross_tenant, read_cookie, with_sso_cookie};
use super::security::{WithPassword, after_password, confirm_password, notice};
use super::site::{brand_for_host, request_host};
use super::{ApiError, ApiResult, Caller, State, client_ip};
use crate::social::{self, Failure, Provider, Purpose};
use crate::store::{self, User};

const DEVICE: &str = "Website";

fn limited(
    hub: &State,
    headers: &HeaderMap,
    peer: Option<ConnectInfo<SocketAddr>>,
) -> ApiResult<String> {
    let ip = client_ip(hub, headers, peer);
    if hub.limits.social_ip.allow(&ip) {
        Ok(ip)
    } else {
        Err(ApiError::too_many())
    }
}

/// The provider, when this very host offers it.
fn offered(hub: &State, uri: &Uri, headers: &HeaderMap, provider: &str) -> ApiResult<Provider> {
    let host = request_host(uri, headers).ok_or_else(ApiError::not_found)?;
    Provider::parse(provider)
        .filter(|p| hub.social.offered(&host).contains(p))
        .ok_or_else(ApiError::not_found)
}

fn cookie(hub: &State, value: &str, seconds: i64) -> HeaderValue {
    let secure = if hub.social.secure() { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={seconds}{secure}",
        hub.social.cookie_name()
    ))
    .expect("a cookie of plain characters")
}

fn leave(hub: &State, p: Provider, purpose: Purpose) -> ApiResult<Response> {
    let (url, browser) = hub
        .social
        .leave(p, purpose, hub.now_ms())
        .ok_or_else(ApiError::too_many)?;
    let mut resp = Json(json!({ "url": url })).into_response();
    resp.headers_mut()
        .append(header::SET_COOKIE, cookie(hub, &browser, 900));
    Ok(resp)
}

pub async fn start(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    Path(provider): Path<String>,
) -> ApiResult<Response> {
    limited(&hub, &headers, peer)?;
    let p = offered(&hub, &uri, &headers, &provider)?;
    leave(&hub, p, Purpose::SignIn)
}

pub async fn connect_start(
    AxState(hub): AxState<State>,
    caller: Caller,
    uri: Uri,
    headers: HeaderMap,
    Path(provider): Path<String>,
    Json(req): Json<WithPassword>,
) -> ApiResult<Response> {
    let p = offered(&hub, &uri, &headers, &provider)?;
    confirm_password(&hub, &caller.user, req.password).await?;
    leave(&hub, p, Purpose::Connect(caller.user.id))
}

#[derive(Deserialize)]
pub struct Answer {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
}

/// Back to one of two fixed pages, with one of three fixed words.
fn back_to(purpose: Option<Purpose>, how: &str) -> Response {
    let page = match purpose {
        Some(Purpose::Connect(_)) => "/account/security",
        _ => "/sign-in",
    };
    (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, format!("{page}?social={how}")),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::REFERRER_POLICY, "no-referrer".to_string()),
        ],
    )
        .into_response()
}

pub async fn callback(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Path(provider): Path<String>,
    Query(q): Query<Answer>,
) -> ApiResult<Response> {
    limited(&hub, &headers, peer)?;
    let p = Provider::parse(&provider).ok_or_else(ApiError::not_found)?;
    let browser = read_cookie(&headers, hub.social.cookie_name());
    let now = hub.now_ms();
    if q.code.is_empty() {
        let purpose = hub.social.cancelled(p, &q.state, browser, now);
        return Ok(back_to(purpose, "cancelled"));
    }
    Ok(
        match hub.social.arrive(p, &q.state, &q.code, browser, now).await {
            Ok(purpose) => back_to(Some(purpose), "done"),
            Err(Failure::Expired(purpose)) => back_to(purpose, "failed"),
            Err(Failure::Refused(purpose, why)) => {
                tracing::warn!("sign in with {} failed: {why}", p.name());
                back_to(Some(purpose), "failed")
            }
        },
    )
}

fn expired() -> ApiError {
    ApiError(
        StatusCode::UNAUTHORIZED,
        "this sign-in has expired; start again".into(),
    )
}

pub async fn finish(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let ip = limited(&hub, &headers, peer)?;
    let who = read_cookie(&headers, hub.social.cookie_name())
        .and_then(|b| hub.social.pick_up(b, Purpose::SignIn, hub.now_ms()))
        .ok_or_else(expired)?;
    let provider = who.provider.name();
    let host = request_host(&uri, &headers).ok_or_else(ApiError::not_found)?;
    let brand = brand_for_host(&hub, &host)?.ok_or_else(ApiError::not_found)?;
    let user = {
        let c = hub.db.lock().unwrap();
        let mut found: Option<User> = None;
        if let Some(uid) = social::owner(&c, &who)? {
            if let Some(u) = store::user_by_id(&c, uid)?.filter(User::active) {
                let here = u.tenant_id == brand.id || allows_cross_tenant(&hub, &c, &brand.id)?;
                if here && store::tenant(&c, &u.tenant_id)?.is_some_and(|t| t.active()) {
                    found = Some(u);
                }
            }
        }
        // One answer for not connected, disabled and another brand's.
        let u = found.ok_or_else(|| {
            ApiError::forbid(format!(
                "That {provider} account isn’t connected here yet. Sign in with your password, then connect {provider} in Sign-in and security."
            ))
        })?;
        social::used(&c, &who, hub.now_ms())?;
        store::audit(
            &c,
            &u.tenant_id,
            Some(u.id),
            "user.social_ok",
            &format!("user:{}", u.id),
            json!({"provider": who.provider.id(), "ip": ip}),
        )?;
        u
    };
    let (out, issued) = after_password(&hub, user, DEVICE)?;
    let mut resp = match issued {
        Some(t) => with_sso_cookie(&hub, &uri, &headers, &t, &t.family, out),
        None => Json(out).into_response(),
    };
    resp.headers_mut()
        .append(header::SET_COOKIE, cookie(&hub, "", 0));
    Ok(resp)
}

pub async fn connect_finish(
    AxState(hub): AxState<State>,
    caller: Caller,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let uid = caller.user.id;
    let who = read_cookie(&headers, hub.social.cookie_name())
        .and_then(|b| hub.social.pick_up(b, Purpose::Connect(uid), hub.now_ms()))
        .ok_or_else(expired)?;
    let provider = who.provider.name();
    {
        let c = hub.db.lock().unwrap();
        match social::owner(&c, &who)? {
            Some(o) if o != uid => {
                return Err(ApiError::conflict(format!(
                    "that {provider} account is already connected to another login"
                )));
            }
            Some(_) => {}
            None => {
                if social::list(&c, uid)?
                    .iter()
                    .any(|s| s.provider == who.provider.id())
                {
                    return Err(ApiError::conflict(format!(
                        "another {provider} account is already connected; disconnect it first"
                    )));
                }
                social::connect(&c, &caller.user, &who, hub.now_ms())?;
                store::audit(
                    &c,
                    &caller.user.tenant_id,
                    Some(uid),
                    "user.social_connect",
                    &format!("user:{uid}"),
                    json!({"provider": who.provider.id()}),
                )?;
            }
        }
    }
    notice(
        &hub,
        &caller.user,
        &format!("{provider} connected"),
        &format!("You can now sign in with your {provider} account."),
    );
    let mut resp = Json(json!({"ok": true, "provider": who.provider.id(), "label": who.label}))
        .into_response();
    resp.headers_mut()
        .append(header::SET_COOKIE, cookie(&hub, "", 0));
    Ok(resp)
}

pub async fn disconnect(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(provider): Path<String>,
    Json(req): Json<WithPassword>,
) -> ApiResult<Json<Value>> {
    let p = Provider::parse(&provider).ok_or_else(ApiError::not_found)?;
    confirm_password(&hub, &caller.user, req.password).await?;
    let gone = {
        let c = hub.db.lock().unwrap();
        let gone = social::disconnect(&c, caller.user.id, p)?;
        if gone {
            store::audit(
                &c,
                &caller.user.tenant_id,
                Some(caller.user.id),
                "user.social_disconnect",
                &format!("user:{}", caller.user.id),
                json!({"provider": p.id()}),
            )?;
        }
        gone
    };
    if gone {
        notice(
            &hub,
            &caller.user,
            &format!("{} disconnected", p.name()),
            &format!("You can no longer sign in with {}.", p.name()),
        );
    }
    Ok(Json(json!({"ok": true})))
}

/// What this host offers and what the member has connected, which they can
/// still disconnect after a provider is switched off.
pub async fn status(
    AxState(hub): AxState<State>,
    caller: Caller,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let offered = request_host(&uri, &headers)
        .map(|h| hub.social.offered(&h))
        .unwrap_or_default();
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"offered": offered, "connected": social::list(&c, caller.user.id)?}),
    ))
}
