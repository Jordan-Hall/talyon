use super::*;
use crate::model::{OrderKind, Side, Tick};
use serde_json::{Value, json};

fn snapshot() -> AccountSnapshot {
    let mut snapshot = AccountSnapshot {
        login: i64::MAX,
        equity: 100.0,
        ..Default::default()
    };
    snapshot.specs.insert("XAUUSD".into(), SymbolSpec::xauusd());
    snapshot.quotes.insert(
        "XAUUSD".into(),
        Tick {
            symbol: "XAUUSD".into(),
            bid: 2000.0,
            ask: 2000.2,
            ..Default::default()
        },
    );
    snapshot
}

fn fixtures() -> Vec<Value> {
    let snapshot = snapshot();
    let mut cases = Vec::new();
    let market = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.01,
        sl: 1990.0,
        tp: 0.0,
        comment: String::new(),
    };
    let mut commands = vec![market.clone()];
    for kind in [
        OrderKind::BuyLimit,
        OrderKind::SellLimit,
        OrderKind::BuyStop,
        OrderKind::SellStop,
        OrderKind::BuyStopLimit,
        OrderKind::SellStopLimit,
    ] {
        let buy = kind.side() == Side::Buy;
        commands.push(BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind,
            volume: 0.01,
            price: if buy { 2005.0 } else { 1995.0 },
            sl: if buy { 1990.0 } else { 2010.0 },
            tp: if buy { 2020.0 } else { 1980.0 },
            stop_limit: if kind.needs_stop_limit() { 2000.0 } else { 0.0 },
            expiry: i64::MAX,
            comment: String::new(),
        });
    }
    for command in commands {
        let expected = execution::entry_risk(&command, &snapshot).unwrap().unwrap();
        cases.push(json!({"input": json!({"operation":"protected_entry_risk","command":command,"snapshot":snapshot}).to_string(),
            "expected":{"ok":true,"result":{"kind":"protected_entry_risk","risk_cash":expected}}}));
    }
    let fractional = SymbolSpec {
        volume_min: 0.001,
        volume_step: 0.001,
        ..SymbolSpec::btcusd()
    };
    for (budget, per_lot, allow_minimum, spec) in [
        (0.31, 100.0, false, fractional),
        (0.5, 1000.0, true, SymbolSpec::xauusd()),
    ] {
        let expected = execution::size_for_budget(&spec, budget, per_lot, allow_minimum).unwrap();
        cases.push(json!({"input":json!({"operation":"size_for_budget","spec":spec,"budget":budget,"per_lot":per_lot,"allow_minimum":allow_minimum}).to_string(),
            "expected":{"ok":true,"result":{"kind":"size_for_budget","volume":expected}}}));
    }
    for volume in [0.01, 0.02, 0.03] {
        let spec = SymbolSpec::xauusd();
        let expected = execution::partial_close_volume(volume, 0.5, &spec).unwrap();
        cases.push(json!({"input":json!({"operation":"partial_close_volume","spec":spec,"volume":volume,"fraction":0.5}).to_string(),
            "expected":{"ok":true,"result":{"kind":"partial_close_volume","volume":expected}}}));
    }
    let mut unprotected = market.clone();
    if let BrokerCommand::Market { sl, .. } = &mut unprotected {
        *sl = 0.0;
    }
    for (command, error) in [
        (unprotected, "protective_stop_required_on_correct_side"),
        (
            BrokerCommand::CancelOrder { ticket: i64::MAX },
            "entry_command_required",
        ),
    ] {
        cases.push(json!({"input":json!({"operation":"protected_entry_risk","command":command,"snapshot":snapshot}).to_string(),
            "expected":{"ok":false,"error":error}}));
    }
    for (budget, error) in [
        (0.0, "invalid_risk_budget"),
        (0.5, "minimum_lot_exceeds_budget"),
    ] {
        cases.push(json!({"input":json!({"operation":"size_for_budget","spec":SymbolSpec::xauusd(),"budget":budget,"per_lot":1000.0,"allow_minimum":false}).to_string(),
            "expected":{"ok":false,"error":error}}));
    }
    for allow_minimum in [false, true] {
        let spec = SymbolSpec {
            volume_min: 1e-308,
            volume_step: 1e-308,
            volume_max: 1e308,
            ..SymbolSpec::xauusd()
        };
        cases.push(json!({"input":json!({"operation":"size_for_budget","spec":spec,"budget":1e308,"per_lot":1.0,"allow_minimum":allow_minimum}).to_string(),
            "expected":{"ok":false,"error":"non_finite_volume_calculation"}}));
    }
    let tiny = SymbolSpec {
        volume_min: 1e-308,
        volume_step: 1e-308,
        ..SymbolSpec::xauusd()
    };
    for allow_minimum in [false, true] {
        let expected = if allow_minimum {
            json!({"ok":true,"result":{"kind":"size_for_budget","volume":tiny.volume_min}})
        } else {
            json!({"ok":false,"error":"minimum_lot_exceeds_budget"})
        };
        cases.push(json!({"input":json!({"operation":"size_for_budget","spec":tiny,"budget":1e-308,"per_lot":2.0,"allow_minimum":allow_minimum}).to_string(),"expected":expected}));
    }
    cases.push(json!({"input":json!({"operation":"partial_close_volume","spec":tiny,"volume":1e-308,"fraction":0.5}).to_string(),
        "expected":{"ok":true,"result":{"kind":"partial_close_volume","volume":null}}}));
    let small = SymbolSpec {
        volume_min: 1e-10,
        volume_step: 1e-11,
        volume_max: 2e-10,
        ..SymbolSpec::xauusd()
    };
    for allow_minimum in [false, true] {
        let expected = if allow_minimum {
            json!({"ok":true,"result":{"kind":"size_for_budget","volume":small.volume_min}})
        } else {
            json!({"ok":false,"error":"minimum_lot_exceeds_budget"})
        };
        cases.push(json!({"input":json!({"operation":"size_for_budget","spec":small,"budget":5e-11,"per_lot":1.0,"allow_minimum":allow_minimum}).to_string(),"expected":expected}));
    }
    cases.push(json!({"input":json!({"operation":"partial_close_volume","spec":small,"volume":1e-10,"fraction":0.5}).to_string(),
        "expected":{"ok":true,"result":{"kind":"partial_close_volume","volume":null}}}));
    let mut small_snapshot = snapshot.clone();
    small_snapshot.specs.insert("XAUUSD".into(), small);
    for volume in [5e-11, 3e-10] {
        let command = BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyLimit,
            volume,
            price: 2000.0,
            sl: 1990.0,
            tp: 0.0,
            stop_limit: 0.0,
            expiry: 0,
            comment: String::new(),
        };
        cases.push(json!({"input":json!({"operation":"protected_entry_risk","command":command,"snapshot":small_snapshot}).to_string(),
            "expected":{"ok":false,"error":"invalid_broker_volume"}}));
    }
    let normal = SymbolSpec::xauusd();
    let near_minimum = normal.volume_min - normal.volume_min * f64::EPSILON;
    cases.push(json!({"input":json!({"operation":"size_for_budget","spec":normal,"budget":near_minimum,"per_lot":1.0,"allow_minimum":false}).to_string(),
        "expected":{"ok":true,"result":{"kind":"size_for_budget","volume":0.01}}}));
    let normal_partial = execution::partial_close_volume(0.03, 2.0 / 3.0, &normal).unwrap();
    cases.push(json!({"input":json!({"operation":"partial_close_volume","spec":normal,"volume":0.03,"fraction":2.0/3.0}).to_string(),
        "expected":{"ok":true,"result":{"kind":"partial_close_volume","volume":normal_partial}}}));
    for input in [
        "not JSON",
        "{\"operation\":\"dispatch\"}",
        "{\"operation\":\"size_for_budget\",\"secret\":\"NEVER_ECHO\"}",
    ] {
        cases.push(json!({"input":input,"expected":{"ok":false,"error":"invalid_request"}}));
    }
    cases
}

