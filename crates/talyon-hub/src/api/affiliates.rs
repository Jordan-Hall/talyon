//! Partners: joining, their statement, and the owner's payments ledger
//! (`crate::affiliates`).

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, Path, State as AxState};
use axum::http::{HeaderMap, Uri};
use serde::Deserialize;
use serde_json::{Value, json};

use super::partners::{Confirm, code_hash, offered, owner, platform, text, token_hash};
use super::security::{mail_ready, send_later};
use super::{Actor, ApiError, ApiResult, State, client_ip};
use crate::affiliates::{self, Affiliate};
use crate::storage::Connection;
use crate::{partners, store};

/// The site's name, when it offers commission on sales.
fn open(hub: &State, uri: &Uri, headers: &HeaderMap) -> ApiResult<String> {
    if hub.cfg.partners.referral_percent == 0 {
        return Err(ApiError::not_found());
    }
    offered(hub, uri, headers)
}

/// The approved partner with this code.
pub(super) fn approved(c: &Connection, code: &str) -> ApiResult<Affiliate> {
    affiliates::by_code(c, code)?
        .filter(|a| a.status == "approved")
        .ok_or_else(|| {
            ApiError::bad("That partner code is not one of ours. Check it, or leave it empty.")
        })
}

fn send_code(hub: &State, site: &str, to: String, code: &str) {
    send_later(
        hub,
        site,
        to,
        format!("Your {site} partner code"),
        format!(
            "Your sign-in code is {code}\n\nEnter it on the {site} partners page within an hour.\n\nIf you did not ask for this, ignore this email."
        ),
    );
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Join {
    name: String,
    email: String,
    #[serde(default)]
    website: String,
    /// The code of the partner who introduced them.
    #[serde(default)]
    introduced_by: String,
    /// Hidden on the page: a person leaves it empty.
    #[serde(default)]
    company_fax: String,
}

pub async fn join(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    Json(j): Json<Join>,
) -> ApiResult<Json<Value>> {
    let site = open(&hub, &uri, &headers)?;
    mail_ready(&hub)?;
    let email = store::normalise_email(&j.email)
        .ok_or_else(|| ApiError::bad("a valid email is required"))?;
    let (name, website) = (
        text(&j.name, 80, "Your name", true)?,
        text(&j.website, 200, "The website", false)?,
    );
    if !hub
        .limits
        .partner_ip
        .allow(&client_ip(&hub, &headers, peer))
        || !hub.limits.partner_email.allow(&email)
    {
        return Err(ApiError::too_many());
    }
    let token = crate::auth::random_token(24);
    let c = hub.db.lock().unwrap();
    let upline = match j.introduced_by.trim() {
        "" => None,
        code => Some(approved(&c, code)?.id),
    };
    if !j.company_fax.is_empty() {
        return Ok(Json(json!({"token": token})));
    }
    // Whether someone has already joined is told to their inbox, not the page.
    if affiliates::by_email(&c, &email)?.is_some() {
        send_later(
            &hub,
            &site,
            email,
            format!("You have already joined {site} partners"),
            "Open the partners page and choose \"See my sales\".".into(),
        );
        return Ok(Json(json!({"token": token})));
    }
    let code = crate::mfa::numeric_code(8);
    let a = Affiliate {
        id: 0,
        code: crate::mfa::numeric_code(8),
        name,
        email,
        website,
        upline,
        status: String::new(),
        created_ms: hub.now_ms(),
        decided_ms: None,
    };
    affiliates::add(
        &c,
        &a,
        &token_hash(&hub, &token),
        &code_hash(&hub, &token, &code),
    )?;
    send_code(&hub, &site, a.email, &code);
    Ok(Json(json!({"token": token})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    email: String,
}

/// Emails a code that opens the partner's own statement.
pub async fn ask(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    Json(r): Json<Ask>,
) -> ApiResult<Json<Value>> {
    let site = open(&hub, &uri, &headers)?;
    mail_ready(&hub)?;
    let email = store::normalise_email(&r.email)
        .ok_or_else(|| ApiError::bad("a valid email is required"))?;
    if !hub
        .limits
        .partner_ip
        .allow(&client_ip(&hub, &headers, peer))
        || !hub.limits.partner_email.allow(&email)
    {
        return Err(ApiError::too_many());
    }
    let token = crate::auth::random_token(24);
    let c = hub.db.lock().unwrap();
    if let Some(a) = affiliates::by_email(&c, &email)? {
        let code = crate::mfa::numeric_code(8);
        affiliates::set_code(
            &c,
            a.id,
            &token_hash(&hub, &token),
            &code_hash(&hub, &token, &code),
            hub.now_ms(),
        )?;
        send_code(&hub, &site, a.email, &code);
    }
    Ok(Json(json!({"token": token})))
}

/// The right code confirms a new partner's email, and shows their statement.
pub async fn confirm(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    uri: Uri,
    headers: HeaderMap,
    Json(r): Json<Confirm>,
) -> ApiResult<Json<Value>> {
    let site = open(&hub, &uri, &headers)?;
    if !hub
        .limits
        .partner_confirm_ip
        .allow(&client_ip(&hub, &headers, peer))
    {
        return Err(ApiError::too_many());
    }
    let c = hub.db.lock().unwrap();
    let mut a = affiliates::use_code(
        &c,
        &token_hash(&hub, &r.token),
        &code_hash(&hub, &r.token, r.code.trim()),
        hub.now_ms(),
    )?
    .ok_or_else(|| {
        ApiError::bad("That code is wrong or has expired. Check it, or ask for a new one.")
    })?;
    if a.status == "unconfirmed" {
        if affiliates::by_email(&c, &a.email)?.is_some() {
            return Err(ApiError::conflict(
                "You have already joined. Choose \"See my sales\" instead.",
            ));
        }
        affiliates::decide(&c, a.id, "unconfirmed", "waiting", hub.now_ms())?;
        a.status = "waiting".into();
        let (t, _) = platform(&hub, &c)?;
        store::audit(
            &c,
            &t.id,
            None,
            "affiliate.join",
            &format!("affiliate:{}", a.id),
            json!({}),
        )?;
        for u in store::list_users(&c, &t.id, "")?
            .into_iter()
            .filter(|u| u.active() && u.role == crate::caps::OWNER)
        {
            let body = format!(
                "{} ({}) wants to sell white-label brands for commission.\n\nTheir code does not work until you approve it: open Staff, then White label and partners.",
                a.name, a.email
            );
            send_later(
                &hub,
                &site,
                u.email,
                format!("{} wants to be a partner", a.name),
                body,
            );
        }
    }
    let payments = affiliates::payments(&c)?;
    let ledger = affiliates::entries(&c)?;
    let brands = partners::list(&c)?;
    let mine: Vec<Value> = ledger
        .iter()
        .filter(|e| e.affiliate == a.id)
        .map(|e| {
            let app = payments.iter().find(|p| p.id == e.payment).and_then(|p| brands.iter().find(|b| b.id == p.application));
            // A brand's name is shown only to the partner who sold it.
            let sold = app.filter(|b| b.terms["affiliate"]["id"] == json!(a.id));
            json!({"amount": e.amount, "at_ms": e.at_ms, "paid_ms": e.paid_ms, "refund": e.amount < 0, "own_sale": sold.is_some(), "brand": sold.map(|b| b.brand.as_str()).unwrap_or("")})
        })
        .collect();
    let code = if a.status == "approved" {
        a.code.as_str()
    } else {
        ""
    };
    Ok(Json(
        json!({"name": a.name, "code": code, "status": a.status, "owed": affiliates::owed(&ledger, a.id), "entries": mine}),
    ))
}

pub async fn list(AxState(hub): AxState<State>, _a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let ledger = affiliates::entries(&c)?;
    let people: Vec<Value> = affiliates::list(&c)?
        .into_iter()
        .map(|a| {
            let earned: i64 = ledger.iter().filter(|e| e.affiliate == a.id).map(|e| e.amount).sum();
            let owed = affiliates::owed(&ledger, a.id);
            json!({"id": a.id, "code": a.code, "name": a.name, "email": a.email, "website": a.website, "upline": a.upline,
                "status": a.status, "created_ms": a.created_ms, "earned": earned, "owed": owed})
        })
        .collect();
    Ok(Json(
        json!({"partners": people, "payments": affiliates::payments(&c)?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decide {
    /// "approved" | "rejected" | "closed".
    status: String,
}

pub async fn decide(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(r): Json<Decide>,
) -> ApiResult<Json<Value>> {
    owner(&a)?;
    let mut db = hub.db.lock().unwrap();
    let c = db.transaction()?;
    let who = affiliates::one(&c, id)?.ok_or_else(ApiError::not_found)?;
    let n = match r.status.as_str() {
        "approved" | "rejected" => affiliates::decide(&c, id, "waiting", &r.status, hub.now_ms())?,
        "closed" => {
            if affiliates::owed(&affiliates::entries(&c)?, id) > 0 {
                return Err(ApiError::conflict("pay what they are owed first"));
            }
            affiliates::close(&c, id, hub.now_ms())?
        }
        _ => return Err(ApiError::bad("choose approved, rejected or closed")),
    };
    if n == 0 {
        return Err(ApiError::conflict("that has already been decided"));
    }
    let (t, site) = platform(&hub, &c)?;
    store::audit(
        &c,
        &t.id,
        Some(a.id()),
        "affiliate.decide",
        &format!("affiliate:{id}"),
        json!({"status": r.status}),
    )?;
    c.commit()?;
    let body = match r.status.as_str() {
        "approved" => format!("You are approved. Your partner code is {}.\n\nGive it to anyone who wants their own brand: they enter it when they apply. You earn only when a brand you introduced is approved and pays.", who.code),
        "rejected" => "We cannot take you on as a partner at the moment.".to_string(),
        _ => "Your partner account is closed. Your code no longer works and your details have been removed.".to_string(),
    };
    send_later(
        &hub,
        &site,
        who.email,
        format!("Your {site} partner account"),
        body,
    );
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pay {
    reference: String,
    /// Pence, without tax.
    amount: i64,
    paid_ms: i64,
}

/// The owner records money a brand really paid; only this earns commission.
pub async fn payment(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(r): Json<Pay>,
) -> ApiResult<Json<Value>> {
    owner(&a)?;
    let reference = text(&r.reference, 80, "The reference", true)?;
    if !(1..=100_000_000).contains(&r.amount) {
        return Err(ApiError::bad("enter what was paid, without tax"));
    }
    if r.paid_ms <= 0 || r.paid_ms > hub.now_ms() {
        return Err(ApiError::bad("the payment date cannot be in the future"));
    }
    let mut db = hub.db.lock().unwrap();
    let c = db.transaction()?;
    let app = partners::one(&c, id)?
        .filter(|x| x.status == "approved")
        .ok_or_else(|| ApiError::conflict("approve the application first"))?;
    let pay = affiliates::record(
        &c,
        id,
        &app.terms,
        &reference,
        r.amount,
        r.paid_ms,
        hub.now_ms(),
    )?
    .ok_or_else(|| ApiError::conflict("that reference is already recorded for this brand"))?;
    let (t, _) = platform(&hub, &c)?;
    store::audit(
        &c,
        &t.id,
        Some(a.id()),
        "partner.payment",
        &format!("partner:{id}"),
        json!({"payment": pay, "amount": r.amount, "reference": reference}),
    )?;
    c.commit()?;
    Ok(Json(json!({"payment": pay})))
}

pub async fn refund(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    owner(&a)?;
    let mut db = hub.db.lock().unwrap();
    let c = db.transaction()?;
    if !affiliates::refund(&c, id, hub.now_ms())? {
        return Err(ApiError::conflict(
            "that payment does not exist or is already refunded",
        ));
    }
    let (t, _) = platform(&hub, &c)?;
    store::audit(
        &c,
        &t.id,
        Some(a.id()),
        "partner.refund",
        &format!("payment:{id}"),
        json!({}),
    )?;
    c.commit()?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settle {
    /// What the owner saw as owed, so a change in between is not paid by mistake.
    amount: i64,
}

pub async fn settle(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(r): Json<Settle>,
) -> ApiResult<Json<Value>> {
    owner(&a)?;
    let mut db = hub.db.lock().unwrap();
    let c = db.transaction()?;
    if !affiliates::settle(&c, id, r.amount, hub.now_ms())? {
        return Err(ApiError::conflict("what is owed has changed; look again"));
    }
    let (t, _) = platform(&hub, &c)?;
    store::audit(
        &c,
        &t.id,
        Some(a.id()),
        "affiliate.paid",
        &format!("affiliate:{id}"),
        json!({"amount": r.amount}),
    )?;
    c.commit()?;
    Ok(Json(json!({"ok": true})))
}
