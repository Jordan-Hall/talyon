//! Receipt-start decisions shared by durable hosts. No decision grants broker
//! authority: the host must commit a fresh receipt before dispatching anything.
use crate::model::BrokerResult;

/// Raw stored fields at the persistence boundary, including corrupt states.
pub struct StoredMutation<'a> {
    pub account: &'a str,
    pub payload: &'a str,
    pub status: &'a str,
    pub result_json: Option<&'a str>,
    pub error: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MutationStart {
    /// No stored receipt. The host must persist before it can dispatch.
    Fresh,
    /// A definitive receipt, returned without touching the broker.
    Replay(BrokerResult),
    /// A conflicting or unresolved receipt. Never resend blindly.
    Uncertain(String),
}

/// Account and payload matching precede status interpretation. Corrupt settled
/// results retain the established synthetic refusal; they never become fresh
/// requests or successful replays, and this policy does not release any risk.
pub fn decide_start(
    account: &str,
    payload: &str,
    stored: Option<StoredMutation<'_>>,
) -> MutationStart {
    let Some(stored) = stored else {
        return MutationStart::Fresh;
    };
    if stored.account != account {
        return MutationStart::Uncertain("mutation_account_mismatch".into());
    }
    if !same_payload(stored.payload, payload) {
        return MutationStart::Uncertain("mutation_id_payload_conflict".into());
    }
    match stored.status {
        "succeeded" | "rejected" => {
            let result = stored
                .result_json
                .and_then(|raw| serde_json::from_str::<BrokerResult>(raw).ok())
                .filter(|result| result.ok == (stored.status == "succeeded"))
                .unwrap_or_else(|| BrokerResult::err("broker_mutation_result_missing"));
            MutationStart::Replay(result)
        }
        other => MutationStart::Uncertain(stored.error.unwrap_or(other).to_owned()),
    }
}

pub(crate) fn same_payload(left: &str, right: &str) -> bool {
    match (
        serde_json::from_str::<serde_json::Value>(left),
        serde_json::from_str::<serde_json::Value>(right),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored<'a>(
        account: &'a str,
        payload: &'a str,
        status: &'a str,
        result_json: Option<&'a str>,
        error: Option<&'a str>,
    ) -> StoredMutation<'a> {
        StoredMutation {
            account,
            payload,
            status,
            result_json,
            error,
        }
    }

    #[test]
    fn account_and_exact_int64_payload_identity_precede_replay() {
        let account = r#"["Broker",9223372036854775807]"#;
        let other = r#"["Broker",9223372036854775806]"#;
        let payload = r#"{"ticket":9223372036854775807,"type":"cancel_order"}"#;
        let success = r#"{"ok":true,"order":9223372036854775807}"#;
        assert_eq!(decide_start(account, payload, None), MutationStart::Fresh);
        assert_eq!(
            decide_start(
                other,
                payload,
                Some(stored(account, payload, "succeeded", Some(success), None))
            ),
            MutationStart::Uncertain("mutation_account_mismatch".into())
        );
        let changed = payload.replace("9223372036854775807", "9223372036854775806");
        assert_eq!(
            decide_start(
                account,
                &changed,
                Some(stored(account, payload, "succeeded", Some(success), None))
            ),
            MutationStart::Uncertain("mutation_id_payload_conflict".into())
        );
        let reordered = r#"{ "type": "cancel_order", "ticket": 9223372036854775807 }"#;
        let expected = BrokerResult {
            ok: true,
            order: Some(i64::MAX),
            ..Default::default()
        };
        assert_eq!(
            decide_start(
                account,
                reordered,
                Some(stored(account, payload, "succeeded", Some(success), None))
            ),
            MutationStart::Replay(expected)
        );
    }

    #[test]
    fn definitive_refusal_and_unresolved_reasons_keep_their_meaning() {
        let rejected = BrokerResult::err("broker_refused");
        let json = serde_json::to_string(&rejected).unwrap();
        assert_eq!(
            decide_start(
                "account",
                "{}",
                Some(stored("account", "{}", "rejected", Some(&json), None))
            ),
            MutationStart::Replay(rejected)
        );
        for (status, error, reason) in [
            ("dispatching", None, "dispatching"),
            ("uncertain", Some("timeout"), "timeout"),
            ("invalid_state", None, "invalid_state"),
            ("invalid_state", Some("saved_reason"), "saved_reason"),
        ] {
            assert_eq!(
                decide_start(
                    "account",
                    "{}",
                    Some(stored("account", "{}", status, None, error))
                ),
                MutationStart::Uncertain(reason.into())
            );
        }
    }

    #[test]
    fn corrupt_or_contradictory_settled_results_never_replay_success_or_restart() {
        for (status, result) in [
            ("succeeded", None),
            ("rejected", None),
            ("succeeded", Some("not JSON")),
            ("succeeded", Some("{}")),
            ("succeeded", Some(r#"{"ok":false}"#)),
            ("rejected", Some(r#"{"ok":true}"#)),
            (
                "succeeded",
                Some(r#"{"ok":true,"order":9223372036854775808}"#),
            ),
        ] {
            assert_eq!(
                decide_start(
                    "account",
                    "{}",
                    Some(stored("account", "{}", status, result, None))
                ),
                MutationStart::Replay(BrokerResult::err("broker_mutation_result_missing"))
            );
        }
        assert_eq!(
            decide_start(
                "account",
                "not JSON",
                Some(stored("account", "not JSON", "dispatching", None, None))
            ),
            MutationStart::Uncertain("mutation_id_payload_conflict".into())
        );
    }
}
