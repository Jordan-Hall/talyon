//! `GET /v1/market-info?symbol=AAPL.US`: what the company behind a chart
//! earns and its latest official announcements, from its public filings.
use axum::Json;
use axum::extract::{Query, State as AxState};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, Caller, State};
use crate::companies::Missing;

#[derive(Deserialize)]
pub struct Asked {
    symbol: String,
}

/// `state` is `ok`, `off` (the owner has not set it up), `not_a_company` or
/// `unavailable` (try again later); `company` comes with `ok` only.
pub async fn market_info(
    AxState(hub): AxState<State>,
    _caller: Caller,
    Query(q): Query<Asked>,
) -> ApiResult<Json<Value>> {
    if q.symbol.trim().is_empty() || q.symbol.len() > 40 {
        return Err(ApiError::bad("symbol: 1 to 40 characters"));
    }
    let got = hub
        .companies
        .get(
            &hub.http,
            &hub.cfg.companies.contact,
            &q.symbol,
            hub.now_ms(),
        )
        .await;
    Ok(Json(match got {
        Ok(c) => json!({"state": "ok", "company": *c}),
        Err(Missing::Off) => json!({"state": "off"}),
        Err(Missing::NotACompany) => json!({"state": "not_a_company"}),
        Err(Missing::Unavailable) => json!({"state": "unavailable"}),
    }))
}
