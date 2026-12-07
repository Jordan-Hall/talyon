//! A brand's members: its customers with their contacts.
//!
//! A member is a user of the brand. Staff can add one by hand (a login is made
//! for them, which they can claim with "forgot password"), and members fill in
//! their own details in the app. What gives signals is a grant from staff for
//! a channel the brand is offered (entitle.rs). Removing a member stops their
//! signals whatever they were granted and takes them out of the brand's
//! Telegram groups; restoring them undoes both.

use crate::storage::{Connection, params, q};
use serde::Serialize;

use crate::entitle;
use crate::store::{self, Account, User};

/// "+447700900123" from "+44 7700 900123" or "0044 7700-900123"; None when it is not a phone number.
pub fn normalise_whatsapp(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return Some(String::new());
    }
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    let international = s.starts_with('+') || s.starts_with("00");
    let digits = if s.starts_with("00") {
        digits[2..].to_string()
    } else {
        digits
    };
    (international
        && (8..=15).contains(&digits.len())
        && s.chars().all(|c| c.is_ascii_digit() || " +-()".contains(c)))
    .then(|| format!("+{digits}"))
}

/// A Telegram @username without the @; None when it cannot be one.
pub fn normalise_telegram(s: &str) -> Option<String> {
    let s = s.trim().trim_start_matches('@');
    if s.is_empty() {
        return Some(String::new());
    }
    ((5..=32).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .then(|| s.to_string())
}

#[derive(Debug, Default, Clone)]
pub struct Profile {
    pub name: Option<String>,
    pub whatsapp: Option<String>,
    pub telegram: Option<String>,
}

/// Apply the fields given; the others stay. Values are checked here.
pub fn set_profile(c: &Connection, tenant: &str, user: i64, p: &Profile) -> Result<(), String> {
    let db = |e: crate::storage::Error| e.to_string();
    if let Some(name) = &p.name {
        let name: String = name.trim().chars().take(120).collect();
        c.execute(q("UPDATE users SET name = ?1 WHERE id = ?2 AND tenant_id = ?3", "UPDATE users SET name = $p1 WHERE id = type::record('users', $p2) AND tenant_id = $p3"), params![name, user, tenant]).map_err(db)?;
    }
    if let Some(w) = &p.whatsapp {
        let w = normalise_whatsapp(w)
            .ok_or("WhatsApp needs the full international number, e.g. +44 7700 900123")?;
        c.execute(q("UPDATE users SET whatsapp = ?1 WHERE id = ?2 AND tenant_id = ?3", "UPDATE users SET whatsapp = $p1 WHERE id = type::record('users', $p2) AND tenant_id = $p3"), params![w, user, tenant]).map_err(db)?;
    }
    if let Some(t) = &p.telegram {
        let t = normalise_telegram(t).ok_or("a Telegram username is 5-32 letters, digits or _")?;
        c.execute(q("UPDATE users SET telegram = ?1 WHERE id = ?2 AND tenant_id = ?3", "UPDATE users SET telegram = $p1 WHERE id = type::record('users', $p2) AND tenant_id = $p3"), params![t, user, tenant]).map_err(db)?;
    }
    Ok(())
}

/// Whether the member gets signals now: active, not removed, and at least one
/// channel reaches them (a grant, or `signals.view_all`; see entitle.rs).
pub fn entitled(c: &Connection, user: &User) -> crate::storage::Result<bool> {
    if !user.active() || user.member_status != "active" {
        return Ok(false);
    }
    Ok(!entitle::channels_for(c, user.id)?.is_empty())
}

/// Take a member off: no signals whatever they were granted, and the
/// Telegram bot will take them out of the brand's groups. Their grants stay,
/// for [`restore`].
pub fn remove(c: &Connection, tenant: &str, user: i64) -> crate::storage::Result<usize> {
    c.execute(q("UPDATE users SET member_status = 'removed' WHERE id = ?1 AND tenant_id = ?2", "UPDATE users SET member_status = 'removed' WHERE id = type::record('users', $p1) AND tenant_id = $p2"), params![user, tenant])
}

/// Undo [`remove`]: their grants reach them again at once.
pub fn restore(c: &Connection, tenant: &str, user: i64) -> crate::storage::Result<usize> {
    c.execute(q("UPDATE users SET member_status = 'active' WHERE id = ?1 AND tenant_id = ?2", "UPDATE users SET member_status = 'active' WHERE id = type::record('users', $p1) AND tenant_id = $p2"), params![user, tenant])
}

#[derive(Debug, Serialize)]
pub struct Member {
    #[serde(flatten)]
    pub user: User,
    pub accounts: Vec<Account>,
    pub entitled: bool,
    pub telegram_linked: bool,
}
fn project(c: &Connection, user: User) -> crate::storage::Result<Member> {
    let accounts = store::accounts_of(c, user.id)?;
    let entitled = entitled(c, &user)?;
    let telegram_linked = user.telegram_id.is_some();
    Ok(Member {
        user,
        accounts,
        entitled,
        telegram_linked,
    })
}
/// Resolve a single customer by its exact identity inside the acting brand.
pub fn get(c: &Connection, tenant: &str, id: i64) -> crate::storage::Result<Option<Member>> {
    store::user_in(c, tenant, id)?
        .filter(|user| user.role == crate::caps::CUSTOMER)
        .map(|user| project(c, user))
        .transpose()
}

/// The brand's customers with their accounts, newest first.
pub fn list(c: &Connection, tenant: &str, query: &str) -> crate::storage::Result<Vec<Member>> {
    let mut out = Vec::new();
    for u in store::list_users(c, tenant, query)?
        .into_iter()
        .filter(|u| u.role == crate::caps::CUSTOMER)
    {
        out.push(project(c, u)?);
    }
    out.reverse();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contacts_are_checked_and_written_one_way() {
        assert_eq!(
            normalise_whatsapp("+44 7700 900123").as_deref(),
            Some("+447700900123")
        );
        assert_eq!(
            normalise_whatsapp("0044 7700-900123").as_deref(),
            Some("+447700900123")
        );
        assert_eq!(normalise_whatsapp("07700 900123"), None, "no country code");
        assert_eq!(normalise_whatsapp("").as_deref(), Some(""));
        assert_eq!(
            normalise_telegram("@Jordan_Trades").as_deref(),
            Some("Jordan_Trades")
        );
        assert_eq!(normalise_telegram("ab"), None);
    }

    #[test]
    fn a_removed_member_loses_their_signals_until_restored() {
        let c = crate::db::open_in_memory().unwrap();
        store::create_tenant(&c, "brand", "B", "#fff").unwrap();
        let u = store::create_user(&c, "brand", "m@x.io", "M", "h", "customer").unwrap();
        store::put_channel(
            &c,
            &store::Channel {
                id: 7,
                name: "Gold".into(),
                default_symbol: "XAUUSD".into(),
                dialect: serde_json::json!({}),
                enabled: true,
            },
        )
        .unwrap();
        store::offer(&c, "brand", 7, "grant", "").unwrap();
        store::add_account(&c, "brand", u, 5001, "", "Vantage", "real").unwrap();
        let user = || store::user_in(&c, "brand", u).unwrap().unwrap();
        assert!(
            !entitled(&c, &user()).unwrap(),
            "an MT5 account alone gives nothing"
        );
        store::set_grant(&c, u, 7, true).unwrap();
        assert!(entitled(&c, &user()).unwrap());
        remove(&c, "brand", u).unwrap();
        assert!(!entitled(&c, &user()).unwrap());
        restore(&c, "brand", u).unwrap();
        assert!(
            entitled(&c, &user()).unwrap(),
            "the grant reaches them again"
        );
    }
}
