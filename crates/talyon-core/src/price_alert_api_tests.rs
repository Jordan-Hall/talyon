use crate::{
    candles::BarStore,
    engine::{Event, now_ms},
    host::{HostConfig, start_with},
    ledger::Ledger,
    settings::Settings,
    transport::sim::SimTransport,
};
use serde_json::json;
use std::{sync::Arc, time::Duration};

#[tokio::test]
async fn standalone_alerts_use_the_authenticated_core_and_fire_from_broker_ticks() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let dir = tempfile::tempdir().unwrap();
    let handle = start_with(
        HostConfig {
            engine_id: "alert-test".into(),
            bind: "127.0.0.1:0".into(),
            token: "test-only".into(),
            data_dir: dir.path().into(),
            fetch_news: false,
            ..Default::default()
        },
        Settings::default(),
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    )
    .await
    .unwrap();
    for _ in 0..100 {
        if handle.engine.snapshot().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(handle.engine.snapshot().is_some());
    let url = format!("http://{}/alerts", handle.addr);
    let client = reqwest::Client::new();
    assert_eq!(client.get(&url).send().await.unwrap().status(), 401);
    for body in [
        json!({"symbol":"XAUUSD","trigger":{"type":"above","level":-1}}),
        json!({"symbol":"XAUUSD","trigger":{"type":"unknown","level":2001}}),
        json!({"symbol":"UNKNOWN_MARKET","trigger":{"type":"above","level":2001}}),
        json!({"symbol":"XAUUSD","trigger":{"type":"above","level":2001},"webhook_url":"http://example.com/hook"}),
        json!({"symbol":"XAUUSD","trigger":{"type":"orderflow","event":"sweep"}}),
        json!({"symbol":"XAUUSD","trigger":{"type":"above","level":2001},"sound":"siren"}),
    ] {
        assert!(
            client
                .post(&url)
                .bearer_auth("test-only")
                .json(&body)
                .send()
                .await
                .unwrap()
                .status()
                .is_client_error()
        );
    }
    let list: Vec<serde_json::Value> = client
        .get(&url)
        .bearer_auth("test-only")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        list.is_empty(),
        "rejected requests must not leave alert records"
    );
    let response = client
        .post(&url)
        .bearer_auth("test-only")
        .json(&json!({"symbol":"XAUUSD","trigger":{"type":"above","level":2001},"note":"Review entry"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    let alert: serde_json::Value = response.json().await.unwrap();
    assert_eq!(alert["side"], "mid");
    assert_eq!(alert["repeat"], "once");
    assert_eq!(alert["version"], 1);
    assert_eq!(alert["note"], "Review entry");
    let id = alert["id"].as_str().unwrap();
    let mut events = handle.engine.subscribe();
    sim.push_tick("XAUUSD", 2002.0, 2002.2, now_ms());
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Event::PriceAlert {
                id: fired,
                trigger_id,
                title,
                body,
                ..
            } = events.recv().await.unwrap()
            {
                if fired == id {
                    assert!(trigger_id.starts_with(&format!("{id}:1:")));
                    assert_eq!(title, "Gold price alert");
                    assert!(
                        body.starts_with("Price is at or above 2001.")
                            && body.ends_with("Review entry"),
                        "{body}"
                    );
                    break;
                }
            }
        }
    })
    .await
    .expect("the core must evaluate the tick without an open alert editor");
    let list: Vec<serde_json::Value> = client
        .get(&url)
        .bearer_auth("test-only")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["status"], "fired");
    assert_eq!(list[0]["fired_count"], 1);
    // Edit: a new version that watches again; pause it; an unknown id is 404.
    let mut edited = list[0].clone();
    edited["trigger"]["level"] = json!(2010.0);
    edited["paused"] = json!(true);
    let response = client
        .put(format!("{url}/{id}"))
        .bearer_auth("test-only")
        .json(&edited)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let saved: serde_json::Value = response.json().await.unwrap();
    assert_eq!(
        (saved["version"].as_i64(), saved["paused"].as_bool()),
        (Some(2), Some(true))
    );
    assert_eq!(
        client
            .put(format!("{url}/missing"))
            .bearer_auth("test-only")
            .json(&edited)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    // The hub's list replaces the account's: one kept, an unlisted market skipped.
    let synced: serde_json::Value = client.put(&url).bearer_auth("test-only")
        .json(&json!({"alerts": [saved, {"id":"elsewhere","symbol":"NOT_HERE","trigger":{"type":"below","level":5}},
            {"id":"spelled","symbol":"XAUUSDm","trigger":{"type":"below","level":5},"created_ms":9000000000000000_i64}]}))
        .send().await.unwrap().json().await.unwrap();
    // Made where the broker spells it XAUUSDm: watched here as XAUUSD.
    assert_eq!(
        (synced["kept"].as_i64(), synced["skipped"].as_i64()),
        (Some(2), Some(1))
    );
    assert_eq!(synced["local"].as_array().map(|a| a.len()), Some(0));
    let list: Vec<serde_json::Value> = client
        .get(&url)
        .bearer_auth("test-only")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        (
            list.len(),
            list[0]["status"].as_str(),
            list[1]["symbol"].as_str()
        ),
        (2, Some("paused"), Some("XAUUSD"))
    );
    let item = format!("{url}/{id}");
    assert_eq!(
        client
            .delete(&item)
            .bearer_auth("test-only")
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        client
            .delete(&item)
            .bearer_auth("test-only")
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    handle.stop().await;
}

#[tokio::test]
async fn alert_routes_refuse_an_unidentified_account() {
    let engine = crate::engine::Engine::new(
        "unconnected-alert-test",
        Settings::default(),
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(SimTransport::new(10_000.0)),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = crate::api::router(engine, "test-only".into());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    let url = format!("http://{addr}/alerts");
    assert_eq!(
        client
            .get(&url)
            .bearer_auth("test-only")
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    assert_eq!(
        client
            .post(&url)
            .bearer_auth("test-only")
            .json(&json!({"symbol":"XAUUSD","trigger":{"type":"above","level":2001}}))
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    assert_eq!(
        client
            .delete(format!("{url}/someone-elses-alert"))
            .bearer_auth("test-only")
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    server.abort();
}
