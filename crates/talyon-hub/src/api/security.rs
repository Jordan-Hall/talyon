//! Forgotten passwords and second factors.
//!
//! Reset: `forgot` emails an eight-digit code (20 minutes, five tries, a new
//! one voids the old); `reset` sets the new password with it and ends every
//! session. It never signs anyone in: the next sign-in still asks for the
//! second factor.
//!
//! Two-factor sign-in: when a password is right and the user has a second
//! factor, `login` answers with a challenge instead of tokens, and
//! `/v1/auth/mfa` trades it for tokens with an authenticator code, an emailed
//! code or a recovery code. A challenge lasts ten minutes and five tries.
//!
//! Nothing here says whether an email has a login: `forgot` answers the same
//! either way, and mail goes out after the answer.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, State as AxState};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};

use super::auth::{Tokens, issue, with_sso_cookie};
use super::{ApiError, ApiResult, Caller, State, client_ip};
use crate::auth as a;
use crate::mfa;
use crate::store::{self, User};

const RESET_MS: i64 = 20 * 60_000;
const CODE_MS: i64 = 10 * 60_000;
const CHALLENGE_MS: i64 = 10 * 60_000;

fn brand_name(hub: &State, tenant: &str) -> String {
    let c = hub.db.lock().unwrap();
    store::tenant(&c, tenant)
        .ok()
        .flatten()
        .map(|t| t.name)
        .unwrap_or_else(|| tenant.to_string())
}

/// Sends after the answer has gone, so the time taken says nothing about
/// whether the address has a login. A failure is logged without the address.
pub(super) fn send_later(hub: &State, brand: &str, to: String, subject: String, text: String) {
    let mailer = hub.mailer.clone();
    let brand = brand.to_string();
    tokio::spawn(async move {
        if let Err(e) = mailer.send_as(&brand, &to, &subject, &text).await {
            tracing::warn!("email not sent: {e}");
        }
    });
}

pub(super) fn mail_ready(hub: &State) -> ApiResult<()> {
    if hub.mailer.ready() {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "email is not set up on this server yet; ask the brand's staff".into(),
        ))
    }
}

/// The caller's password again, for changes to how they sign in.
pub(super) async fn confirm_password(hub: &State, user: &User, password: String) -> ApiResult<()> {
    if !hub
        .limits
        .login_email
        .allow(&format!("{}\u{0}{}", user.tenant_id, user.email))
    {
        return Err(ApiError::too_many());
    }
    let stored = user.password_hash.clone();
    let ok = tokio::task::spawn_blocking(move || a::verify_password(&password, &stored))
        .await
        .unwrap_or(false);
    ok.then_some(())
        .ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "password is wrong".into()))
}

