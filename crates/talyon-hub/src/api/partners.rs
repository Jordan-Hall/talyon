//! White-label plans, applications and the owner's decision. The public half
//! only records a request; a brand exists only after a platform owner
//! approves it (`crate::partners`).

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, Path, State as AxState};
use axum::http::{HeaderMap, Uri};
use serde::Deserialize;
use serde_json::{Value, json};

use super::security::{mail_ready, send_later};
use super::{Actor, ApiError, ApiResult, State, client_ip, make_user};
use crate::partners::{self, Application};
use crate::storage::Connection;
use crate::store;

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn token_hash(hub: &State, token: &str) -> String {
    hex(&crate::mfa::code_hash(
        &hub.profile_key,
        "partner-token",
        0,
        token,
    ))
}

pub(super) fn code_hash(hub: &State, token: &str, code: &str) -> String {
    hex(&crate::mfa::code_hash(
        &hub.profile_key,
        "partner-code",
        0,
        &format!("{token}{code}"),
    ))
}

/// The platform and the name its site goes by.
pub(super) fn platform(hub: &State, c: &Connection) -> ApiResult<(store::Tenant, String)> {
    let t = store::platform_tenant(c)?;
    let name = hub
        .cfg
        .web
        .sites
        .get(&t.id)
        .and_then(|s| s.name.clone())
        .unwrap_or_else(|| t.name.clone());
    Ok((t, name))
}

/// Plans are offered on the platform's own site only, never on a brand's.
pub(super) fn offered(hub: &State, uri: &Uri, headers: &HeaderMap) -> ApiResult<String> {
    if hub.cfg.partners.plans.is_empty() {
        return Err(ApiError::not_found());
    }
    let (t, name) = platform(hub, &hub.db.lock().unwrap())?;
    if let Some(host) = super::site::request_host(uri, headers) {
        if super::site::brand_for_host(hub, &host)?.is_some_and(|b| b.id != t.id) {
            return Err(ApiError::not_found());
        }
    }
    Ok(name)
}

