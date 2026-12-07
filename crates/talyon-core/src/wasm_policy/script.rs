use crate::scripts::{self, Limits, RunOutput, RunRequest, ScriptError};

const MAX_REQUEST_BYTES: usize = 4 * 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

fn failure(message: &str) -> RunOutput {
    RunOutput {
        error: Some(ScriptError {
            line: None,
            column: None,
            message: message.into(),
        }),
        ..RunOutput::default()
    }
}

pub(super) fn evaluate(input: &str) -> String {
    let output = if input.len() > MAX_REQUEST_BYTES {
        failure("The script request is too large.")
    } else {
        match serde_json::from_str::<RunRequest>(input) {
            Ok(request)
                if request.inputs.len() <= 32
                    && request.inputs.keys().all(|key| key.len() <= 240)
                    && request.symbol.len() <= 128
                    && request.tf.len() <= 128 =>
            {
                scripts::run(&request, &Limits::default())
            }
            Ok(_) => failure("The script context exceeds its input limits."),
            Err(_) => failure("The script request is invalid."),
        }
    };
    let encoded = serde_json::to_string(&output).unwrap_or_else(|_| {
        serde_json::to_string(&failure("The script output is invalid.")).unwrap()
    });
    if encoded.len() > MAX_OUTPUT_BYTES {
        serde_json::to_string(&failure("The script output is too large.")).unwrap()
    } else {
        encoded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_runner_output_and_exact_int64_times() {
        let input = r##"{"source":"plot(close, \"Close\");","inputs":{},"symbol":"XAUUSD","tf":"M15","bars":[{"time":9007199254740993,"open":10,"high":11,"low":9,"close":10,"volume":1}]}"##;
        let request: RunRequest = serde_json::from_str(input).unwrap();
        let native = serde_json::to_string(&scripts::run(&request, &Limits::default())).unwrap();
        assert_eq!(evaluate(input), native);
        assert!(native.contains("9007199254740993"));
    }

    #[test]
    fn bounded_failure_never_retains_partial_drawings() {
        let input = r#"{"source":"hline(10.0); while true {}"}"#;
        let result: serde_json::Value = serde_json::from_str(&evaluate(input)).unwrap();
        assert!(result["error"].is_object());
        assert_eq!(result["drawings"], serde_json::json!([]));
        for input in [
            "{\"engine\":{}}".to_owned(),
            " ".repeat(MAX_REQUEST_BYTES + 1),
        ] {
            let result: serde_json::Value = serde_json::from_str(&evaluate(&input)).unwrap();
            assert!(result["error"].is_object());
            assert_eq!(result["operations"], 0);
        }
    }
}
