//! Members (a brand's customers with contacts), their
//! own profile and Telegram link, and the brand's Telegram bot settings.

use axum::Json;
use axum::extract::{Path, Query, State as AxState};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Actor, ApiError, ApiResult, Caller, State, make_user};
use crate::members::{self, Profile};
use crate::surreal::Key;
use crate::{store, telegram};

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ProfileReq {
    name: Option<String>,
    whatsapp: Option<String>,
    telegram: Option<String>,
}

impl ProfileReq {
    fn profile(self) -> Profile {
        Profile {
            name: self.name,
            whatsapp: self.whatsapp,
            telegram: self.telegram,
        }
    }
}

/// Your own name, WhatsApp, and Telegram username.
pub async fn update_profile(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<ProfileReq>,
) -> ApiResult<Json<Value>> {
    let u = &caller.user;
    let c = hub.db.lock().unwrap();
    members::set_profile(&c, &u.tenant_id, u.id, &req.profile()).map_err(ApiError::bad)?;
    store::audit(
        &c,
        &u.tenant_id,
        Some(u.id),
        "member.profile",
        &format!("user:{}", u.id),
        json!({}),
    )?;
    hub.mirror.note(Key::User(u.id));
    Ok(Json(
        json!({"user": store::user_in(&c, &u.tenant_id, u.id)?}),
    ))
}

/// A one-time link that ties your Telegram account to this login.
pub async fn telegram_link(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let u = &caller.user;
    let c = hub.db.lock().unwrap();
    let bot = telegram::bot(&c, &hub.profile_key, &u.tenant_id)?
        .ok_or_else(|| ApiError::conflict("this brand has not set up its Telegram bot yet"))?;
    let code = telegram::new_link(&c, u.id)?;
    Ok(Json(
        json!({"url": format!("https://t.me/{}?start={code}", bot.username), "bot": bot.username}),
    ))
}

#[derive(Deserialize, Default)]
pub struct MemberQuery {
    #[serde(default)]
    q: String,
}

pub async fn list(
    AxState(hub): AxState<State>,
    a: Actor,
    Query(q): Query<MemberQuery>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"members": members::list(&c, &a.tenant, &q.q)?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewMember {
    name: String,
    /// Optional: without one, the member has a login only staff can hand over.
    #[serde(default)]
    email: String,
    #[serde(default)]
    whatsapp: String,
    #[serde(default)]
    telegram: String,
    /// MT5 account numbers to add for them.
    #[serde(default)]
    accounts: Vec<i64>,
}

/// Add a member by hand: a customer login, their contacts and accounts.
pub async fn create(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(req): Json<NewMember>,
) -> ApiResult<Json<Value>> {
    if req.name.trim().is_empty() {
        return Err(ApiError::bad("a name is required"));
    }
    let email = if req.email.trim().is_empty() {
        format!(
            "member-{}@members.invalid",
            crate::mfa::base32(&crate::mfa::new_secret()[..10]).to_lowercase()
        )
    } else {
        req.email.clone()
    };
    let profile = Profile {
        name: None,
        whatsapp: Some(req.whatsapp.clone()),
        telegram: Some(req.telegram.clone()),
    };
    {
        // Checked before a login is made for them.
        members::normalise_whatsapp(&req.whatsapp).ok_or_else(|| {
            ApiError::bad("WhatsApp needs the full international number, e.g. +44 7700 900123")
        })?;
        members::normalise_telegram(&req.telegram)
            .ok_or_else(|| ApiError::bad("a Telegram username is 5-32 letters, digits or _"))?;
    }
    let (id, temporary) =
        make_user(&hub, &a.tenant, &email, &req.name, crate::caps::CUSTOMER).await?;
    let c = hub.db.lock().unwrap();
    members::set_profile(&c, &a.tenant, id, &profile).map_err(ApiError::bad)?;
    for login in req.accounts.iter().filter(|l| **l > 0) {
        if store::accounts_with_login(&c, &a.tenant, *login)?.is_empty() {
            store::add_account(&c, &a.tenant, id, *login, "", "Vantage", "real")?;
        }
    }
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "member.create",
        &format!("user:{id}"),
        json!({"accounts": req.accounts.len()}),
    )?;
    hub.mirror.note(Key::User(id));
    let member = members::get(&c, &a.tenant, id)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(
        json!({"member": member, "temporary_password": temporary}),
    ))
}

