//! Per-user 2-way synced chart workspaces (drawings, indicator templates,
//! saved layouts, watchlists) stored on `gd-hub`.
//!
//! Strictly scoped to ONE `user_id` inside their own tenant:
//! - Clients sync drawings, indicator templates, chart style/layout, and custom
//!   watchlists using monotonic `version` numbers with optimistic concurrency
//!   (`base_version` -> `409 Conflict` when stale).
//! - Payload capped at 512 KB and validated as a JSON object.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::storage::{Connection, OptionalExtension, params, q};

pub const MAX_WORKSPACE_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartWorkspace {
    pub user_id: i64,
    pub version: i64,
    pub updated_ms: i64,
    pub workspace: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PutError {
    Bad(&'static str),
    Conflict(ChartWorkspace),
}

pub fn get(c: &Connection, user_id: i64) -> crate::storage::Result<ChartWorkspace> {
    let row = c
        .query_row(
            q(
                "SELECT version, updated_ms, workspace_json FROM chart_workspaces WHERE user_id = ?1",
                "SELECT VALUE [version, updated_ms, workspace_json] FROM chart_workspaces WHERE user_id = $p1",
            ),
            [user_id],
            |r| {
                let raw: String = r.get(2)?;
                Ok(ChartWorkspace {
                    user_id,
                    version: r.get(0)?,
                    updated_ms: r.get(1)?,
                    workspace: serde_json::from_str(&raw).unwrap_or_else(|_| Value::Object(Map::new())),
                })
            },
        )
        .optional()?;
    Ok(row.unwrap_or_else(|| ChartWorkspace {
        user_id,
        version: 0,
        updated_ms: 0,
        workspace: Value::Object(Map::new()),
    }))
}

pub fn put(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    base_version: Option<i64>,
    workspace: &Value,
    now_ms: i64,
) -> crate::storage::Result<Result<ChartWorkspace, PutError>> {
    if !workspace.is_object() {
        return Ok(Err(PutError::Bad("workspace must be a JSON object")));
    }
    let current = get(c, user_id)?;
    if let Some(base) = base_version {
        if base != current.version {
            return Ok(Err(PutError::Conflict(current)));
        }
    }
    let json_text = serde_json::to_string(workspace).unwrap_or_else(|_| "{}".into());
    if json_text.len() > MAX_WORKSPACE_BYTES {
        return Ok(Err(PutError::Bad("chart workspace exceeds 512 KB limit")));
    }
    let version = current.version + 1;
    c.execute(
        q(
            "INSERT INTO chart_workspaces (user_id, tenant_id, version, updated_ms, workspace_json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (user_id) DO UPDATE SET
                version = ?3,
                updated_ms = ?4,
                workspace_json = ?5",
            "LET $r = (SELECT VALUE id FROM chart_workspaces WHERE user_id = $p1)[0];
             IF $r = NONE {
                 CREATE chart_workspaces SET
                     user_id = $p1, tenant_id = $p2, version = $p3, updated_ms = $p4, workspace_json = $p5
             } ELSE {
                 UPDATE $r SET version = $p3, updated_ms = $p4, workspace_json = $p5
             }",
        ),
        params![user_id, tenant_id, version, now_ms, json_text],
    )?;
    Ok(Ok(ChartWorkspace {
        user_id,
        version,
        updated_ms: now_ms,
        workspace: workspace.clone(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;
    use serde_json::json;

    #[test]
    fn roundtrip_and_conflict_detection() {
        let c = crate::db::open_in_memory().unwrap();
        let u1 = store::create_user(&c, "talyon", "a@test.io", "A", "h", "customer").unwrap();
        let u2 = store::create_user(&c, "talyon", "b@test.io", "B", "h", "customer").unwrap();

        let empty = get(&c, u1).unwrap();
        assert_eq!(empty.version, 0);
        assert_eq!(empty.workspace, json!({}));

        let saved = put(
            &c,
            "talyon",
            u1,
            Some(0),
            &json!({"indicators": "ema:21", "watchlist": ["XAUUSD"]}),
            1000,
        )
        .unwrap()
        .unwrap();
        assert_eq!(saved.version, 1);
        assert_eq!(
            get(&c, u1).unwrap().workspace["indicators"],
            json!("ema:21")
        );
        assert_eq!(get(&c, u2).unwrap().version, 0, "user isolation");

        // Stale base_version returns Conflict with latest server copy
        let err = put(
            &c,
            "talyon",
            u1,
            Some(0),
            &json!({"indicators": "sma:50"}),
            2000,
        )
        .unwrap()
        .unwrap_err();
        assert!(matches!(err, PutError::Conflict(cur) if cur.version == 1));

        // Matching base_version advances to v2
        let v2 = put(
            &c,
            "talyon",
            u1,
            Some(1),
            &json!({"indicators": "ema:21,sma:200"}),
            3000,
        )
        .unwrap()
        .unwrap();
        assert_eq!(v2.version, 2);
    }
}
