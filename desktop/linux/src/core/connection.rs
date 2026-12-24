//! The connection bundle from the hub, and what the engine on this computer is
//! started with. One way to connect to a broker: the native MT5 connection.

use base64::Engine as _;
use serde_json::{json, Value};
use std::path::Path;

use super::accounts::Account;
use super::files::write_private;
use super::json::{int, text};
use super::orders::uuid;

const MAX_PROFILE: usize = 64 * 1024;
const CLIENT_BUILD: i64 = 6182;
/// Where the hub keeps rule changes that still wait: beside the settings.
pub const PENDING_RULES: &str = "rulebook_pending";

/// A random token for the engine's local address.
pub fn new_token() -> String {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).expect("the system's random source works");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// Reads a bundle from the hub; every failure names what is wrong.
pub fn import(bundle: &str, view_only: bool) -> Result<Account, String> {
    if bundle.len() > MAX_PROFILE {
        return Err("The connection profile is too large".into());
    }
    let root: Value = serde_json::from_str(bundle.trim_start_matches('\u{feff}'))
        .map_err(|_| "This is not a native connection bundle")?;
    let mut profile = root
        .get("profile")
        .filter(|p| p.is_object())
        .cloned()
        .ok_or("This is not a native connection bundle")?;
    let address = text(&root, "address").trim().to_string();
    if address.is_empty() {
        return Err("The bundle has no broker address".into());
    }
    let identity = profile
        .get_mut("account")
        .and_then(Value::as_object_mut)
        .ok_or("The profile has no account identity")?;
    if view_only {
        // The connection itself then refuses to trade.
        identity.insert("read_only".into(), json!(true));
    }
    let who = profile["account"].clone();
    let account = Account {
        id: format!("acct-{}", uuid()),
        login: int(&who, "login"),
        server: text(&who, "server"),
        address,
        profile: profile.to_string(),
        ..Account::default()
    };
    check(&account)?;
    Ok(Account {
        name: account.place(),
        ..account
    })
}

/// The right build, this account, this server, nothing unexpected.
pub fn check(a: &Account) -> Result<Value, String> {
    let p: Value =
        serde_json::from_str(&a.profile).map_err(|_| "The native profile is not valid JSON")?;
    let fields = p
        .as_object()
        .ok_or("The native profile is not valid JSON")?;
    const FIELDS: [&str; 4] = ["client_build", "server_build", "environment", "account"];
    if let Some(missing) = FIELDS.iter().find(|k| !fields.contains_key(**k)) {
        return Err(format!("The native profile is missing {missing}"));
    }
    if let Some(odd) = fields.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(format!("Unsupported native profile field: {odd}"));
    }
    if int(&p, "client_build") != CLIENT_BUILD {
        return Err(format!(
            "This app supports native client build {CLIENT_BUILD}; the profile is for {}",
            int(&p, "client_build")
        ));
    }
    if !(1..=65535).contains(&int(&p, "server_build")) {
        return Err("Invalid server build".into());
    }
    if !(1..=16384).contains(&text(&p, "environment").len()) {
        return Err("Missing compatibility metadata".into());
    }
    let who = p["account"]
        .as_object()
        .ok_or("The profile has no account identity")?;
    if who
        .keys()
        .any(|k| !["login", "server", "mode", "read_only"].contains(&k.as_str()))
    {
        return Err("Unsupported account fields".into());
    }
    if a.login <= 0 || int(&p["account"], "login") != a.login {
        return Err("The profile belongs to a different account".into());
    }
    if a.server.trim().is_empty() || text(&p["account"], "server") != a.server {
        return Err("The profile belongs to a different server".into());
    }
    if !["demo", "real", "contest"].contains(&text(&p["account"], "mode").as_str()) {
        return Err("Invalid account type".into());
    }
    if !endpoints(&a.address) {
        return Err("The broker address must be host:port, or several separated by commas".into());
    }
    Ok(p)
}

fn endpoints(address: &str) -> bool {
    let parts: Vec<&str> = address.split(',').map(str::trim).collect();
    parts.len() <= 16
        && parts.iter().all(|part| {
            let Some((host, port)) = part.rsplit_once(':') else {
                return false;
            };
            let host_ok = !host.is_empty()
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-._:[]".contains(c));
            host_ok
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|p| p > 0)
        })
}

/// The engine's config for an MT5 account. It holds the password: hand it to
/// the engine and nothing else. Always a fresh arm: an account starts disarmed.
pub fn host_config(
    a: &Account,
    password: &str,
    accounts: &Path,
    engine_id: &str,
    token: &str,
) -> Result<String, String> {
    if a.paper() {
        return Err("A paper account has no MT5 login".into());
    }
    if password.trim().is_empty() {
        return Err("Enter your MT5 password".into());
    }
    if a.profile.trim().is_empty() {
        return Err(
            "This account has no connection details yet. Sign in and connect the account again."
                .into(),
        );
    }
    let profile = check(a)?;
    let key = a.storage_key();
    let folder = accounts.join(&key);
    let file = folder.join("native-profile.json");
    write_private(&file, profile.to_string().as_bytes()).map_err(|_| {
        "This account's folder could not be written. Check there is space on the disk."
    })?;
    Ok(json!({
        "engine_id": format!("{engine_id}-{}", &key[..12]),
        "bind": "127.0.0.1:0",
        "token": token,
        "data_dir": folder,
        "require_fresh_arm": true,
        // Only the prices this computer uses: open trades and the charts on screen.
        "stream_on_demand": true,
        "transport": {
            "kind": "mt5_native", "address": a.address, "client_build": CLIENT_BUILD, "login_profile_path": file,
            "login": a.login, "server": a.server, "password": password,
        },
    })
    .to_string())
}