pub async fn update(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
    Json(req): Json<ProfileReq>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    store::user_in(&c, &a.tenant, id)?
        .filter(|u| u.role == crate::caps::CUSTOMER)
        .ok_or_else(ApiError::not_found)?;
    members::set_profile(&c, &a.tenant, id, &req.profile()).map_err(ApiError::bad)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "member.update",
        &format!("user:{id}"),
        json!({}),
    )?;
    hub.mirror.note(Key::User(id));
    Ok(Json(json!({"user": store::user_in(&c, &a.tenant, id)?})))
}

/// Take a member off: no signals, out of the brand's Telegram groups.
pub async fn remove(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let n = {
        let c = hub.db.lock().unwrap();
        store::user_in(&c, &a.tenant, id)?
            .filter(|u| u.role == crate::caps::CUSTOMER)
            .ok_or_else(ApiError::not_found)?;
        let n = members::remove(&c, &a.tenant, id)?;
        hub.fanout.disconnect(id);
        store::audit(
            &c,
            &a.tenant,
            Some(a.id()),
            "member.remove",
            &format!("user:{id}"),
            json!({}),
        )?;
        hub.mirror.note(Key::User(id));
        n
    };
    let taken_out = telegram::reconcile(&hub, &a.tenant).await;
    Ok(Json(
        json!({"removed": n > 0, "taken_out_of_groups": taken_out}),
    ))
}

