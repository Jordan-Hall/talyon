//! Every Telegram trader the desk has backtested (`gd-config-fit --traders`):
//! results, a verdict and the settings tried, for the app's "Telegram traders"
//! screen. Read only to members; see docs/HUB.md.
//!
//! The list is `data_dir/telegram_traders.json` when an owner has uploaded one
//! (`PUT /v1/admin/telegram-traders`), else the copy built into the hub
//! (`src/telegram_traders.json`, kept byte-identical to
//! config/telegram_traders.json by a test). The Docker build sees only
//! transports/rust, so the hub cannot read config/ at build time.
//!
//! A member sees the traders of the channels they may see
//! ([`crate::entitle::channels_for`]); a holder of `channels.manage` sees every
//! trader. Archived traders stay in the answer with `archived: true`, and the
//! app hides them unless asked.

use axum::Json;
use axum::extract::State as AxState;
use serde_json::{Value, json};

use super::{Actor, ApiError, ApiResult, Caller, State};
use crate::caps::Cap;
use crate::store;

/// The list as generated, built in.
pub const BUILT_IN: &str = include_str!("../telegram_traders.json");

const FILE: &str = "telegram_traders.json";

/// The list in force: the uploaded one when there is a readable one, else the built-in copy.
pub fn current(data_dir: &std::path::Path) -> Value {
    std::fs::read_to_string(data_dir.join(FILE))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(|v| validate(v).is_ok())
        .unwrap_or_else(|| {
            serde_json::from_str(BUILT_IN).expect("the built-in traders list is JSON")
        })
}

/// Why a traders document cannot be served, or `Ok`.
pub fn validate(v: &Value) -> Result<(), String> {
    let traders = v
        .get("traders")
        .and_then(Value::as_array)
        .ok_or("expected {\"traders\": [...]}")?;
    if traders.len() > 1000 {
        return Err("at most 1000 traders".into());
    }
    let mut seen = std::collections::HashSet::new();
    for (i, t) in traders.iter().enumerate() {
        let n = i + 1;
        let id = t
            .get("channel_id")
            .and_then(Value::as_i64)
            .filter(|id| *id != 0)
            .ok_or(format!(
                "trader {n}: channel_id must be a non-zero whole number"
            ))?;
        let name = t.get("name").and_then(Value::as_str).unwrap_or_default();
        if name.trim().is_empty() || name.chars().count() > 200 {
            return Err(format!(
                "trader {n}: a name of 1 to 200 characters is needed"
            ));
        }
        let source = match t.get("source") {
            None | Some(Value::Null) => None,
            Some(Value::String(s))
                if !s.is_empty()
                    && s.len() <= 40
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') =>
            {
                Some(s.to_ascii_lowercase())
            }
            Some(_) => return Err(format!("trader {n}: source must be null or a short tag")),
        };
        if !matches!(
            t.get("verdict").and_then(Value::as_str),
            Some("follow" | "watch" | "skip")
        ) {
            return Err(format!("trader {n}: verdict must be follow, watch or skip"));
        }
        if !t.get("archived").map_or(true, Value::is_boolean) {
            return Err(format!("trader {n}: archived must be true or false"));
        }
        if !seen.insert((id, source)) {
            return Err(format!("trader {n}: the same channel and source twice"));
        }
    }
    Ok(())
}

/// `GET /v1/telegram-traders`: the traders of the channels the caller may see.
pub async fn list(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let doc = current(&hub.cfg.data_dir);
    let (all, visible) = {
        let c = hub.db.lock().unwrap();
        let all = store::caps_of_user(&c, &caller.user)?.contains(&Cap::ChannelsManage);
        let visible: std::collections::HashSet<i64> = if all {
            Default::default()
        } else {
            crate::entitle::channels_for(&c, caller.user.id)?
                .into_iter()
                .collect()
        };
        (all, visible)
    };
    let traders: Vec<Value> = doc["traders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| {
            all || t["channel_id"]
                .as_i64()
                .is_some_and(|id| visible.contains(&id))
        })
        .cloned()
        .collect();
    let generated_by = if traders.is_empty() {
        Value::Null
    } else {
        doc.get("generated_by").cloned().unwrap_or(Value::Null)
    };
    Ok(Json(json!({
        "generated_by": generated_by,
        "traders": traders,
        "note": "A backtest on broker ticks over each trader's stated period, not a forecast.",
    })))
}

/// `PUT /v1/admin/telegram-traders`: a new list from `gd-config-fit --traders`, checked, replacing the one in force.
pub async fn put(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    validate(&v).map_err(ApiError::bad)?;
    let dir = hub.cfg.data_dir.clone();
    let text = serde_json::to_string_pretty(&v).map_err(|e| ApiError::bad(e.to_string()))?;
    let count = v["traders"].as_array().map_or(0, Vec::len);
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!("{FILE}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, dir.join(FILE))
    })
    .await
    .map_err(|_| ApiError::bad("could not save"))?
    .map_err(|e| {
        tracing::error!("saving {FILE}: {e}");
        ApiError(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "could not save".into(),
        )
    })?;
    {
        let c = hub.db.lock().unwrap();
        store::audit(
            &c,
            &a.tenant,
            Some(a.id()),
            "telegram_traders.replace",
            "telegram_traders",
            json!({"count": count}),
        )?;
    }
    Ok(Json(json!({"saved": count})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_copy_is_the_generated_file() {
        let generated = include_str!("../../../../config/telegram_traders.json");
        assert!(
            BUILT_IN == generated,
            "copy config/telegram_traders.json to crates/talyon-hub/src/telegram_traders.json"
        );
        validate(&serde_json::from_str(BUILT_IN).unwrap()).unwrap();
    }

    #[test]
    fn a_bad_list_is_refused_with_its_reason() {
        let ok = json!({"traders": [{"channel_id": -1, "name": "A", "source": "vip", "verdict": "watch", "archived": false}]});
        assert!(validate(&ok).is_ok());
        for (bad, why) in [
            (json!({}), "expected"),
            (
                json!({"traders": [{"channel_id": 0, "name": "A", "verdict": "skip"}]}),
                "channel_id",
            ),
            (
                json!({"traders": [{"channel_id": -1, "name": " ", "verdict": "skip"}]}),
                "name",
            ),
            (
                json!({"traders": [{"channel_id": -1, "name": "A", "verdict": "maybe"}]}),
                "verdict",
            ),
            (
                json!({"traders": [{"channel_id": -1, "name": "A", "source": "a b", "verdict": "skip"}]}),
                "source",
            ),
            (
                json!({"traders": [{"channel_id": -1, "name": "A", "source": "vip", "verdict": "skip"}, {"channel_id": -1, "name": "B", "source": "VIP", "verdict": "skip"}]}),
                "twice",
            ),
        ] {
            assert!(validate(&bad).unwrap_err().contains(why), "{bad}");
        }
    }

    #[test]
    fn an_unreadable_upload_falls_back_to_the_built_in_list() {
        let dir = std::env::temp_dir().join(format!("gd-hub-traders-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "{not json").unwrap();
        assert_eq!(
            current(&dir),
            serde_json::from_str::<Value>(BUILT_IN).unwrap()
        );
        std::fs::write(
            dir.join(FILE),
            r#"{"traders":[{"channel_id":-5,"name":"Only","verdict":"follow"}]}"#,
        )
        .unwrap();
        assert_eq!(current(&dir)["traders"][0]["name"], "Only");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
