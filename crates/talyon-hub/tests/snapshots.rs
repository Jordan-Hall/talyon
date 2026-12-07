//! TradingView snapshots on signals, end to end over HTTP on loopback with a
//! fake fetcher: the signal goes out first, the image follows as an update,
//! only to brands with the switch on, fetched once per link.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use serde_json::{Value, json};
use talyon_hub::hub::Hub;
use talyon_hub::push::testing::RecordingPusher;
use talyon_hub::snapshot::testing::{FakeFetcher, ok, png};
use talyon_hub::snapshot::{self, SnapshotId};
use talyon_hub::store;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const INGEST: &str = "ingest-token-for-tests-0123456789";
const CH: i64 = -1000000000001;
const JT: &str = "talyon";
const TMT: &str = "tmt";
const SNAP: &str = "AbCd1234";

fn call_with_chart() -> String {
    format!("XAUUSD BUY 4390\nSL 4380\nTP 4400\nhttps://www.tradingview.com/x/{SNAP}/")
}

struct T {
    hub: Arc<Hub>,
    base: String,
    http: reqwest::Client,
    pushes: Arc<RecordingPusher>,
    fetcher: Arc<FakeFetcher>,
}

async fn start(fetcher: FakeFetcher) -> T {
    let pushes = Arc::new(RecordingPusher::default());
    let fetcher = Arc::new(fetcher);
    let hub = talyon_hub::for_tests_with_fetcher(pushes.clone(), INGEST, fetcher.clone());
    {
        let c = hub.db.lock().unwrap();
        store::create_tenant(&c, TMT, "Partner Brand", "#3366FF").unwrap();
        store::put_channel(
            &c,
            &store::Channel {
                id: CH,
                name: "Source VIP".into(),
                default_symbol: "XAUUSD".into(),
                dialect: json!({}),
                enabled: true,
            },
        )
        .unwrap();
        store::offer(&c, JT, CH, "grant", "").unwrap();
        store::offer(&c, TMT, CH, "grant", "").unwrap();
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app =
        talyon_hub::api::router(hub.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    T {
        hub,
        base: format!("http://{addr}"),
        http: reqwest::Client::new(),
        pushes,
        fetcher,
    }
}

impl T {
    async fn call(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (u16, Value) {
        let mut req = self
            .http
            .request(method.parse().unwrap(), format!("{}{path}", self.base));
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.unwrap();
        let status = resp.status().as_u16();
        (status, resp.json().await.unwrap_or(Value::Null))
    }

    /// A brand admin: receives every channel offered to the brand.
    async fn user(&self, tenant: &str, email: &str, role: &str) -> String {
        let hash = talyon_hub::auth::hash_password("password-1234").unwrap();
        store::create_user(&self.hub.db.lock().unwrap(), tenant, email, "", &hash, role).unwrap();
        let (s, b) = self
            .call(
                "POST",
                "/v1/auth/login",
                None,
                Some(json!({"tenant": tenant, "email": email, "password": "password-1234"})),
            )
            .await;
        assert_eq!(s, 200, "{b}");
        b["access_token"].as_str().unwrap().into()
    }

    async fn ingest(&self, message_id: i64, text: &str, edited: bool) -> Value {
        let (s, b) = self
            .call("POST", "/signals/inbound", Some(INGEST), Some(json!({
                "channel_id": CH, "channel": "Source VIP", "message_id": message_id, "edited": edited,
                "at_ms": 1_700_000_000_000i64, "text": text, "reply_to": null, "voice": false})))
            .await;
        assert_eq!(s, 200, "{b}");
        b
    }

    async fn ws(&self, token: &str) -> Ws {
        let mut req = format!("{}/v1/stream", self.base.replace("http", "ws"))
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("authorization", format!("Bearer {token}").parse().unwrap());
        let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        let mut ws = Ws(ws);
        assert_eq!(
            ws.next_json(Duration::from_secs(5)).await.unwrap()["type"],
            "hello"
        );
        ws
    }

    async fn image(&self, event: i64, token: Option<&str>) -> (u16, String, Vec<u8>) {
        let mut req = self
            .http
            .get(format!("{}/v1/signals/{event}/image", self.base));
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        let r = req.send().await.unwrap();
        let kind = r
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        (r.status().as_u16(), kind, r.bytes().await.unwrap().to_vec())
    }

    async fn pushes_settled(&self, n: usize) -> Vec<(i64, talyon_hub::push::PushNote)> {
        for _ in 0..100 {
            if self.pushes.pushed.lock().unwrap().len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.pushes.pushed.lock().unwrap().clone()
    }

    async fn cached(&self) -> Option<snapshot::Cached> {
        let id = SnapshotId::parse(SNAP).unwrap();
        for _ in 0..100 {
            if let Some(c) = snapshot::cached(&self.hub.db.lock().unwrap(), &id).unwrap() {
                return Some(c);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        None
    }
}

struct Ws(
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
);

impl Ws {
    async fn next_json(&mut self, wait: Duration) -> Option<Value> {
        loop {
            match tokio::time::timeout(wait, self.0.next()).await {
                Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Text(t)))) => {
                    let v: Value = serde_json::from_str(&t).unwrap();
                    if v["type"] != "ping" {
                        return Some(v);
                    }
                }
                Ok(Some(Ok(_))) => continue,
                _ => return None,
            }
        }
    }
}

const SUB: &str =
    "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";

#[tokio::test]
async fn the_signal_goes_out_first_and_its_snapshot_follows_to_brands_that_show_them() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let image_url = SnapshotId::parse(SNAP).unwrap().image_url();
    let t =
        start(FakeFetcher::with(&[(&image_url, ok("image/png", png()))]).gated(gate.clone())).await;
    let owner = t.user(JT, "owner@jt.io", "owner").await;
    let online = t.user(JT, "admin@jt.io", "admin").await;
    let offline = t.user(JT, "staff@jt.io", "admin").await;
    let other_brand = t.user(TMT, "admin@tmt.io", "admin").await;
    assert_eq!(
        t.call("POST", "/v1/devices", Some(&offline), Some(json!({"kind": "webpush", "endpoint": "https://push.example.com/up/1", "p256dh": SUB, "auth": "BTBZMqHH6r4Tts7J_aSIgg"}))).await.0,
        200
    );

    // Off by default; the owner turns it on for Talyon only.
    let (_, me) = t.call("GET", "/v1/me", Some(&online), None).await;
    assert_eq!(me["tenant"]["tradingview_snapshots"], false);
    let (s, b) = t
        .call(
            "PATCH",
            "/v1/admin/branding",
            Some(&owner),
            Some(json!({"tradingview_snapshots": true})),
        )
        .await;
    assert_eq!(
        (s, &b["tenant"]["tradingview_snapshots"]),
        (200, &json!(true)),
        "{b}"
    );
    assert_eq!(
        t.call(
            "PATCH",
            "/v1/admin/branding",
            Some(&other_brand),
            Some(json!({"tradingview_snapshots": "yes"}))
        )
        .await
        .0,
        422
    );

    let mut ws = t.ws(&online).await;
    let mut ws_tmt = t.ws(&other_brand).await;

    // The fetch is held: ingest still answers, and the signal is delivered and pushed.
    let r = tokio::time::timeout(
        Duration::from_secs(5),
        t.ingest(10, &call_with_chart(), false),
    )
    .await
    .expect("ingest does not wait on the fetch");
    assert_eq!(
        (
            r["outcome"].as_str(),
            r["delivered"].as_u64(),
            r["pushed"].as_u64()
        ),
        (Some("queued"), Some(2), Some(1)),
        "{r}"
    );
    let event_id = r["event_id"].as_i64().unwrap();
    let got = ws.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (got["type"].as_str(), got["id"].as_i64()),
        (Some("signal"), Some(event_id))
    );
    assert!(got.get("image_url").is_none(), "not fetched yet: {got}");
    assert!(
        ws_tmt
            .next_json(Duration::from_secs(5))
            .await
            .unwrap()
            .get("image_url")
            .is_none()
    );
    let first_push = t.pushes_settled(1).await;
    assert_eq!(
        (
            first_push[0].1.kind.as_str(),
            first_push[0].1.image_url.as_deref()
        ),
        ("call", None)
    );
    assert_eq!(
        t.image(event_id, Some(&online)).await.0,
        404,
        "nothing to serve yet"
    );

    // Released: the image follows as an update frame and a replacing push.
    gate.notify_one();
    let upd = ws
        .next_json(Duration::from_secs(5))
        .await
        .expect("the image update");
    let path = format!("/v1/signals/{event_id}/image");
    assert_eq!(
        upd,
        json!({"type": "signal_image", "event_id": event_id, "channel_id": CH, "image_url": path})
    );
    assert!(
        ws_tmt.next_json(Duration::from_millis(400)).await.is_none(),
        "TMT has the switch off"
    );
    let pushes = t.pushes_settled(2).await;
    assert_eq!(pushes.len(), 2, "{pushes:?}");
    assert_eq!(
        (
            pushes[1].1.kind.as_str(),
            pushes[1].1.event_id,
            pushes[1].1.image_url.as_deref()
        ),
        ("signal_image", event_id, Some(path.as_str()))
    );
    assert!(pushes[1].1.body.starts_with("BUY XAUUSD"));

    // Served to the brand's members; not to another brand, nor without a sign-in.
    let (s, kind, bytes) = t.image(event_id, Some(&online)).await;
    assert_eq!((s, kind.as_str(), bytes), (200, "image/png", png()));
    assert_eq!(t.image(event_id, Some(&other_brand)).await.0, 404);
    assert_eq!(t.image(event_id, None).await.0, 401);
    assert_eq!(t.image(event_id + 100, Some(&online)).await.0, 404);

    // The API's list carries it for Talyon and not for TMT.
    let (_, sig) = t
        .call("GET", "/v1/signals?since=0", Some(&online), None)
        .await;
    assert_eq!(sig["events"][0]["image_url"], json!(path));
    let (_, sig) = t
        .call("GET", "/v1/signals?since=0", Some(&other_brand), None)
        .await;
    assert!(sig["events"][0].get("image_url").is_none(), "{sig}");

    // The same link again (an edit, a repost): the image comes with the
    // signal, and TradingView is not asked a second time.
    let r = t
        .ingest(
            10,
            &format!("{}\nmoved SL", call_with_chart().replace("4380", "4375")),
            true,
        )
        .await;
    let got = ws.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        got["image_url"],
        json!(format!("/v1/signals/{}/image", r["event_id"]))
    );
    assert_eq!(
        t.fetcher.calls(),
        vec![image_url.clone()],
        "one fetch per link"
    );
    let pushes = t.pushes_settled(3).await;
    assert_eq!(
        pushes[2].1.image_url.as_deref(),
        Some(format!("/v1/signals/{}/image", r["event_id"]).as_str())
    );

    // Switched off: the image is no longer shown or served.
    t.call(
        "PATCH",
        "/v1/admin/branding",
        Some(&owner),
        Some(json!({"tradingview_snapshots": false})),
    )
    .await;
    assert_eq!(t.image(event_id, Some(&online)).await.0, 404);
    let (_, sig) = t
        .call("GET", "/v1/signals?since=0", Some(&online), None)
        .await;
    assert!(
        sig["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e.get("image_url").is_none()),
        "{sig}"
    );
}

#[tokio::test]
async fn nothing_is_fetched_for_brands_with_the_switch_off() {
    let t = start(FakeFetcher::default()).await;
    let admin = t.user(JT, "admin@jt.io", "admin").await;
    let mut ws = t.ws(&admin).await;
    t.ingest(1, &call_with_chart(), false).await;
    assert!(
        ws.next_json(Duration::from_secs(5))
            .await
            .unwrap()
            .get("image_url")
            .is_none()
    );
    assert!(ws.next_json(Duration::from_millis(300)).await.is_none());
    assert!(t.fetcher.calls().is_empty(), "the switch is off everywhere");
}

#[tokio::test]
async fn a_failed_snapshot_is_remembered_and_not_asked_for_again() {
    // Every URL answers 404.
    let t = start(FakeFetcher::default()).await;
    let owner = t.user(JT, "owner@jt.io", "owner").await;
    t.call(
        "PATCH",
        "/v1/admin/branding",
        Some(&owner),
        Some(json!({"tradingview_snapshots": true})),
    )
    .await;
    let mut ws = t.ws(&owner).await;
    t.ingest(1, &call_with_chart(), false).await;
    assert_eq!(t.cached().await, Some(snapshot::Cached::Failed));
    let id = SnapshotId::parse(SNAP).unwrap();
    assert_eq!(
        t.fetcher.calls(),
        vec![id.image_url(), id.page_url()],
        "the image, then its page; nothing else"
    );
    assert_eq!(
        ws.next_json(Duration::from_secs(5)).await.unwrap()["type"],
        "signal"
    );
    assert!(
        ws.next_json(Duration::from_millis(300)).await.is_none(),
        "no image update for a failure"
    );
    t.ingest(2, &call_with_chart().replace("4390", "4391"), false)
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        t.fetcher.calls().len(),
        2,
        "one fetch per link, even when it failed"
    );
}