pub async fn restore(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    store::user_in(&c, &a.tenant, id)?
        .filter(|u| u.role == crate::caps::CUSTOMER)
        .ok_or_else(ApiError::not_found)?;
    let n = members::restore(&c, &a.tenant, id)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "member.restore",
        &format!("user:{id}"),
        json!({}),
    )?;
    hub.mirror.note(Key::User(id));
    Ok(Json(json!({"restored": n > 0})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotReq {
    token_action: TokenAction,
    #[serde(default, deserialize_with = "bot_token")]
    bot_token: Option<String>,
    groups: Vec<BotGroupReq>,
}

fn bot_token<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum TokenAction {
    Preserve,
    Change,
    Clear,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BotGroupReq {
    chat_id: String,
    title: String,
    invite_link: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotReview {
    expected_version: String,
}

impl BotReview {
    fn version(&self) -> ApiResult<i64> {
        let version = self
            .expected_version
            .parse::<i64>()
            .map_err(|_| ApiError::bad("invalid Telegram review version"))?;
        if version < 0 || version.to_string() != self.expected_version {
            return Err(ApiError::bad("invalid Telegram review version"));
        }
        Ok(version)
    }
}

impl BotReq {
    fn groups(&self) -> ApiResult<Vec<telegram::Group>> {
        if self.groups.len() > 100 {
            return Err(ApiError::bad("at most 100 Telegram groups are allowed"));
        }
        let mut seen = std::collections::HashSet::new();
        self.groups
            .iter()
            .map(|group| {
                let id = group
                    .chat_id
                    .parse::<i64>()
                    .map_err(|_| ApiError::bad("invalid Telegram chat ID"))?;
                if id == 0 || id.to_string() != group.chat_id || !seen.insert(id) {
                    return Err(ApiError::bad(
                        "Telegram chat IDs must be nonzero, exact and unique",
                    ));
                }
                if group.title.chars().count() > 200 || group.title.chars().any(char::is_control) {
                    return Err(ApiError::bad("invalid Telegram group title"));
                }
                if group.invite_link.len() > 2048 {
                    return Err(ApiError::bad("Telegram invite link is too long"));
                }
                if !group.invite_link.is_empty() {
                    let url = reqwest::Url::parse(&group.invite_link)
                        .map_err(|_| ApiError::bad("invalid Telegram invite link"))?;
                    if url.scheme() != "https"
                        || !matches!(url.host_str(), Some("t.me" | "telegram.me"))
                        || !url.username().is_empty()
                        || url.password().is_some()
                        || url.fragment().is_some()
                        || group
                            .invite_link
                            .chars()
                            .any(|character| character.is_whitespace() || character.is_control())
                    {
                        return Err(ApiError::bad("use an HTTPS Telegram invite link"));
                    }
                }
                Ok(telegram::Group {
                    chat_id: id,
                    title: group.title.clone(),
                    invite_link: group.invite_link.clone(),
                })
            })
            .collect()
    }

    fn token(&self) -> ApiResult<Option<&str>> {
        match (&self.token_action, &self.bot_token) {
            (TokenAction::Change, Some(token)) => {
                let token = token.trim();
                if token.is_empty()
                    || token.len() > 512
                    || token
                        .chars()
                        .any(|character| character.is_whitespace() || character.is_control())
                {
                    return Err(ApiError::bad("invalid Telegram bot token"));
                }
                Ok(Some(token))
            }
            (TokenAction::Preserve | TokenAction::Clear, None) => Ok(None),
            _ => Err(ApiError::bad("provide a token only when changing it")),
        }
    }
}

fn bot_response(c: &crate::storage::Connection, key: &[u8; 32], tenant: &str) -> ApiResult<Value> {
    let version = telegram::bot_version(c, tenant)?.to_string();
    Ok(match telegram::bot(c, key, tenant)? {
        Some(bot) => json!({"username": bot.username, "version": version,
            "groups": bot.groups.iter().map(|group| json!({"chat_id": group.chat_id.to_string(), "title": group.title, "invite_link": group.invite_link})).collect::<Vec<_>>() }),
        None => json!({"username": null, "groups": [], "version": version}),
    })
}

/// The brand's bot: its @username and signal groups (never the token).
pub async fn get_bot(AxState(hub): AxState<State>, a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(bot_response(&c, &hub.profile_key, &a.tenant)?))
}

pub async fn put_bot(
    AxState(hub): AxState<State>,
    a: Actor,
    Query(review): Query<BotReview>,
    Json(req): Json<BotReq>,
) -> ApiResult<Json<Value>> {
    let expected = review.version()?;
    let groups = req.groups()?;
    let token = req.token()?;
    if matches!(req.token_action, TokenAction::Clear) && !groups.is_empty() {
        return Err(ApiError::bad("clearing a bot requires an empty group list"));
    }
    // Refuse stale reviews before sending a write-only token to Telegram.
    {
        let c = hub.db.lock().unwrap();
        super::revalidate_actor(&c, &a, crate::caps::Cap::BrandingManage, hub.now_ms())?;
        if telegram::bot_version(&c, &a.tenant)? != expected {
            return Err(ApiError::conflict(
                "Telegram configuration changed; reload and review again",
            ));
        }
    }
    let username = match token {
        Some(token) => Some(
            telegram::check_token(&hub.http, token)
                .await
                .map_err(|_| ApiError::bad("Telegram did not accept that token"))?,
        ),
        None => None,
    };
    let mut c = hub.db.lock().unwrap();
    let tx = c.transaction()?;
    super::revalidate_actor(&tx, &a, crate::caps::Cap::BrandingManage, hub.now_ms())?;
    let version = telegram::advance_bot_version(&tx, &a.tenant, expected)?.ok_or_else(|| {
        ApiError::conflict("Telegram configuration changed; reload and review again")
    })?;
    match (&req.token_action, token, username) {
        (TokenAction::Change, Some(token), Some(username)) => {
            telegram::set_bot(&tx, &hub.profile_key, &a.tenant, token, &username, &groups)?
        }
        (TokenAction::Preserve, _, _) => {
            if telegram::bot(&tx, &hub.profile_key, &a.tenant)?.is_none()
                || telegram::set_groups(&tx, &a.tenant, &groups)? == 0
            {
                return Err(ApiError::bad("give the bot's token first"));
            }
        }
        (TokenAction::Clear, _, _) => {
            telegram::clear_bot(&tx, &a.tenant)?;
        }
        _ => return Err(ApiError::bad("invalid Telegram token action")),
    }
    telegram::stamp_bot(&tx, &a.tenant, version)?;
    store::audit(
        &tx,
        &a.tenant,
        Some(a.id()),
        "telegram.bot",
        "telegram",
        json!({"groups": groups.len(), "token_changed": matches!(req.token_action, TokenAction::Change), "cleared": matches!(req.token_action, TokenAction::Clear), "version": version.to_string()}),
    )?;
    let response = bot_response(&tx, &hub.profile_key, &a.tenant)?;
    tx.commit()?;
    Ok(Json(response))
}
