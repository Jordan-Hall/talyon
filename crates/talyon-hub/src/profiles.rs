//! Native connection profiles: private compatibility metadata per tenant and
//! broker server, managed by that tenant's staff, handed to a phone for its
//! own account only.
//!
//! A profile binds an account identity (login, server, mode); the native
//! session refuses a profile made for another login. So the hub keeps a
//! per-server template (address, builds, environment) and stamps the calling
//! account's identity in on fetch, producing exactly the bundle
//! `tools/export_native_connection.py` writes and the app's importer reads.
//!
//! Templates are encrypted at rest (AES-256-GCM, key in the secrets dir, the
//! tenant and server names as associated data, so a row cannot be moved to
//! another server or another tenant)
//! and are never logged: the plaintext type has no `Debug`.

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::storage::Connection;
use crate::store;

pub const CLIENT_BUILD: u64 = 6182;
/// The template for every server of the brand's broker that has none of its
/// own. Its address is ignored: each server's comes from the broker's
/// published list at fetch time.
pub const ANY_SERVER: &str = "*";
const MAX_BUNDLE: usize = 64 * 1024;

#[derive(Serialize, Deserialize, Clone)]
pub struct Template {
    pub address: String,
    pub client_build: u64,
    pub server_build: u64,
    pub environment: String,
}

/// What staff upload: a template with its server, or a bundle exported on the
/// desk (whose account login is dropped; only its server is kept).
pub fn from_upload(v: &Value) -> Result<(String, Template), String> {
    let (server, address, p) = if let Some(p) = v.get("profile") {
        let server = p
            .pointer("/account/server")
            .and_then(Value::as_str)
            .unwrap_or_default();
        (server, v.get("address"), p)
    } else {
        (
            v.get("server").and_then(Value::as_str).unwrap_or_default(),
            v.get("address"),
            v,
        )
    };
    let t = Template {
        address: address
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string(),
        client_build: p.get("client_build").and_then(Value::as_u64).unwrap_or(0),
        server_build: p.get("server_build").and_then(Value::as_u64).unwrap_or(0),
        environment: p
            .get("environment")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    };
    check_server(server)?;
    t.check()?;
    Ok((server.to_string(), t))
}

pub fn check_server(server: &str) -> Result<(), String> {
    if server.is_empty()
        || server.encode_utf16().count() > 127
        || server.chars().any(char::is_control)
    {
        return Err(
            "a server name is required (at most 127 characters, no control characters)".into(),
        );
    }
    Ok(())
}

impl Template {
    /// Works for any broker and carries nothing captured from anyone's
    /// terminal: the client says what it is. `server_build` is only a hint;
    /// the session follows the build the broker reports.
    pub fn builtin() -> Self {
        Self {
            address: String::new(),
            client_build: CLIENT_BUILD,
            server_build: 5830,
            environment: talyon_core::transport::mt5_native::builtin_environment(),
        }
    }

    pub fn check(&self) -> Result<(), String> {
        if self.client_build != CLIENT_BUILD {
            return Err(format!(
                "the apps support native client build {CLIENT_BUILD}"
            ));
        }
        if !(1..=65535).contains(&self.server_build) {
            return Err("server_build must be 1..=65535".into());
        }
        if self.environment.is_empty() || self.environment.len() > 16 * 1024 {
            return Err("environment must be 1..=16384 bytes".into());
        }
        check_address(&self.address)
    }

    /// The bundle for one account, as the desk's exporter writes it. Whether
    /// it may trade is the phone owner's choice, made on the phone.
    pub fn bundle(&self, address: &str, login: i64, server: &str, mode: &str) -> Value {
        let account = json!({"login": login, "mode": mode, "server": server});
        json!({
            "address": address,
            "profile": {
                "client_build": self.client_build,
                "server_build": self.server_build,
                "environment": self.environment,
                "account": account,
            }
        })
    }
}

/// Access points kept per server: enough to survive several dead ones, well
/// inside the 16 the apps accept.
const MAX_ADDRESSES: usize = 8;

