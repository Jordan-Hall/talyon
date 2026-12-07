//! Per-user 2-way synced chart workspace HTTP handlers (`GET/PUT /v1/me/chart-workspace`).

use std::sync::Arc;

use axum::Json;
use axum::extract::State as AxState;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, Caller, State};
use crate::chart_workspace::{self, PutError};
use crate::fanout::Frame;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PutWorkspaceReq {
    #[serde(default)]
    pub base_version: Option<i64>,
    pub workspace: Value,
}

pub async fn get_mine(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let ws = chart_workspace::get(&c, caller.user.id)?;
    Ok(Json(json!({ "workspace": ws })))
}

pub async fn put_mine(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<PutWorkspaceReq>,
) -> ApiResult<Response> {
    let result = {
        let c = hub.db.lock().unwrap();
        chart_workspace::put(
            &c,
            &caller.user.tenant_id,
            caller.user.id,
            req.base_version,
            &req.workspace,
            hub.now_ms(),
        )?
    };
    match result {
        Ok(saved) => {
            let notice = json!({
                "type": "chart_workspace",
                "version": saved.version,
                "updated_ms": saved.updated_ms,
            })
            .to_string();
            let _ = hub.fanout.deliver(
                &[caller.user.id],
                Frame::Notice("chart_workspace", Arc::from(notice)),
            );
            Ok((StatusCode::OK, Json(json!({ "workspace": saved }))).into_response())
        }
        Err(PutError::Bad(msg)) => Err(ApiError::bad(msg)),
        Err(PutError::Conflict(current)) => Ok((
            StatusCode::CONFLICT,
            Json(json!({ "error": "chart workspace version conflict", "workspace": current })),
        )
            .into_response()),
    }
}