#[test]
fn previews_match_native_formulas_and_refusals() {
    let cases = fixtures();
    for case in &cases {
        let result: Value =
            serde_json::from_str(&evaluate_execution_policy(case["input"].as_str().unwrap()))
                .unwrap();
        let expected = &case["expected"];
        assert_eq!(result["ok"], expected["ok"]);
        if expected["ok"] == true {
            assert_eq!(result["result"]["kind"], expected["result"]["kind"]);
            let field = if expected["result"]["kind"] == "protected_entry_risk" {
                "risk_cash"
            } else {
                "volume"
            };
            if let Some(value) = expected["result"][field].as_f64() {
                let actual = result["result"][field].as_f64().unwrap();
                assert!(
                    actual.is_finite()
                        && actual > 0.0
                        && (actual - value).abs() <= 1e-12 * value.abs().max(f64::MIN_POSITIVE)
                );
            } else {
                assert_eq!(result["result"][field], Value::Null);
            }
        } else {
            assert_eq!(result, *expected);
        }
    }
    if let Ok(path) = std::env::var("GD_POLICY_FIXTURES") {
        std::fs::write(path, serde_json::to_vec(&cases).unwrap()).unwrap();
    }
}

#[test]
fn bounded_input_and_parse_errors_do_not_echo_input() {
    let result = evaluate_execution_policy(&"x".repeat(MAX_INPUT_BYTES + 1));
    assert_eq!(result, r#"{"ok":false,"error":"input_too_large"}"#);
    assert_eq!(
        evaluate_execution_policy(r#"{"operation":"size_for_budget","secret":"NEVER_ECHO"}"#),
        r#"{"ok":false,"error":"invalid_request"}"#
    );
}

#[test]
fn raw_json_preserves_int64_and_rejects_out_of_range_literal() {
    let text = json!({"operation":"protected_entry_risk","command":BrokerCommand::CancelOrder { ticket:i64::MAX },"snapshot":snapshot()}).to_string();
    match serde_json::from_str::<Request>(&text).unwrap() {
        Request::ProtectedEntryRisk {
            command: BrokerCommand::CancelOrder { ticket },
            snapshot,
        } => {
            assert_eq!(ticket, i64::MAX);
            assert_eq!(snapshot.login, i64::MAX);
        }
        _ => panic!("wrong request"),
    }
    assert_eq!(
        evaluate_execution_policy(&text.replace("9223372036854775807", "9223372036854776000")),
        r#"{"ok":false,"error":"invalid_request"}"#
    );
}

#[test]
fn nonfinite_json_and_unknown_policy_overrides_are_rejected() {
    let text = json!({"operation":"size_for_budget","spec":SymbolSpec::xauusd(),"budget":1.0,"per_lot":1000.0,"allow_minimum":true}).to_string();
    for invalid in [
        text.replace("\"budget\":1.0", "\"budget\":1e999"),
        text.replacen('{', "{\"allow_unprotected\":true,", 1),
    ] {
        assert_eq!(
            evaluate_execution_policy(&invalid),
            r#"{"ok":false,"error":"invalid_request"}"#
        );
    }
}