/// The settings and rules the hub keeps for a paper account. Version 0: no
/// device ever saved any, and what this computer has then stands.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Saved {
    pub version: i64,
    pub settings: Value,
    pub rules: Value,
}

/// The engine's config for a paper account: no broker and no password.
pub fn paper_config(
    a: &Account,
    accounts: &Path,
    engine_id: &str,
    token: &str,
    markets: &[String],
    saved: &Saved,
) -> Result<String, String> {
    if !a.paper() {
        return Err("This is not a paper account".into());
    }
    let mut hosted = json!({ "symbols": markets });
    if saved.version > 0 {
        let mut own = saved.settings.clone();
        let map = own
            .as_object_mut()
            .ok_or("This account's settings could not be read")?;
        let pending = map
            .remove(PENDING_RULES)
            .filter(Value::is_array)
            .unwrap_or_else(|| json!([]));
        map.remove("transport");
        hosted["settings"] = own;
        hosted["rulebook"] = json!({ "rules": saved.rules, "pending": pending });
    }
    let key = a.storage_key();
    Ok(json!({
        "engine_id": format!("{engine_id}-{}", &key[..12]),
        "bind": "127.0.0.1:0",
        "token": token,
        "data_dir": accounts.join(&key),
        "require_fresh_arm": true,
        "hosted": hosted,
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::super::accounts::Paper;
    use super::super::files::tests::temp;
    use super::*;

    fn bundle() -> Value {
        json!({"address": "mt5.example.com:443", "profile": {"client_build": 6182, "server_build": 5000, "environment": "x", "account": {"login": 7, "server": "Example-Demo", "mode": "demo"}}})
    }

    #[test]
    fn a_bundle_becomes_an_account_that_starts_disarmed() {
        let a = import(&bundle().to_string(), false).unwrap();
        assert_eq!(
            (a.login, a.name.as_str(), a.marked_view_only()),
            (7, "7 on Example-Demo", false)
        );
        let dir = temp("connection");
        let c: Value =
            serde_json::from_str(&host_config(&a, "pw\"é", &dir, "desktop-1", "tok").unwrap())
                .unwrap();
        assert_eq!(c["require_fresh_arm"], true);
        assert_eq!(c["transport"]["kind"], "mt5_native");
        assert_eq!(c["transport"]["password"], "pw\"é");
        assert_eq!(c["bind"], "127.0.0.1:0");
        // The password is in the config handed to the engine and in no file.
        let file =
            std::fs::read_to_string(dir.join(a.storage_key()).join("native-profile.json")).unwrap();
        assert!(!file.contains("pw"));
        assert!(import(&bundle().to_string(), true).unwrap().view_only());
    }

    #[test]
    fn a_wrong_bundle_says_what_is_wrong() {
        let with = |path: &str, v: Value| {
            let mut b = bundle();
            super::super::json::put(&mut b, path, v);
            import(&b.to_string(), false).unwrap_err()
        };
        assert!(with("profile.client_build", json!(1)).contains("supports native client build"));
        assert!(with("profile.f28", json!("x")).contains("f28"));
        assert!(with("profile.account.mode", json!("odd")).contains("Invalid account type"));
        assert!(with("address", json!("http://x/y")).contains("host:port"));
        assert!(with("address", json!("")).contains("no broker address"));
        assert!(import("{}", false).is_err());
    }

    #[test]
    fn a_paper_account_takes_its_rules_from_the_hub_only_once_saved() {
        let a = Account::for_paper(&Paper {
            id: 5,
            ..Paper::default()
        });
        let mut saved = Saved {
            version: 0,
            settings: json!({"transport": 1, "x": 2, PENDING_RULES: [3]}),
            rules: json!([4]),
        };
        let read = |s: &Saved| {
            serde_json::from_str::<Value>(
                &paper_config(&a, Path::new("/d"), "e", "t", &["XAUUSD".into()], s).unwrap(),
            )
            .unwrap()
        };
        assert_eq!(read(&saved)["hosted"], json!({"symbols": ["XAUUSD"]}));
        saved.version = 1;
        assert_eq!(
            read(&saved)["hosted"],
            json!({"symbols": ["XAUUSD"], "settings": {"x": 2}, "rulebook": {"rules": [4], "pending": [3]}})
        );
        assert!(host_config(&a, "x", Path::new("/d"), "e", "t").is_err());
    }

    #[test]
    fn a_token_is_long_and_different_each_time() {
        assert_eq!(new_token().len(), 43);
        assert_ne!(new_token(), new_token());
    }
}
