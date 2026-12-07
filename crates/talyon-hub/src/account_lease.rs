//! One device trades an MT5 account at a time.
//!
//! Each engine keeps its own arm lease in its own ledger, which stops two
//! engines sharing one ledger and nothing else: two phones, or a phone and a
//! browser session, each saw their own lease and both traded. This is the
//! lease they share: one row per brand, MT5 login and server, naming the
//! device that trades it.
//!
//! A device takes the lease when it arms, renews it every [`HEARTBEAT_MS`]
//! while armed and releases it when it disarms. A lease not renewed for
//! [`TTL_MS`] is free again, so a phone that died does not hold an account
//! for ever. Taking a lease another live device holds is refused, with that
//! device's name; the holder taking it again renews it.
//!
//! The hub knows the login number and the server, never the password. It
//! cannot prove whose account a login is, so a lease says "a device signed
//! in to this brand says it trades this login", no more: the device that
//! refuses to arm is the one that asked.

use serde::{Deserialize, Serialize};

use crate::storage::{Connection, OptionalExtension, params, q};

/// How often an armed device renews.
pub const HEARTBEAT_MS: i64 = 60_000;
/// A lease not renewed for this long is free: three missed heartbeats.
pub const TTL_MS: i64 = 180_000;
/// Lapsed rows are dropped after this long.
pub const KEEP_MS: i64 = 24 * 3_600_000;
/// Takes, renews, releases and reads a member may make a minute.
pub const CALLS_PER_MINUTE: u32 = 60;

/// What a device sends to take, renew or release. Unknown fields are
/// refused, so a client that sends a password gets an error.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseIn {
    pub login: i64,
    pub server: String,
    pub device_id: String,
    /// What the holder is called on another device's screen ("Pixel 7").
    #[serde(default)]
    pub device_name: String,
}

