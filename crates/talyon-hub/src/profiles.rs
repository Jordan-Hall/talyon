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

/// The native addresses among a server's published access points: dedicated
/// non-443 ports on public hosts win when a broker publishes them, and we fall
/// back to public port-443 endpoints for brokers (such as FTMO, Exness, XM)
/// that serve native MT5 directly on 443. Private/loopback hosts are skipped.
pub fn native_addresses(access: &[String]) -> Option<String> {
    let mut dedicated: Vec<&str> = Vec::new();
    let mut port443: Vec<&str> = Vec::new();
    for item in access {
        let trimmed = item.trim();
        let Some((host, port)) = trimmed.rsplit_once(':') else {
            continue;
        };
        let Ok(port) = port.parse::<u16>() else {
            continue;
        };
        let private = host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_private() || ip.is_loopback());
        if port == 0 || host.is_empty() || private {
            continue;
        }
        if port == 443 {
            if port443.len() < 4 && !port443.contains(&trimmed) {
                port443.push(trimmed);
            }
        } else if dedicated.len() < 4 && !dedicated.contains(&trimmed) {
            dedicated.push(trimmed);
        }
    }
    let chosen = if !dedicated.is_empty() {
        dedicated
    } else {
        port443
    };
    let joined = chosen.join(",");
    (check_address(&joined).is_ok()).then_some(joined)
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredServer {
    pub name: String,
    pub company: String,
    pub addresses: Vec<String>,
}

/// Search the global MT5 broker server directory by broker or server name.
/// Returns up to 40 deduplicated servers with public reachable TCP addresses.
pub async fn search_servers(query: &str) -> Vec<DiscoveredServer> {
    let q = query.trim();
    if q.len() < 2 {
        return Vec::new();
    }
    let dir = broker_wire_webterm::DirectoryConfig::from_env().unwrap_or_else(|_| {
        broker_wire_webterm::DirectoryConfig::new(
            "https://updates.metaquotes.net/public/mt5/network",
            "mt5",
            "MetaTrader 5 Terminal/5.5830 (Windows NT 10.0.22621; x64)",
        )
    });
    let found = broker_wire_webterm::search::search_directory(q, &dir).await;
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for company in found {
        let company_name = company
            .get("company")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let Some(results) = company.get("results").and_then(Value::as_array) else {
            continue;
        };
        for r in results {
            let Some(name) = r.get("name").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            if name.is_empty() || !seen.insert(name.to_ascii_lowercase()) {
                continue;
            }
            let raw_access: Vec<String> = r
                .get("access")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|a| a.as_str().map(str::to_string))
                .collect();
            let addresses: Vec<String> = native_addresses(&raw_access)
                .map(|joined| joined.split(',').map(str::to_string).collect())
                .unwrap_or_default();
            out.push(DiscoveredServer {
                name: name.to_string(),
                company: company_name.clone(),
                addresses,
            });
            if out.len() >= 40 {
                return out;
            }
        }
    }
    out
}

/// Where a server can be reached natively, from the broker's published list.
pub async fn discover(server: &str) -> Option<String> {
    let query = server.trim();
    if query.is_empty() {
        return None;
    }
    let target = query.to_lowercase();
    let dir = broker_wire_webterm::DirectoryConfig::from_env().unwrap_or_else(|_| {
        broker_wire_webterm::DirectoryConfig::new(
            "https://updates.metaquotes.net/public/mt5/network",
            "mt5",
            "MetaTrader 5 Terminal/5.5830 (Windows NT 10.0.22621; x64)",
        )
    });
    let found = broker_wire_webterm::search::search_directory(query, &dir).await;
    let access: Vec<String> = found
        .iter()
        .filter_map(|company| company.get("results")?.as_array())
        .flatten()
        .filter(|r| {
            r.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.trim().to_lowercase() == target)
        })
        .filter_map(|r| r.get("access")?.as_array())
        .flatten()
        .filter_map(|a| a.as_str().map(str::to_string))
        .collect();
    native_addresses(&access)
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

    #[test]
    fn native_addresses_prefer_dedicated_ports_and_fall_back_to_public_443() {
        let access: Vec<String> = [
            "g.example.com:700",
            "g.example.com:701",
            "g.example.com:701",
            "18.210.228.251:443",
            "10.30.17.85:443",
            "10.1.1.1:700",
            "bare-host",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            native_addresses(&access).as_deref(),
            Some("g.example.com:700,g.example.com:701")
        );
        assert_eq!(
            native_addresses(&["10.0.0.1:443".to_string(), "x.example.com:443".to_string()])
                .as_deref(),
            Some("x.example.com:443")
        );
        assert_eq!(
            native_addresses(&["10.0.0.1:443".to_string(), "127.0.0.1:443".to_string()]),
            None
        );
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
