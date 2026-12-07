//! Each brand's own Telegram bot: links members' Telegram accounts, lets only
//! entitled members into the brand's signal groups, takes out those who lose
//! access.
//!
//! The owner makes the bot (@BotFather), makes it an admin of each signal
//! group with "invite users" and "ban users", and gives each group a
//! join-request invite link. The hub keeps the bot's token sealed.
//!
//! - Linking: the app asks for a link (`/v1/me/telegram/link`), the member
//!   opens `t.me/<bot>?start=<code>`, and the bot records their Telegram id.
//! - Joining: a join request is approved only for a linked member who gets
//!   signals now ([`crate::members::entitled`]); anyone else is declined and
//!   told why.
//! - Leaving: every few minutes, and straight after a removal,
//!   anyone the bot let in who no longer gets signals is taken out (banned and
//!   unbanned at once, so they can come back when restored).

use std::sync::Arc;
use std::time::Duration;

use crate::storage::{Connection, OptionalExtension, params, q};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hub::Hub;
use crate::{members, mfa, store};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Group {
    pub chat_id: i64,
    #[serde(default)]
    pub title: String,
    /// A join-request link for the group, sent to members once linked.
    #[serde(default)]
    pub invite_link: String,
}

#[derive(Debug, Clone)]
pub struct Bot {
    pub tenant: String,
    pub token: String,
    pub username: String,
    pub groups: Vec<Group>,
    pub next_update: i64,
    /// Configuration revision captured by this polling instance.
    pub version: i64,
}

fn label(tenant: &str) -> String {
    format!("telegram-bot\0{tenant}")
}

