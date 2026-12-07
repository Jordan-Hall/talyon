use crate::receipt_policy::{MutationStart, StoredMutation, decide_start};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    account: String,
    payload: String,
    #[serde(deserialize_with = "required_nullable")]
    stored: Option<Stored>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    account: String,
    payload: String,
    status: String,
    #[serde(deserialize_with = "required_nullable")]
    result_json: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    error: Option<String>,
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
    Fresh,
    Replay { result_json: String },
    Uncertain { reason: String },
}
#[derive(Serialize)]
#[serde(untagged)]
enum Response {
    Success { ok: bool, decision: Decision },
    Failure { ok: bool, error: &'static str },
}
pub(super) fn evaluate(raw: &str) -> String {
    let request = if raw.len() > super::MAX_INPUT_BYTES {
        Err("input_too_large")
    } else {
        serde_json::from_str::<Request>(raw).map_err(|_| "invalid_request")
    };
    let response = match request {
        Err(error) => Response::Failure { ok: false, error },
        Ok(request) => {
            let stored = request.stored.as_ref().map(|value| StoredMutation {
                account: &value.account,
                payload: &value.payload,
                status: &value.status,
                result_json: value.result_json.as_deref(),
                error: value.error.as_deref(),
            });
            let decision = match decide_start(&request.account, &request.payload, stored) {
                MutationStart::Fresh => Decision::Fresh,
                MutationStart::Replay(result) => Decision::Replay {
                    result_json: serde_json::to_string(&result).expect("receipt result JSON"),
                },
                MutationStart::Uncertain(reason) => Decision::Uncertain { reason },
            };
            Response::Success { ok: true, decision }
        }
    };
    serde_json::to_string(&response).expect("receipt decision JSON")
}
#[cfg(test)]
mod tests {
    use super::*;
    fn decision(
        account: &str,
        payload: &str,
        status: &str,
        result: Option<&str>,
    ) -> serde_json::Value {
        let raw=serde_json::json!({"account":"account","payload":r#"{"ticket":9223372036854775807}"#,
            "stored":{"account":account,"payload":payload,"status":status,"result_json":result,"error":null}}).to_string();
        serde_json::from_str(&evaluate(&raw)).unwrap()
    }
    #[test]
    fn fresh_is_only_a_decision_and_envelope_is_bounded() {
        assert_eq!(
            evaluate(r#"{"account":"account","payload":"{}","stored":null}"#),
            r#"{"ok":true,"decision":{"kind":"fresh"}}"#
        );
        for raw in [
            r#"{"account":"account","payload":"{}","stored":null,"authority":true}"#,
            r#"{"account":"account","payload":"{}"}"#,
            r#"{"account":"account","payload":"{}","stored":{"account":"account","payload":"{}","status":"dispatching","error":null}}"#,
            r#"{"account":"account","payload":"{}","stored":{"account":"account","payload":"{}","status":"dispatching","result_json":null}}"#,
            r#"{"account":"account","payload":"{}","stored":{"account":"account","payload":"{}","status":"dispatching","result_json":null,"error":null,"release_risk":true}}"#,
            "not JSON",
        ] {
            assert_eq!(evaluate(raw), r#"{"ok":false,"error":"invalid_request"}"#);
        }
        assert_eq!(
            evaluate(&"é".repeat(super::super::MAX_INPUT_BYTES)),
            r#"{"ok":false,"error":"input_too_large"}"#
        );
    }
    #[test]
    fn raw_integer_payload_and_result_preserve_full_precision() {
        let v = decision(
            "account",
            r#"{ "ticket":9223372036854775807 }"#,
            "succeeded",
            Some(r#"{"ok":true,"order":9223372036854775807}"#),
        );
        let result = v["decision"]["result_json"].as_str().unwrap();
        assert!(result.contains("9223372036854775807"));
        assert_eq!(v["decision"]["kind"], "replay");
        assert_eq!(
            decision(
                "account",
                r#"{"ticket":9223372036854775806}"#,
                "succeeded",
                None
            )["decision"]["reason"],
            "mutation_id_payload_conflict"
        );
        assert_eq!(
            decision(
                "other",
                r#"{"ticket":9223372036854775807}"#,
                "succeeded",
                None
            )["decision"]["reason"],
            "mutation_account_mismatch"
        );
    }
    #[test]
    fn unresolved_and_corrupt_receipts_never_become_fresh() {
        let payload = r#"{"ticket":9223372036854775807}"#;
        for status in ["dispatching", "uncertain", "broken"] {
            assert_eq!(
                decision("account", payload, status, None)["decision"]["kind"],
                "uncertain"
            );
        }
        for status in ["succeeded", "rejected"] {
            for result in [
                None,
                Some("not JSON"),
                Some("{}"),
                Some(r#"{"ok":true,"order":9223372036854775808}"#),
            ] {
                let v = decision("account", payload, status, result);
                assert_eq!(v["decision"]["kind"], "replay");
                let result: serde_json::Value =
                    serde_json::from_str(v["decision"]["result_json"].as_str().unwrap()).unwrap();
                assert_eq!(result["ok"], false);
                assert_eq!(result["error"], "broker_mutation_result_missing");
            }
        }
    }
}
