//! The view-only build, by the engine's own address and nothing of an app: an
//! account nobody marked view only, whose folder says it was left armed.
//! `build-linux.sh` runs this before it builds an app to hand out. Windows
//! checks the packed library itself (EngineLibraryTests.cs).

use super::*;
use serde_json::{json, Value};

#[test]
fn view_only_build_refuses_every_trade_on_a_broker_account_even_one_left_armed() {
    let _only = ONE_HOST_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("talyon-view-only-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let profile = dir.join("native-profile.json");
    let written = json!({
        "client_build": 6182, "server_build": 5200, "environment": "x".repeat(40),
        "account": { "login": 50123456, "server": "Example-Live 2", "mode": "real" },
    });
    std::fs::write(&profile, written.to_string()).unwrap();
    talyon_core::ledger::Ledger::open(&dir.join("ledger.db"))
        .unwrap()
        .kv_set("arm_intent", r#"{"warning_read":true,"real_account":true}"#)
        .unwrap();

    let port = start_host_json(
        &json!({
            "engine_id": "view-only-test", "bind": "127.0.0.1:0", "token": "t", "data_dir": dir,
            "require_fresh_arm": false, "fetch_news": false,
            // A closed port on this computer: no broker is ever reached.
            "transport": {
                "kind": "mt5_native", "address": "127.0.0.1:9", "client_build": 6182, "login": 50123456,
                "server": "Example-Live 2", "password": "made-up", "login_profile_path": profile,
            },
        })
        .to_string(),
    )
    .unwrap();

    // The connection's own lock.
    let used: Value = serde_json::from_str(&std::fs::read_to_string(&profile).unwrap()).unwrap();
    assert_eq!(used["account"]["read_only"], true);

    let http = reqwest::blocking::Client::builder()
        .no_proxy()
        .build()
        .unwrap();
    let post = |path: &str, body: Value| {
        let r = http
            .post(format!("http://127.0.0.1:{port}{path}"))
            .bearer_auth("t")
            .json(&body)
            .send()
            .unwrap();
        (r.status().as_u16(), r.text().unwrap())
    };
    let armed = || {
        http.get(format!("http://127.0.0.1:{port}/health"))
            .bearer_auth("t")
            .send()
            .unwrap()
            .json::<Value>()
            .unwrap()["armed"]
            .as_bool()
            .unwrap()
    };

    let (status, said) = post(
        "/arm",
        json!({ "warning_read": true, "real_account": true }),
    );
    assert!(
        (400..500).contains(&status) && said.contains("find_only"),
        "{status} {said}"
    );

    let order = |path: &str, id: &str, command: Value| {
        let (status, said) = post(
            path,
            json!({ "client_mutation_id": id, "command": command }),
        );
        assert!(
            status == 409 && said.contains("not_armed"),
            "{path}: {status} {said}"
        );
    };
    order(
        "/one-click",
        "a",
        json!({ "type": "market", "side": "buy", "symbol": "EURUSD", "volume": 0.01, "sl": 0.0, "tp": 0.0, "comment": "" }),
    );
    order(
        "/mutate",
        "b",
        json!({ "type": "pending", "kind": "buy_limit", "price": 1.05, "symbol": "EURUSD", "volume": 0.01, "sl": 1.04, "tp": 0.0, "comment": "" }),
    );
    for operation in [
        json!({ "action": "close" }),
        json!({ "action": "edit", "sl": 1.0, "tp": 1.2 }),
    ] {
        let (status, said) = post(
            "/execution/trade-action",
            json!({
                "mutation_id": "mobile:00000000-0000-4000-8000-000000000001",
                "account": { "login": 50123456, "server": "Example-Live 2", "currency": "GBP" },
                "ticket": 123,
                "expected": { "symbol": "EURUSD", "direction": "buy", "volume": 0.01, "entry": 1.1, "sl": 0.0, "tp": 0.0, "stop_limit": 0.0, "expiry": 0 },
                "operation": operation,
            }),
        );
        assert!(
            (400..500).contains(&status) && status != 422,
            "{operation}: {status} {said}"
        );
        println!("{operation}: {status} {said}");
    }

    // Longer than the heartbeat, which is what arms an account again after a restart.
    for _ in 0..24 {
        assert!(!armed());
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    stop_host();
    let _ = std::fs::remove_dir_all(&dir);

    // Any other way to a broker is not started at all.
    let other = start_host_json(
        &json!({ "engine_id": "x", "bind": "127.0.0.1:0", "token": "t", "data_dir": dir.join("other") })
            .to_string(),
    );
    assert_eq!(other.unwrap_err(), VIEW_ONLY);
}
