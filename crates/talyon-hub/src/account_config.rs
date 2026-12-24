//! Per-account trading configuration for 2-way sync between `gd-hub` and clients
//! (phone engine + browser trading sessions).
//!
//! Strictly scoped to ONE `mt5_accounts` row (`account_id`), never global:
//! - Clients sync settings, signal channel modes, strategies and non-negotiable
//!   rulebook rules back and forth using monotonic `version` numbers with
//!   optimistic concurrency (`base_version` -> `409 Conflict` when stale).
//! - Owners/staff or the `gd-hub account-config` CLI can inspect or push a tuned
//!   setup targeting ONLY one specific account without affecting any other user.
//! - Broker credentials (`transport`, passwords) and AI API keys (`ai`, secrets,
//!   tokens) are stripped on every write so they NEVER enter the hub database.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::storage::{Connection, OptionalExtension, params, q};
use crate::store::Account;

/// Maximum serialised byte size for a single account config payload.
pub const MAX_PAYLOAD_BYTES: usize = 256 * 1024;

/// Top-level `gd-core` settings keys that are local-only or sensitive and must
/// never be stored in `account_configs` or overwritten from the cloud.
const LOCAL_ONLY_KEYS: &[&str] = &[
    "transport",
    "ai",
    "ai_provider",
    "password",
    "api_key",
    "token",
    "secret",
    "telegram_bot_token",
    "tick_store",
    "record_ticks",
    "armed",
    "arm_intent",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountConfig {
    pub account_id: i64,
    pub login: i64,
    pub server: String,
    pub version: i64,
    pub updated_ms: i64,
    pub updated_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_actor: Option<i64>,
    pub note: String,
    pub settings: Value,
    pub rulebook: Value,
}

#[derive(Debug, Clone)]
pub struct PutInput {
    pub base_version: Option<i64>,
    pub force: bool,
    pub settings: Value,
    pub rulebook: Option<Value>,
    pub note: Option<String>,
    pub updated_by: String,
    pub updated_actor: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PutError {
    Bad(&'static str),
    /// The engine would refuse this setup; the reason is the engine's own.
    Refused(String),
    Conflict(AccountConfig),
}

/// Whether the engine on a device will take this setup, checked with the
/// engine's own types and rules, laid over default settings the way a device
/// lays it over its own.
///
/// Until 30 Nov the hub stored whatever it was given. One saved setup had a
/// channel with `zone_entry: "split"`, which the engine does not know there,
/// so the owner's phone refused the whole setup on every sync for five days,
/// said nothing, and kept trading on other settings.
pub fn engine_accepts(settings: &Value) -> Result<(), String> {
    let mut merged =
        serde_json::to_value(talyon_core::Settings::default()).map_err(|e| e.to_string())?;
    let (Some(base), Some(over)) = (merged.as_object_mut(), settings.as_object()) else {
        return Err("settings must be a JSON object".into());
    };
    for (k, v) in over {
        base.insert(k.clone(), v.clone());
    }
    base.remove("transport");
    let parsed: talyon_core::Settings =
        serde_json::from_value(merged).map_err(|e| e.to_string())?;
    parsed.validate()?;
    for c in &parsed.signal_channels {
        c.validate_entry_rules()
            .map_err(|e| format!("channel {}: {e}", c.name))?;
    }
    Ok(())
}

fn is_secret_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    LOCAL_ONLY_KEYS.contains(&lower.as_str())
        || lower.contains("password")
        || lower.contains("secret")
        || lower.contains("api_key")
        || lower.contains("access_token")
        || lower.contains("refresh_token")
        || lower.contains("private_key")
}

fn scrub_value(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, val) in map {
                if is_secret_key(k) {
                    continue;
                }
                out.insert(k.clone(), scrub_value(val));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(scrub_value).collect()),
        other => other.clone(),
    }
}