pub async fn plans(
    AxState(hub): AxState<State>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    offered(&hub, &uri, &headers)?;
    let p = &hub.cfg.partners;
    Ok(Json(json!({
        "plans": p.plans, "tax_note": p.tax_note, "annual_months": p.annual_months,
        "referral_percent": p.referral_percent, "referral_months": p.referral_months, "referral_override_percent": p.referral_override_percent,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apply {
    brand: String,
    contact: String,
    email: String,
    #[serde(default)]
    website: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    introduced_by: String,
    plan: String,
    billing: String,
    /// Hidden on the page: a person leaves it empty.
    #[serde(default)]
    company_fax: String,
}

pub(super) fn text(v: &str, max: usize, what: &str, needed: bool) -> ApiResult<String> {
    // One line, so nothing typed here can reshape an email.
    let v: String = v
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if needed && v.is_empty() {
        return Err(ApiError::bad(format!("{what} is needed")));
    }
    if v.chars().count() > max {
        return Err(ApiError::bad(format!(
            "{what} can be at most {max} characters"
        )));
    }
    Ok(v)
}

pub async fn apply(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    Json(a): Json<Apply>,
) -> ApiResult<Json<Value>> {
    let site = offered(&hub, &uri, &headers)?;
    mail_ready(&hub)?;
    let cfg = &hub.cfg.partners;
    let email = store::normalise_email(&a.email)
        .ok_or_else(|| ApiError::bad("a valid email is required"))?;
    let plan = cfg
        .plan(&a.plan)
        .ok_or_else(|| ApiError::bad("choose one of the plans"))?;
    if a.billing != "monthly" && !(a.billing == "annual" && cfg.annual_months > 0) {
        return Err(ApiError::bad("choose how to pay"));
    }
    let partner_code = a.introduced_by.trim();
    let affiliate = if partner_code.is_empty() || cfg.referral_percent == 0 {
        None
    } else {
        let p = super::affiliates::approved(&hub.db.lock().unwrap(), partner_code)?;
        if p.email == email {
            return Err(ApiError::bad("You cannot use your own partner code."));
        }
        Some(
            json!({"id": p.id, "upline": p.upline, "percent": cfg.referral_percent, "months": cfg.referral_months, "override_percent": cfg.referral_override_percent}),
        )
    };
    let app = Application {
        id: 0,
        brand: text(&a.brand, 80, "The brand name", true)?,
        contact: text(&a.contact, 80, "Your name", true)?,
        email,
        website: text(&a.website, 200, "The website", false)?,
        message: text(&a.message, 1000, "The message", false)?,
        introduced_by: text(&a.introduced_by, 120, "The partner code", false)?,
        plan: plan.id.clone(),
        billing: a.billing,
        terms: json!({"plan": plan, "annual_months": cfg.annual_months, "tax_note": cfg.tax_note, "affiliate": affiliate}),
        status: String::new(),
        tenant_id: None,
        address: None,
        created_ms: hub.now_ms(),
        decided_ms: None,
    };
    if !hub
        .limits
        .partner_ip
        .allow(&client_ip(&hub, &headers, peer))
        || !hub.limits.partner_email.allow(&app.email)
    {
        return Err(ApiError::too_many());
    }
    let token = crate::auth::random_token(24);
    if a.company_fax.is_empty() {
        let code = crate::mfa::numeric_code(8);
        partners::add(
            &hub.db.lock().unwrap(),
            &app,
            &token_hash(&hub, &token),
            &code_hash(&hub, &token, &code),
        )?;
        send_later(
            &hub,
            &site,
            app.email,
            format!("Your {site} application code"),
            format!(
                "Your code is {code}\n\nEnter it on the {site} partners page within an hour to send your application.\n\nIf you did not ask for this, ignore this email and nothing is sent."
            ),
        );
    }
    Ok(Json(json!({"token": token})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirm {
    pub(super) token: String,
    pub(super) code: String,
}

pub async fn confirm(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    Json(r): Json<Confirm>,
) -> ApiResult<Json<Value>> {
    let site = offered(&hub, &uri, &headers)?;
    if !hub
        .limits
        .partner_confirm_ip
        .allow(&client_ip(&hub, &headers, peer))
    {
        return Err(ApiError::too_many());
    }
    let (app, owners) = {
        let c = hub.db.lock().unwrap();
        let app = partners::confirm(
            &c,
            &token_hash(&hub, &r.token),
            &code_hash(&hub, &r.token, r.code.trim()),
            hub.now_ms(),
        )?
        .ok_or_else(|| {
            ApiError::bad(
                "That code is wrong or has expired. Check it, or apply again for a new one.",
            )
        })?;
        let (t, _) = platform(&hub, &c)?;
        store::audit(
            &c,
            &t.id,
            None,
            "partner.apply",
            &format!("partner:{}", app.id),
            json!({"plan": app.plan, "billing": app.billing}),
        )?;
        let owners: Vec<String> = store::list_users(&c, &t.id, "")?
            .into_iter()
            .filter(|u| u.active() && u.role == crate::caps::OWNER)
            .map(|u| u.email)
            .collect();
        (app, owners)
    };
    for to in owners {
        send_later(
            &hub,
            &site,
            to,
            format!("{} has applied for its own brand", app.brand),
            format!(
                "{} ({}) applied for the {} plan, paid {}.\n\nNothing is created until you approve it: open Staff, then White label and partners.",
                app.brand, app.contact, app.plan, app.billing
            ),
        );
    }
    Ok(Json(json!({"ok": true})))
}

/// Only an owner of the platform decides; `tenants.manage` alone does not.
pub(super) fn owner(a: &Actor) -> ApiResult<()> {
    if a.is_owner {
        Ok(())
    } else {
        Err(ApiError::forbid(
            "only the platform's owner can decide an application",
        ))
    }
}

pub async fn list(AxState(hub): AxState<State>, _a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(json!({"applications": partners::list(&c)?})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approve {
    /// The id the brand will have.
    tenant: String,
}

pub async fn approve(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(r): Json<Approve>,
) -> ApiResult<Json<Value>> {
    owner(&a)?;
    mail_ready(&hub)?;
    if !store::valid_tenant_id(&r.tenant) {
        return Err(ApiError::bad(
            "the brand id must be 2-40 lowercase letters or digits",
        ));
    }
    let app = {
        let mut c = hub.db.lock().unwrap();
        let tx = c.transaction()?;
        let app = partners::one(&tx, id)?
            .filter(|x| x.status == "waiting")
            .ok_or_else(|| ApiError::conflict("that application is not waiting"))?;
        if store::tenant(&tx, &r.tenant)?.is_some() {
            return Err(ApiError::conflict("a brand already has that id"));
        }
        // One step, so a second press makes no second brand.
        if partners::decide(&tx, id, "approved", Some(&r.tenant), hub.now_ms())? == 0 {
            return Err(ApiError::conflict("that application is not waiting"));
        }
        let (t, _) = platform(&hub, &tx)?;
        store::create_child_tenant(&tx, &r.tenant, &app.brand, "#D9A441", &t.id)?;
        let detail = json!({"tenant": r.tenant, "plan": app.plan, "billing": app.billing, "terms": app.terms});
        store::audit(
            &tx,
            &t.id,
            Some(a.id()),
            "partner.approve",
            &format!("partner:{id}"),
            detail,
        )?;
        tx.commit()?;
        app
    };
    hub.mirror
        .note(crate::surreal::Key::Brand(r.tenant.clone()));
    let (uid, _) = make_user(
        &hub,
        &r.tenant,
        &app.email,
        &app.contact,
        crate::caps::OWNER,
    )
    .await?;
    let c = hub.db.lock().unwrap();
    partners::set_owner(&c, id, uid)?;
    store::audit(
        &c,
        &r.tenant,
        Some(a.id()),
        "user.create",
        &format!("user:{uid}"),
        json!({"role": "owner", "by": "partner approval"}),
    )?;
    send_later(
        &hub,
        &app.brand,
        app.email,
        format!("{} is approved", app.brand),
        format!(
            "Your brand {} is approved and your owner login is ready under this email address.\n\nYour web address comes in the next email. Open it, choose \"Forgot password\" and enter this email to set your own password. Your logo and colour are under Staff, Branding.",
            app.brand
        ),
    );
    Ok(Json(json!({"application": partners::one(&c, id)?})))
}

pub async fn reject(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    owner(&a)?;
    let c = hub.db.lock().unwrap();
    let app = partners::one(&c, id)?.ok_or_else(ApiError::not_found)?;
    if partners::decide(&c, id, "rejected", None, hub.now_ms())? == 0 {
        return Err(ApiError::conflict("that application is not waiting"));
    }
    let (t, site) = platform(&hub, &c)?;
    store::audit(
        &c,
        &t.id,
        Some(a.id()),
        "partner.reject",
        &format!("partner:{id}"),
        json!({}),
    )?;
    send_later(
        &hub,
        &site,
        app.email,
        format!("Your {site} application"),
        format!(
            "We cannot offer {} a brand at the moment. Nothing was charged.",
            app.brand
        ),
    );
    Ok(Json(json!({"application": partners::one(&c, id)?})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
    /// The host name that opens the brand; null takes it away.
    address: Option<String>,
}

/// Names the platform itself answers on.
fn reserved(hub: &State, host: &str) -> bool {
    hub.cfg.web.domains.keys().any(|d| {
        host == d
            || [
                "www",
                "api",
                "live",
                "monitoring",
                "training",
                "mail",
                "auth",
            ]
            .iter()
            .any(|s| host == format!("{s}.{d}"))
    })
}

/// Gives an approved brand its web address, once the address really leads
/// here (DNS and the server's route are set outside the hub).
pub async fn address(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(r): Json<Address>,
) -> ApiResult<Json<Value>> {
    owner(&a)?;
    let host = r
        .address
        .map(|h| h.trim().trim_end_matches('.').to_lowercase());
    let c = hub.db.lock().unwrap();
    let app = partners::one(&c, id)?
        .filter(|x| x.status == "approved")
        .ok_or_else(|| ApiError::conflict("approve the application first"))?;
    if let Some(h) = &host {
        if !partners::valid_host(h) {
            return Err(ApiError::bad(
                "the address must be a host name such as trade.example.com",
            ));
        }
        if reserved(&hub, h) || partners::brand_at(&c, h)?.is_some_and(|t| Some(t) != app.tenant_id)
        {
            return Err(ApiError::conflict("that address is already in use"));
        }
    }
    partners::set_address(&c, id, host.as_deref())?;
    let (t, _) = platform(&hub, &c)?;
    store::audit(
        &c,
        &t.id,
        Some(a.id()),
        "partner.address",
        &format!("partner:{id}"),
        json!({"address": host}),
    )?;
    if let Some(h) = host.filter(|_| !app.email.is_empty()) {
        send_later(
            &hub,
            &app.brand,
            app.email,
            format!("{} has its web address", app.brand),
            format!(
                "{} opens at https://{h}\n\nChoose \"Forgot password\" there and enter this email to set your own password.",
                app.brand
            ),
        );
    }
    Ok(Json(json!({"application": partners::one(&c, id)?})))
}