/// The native addresses among a server's published access points, in the order
/// to try them. Ports other than 443 come first, since some brokers put only
/// their web gateway on 443; the 443 ones follow, because most brokers serve
/// MT5 itself there and a network may block everything else. Within each, a
/// second port on the same host waits until every host has had its first.
/// Private and loopback hosts are the broker's own network and are skipped.
pub fn native_addresses(access: &[String]) -> Option<String> {
    let mut dedicated: Vec<(&str, &str)> = Vec::new();
    let mut port443: Vec<(&str, &str)> = Vec::new();
    for item in access {
        let trimmed = item.trim();
        let Some((host, port)) = trimmed.rsplit_once(':') else {
            continue;
        };
        let private = host.eq_ignore_ascii_case("localhost")
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| !crate::native_tunnel::is_public_broker_ip(ip));
        if private || check_address(trimmed).is_err() {
            continue;
        }
        let group = if port.parse() == Ok(443u16) {
            &mut port443
        } else {
            &mut dedicated
        };
        if !group.iter().any(|(_, kept)| *kept == trimmed) {
            group.push((host, trimmed));
        }
    }
    let spread = |group: Vec<(&str, &str)>| -> Vec<String> {
        let mut seen = std::collections::HashMap::<String, usize>::new();
        let mut turns: Vec<(usize, String)> = group
            .into_iter()
            .map(|(host, address)| {
                let turn = seen.entry(host.to_lowercase()).or_default();
                *turn += 1;
                (*turn, address.to_string())
            })
            .collect();
        turns.sort_by_key(|(turn, _)| *turn);
        turns.into_iter().map(|(_, address)| address).collect()
    };
    let mut dedicated = spread(dedicated);
    let mut port443 = spread(port443);
    // Both kinds keep a place when a broker publishes many of each.
    let half = MAX_ADDRESSES / 2;
    dedicated.truncate(MAX_ADDRESSES - port443.len().min(half));
    port443.truncate(MAX_ADDRESSES - dedicated.len());
    dedicated.append(&mut port443);
    let joined = dedicated.join(",");
    check_address(&joined).is_ok().then_some(joined)
}

/// What an account connects with, and where it came from.
pub struct Route {
    pub template: Template,
    pub address: String,
    /// The server as the broker spells it, whatever the account was saved with.
    pub server: String,
    /// `tenant_exact`, `tenant_wildcard` or `builtin`.
    pub source: &'static str,
}

pub enum Unresolved {
    /// The directory lists no reachable address for this server name.
    NoAddress,
    Unreadable(String),
}

/// How to reach `account`'s broker: the brand's own template for that exact
/// server, else its own for any server, and last the built-in one, so a broker
/// nobody has set up still connects. Never another brand's.
pub async fn resolve(
    hub: &crate::hub::Hub,
    account: &crate::store::Account,
) -> Result<Route, Unresolved> {
    let found = {
        let db = hub.db.lock().unwrap();
        find(&db, &hub.profile_key, &account.tenant_id, &account.server)
            .map_err(Unresolved::Unreadable)?
    };
    match found {
        // Staff set this server up themselves: their address stands.
        Some((template, true)) => Ok(Route {
            address: template.address.clone(),
            server: account.server.clone(),
            template,
            source: "tenant_exact",
        }),
        other => {
            let (template, source) = match other {
                Some((template, _)) => (template, "tenant_wildcard"),
                None => (Template::builtin(), "builtin"),
            };
            let server = hub
                .mt5_directory
                .find(&account.server)
                .await
                .filter(|s| !s.addresses.is_empty())
                .ok_or(Unresolved::NoAddress)?;
            Ok(Route {
                address: server.addresses.join(","),
                server: server.name,
                template,
                source,
            })
        }
    }
}

/// broker-host:port, or several separated by commas.
pub fn check_address(address: &str) -> Result<(), String> {
    let bad =
        || Err("address must be broker-host:port, or several separated by commas".to_string());
    if address.is_empty() || address.len() > 1024 {
        return bad();
    }
    for part in address.split(',') {
        let Some((host, port)) = part.trim().rsplit_once(':') else {
            return bad();
        };
        let port_ok = port.parse::<u16>().is_ok_and(|p| p > 0);
        let host_ok = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':'));
        if !port_ok || !host_ok {
            return bad();
        }
    }
    Ok(())
}

fn aad(tenant: &str, server: &str) -> Vec<u8> {
    let mut v = tenant.as_bytes().to_vec();
    v.push(0);
    v.extend_from_slice(server.as_bytes());
    v
}