/// Tokens, or, when the user has a second factor, a challenge to answer.
pub fn after_password(hub: &State, user: User, device: &str) -> ApiResult<(Value, Option<Tokens>)> {
    let sec = {
        let c = hub.db.lock().unwrap();
        store::security(&c, user.id)?
    };
    if !sec.two_factor() {
        let must_change = user.must_change_password;
        let issued = issue(hub, user, None, device)?;
        let mut tokens = serde_json::to_value(&issued).unwrap();
        // Signed in with a one-time password: the app asks for their own next.
        if must_change {
            tokens["must_change_password"] = json!(true);
        }
        return Ok((tokens, Some(issued)));
    }
    let token = a::random_token(32);
    let mut methods = Vec::new();
    if sec.totp_enabled {
        methods.push("totp");
    }
    if sec.email_codes {
        methods.push("email");
    }
    if sec.recovery_left > 0 {
        methods.push("recovery");
    }
    let c = hub.db.lock().unwrap();
    store::new_challenge(
        &c,
        user.id,
        &a::sha256(token.as_bytes()),
        &device.chars().take(80).collect::<String>(),
        hub.now_ms() + CHALLENGE_MS,
    )?;
    Ok((
        json!({"mfa_required": true, "mfa_token": token, "methods": methods, "expires_in": CHALLENGE_MS / 1000}),
        None,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Forgot {
    tenant: String,
    email: String,
}

pub async fn forgot(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<Forgot>,
) -> ApiResult<Json<Value>> {
    mail_ready(&hub)?;
    let email = store::normalise_email(&req.email)
        .ok_or_else(|| ApiError::bad("a valid email is required"))?;
    let ip = client_ip(&hub, &headers, peer);
    if !hub.limits.forgot_ip.allow(&ip)
        || !hub
            .limits
            .forgot_email
            .allow(&format!("{}\u{0}{email}", req.tenant))
    {
        return Err(ApiError::too_many());
    }
    let found: Vec<(String, String, String)> = {
        let c = hub.db.lock().unwrap();
        let tenant_ok = store::tenant(&c, &req.tenant)?.is_some_and(|t| t.active());
        let mut targets: Vec<User> = Vec::new();
        if tenant_ok {
            if let Some(u) = store::user_by_email(&c, &req.tenant, &email)?.filter(User::active) {
                targets.push(u);
            }
        }
        if targets.is_empty() && super::auth::allows_cross_tenant(&hub, &c, &req.tenant)? {
            for u in store::users_by_email(&c, &email)? {
                if u.active() && store::tenant(&c, &u.tenant_id)?.is_some_and(|t| t.active()) {
                    targets.push(u);
                }
            }
        }
        let now = hub.now_ms();
        let mut out = Vec::with_capacity(targets.len());
        for u in targets {
            let code = mfa::numeric_code(8);
            store::issue_code(
                &c,
                u.id,
                "reset",
                &mfa::code_hash(&hub.profile_key, "reset", u.id, &code),
                now + RESET_MS,
                now,
            )?;
            store::audit(
                &c,
                &u.tenant_id,
                Some(u.id),
                "user.reset_requested",
                &format!("user:{}", u.id),
                json!({"ip": ip, "requested_tenant": req.tenant}),
            )?;
            out.push((u.tenant_id, u.email, code));
        }
        out
    };
    if found.is_empty() {
        tracing::warn!(tenant = %req.tenant, email = %email, ip = %ip, "auth.forgot no active user matched");
    }
    for (tenant_id, to, code) in found {
        let brand = brand_name(&hub, &tenant_id);
        send_later(
            &hub,
            &brand,
            to,
            format!("Your {brand} password reset code"),
            format!(
                "Your {brand} password reset code is {code}\n\nEnter it in the {brand} app within 20 minutes to choose a new password.\n\nIf you did not ask for this, ignore this email. Your password stays as it is."
            ),
        );
    }
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reset {
    tenant: String,
    email: String,
    code: String,
    password: String,
}

pub async fn reset(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<Reset>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&hub, &headers, peer);
    if !hub.limits.reset_ip.allow(&ip) {
        return Err(ApiError::too_many());
    }
    a::check_password_rules(&req.password).map_err(ApiError::bad)?;
    let refused = || ApiError::bad("that code is wrong or has expired; ask for a new one");
    let email = store::normalise_email(&req.email).ok_or_else(refused)?;
    let user = {
        let c = hub.db.lock().unwrap();
        let tenant_ok = store::tenant(&c, &req.tenant)?.is_some_and(|t| t.active());
        let mut candidates: Vec<User> = Vec::new();
        if tenant_ok {
            if let Some(u) = store::user_by_email(&c, &req.tenant, &email)?.filter(User::active) {
                candidates.push(u);
            }
        }
        if super::auth::allows_cross_tenant(&hub, &c, &req.tenant)? {
            for u in store::users_by_email(&c, &email)? {
                if u.active()
                    && !candidates.iter().any(|existing| existing.id == u.id)
                    && store::tenant(&c, &u.tenant_id)?.is_some_and(|t| t.active())
                {
                    candidates.push(u);
                }
            }
        }
        let now = hub.now_ms();
        let mut matched: Option<User> = None;
        for u in candidates {
            if store::check_code(
                &c,
                u.id,
                "reset",
                &mfa::code_hash(&hub.profile_key, "reset", u.id, &req.code),
                now,
            )? {
                matched = Some(u);
                break;
            }
        }
        match matched {
            Some(u) => u,
            None => {
                tracing::warn!(tenant = %req.tenant, email = %email, ip = %ip, "auth.reset failed");
                return Err(refused());
            }
        }
    };
    let password = req.password;
    let hash = tokio::task::spawn_blocking(move || a::hash_password(&password))
        .await
        .map_err(|_| ApiError::bad("could not hash"))?
        .map_err(ApiError::bad)?;
    {
        let c = hub.db.lock().unwrap();
        store::set_password(&c, user.id, &hash)?;
        crate::social::disconnect_all(&c, user.id)?;
        store::revoke_sessions_except(&c, user.id, None)?;
        hub.fanout.disconnect(user.id);
        store::audit(
            &c,
            &user.tenant_id,
            Some(user.id),
            "user.password_reset",
            &format!("user:{}", user.id),
            json!({}),
        )?;
    }
    notice(
        &hub,
        &user,
        "Your password was reset",
        "Your password was just reset and every device was signed out.",
    );
    Ok(Json(json!({"ok": true})))
}

/// A short email saying a sign-in setting changed, so a change someone else
/// made does not go unnoticed.
pub(super) fn notice(hub: &State, user: &User, subject: &str, what: &str) {
    if !hub.mailer.ready() {
        return;
    }
    let brand = brand_name(hub, &user.tenant_id);
    send_later(
        hub,
        &brand,
        user.email.clone(),
        format!("{brand}: {subject}"),
        format!(
            "{what}\n\nIf this was not you, reset your password in the {brand} app now and tell {brand}."
        ),
    );
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    mfa_token: String,
    /// "totp" | "email" | "recovery"
    method: String,
    code: String,
}

pub async fn answer(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    Json(req): Json<Answer>,
) -> ApiResult<Response> {
    if !hub.limits.mfa_ip.allow(&client_ip(&hub, &headers, peer)) {
        return Err(ApiError::too_many());
    }
    let expired = || {
        ApiError(
            StatusCode::UNAUTHORIZED,
            "this sign-in has expired; sign in again".into(),
        )
    };
    let wrong = || ApiError(StatusCode::UNAUTHORIZED, "that code is wrong".into());
    let token_hash = a::sha256(req.mfa_token.as_bytes());
    let now = hub.now_ms();
    let user = {
        let c = hub.db.lock().unwrap();
        let (uid, _) = store::take_challenge_try(&c, &token_hash, now)?.ok_or_else(expired)?;
        let user = store::user_by_id(&c, uid)?
            .filter(User::active)
            .ok_or_else(expired)?;
        let sec = store::security(&c, uid)?;
        let passed = match req.method.as_str() {
            "totp" if sec.totp_enabled => {
                let (nonce, ct) = sec.totp_sealed.as_ref().ok_or_else(wrong)?;
                let secret =
                    mfa::open_secret(&hub.profile_key, uid, nonce, ct).ok_or_else(wrong)?;
                match mfa::verify_totp(&secret, &req.code, now, sec.totp_last_step) {
                    Some(step) => store::spend_totp_step(&c, uid, step)?,
                    None => false,
                }
            }
            "email" if sec.email_codes => store::check_code(
                &c,
                uid,
                "signin",
                &mfa::code_hash(&hub.profile_key, "signin", uid, &req.code),
                now,
            )?,
            "recovery" => store::spend_recovery_code(
                &c,
                uid,
                &mfa::code_hash(&hub.profile_key, "recovery", uid, &req.code),
                now,
            )?,
            _ => {
                return Err(ApiError::bad(
                    "that way of signing in is not set up for this account",
                ));
            }
        };
        if !passed {
            return Err(wrong());
        }
        store::finish_challenge(&c, &token_hash)?;
        store::audit(
            &c,
            &user.tenant_id,
            Some(uid),
            "user.login",
            &format!("user:{uid}"),
            json!({"second_factor": req.method}),
        )?;
        user
    };
    let device = {
        let c = hub.db.lock().unwrap();
        store::challenge_device(&c, &token_hash)
            .ok()
            .flatten()
            .unwrap_or_default()
    };
    let issued = issue(&hub, user, None, &device)?;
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmailMe {
    mfa_token: String,
}

/// Emails a sign-in code for a live challenge.
pub async fn email_code(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<EmailMe>,
) -> ApiResult<Json<Value>> {
    mail_ready(&hub)?;
    if !hub.limits.mfa_ip.allow(&client_ip(&hub, &headers, peer)) {
        return Err(ApiError::too_many());
    }
    let now = hub.now_ms();
    let user = {
        let c = hub.db.lock().unwrap();
        let uid = store::peek_challenge(&c, &a::sha256(req.mfa_token.as_bytes()), now)?
            .ok_or_else(|| {
                ApiError(
                    StatusCode::UNAUTHORIZED,
                    "this sign-in has expired; sign in again".into(),
                )
            })?;
        if !store::security(&c, uid)?.email_codes {
            return Err(ApiError::bad("email codes are not set up for this account"));
        }
        store::user_by_id(&c, uid)?.ok_or_else(ApiError::not_found)?
    };
    if !hub
        .limits
        .forgot_email
        .allow(&format!("{}\u{0}{}\u{0}signin", user.tenant_id, user.email))
    {
        return Err(ApiError::too_many());
    }
    let code = mfa::numeric_code(6);
    {
        let c = hub.db.lock().unwrap();
        store::issue_code(
            &c,
            user.id,
            "signin",
            &mfa::code_hash(&hub.profile_key, "signin", user.id, &code),
            now + CODE_MS,
            now,
        )?;
    }
    let brand = brand_name(&hub, &user.tenant_id);
    send_later(
        &hub,
        &brand,
        user.email.clone(),
        format!("Your {brand} sign-in code"),
        format!(
            "Your {brand} sign-in code is {code}\n\nIt works once, for 10 minutes. If you are not signing in, someone has your password: reset it in the {brand} app."
        ),
    );
    Ok(Json(json!({"ok": true})))
}

// ---- the caller's own settings ------------------------------------------------

pub async fn status(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let s = store::security(&c, caller.user.id)?;
    Ok(Json(json!({
        "totp": s.totp_enabled,
        "email_codes": s.email_codes,
        "recovery_left": s.recovery_left,
        "email_ready": hub.mailer.ready(),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WithPassword {
    pub(super) password: String,
}

/// A new authenticator secret to add to an app; in force once a code from it is confirmed.
pub async fn totp_start(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<WithPassword>,
) -> ApiResult<Json<Value>> {
    confirm_password(&hub, &caller.user, req.password).await?;
    let secret = mfa::new_secret();
    let (nonce, sealed) = mfa::seal_secret(&hub.profile_key, caller.user.id, &secret);
    let brand = brand_name(&hub, &caller.user.tenant_id);
    let c = hub.db.lock().unwrap();
    if store::security(&c, caller.user.id)?.totp_enabled {
        return Err(ApiError::conflict(
            "an authenticator app is already set up; turn it off first to move it",
        ));
    }
    store::set_pending_totp(&c, caller.user.id, &nonce, &sealed)?;
    Ok(Json(
        json!({"secret": mfa::base32(&secret), "uri": mfa::otpauth_uri(&brand, &caller.user.email, &secret)}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Code {
    code: String,
}

/// New recovery codes when a first second factor goes on; the plain codes
/// are shown once, only their hashes are kept.
fn first_recovery_codes(
    hub: &State,
    c: &crate::storage::Connection,
    user: i64,
) -> ApiResult<Option<Vec<String>>> {
    if store::security(c, user)?.recovery_left > 0 {
        return Ok(None);
    }
    let codes = mfa::recovery_codes();
    let hashes: Vec<Vec<u8>> = codes
        .iter()
        .map(|code| mfa::code_hash(&hub.profile_key, "recovery", user, code))
        .collect();
    store::set_recovery_codes(c, user, &hashes)?;
    Ok(Some(codes))
}

pub async fn totp_confirm(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<Code>,
) -> ApiResult<Json<Value>> {
    let uid = caller.user.id;
    let codes = {
        let c = hub.db.lock().unwrap();
        let s = store::security(&c, uid)?;
        if s.totp_enabled {
            return Err(ApiError::conflict("an authenticator app is already set up"));
        }
        let (nonce, ct) = s
            .totp_sealed
            .ok_or_else(|| ApiError::bad("start setting up the authenticator app first"))?;
        let secret = mfa::open_secret(&hub.profile_key, uid, &nonce, &ct)
            .ok_or_else(|| ApiError::bad("start again"))?;
        let step = mfa::verify_totp(&secret, &req.code, hub.now_ms(), 0).ok_or_else(|| {
            ApiError::bad("that code is wrong; check the phone's clock and try the next one")
        })?;
        store::enable_totp(&c, uid, step)?;
        let codes = first_recovery_codes(&hub, &c, uid)?;
        store::revoke_sessions_except(&c, uid, Some(&caller.claims.fam))?;
        hub.fanout.disconnect_except(uid, Some(&caller.claims.fam));
        store::audit(
            &c,
            &caller.user.tenant_id,
            Some(uid),
            "user.2fa_on",
            &format!("user:{uid}"),
            json!({"method": "totp"}),
        )?;
        codes
    };
    notice(
        &hub,
        &caller.user,
        "Authenticator app turned on",
        "Signing in now also needs a code from your authenticator app.",
    );
    Ok(Json(json!({"ok": true, "recovery_codes": codes})))
}

pub async fn email_start(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<WithPassword>,
) -> ApiResult<Json<Value>> {
    mail_ready(&hub)?;
    confirm_password(&hub, &caller.user, req.password).await?;
    let code = mfa::numeric_code(6);
    let now = hub.now_ms();
    {
        let c = hub.db.lock().unwrap();
        store::issue_code(
            &c,
            caller.user.id,
            "enrol_email",
            &mfa::code_hash(&hub.profile_key, "enrol_email", caller.user.id, &code),
            now + CODE_MS,
            now,
        )?;
    }
    let brand = brand_name(&hub, &caller.user.tenant_id);
    send_later(
        &hub,
        &brand,
        caller.user.email.clone(),
        format!("Confirm sign-in codes for {brand}"),
        format!(
            "Your code is {code}\n\nEnter it in the {brand} app to have sign-in codes sent to this address."
        ),
    );
    Ok(Json(json!({"ok": true})))
}

pub async fn email_confirm(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<Code>,
) -> ApiResult<Json<Value>> {
    let uid = caller.user.id;
    let codes = {
        let c = hub.db.lock().unwrap();
        if !store::check_code(
            &c,
            uid,
            "enrol_email",
            &mfa::code_hash(&hub.profile_key, "enrol_email", uid, &req.code),
            hub.now_ms(),
        )? {
            return Err(ApiError::bad("that code is wrong or has expired"));
        }
        store::set_email_codes(&c, uid, true)?;
        let codes = first_recovery_codes(&hub, &c, uid)?;
        store::revoke_sessions_except(&c, uid, Some(&caller.claims.fam))?;
        hub.fanout.disconnect_except(uid, Some(&caller.claims.fam));
        store::audit(
            &c,
            &caller.user.tenant_id,
            Some(uid),
            "user.2fa_on",
            &format!("user:{uid}"),
            json!({"method": "email"}),
        )?;
        codes
    };
    notice(
        &hub,
        &caller.user,
        "Sign-in codes by email turned on",
        "Signing in can now also use a code sent to this address.",
    );
    Ok(Json(json!({"ok": true, "recovery_codes": codes})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TurnOff {
    password: String,
    /// "totp" | "email"
    method: String,
}

pub async fn turn_off(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<TurnOff>,
) -> ApiResult<Json<Value>> {
    confirm_password(&hub, &caller.user, req.password).await?;
    let uid = caller.user.id;
    {
        let c = hub.db.lock().unwrap();
        match req.method.as_str() {
            "totp" => store::disable_totp(&c, uid)?,
            "email" => store::set_email_codes(&c, uid, false)?,
            _ => return Err(ApiError::bad("method must be totp or email")),
        }
        if !store::security(&c, uid)?.two_factor() {
            store::set_recovery_codes(&c, uid, &[])?;
        }
        store::revoke_sessions_except(&c, uid, Some(&caller.claims.fam))?;
        hub.fanout.disconnect_except(uid, Some(&caller.claims.fam));
        store::audit(
            &c,
            &caller.user.tenant_id,
            Some(uid),
            "user.2fa_off",
            &format!("user:{uid}"),
            json!({"method": req.method}),
        )?;
    }
    notice(
        &hub,
        &caller.user,
        "Two-step sign-in changed",
        "A way of confirming your sign-in was turned off.",
    );
    Ok(Json(json!({"ok": true})))
}

/// Ten new recovery codes; the old ones stop working.
pub async fn new_recovery_codes(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<WithPassword>,
) -> ApiResult<Json<Value>> {
    confirm_password(&hub, &caller.user, req.password).await?;
    let uid = caller.user.id;
    let c = hub.db.lock().unwrap();
    if !store::security(&c, uid)?.two_factor() {
        return Err(ApiError::bad("turn on two-step sign-in first"));
    }
    let codes = mfa::recovery_codes();
    let hashes: Vec<Vec<u8>> = codes
        .iter()
        .map(|code| mfa::code_hash(&hub.profile_key, "recovery", uid, code))
        .collect();
    store::set_recovery_codes(&c, uid, &hashes)?;
    store::audit(
        &c,
        &caller.user.tenant_id,
        Some(uid),
        "user.recovery_codes",
        &format!("user:{uid}"),
        json!({}),
    )?;
    Ok(Json(json!({"recovery_codes": codes})))
}

/// Staff: email a user a reset code (the user still sets the password).
pub async fn admin_send_reset(hub: &State, user: &User, by: i64) -> ApiResult<()> {
    mail_ready(hub)?;
    let code = mfa::numeric_code(8);
    let now = hub.now_ms();
    {
        let c = hub.db.lock().unwrap();
        store::issue_code(
            &c,
            user.id,
            "reset",
            &mfa::code_hash(&hub.profile_key, "reset", user.id, &code),
            now + RESET_MS,
            now,
        )?;
        store::audit(
            &c,
            &user.tenant_id,
            Some(by),
            "user.reset_sent",
            &format!("user:{}", user.id),
            json!({}),
        )?;
    }
    let brand = brand_name(hub, &user.tenant_id);
    send_later(
        hub,
        &brand,
        user.email.clone(),
        format!("Your {brand} password reset code"),
        format!(
            "{brand} sent you a password reset code: {code}\n\nIn the {brand} app, choose Forgot password, then enter this code within 20 minutes."
        ),
    );
    Ok(())
}

/// Staff: turn off a user's second factors (a lost phone), ending their sessions.
pub fn admin_clear_two_factor(hub: &State, user: &User, by: i64) -> ApiResult<()> {
    {
        let c = hub.db.lock().unwrap();
        store::clear_two_factor(&c, user.id)?;
        store::revoke_sessions_except(&c, user.id, None)?;
        hub.fanout.disconnect(user.id);
        store::audit(
            &c,
            &user.tenant_id,
            Some(by),
            "user.2fa_reset",
            &format!("user:{}", user.id),
            json!({}),
        )?;
    }
    notice(
        hub,
        user,
        "Two-step sign-in was reset",
        "Staff turned off two-step sign-in on your account. Set it up again in the app.",
    );
    Ok(())
}
