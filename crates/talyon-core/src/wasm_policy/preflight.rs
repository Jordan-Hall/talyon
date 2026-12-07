use crate::{
    entry_preflight as policy,
    model::{AccountSnapshot, BrokerCommand},
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    command: BrokerCommand,
    id: String,
    #[serde(deserialize_with = "required_nullable")]
    declared_risk: Option<f64>,
    #[serde(deserialize_with = "required_nullable")]
    snapshot: Option<AccountSnapshot>,
    #[serde(deserialize_with = "required_nullable")]
    snapshot_age_ms: Option<i64>,
    now_ms: i64,
    max_stale_ms: u64,
    max_quote_age_ms: u64,
    signal_daily_loss_pct: f64,
    day_start_equity: f64,
    forbid_hedging: bool,
    allow_hedging: bool,
    uncertain: Vec<(String, String)>,
    one_click: bool,
}
fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Decision {
    NonEntry,
    Entry { risk_cash: f64, unprotected: bool },
    Refused { refusal: WireRefusal },
}
#[derive(Serialize)]
#[serde(tag = "kind", content = "reason", rename_all = "snake_case")]
enum WireRefusal {
    Invalid(String),
    Stale(String),
    StaleQuote(String),
    Uncertain(String),
}
impl From<policy::Refusal> for WireRefusal {
    fn from(refusal: policy::Refusal) -> Self {
        match refusal {
            policy::Refusal::Invalid(value) => Self::Invalid(value),
            policy::Refusal::Stale(value) => Self::Stale(value.to_string()),
            policy::Refusal::StaleQuote(value) => Self::StaleQuote(value.to_string()),
            policy::Refusal::Uncertain(value) => Self::Uncertain(value),
        }
    }
}
fn check(r: Request) -> Result<Decision, policy::Refusal> {
    policy::declared_risk(r.declared_risk)?;
    if !r.command.is_entry() {
        return Ok(Decision::NonEntry);
    }
    policy::snapshot_age(r.snapshot_age_ms, r.max_stale_ms)?;
    let snapshot = r.snapshot.ok_or(policy::Refusal::Stale(-1))?;
    policy::quote_age(&r.command, &snapshot, r.now_ms, r.max_quote_age_ms)?;
    policy::daily_loss(
        &r.id,
        &snapshot,
        r.signal_daily_loss_pct,
        r.day_start_equity,
    )?;
    policy::hedging(&r.command, &snapshot, r.forbid_hedging, r.allow_hedging)?;
    policy::uncertainty(&r.command, &r.id, &r.uncertain)?;
    let (risk_cash, unprotected) =
        policy::entry_risk(&r.command, &snapshot, r.declared_risk, r.one_click)?;
    Ok(Decision::Entry {
        risk_cash,
        unprotected,
    })
}
pub(super) fn evaluate(raw: &str) -> String {
    let parsed = if raw.len() > super::MAX_INPUT_BYTES {
        Err("input_too_large")
    } else {
        serde_json::from_str::<Request>(raw).map_err(|_| "invalid_request")
    };
    match parsed {
        Err(error) => serde_json::json!({"ok":false,"error":error}).to_string(),
        Ok(request)
            if request.max_stale_ms > i64::MAX as u64
                || request.max_quote_age_ms > i64::MAX as u64 =>
        {
            serde_json::json!({"ok":false,"error":"invalid_request"}).to_string()
        }
        Ok(request) => {
            let decision = check(request).unwrap_or_else(|refusal| Decision::Refused {
                refusal: refusal.into(),
            });
            serde_json::json!({"ok":true,"decision":decision}).to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_requests_fail_before_decoding() {
        assert_eq!(
            evaluate(&" ".repeat(super::super::MAX_INPUT_BYTES + 1)),
            r#"{"error":"input_too_large","ok":false}"#
        );
        assert_eq!(evaluate("{}"), r#"{"error":"invalid_request","ok":false}"#);
    }
    #[test]
    fn non_entry_does_not_require_entry_books_or_freshness() {
        let raw = serde_json::json!({
            "command":{"type":"cancel_order","ticket":9223372036854775807i64},
            "id":"cancel", "declared_risk":null, "snapshot":null,
            "snapshot_age_ms":null, "now_ms":0, "max_stale_ms":5000,
            "max_quote_age_ms":60000, "signal_daily_loss_pct":5.0,
            "day_start_equity":1000.0, "forbid_hedging":true,
            "allow_hedging":false, "uncertain":[], "one_click":false
        });
        // BrokerCommand's existing tagged schema remains authoritative.
        let command = crate::model::BrokerCommand::CancelOrder { ticket: i64::MAX };
        let mut raw = raw;
        raw["command"] = serde_json::to_value(command).unwrap();
        let output: serde_json::Value = serde_json::from_str(&evaluate(&raw.to_string())).unwrap();
        assert_eq!(output["decision"]["kind"], "non_entry");
        raw["declared_risk"] = serde_json::json!(-1.0);
        let output: serde_json::Value = serde_json::from_str(&evaluate(&raw.to_string())).unwrap();
        assert_eq!(
            output["decision"]["refusal"]["reason"],
            "invalid_declared_risk"
        );
        for field in ["declared_risk", "snapshot", "snapshot_age_ms"] {
            let mut missing = raw.clone();
            missing.as_object_mut().unwrap().remove(field);
            let output: serde_json::Value =
                serde_json::from_str(&evaluate(&missing.to_string())).unwrap();
            assert_eq!(output["error"], "invalid_request");
        }
        raw["authorized"] = serde_json::json!(true);
        let output: serde_json::Value = serde_json::from_str(&evaluate(&raw.to_string())).unwrap();
        assert_eq!(output["error"], "invalid_request");
    }
}