pub fn seal(
    key: &[u8; 32],
    tenant: &str,
    server: &str,
    t: &Template,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let plain = serde_json::to_vec(t).map_err(|_| "encode")?;
    if plain.len() > MAX_BUNDLE {
        return Err("profile is too large".into());
    }
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let ct = Aes256Gcm::new_from_slice(key)
        .map_err(|_| "key")?
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: &plain,
                aad: &aad(tenant, server),
            },
        )
        .map_err(|_| "encrypt")?;
    Ok((nonce.to_vec(), ct))
}

pub fn open(
    key: &[u8; 32],
    tenant: &str,
    server: &str,
    nonce: &[u8],
    ct: &[u8],
) -> Result<Template, String> {
    if nonce.len() != 12 {
        return Err("stored profile is damaged".into());
    }
    let plain = Aes256Gcm::new_from_slice(key)
        .map_err(|_| "key")?
        .decrypt(
            nonce.into(),
            Payload {
                msg: ct,
                aad: &aad(tenant, server),
            },
        )
        .map_err(|_| "stored profile cannot be decrypted with this key")?;
    serde_json::from_slice(&plain).map_err(|_| "stored profile is damaged".into())
}

/// A brand's template for a server: the server's own (true), else the one the
/// brand keeps for any server (false). Only ever the brand's.
pub fn find(
    c: &Connection,
    key: &[u8; 32],
    tenant: &str,
    server: &str,
) -> Result<Option<(Template, bool)>, String> {
    for s in [server, ANY_SERVER] {
        if let Some((nonce, ct)) = store::get_profile(c, tenant, s).map_err(|e| e.to_string())? {
            return Ok(Some((open(key, tenant, s, &nonce, &ct)?, s != ANY_SERVER)));
        }
    }
    Ok(None)
}

