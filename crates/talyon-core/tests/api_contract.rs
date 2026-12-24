//! End-to-end contract of the HTTP/SSE API over the sim broker: what the
//! Android app and the Python runtime rely on.

use serde_json::{Value, json};
use std::sync::Arc;
use talyon_core::candles::BarStore;
use talyon_core::engine::now_ms;
use talyon_core::host::{HostConfig, start_with};
use talyon_core::ledger::Ledger;
use talyon_core::settings::{Settings, TransportConfig};
use talyon_core::transport::sim::SimTransport;

struct Harness {
    _directory: tempfile::TempDir,
    base: String,
    http: reqwest::Client,
    sim: SimTransport,
    handle: Option<talyon_core::host::Handle>,
}

impl Harness {
    async fn new(engine_id: &str, ledger: Arc<Ledger>) -> Self {
        let sim = SimTransport::new(10_000.0);
        sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
        sim.push_tick("BTCUSD", 60_000.0, 60_010.0, now_ms());
        let mut settings = Settings::default();
        settings.transport = TransportConfig::Sim;
        let directory = tempfile::tempdir().unwrap();
        let cfg = HostConfig {
            engine_id: engine_id.into(),
            bind: "127.0.0.1:0".into(),
            token: "secret".into(),
            data_dir: directory.path().to_path_buf(),
            fetch_news: false,
            ..Default::default()
        };
        let handle = start_with(
            cfg,
            settings,
            ledger,
            Arc::new(BarStore::open_memory().unwrap()),
            Arc::new(sim.clone()),
        )
        .await
        .unwrap();
        let base = format!("http://{}", handle.addr);
        // wait for the initial snapshot
        for _ in 0..50 {
            if handle.engine.snapshot().is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        Self {
            _directory: directory,
            base,
            http: reqwest::Client::new(),
            sim,
            handle: Some(handle),
        }
    }

    fn req(&self, m: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(m, format!("{}{}", self.base, path))
            .bearer_auth("secret")
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        let r = self.req(reqwest::Method::GET, path).send().await.unwrap();
        let s = r.status().as_u16();
        (s, r.json().await.unwrap_or(Value::Null))
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let r = self
            .req(reqwest::Method::POST, path)
            .json(&body)
            .send()
            .await
            .unwrap();
        let s = r.status().as_u16();
        (s, r.json().await.unwrap_or(Value::Null))
    }

    async fn put(&self, path: &str, body: Value) -> (u16, Value) {
        let r = self
            .req(reqwest::Method::PUT, path)
            .json(&body)
            .send()
            .await
            .unwrap();
        let s = r.status().as_u16();
        (s, r.json().await.unwrap_or(Value::Null))
    }

    async fn stop(mut self) {
        if let Some(h) = self.handle.take() {
            h.stop().await;
        }
    }
}

/// "Close everything" closes the trades and cancels the waiting orders first and
/// disarms last. It used to disarm first, so every close was refused and the
/// trades stayed open behind an answer of "ok".
#[tokio::test]
async fn close_everything_closes_before_it_disarms() {
    let h = Harness::new("flatten", Arc::new(Ledger::open_memory().unwrap())).await;
    // The engine closes what it has seen, so wait until it has seen it.
    async fn seen(h: &Harness, positions: usize, orders: usize) {
        for _ in 0..200 {
            let st = h.get("/state").await.1;
            let n = |k: &str| st[k].as_array().map(Vec::len);
            if n("positions") == Some(positions) && n("orders") == Some(orders) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("never saw {positions} trades and {orders} orders");
    }
    let everything = || json!({"kind": "emergency_flatten_and_disarm"});
    assert_eq!(h.post("/arm", arm_ack()).await.0, 200);
    assert_eq!(h.post("/one-click", market("f1")).await.0, 200);
    assert_eq!(h.post("/one-click", limit_without_stop("f2")).await.0, 200);
    seen(&h, 1, 1).await;
    let (s, body) = h.post("/orders/batch", everything()).await;
    assert_eq!((s, &body["ok"]), (200, &json!(true)), "{body}");
    let left = h.sim.snapshot_sync();
    assert!(
        left.positions.is_empty() && left.orders.is_empty(),
        "{body}"
    );
    assert_eq!(h.get("/state").await.1["engine"]["armed"], false);

    // The broker refuses the close: that is said, with the trade, never "ok".
    assert_eq!(h.post("/arm", arm_ack()).await.0, 200);
    assert_eq!(h.post("/one-click", market("f3")).await.0, 200);
    seen(&h, 1, 0).await;
    h.sim.fail_next_with(Some((10018, "Market closed".into())));
    let (s, body) = h.post("/orders/batch", everything()).await;
    assert_eq!(
        (s, &body["error"]),
        (409, &json!("close_incomplete")),
        "{body}"
    );
    assert!(
        body["detail"].as_str().unwrap().contains("trade #"),
        "{body}"
    );
    h.stop().await;
}

/// A channel's trading rules as the app's editor sends them: they come back
/// exactly as sent, and a plan that makes no sense is refused with a reason
/// that names the channel and the step, not a bare 400.
#[tokio::test]
async fn channel_trading_rules_round_trip_and_are_checked() {
    let h = Harness::new("rules", Arc::new(Ledger::open_memory().unwrap())).await;
    let (_, mut settings) = h.get("/settings").await;
    let mut channel =
        serde_json::to_value(talyon_core::signals::ChannelConfig::new(-100, "Rules test")).unwrap();
    assert_eq!(channel["take_profit_plan"], json!([]), "off by default");
    assert_eq!(channel["zone_entry"], "middle");
    assert_eq!(channel["accept_relayers"], true);
    channel["take_profit_plan"] = json!([
        {"target": 1, "close_pct": 50.0, "stop_after": "breakeven"},
        {"target": 2, "close_pct": 20.0, "stop_after": "previous_target"}
    ]);
    channel["zone_entry"] = json!("far_edge");
    channel["accept_relayers"] = json!(false);
    channel["range_layers"] = json!(1);
    channel["layer_gap_pips"] = json!(30.0);
    channel["entry_offset_pips"] = json!(5.0);
    channel["layer_weights"] = json!([1.0, 2.0, 2.0]);
    settings["signal_channels"] = json!([channel.clone()]);
    let (s, saved) = h.put("/settings", settings.clone()).await;
    assert_eq!(s, 200, "{saved}");
    let (_, read) = h.get("/settings").await;
    assert_eq!(
        read["signal_channels"][0], channel,
        "every rule comes back as it was sent"
    );

    let refuse = |c: Value| {
        let mut s = settings.clone();
        s["signal_channels"] = json!([c]);
        s
    };
    let mut over = channel.clone();
    over["take_profit_plan"] =
        json!([{"target": 1, "close_pct": 80.0}, {"target": 2, "close_pct": 30.0}]);
    let (s, body) = h.put("/settings", refuse(over)).await;
    assert_eq!(s, 400);
    let detail = body["detail"].as_str().unwrap();
    assert!(
        detail.contains("Rules test") && detail.contains("at most 100%"),
        "{detail}"
    );
    let mut zero = channel.clone();
    zero["take_profit_plan"] = json!([{"target": 0, "close_pct": 50.0}]);
    let (s, body) = h.put("/settings", refuse(zero)).await;
    assert_eq!(s, 400);
    assert!(
        body["detail"].as_str().unwrap().contains("step 1: target"),
        "{body}"
    );
    let mut weights = channel.clone();
    weights["layer_weights"] = json!([1.0, 0.0]);
    let (s, body) = h.put("/settings", refuse(weights)).await;
    assert_eq!(s, 400);
    assert!(
        body["detail"]
            .as_str()
            .unwrap()
            .contains("layer_weights[2]"),
        "{body}"
    );
    let mut both = channel.clone();
    both["exit"]["stagger_targets"] = json!(true);
    let (s, body) = h.put("/settings", refuse(both)).await;
    assert_eq!(s, 400);
    assert!(
        body["detail"].as_str().unwrap().contains("stagger_targets"),
        "{body}"
    );
    let (_, still) = h.get("/settings").await;
    assert_eq!(
        still["signal_channels"][0], channel,
        "a refused save changes nothing"
    );
    h.stop().await;
}

fn arm_ack() -> Value {
    json!({"warning_read": true, "real_account": false})
}

fn market(id: &str) -> Value {
    json!({
        "client_mutation_id": id,
        "command": {"type": "market", "symbol": "XAUUSD", "side": "buy", "volume": 0.1, "sl": 1990.0, "tp": 0.0, "comment": ""},
        "risk_cash": 50.0
    })
}

/// 3.14: Diagnostics' order stages. The sim measures none: an empty list,
/// not an error, and behind the same token as every other route.
#[tokio::test]
async fn order_stage_timings_are_served_for_diagnostics() {
    let h = Harness::new("t-timing", Arc::new(Ledger::open_memory().unwrap())).await;
    let r = h
        .http
        .get(format!("{}/diagnostics/orders", h.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 401);
    let (s, body) = h.get("/diagnostics/orders").await;
    assert_eq!(s, 200, "{body}");
    assert_eq!(body["orders"], json!([]));
    assert_eq!(body["summary"], json!({}));
    assert!(body["transport"].is_string());

    // Broker depth is off until the owner turns it on, and needs a symbol.
    let (s, body) = h.get("/orderflow/broker-depth?symbol=XAUUSD").await;
    assert_eq!(s, 409, "{body}");
    assert_eq!(body["error"], "broker_depth_off");
    assert_eq!(h.get("/orderflow/broker-depth").await.0, 400);
}

#[tokio::test]
async fn auth_arm_mutate_replay_and_state() {
    let h = Harness::new("t1", Arc::new(Ledger::open_memory().unwrap())).await;

    let r = h
        .http
        .get(format!("{}/state", h.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 401);
    let (s, health) = h.get("/health").await;
    assert_eq!(s, 200);
    assert_eq!(health["armed"], false);

    let (s, body) = h.post("/mutate", market("m1")).await;
    assert_eq!(s, 409, "{body}");
    assert_eq!(body["error"], "not_armed");

    let (s, body) = h.post("/arm", json!({"warning_read": false})).await;
    assert_eq!(s, 400, "{body}");
    let (s, body) = h.post("/arm", arm_ack()).await;
    assert_eq!(s, 200, "{body}");
    assert_eq!(body["armed"], true);
    assert_eq!(body["lease_mine"], true);

    let (s, r1) = h.post("/mutate", market("m1")).await;
    assert_eq!(s, 200, "{r1}");
    assert_eq!(r1["ok"], true);
    let (s, r2) = h.post("/mutate", market("m1")).await;
    assert_eq!(s, 200);
    assert_eq!(r1, r2, "same client_mutation_id must replay");
    assert_eq!(h.sim.snapshot_sync().positions.len(), 1);

    // wait for the snapshot loop to pick the position up
    for _ in 0..50 {
        if h.handle
            .as_ref()
            .unwrap()
            .engine
            .snapshot()
            .map(|s| s.positions.len())
            .unwrap_or(0)
            == 1
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let (s, st) = h.get("/state").await;
    assert_eq!(s, 200);
    assert_eq!(st["positions"].as_array().unwrap().len(), 1);
    assert_eq!(st["engine"]["armed"], true);
    assert_eq!(st["engine"]["transport"], "sim");
    assert!(st["balance"].as_f64().unwrap() > 0.0);

    let ticket = st["positions"][0]["ticket"].as_i64().unwrap();
    let (s, body) = h
        .post(
            &format!("/positions/{ticket}/trailing"),
            json!({"enabled": false}),
        )
        .await;
    assert_eq!(s, 200);
    assert_eq!(body["trailing_off"][0], ticket);
    assert_eq!(
        body["status"]["override"]["enabled"], false,
        "the legacy switch persists as a per-trade setting"
    );

    // The phone's per-trade trailing, exactly as the apps send it.
    let (s, body) = h.put(&format!("/positions/{ticket}/trailing"),
        json!({"enabled": true, "start": {"unit": "pips", "value": 30.0}, "distance_pips": 20.0, "step_pips": 5.0})).await;
    assert_eq!(s, 200, "{body}");
    assert_eq!(body["ticket"], ticket);
    assert_eq!(
        body["override"]["start"],
        json!({"unit": "pips", "value": 30.0})
    );
    assert!(body["locked_channel"].is_null());
    let (s, body) = h.get(&format!("/positions/{ticket}/trailing")).await;
    assert_eq!(
        (s, body["override"]["distance_pips"].as_f64()),
        (200, Some(20.0))
    );
    let (s, body) = h
        .put(
            "/positions/999999/trailing",
            json!({"enabled": true, "distance_pips": 20.0}),
        )
        .await;
    assert_eq!((s, body["error"].as_str()), (400, Some("no_such_position")));

    let (s, body) = h.post("/mutate", json!({"client_mutation_id": "c1", "command": {"type": "close_position", "ticket": ticket}})).await;
    assert_eq!(s, 200, "{body}");
    assert_eq!(body["ok"], true);
    assert!(h.sim.snapshot_sync().positions.is_empty());

    let (s, deals) = h.get("/deals").await;
    assert_eq!(s, 200);
    assert_eq!(deals.as_array().unwrap().len(), 2);

    let (s, body) = h.post("/disarm", json!({})).await;
    assert_eq!(s, 200);
    assert_eq!(body["armed"], false);
    h.stop().await;
}

#[tokio::test]
async fn bars_markup_settings_drawings_labels() {
    let h = Harness::new("t2", Arc::new(Ledger::open_memory().unwrap())).await;

    let (s, bars) = h.get("/bars?symbol=xauusd&tf=M5&count=300").await;
    assert_eq!(s, 200, "{bars}");
    assert_eq!(bars.as_array().unwrap().len(), 300);
    let first = bars[0]["time"].as_i64().unwrap();
    let (s, older) = h
        .get(&format!(
            "/bars?symbol=XAUUSD&tf=M5&count=100&before={first}"
        ))
        .await;
    assert_eq!(s, 200);
    assert_eq!(older.as_array().unwrap().len(), 100);
    assert!(older[99]["time"].as_i64().unwrap() < first);
    // Any minute count is a chart frame now (M7 is built from M1), so the
    // refusal is for a unit that does not exist.
    let (s, body) = h.get("/bars?symbol=XAUUSD&tf=X7").await;
    assert_eq!(s, 400, "{body}");

    let (s, m) = h.get("/markup?symbol=XAUUSD&tf=M5&bars=300").await;
    assert_eq!(s, 200, "{m}");
    assert!(m["swings"].is_array());
    assert!(m["trend_lines"].is_array());
    assert!(m["levels"].is_array());
    assert!(m["gaps"].is_array());
    assert!(m["structure"].is_array());
    assert!(m["atr"].as_f64().unwrap() > 0.0);
    if let Some(sw) = m["swings"].as_array().and_then(|a| a.get(2)) {
        assert!(
            ["HH", "HL", "LH", "LL"].contains(&sw["label"].as_str().unwrap()),
            "{sw}"
        );
    }

    let (s, settings) = h.get("/settings").await;
    assert_eq!(s, 200);
    let mut settings = settings;
    settings["default_rules"]["breakeven"]["enabled"] = json!(true);
    settings["default_rules"]["breakeven"]["trigger"] = json!({"unit": "cash", "value": 25.0});
    let (s, saved) = h.put("/settings", settings.clone()).await;
    assert_eq!(s, 200, "{saved}");
    assert_eq!(
        saved["default_rules"]["breakeven"]["trigger"]["unit"],
        "cash"
    );
    settings["default_rules"]["layering"]["enabled"] = json!(true);
    settings["default_rules"]["layering"]["count"] = json!(0);
    let (s, body) = h.put("/settings", settings).await;
    assert_eq!(s, 400, "{body}");

    let (s, d) = h
        .put("/drawings", json!({"id": "", "symbol": "xauusd", "kind": "trend_line", "points": [[1700000000, 2000.0], [1700003600, 2010.0]], "props": {"color": "#fff"}}))
        .await;
    assert_eq!(s, 200, "{d}");
    let id = d["id"].as_str().unwrap().to_string();
    assert!(!id.is_empty());
    let (_, list) = h.get("/drawings?symbol=XAUUSD").await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["symbol"], "XAUUSD");
    let r = h
        .req(reqwest::Method::DELETE, &format!("/drawings/{id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 200);
    let (_, list) = h.get("/drawings?symbol=XAUUSD").await;
    assert!(list.as_array().unwrap().is_empty());

    let (s, l) = h.post("/labels", json!({"symbol": "XAUUSD", "timeframe": "M5", "kind": "manual", "features": [3.0, 0.0, 0.5, 0.9, 0.0, 1.0], "positive": true})).await;
    assert_eq!(s, 200, "{l}");
    assert!(l["created_ms"].as_i64().unwrap() > 0);
    let (_, labels) = h.get("/labels?symbol=XAUUSD").await;
    assert_eq!(labels.as_array().unwrap().len(), 1);
    let (s, r) = h.post("/ranker/train", json!({})).await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(r["weights"].as_array().unwrap().len(), 6);
    h.stop().await;
}

#[tokio::test]
async fn markup_excludes_forming_bar_and_cache_respects_requested_window() {
    use talyon_core::candles::{Timeframe, bucket};
    use talyon_core::engine::Engine;
    use talyon_core::markup;
    use talyon_core::model::{Bar, SymbolSpec};
    let boundary = bucket(now_ms() / 1000, Timeframe::H1);
    let bars: Vec<_> = (0..100)
        .map(|i| {
            let close = 2000. + (i as f64 / 3.).sin() * 10.;
            Bar {
                time: boundary - (100 - i) * 3600,
                open: close,
                high: close + 1.,
                low: close - 1.,
                close,
                volume: 1.,
            }
        })
        .collect();
    let store = Arc::new(BarStore::open_memory().unwrap());
    store.upsert("XAUUSD", Timeframe::H1, &bars).unwrap();
    store
        .upsert(
            "XAUUSD",
            Timeframe::H1,
            &[Bar {
                time: boundary,
                open: 5000.,
                high: 6000.,
                low: 5000.,
                close: 6000.,
                volume: 1.,
            }],
        )
        .unwrap();
    let settings = Settings::default();
    let engine = Engine::new(
        "markup-test",
        settings.clone(),
        Arc::new(Ledger::open_memory().unwrap()),
        store,
        Arc::new(SimTransport::new(100.)),
    );
    for count in [50, 100, 50] {
        let mut actual = engine.markup("XAUUSD", Timeframe::H1, count).await.unwrap();
        // The day/week/month levels come from the D1 candles, not these H1 bars.
        assert!(
            !actual.periods.is_empty(),
            "day/week/month levels from the broker's D1"
        );
        actual.periods.clear();
        let expected = markup::compute(
            "XAUUSD",
            "H1",
            &bars[100 - count..],
            &SymbolSpec::xauusd(),
            &settings.markup,
            &engine.ranker(),
        );
        assert_eq!(
            actual, expected,
            "forming bar or wrong cached window for {count}"
        );
    }
    let mut changed = settings;
    changed.markup.max_levels = 0;
    engine.update_settings(changed).unwrap();
    assert!(
        engine
            .markup("XAUUSD", Timeframe::H1, 50)
            .await
            .unwrap()
            .levels
            .is_empty()
    );
}

#[tokio::test]
async fn events_stream_delivers_ticks_and_lease_is_exclusive() {
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let a = Harness::new("phone", ledger.clone()).await;
    let (s, _) = a.post("/arm", arm_ack()).await;
    assert_eq!(s, 200);

    // A second engine on the same ledger cannot arm while the first holds the lease.
    let b = Harness::new("vps", ledger.clone()).await;
    let (s, body) = b.post("/arm", arm_ack()).await;
    assert_eq!(s, 409, "{body}");
    assert_eq!(body["lease_held_by"], "phone");
    let (s, body) = b.post("/mutate", market("bx")).await;
    assert_eq!(s, 409, "{body}");

    // SSE: first event is a snapshot, then a tick we push.
    let resp = a.req(reqwest::Method::GET, "/events").send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let mut stream = resp.bytes_stream();
    use futures::StreamExt;
    let mut buf = String::new();
    let mut saw_snapshot = false;
    let mut saw_tick = false;
    a.sim.push_tick("XAUUSD", 2001.0, 2001.2, now_ms());
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while !(saw_snapshot && saw_tick) && tokio::time::Instant::now() < deadline {
        let chunk = tokio::time::timeout_at(deadline, stream.next()).await;
        let Ok(Some(Ok(bytes))) = chunk else { break };
        buf.push_str(&String::from_utf8_lossy(&bytes));
        if buf.contains("event: snapshot") {
            saw_snapshot = true;
        }
        if buf.contains("event: tick") && buf.contains("\"bid\":2001.0") {
            saw_tick = true;
        }
        if !saw_tick {
            a.sim.push_tick("XAUUSD", 2001.0, 2001.2, now_ms());
        }
    }
    assert!(saw_snapshot, "{buf}");
    assert!(saw_tick, "{buf}");

    // Handoff: a disarms, b can arm.
    a.post("/disarm", json!({})).await;
    let (s, body) = b.post("/arm", arm_ack()).await;
    assert_eq!(s, 200, "{body}");
    a.stop().await;
    b.stop().await;
}

/// The per-channel figures the Signals screen reads.
///
/// The app decides whether a channel keeps trading from this, so the shape is
/// a contract: the fields it reads must be there, and a channel with nothing
/// closed must come back as a real zero rather than an error or a gap.
#[tokio::test]
async fn performance_reports_per_channel_and_says_what_it_cannot_see() {
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let h = Harness::new("perf", ledger).await;

    let (code, body) = h.get("/performance").await;
    assert_eq!(code, 200, "{body}");
    assert!(body["scores"].is_array(), "scores must be a list: {body}");
    // Honesty fields: the app shows these when the numbers are incomplete, so
    // dropping them would let it claim more certainty than the data supports.
    for field in ["unmatched_deals", "duplicate_deals", "invalid_deals"] {
        assert!(body[field].is_number(), "{field} missing from {body}");
    }
    assert!(
        body["coverage"].as_str().is_some_and(|s| !s.is_empty()),
        "the report must state what it does not measure: {body}"
    );

    // The window is the owner's choice and must not be silently ignored, nor
    // allowed to ask the broker for ten years of deals.
    let (code, _) = h.get("/performance?days=7").await;
    assert_eq!(code, 200);
    let (code, _) = h.get("/performance?days=99999").await;
    assert_eq!(code, 200, "an absurd window is clamped, not refused");
    let (code, _) = h.get("/performance?days=nonsense").await;
    assert_eq!(code, 200, "an unreadable window falls back to the default");

    h.stop().await;
}

/// A channel that has been dropped from auto must be able to say so. The app
/// shows this; without it a silent downgrade looks like a bug.
#[tokio::test]
async fn standings_explain_why_a_channel_is_not_on_auto() {
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let h = Harness::new("standings", ledger).await;

    let (code, body) = h.get("/standings").await;
    assert_eq!(code, 200, "{body}");
    assert!(
        body["channels"].is_array(),
        "channels must be a list: {body}"
    );
    assert!(
        body["policy_enabled"].is_boolean(),
        "the app has to know whether the cull is even on: {body}"
    );
}

struct FixtureFeed(Result<Vec<Value>, String>);

#[async_trait::async_trait]
impl talyon_core::calendar_feed::Fetch for FixtureFeed {
    async fn fetch(&self) -> Result<Vec<Value>, String> {
        self.0.clone()
    }
}

/// `/calendar` from the engine's own fetch: the fields the app reads, the
/// importance spelt as it compares it, and a failure explained in words.
#[tokio::test]
async fn calendar_serves_the_engines_own_feed_and_explains_a_failure() {
    let h = Harness::new("calendar", Arc::new(Ledger::open_memory().unwrap())).await;
    let engine = h.handle.as_ref().unwrap().engine.clone();

    // Nothing fetched and fetching off: not ok, and a reason.
    let (s, body) = h.get("/calendar").await;
    assert_eq!(s, 200);
    assert_eq!(body["ok"], false, "{body}");
    assert_eq!(body["events"], json!([]));
    assert!(
        body["note"].as_str().is_some_and(|n| !n.is_empty()),
        "{body}"
    );

    // 2026-09-30 12:00 UTC, the fixture's week.
    let when = 1_790_769_600_000;
    let rows = talyon_core::calendar_feed::parse_body(
        "application/json",
        include_bytes!("fixtures/ff_calendar_thisweek.json"),
    )
    .unwrap();
    let r = engine.news.refresh(&FixtureFeed(Ok(rows)), when, 0.0).await;
    assert!(
        matches!(r, talyon_core::calendar_feed::Refresh::Updated { .. }),
        "{r:?}"
    );
    let (_, body) = h.get("/calendar").await;
    assert_eq!(body["ok"], true, "{body}");
    assert_eq!(body["source"], "feed");
    assert_eq!(body["refresh_failed"], false);
    assert!(body["age_secs"].as_i64().is_some());
    let events = body["events"].as_array().unwrap();
    let pce = events
        .iter()
        .find(|e| e["name"] == "Core PCE Price Index m/m")
        .expect("today's red-folder release");
    assert_eq!(pce["importance"], "high");
    assert_eq!(pce["currency"], "USD");
    assert_eq!(pce["timestamp"], 1_790_771_400.0);
    assert_eq!(pce["forecast"], 0.3);
    for key in [
        "seconds_away",
        "released",
        "previous",
        "actual",
        "surprise",
        "expected_change",
    ] {
        assert!(pce.get(key).is_some(), "{key} missing: {pce}");
    }

    // A later failure keeps the week and says so.
    let r = engine
        .news
        .refresh(
            &FixtureFeed(Err("timed out".into())),
            when + 31 * 60_000,
            0.0,
        )
        .await;
    assert!(matches!(r, talyon_core::calendar_feed::Refresh::Failed(_)));
    let (_, body) = h.get("/calendar").await;
    assert_eq!(body["ok"], true);
    assert_eq!(body["refresh_failed"], true);
    assert_eq!(body["error"], "timed out");
    assert!(
        body["note"]
            .as_str()
            .unwrap()
            .starts_with("Could not refresh news (timed out)"),
        "{body}"
    );
    assert!(!body["events"].as_array().unwrap().is_empty());
    h.stop().await;
}

/// A phone updating from an app that kept the fixed rules: the engine moves them into
/// the rulebook when it starts, they are past their free day (taking one off waits),
/// and they still refuse a trade of your own that breaks one, with the reason.
#[tokio::test]
async fn old_fixed_rules_come_into_the_rulebook_and_still_stop_the_trade() {
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    ledger.kv_set("non_negotiables", r#"{"rules":{"daily_loss_pct":3.0,"max_trades_per_day":1,"require_stop":true},"pending":null}"#).unwrap();
    let h = Harness::new("t-nn", ledger).await;
    let (s, book) = h.get("/rulebook").await;
    assert_eq!(s, 200, "{book}");
    let texts: Vec<&str> = book["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts.len(), 3, "{book}");
    assert!(texts.contains(&"Every trade carries a stop"), "{texts:?}");
    assert_eq!(
        h.get("/non-negotiables").await.0,
        404,
        "the old routes are gone"
    );

    // A whole-settings save from any screen leaves them alone.
    let (_, settings) = h.get("/settings").await;
    assert_eq!(h.put("/settings", settings).await.0, 200);
    assert_eq!(
        h.get("/rulebook").await.1["rules"].as_array().map(Vec::len),
        Some(3)
    );

    // They were in force before: taking one off waits 24 hours.
    let id = book["rules"][0]["rule"]["id"].as_str().unwrap().to_string();
    let (s, after) = h
        .req(reqwest::Method::DELETE, &format!("/rulebook/rules/{id}"))
        .send()
        .await
        .map(|r| (r.status().as_u16(), ()))
        .unwrap();
    assert_eq!(s, 200, "{after:?}");
    let book = h.get("/rulebook").await.1;
    assert_eq!(
        (
            book["rules"].as_array().map(Vec::len),
            book["pending"].as_array().map(Vec::len)
        ),
        (Some(3), Some(1)),
        "{book}"
    );
    let (s, _) = h
        .req(reqwest::Method::DELETE, &format!("/rulebook/pending/{id}"))
        .send()
        .await
        .map(|r| (r.status().as_u16(), ()))
        .unwrap();
    assert_eq!(s, 200);
    assert_eq!(
        h.get("/rulebook").await.1["pending"]
            .as_array()
            .map(Vec::len),
        Some(0),
        "the removal is called off"
    );

    assert_eq!(h.post("/arm", arm_ack()).await.0, 200);
    // A limit order with no stop is refused by the rule too, in the rule's own words.
    let (s, body) = h.post("/one-click", limit_without_stop("nn0")).await;
    assert_ne!(s, 200, "{body}");
    assert!(body.to_string().contains("has no stop"), "{body}");
    // One-click is the only way a trade with no stop gets past the risk check; the rule still refuses it.
    let mut no_stop = market("nn1");
    no_stop["command"]["sl"] = json!(0.0);
    let (s, body) = h.post("/one-click", no_stop).await;
    assert_ne!(s, 200, "{body}");
    assert!(body.to_string().contains("has no stop"), "{body}");
    let (s, body) = h.post("/mutate", market("nn2")).await;
    assert_eq!(s, 200, "{body}");
    assert_eq!(body["ok"], true);
    // One trade a day: the second of your own is refused.
    let (s, body) = h.post("/mutate", market("nn3")).await;
    assert_ne!(s, 200, "{body}");
    assert!(body.to_string().contains("your limit is 1"), "{body}");
    h.stop().await;
}

fn limit_without_stop(id: &str) -> Value {
    let mut order = market(id);
    let symbol = order["command"]["symbol"].clone();
    let volume = order["command"]["volume"].clone();
    order["command"] = json!({"type": "pending", "symbol": symbol, "kind": "buy_limit", "price": 1.0,
        "volume": volume, "sl": 0.0, "tp": 0.0, "comment": "chart"});
    order
}

/// With no rule of the owner's asking for a stop, one is not asked for: an order placed by
/// hand goes through without it, a stop-limit too. A stop on the wrong side still does not.
#[tokio::test]
async fn a_limit_order_needs_a_stop_only_when_the_owner_made_it_a_rule() {
    let h = Harness::new("t-nostop", Arc::new(Ledger::open_memory().unwrap())).await;
    assert_eq!(h.post("/arm", arm_ack()).await.0, 200);
    let (s, body) = h.post("/one-click", limit_without_stop("ns1")).await;
    assert_eq!((s, &body["ok"]), (200, &json!(true)), "{body}");
    // It goes in with the owner's own note on it.
    let orders = h.sim.snapshot_sync().orders;
    assert!(
        orders[0].comment.starts_with("chart"),
        "{}",
        orders[0].comment
    );
    assert_eq!(orders[0].sl, 0.0);
    // So does a market order, all the way to the broker.
    let mut now = market("ns0");
    now["command"]["sl"] = json!(0.0);
    let (s, body) = h.post("/one-click", now).await;
    assert_eq!((s, &body["ok"]), (200, &json!(true)), "{body}");
    // The ordinary route, which signals and strategies use, still wants one.
    let (s, body) = h.post("/mutate", limit_without_stop("ns2")).await;
    assert_ne!(s, 200, "{body}");
    let mut wrong = limit_without_stop("ns3");
    wrong["command"]["sl"] = json!(2.0);
    assert_ne!(h.post("/one-click", wrong).await.0, 200);
    let mut stop_limit = limit_without_stop("ns4");
    stop_limit["command"]["kind"] = json!("buy_stop_limit");
    stop_limit["command"]["price"] = json!(2100.0);
    stop_limit["command"]["stop_limit"] = json!(2050.0);
    let (s, body) = h.post("/one-click", stop_limit.clone()).await;
    assert_eq!((s, &body["ok"]), (200, &json!(true)), "{body}");
    stop_limit["client_mutation_id"] = json!("ns5");
    stop_limit["command"]["sl"] = json!(2200.0);
    assert_ne!(h.post("/one-click", stop_limit.clone()).await.0, 200);
    // Signals and strategies still need one.
    stop_limit["client_mutation_id"] = json!("ns6");
    stop_limit["command"]["sl"] = json!(0.0);
    assert_ne!(h.post("/mutate", stop_limit).await.0, 200);
    h.stop().await;
}

/// A rule with steps: the reader asks which day "again" means, the confirmed rule is
/// one rule with its links and today's progress, and an old-style rule has neither.
#[tokio::test]
async fn a_rulebook_rule_with_steps_reads_saves_and_shows_its_progress() {
    let h = Harness::new("t-chain", Arc::new(Ledger::open_memory().unwrap())).await;
    let say = "After 2 losses in a row pause for 30 minutes, and if I lose again stop for the day, then close what is open.";

    // A plain rule: no steps, one link, no progress.
    let (s, step) = h
        .post(
            "/rulebook/clarify",
            json!({"sentence": "never risk more than 1% a trade"}),
        )
        .await;
    assert_eq!((s, step["step"].as_str()), (200, Some("confirm")), "{step}");
    assert!(
        step["rule"].get("then").is_none(),
        "an old phone never sees an empty list: {step}"
    );
    let (s, book) = h.post("/rulebook/rules", step["rule"].clone()).await;
    assert_eq!(s, 200, "{book}");
    assert_eq!(
        book["rules"][0]["links"].as_array().map(Vec::len),
        Some(1),
        "{book}"
    );
    assert_eq!(book["rules"][0]["progress"], Value::Null);

    // Never guessed: which day does "again" mean?
    let (s, step) = h.post("/rulebook/clarify", json!({"sentence": say})).await;
    assert_eq!(s, 200);
    assert_eq!(step["step"], "ask_same_day", "{step}");
    assert_eq!(step["options"][0]["same_day"], true);
    let (_, step) = h
        .post(
            "/rulebook/clarify",
            json!({"sentence": say, "answers": {"same_day": true}}),
        )
        .await;
    assert_eq!(step["step"], "confirm", "{step}");
    assert_eq!(
        step["rule"]["then"].as_array().map(Vec::len),
        Some(2),
        "{step}"
    );
    assert_eq!(
        step["read_back"],
        "Pause trading for 30 min after 2 losses in a row. Then, 1 more loss today: stop all trading for the day. Then: close all trades"
    );

    let (s, book) = h.post("/rulebook/rules", step["rule"].clone()).await;
    assert_eq!(s, 200, "{book}");
    let chain = book["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rule"]["then"].is_array())
        .cloned()
        .expect("the chain is saved");
    assert_eq!(
        chain["links"],
        json!([
            "Pause trading for 30 min after 2 losses in a row",
            "1 more loss today: stop all trading for the day",
            "Straight after: close all trades",
        ])
    );
    assert_eq!(chain["progress"]["fired"], 0);
    let resets = chain["progress"]["resets_ms"].as_i64().unwrap();
    assert_eq!(
        resets % 86_400_000,
        0,
        "starts over at the next trading day"
    );
    assert!(resets > now_ms());

    // The whole chain is one rule: changed in its first day, it applies at once.
    let id = chain["rule"]["id"].as_str().unwrap().to_string();
    let mut shorter = chain["rule"].clone();
    shorter["then"].as_array_mut().unwrap().pop();
    let (s, book) = h.put(&format!("/rulebook/rules/{id}"), shorter).await;
    assert_eq!(s, 200, "{book}");
    let now = book["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rule"]["id"] == id.as_str())
        .cloned()
        .unwrap();
    assert_eq!(now["links"].as_array().map(Vec::len), Some(2), "{book}");
    assert_eq!(book["pending"], json!([]));

    // A step that can never happen is refused with a reason.
    let mut bad = chain["rule"].clone();
    bad["then"] = json!([{"after": {"metric": "losses_day", "op": "max", "value": 1.0}, "action": {"pause_minutes": 10}}]);
    bad["id"] = json!("");
    bad["action"] = json!("stop_for_day");
    let (s, body) = h.post("/rulebook/rules", bad).await;
    assert_ne!(s, 200, "{body}");
    assert!(
        body.to_string()
            .contains("trading has already stopped for the day"),
        "{body}"
    );
    h.stop().await;
}

/// The same rules on two devices: a rule keeps its age, and a wait already begun on the
/// other one goes on here instead of starting again.
#[tokio::test]
async fn a_rule_and_its_wait_come_over_from_another_device() {
    let h = Harness::new("t-synced-rules", Arc::new(Ledger::open_memory().unwrap())).await;
    const HOUR: i64 = 3_600_000;
    let (_, step) = h
        .post(
            "/rulebook/clarify",
            json!({"sentence": "never risk more than 1% a trade"}),
        )
        .await;
    let since = now_ms() - 60 * HOUR;
    let mut rule = step["rule"].clone();
    rule["id"] = json!("rabc123");
    rule["since_ms"] = json!(since);
    let (s, book) = h.post("/rulebook/synced/rules", rule).await;
    assert_eq!(s, 200, "{book}");
    assert_eq!(book["rules"][0]["rule"]["since_ms"], since, "{book}");

    let asked = now_ms() - 20 * HOUR;
    let change = json!({"id": "rabc123", "to": null, "requested_ms": asked, "effective_ms": asked + 24 * HOUR});
    let (s, book) = h.post("/rulebook/synced/changes", change).await;
    assert_eq!(s, 200, "{book}");
    assert_eq!(book["rules"].as_array().map(Vec::len), Some(1), "{book}");
    assert_eq!(
        book["pending"][0]["effective_ms"],
        asked + 24 * HOUR,
        "{book}"
    );

    // One whose wait is over applies at once.
    let asked = now_ms() - 25 * HOUR;
    let change = json!({"id": "rabc123", "to": null, "requested_ms": asked, "effective_ms": asked + 24 * HOUR});
    let (s, book) = h.post("/rulebook/synced/changes", change).await;
    assert_eq!(s, 200, "{book}");
    assert_eq!(book["rules"], json!([]), "{book}");
    assert_eq!(book["pending"], json!([]), "{book}");
    h.stop().await;
}

/// Take-partial points: set on an open trade, refused when on the wrong side,
/// and taken by the engine itself when the price reaches the point.
#[tokio::test]
async fn a_limit_orders_partial_points_apply_once_it_fills() {
    let h = Harness::new("t-order-partials", Arc::new(Ledger::open_memory().unwrap())).await;
    assert_eq!(h.post("/arm", arm_ack()).await.0, 200);
    h.sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let order = json!({"client_mutation_id": "lim1", "command": {"type": "pending", "symbol": "XAUUSD", "kind": "buy_limit", "volume": 0.1, "price": 1998.0, "sl": 1990.0, "tp": 0.0, "comment": ""}, "risk_cash": 50.0});
    let (s, r) = h.post("/mutate", order).await;
    assert_eq!(s, 200, "{r}");
    let ticket = r["order"].as_i64().unwrap();
    let path = format!("/orders/{ticket}/partials");
    // A buy limit at 1998: points sit above its own price, not above today's.
    let (s, body) = h
        .put(
            &path,
            json!({"points": [{"price": 1996.0, "close_pct": 50.0}]}),
        )
        .await;
    assert_ne!(s, 200, "{body}");
    let (s, plan) = h
        .put(
            &path,
            json!({"points": [{"price": 1999.5, "close_pct": 50.0}]}),
        )
        .await;
    assert_eq!(s, 200, "{plan}");
    // It fills at 1998, then price reaches the point: half closes by itself.
    h.sim.push_tick("XAUUSD", 1997.8, 1998.0, now_ms());
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        h.sim.push_tick("XAUUSD", 1999.6, 1999.8, now_ms());
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let left = h
            .sim
            .snapshot_sync()
            .positions
            .iter()
            .find(|p| p.ticket == ticket)
            .map(|p| p.volume)
            .unwrap_or(0.0);
        if (left - 0.05).abs() < 1e-9 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the partial was not taken after the order filled; {left} lots open"
        );
    }
    h.stop().await;
}

#[tokio::test]
async fn a_partial_point_is_taken_when_price_reaches_it() {
    let h = Harness::new("t-partials", Arc::new(Ledger::open_memory().unwrap())).await;
    assert_eq!(h.post("/arm", arm_ack()).await.0, 200);
    let (s, r) = h.post("/mutate", market("p1")).await;
    assert_eq!(s, 200, "{r}");
    let ticket = r["position"].as_i64().unwrap();
    let path = format!("/positions/{ticket}/partials");
    assert_eq!(h.get(&path).await.1, Value::Null);
    // A buy near 2000: a point below the entry is not a take-profit.
    let (s, body) = h
        .put(
            &path,
            json!({"points": [{"price": 1995.0, "close_pct": 50.0}]}),
        )
        .await;
    assert_ne!(s, 200, "{body}");
    let (s, plan) = h.put(&path, json!({"points": [{"price": 2003.0, "close_pct": 50.0}], "breakeven_after_first": true})).await;
    assert_eq!(s, 200, "{plan}");
    assert_eq!(plan["points"][0]["done"], false);
    // Price reaches the point: half closes by itself.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        h.sim.push_tick("XAUUSD", 2003.5, 2003.7, now_ms());
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let left = h
            .sim
            .snapshot_sync()
            .positions
            .iter()
            .find(|p| p.ticket == ticket)
            .map(|p| p.volume)
            .unwrap_or(0.0);
        if (left - 0.05).abs() < 1e-9 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the partial was not taken; {left} lots still open"
        );
    }
    h.stop().await;
}