/// Strip local-only and credential fields from a `gd-core` settings object.
pub fn sanitize_settings(raw: &Value) -> Result<Value, &'static str> {
    if !raw.is_object() {
        return Err("settings must be a JSON object");
    }
    Ok(scrub_value(raw))
}

/// Validate and scrub a rulebook array.
pub fn sanitize_rulebook(raw: &Value) -> Result<Value, &'static str> {
    if !raw.is_array() {
        return Err("rulebook must be a JSON array");
    }
    Ok(scrub_value(raw))
}

/// Overlay cloud trading settings onto a live engine settings JSON object while
/// preserving local-only transport/credential fields.
pub fn merge_into_engine_settings(current: &Value, cloud: &Value) -> Value {
    let mut merged = current.as_object().cloned().unwrap_or_default();
    if let Some(cloud_obj) = cloud.as_object() {
        for (k, v) in cloud_obj {
            if is_secret_key(k) {
                continue;
            }
            merged.insert(k.clone(), scrub_value(v));
        }
    }
    Value::Object(merged)
}

fn clip_note(s: &str) -> String {
    s.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(400)
        .collect()
}

fn valid_updated_by(by: &str) -> bool {
    matches!(by, "client" | "admin" | "cli" | "web")
}

/// Rules that cannot be read are an error, never "no rules": an app would drop its own to match.
fn stored_json(column: usize, raw: &str) -> crate::storage::Result<Value> {
    serde_json::from_str(raw).map_err(|e| {
        crate::storage::Error::FromSqlConversionFailure(
            column,
            crate::storage::Type::Text,
            Box::new(e),
        )
    })
}

/// Read the stored config for one account; returns `version: 0` with empty
/// `settings`/`rulebook` when nothing has been stored for this account yet.
pub fn get(c: &Connection, acct: &Account) -> crate::storage::Result<AccountConfig> {
    let row = c
        .query_row(
            q(
                "SELECT version, updated_ms, updated_by, updated_actor, note, settings_json, rulebook_json
                 FROM account_configs WHERE account_id = ?1",
                "SELECT VALUE [version, updated_ms, updated_by, updated_actor, note, settings_json, rulebook_json]
                 FROM account_configs WHERE account_id = $p1",
            ),
            [acct.id],
            |r| {
                let settings_raw: String = r.get(5)?;
                let rulebook_raw: String = r.get(6)?;
                Ok(AccountConfig {
                    account_id: acct.id,
                    login: acct.login,
                    server: acct.server.clone(),
                    version: r.get(0)?,
                    updated_ms: r.get(1)?,
                    updated_by: r.get(2)?,
                    updated_actor: r.get(3)?,
                    note: r.get(4)?,
                    settings: stored_json(5, &settings_raw)?,
                    rulebook: stored_json(6, &rulebook_raw)?,
                })
            },
        )
        .optional()?;
    Ok(row.unwrap_or_else(|| AccountConfig {
        account_id: acct.id,
        login: acct.login,
        server: acct.server.clone(),
        version: 0,
        updated_ms: 0,
        updated_by: "client".into(),
        updated_actor: None,
        note: String::new(),
        settings: Value::Object(Map::new()),
        rulebook: Value::Array(Vec::new()),
    }))
}

