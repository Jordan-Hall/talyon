//! The desk's connection switch over HTTP, and the settings routes it depends
//! on once the desk is no longer on the bridge.

use serde_json::{Value, json};
use std::sync::Arc;
use talyon_core::candles::BarStore;
use talyon_core::engine::now_ms;
use talyon_core::host::{HostConfig, start_with};
use talyon_core::ledger::Ledger;
use talyon_core::model::{BrokerCommand, Side};
use talyon_core::settings::{Settings, TransportConfig};
use talyon_core::transport::Transport;
use talyon_core::transport::sim::SimTransport;
use talyon_core::transport_switch::{DeskTransports, Switcher, TransportMode, load_choice};

struct Desk {
    _dir: tempfile::TempDir,
    base: String,
    http: reqwest::Client,
    sim: SimTransport,
    handle: talyon_core::host::Handle,
    requests: tokio::sync::mpsc::Receiver<TransportMode>,
}

async fn desk(transport: TransportConfig) -> Desk {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let dir = tempfile::tempdir().unwrap();
    let transports = DeskTransports::from_lookup(|k| match k {
        "BRIDGE_URL" => Some("http://127.0.0.1:8701".into()),
        "MT5_ACCOUNT" => Some("26023760".into()),
        "MT5_PASSWORD" => Some("hunter2".into()),
        "MT5_SERVER" => Some("Broker-Demo".into()),
        _ => None,
    });
    let (switcher, requests) = Switcher::new(
        transports,
        TransportMode::of(&transport),
        dir.path().to_path_buf(),
    );
    let mut settings = Settings::default();
    settings.transport = transport;
    let cfg = HostConfig {
        engine_id: "desk".into(),
        bind: "127.0.0.1:0".into(),
        token: "secret".into(),
        data_dir: dir.path().to_path_buf(),
        switcher: Some(switcher),
        fetch_news: false,
        ..Default::default()
    };
    let handle = start_with(
        cfg,
        settings,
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
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    Desk {
        base: format!("http://{}", handle.addr),
        _dir: dir,
        http: reqwest::Client::new(),
        sim,
        handle,
        requests,
    }
}

impl Desk {
    async fn call(&self, m: reqwest::Method, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut r = self
            .http
            .request(m, format!("{}{}", self.base, path))
            .bearer_auth("secret");
        if let Some(b) = body {
            r = r.json(&b);
        }
        let r = r.send().await.unwrap();
        let s = r.status().as_u16();
        (s, r.json().await.unwrap_or(Value::Null))
    }
}

fn webterm() -> TransportConfig {
    TransportConfig::WebTerm {
        login: 26023760,
        password: "hunter2".into(),
        server: "Broker-Demo".into(),
    }
}

#[tokio::test]
async fn settings_never_show_the_broker_password_and_a_bridge_shaped_save_still_works() {
    let d = desk(webterm()).await;
    let (s, settings) = d.call(reqwest::Method::GET, "/settings", None).await;
    assert_eq!(s, 200);
    assert!(!settings.to_string().contains("hunter2"), "{settings}");
    assert_eq!(settings["transport"]["kind"], "web_term");

    // The app's model knows only the bridge's fields and sends this back.
    let mut edited = settings.clone();
    edited["transport"] = json!({"kind": "web_term", "url": "", "token": ""});
    edited["max_quote_age_ms"] = json!(45_000);
    let (s, saved) = d
        .call(reqwest::Method::PUT, "/settings", Some(edited))
        .await;
    assert_eq!(s, 200, "{saved}");
    assert_eq!(saved["max_quote_age_ms"], 45_000);
    assert_eq!(saved["transport"]["login"], 26023760);
    d.handle.stop().await;
}

#[tokio::test]
async fn the_switch_lists_modes_and_refuses_while_armed() {
    let d = desk(TransportConfig::Bridge {
        url: "http://127.0.0.1:8701".into(),
        token: "t".into(),
    })
    .await;
    let (s, status) = d.call(reqwest::Method::GET, "/transport", None).await;
    assert_eq!(s, 200);
    assert_eq!(status["current"], "bridge");
    let webterm = status["modes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["mode"] == "webterm")
        .unwrap();
    assert_eq!(webterm["ready"], true);
    assert!(!status.to_string().contains("hunter2"));

    let (s, _) = d
        .call(
            reqwest::Method::POST,
            "/arm",
            Some(json!({"warning_read": true, "real_account": false})),
        )
        .await;
    assert_eq!(s, 200);
    let (s, body) = d
        .call(
            reqwest::Method::POST,
            "/transport",
            Some(json!({"mode": "webterm"})),
        )
        .await;
    assert_eq!(s, 409, "{body}");
    assert!(
        body["detail"].as_str().unwrap().contains("disarm"),
        "{body}"
    );
    d.handle.stop().await;
}

#[tokio::test]
async fn a_position_without_a_broker_stop_blocks_the_switch_until_it_has_one() {
    let mut d = desk(TransportConfig::Bridge {
        url: "http://127.0.0.1:8701".into(),
        token: String::new(),
    })
    .await;
    let open = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.01,
        sl: 0.0,
        tp: 0.0,
        comment: String::new(),
    };
    let placed = d.sim.send(&open, "manual-1").await.unwrap();
    d.handle.engine.refresh_snapshot().await.unwrap();
    let (s, body) = d
        .call(
            reqwest::Method::POST,
            "/transport",
            Some(json!({"mode": "webterm"})),
        )
        .await;
    assert_eq!(s, 409, "{body}");
    assert!(body["detail"].as_str().unwrap().contains("stop"), "{body}");
    assert!(
        d.requests.try_recv().is_err(),
        "a refused switch must not reach the daemon"
    );

    let ticket = placed.position.or(placed.order).unwrap();
    d.sim
        .send(
            &BrokerCommand::ModifyPosition {
                ticket,
                sl: 1990.0,
                tp: 0.0,
            },
            "manual-2",
        )
        .await
        .unwrap();
    d.handle.engine.refresh_snapshot().await.unwrap();
    let (s, body) = d
        .call(
            reqwest::Method::POST,
            "/transport",
            Some(json!({"mode": "webterm"})),
        )
        .await;
    assert_eq!(s, 202, "{body}");
    assert_eq!(body["positions_before"], 1);
    assert_eq!(d.requests.try_recv().unwrap(), TransportMode::Webterm);
    d.handle.stop().await;
}

#[tokio::test]
async fn an_unconfigured_mode_is_refused_with_what_it_needs() {
    let d = desk(TransportConfig::Bridge {
        url: "http://127.0.0.1:8701".into(),
        token: String::new(),
    })
    .await;
    let (s, body) = d
        .call(
            reqwest::Method::POST,
            "/transport",
            Some(json!({"mode": "native"})),
        )
        .await;
    assert_eq!(s, 409, "{body}");
    assert!(
        body["detail"].as_str().unwrap().contains("not ready"),
        "{body}"
    );
    assert!(load_choice(d._dir.path()).is_none());
    d.handle.stop().await;
}

#[tokio::test]
async fn a_stopped_desk_releases_its_port_even_with_an_event_stream_open() {
    let d = desk(TransportConfig::Bridge {
        url: "http://127.0.0.1:8701".into(),
        token: String::new(),
    })
    .await;
    let addr = d.handle.addr;
    let stream = d
        .http
        .get(format!("{}/events", d.base))
        .bearer_auth("secret")
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status().as_u16(), 200);
    d.handle.stop().await;
    tokio::net::TcpListener::bind(addr)
        .await
        .expect("the port is free for the engine on the new connection");
    drop(stream);
}