/// Which account a read asks about.
#[derive(Debug, Clone, Deserialize)]
pub struct AccountQuery {
    pub login: i64,
    pub server: String,
    #[serde(default)]
    pub device_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Lease {
    pub login: i64,
    pub server: String,
    pub device_name: String,
    pub taken_ms: i64,
    pub expires_ms: i64,
    /// Held by the device that asked.
    pub mine: bool,
    #[serde(skip)]
    pub user_id: i64,
    #[serde(skip)]
    pub device_id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Taken {
    /// The caller's device holds the lease.
    Granted(Lease),
    /// Another live device holds it.
    Held(Lease),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    Bad(&'static str),
}

impl Lease {
    /// What a device that was refused shows.
    pub fn held_words(&self) -> String {
        let name = if self.device_name.is_empty() {
            "another device"
        } else {
            self.device_name.as_str()
        };
        format!("Armed on {name}. Disarm it there first.")
    }
}

/// The server as the lease is keyed: brokers' names differ only in case.
pub fn server_key(server: &str) -> String {
    server.trim().to_ascii_lowercase()
}

fn clip(s: &str, n: usize) -> String {
    s.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(n)
        .collect()
}

fn check(login: i64, server: &str, device_id: &str) -> Result<(String, String), Refused> {
    if login <= 0 {
        return Err(Refused::Bad("login must be the MT5 account number"));
    }
    let server = server_key(server);
    if server.is_empty() || server.len() > 120 {
        return Err(Refused::Bad("server must be the broker's server name"));
    }
    let device = device_id.trim();
    if device.is_empty() || device.len() > 80 || device.chars().any(|c| c.is_control()) {
        return Err(Refused::Bad("device_id must be 1 to 80 characters"));
    }
    Ok((server, device.to_string()))
}

fn read(
    c: &Connection,
    tenant: &str,
    login: i64,
    server: &str,
) -> crate::storage::Result<Option<Lease>> {
    c.query_row(
        q(
            "SELECT user_id, device_id, device_name, taken_ms, expires_ms FROM account_leases WHERE tenant_id = ?1 AND login = ?2 AND server = ?3",
            "SELECT VALUE [user_id, device_id, device_name, taken_ms, expires_ms] FROM account_leases WHERE tenant_id = $p1 AND login = $p2 AND server = $p3",
        ),
        params![tenant, login, server],
        |r| {
            Ok(Lease {
                login,
                server: server.to_string(),
                user_id: r.get(0)?,
                device_id: r.get(1)?,
                device_name: r.get(2)?,
                taken_ms: r.get(3)?,
                expires_ms: r.get(4)?,
                mine: false,
            })
        },
    )
    .optional()
}

/// Takes the lease for `user`'s device, or renews it when that device holds
/// it already. Refused (`Held`) while another device's lease is live.
pub fn take(
    c: &Connection,
    tenant: &str,
    user: i64,
    input: &LeaseIn,
    now_ms: i64,
) -> crate::storage::Result<Result<Taken, Refused>> {
    let (server, device) = match check(input.login, &input.server, &input.device_id) {
        Ok(x) => x,
        Err(e) => return Ok(Err(e)),
    };
    let held = read(c, tenant, input.login, &server)?;
    let mine = held
        .as_ref()
        .is_some_and(|l| l.user_id == user && l.device_id == device);
    if let Some(l) = &held {
        if !mine && l.expires_ms > now_ms {
            return Ok(Ok(Taken::Held(l.clone())));
        }
    }
    // The holder renewing keeps when it took the lease, and its name unless it sends one.
    let sent = clip(&input.device_name, 60);
    let (taken_ms, name) = match &held {
        Some(l) if mine => (
            l.taken_ms,
            if sent.is_empty() {
                l.device_name.clone()
            } else {
                sent
            },
        ),
        _ => (now_ms, sent),
    };
    let expires_ms = now_ms + TTL_MS;
    c.execute(
        q(
            "INSERT INTO account_leases (tenant_id, login, server, user_id, device_id, device_name, taken_ms, expires_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (tenant_id, login, server) DO UPDATE SET user_id = ?4, device_id = ?5, device_name = ?6, taken_ms = ?7, expires_ms = ?8",
            "LET $r = (SELECT VALUE id FROM account_leases WHERE tenant_id = $p1 AND login = $p2 AND server = $p3)[0];
             IF $r = NONE {
                 CREATE account_leases SET tenant_id = $p1, login = $p2, server = $p3, user_id = $p4, device_id = $p5, device_name = $p6, taken_ms = $p7, expires_ms = $p8
             } ELSE {
                 UPDATE $r SET user_id = $p4, device_id = $p5, device_name = $p6, taken_ms = $p7, expires_ms = $p8
             }",
        ),
        params![tenant, input.login, server, user, device, name, taken_ms, expires_ms],
    )?;
    expire(c, now_ms)?;
    Ok(Ok(Taken::Granted(Lease {
        login: input.login,
        server,
        device_name: name,
        taken_ms,
        expires_ms,
        mine: true,
        user_id: user,
        device_id: device,
    })))
}

/// Gives the lease up. True when `user`'s device held it; another device's
/// lease is left alone.
pub fn release(
    c: &Connection,
    tenant: &str,
    user: i64,
    input: &LeaseIn,
) -> crate::storage::Result<Result<bool, Refused>> {
    let (server, device) = match check(input.login, &input.server, &input.device_id) {
        Ok(x) => x,
        Err(e) => return Ok(Err(e)),
    };
    let n = c.execute(
        q(
            "DELETE FROM account_leases WHERE tenant_id = ?1 AND login = ?2 AND server = ?3 AND user_id = ?4 AND device_id = ?5",
            "DELETE account_leases WHERE tenant_id = $p1 AND login = $p2 AND server = $p3 AND user_id = $p4 AND device_id = $p5 RETURN BEFORE",
        ),
        params![tenant, input.login, server, user, device],
    )?;
    Ok(Ok(n > 0))
}

/// The live lease on an account, if any; `mine` when `user`'s `device_id` holds it.
pub fn holder(
    c: &Connection,
    tenant: &str,
    user: i64,
    query: &AccountQuery,
    now_ms: i64,
) -> crate::storage::Result<Result<Option<Lease>, Refused>> {
    if query.login <= 0 {
        return Ok(Err(Refused::Bad("login must be the MT5 account number")));
    }
    let server = server_key(&query.server);
    if server.is_empty() {
        return Ok(Err(Refused::Bad("server must be the broker's server name")));
    }
    let device = query.device_id.trim();
    Ok(Ok(read(c, tenant, query.login, &server)?
        .filter(|l| l.expires_ms > now_ms)
        .map(|mut l| {
            l.mine = !device.is_empty() && l.user_id == user && l.device_id == device;
            l
        })))
}

/// The live leases `user`'s devices hold, oldest first: what trades for them,
/// wherever they look. `mine` for the ones `device` holds.
pub fn held_by(
    c: &Connection,
    tenant: &str,
    user: i64,
    device: &str,
    now_ms: i64,
) -> crate::storage::Result<Vec<Lease>> {
    let mut st = c.prepare(q(
        "SELECT login, server, device_id, device_name, taken_ms, expires_ms FROM account_leases WHERE tenant_id = ?1 AND user_id = ?2 AND expires_ms > ?3",
        "SELECT VALUE [login, server, device_id, device_name, taken_ms, expires_ms] FROM account_leases WHERE tenant_id = $p1 AND user_id = $p2 AND expires_ms > $p3",
    ))?;
    let rows = st.query_map(params![tenant, user, now_ms], |r| {
        Ok(Lease {
            login: r.get(0)?,
            server: r.get(1)?,
            device_id: r.get(2)?,
            device_name: r.get(3)?,
            taken_ms: r.get(4)?,
            expires_ms: r.get(5)?,
            mine: false,
            user_id: user,
        })
    })?;
    let mut all = rows.collect::<crate::storage::Result<Vec<Lease>>>()?;
    for l in &mut all {
        l.mine = !device.is_empty() && l.device_id == device;
    }
    all.sort_by_key(|l| l.taken_ms);
    Ok(all)
}

/// Disarms asked for from another of the member's apps and not yet obeyed,
/// each tied to one arming by when its lease was taken: an account armed
/// again later is not disarmed by an old ask.
/// ponytail: in memory, so a hub restart forgets one; the account still
/// shows as armed and the member asks again. Move to the lease row if it bites.
#[derive(Default)]
pub struct DisarmAsks(std::sync::Mutex<std::collections::HashMap<(String, i64, String), i64>>);

impl DisarmAsks {
    pub fn ask(&self, tenant: &str, lease: &Lease) {
        self.0.lock().unwrap().insert(
            (tenant.to_string(), lease.login, lease.server.clone()),
            lease.taken_ms,
        );
    }

    pub fn asked(&self, tenant: &str, lease: &Lease) -> bool {
        self.0
            .lock()
            .unwrap()
            .get(&(tenant.to_string(), lease.login, lease.server.clone()))
            == Some(&lease.taken_ms)
    }

    /// Something is asked of this account: worth renewing now to learn what.
    pub fn any(&self, tenant: &str, login: i64, server: &str) -> bool {
        self.0
            .lock()
            .unwrap()
            .contains_key(&(tenant.to_string(), login, server_key(server)))
    }

    /// The lease was given up, or the member armed here again: nothing is asked any more.
    pub fn clear(&self, tenant: &str, login: i64, server: &str) {
        self.0
            .lock()
            .unwrap()
            .remove(&(tenant.to_string(), login, server_key(server)));
    }
}

/// Drops rows that lapsed more than a day before `now_ms`.
pub fn expire(c: &Connection, now_ms: i64) -> crate::storage::Result<usize> {
    c.execute(
        q(
            "DELETE FROM account_leases WHERE expires_ms < ?1",
            "DELETE account_leases WHERE expires_ms < $p1 RETURN BEFORE",
        ),
        [now_ms - KEEP_MS],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_790_000_000_000;
    const LOGIN: i64 = 10000001;

    fn ask(device: &str, name: &str) -> LeaseIn {
        LeaseIn {
            login: LOGIN,
            server: "Demo-Server".into(),
            device_id: device.into(),
            device_name: name.into(),
        }
    }

    fn granted(t: Taken) -> Lease {
        match t {
            Taken::Granted(l) => l,
            Taken::Held(l) => panic!("held by {}", l.device_name),
        }
    }

    fn held(t: Taken) -> Lease {
        match t {
            Taken::Held(l) => l,
            Taken::Granted(_) => panic!("granted"),
        }
    }

    #[test]
    fn the_second_device_is_refused_and_told_who_holds_it() {
        let c = crate::db::open_in_memory().unwrap();
        let first = granted(
            take(&c, "tmt", 1, &ask("phone-a", "Pixel 7"), NOW)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(
            (first.taken_ms, first.expires_ms, first.mine),
            (NOW, NOW + TTL_MS, true)
        );
        // Another device of the same member, and another member's device.
        let other = held(
            take(&c, "tmt", 1, &ask("phone-b", "Galaxy S24"), NOW + 1_000)
                .unwrap()
                .unwrap(),
        );
        assert_eq!((other.device_name.as_str(), other.mine), ("Pixel 7", false));
        assert_eq!(
            held(
                take(&c, "tmt", 2, &ask("phone-a", "Copy"), NOW + 1_000)
                    .unwrap()
                    .unwrap()
            )
            .device_name,
            "Pixel 7"
        );
        // The server's case does not make it another account.
        let mut shout = ask("phone-b", "Galaxy S24");
        shout.server = " DEMO-SERVER ".into();
        assert!(matches!(
            take(&c, "tmt", 1, &shout, NOW + 1_000).unwrap().unwrap(),
            Taken::Held(_)
        ));
        // Another login, another server and another brand are other accounts.
        let mut login = ask("phone-b", "Galaxy S24");
        login.login = LOGIN + 1;
        assert!(matches!(
            take(&c, "tmt", 1, &login, NOW).unwrap().unwrap(),
            Taken::Granted(_)
        ));
        let mut server = ask("phone-b", "Galaxy S24");
        server.server = "Live-Server".into();
        assert!(matches!(
            take(&c, "tmt", 1, &server, NOW).unwrap().unwrap(),
            Taken::Granted(_)
        ));
        assert!(matches!(
            take(&c, "abc", 1, &ask("phone-b", "Galaxy S24"), NOW)
                .unwrap()
                .unwrap(),
            Taken::Granted(_)
        ));
    }

    #[test]
    fn the_holder_renews_and_keeps_when_it_took_the_lease() {
        let c = crate::db::open_in_memory().unwrap();
        granted(
            take(&c, "tmt", 1, &ask("phone-a", "Pixel 7"), NOW)
                .unwrap()
                .unwrap(),
        );
        let again = granted(
            take(&c, "tmt", 1, &ask("phone-a", ""), NOW + HEARTBEAT_MS)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(
            (again.taken_ms, again.expires_ms),
            (NOW, NOW + HEARTBEAT_MS + TTL_MS)
        );
        assert_eq!(
            again.device_name, "Pixel 7",
            "a renew without a name keeps the name"
        );
        let seen = holder(
            &c,
            "tmt",
            1,
            &AccountQuery {
                login: LOGIN,
                server: "demo-server".into(),
                device_id: "phone-a".into(),
            },
            NOW + HEARTBEAT_MS,
        )
        .unwrap()
        .unwrap()
        .unwrap();
        assert!(seen.mine);
        let seen = holder(
            &c,
            "tmt",
            1,
            &AccountQuery {
                login: LOGIN,
                server: "demo-server".into(),
                device_id: "phone-b".into(),
            },
            NOW + HEARTBEAT_MS,
        )
        .unwrap()
        .unwrap()
        .unwrap();
        assert!(!seen.mine);
    }

    #[test]
    fn a_lease_not_renewed_is_free_after_the_ttl() {
        let c = crate::db::open_in_memory().unwrap();
        granted(
            take(&c, "tmt", 1, &ask("phone-a", "Pixel 7"), NOW)
                .unwrap()
                .unwrap(),
        );
        // One millisecond short of the TTL it still holds.
        assert!(matches!(
            take(
                &c,
                "tmt",
                1,
                &ask("phone-b", "Galaxy S24"),
                NOW + TTL_MS - 1
            )
            .unwrap()
            .unwrap(),
            Taken::Held(_)
        ));
        let q = AccountQuery {
            login: LOGIN,
            server: "Demo-Server".into(),
            device_id: String::new(),
        };
        assert!(
            holder(&c, "tmt", 1, &q, NOW + TTL_MS)
                .unwrap()
                .unwrap()
                .is_none(),
            "a lapsed lease is nobody's"
        );
        let b = granted(
            take(&c, "tmt", 1, &ask("phone-b", "Galaxy S24"), NOW + TTL_MS)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(b.taken_ms, NOW + TTL_MS);
        // The first device comes back: it lost the lease and is told who has it.
        assert_eq!(
            held(
                take(&c, "tmt", 1, &ask("phone-a", "Pixel 7"), NOW + TTL_MS + 1)
                    .unwrap()
                    .unwrap()
            )
            .device_name,
            "Galaxy S24"
        );
        // A holder whose own lease lapsed with nobody taking it renews it.
        assert!(matches!(
            take(&c, "tmt", 1, &ask("phone-b", ""), NOW + 10 * TTL_MS)
                .unwrap()
                .unwrap(),
            Taken::Granted(_)
        ));
    }

    #[test]
    fn a_disarm_is_for_one_arming_of_the_members_own_device() {
        let c = crate::db::open_in_memory().unwrap();
        let asks = DisarmAsks::default();
        let first = granted(
            take(&c, "tmt", 1, &ask("phone-a", "Pixel 7"), NOW)
                .unwrap()
                .unwrap(),
        );
        assert!(held_by(&c, "tmt", 2, "", NOW).unwrap().is_empty());
        assert!(held_by(&c, "abc", 1, "", NOW).unwrap().is_empty());
        let seen = held_by(&c, "tmt", 1, "phone-b", NOW).unwrap();
        assert_eq!(
            (
                seen.len(),
                seen[0].device_name.as_str(),
                seen[0].login,
                seen[0].mine
            ),
            (1, "Pixel 7", LOGIN, false)
        );
        assert!(held_by(&c, "tmt", 1, "phone-a", NOW).unwrap()[0].mine);
        assert!(!asks.asked("tmt", &first));
        asks.ask("tmt", &seen[0]);
        // The heartbeat keeps when the lease was taken, so it hears the ask; another brand's does not.
        let renewed = granted(
            take(&c, "tmt", 1, &ask("phone-a", ""), NOW + 60_000)
                .unwrap()
                .unwrap(),
        );
        assert!(asks.asked("tmt", &renewed) && asks.any("tmt", LOGIN, "DEMO-server"));
        assert!(!asks.asked("abc", &renewed));
        let _ = release(&c, "tmt", 1, &ask("phone-a", "")).unwrap().unwrap();
        let again = granted(
            take(&c, "tmt", 1, &ask("phone-a", ""), NOW + 90_000)
                .unwrap()
                .unwrap(),
        );
        assert!(!asks.asked("tmt", &again), "armed again since");
        asks.clear("tmt", LOGIN, "Demo-Server");
        assert!(!asks.any("tmt", LOGIN, "Demo-Server"));
        assert!(
            held_by(&c, "tmt", 1, "", NOW + 90_000 + TTL_MS)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn only_the_holder_releases() {
        let c = crate::db::open_in_memory().unwrap();
        granted(
            take(&c, "tmt", 1, &ask("phone-a", "Pixel 7"), NOW)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(
            release(&c, "tmt", 1, &ask("phone-b", "")).unwrap(),
            Ok(false)
        );
        assert_eq!(
            release(&c, "tmt", 2, &ask("phone-a", "")).unwrap(),
            Ok(false)
        );
        assert_eq!(
            release(&c, "abc", 1, &ask("phone-a", "")).unwrap(),
            Ok(false)
        );
        assert!(matches!(
            take(&c, "tmt", 1, &ask("phone-b", "Galaxy S24"), NOW + 1)
                .unwrap()
                .unwrap(),
            Taken::Held(_)
        ));
        assert_eq!(
            release(&c, "tmt", 1, &ask("phone-a", "")).unwrap(),
            Ok(true)
        );
        assert_eq!(
            release(&c, "tmt", 1, &ask("phone-a", "")).unwrap(),
            Ok(false)
        );
        assert!(matches!(
            take(&c, "tmt", 1, &ask("phone-b", "Galaxy S24"), NOW + 1)
                .unwrap()
                .unwrap(),
            Taken::Granted(_)
        ));
    }

    #[test]
    fn what_is_not_an_account_or_a_device_is_refused() {
        let c = crate::db::open_in_memory().unwrap();
        let mut bad = ask("phone-a", "Pixel 7");
        bad.login = 0;
        assert!(matches!(
            take(&c, "tmt", 1, &bad, NOW).unwrap(),
            Err(Refused::Bad(_))
        ));
        let mut bad = ask("phone-a", "Pixel 7");
        bad.server = "  ".into();
        assert!(matches!(
            take(&c, "tmt", 1, &bad, NOW).unwrap(),
            Err(Refused::Bad(_))
        ));
        assert!(matches!(
            take(&c, "tmt", 1, &ask(" ", "Pixel 7"), NOW).unwrap(),
            Err(Refused::Bad(_))
        ));
        assert!(matches!(
            release(&c, "tmt", 1, &ask("", "")).unwrap(),
            Err(Refused::Bad(_))
        ));
        // A body that carries a password is not read at all.
        assert!(
            serde_json::from_str::<LeaseIn>(
                r#"{"login":1,"server":"s","device_id":"d","password":"x"}"#
            )
            .is_err()
        );
        // A long name is cut, not refused.
        let long = granted(
            take(&c, "tmt", 1, &ask("phone-a", &"n".repeat(200)), NOW)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(long.device_name.chars().count(), 60);
    }

    #[test]
    fn lapsed_rows_go_after_a_day() {
        let c = crate::db::open_in_memory().unwrap();
        granted(
            take(&c, "tmt", 1, &ask("phone-a", "Pixel 7"), NOW)
                .unwrap()
                .unwrap(),
        );
        let mut other = ask("phone-b", "Galaxy S24");
        other.login = LOGIN + 1;
        granted(
            take(&c, "tmt", 1, &other, NOW + TTL_MS + KEEP_MS + 1)
                .unwrap()
                .unwrap(),
        );
        let n: i64 = c
            .query_row(
                q(
                    "SELECT COUNT(*) FROM account_leases",
                    "RETURN count(SELECT VALUE id FROM account_leases)",
                ),
                params![],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
    }
}
