//! Bounded chart arithmetic shared with native hosts.
use serde::{Deserialize, Serialize};

const MAX_INPUT_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Ema,
    Sma,
    Stddev,
    Rsi,
    Macd,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    kind: Kind,
    period: usize,
    values: Vec<f64>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Response {
    Success {
        ok: bool,
        kind: Kind,
        values: Vec<Option<f64>>,
    },
    Failure {
        ok: bool,
        error: &'static str,
    },
}

pub(super) fn evaluate(input: &str) -> String {
    let result = if input.len() > MAX_INPUT_BYTES {
        Err("input_too_large")
    } else {
        serde_json::from_str::<Request>(input)
            .map_err(|_| "invalid_request")
            .and_then(|request| {
                let code = match request.kind {
                    Kind::Ema => 0,
                    Kind::Sma => 1,
                    Kind::Stddev => 2,
                    Kind::Rsi => 3,
                    Kind::Macd => 4,
                };
                let values = crate::chart_studies::compute(&request.values, code, request.period)
                    .map_err(|_| "invalid_study_input")?;
                if values.iter().any(|value| value.is_infinite()) {
                    return Err("non_finite_study");
                }
                Ok(Response::Success {
                    ok: true,
                    kind: request.kind,
                    values: values
                        .into_iter()
                        .map(|value| if value.is_nan() { None } else { Some(value) })
                        .collect(),
                })
            })
    };
    serde_json::to_string(&result.unwrap_or_else(|error| Response::Failure { ok: false, error }))
        .expect("finite chart study response")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn warmup_and_macd_parts_match_native() {
        for (kind, code) in [
            ("ema", 0),
            ("sma", 1),
            ("stddev", 2),
            ("rsi", 3),
            ("macd", 4),
        ] {
            let values: Vec<_> = (0..40).map(|n| n as f64).collect();
            let raw =
                evaluate(&serde_json::json!({"kind":kind,"period":14,"values":values}).to_string());
            let response: serde_json::Value = serde_json::from_str(&raw).unwrap();
            let result = response["values"].as_array().unwrap();
            let native = crate::chart_studies::compute(&values, code, 14).unwrap();
            assert_eq!(result.len(), native.len());
            for (actual, expected) in result.iter().zip(native) {
                if expected.is_nan() {
                    assert!(actual.is_null());
                } else {
                    assert_eq!(actual.as_f64(), Some(expected));
                }
            }
        }
    }
    #[test]
    fn invalid_and_oversized_requests_refuse() {
        for request in [
            r#"{"kind":"ema","period":0,"values":[]}"#,
            r#"{"kind":"other","period":1,"values":[]}"#,
            r#"{"kind":"ema","period":1,"values":[1e101]}"#,
            r#"{"kind":"ema","period":1,"values":[],"extra":true}"#,
        ] {
            assert!(evaluate(request).contains("\"ok\":false"));
        }
        assert!(evaluate(&" ".repeat(MAX_INPUT_BYTES + 1)).contains("input_too_large"));
        assert_eq!(
            evaluate(r#"{"kind":"macd","period":14,"values":[]}"#),
            r#"{"ok":true,"kind":"macd","values":[]}"#
        );
    }
}