/// Give brand `to` its own copy of every template brand `from` has, sealed as
/// its own and read back. One it already has is kept. Returns the servers copied.
pub fn copy(c: &Connection, key: &[u8; 32], from: &str, to: &str) -> Result<Vec<String>, String> {
    let mut copied = Vec::new();
    for p in store::list_profiles(c, from).map_err(|e| e.to_string())? {
        let get = |tenant: &str| {
            let (nonce, ct) = store::get_profile(c, tenant, &p.server)
                .map_err(|e| e.to_string())?
                .ok_or("the template is gone")?;
            open(key, tenant, &p.server, &nonce, &ct)
        };
        let t = get(from)?;
        let (nonce, ct) = seal(key, to, &p.server, &t)?;
        let new = store::put_profile_reviewed(
            c,
            to,
            &p.server,
            &p.broker,
            &nonce,
            &ct,
            p.updated_by,
            None,
        )
        .map_err(|e| e.to_string())?;
        if new {
            if serde_json::to_value(get(to)?).ok() != serde_json::to_value(&t).ok() {
                return Err(format!("{to}'s copy for {} does not match", p.server));
            }
            copied.push(p.server);
        }
    }
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upload() -> Value {
        json!({"address": "mt5.example.net:443,mt5b.example.net:443",
               "profile": {"client_build": 6182, "server_build": 5200, "environment": "opaque-metadata",
                           "account": {"login": 999, "mode": "demo", "server": "VantageMarkets-Demo"}}})
    }

    #[test]
    fn an_exported_bundle_becomes_a_template_and_is_stamped_per_account() {
        let (server, t) = from_upload(&upload()).unwrap();
        assert_eq!(server, "VantageMarkets-Demo");
        let b = t.bundle(&t.address, 1234, &server, "demo");
        assert_eq!(
            b["profile"]["account"],
            json!({"login": 1234, "mode": "demo", "server": "VantageMarkets-Demo"})
        );
        assert_eq!(
            b["profile"].as_object().unwrap().len(),
            4,
            "exactly the four keys the app accepts"
        );
        assert!(
            !b.to_string().contains("999"),
            "the uploader's login is not handed out"
        );
    }

    #[test]
    fn real_money_can_trade_unless_the_phone_says_otherwise() {
        let (server, t) = from_upload(&upload()).unwrap();
        let b = t.bundle("a.example.net:700", 1234, &server, "real");
        assert!(b["profile"]["account"].get("read_only").is_none());
        assert_eq!(b["address"], "a.example.net:700");
    }

    fn native(access: &[&str]) -> Option<String> {
        native_addresses(&access.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn native_addresses_try_dedicated_ports_first_and_keep_public_443_behind_them() {
        assert_eq!(
            native(&[
                "g.example.com:700",
                "g.example.com:701",
                "g.example.com:701",
                "h.example.com:700",
                "18.210.228.251:443",
                "10.30.17.85:443",
                "10.1.1.1:700",
                "169.254.169.254:700",
                "bare-host",
            ])
            .as_deref(),
            Some("g.example.com:700,h.example.com:700,g.example.com:701,18.210.228.251:443")
        );
        assert_eq!(
            native(&["10.0.0.1:443", "x.example.com:443"]).as_deref(),
            Some("x.example.com:443")
        );
        assert_eq!(native(&["10.0.0.1:443", "127.0.0.1:443"]), None);
    }

    #[test]
    fn a_broker_with_many_access_points_keeps_some_of_each_kind() {
        let many: Vec<String> = (1..=30)
            .flat_map(|i| {
                [
                    format!("a{i}.example.net:443"),
                    format!("a{i}.example.net:1950"),
                ]
            })
            .collect();
        let kept = native_addresses(&many).unwrap();
        let kept: Vec<_> = kept.split(',').collect();
        assert_eq!(kept.len(), MAX_ADDRESSES);
        assert_eq!(kept.iter().filter(|a| a.ends_with(":443")).count(), 4);
        assert!(kept[0].ends_with(":1950"));
    }

    #[test]
    fn the_builtin_template_is_a_complete_one() {
        let mut t = Template::builtin();
        t.address = "a.example.net:443".into();
        t.check().unwrap();
        let b = t.bundle(&t.address, 7, "Any-Live", "real");
        assert_eq!(b["profile"].as_object().unwrap().len(), 4);
    }

    #[test]
    fn bad_uploads_are_refused() {
        let mut v = upload();
        v["profile"]["client_build"] = json!(6000);
        assert!(from_upload(&v).is_err());
        let mut v = upload();
        v["address"] = json!("http://x/y");
        assert!(from_upload(&v).is_err());
        assert!(from_upload(&json!({"address": "a:1"})).is_err());
    }

    #[test]
    fn a_brand_uses_only_its_own_templates_until_given_a_copy() {
        let c = crate::db::open_in_memory().unwrap();
        let key = [4u8; 32];
        let main = store::platform_tenant(&c).unwrap().id;
        store::create_tenant(&c, "other", "Other", "#D9A441").unwrap();
        let (_, mut t) = from_upload(&upload()).unwrap();
        let (n, ct) = seal(&key, &main, ANY_SERVER, &t).unwrap();
        store::put_profile_reviewed(&c, &main, ANY_SERVER, "B", &n, &ct, 1, None).unwrap();
        assert!(!find(&c, &key, &main, "Live").unwrap().unwrap().1);
        assert!(find(&c, &key, "other", "Live").unwrap().is_none());

        assert_eq!(copy(&c, &key, &main, "other").unwrap(), [ANY_SERVER]);
        let got = find(&c, &key, "other", "Live").unwrap().unwrap();
        assert_eq!(
            (got.0.environment.as_str(), got.1),
            ("opaque-metadata", false)
        );

        // Its own from now on: a second copy never replaces it.
        t.environment = "changed".into();
        let (n, ct) = seal(&key, &main, ANY_SERVER, &t).unwrap();
        let at = store::list_profiles(&c, &main).unwrap()[0].updated_ms;
        store::put_profile_reviewed(&c, &main, ANY_SERVER, "B", &n, &ct, 1, Some(at)).unwrap();
        assert!(copy(&c, &key, &main, "other").unwrap().is_empty());
        let got = find(&c, &key, "other", "Live").unwrap().unwrap();
        assert_eq!(got.0.environment, "opaque-metadata");
    }

    #[test]
    fn sealed_templates_open_only_with_the_key_and_their_server() {
        let (server, t) = from_upload(&upload()).unwrap();
        let key = [4u8; 32];
        let (n, ct) = seal(&key, "talyon", &server, &t).unwrap();
        assert!(
            !ct.windows(15).any(|w| w == b"opaque-metadata"),
            "encrypted at rest"
        );
        assert_eq!(
            open(&key, "talyon", &server, &n, &ct).unwrap().environment,
            "opaque-metadata"
        );
        assert!(open(&[5u8; 32], "talyon", &server, &n, &ct).is_err());
        assert!(open(&key, "talyon", "Other-Server", &n, &ct).is_err());
        assert!(
            open(&key, "tmt", &server, &n, &ct).is_err(),
            "not readable as another tenant's"
        );
    }
}
