//! The connection details from the brand's server, and what the engine is
//! started with. The same checks and the same keys as ConnectionConfig.cs and
//! the Android app's ConnectionConfig.kt.

use super::store::{private_dir, private_write};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

const MAX_PROFILE_BYTES: usize = 64 * 1024;
const CLIENT_BUILD: i64 = 6182;
const NICKNAME_MAX: usize = 30;

/// A saved MT5 account. It has no password field on purpose: the password is
/// in the system's password store and nowhere else.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub login: i64,
    pub server: String,
    /// The broker's access points: host:port, or several separated by commas.
    pub address: String,
    pub profile: Value,
}

impl Account {
    /// The folder for this account's data: the key every Talyon app uses.
    pub fn storage_key(&self) -> String {
        hex::encode(Sha256::digest(format!(
            "NATIVE\0{}\0{}",
            self.server, self.login
        )))
    }

    pub fn real_money(&self) -> bool {
        self.profile["account"]["mode"]
            .as_str()
            .map_or_else(|| looks_real(&self.server), |m| m == "real")
    }

    pub fn is(&self, login: i64, server: &str) -> bool {
        self.login == login && self.server.eq_ignore_ascii_case(server)
    }
}

pub fn looks_real(server: &str) -> bool {
    let server = server.to_ascii_lowercase();
    !["demo", "trial", "contest"]
        .iter()
        .any(|w| server.contains(w))
}

/// The nickname typed, or the login and server when it is blank.
pub fn nickname(typed: &str, login: i64, server: &str) -> String {
    let name: String = typed.trim().chars().take(NICKNAME_MAX).collect();
    if name.is_empty() {
        format!("{login} on {server}")
    } else {
        name
    }
}

/// Reads the server's answer and marks it view only: the connection itself then
/// refuses every trade, whatever the app around it does.
pub fn import(bundle: &Value, id: String, name: &str) -> Result<Account, String> {
    if bundle.to_string().len() > MAX_PROFILE_BYTES {
        return Err("Connection profile is too large".into());
    }
    let Some(profile) = bundle.get("profile").filter(|p| p.is_object()) else {
        return Err("This is not a native connection bundle".into());
    };
    let address = bundle["address"].as_str().unwrap_or("").trim().to_owned();
    if address.is_empty() {
        return Err("The bundle has no broker address".into());
    }
    let mut profile = profile.clone();
    let Some(identity) = profile.get_mut("account").and_then(Value::as_object_mut) else {
        return Err("The profile has no account identity".into());
    };
    identity.insert("read_only".into(), json!(true));
    let login = identity.get("login").and_then(Value::as_i64).unwrap_or(0);
    let server = identity
        .get("server")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let account = Account {
        id,
        name: nickname(name, login, &server),
        login,
        server,
        address,
        profile,
    };
    check(&account)?;
    Ok(account)
}

/// The right build, this account, this server, nothing unexpected, view only.
pub fn check(account: &Account) -> Result<(), String> {
    let Some(profile) = account.profile.as_object() else {
        return Err("The native profile is not valid".into());
    };
    let keys = ["client_build", "server_build", "environment", "account"];
    if let Some(missing) = keys.iter().find(|k| !profile.contains_key(**k)) {
        return Err(format!("The native profile is missing {missing}"));
    }
    if let Some(extra) = profile.keys().find(|k| !keys.contains(&k.as_str())) {
        return Err(format!("Unsupported native profile field: {extra}"));
    }
    if profile["client_build"].as_i64() != Some(CLIENT_BUILD) {
        return Err(format!(
            "This app supports native client build {CLIENT_BUILD}; the profile is for {}",
            profile["client_build"]
        ));
    }
    if !matches!(profile["server_build"].as_i64(), Some(1..=65535)) {
        return Err("Invalid server build".into());
    }
    if !matches!(
        profile["environment"].as_str().map(str::len),
        Some(1..=16384)
    ) {
        return Err("Missing compatibility metadata".into());
    }
    let Some(identity) = profile["account"].as_object() else {
        return Err("The profile has no account identity".into());
    };
    if identity
        .keys()
        .any(|k| !["login", "server", "mode", "read_only"].contains(&k.as_str()))
    {
        return Err("Unsupported account fields".into());
    }
    if account.login <= 0 || identity.get("login").and_then(Value::as_i64) != Some(account.login) {
        return Err("Profile belongs to a different account".into());
    }
    if account.server.trim().is_empty()
        || identity.get("server").and_then(Value::as_str) != Some(&account.server)
    {
        return Err("Profile belongs to a different server".into());
    }
    if !matches!(
        identity.get("mode").and_then(Value::as_str),
        Some("demo" | "real" | "contest")
    ) {
        return Err("Invalid account type".into());
    }
    if identity.get("read_only") != Some(&json!(true)) {
        return Err("The profile is not view only".into());
    }
    if !endpoints(&account.address) {
        return Err("Broker address must be host:port, or several separated by commas".into());
    }
    Ok(())
}

fn endpoints(address: &str) -> bool {
    let parts: Vec<&str> = address.split(',').map(str::trim).collect();
    parts.len() <= 16
        && parts.iter().all(|part| {
            let Some((host, port)) = part.rsplit_once(':') else {
                return false;
            };
            !host.is_empty()
                && !part
                    .chars()
                    .any(|c| "@/?#\\".contains(c) || c.is_whitespace())
                && port.chars().all(|c| c.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|p| p > 0)
        })
}

/// The JSON the engine starts with, and the profile file it reads. The result
/// holds the MT5 password: hand it to the engine and nothing else.
pub fn engine_config(
    account: &Account,
    password: &str,
    accounts_root: &Path,
    engine_id: &str,
    token: &str,
) -> Result<String, String> {
    check(account)?;
    let key = account.storage_key();
    let dir = accounts_root.join(&key);
    private_dir(&dir)?;
    let profile = dir.join("native-profile.json");
    private_write(&profile, &account.profile.to_string())?;
    Ok(json!({
        "engine_id": format!("{engine_id}-{}", &key[..12]),
        "bind": "127.0.0.1:0",
        "token": token,
        "data_dir": dir,
        // Clears what was armed before, so the account starts with trading off.
        "require_fresh_arm": true,
        // Only the prices this computer uses: open trades and the chart on screen.
        "stream_on_demand": true,
        "transport": {
            "kind": "mt5_native",
            "address": account.address,
            "client_build": CLIENT_BUILD,
            "login_profile_path": profile,
            "login": account.login,
            "server": account.server,
            "password": password,
        },
    })
    .to_string())
}