/// Save a new revision for ONE account (`acct.id`), checking `base_version`
/// unless `input.force` is true.
pub fn put(
    c: &Connection,
    acct: &Account,
    input: &PutInput,
    now_ms: i64,
) -> crate::storage::Result<Result<AccountConfig, PutError>> {
    if !valid_updated_by(&input.updated_by) {
        return Ok(Err(PutError::Bad(
            "updated_by must be client, web, admin or cli",
        )));
    }
    let settings = match sanitize_settings(&input.settings) {
        Ok(s) => s,
        Err(e) => return Ok(Err(PutError::Bad(e))),
    };
    if let Err(reason) = engine_accepts(&settings) {
        return Ok(Err(PutError::Refused(format!(
            "the app would refuse this setup: {reason}"
        ))));
    }
    let current = get(c, acct)?;
    if !input.force {
        if let Some(base) = input.base_version {
            if base != current.version {
                return Ok(Err(PutError::Conflict(current)));
            }
        }
    }
    let rulebook = match &input.rulebook {
        Some(rb) => match sanitize_rulebook(rb) {
            Ok(v) => v,
            Err(e) => return Ok(Err(PutError::Bad(e))),
        },
        None => current.rulebook.clone(),
    };
    let settings_json = serde_json::to_string(&settings).unwrap_or_else(|_| "{}".into());
    let rulebook_json = serde_json::to_string(&rulebook).unwrap_or_else(|_| "[]".into());
    if settings_json.len() + rulebook_json.len() > MAX_PAYLOAD_BYTES {
        return Ok(Err(PutError::Bad("account config exceeds 256 KB limit")));
    }
    let version = current.version + 1;
    let note = input
        .note
        .as_deref()
        .map(clip_note)
        .unwrap_or_else(|| current.note.clone());

    c.execute(
        q(
            "INSERT INTO account_configs
                (account_id, tenant_id, user_id, version, updated_ms, updated_by, updated_actor, note, settings_json, rulebook_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (account_id) DO UPDATE SET
                version = ?4,
                updated_ms = ?5,
                updated_by = ?6,
                updated_actor = ?7,
                note = ?8,
                settings_json = ?9,
                rulebook_json = ?10",
            "LET $r = (SELECT VALUE id FROM account_configs WHERE account_id = $p1)[0];
             IF $r = NONE {
                 CREATE account_configs SET
                     account_id = $p1, tenant_id = $p2, user_id = $p3, version = $p4,
                     updated_ms = $p5, updated_by = $p6, updated_actor = $p7, note = $p8,
                     settings_json = $p9, rulebook_json = $p10
             } ELSE {
                 UPDATE $r SET
                     version = $p4, updated_ms = $p5, updated_by = $p6, updated_actor = $p7,
                     note = $p8, settings_json = $p9, rulebook_json = $p10
             }",
        ),
        params![
            acct.id,
            acct.tenant_id,
            acct.user_id,
            version,
            now_ms,
            input.updated_by,
            input.updated_actor,
            note,
            settings_json,
            rulebook_json
        ],
    )?;

    Ok(Ok(AccountConfig {
        account_id: acct.id,
        login: acct.login,
        server: acct.server.clone(),
        version,
        updated_ms: now_ms,
        updated_by: input.updated_by.clone(),
        updated_actor: input.updated_actor,
        note,
        settings,
        rulebook,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, store};
    use serde_json::json;

    /// The setup that sat unapplied on the owner's live account from 25 to 30 Nov.
    #[test]
    fn a_setup_the_engine_would_refuse_is_refused_here_with_the_engines_reason() {
        let bad = json!({"signal_channels": [{"id": -5, "name": "MAPLE", "mode": "notify", "zone_entry": "split"}]});
        let reason = engine_accepts(&bad).unwrap_err();
        assert!(reason.contains("split"), "{reason}");
        let good = json!({"signal_channels": [{"id": -5, "name": "MAPLE", "mode": "notify", "zone_entry": "middle", "range_layers": 2}],
            "max_trade_risk_cash": 5.5, "signals_keep_all_layers": false});
        engine_accepts(&good).unwrap();
        // Keys the engine does not know are carried, not refused: a newer app may send them.
        engine_accepts(&json!({"symbols": ["XAUUSD"], "something_newer": {"ok": 1}})).unwrap();
        assert!(engine_accepts(&json!([1, 2])).is_err());
    }

    #[test]
    fn sanitize_strips_transport_passwords_and_ai_keys() {
        let dirty = json!({
            "transport": {"kind": "mt5_native", "password": "secret"},
            "ai": {"api_key": "sk-12345"},
            "armed": true,
            "symbols": ["XAUUSD"],
            "signal_daily_loss_pct": 5.0,
            "nested": {"ok": 1, "my_secret_token": "nope", "access_token": "nope"}
        });
        let clean = sanitize_settings(&dirty).unwrap();
        assert!(clean.get("transport").is_none());
        assert!(clean.get("ai").is_none());
        assert!(clean.get("armed").is_none());
        assert_eq!(clean["symbols"], json!(["XAUUSD"]));
        assert_eq!(clean["signal_daily_loss_pct"], json!(5.0));
        assert!(clean["nested"].get("my_secret_token").is_none());
        assert!(clean["nested"].get("access_token").is_none());
        assert_eq!(clean["nested"]["ok"], json!(1));
    }

    #[test]
    fn scoped_to_one_account_with_optimistic_concurrency() {
        let c = db::open_in_memory().unwrap();
        let uid =
            store::create_user(&c, "talyon", "owner@test.io", "Jordan", "hash", "owner").unwrap();
        let a1 =
            store::add_account(&c, "talyon", uid, 1001, "Vantage-Demo", "Vantage", "demo").unwrap();
        let a2 =
            store::add_account(&c, "talyon", uid, 2002, "Vantage-Live", "Vantage", "real").unwrap();
        let acct1 = store::account_in(&c, "talyon", a1).unwrap().unwrap();
        let acct2 = store::account_in(&c, "talyon", a2).unwrap().unwrap();

        // Initially version 0.
        assert_eq!(get(&c, &acct1).unwrap().version, 0);
        assert_eq!(get(&c, &acct2).unwrap().version, 0);

        // Put v1 on acct2 ONLY.
        let saved = put(
            &c,
            &acct2,
            &PutInput {
                base_version: Some(0),
                force: false,
                settings: json!({"signal_daily_loss_pct": 6.0, "transport": {"password": "bad"}}),
                rulebook: Some(json!([{"id": "r1"}])),
                note: Some("Small live account protection".into()),
                updated_by: "admin".into(),
                updated_actor: Some(uid),
            },
            1_000,
        )
        .unwrap()
        .unwrap();
        assert_eq!(saved.version, 1);
        assert!(saved.settings.get("transport").is_none());
        assert_eq!(saved.settings["signal_daily_loss_pct"], json!(6.0));
        assert_eq!(saved.rulebook, json!([{"id": "r1"}]));

        // acct1 is completely untouched!
        assert_eq!(get(&c, &acct1).unwrap().version, 0);

        // Stale base_version=0 conflicts and returns latest v1.
        let conflict = put(
            &c,
            &acct2,
            &PutInput {
                base_version: Some(0),
                force: false,
                settings: json!({"signal_daily_loss_pct": 20.0}),
                rulebook: None,
                note: None,
                updated_by: "client".into(),
                updated_actor: Some(uid),
            },
            2_000,
        )
        .unwrap()
        .unwrap_err();
        match conflict {
            PutError::Conflict(cur) => assert_eq!(cur.version, 1),
            other => panic!("expected Conflict, got {other:?}"),
        }

        // Matching base_version=1 advances to v2 and preserves rulebook when None.
        let v2 = put(
            &c,
            &acct2,
            &PutInput {
                base_version: Some(1),
                force: false,
                settings: json!({"signal_daily_loss_pct": 5.0}),
                rulebook: None,
                note: None,
                updated_by: "client".into(),
                updated_actor: Some(uid),
            },
            3_000,
        )
        .unwrap()
        .unwrap();
        assert_eq!(v2.version, 2);
        assert_eq!(v2.rulebook, json!([{"id": "r1"}]));

        // Deleting acct2 cascades and deletes its config.
        store::delete_account(&c, "talyon", a2).unwrap();
        assert_eq!(get(&c, &acct2).unwrap().version, 0);
    }
}
