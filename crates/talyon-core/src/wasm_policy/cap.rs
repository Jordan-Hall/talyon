use crate::{
    admission_cap,
    model::{AccountSnapshot, BrokerCommand},
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    strategies: Vec<admission_cap::StrategyAdmission>,
    snapshot: AccountSnapshot,
    command: BrokerCommand,
    id: String,
    automatic: bool,
    base_cap: f64,
    committed: f64,
    actual_risk: f64,
}
pub(super) fn evaluate(raw: &str) -> String {
    let request = if raw.len() > super::MAX_INPUT_BYTES {
        Err("input_too_large".to_owned())
    } else {
        serde_json::from_str::<Request>(raw).map_err(|_| "invalid_request".to_owned())
    };
    let result = request.and_then(|r| {
        admission_cap::cap(
            &r.strategies,
            &r.snapshot,
            &r.command,
            &r.id,
            r.automatic,
            r.base_cap,
            r.committed,
            r.actual_risk,
        )
    });
    match result {
        Ok(cap_cash) => serde_json::json!({"ok":true,"cap_cash":cap_cash}).to_string(),
        Err(error) => serde_json::json!({"ok":false,"error":error}).to_string(),
    }
}