pub fn set_bot(
    c: &Connection,
    key: &[u8; 32],
    tenant: &str,
    token: &str,
    username: &str,
    groups: &[Group],
) -> crate::storage::Result<()> {
    let (nonce, ct) = mfa::seal_labelled(key, &label(tenant), token.as_bytes());
    c.execute(
        q("INSERT INTO telegram_bots (tenant_id, nonce, token, username, groups, next_update, updated_ms) VALUES (?1,?2,?3,?4,?5,0,?6)
         ON CONFLICT (tenant_id) DO UPDATE SET nonce = excluded.nonce, token = excluded.token, username = excluded.username,
         groups = excluded.groups, next_update = 0, updated_ms = excluded.updated_ms",
          "LET $r = (SELECT VALUE id FROM telegram_bots WHERE tenant_id = $p1)[0];
           IF $r = NONE { CREATE telegram_bots SET tenant_id = $p1, nonce = $p2, token = $p3, username = $p4, groups = $p5, next_update = 0, updated_ms = $p6 } ELSE { UPDATE $r SET tenant_id = $p1, nonce = $p2, token = $p3, username = $p4, groups = $p5, next_update = 0, updated_ms = $p6 }"),
        params![tenant, nonce, ct, username, serde_json::to_string(groups).unwrap(), crate::db::now_ms()],
    )?;
    Ok(())
}

pub fn set_groups(c: &Connection, tenant: &str, groups: &[Group]) -> crate::storage::Result<usize> {
    c.execute(
        q(
            "UPDATE telegram_bots SET groups = ?1, updated_ms = ?2 WHERE tenant_id = ?3",
            "UPDATE telegram_bots SET groups = $p1, updated_ms = $p2 WHERE tenant_id = $p3",
        ),
        params![
            serde_json::to_string(groups).unwrap(),
            crate::db::now_ms(),
            tenant
        ],
    )
}

/// Take the brand's bot away (its token and groups); the version stays.
pub fn clear_bot(c: &Connection, tenant: &str) -> crate::storage::Result<usize> {
    c.execute(
        q(
            "DELETE FROM telegram_bots WHERE tenant_id=?1",
            "DELETE telegram_bots WHERE tenant_id = $p1 RETURN BEFORE",
        ),
        [tenant],
    )
}

/// Mark the bot's row with the configuration version that wrote it.
pub fn stamp_bot(c: &Connection, tenant: &str, version: i64) -> crate::storage::Result<usize> {
    c.execute(
        q(
            "UPDATE telegram_bots SET updated_ms=?1 WHERE tenant_id=?2",
            "UPDATE telegram_bots SET updated_ms = $p1 WHERE tenant_id = $p2",
        ),
        params![version, tenant],
    )
}

pub fn bot_version(c: &Connection, tenant: &str) -> crate::storage::Result<i64> {
    Ok(c.query_row(
        q(
            "SELECT version FROM telegram_bot_versions WHERE tenant_id=?1",
            "SELECT VALUE version FROM telegram_bot_versions WHERE tenant_id = $p1",
        ),
        [tenant],
        |row| row.get(0),
    )
    .optional()?
    .unwrap_or(0))
}

/// The caller owns the transaction, including its audit row and commit.
pub fn advance_bot_version(
    c: &Connection,
    tenant: &str,
    expected: i64,
) -> crate::storage::Result<Option<i64>> {
    let current = bot_version(c, tenant)?;
    if expected < 0 || current != expected {
        return Ok(None);
    }
    let Some(next) = current.checked_add(1) else {
        return Ok(None);
    };
    let next = next.max(crate::db::now_ms());
    c.execute(
        q("INSERT INTO telegram_bot_versions (tenant_id,version) VALUES (?1,?2)
        ON CONFLICT (tenant_id) DO UPDATE SET version=excluded.version",
          "LET $r = (SELECT VALUE id FROM telegram_bot_versions WHERE tenant_id = $p1)[0];
           IF $r = NONE { CREATE telegram_bot_versions SET tenant_id = $p1, version = $p2 } ELSE { UPDATE $r SET tenant_id = $p1, version = $p2 }"),
        params![tenant, next],
    )?;
    Ok(Some(next))
}

fn bot_row(key: &[u8; 32], r: &crate::storage::Row) -> crate::storage::Result<Option<Bot>> {
    let tenant: String = r.get("tenant_id")?;
    let nonce: Vec<u8> = r.get("nonce")?;
    let ct: Vec<u8> = r.get("token")?;
    let Some(token) = mfa::open_labelled(key, &label(&tenant), &nonce, &ct)
        .and_then(|t| String::from_utf8(t).ok())
    else {
        return Ok(None);
    };
    Ok(Some(Bot {
        tenant,
        token,
        username: r.get("username")?,
        groups: serde_json::from_str(&r.get::<_, String>("groups")?).unwrap_or_default(),
        next_update: r.get("next_update")?,
        version: r.get("updated_ms")?,
    }))
}

pub fn bot(c: &Connection, key: &[u8; 32], tenant: &str) -> crate::storage::Result<Option<Bot>> {
    Ok(c.query_row(
        q(
            "SELECT * FROM telegram_bots WHERE tenant_id = ?1",
            "SELECT * FROM telegram_bots WHERE tenant_id = $p1",
        ),
        [tenant],
        |r| bot_row(key, r),
    )
    .optional()?
    .flatten())
}

pub fn bots(c: &Connection, key: &[u8; 32]) -> crate::storage::Result<Vec<Bot>> {
    let mut st = c.prepare(q(
        "SELECT * FROM telegram_bots ORDER BY tenant_id",
        "SELECT * FROM telegram_bots ORDER BY tenant_id",
    ))?;
    let rows = st.query_map([], |r| bot_row(key, r))?;
    Ok(rows.filter_map(|r| r.ok().flatten()).collect())
}

fn bot_current(c: &Connection, bot: &Bot) -> crate::storage::Result<bool> {
    c.query_row(
        q("SELECT EXISTS(SELECT 1 FROM telegram_bots WHERE tenant_id=?1 AND updated_ms=?2)",
          "RETURN count(SELECT VALUE id FROM telegram_bots WHERE tenant_id = $p1 AND updated_ms = $p2 LIMIT 1) > 0"),
        params![bot.tenant, bot.version],
        |row| row.get(0),
    )
}

fn advance_updates(c: &Connection, bot: &Bot, next: i64) -> crate::storage::Result<usize> {
    c.execute(q("UPDATE telegram_bots SET next_update=MAX(next_update,?1) WHERE tenant_id=?2 AND updated_ms=?3",
              "UPDATE telegram_bots SET next_update = math::max([next_update, $p1]) WHERE tenant_id = $p2 AND updated_ms = $p3"),
        params![next, bot.tenant, bot.version])
}

/// A one-time code for the member to send the bot, good for an hour.
pub fn new_link(c: &Connection, user: i64) -> crate::storage::Result<String> {
    let code = mfa::base32(&mfa::new_secret());
    c.execute(
        q(
            "DELETE FROM telegram_links WHERE user_id = ?1 OR expires_ms < ?2",
            "DELETE telegram_links WHERE user_id = $p1 OR expires_ms < $p2",
        ),
        params![user, crate::db::now_ms()],
    )?;
    c.execute(
        q(
            "INSERT INTO telegram_links (code_hash, user_id, expires_ms) VALUES (?1,?2,?3)",
            "CREATE telegram_links SET code_hash = $p1, user_id = $p2, expires_ms = $p3",
        ),
        params![
            crate::auth::sha256(code.as_bytes()),
            user,
            crate::db::now_ms() + 3_600_000
        ],
    )?;
    Ok(code)
}

fn take_link(c: &Connection, code: &str) -> crate::storage::Result<Option<i64>> {
    let hash = crate::auth::sha256(code.trim().as_bytes());
    let user = c.query_row(
        q("SELECT user_id FROM telegram_links WHERE code_hash = ?1 AND expires_ms >= ?2", "SELECT VALUE user_id FROM telegram_links WHERE code_hash = $p1 AND expires_ms >= $p2"),
        params![hash, crate::db::now_ms()], |r| r.get(0)).optional()?;
    c.execute(
        q(
            "DELETE FROM telegram_links WHERE code_hash = ?1",
            "DELETE telegram_links WHERE code_hash = $p1",
        ),
        [hash],
    )?;
    Ok(user)
}

pub async fn call(
    http: &reqwest::Client,
    token: &str,
    method: &str,
    body: Value,
) -> Result<Value, String> {
    let resp = http
        .post(format!("https://api.telegram.org/bot{token}/{method}"))
        .json(&body)
        .send()
        .await
        .map_err(|e| {
            // The URL holds the token: never let it into a message.
            e.without_url().to_string()
        })?;
    let v: Value = resp.json().await.map_err(|e| e.without_url().to_string())?;
    if v["ok"].as_bool() == Some(true) {
        Ok(v["result"].clone())
    } else {
        Err(v["description"]
            .as_str()
            .unwrap_or("Telegram refused")
            .to_string())
    }
}

/// The bot's @username, which also proves the token works.
pub async fn check_token(http: &reqwest::Client, token: &str) -> Result<String, String> {
    let me = call(http, token, "getMe", json!({})).await?;
    me["username"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "Telegram gave no bot username".into())
}

/// Take out of the brand's groups everyone the bot let in who no longer gets
/// signals. Returns how many were taken out.
pub async fn reconcile(hub: &Arc<Hub>, tenant: &str) -> usize {
    let (bot, gone) = {
        let c = hub.db.lock().unwrap();
        let Ok(Some(bot)) = bot(&c, &hub.profile_key, tenant) else {
            return 0;
        };
        let mut st = match c.prepare(q(
            "SELECT chat_id, telegram_id, user_id FROM telegram_members WHERE tenant_id = ?1 AND removed_ms IS NULL",
            "SELECT VALUE [chat_id, telegram_id, user_id] FROM telegram_members WHERE tenant_id = $p1 AND removed_ms = NONE",
        )) {
            Ok(st) => st,
            Err(_) => return 0,
        };
        let rows: Vec<(i64, i64, i64)> = st
            .query_map([tenant], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default();
        let gone: Vec<(i64, i64)> = rows
            .into_iter()
            .filter(|(_, _, user)| {
                !store::user_in(&c, tenant, *user)
                    .ok()
                    .flatten()
                    .is_some_and(|u| members::entitled(&c, &u).unwrap_or(false))
            })
            .map(|(chat, tg, _)| (chat, tg))
            .collect();
        (bot, gone)
    };
    let mut n = 0;
    for (chat, tg) in gone {
        let banned = call(
            &hub.http,
            &bot.token,
            "banChatMember",
            json!({"chat_id": chat, "user_id": tg, "revoke_messages": false}),
        )
        .await;
        let _ = call(
            &hub.http,
            &bot.token,
            "unbanChatMember",
            json!({"chat_id": chat, "user_id": tg, "only_if_banned": true}),
        )
        .await;
        // "user not found" and the like: they already left; either way they are out.
        if banned.is_ok()
            || banned
                .as_ref()
                .is_err_and(|e| e.contains("not found") || e.contains("PARTICIPANT"))
        {
            let c = hub.db.lock().unwrap();
            let _ = c.execute(q("UPDATE telegram_members SET removed_ms = ?1 WHERE tenant_id = ?2 AND chat_id = ?3 AND telegram_id = ?4",
                "UPDATE telegram_members SET removed_ms = $p1 WHERE tenant_id = $p2 AND chat_id = $p3 AND telegram_id = $p4"),
                params![crate::db::now_ms(), tenant, chat, tg]);
            n += 1;
        }
    }
    n
}

async fn handle(hub: &Arc<Hub>, bot: &Bot, u: &Value) {
    let brand = {
        let c = hub.db.lock().unwrap();
        store::tenant(&c, &bot.tenant)
            .ok()
            .flatten()
            .map(|t| t.name)
            .unwrap_or_else(|| bot.tenant.clone())
    };
    if let Some(m) = u.get("message") {
        let (Some(chat), Some(from)) = (m["chat"]["id"].as_i64(), m["from"]["id"].as_i64()) else {
            return;
        };
        if m["chat"]["type"] != "private" {
            return;
        }
        let text = m["text"].as_str().unwrap_or("");
        let reply = if let Some(code) = text.strip_prefix("/start ") {
            let username = m["from"]["username"].as_str().unwrap_or("").to_string();
            let linked = {
                let c = hub.db.lock().unwrap();
                match take_link(&c, code) {
                    Ok(Some(user))
                        if store::user_in(&c, &bot.tenant, user)
                            .ok()
                            .flatten()
                            .is_some() =>
                    {
                        let _ = c.execute(q("UPDATE users SET telegram_id = NULL WHERE tenant_id = ?1 AND telegram_id = ?2 AND id != ?3",
                            "UPDATE users SET telegram_id = NONE WHERE tenant_id = $p1 AND telegram_id = $p2 AND id != type::record('users', $p3)"),
                            params![bot.tenant, from, user]);
                        c.execute(q("UPDATE users SET telegram_id = ?1, telegram = CASE WHEN ?2 = '' THEN telegram ELSE ?2 END WHERE id = ?3",
                            "UPDATE users SET telegram_id = $p1, telegram = IF $p2 = '' { telegram } ELSE { $p2 } WHERE id = type::record('users', $p3)"),
                            params![from, username, user]).is_ok()
                    }
                    _ => false,
                }
            };
            if linked {
                let links: Vec<String> = bot
                    .groups
                    .iter()
                    .filter(|g| !g.invite_link.is_empty())
                    .map(|g| {
                        format!(
                            "{}: {}",
                            if g.title.is_empty() {
                                "Signals"
                            } else {
                                &g.title
                            },
                            g.invite_link
                        )
                    })
                    .collect();
                let mut s = format!("Linked to your {brand} account.");
                if !links.is_empty() {
                    s.push_str(&format!(
                        "\n\nAsk to join; you are let in while your account is active:\n{}",
                        links.join("\n")
                    ));
                }
                s
            } else {
                format!(
                    "That link has expired or was already used. Open the {brand} app and link Telegram again."
                )
            }
        } else {
            format!(
                "This is {brand}'s bot. Link your Telegram from the {brand} app (Account > Telegram)."
            )
        };
        let _ = call(
            &hub.http,
            &bot.token,
            "sendMessage",
            json!({"chat_id": chat, "text": reply}),
        )
        .await;
    } else if let Some(r) = u.get("chat_join_request") {
        let (Some(chat), Some(from)) = (r["chat"]["id"].as_i64(), r["from"]["id"].as_i64()) else {
            return;
        };
        if !bot.groups.iter().any(|g| g.chat_id == chat) {
            return;
        }
        let member = {
            let c = hub.db.lock().unwrap();
            c.query_row(
                q(
                    "SELECT id FROM users WHERE tenant_id = ?1 AND telegram_id = ?2",
                    "SELECT VALUE id FROM users WHERE tenant_id = $p1 AND telegram_id = $p2",
                ),
                params![bot.tenant, from],
                |r| r.get::<_, i64>(0),
            )
            .ok()
            .and_then(|id| store::user_in(&c, &bot.tenant, id).ok().flatten())
            .map(|u| (u.id, members::entitled(&c, &u).unwrap_or(false)))
        };
        match member {
            Some((user, true)) => {
                if call(
                    &hub.http,
                    &bot.token,
                    "approveChatJoinRequest",
                    json!({"chat_id": chat, "user_id": from}),
                )
                .await
                .is_ok()
                {
                    let c = hub.db.lock().unwrap();
                    let _ = c.execute(
                        q("INSERT INTO telegram_members (tenant_id, chat_id, telegram_id, user_id, joined_ms) VALUES (?1,?2,?3,?4,?5)
                         ON CONFLICT (tenant_id, chat_id, telegram_id) DO UPDATE SET user_id = excluded.user_id, joined_ms = excluded.joined_ms, removed_ms = NULL",
                          "LET $r = (SELECT VALUE id FROM telegram_members WHERE tenant_id = $p1 AND chat_id = $p2 AND telegram_id = $p3)[0];
           IF $r = NONE { CREATE telegram_members SET tenant_id = $p1, chat_id = $p2, telegram_id = $p3, user_id = $p4, joined_ms = $p5, removed_ms = NONE } ELSE { UPDATE $r SET tenant_id = $p1, chat_id = $p2, telegram_id = $p3, user_id = $p4, joined_ms = $p5, removed_ms = NONE }"),
                        params![bot.tenant, chat, from, user, crate::db::now_ms()],
                    );
                }
            }
            found => {
                let _ = call(
                    &hub.http,
                    &bot.token,
                    "declineChatJoinRequest",
                    json!({"chat_id": chat, "user_id": from}),
                )
                .await;
                let why = if found.is_none() {
                    format!("Link your Telegram in the {brand} app first, then ask to join again.")
                } else {
                    format!(
                        "Your {brand} account has no signal channels, so the signal groups are closed to it. Contact {brand} if that is wrong."
                    )
                };
                let dm = r["user_chat_id"].as_i64().unwrap_or(from);
                let _ = call(
                    &hub.http,
                    &bot.token,
                    "sendMessage",
                    json!({"chat_id": dm, "text": why}),
                )
                .await;
            }
        }
    }
}

/// Every configured brand's bot: updates every few seconds, a sweep of who
/// should no longer be in the groups every five minutes.
pub fn spawn(hub: &Arc<Hub>) {
    let hub = hub.clone();
    tokio::spawn(async move {
        let mut round = 0u64;
        loop {
            let list = {
                let c = hub.db.lock().unwrap();
                bots(&c, &hub.profile_key).unwrap_or_default()
            };
            for bot in &list {
                if !bot_current(&hub.db.lock().unwrap(), bot).unwrap_or(false) {
                    continue;
                }
                let updates = call(&hub.http, &bot.token, "getUpdates",
                    json!({"offset": bot.next_update, "timeout": 0, "allowed_updates": ["message", "chat_join_request"]})).await;
                match updates {
                    Ok(Value::Array(updates)) => {
                        let mut next = bot.next_update;
                        for u in &updates {
                            if !bot_current(&hub.db.lock().unwrap(), bot).unwrap_or(false) {
                                break;
                            }
                            handle(&hub, bot, u).await;
                            next = next.max(u["update_id"].as_i64().unwrap_or(0) + 1);
                        }
                        if next != bot.next_update {
                            let c = hub.db.lock().unwrap();
                            let _ = advance_updates(&c, bot, next);
                        }
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(tenant = %bot.tenant, "telegram bot: {e}"),
                }
                if round % 100 == 0 {
                    let n = reconcile(&hub, &bot.tenant).await;
                    if n > 0 {
                        tracing::info!(tenant = %bot.tenant, "took {n} out of the signal groups");
                    }
                }
            }
            round += 1;
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
}

#[cfg(test)]
mod configuration_tests {
    use super::*;

    #[test]
    fn old_token_polls_cannot_skip_the_new_bots_updates() {
        let c = crate::db::open_in_memory().unwrap();
        let key = [7; 32];
        set_bot(&c, &key, "talyon", "old-token", "old_bot", &[]).unwrap();
        c.execute(
            q(
                "UPDATE telegram_bots SET next_update=42 WHERE tenant_id='talyon'",
                "UPDATE telegram_bots SET next_update = 42 WHERE tenant_id = 'talyon'",
            ),
            [],
        )
        .unwrap();
        let old = bot(&c, &key, "talyon").unwrap().unwrap();
        set_bot(&c, &key, "talyon", "new-token", "new_bot", &[]).unwrap();
        c.execute(
            q(
                "UPDATE telegram_bots SET updated_ms=?1 WHERE tenant_id='talyon'",
                "UPDATE telegram_bots SET updated_ms = $p1 WHERE tenant_id = 'talyon'",
            ),
            [old.version + 1],
        )
        .unwrap();
        let current = bot(&c, &key, "talyon").unwrap().unwrap();
        assert_eq!(
            current.next_update, 0,
            "a new token starts its own update sequence"
        );
        assert!(!bot_current(&c, &old).unwrap());
        assert_eq!(advance_updates(&c, &old, 1000).unwrap(), 0);
        assert_eq!(bot(&c, &key, "talyon").unwrap().unwrap().next_update, 0);
        assert_eq!(advance_updates(&c, &current, 10).unwrap(), 1);
        advance_updates(&c, &current, 7).unwrap();
        assert_eq!(bot(&c, &key, "talyon").unwrap().unwrap().next_update, 10);
        c.execute(
            q(
                "DELETE FROM telegram_bots WHERE tenant_id='talyon'",
                "DELETE telegram_bots WHERE tenant_id = 'talyon'",
            ),
            [],
        )
        .unwrap();
        assert_eq!(advance_updates(&c, &current, 20).unwrap(), 0);
    }
}
