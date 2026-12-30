//! The hub end to end over HTTP on loopback: auth, accounts, entitlement,
//! fan-out over a real WebSocket, push for the offline, profiles, CSV import,
//! and tenant isolation.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use serde_json::{Value, json};
use talyon_hub::hub::Hub;
use talyon_hub::push::testing::RecordingPusher;
use talyon_hub::storage::q;
use talyon_hub::store;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const INGEST: &str = "ingest-token-for-tests-0123456789";
const CH: i64 = -1000000000001;
const CALL: &str = "XAUUSD BUY 4390\nSL 4380\nTP 4400";
const JT: &str = "talyon";
const TMT: &str = "tmt";

#[tokio::test]
async fn telegram_configuration_requires_exact_reviews_and_retains_tombstones() {
    let t = start().await;
    let platform = t.platform().await;
    let (_, customer) = t.user(JT, "telegram-member@test.invalid", "customer").await;
    let path = "/v1/admin/telegram";
    let preserve = json!({"token_action":"preserve","groups":[]});
    let (_, empty) = t.call("GET", path, Some(&platform), None).await;
    assert_eq!(empty, json!({"username":null,"groups":[],"version":"0"}));
    assert_eq!(t.call("GET", path, Some(&customer), None).await.0, 403);
    assert_eq!(
        t.call("PUT", path, Some(&platform), Some(preserve.clone()))
            .await
            .0,
        400
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("{path}?expected_version=00"),
            Some(&platform),
            Some(preserve.clone())
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("{path}?expected_version=0"),
            Some(&platform),
            Some(preserve.clone())
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call("GET", path, Some(&platform), None).await.1["version"],
        "0",
        "refused preservation must roll back its revision"
    );
    let clear = json!({"token_action":"clear","groups":[]});
    let (status, cleared) = t
        .call(
            "PUT",
            &format!("{path}?expected_version=0"),
            Some(&platform),
            Some(clear.clone()),
        )
        .await;
    assert_eq!(status, 200, "{cleared}");
    let first = cleared["version"].as_str().unwrap().parse::<i64>().unwrap();
    assert!(first > 0);
    let group =
        json!({"chat_id":"-100123","title":"Signals","invite_link":"https://t.me/+fixture"});
    for (status, body) in [
        (
            422,
            json!({"token_action":"preserve","groups":[],"bot_token":null}),
        ),
        (422, json!({"token_action":"clear"})),
        (
            400,
            json!({"token_action":"preserve","groups":[],"bot_token":"must-not-be-read"}),
        ),
        (400, json!({"token_action":"change","groups":[]})),
        (
            400,
            json!({"token_action":"change","bot_token":"private token","groups":[]}),
        ),
        (
            400,
            json!({"token_action":"clear","groups":[group.clone()]}),
        ),
        (
            400,
            json!({"token_action":"preserve","groups":[group.clone(),group.clone()]}),
        ),
        (
            400,
            json!({"token_action":"preserve","groups":[{"chat_id":"-0","title":"Signals","invite_link":""}]}),
        ),
        (
            400,
            json!({"token_action":"preserve","groups":[{"chat_id":"-100123","title":"x".repeat(201),"invite_link":""}]}),
        ),
        (
            400,
            json!({"token_action":"preserve","groups":[{"chat_id":"-100123","title":"Signals","invite_link":"https://t.me@other.invalid/+fixture"}]}),
        ),
    ] {
        assert_eq!(
            t.call(
                "PUT",
                &format!("{path}?expected_version={first}"),
                Some(&platform),
                Some(body)
            )
            .await
            .0,
            status
        );
    }
    assert_eq!(
        t.call("GET", path, Some(&platform), None).await.1,
        cleared,
        "invalid input must not advance the durable revision or change the catalogue"
    );
    // A stale token replacement must be refused before any Telegram network call.
    assert_eq!(
        t.call(
            "PUT",
            &format!("{path}?expected_version=0"),
            Some(&platform),
            Some(json!({"token_action":"change","bot_token":"secret-test-token","groups":[]}))
        )
        .await
        .0,
        409
    );
    let second = {
        let mut c = t.hub.db.lock().unwrap();
        let tx = c.transaction().unwrap();
        talyon_hub::telegram::set_bot(
            &tx,
            &t.hub.profile_key,
            JT,
            "private-token",
            "fixture_bot",
            &[talyon_hub::telegram::Group {
                chat_id: i64::MIN,
                title: "Signals".into(),
                invite_link: "https://t.me/+fixture".into(),
            }],
        )
        .unwrap();
        let next = talyon_hub::telegram::advance_bot_version(&tx, JT, first)
            .unwrap()
            .unwrap();
        tx.commit().unwrap();
        next
    };
    let (_, configured) = t.call("GET", path, Some(&platform), None).await;
    assert_eq!(configured["version"], second.to_string());
    assert_eq!(configured["groups"][0]["chat_id"], i64::MIN.to_string());
    assert!(!configured.to_string().contains("private-token"));
    assert_eq!(
        t.call(
            "PUT",
            &format!("{path}?expected_version={first}"),
            Some(&platform),
            Some(clear.clone())
        )
        .await
        .0,
        409
    );
    let (status, changed) = t.call("PUT", &format!("{path}?expected_version={second}"), Some(&platform), Some(json!({"token_action":"preserve","groups":[{"chat_id":"-100123","title":"Updated","invite_link":"https://t.me/+updated"}]}))).await;
    assert_eq!(status, 200, "{changed}");
    let third = changed["version"].as_str().unwrap().parse::<i64>().unwrap();
    assert!(third > second);
    assert_eq!(
        talyon_hub::telegram::bot(&t.hub.db.lock().unwrap(), &t.hub.profile_key, JT)
            .unwrap()
            .unwrap()
            .token,
        "private-token"
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("{path}?expected_version={second}"),
            Some(&platform),
            Some(preserve)
        )
        .await
        .0,
        409
    );
    let (status, cleared) = t
        .call(
            "PUT",
            &format!("{path}?expected_version={third}"),
            Some(&platform),
            Some(clear.clone()),
        )
        .await;
    assert_eq!(status, 200);
    let fourth = cleared["version"].as_str().unwrap().parse::<i64>().unwrap();
    assert!(fourth > third);
    assert_eq!(cleared["username"], Value::Null);
    assert_eq!(cleared["groups"], json!([]));
    assert!(
        talyon_hub::telegram::bot(&t.hub.db.lock().unwrap(), &t.hub.profile_key, JT)
            .unwrap()
            .is_none()
    );
    {
        let mut c = t.hub.db.lock().unwrap();
        let tx = c.transaction().unwrap();
        talyon_hub::telegram::set_bot(
            &tx,
            &t.hub.profile_key,
            JT,
            "replacement-token",
            "replacement_bot",
            &[],
        )
        .unwrap();
        assert!(
            talyon_hub::telegram::advance_bot_version(&tx, JT, fourth)
                .unwrap()
                .unwrap()
                > fourth
        );
        tx.commit().unwrap();
    }
    assert_eq!(
        t.call(
            "PUT",
            &format!("{path}?expected_version={fourth}"),
            Some(&platform),
            Some(clear)
        )
        .await
        .0,
        409
    );
    assert_eq!(
        t.call("GET", path, Some(&platform), None).await.1["username"],
        "replacement_bot"
    );
    assert_eq!(
        t.req("GET", path, Some(&platform), Some(TMT), None).await.1["version"],
        "0"
    );
}

#[tokio::test]
async fn telegram_configuration_rolls_back_groups_revision_and_audit_together() {
    let t = start().await;
    let token = t.platform().await;
    {
        let c = t.hub.db.lock().unwrap();
        talyon_hub::telegram::set_bot(
            &c,
            &t.hub.profile_key,
            JT,
            "private-token",
            "fixture_bot",
            &[],
        )
        .unwrap();
        c.execute_batch(q(
            "CREATE TRIGGER refuse_bot_audit BEFORE INSERT ON audit WHEN NEW.action='telegram.bot' BEGIN SELECT RAISE(ABORT,'test audit failure'); END;",
            "DEFINE EVENT refuse_bot_audit ON TABLE audit WHEN $event = 'CREATE' AND $after.action = 'telegram.bot' THEN { THROW 'test audit failure' }",
        ))
        .unwrap();
    }
    let path = "/v1/admin/telegram?expected_version=0";
    let body = json!({"token_action":"preserve","groups":[{"chat_id":"-100123","title":"Signals","invite_link":""}]});
    assert_eq!(
        t.call("PUT", path, Some(&token), Some(body.clone()))
            .await
            .0,
        409
    );
    let c = t.hub.db.lock().unwrap();
    assert_eq!(talyon_hub::telegram::bot_version(&c, JT).unwrap(), 0);
    assert!(
        talyon_hub::telegram::bot(&c, &t.hub.profile_key, JT)
            .unwrap()
            .unwrap()
            .groups
            .is_empty()
    );
    assert_eq!(
        c.query_row(
            q(
                "SELECT count(*) FROM audit WHERE action='telegram.bot'",
                "RETURN count(SELECT VALUE id FROM audit WHERE action = 'telegram.bot')"
            ),
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    c.execute_batch(q(
        "DROP TRIGGER refuse_bot_audit;",
        "REMOVE EVENT refuse_bot_audit ON TABLE audit",
    ))
    .unwrap();
    drop(c);
    let (status, response) = t.call("PUT", path, Some(&token), Some(body)).await;
    assert_eq!(status, 200, "{response}");
    assert!(
        response["version"]
            .as_str()
            .unwrap()
            .parse::<i64>()
            .unwrap()
            > 0
    );
    assert_eq!(response["groups"][0]["chat_id"], "-100123");
}

struct T {
    hub: Arc<Hub>,
    base: String,
    http: reqwest::Client,
    pushes: Arc<RecordingPusher>,
}

async fn start() -> T {
    start_full(vec![], None).await
}
async fn start_with_options(origins: Vec<talyon_hub::browser_policy::InstalledAppOrigin>) -> T {
    start_full(origins, None).await
}
/// A hub whose data folder (where the build pipeline publishes app releases) is `data_dir`.
async fn start_with_data_dir(data_dir: &std::path::Path) -> T {
    start_full(vec![], Some(data_dir.to_path_buf())).await
}
async fn start_full(
    origins: Vec<talyon_hub::browser_policy::InstalledAppOrigin>,
    data_dir: Option<std::path::PathBuf>,
) -> T {
    let pushes = Arc::new(RecordingPusher::default());
    let mut hub = talyon_hub::for_tests(pushes.clone(), INGEST);
    {
        let h = Arc::get_mut(&mut hub).unwrap();
        h.cfg.web.installed_app_origins = origins;
        if let Some(d) = data_dir {
            h.cfg.data_dir = d;
        }
    }
    // Tests ask no outside service; one that needs brokers sets a stand-in.
    hub.mt5_directory.set_config(None);
    {
        let c = hub.db.lock().unwrap();
        store::create_tenant(&c, TMT, "Partner Brand", "#3366FF").unwrap();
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
    }
}

impl T {
    fn chart_review_path(&self, id: i64, suffix: &str) -> String {
        let version: i64 = self
            .hub
            .db
            .lock()
            .unwrap()
            .query_row(
                q(
                    "SELECT version FROM charts WHERE id=?1",
                    "SELECT VALUE version FROM charts WHERE id = type::record('charts', $p1)",
                ),
                [id],
                |row| row.get(0),
            )
            .unwrap();
        format!("/v1/charts/{id}{suffix}?expected_version={version}")
    }
    async fn req(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        tenant: Option<&str>,
        body: Option<Value>,
    ) -> (u16, Value) {
        let mut req = self
            .http
            .request(method.parse().unwrap(), format!("{}{path}", self.base));
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        if let Some(t) = tenant {
            req = req.header("x-tenant", t);
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.unwrap();
        let status = resp.status().as_u16();
        (status, resp.json().await.unwrap_or(Value::Null))
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (u16, Value) {
        self.req(method, path, token, None, body).await
    }

    async fn login(&self, tenant: &str, email: &str, password: &str) -> (u16, Value) {
        self.call(
            "POST",
            "/v1/auth/login",
            None,
            Some(json!({"tenant": tenant, "email": email, "password": password})),
        )
        .await
    }

    /// A user made directly in the store (as the CLI does), signed in.
    async fn user(&self, tenant: &str, email: &str, role: &str) -> (i64, String) {
        let hash = talyon_hub::auth::hash_password("password-1234").unwrap();
        let id = store::create_user(&self.hub.db.lock().unwrap(), tenant, email, "", &hash, role)
            .unwrap();
        let (s, b) = self.login(tenant, email, "password-1234").await;
        assert_eq!(s, 200, "{b}");
        (id, b["access_token"].as_str().unwrap().into())
    }

    /// An owner of Talyon, the platform tenant: a platform owner.
    async fn platform(&self) -> String {
        self.user(JT, "root@talyon.io", "owner").await.1
    }

    async fn account(&self, token: &str, login: i64) -> i64 {
        let (s, r) = self
            .call(
                "POST",
                "/v1/accounts",
                Some(token),
                Some(json!({"login": login, "server": "VantageMarkets-Live"})),
            )
            .await;
        assert_eq!(s, 200, "{r}");
        r["account"]["id"].as_i64().unwrap()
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

    async fn ws(&self, token: &str, since: Option<i64>) -> Ws {
        let url = format!(
            "{}/v1/stream{}",
            self.base.replace("http", "ws"),
            since.map(|s| format!("?since={s}")).unwrap_or_default()
        );
        let mut req = url.into_client_request().unwrap();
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

    /// The platform's channel, offered to `tenants`.
    fn channel(&self, tenants: &[(&str, &str)]) {
        let c = self.hub.db.lock().unwrap();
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
        for (t, access) in tenants {
            store::offer(&c, t, CH, access, "").unwrap();
        }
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

    /// True when the hub closes this stream within `wait`; false when it is
    /// still open then. Pings are skipped; any other frame is a failure.
    async fn closed_within(&mut self, wait: Duration) -> bool {
        use tokio_tungstenite::tungstenite::Message;
        loop {
            match tokio::time::timeout(wait, self.0.next()).await {
                Err(_) => return false,
                Ok(None) | Ok(Some(Err(_))) | Ok(Some(Ok(Message::Close(_)))) => return true,
                Ok(Some(Ok(Message::Text(t)))) => {
                    let v: Value = serde_json::from_str(&t).unwrap();
                    assert_eq!(
                        v["type"], "ping",
                        "nothing but pings on a stream that should be quiet: {v}"
                    );
                }
                Ok(Some(Ok(_))) => continue,
            }
        }
    }
}

#[tokio::test]
async fn signing_out_ends_that_sessions_stream_and_phone_pushes_at_once() {
    let t = start().await;
    t.channel(&[(JT, "grant")]);
    let (_, admin) = t.user(JT, "admin@x.io", "admin").await;
    let (c_id, _) = t.user(JT, "c@x.io", "customer").await;
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{c_id}/grants/{CH}"),
            Some(&admin),
            Some(json!({"allow": true}))
        )
        .await
        .0,
        200
    );
    // Two sessions of one customer: a phone and a tablet.
    let (_, phone) = t.login(JT, "c@x.io", "password-1234").await;
    let (_, tablet) = t.login(JT, "c@x.io", "password-1234").await;
    let (phone_access, tablet_access) = (
        phone["access_token"].as_str().unwrap(),
        tablet["access_token"].as_str().unwrap(),
    );
    let sub = |endpoint: &str| {
        json!({"kind": "webpush", "endpoint": endpoint,
        "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "auth": "BTBZMqHH6r4Tts7J_aSIgg"})
    };
    let (phone_ep, tablet_ep) = (
        "https://push.example.com/up/phone",
        "https://push.example.com/up/tablet",
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/devices",
            Some(phone_access),
            Some(sub(phone_ep))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/devices",
            Some(tablet_access),
            Some(sub(tablet_ep))
        )
        .await
        .0,
        200
    );
    {
        // A device from before sessions were recorded, and one whose session
        // lapsed without signing out: neither is woken.
        let c = t.hub.db.lock().unwrap();
        c.execute(
            q("INSERT INTO devices (tenant_id, user_id, kind, address, created_ms) VALUES (?1, ?2, 'webpush', 'https://push.example.com/up/legacy', 0)",
              "CREATE type::record('devices', $id) SET tenant_id = $p1, user_id = $p2, kind = 'webpush', address = 'https://push.example.com/up/legacy', created_ms = 0")
            .new_id("devices"),
            talyon_hub::storage::params![JT, c_id],
        )
        .unwrap();
        store::insert_refresh(&c, c_id, "lapsed", b"lapsed-token-hash", 1, "old phone").unwrap();
        store::put_device(
            &c,
            JT,
            c_id,
            "lapsed",
            "webpush",
            "https://push.example.com/up/lapsed",
            "",
            "",
        )
        .unwrap();
    }

    let mut ws_phone = t.ws(phone_access, None).await;
    let mut ws_tablet = t.ws(tablet_access, None).await;
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/logout",
            None,
            Some(json!({"refresh_token": phone["refresh_token"]}))
        )
        .await
        .0,
        200
    );
    assert!(
        ws_phone.closed_within(Duration::from_secs(3)).await,
        "the signed-out session's stream closes at once, not at token expiry"
    );
    assert!(
        !ws_tablet.closed_within(Duration::from_millis(300)).await,
        "the other session stays connected"
    );
    let left: Vec<String> = store::devices_of(&t.hub.db.lock().unwrap(), c_id)
        .unwrap()
        .into_iter()
        .map(|d| d.address)
        .collect();
    assert!(
        !left.iter().any(|a| a == phone_ep),
        "the signed-out phone's push device is gone: {left:?}"
    );
    assert!(left.iter().any(|a| a == tablet_ep));

    // Nobody connected: the signal is pushed, and only to the signed-in tablet.
    drop(ws_tablet);
    for _ in 0..100 {
        if t.hub.fanout.connected(c_id) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let r = t.ingest(20, CALL, false).await;
    assert_eq!(
        (r["delivered"].as_u64(), r["pushed"].as_u64()),
        (Some(0), Some(1)),
        "nobody connected; one live device: {r}"
    );
    for _ in 0..50 {
        if !t.pushes.addresses.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        *t.pushes.addresses.lock().unwrap(),
        vec![tablet_ep.to_string()]
    );

    // Staff ending all their sessions closes the tablet's stream and forgets every device.
    let mut ws_tablet = t.ws(tablet_access, None).await;
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/users/{c_id}/sessions/revoke"),
            Some(&admin),
            None
        )
        .await
        .0,
        200
    );
    assert!(ws_tablet.closed_within(Duration::from_secs(3)).await);
    assert!(
        store::devices_of(&t.hub.db.lock().unwrap(), c_id)
            .unwrap()
            .is_empty()
    );
    t.ingest(21, "XAUUSD SELL 4400\nSL 4410\nTP 4390", false)
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        t.pushes.addresses.lock().unwrap().len(),
        1,
        "signed out everywhere: no pushes"
    );
}

#[tokio::test]
async fn a_reused_refresh_token_closes_that_sessions_stream() {
    let t = start().await;
    t.user(JT, "r@x.io", "customer").await;
    let (_, l) = t.login(JT, "r@x.io", "password-1234").await;
    let refresh = l["refresh_token"].as_str().unwrap().to_string();
    let mut ws = t.ws(l["access_token"].as_str().unwrap(), None).await;
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": refresh}))
        )
        .await
        .0,
        200
    );
    assert!(
        !ws.closed_within(Duration::from_millis(300)).await,
        "a normal refresh keeps the stream"
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": refresh}))
        )
        .await
        .0,
        401
    );
    assert!(
        ws.closed_within(Duration::from_secs(3)).await,
        "reuse revokes the family and closes its stream"
    );
}

#[tokio::test]
async fn owners_see_every_channel_their_brand_is_offered_and_the_platform_owner_every_channel() {
    let t = start().await;
    let enabled = |id: i64, on: bool| store::Channel {
        id,
        name: format!("Gold calls {id}"),
        default_symbol: "XAUUSD".into(),
        dialect: json!({}),
        enabled: on,
    };
    {
        let c = t.hub.db.lock().unwrap();
        for (id, on) in [(-101, true), (-102, true), (-103, true), (-104, false)] {
            store::put_channel(&c, &enabled(id, on)).unwrap();
        }
        store::offer(&c, TMT, -101, "grant", "").unwrap();
        store::offer(&c, TMT, -102, "ib", "").unwrap();
        store::offer(&c, TMT, -104, "grant", "").unwrap();
    }
    let ids = |v: &Value| -> Vec<i64> {
        let mut ids: Vec<i64> = v["channels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_i64().unwrap())
            .collect();
        ids.sort();
        ids
    };
    // A brand's owner: no MT5 account, no grants, still every channel offered to the brand.
    let (tmt_owner_id, tmt_owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (s, ch) = t.call("GET", "/v1/channels", Some(&tmt_owner), None).await;
    assert_eq!(s, 200, "{ch}");
    assert_eq!(
        ids(&ch),
        vec![-102, -101],
        "offered and enabled; -103 is not offered, -104 is off"
    );
    assert_eq!(
        talyon_hub::entitle::channels_for(&t.hub.db.lock().unwrap(), tmt_owner_id).unwrap(),
        vec![-102, -101]
    );
    // Talyon' owner is the platform owner: every enabled channel, offered to
    // Talyon or not (and the desk's own status channel).
    let status = talyon_hub::ops::STATUS_CHANNEL;
    let (jt_owner_id, jt_owner) = t.user(JT, "owner@talyon.io", "owner").await;
    let (_, ch) = t.call("GET", "/v1/channels", Some(&jt_owner), None).await;
    assert_eq!(ids(&ch), vec![status, -103, -102, -101]);
    assert_eq!(
        talyon_hub::entitle::channels_for(&t.hub.db.lock().unwrap(), jt_owner_id).unwrap(),
        vec![status, -103, -102, -101]
    );
    // A signal on any of them reaches both owners' streams.
    let mut ws_tmt = t.ws(&tmt_owner, None).await;
    let mut ws_jt = t.ws(&jt_owner, None).await;
    let (s, b) = t
        .call(
            "POST",
            "/signals/inbound",
            Some(INGEST),
            Some(json!({
        "channel_id": -101, "channel": "Gold calls -101", "message_id": 1, "edited": false,
        "at_ms": 1_700_000_000_000i64, "text": CALL, "reply_to": null, "voice": false})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        ws_tmt.next_json(Duration::from_secs(5)).await.unwrap()["message_id"],
        1
    );
    assert_eq!(
        ws_jt.next_json(Duration::from_secs(5)).await.unwrap()["message_id"],
        1
    );
}

#[tokio::test]
async fn sign_up_is_per_brand_and_refresh_rotates_with_reuse_detection() {
    let t = start().await;
    let reg = |tenant: &str, email: &str, pw: &str| json!({"tenant": tenant, "email": email, "password": pw});
    let (s, b) = t
        .call(
            "POST",
            "/v1/auth/register",
            None,
            Some(reg(JT, "New@Client.io", "short")),
        )
        .await;
    assert_eq!(s, 400, "weak password refused: {b}");
    let (s, b) = t
        .call(
            "POST",
            "/v1/auth/register",
            None,
            Some(reg(JT, "New@Client.io", "long-enough-pw")),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        b["user"]["role"], "customer",
        "sign-up only ever makes customers"
    );
    assert_eq!(
        (b["user"]["email"].as_str(), b["user"]["tenant_id"].as_str()),
        (Some("new@client.io"), Some(JT))
    );
    assert_eq!(b["tenant"]["name"], "Talyon");
    assert!(b["user"].get("password_hash").is_none());
    let (access, refresh) = (
        b["access_token"].as_str().unwrap().to_string(),
        b["refresh_token"].as_str().unwrap().to_string(),
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/register",
            None,
            Some(reg(JT, "new@client.io", "long-enough-pw"))
        )
        .await
        .0,
        409
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/register",
            None,
            Some(reg(TMT, "new@client.io", "another-long-pw"))
        )
        .await
        .0,
        200,
        "the same email at another brand is another login"
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/register",
            None,
            Some(reg("nobrand", "x@client.io", "long-enough-pw"))
        )
        .await
        .0,
        404
    );
    // Five sign-ups an hour from one address: the sixth is refused. Behind
    // Cloudflare the address is the one cloudflared reports.
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/register",
            None,
            Some(reg(JT, "y@client.io", "long-enough-pw"))
        )
        .await
        .0,
        429
    );
    let from = |ip: &str, body: Value| {
        t.http
            .post(format!("{}/v1/auth/register", t.base))
            .header("cf-connecting-ip", ip.to_string())
            .json(&body)
            .send()
    };
    assert_eq!(
        from(
            "198.51.100.7",
            reg("platform", "x@client.io", "long-enough-pw")
        )
        .await
        .unwrap()
        .status(),
        404
    );
    let s = from("198.51.100.8", json!({"tenant": JT, "email": "x@client.io", "password": "long-enough-pw", "role": "admin"})).await.unwrap().status().as_u16();
    assert_eq!(s, 422, "a role cannot be asked for");
    // Each brand's password is its own.
    assert_eq!(t.login(TMT, "new@client.io", "long-enough-pw").await.0, 401);
    assert_eq!(t.login(JT, "new@client.io", "long-enough-pw").await.0, 200);

    let (s, me) = t.call("GET", "/v1/me", Some(&access), None).await;
    assert_eq!(s, 200, "{me}");
    assert!(
        me.get("ib_verified").is_none(),
        "the IB features are gone: {me}"
    );
    assert_eq!(
        me["orderflow_btc"], false,
        "no order flow with the brand switch off and no allow list: {me}"
    );
    assert_eq!(
        t.call("GET", "/v1/me", Some("v1.bogus.sig"), None).await.0,
        401
    );
    assert_eq!(t.call("GET", "/v1/me", None, None).await.0, 401);

    // Rotation: the old refresh token is spent; using it again revokes the family.
    let (s, r1) = t
        .call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": refresh})),
        )
        .await;
    assert_eq!(s, 200);
    let new_refresh = r1["refresh_token"].as_str().unwrap().to_string();
    assert_ne!(new_refresh, refresh);
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": refresh}))
        )
        .await
        .0,
        401
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": new_refresh}))
        )
        .await
        .0,
        401,
        "family revoked on reuse"
    );
    assert_eq!(
        t.call(
            "GET",
            "/v1/me",
            Some(r1["access_token"].as_str().unwrap()),
            None
        )
        .await
        .0,
        401,
        "its access token too"
    );

    // Logout ends the session's access token at once.
    let (_, l) = t.login(JT, "new@client.io", "long-enough-pw").await;
    let a = l["access_token"].as_str().unwrap();
    assert_eq!(t.call("GET", "/v1/me", Some(a), None).await.0, 200);
    t.call(
        "POST",
        "/v1/auth/logout",
        None,
        Some(json!({"refresh_token": l["refresh_token"]})),
    )
    .await;
    assert_eq!(t.call("GET", "/v1/me", Some(a), None).await.0, 401);

    // Password change keeps this session, ends the others.
    let (_, l1) = t.login(JT, "new@client.io", "long-enough-pw").await;
    let (_, l2) = t.login(JT, "new@client.io", "long-enough-pw").await;
    let a1 = l1["access_token"].as_str().unwrap();
    let (s, _) = t
        .call(
            "POST",
            "/v1/me/password",
            Some(a1),
            Some(json!({"current": "long-enough-pw", "new": "another-long-pw"})),
        )
        .await;
    assert_eq!(s, 200);
    assert_eq!(t.call("GET", "/v1/me", Some(a1), None).await.0, 200);
    assert_eq!(
        t.call(
            "GET",
            "/v1/me",
            Some(l2["access_token"].as_str().unwrap()),
            None
        )
        .await
        .0,
        401
    );
}

#[tokio::test]
async fn refresh_with_same_attempt_id_survives_mobile_retry_while_reuse_still_revokes() {
    let t = start().await;
    t.user(JT, "retry@x.io", "customer").await;
    let (_, l) = t.login(JT, "retry@x.io", "password-1234").await;
    let r0 = l["refresh_token"].as_str().unwrap().to_string();
    let mut ws = t.ws(l["access_token"].as_str().unwrap(), None).await;
    let aid = "mobile-attempt-0123456789abcdef";

    // First refresh with attempt_id succeeds.
    let (s1, b1) = t
        .call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": r0, "attempt_id": aid})),
        )
        .await;
    assert_eq!(s1, 200, "{b1}");
    let r1 = b1["refresh_token"].as_str().unwrap().to_string();
    assert_ne!(r1, r0);

    // Simulated dropped response: client retries the exact same (r0, aid).
    let (s2, b2) = t
        .call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": r0, "attempt_id": aid})),
        )
        .await;
    assert_eq!(
        s2, 200,
        "idempotent mobile retry must return replacement tokens: {b2}"
    );
    assert_eq!(b2["refresh_token"].as_str().unwrap(), r1);
    assert!(
        !ws.closed_within(Duration::from_millis(200)).await,
        "stream must stay open"
    );

    // Replaying r0 with a DIFFERENT attempt_id (stolen token) still revokes the family.
    let (s3, _) = t
        .call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": r0, "attempt_id": "other-attempt-0123456789abcdef"})),
        )
        .await;
    assert_eq!(s3, 401);
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": r1, "attempt_id": "next-attempt-0123456789abcdef"}))
        )
        .await
        .0,
        401
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": r0, "attempt_id": aid}))
        )
        .await
        .0,
        401,
        "revoked family cannot replay cached retry"
    );
    assert!(ws.closed_within(Duration::from_secs(3)).await);
}

#[tokio::test]
async fn login_is_rate_limited_per_email() {
    let t = start().await;
    t.user(JT, "rl@x.io", "customer").await;
    let mut codes = Vec::new();
    for _ in 0..9 {
        codes.push(t.login(JT, "rl@x.io", "wrong-password").await.0);
    }
    // One successful login already spent one attempt.
    assert!(codes[..7].iter().all(|c| *c == 401), "{codes:?}");
    assert_eq!(*codes.last().unwrap(), 429, "{codes:?}");
    assert_eq!(
        t.login(JT, "rl@x.io", "password-1234").await.0,
        429,
        "the right password is refused too while limited"
    );
}

#[tokio::test]
async fn accounts_never_take_a_password_and_a_login_is_claimed_once_per_brand() {
    let t = start().await;
    let (_, a) = t.user(JT, "a@x.io", "customer").await;
    let (_, b) = t.user(JT, "b@x.io", "customer").await;
    let (_, other) = t.user(TMT, "o@x.io", "customer").await;
    let (s, body) = t.call("POST", "/v1/accounts", Some(&a), Some(json!({"login": 1001, "server": "VantageMarkets-Live", "password": "hunter2hunter2"}))).await;
    assert_eq!(s, 400);
    assert!(
        !body.to_string().contains("hunter2"),
        "the password is not echoed"
    );
    assert!(
        store::list_accounts(&t.hub.db.lock().unwrap(), JT)
            .unwrap()
            .is_empty(),
        "nothing stored"
    );
    let (s, _) = t
        .call(
            "POST",
            "/v1/accounts",
            Some(&a),
            Some(json!({"login": 1001, "server": "VantageMarkets-Live", "mt_pass": "x"})),
        )
        .await;
    assert_eq!(s, 400);

    let id = t.account(&a, 1001).await;
    let (s, _) = t
        .call(
            "POST",
            "/v1/accounts",
            Some(&b),
            Some(json!({"login": 1001, "server": "VantageMarkets-Live"})),
        )
        .await;
    assert_eq!(
        s, 409,
        "someone else's login cannot be claimed in the same brand"
    );
    t.account(&other, 1001).await;
    assert_eq!(
        t.call("DELETE", &format!("/v1/accounts/{id}"), Some(&b), None)
            .await
            .0,
        404
    );
    assert_eq!(
        t.call("DELETE", &format!("/v1/accounts/{id}"), Some(&other), None)
            .await
            .0,
        404
    );
    assert_eq!(
        t.call("DELETE", &format!("/v1/accounts/{id}"), Some(&a), None)
            .await
            .0,
        200
    );
}

#[tokio::test]
async fn a_signal_reaches_connected_entitled_customers_only_and_offline_ones_are_pushed() {
    let t = start().await;
    t.channel(&[(JT, "grant")]);
    let (_, admin) = t.user(JT, "admin@x.io", "admin").await;
    let (a_id, a) = t.user(JT, "a@x.io", "customer").await; // granted, connected
    let (b_id, b) = t.user(JT, "b@x.io", "customer").await; // granted, but a removed member, connected
    let (c_id, c) = t.user(JT, "c@x.io", "customer").await; // granted, offline with a phone
    let (d_id, d) = t.user(JT, "d@x.io", "customer").await; // NOT granted, connected
    for u in [a_id, b_id, c_id] {
        assert_eq!(
            t.call(
                "PUT",
                &format!("/v1/admin/users/{u}/grants/{CH}"),
                Some(&admin),
                Some(json!({"allow": true}))
            )
            .await
            .0,
            200
        );
    }
    let (s, r) = t
        .call(
            "POST",
            &format!("/v1/admin/members/{b_id}/remove"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!((s, r["removed"].as_bool()), (200, Some(true)), "{r}");
    // A customer cannot do any of that.
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{d_id}/grants/{CH}"),
            Some(&d),
            Some(json!({"allow": true}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/members/{b_id}/restore"),
            Some(&b),
            None
        )
        .await
        .0,
        403
    );
    // The old IB route is gone.
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/accounts/1/ib",
            Some(&admin),
            Some(json!({"state": "verified"}))
        )
        .await
        .0,
        404
    );

    let sub = |endpoint: &str| {
        json!({"kind": "webpush", "endpoint": endpoint,
        "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "auth": "BTBZMqHH6r4Tts7J_aSIgg"})
    };
    assert_eq!(
        t.call(
            "POST",
            "/v1/devices",
            Some(&c),
            Some(sub("https://push.example.com/up/abc"))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/devices",
            Some(&c),
            Some(sub("http://127.0.0.1:8791/signals/inbound"))
        )
        .await
        .0,
        400,
        "an endpoint off the allowlist is refused"
    );

    let mut ws_a = t.ws(&a, None).await;
    let mut ws_b = t.ws(&b, None).await;
    let mut ws_d = t.ws(&d, None).await;
    let mut ws_admin = t.ws(&admin, None).await;

    let r = t.ingest(10, CALL, false).await;
    assert_eq!(
        (r["outcome"].as_str(), r["kind"].as_str()),
        (Some("queued"), Some("call")),
        "{r}"
    );
    assert_eq!(
        (r["delivered"].as_u64(), r["pushed"].as_u64()),
        (Some(2), Some(1)),
        "{r}"
    );

    let got = ws_a
        .next_json(Duration::from_secs(5))
        .await
        .expect("A receives the call");
    assert_eq!(
        (
            got["type"].as_str(),
            got["kind"].as_str(),
            got["message_id"].as_i64()
        ),
        (Some("signal"), Some("call"), Some(10))
    );
    assert_eq!(
        (got["call"]["side"].as_str(), got["call"]["stop"].as_f64()),
        (Some("buy"), Some(4380.0))
    );
    assert_eq!(got["text"], CALL);
    assert_eq!(
        ws_admin.next_json(Duration::from_secs(5)).await.unwrap()["message_id"],
        10,
        "the brand's admin sees its channels"
    );
    assert!(
        ws_b.next_json(Duration::from_millis(400)).await.is_none(),
        "a removed member: nothing"
    );
    assert!(
        ws_d.next_json(Duration::from_millis(200)).await.is_none(),
        "not granted: nothing"
    );

    for _ in 0..50 {
        if !t.pushes.pushed.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pushed = t.pushes.pushed.lock().unwrap().clone();
    assert_eq!(pushed.len(), 1);
    assert_eq!(
        pushed[0].0, c_id,
        "only the offline entitled customer is pushed"
    );
    assert_eq!(pushed[0].1.kind, "call");
    assert!(
        pushed[0].1.body.starts_with("BUY XAUUSD"),
        "{:?}",
        pushed[0].1
    );

    // A replay of the same message is dropped; an edit is new information.
    assert_eq!(t.ingest(10, CALL, false).await["outcome"], "ignored");
    assert_eq!(
        t.ingest(10, "XAUUSD BUY 4390\nSL 4375\nTP 4400", true)
            .await["outcome"],
        "queued"
    );
    let got = ws_a.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (got["edited"].as_bool(), got["call"]["stop"].as_f64()),
        (Some(true), Some(4375.0))
    );
    // Chat is stored but not sent.
    assert_eq!(
        t.ingest(11, "Good morning traders", false).await["outcome"],
        "ignored"
    );

    // Take A's grant away: A's open stream gets nothing more.
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/admin/users/{a_id}/grants/{CH}"),
            Some(&admin),
            None
        )
        .await
        .0,
        200
    );
    t.ingest(12, "Close all now", false).await;
    assert!(
        ws_a.next_json(Duration::from_millis(400)).await.is_none(),
        "revoked: no more signals"
    );

    // Catch-up after a push is filtered by entitlement too.
    let (_, sig) = t.call("GET", "/v1/signals?since=0", Some(&c), None).await;
    let ids: Vec<i64> = sig["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["message_id"].as_i64().unwrap())
        .collect();
    assert_eq!(
        ids,
        vec![10, 10, 12],
        "call, its edit, the close; never the chat"
    );
    let (_, sig) = t.call("GET", "/v1/signals?since=0", Some(&a), None).await;
    assert!(sig["events"].as_array().unwrap().is_empty());

    // Resume from an id replays what was missed.
    let first = t.call("GET", "/v1/signals?since=0", Some(&c), None).await.1["events"][0]["id"]
        .as_i64()
        .unwrap();
    let mut ws_c = t.ws(&c, Some(first)).await;
    assert_eq!(
        ws_c.next_json(Duration::from_secs(5)).await.unwrap()["edited"],
        true
    );
    assert_eq!(
        ws_c.next_json(Duration::from_secs(5)).await.unwrap()["kind"],
        "management"
    );

    let (_, audit) = t.call("GET", "/v1/admin/audit", Some(&admin), None).await;
    assert!(
        audit["audit"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["action"] == "grant.remove" && r["target"] == format!("user:{a_id}"))
    );
}

#[tokio::test]
async fn one_channel_serves_several_brands_each_under_its_own_name() {
    let t = start().await;
    // An old "ib" offer still loads, and is handed out by grant alone.
    t.channel(&[(JT, "ib")]);
    let platform = t.platform().await;
    let (_, jt_admin) = t.user(JT, "admin@jt.io", "admin").await;
    let (jt_id, jt) = t.user(JT, "c@x.io", "customer").await;
    let (_, tmt_admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    let (tmt_id, tmt) = t.user(TMT, "c@x.io", "customer").await;
    let (_, offered) = t
        .call("GET", "/v1/admin/channels", Some(&jt_admin), None)
        .await;
    assert_eq!(offered["channels"][0]["access"], "grant", "{offered}");
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{jt_id}/grants/{CH}"),
            Some(&jt_admin),
            Some(json!({"allow": true}))
        )
        .await
        .0,
        200
    );
    // Not offered to TMT: its admin cannot hand it out.
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{tmt_id}/grants/{CH}"),
            Some(&tmt_admin),
            Some(json!({"allow": true}))
        )
        .await
        .0,
        404
    );

    let mut ws_jt = t.ws(&jt, None).await;
    let mut ws_tmt = t.ws(&tmt, None).await;
    t.ingest(1, CALL, false).await;
    assert_eq!(
        ws_jt.next_json(Duration::from_secs(5)).await.unwrap()["channel"],
        "Source VIP"
    );
    assert!(
        ws_tmt.next_json(Duration::from_millis(400)).await.is_none(),
        "not offered to TMT"
    );

    // The platform offers it to TMT; TMT's admin names it and hands it out.
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/platform/tenants/{TMT}/channels/{CH}"),
            Some(&platform),
            Some(json!({"access": "grant"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/platform/tenants/{TMT}/channels/{CH}"),
            Some(&tmt_admin),
            Some(json!({}))
        )
        .await
        .0,
        403,
        "only the platform offers channels"
    );
    let (s, _) = t
        .call(
            "PUT",
            &format!("/v1/admin/channels/{CH}"),
            Some(&tmt_admin),
            Some(json!({"label": "TMT Gold"})),
        )
        .await;
    assert_eq!(s, 200);
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{tmt_id}/grants/{CH}"),
            Some(&tmt_admin),
            Some(json!({"allow": true}))
        )
        .await
        .0,
        200
    );
    let r = t
        .ingest(2, CALL.replace("4390", "4391").as_str(), false)
        .await;
    assert_eq!(r["delivered"], 2, "{r}");
    assert_eq!(
        ws_jt.next_json(Duration::from_secs(5)).await.unwrap()["channel"],
        "Source VIP"
    );
    assert_eq!(
        ws_tmt.next_json(Duration::from_secs(5)).await.unwrap()["channel"],
        "TMT Gold"
    );
    let (_, list) = t.call("GET", "/v1/channels", Some(&tmt), None).await;
    assert_eq!(list["channels"][0]["name"], "TMT Gold");
    let (_, sig) = t.call("GET", "/v1/signals?since=0", Some(&tmt), None).await;
    assert!(
        sig["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["channel"] == "TMT Gold"),
        "{sig}"
    );

    // Withdrawn: the grant goes with it.
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/platform/tenants/{TMT}/channels/{CH}"),
            Some(&platform),
            None
        )
        .await
        .0,
        200
    );
    t.ingest(3, "Close all now", false).await;
    assert!(ws_tmt.next_json(Duration::from_millis(400)).await.is_none());
}

#[tokio::test]
async fn a_brand_turns_trailing_off_on_its_channel_and_members_see_it() {
    let t = start().await;
    t.channel(&[(JT, "grant"), (TMT, "grant")]);
    let (_, tmt_owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, tmt_admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    let (_, tmt_staff) = t.user(TMT, "staff@tmt.io", "staff").await;
    let (tmt_id, tmt) = t.user(TMT, "c@tmt.io", "customer").await;
    let (_, jt_admin) = t.user(JT, "admin@jt.io", "admin").await;
    let (jt_id, jt) = t.user(JT, "c@jt.io", "customer").await;
    for (id, admin) in [(tmt_id, &tmt_admin), (jt_id, &jt_admin)] {
        assert_eq!(
            t.call(
                "PUT",
                &format!("/v1/admin/users/{id}/grants/{CH}"),
                Some(admin),
                Some(json!({"allow": true}))
            )
            .await
            .0,
            200
        );
    }
    let path = format!("/v1/admin/channels/{CH}/trailing");

    // The capability exists, and owners hold it.
    let (_, all) = t
        .call("GET", "/v1/capabilities", Some(&tmt_owner), None)
        .await;
    assert!(all.to_string().contains("channels.trailing"), "{all}");
    let (_, mine) = t
        .call("GET", "/v1/me/capabilities", Some(&tmt_owner), None)
        .await;
    assert!(
        mine["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("channels.trailing")),
        "{mine}"
    );

    // Allowed until the brand says otherwise.
    for tok in [&tmt, &jt] {
        let (_, list) = t.call("GET", "/v1/channels", Some(tok), None).await;
        assert_eq!(list["channels"][0]["trailing_allowed"], true, "{list}");
    }
    let (_, offered) = t
        .call("GET", "/v1/admin/channels", Some(&tmt_admin), None)
        .await;
    assert_eq!(
        offered["channels"][0]["trailing_allowed"], true,
        "{offered}"
    );

    // The owner turns it off: TMT's members see it; Talyon' policy is its own.
    let (s, r) = t
        .call(
            "PUT",
            &path,
            Some(&tmt_owner),
            Some(json!({"trailing_allowed": false})),
        )
        .await;
    assert_eq!(
        (s, r.clone()),
        (200, json!({"channel_id": CH, "trailing_allowed": false})),
        "{r}"
    );
    let (_, list) = t.call("GET", "/v1/channels", Some(&tmt), None).await;
    assert_eq!(list["channels"][0]["trailing_allowed"], false, "{list}");
    let (_, offered) = t
        .call("GET", "/v1/admin/channels", Some(&tmt_admin), None)
        .await;
    assert_eq!(
        offered["channels"][0]["trailing_allowed"], false,
        "{offered}"
    );
    let (_, list) = t.call("GET", "/v1/channels", Some(&jt), None).await;
    assert_eq!(
        list["channels"][0]["trailing_allowed"], true,
        "another brand's switch never reaches Talyon: {list}"
    );

    // Another brand's staff cannot change TMT's policy: their call reaches only their own brand's channel.
    assert_eq!(
        t.req(
            "PUT",
            &path,
            Some(&jt_admin),
            Some(TMT),
            Some(json!({"trailing_allowed": true}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PUT",
            &path,
            Some(&jt_admin),
            Some(json!({"trailing_allowed": false}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "PUT",
            &path,
            Some(&jt_admin),
            Some(json!({"trailing_allowed": true}))
        )
        .await
        .0,
        200
    );
    let (_, list) = t.call("GET", "/v1/channels", Some(&tmt), None).await;
    assert_eq!(
        list["channels"][0]["trailing_allowed"], false,
        "TMT's policy kept: {list}"
    );

    // Staff do not hold it; an admin whose role loses it is refused.
    assert_eq!(
        t.call(
            "PUT",
            &path,
            Some(&tmt_staff),
            Some(json!({"trailing_allowed": true}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PUT",
            &path,
            Some(&tmt_admin),
            Some(json!({"trailing_allowed": true}))
        )
        .await
        .0,
        200,
        "admins start with it"
    );
    let (_, roles) = t
        .call("GET", "/v1/admin/roles", Some(&tmt_owner), None)
        .await;
    let admin_caps: Vec<Value> = roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == "admin")
        .unwrap()["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| *c != "channels.trailing")
        .cloned()
        .collect();
    let (s, r) = t
        .call(
            "PATCH",
            "/v1/admin/roles/admin",
            Some(&tmt_owner),
            Some(json!({"capabilities": admin_caps})),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(
        t.call(
            "PUT",
            &path,
            Some(&tmt_admin),
            Some(json!({"trailing_allowed": false}))
        )
        .await
        .0,
        403
    );
    let (_, list) = t.call("GET", "/v1/channels", Some(&tmt), None).await;
    assert_eq!(list["channels"][0]["trailing_allowed"], true, "{list}");

    // A channel the brand is not offered, and a malformed body.
    assert_eq!(
        t.call(
            "PUT",
            "/v1/admin/channels/-42/trailing",
            Some(&tmt_owner),
            Some(json!({"trailing_allowed": false}))
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call(
            "PUT",
            &path,
            Some(&tmt_owner),
            Some(json!({"allowed": false}))
        )
        .await
        .0,
        422
    );
}

#[tokio::test]
async fn a_brand_admin_never_sees_or_touches_another_brand() {
    let t = start().await;
    t.channel(&[(JT, "grant"), (TMT, "grant")]);
    let (_, jt_admin) = t.user(JT, "admin@jt.io", "admin").await;
    let (_, jt_staff) = t.user(JT, "staff@jt.io", "staff").await;
    let (tmt_id, tmt) = t.user(TMT, "c@tmt.io", "customer").await;
    let tmt_acct = t.account(&tmt, 77).await;
    let (_, tmt_admin) = t.user(TMT, "admin@tmt.io", "admin").await;

    for tok in [&jt_admin, &jt_staff] {
        assert_eq!(
            t.call("GET", &format!("/v1/admin/users/{tmt_id}"), Some(tok), None)
                .await
                .0,
            404
        );
        assert_eq!(
            t.call(
                "PATCH",
                &format!("/v1/admin/users/{tmt_id}"),
                Some(tok),
                Some(json!({"status": "disabled"}))
            )
            .await
            .0,
            404
        );
        assert_eq!(
            t.call(
                "POST",
                &format!("/v1/admin/users/{tmt_id}/sessions/revoke"),
                Some(tok),
                None
            )
            .await
            .0,
            404
        );
        assert_eq!(
            t.call(
                "PUT",
                &format!("/v1/admin/users/{tmt_id}/grants/{CH}"),
                Some(tok),
                Some(json!({"allow": true}))
            )
            .await
            .0,
            404
        );
        assert_eq!(
            t.call(
                "GET",
                &format!("/v1/admin/users/{tmt_id}/grants"),
                Some(tok),
                None
            )
            .await
            .0,
            404
        );
        // Naming the other tenant is refused without tenants.manage, even in
        // the platform tenant.
        assert_eq!(
            t.req("GET", "/v1/admin/users", Some(tok), Some(TMT), None)
                .await
                .0,
            403
        );
        assert_eq!(
            t.req("GET", "/v1/admin/accounts", Some(tok), Some(TMT), None)
                .await
                .0,
            403
        );
        assert_eq!(
            t.req("GET", "/v1/admin/users", Some(tok), Some(JT), None)
                .await
                .0,
            200,
            "naming your own brand is fine"
        );
        assert_eq!(
            t.call("GET", "/v1/platform/tenants", Some(tok), None)
                .await
                .0,
            403
        );
    }
    // A push address registered at TMT cannot be taken over from Talyon.
    let (jt_client_id, jt_client) = t.user(JT, "c@jt.io", "customer").await;
    let dev = json!({"kind": "apns", "token": "ab".repeat(32)});
    assert_eq!(
        t.call("POST", "/v1/devices", Some(&tmt), Some(dev.clone()))
            .await
            .0,
        200
    );
    assert_eq!(
        t.call("POST", "/v1/devices", Some(&jt_client), Some(dev))
            .await
            .0,
        409
    );
    assert!(
        store::devices_of(&t.hub.db.lock().unwrap(), jt_client_id)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store::devices_of(&t.hub.db.lock().unwrap(), tmt_id).unwrap()[0].tenant_id,
        TMT
    );
    assert!(
        store::account_in(&t.hub.db.lock().unwrap(), JT, tmt_acct)
            .unwrap()
            .is_none(),
        "TMT's account is not Talyon'"
    );
    let (_, jt_accounts) = t
        .call("GET", "/v1/admin/accounts", Some(&jt_admin), None)
        .await;
    assert!(
        jt_accounts["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["id"] != tmt_acct),
        "{jt_accounts}"
    );
    // The audit trail is per brand.
    let (_, audit) = t
        .call("GET", "/v1/admin/audit", Some(&tmt_admin), None)
        .await;
    assert!(
        audit["audit"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["tenant_id"] == TMT),
        "{audit}"
    );
    // Staff manage customers, not staff or admins, and not the brand's channel settings.
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/users",
            Some(&jt_staff),
            Some(json!({"email": "boss@jt.io", "role": "admin"}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/users",
            Some(&jt_staff),
            Some(json!({"email": "boss@jt.io", "role": "owner"}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/users",
            Some(&jt_admin),
            Some(json!({"email": "boss@jt.io", "role": "owner"}))
        )
        .await
        .0,
        403,
        "an admin is below the owner"
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/channels/{CH}"),
            Some(&jt_staff),
            Some(json!({"label": "x"}))
        )
        .await
        .0,
        403
    );
    let (s, r) = t
        .call(
            "POST",
            "/v1/admin/users",
            Some(&jt_staff),
            Some(json!({"email": "cust@jt.io"})),
        )
        .await;
    assert_eq!(s, 200);
    assert_eq!(r["user"]["tenant_id"], JT);

    // The platform owner acts on Talyon by default, and on a brand by naming it.
    let platform = t.platform().await;
    let (_, own) = t
        .call("GET", "/v1/admin/users", Some(&platform), None)
        .await;
    assert!(
        own["users"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| u["tenant_id"] == JT)
    );
    let (s, users) = t
        .req("GET", "/v1/admin/users", Some(&platform), Some(TMT), None)
        .await;
    assert_eq!(s, 200);
    assert!(
        users["users"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| u["tenant_id"] == TMT)
    );
    let (s, tmt_accounts) = t
        .req(
            "GET",
            "/v1/admin/accounts",
            Some(&platform),
            Some(TMT),
            None,
        )
        .await;
    assert_eq!(s, 200);
    assert!(
        tmt_accounts["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == tmt_acct),
        "{tmt_accounts}"
    );
    assert_eq!(
        t.req(
            "GET",
            "/v1/admin/users",
            Some(&platform),
            Some("nobrand"),
            None
        )
        .await
        .0,
        404
    );
}

#[tokio::test]
async fn brands_are_made_branded_and_suspended_by_the_platform() {
    let t = start().await;
    let platform = t.platform().await;
    let (s, r) = t
        .call(
            "POST",
            "/v1/platform/tenants",
            Some(&platform),
            Some(json!({"id": "acme", "name": "Acme Signals", "accent": "#112233"})),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(
        t.call(
            "POST",
            "/v1/platform/tenants",
            Some(&platform),
            Some(json!({"id": "Bad Id", "name": "x"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/platform/tenants",
            Some(&platform),
            Some(json!({"id": JT, "name": "x"}))
        )
        .await
        .0,
        409
    );
    let (_, brand) = t.call("GET", "/v1/tenants/acme", None, None).await;
    assert_eq!(
        (
            brand["name"].as_str(),
            brand["accent"].as_str(),
            &brand["logo_url"]
        ),
        (Some("Acme Signals"), Some("#112233"), &Value::Null)
    );
    assert_eq!(
        t.call("GET", &format!("/v1/tenants/{JT}"), None, None)
            .await
            .1["name"],
        "Talyon",
        "the platform is a brand like any other"
    );

    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR-fake".to_vec();
    let resp = t
        .http
        .put(format!("{}/v1/admin/branding/logo", t.base))
        .bearer_auth(&platform)
        .header("x-tenant", "acme")
        .header("content-type", "image/png")
        .body(png.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let resp = t
        .http
        .put(format!("{}/v1/admin/branding/logo", t.base))
        .bearer_auth(&platform)
        .header("x-tenant", "acme")
        .header("content-type", "image/svg+xml")
        .body("<svg onload=alert(1)>")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400, "no SVG");
    let logo = t
        .http
        .get(format!("{}/v1/tenants/acme/logo", t.base))
        .send()
        .await
        .unwrap();
    assert_eq!(logo.headers()["content-type"], "image/png");
    assert_eq!(logo.bytes().await.unwrap().to_vec(), png);
    assert_eq!(
        t.call("GET", "/v1/tenants/acme", None, None).await.1["logo_url"],
        "/v1/tenants/acme/logo"
    );

    let (s, r) = t
        .call(
            "POST",
            "/v1/platform/tenants/acme/users",
            Some(&platform),
            Some(json!({"email": "boss@acme.io"})),
        )
        .await;
    assert_eq!(s, 200);
    assert_eq!(
        r["user"]["role"], "owner",
        "a brand's first user is its owner"
    );
    let temporary = r["temporary_password"].as_str().unwrap().to_string();
    let (s, l) = t.login("acme", "boss@acme.io", &temporary).await;
    assert_eq!(s, 200);
    assert_eq!(
        l["must_change_password"], true,
        "a one-time password must be replaced"
    );
    let boss = l["access_token"].as_str().unwrap().to_string();
    // Until they choose their own, the one-time password opens nothing but that.
    let (s, refused) = t.call("GET", "/v1/admin/users", Some(&boss), None).await;
    assert_eq!(
        (s, refused["error"].as_str()),
        (403, Some("password_change_required")),
        "{refused}"
    );
    let (s, me) = t.call("GET", "/v1/me", Some(&boss), None).await;
    assert_eq!(
        (s, &me["user"]["must_change_password"]),
        (200, &json!(true)),
        "{me}"
    );
    let (s, changed) = t
        .call(
            "POST",
            "/v1/me/password",
            Some(&boss),
            Some(json!({"current": temporary, "new": "boss-own-password-1"})),
        )
        .await;
    assert_eq!(s, 200, "{changed}");
    assert_eq!(
        t.call("GET", "/v1/admin/users", Some(&boss), None).await.0,
        200
    );
    assert_eq!(
        t.call("GET", "/v1/me", Some(&boss), None).await.1["user"]["must_change_password"],
        false
    );
    let (_, again) = t.login("acme", "boss@acme.io", "boss-own-password-1").await;
    assert!(again.get("must_change_password").is_none(), "{again}");

    // Closed sign-up, then suspended: the brand's users are shut out.
    assert_eq!(
        t.call(
            "PATCH",
            "/v1/admin/branding",
            Some(&boss),
            Some(json!({"registration": "closed"}))
        )
        .await
        .0,
        200,
        "the brand's owner runs its own branding"
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/register",
            None,
            Some(json!({"tenant": "acme", "email": "n@acme.io", "password": "long-enough-pw"}))
        )
        .await
        .0,
        403
    );
    t.call(
        "PATCH",
        "/v1/platform/tenants/acme",
        Some(&platform),
        Some(json!({"status": "suspended"})),
    )
    .await;
    assert_eq!(
        t.call("GET", "/v1/admin/users", Some(&boss), None).await.0,
        403
    );
    assert_eq!(
        t.login("acme", "boss@acme.io", "boss-own-password-1")
            .await
            .0,
        401
    );
    let (_, audit) = t
        .call("GET", "/v1/platform/audit", Some(&platform), None)
        .await;
    assert!(audit.to_string().contains("tenant.status"));
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/platform/tenants/{JT}"),
            Some(&platform),
            Some(json!({"status": "suspended"}))
        )
        .await
        .0,
        403,
        "the platform cannot suspend itself"
    );
}

#[tokio::test]
async fn ingest_needs_its_own_token() {
    let t = start().await;
    t.channel(&[(JT, "grant")]);
    let platform = t.platform().await;
    let msg = json!({"channel_id": CH, "message_id": 1, "text": CALL});
    assert_eq!(
        t.call("POST", "/v1/ingest/telegram", None, Some(msg.clone()))
            .await
            .0,
        401
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/ingest/telegram",
            Some(&platform),
            Some(msg.clone())
        )
        .await
        .0,
        401,
        "a user token is not an ingest token"
    );
    assert_eq!(
        t.call("POST", "/v1/ingest/telegram", Some(INGEST), Some(msg))
            .await
            .0,
        200
    );
    // An unknown channel is recorded switched off, and nothing is sent.
    let (_, r) = t
        .call(
            "POST",
            "/v1/ingest/telegram",
            Some(INGEST),
            Some(json!({"channel_id": -77, "channel": "New", "message_id": 1, "text": CALL})),
        )
        .await;
    assert_eq!(r["outcome"], "ignored");
    let (_, chans) = t
        .call("GET", "/v1/platform/channels", Some(&platform), None)
        .await;
    assert!(
        chans["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == -77 && c["enabled"] == false)
    );
}

/// A forum group's topics are channels of their own: a topic posting for the
/// first time is added off beside its group, named after its title, and the
/// group's own row becomes its General. A removed channel is listed nowhere
/// and posting again does not bring it back.
#[tokio::test]
async fn forum_topics_are_channels_and_a_removed_channel_stays_removed() {
    let t = start().await;
    t.channel(&[(JT, "grant")]);
    let platform = t.platform().await;
    let topic = talyon_core::signals::topics::channel_key(CH, Some(19));
    assert_ne!(topic, CH);
    let post = |id: i64, topic_id: Option<i64>, reply_to: Option<i64>, title: Option<&str>| json!({"channel_id": CH, "channel": "Source VIP", "message_id": id, "topic_id": topic_id, "reply_to": reply_to, "topic": title, "text": CALL});
    // General, and a channel's posts before its topics were channels: its own id, as before.
    let (_, r) = t
        .call(
            "POST",
            "/v1/ingest/telegram",
            Some(INGEST),
            Some(post(1, None, None, None)),
        )
        .await;
    assert_eq!(r["outcome"], "queued", "{r}");
    // ONYX's first post: his topic is added, off.
    let (_, r) = t
        .call(
            "POST",
            "/v1/ingest/telegram",
            Some(INGEST),
            Some(post(2, Some(19), Some(19), Some("ONYX"))),
        )
        .await;
    assert_eq!(r["reason"], "channel is not enabled on the hub", "{r}");
    let (_, chans) = t
        .call("GET", "/v1/platform/channels", Some(&platform), None)
        .await;
    let list = chans["channels"].as_array().unwrap();
    let row = list
        .iter()
        .find(|c| c["id"] == topic)
        .unwrap_or_else(|| panic!("{chans}"));
    assert_eq!(
        (row["name"].as_str(), row["enabled"].as_bool()),
        (Some("ONYX — Source VIP"), Some(false)),
        "{row}"
    );
    assert_eq!(
        (
            row["parent_id"].as_i64(),
            row["topic_id"].as_i64(),
            row["topic"].as_str()
        ),
        (Some(CH), Some(19), Some("ONYX"))
    );
    let group = list.iter().find(|c| c["id"] == CH).unwrap();
    assert_eq!(
        (group["name"].as_str(), group["enabled"].as_bool()),
        (Some("General — Source VIP"), Some(true)),
        "{group}"
    );
    assert!(group["topic_id"].is_null());
    // A reply in his topic to a post held under the group stays with it.
    t.call(
        "POST",
        "/v1/ingest/telegram",
        Some(INGEST),
        Some(post(3, Some(19), Some(1), None)),
    )
    .await;
    {
        let c = t.hub.db.lock().unwrap();
        assert!(store::last_event_for(&c, CH, 3).unwrap().is_some());
        assert!(store::last_event_for(&c, topic, 3).unwrap().is_none());
    }
    // Switched on, his calls go out on his channel.
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/platform/channels/{topic}"),
            Some(&platform),
            Some(json!({"enabled": true}))
        )
        .await
        .0,
        200
    );
    let (_, r) = t
        .call(
            "POST",
            "/v1/ingest/telegram",
            Some(INGEST),
            Some(post(4, Some(19), Some(19), None)),
        )
        .await;
    assert_eq!(r["outcome"], "queued", "{r}");
    let body: String = {
        let c = t.hub.db.lock().unwrap();
        let id = r["event_id"].as_i64().unwrap();
        c.query_row(
            q(
                "SELECT body FROM events WHERE id = ?1",
                "SELECT VALUE body FROM events WHERE id = type::record('events', $p1)",
            ),
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    let ev: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        (
            ev["channel_id"].as_i64(),
            ev["parent_channel_id"].as_i64(),
            ev["topic_id"].as_i64()
        ),
        (Some(topic), Some(CH), Some(19)),
        "{ev}"
    );
    assert_eq!(ev["channel"], "ONYX — Source VIP");

    // Removed: listed nowhere, posting again does not bring it back.
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/platform/channels/{topic}"),
            Some(&platform),
            None
        )
        .await
        .0,
        200
    );
    let gone = |v: &Value| {
        !v["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == topic)
    };
    assert!(gone(
        &t.call("GET", "/v1/platform/channels", Some(&platform), None)
            .await
            .1
    ));
    let (_, r) = t
        .call(
            "POST",
            "/v1/ingest/telegram",
            Some(INGEST),
            Some(post(5, Some(19), Some(19), Some("ONYX"))),
        )
        .await;
    assert_eq!(r["reason"], "channel removed", "{r}");
    assert!(gone(
        &t.call("GET", "/v1/platform/channels", Some(&platform), None)
            .await
            .1
    ));
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/platform/channels/{topic}"),
            Some(&platform),
            Some(json!({"enabled": true}))
        )
        .await
        .0,
        400
    );
    {
        let c = t.hub.db.lock().unwrap();
        assert!(
            store::last_event_for(&c, topic, 4).unwrap().is_some(),
            "its history is kept"
        );
        assert!(store::channel_removed(&c, topic).unwrap());
    }
    // A plain channel removed the same way; the others are untouched.
    t.call(
        "POST",
        "/v1/ingest/telegram",
        Some(INGEST),
        Some(json!({"channel_id": -77, "channel": "Gold Signals", "message_id": 1, "text": CALL})),
    )
    .await;
    assert_eq!(
        t.call("DELETE", "/v1/platform/channels/-77", Some(&platform), None)
            .await
            .0,
        200
    );
    let (_, chans) = t
        .call("GET", "/v1/platform/channels", Some(&platform), None)
        .await;
    assert!(
        !chans["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == -77)
    );
    assert!(
        chans["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == CH)
    );
    let (_, audit) = t
        .call("GET", "/v1/platform/audit", Some(&platform), None)
        .await;
    assert!(audit.to_string().contains("channel.removed"));
    assert_eq!(
        t.call("DELETE", "/v1/platform/channels/-99", Some(&platform), None)
            .await
            .0,
        404
    );
    // A removed forum group takes its topics with it: a new topic is not added.
    const GROUP: i64 = -1000000000777;
    t.call(
        "POST",
        "/v1/ingest/telegram",
        Some(INGEST),
        Some(json!({"channel_id": GROUP, "channel": "Old forum", "message_id": 1, "text": CALL})),
    )
    .await;
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/platform/channels/{GROUP}"),
            Some(&platform),
            None
        )
        .await
        .0,
        200
    );
    let (_, r) = t.call("POST", "/v1/ingest/telegram", Some(INGEST),
        Some(json!({"channel_id": GROUP, "channel": "Old forum", "message_id": 2, "topic_id": 3, "reply_to": 3, "topic": "NEW", "text": CALL}))).await;
    assert_eq!(r["reason"], "channel removed", "{r}");
    let c = t.hub.db.lock().unwrap();
    assert!(
        store::channel(
            &c,
            talyon_core::signals::topics::channel_key(GROUP, Some(3))
        )
        .unwrap()
        .is_none()
    );
}

#[tokio::test]
async fn market_info_needs_a_sign_in_and_is_off_without_a_contact() {
    let t = start().await;
    let (_, a) = t.user(JT, "a@x.io", "customer").await;
    let path = "/v1/market-info?symbol=AAPL.US";
    assert_eq!(t.call("GET", path, None, None).await.0, 401);
    let (s, r) = t.call("GET", path, Some(&a), None).await;
    assert_eq!((s, r), (200, json!({"state": "off"})));
    assert_eq!(
        t.call("GET", "/v1/market-info?symbol=", Some(&a), None)
            .await
            .0,
        400
    );
}

/// The web page and the browser's trading rules read the week's releases here.
/// Without a calendar the nearest one is unknown, which is not the same as none.
#[tokio::test]
async fn the_calendar_says_how_near_the_news_is_and_when_it_does_not_know() {
    let t = start().await;
    let (_, a) = t.user(JT, "a@x.io", "customer").await;
    let path = "/v1/market/calendar?symbol=XAUUSD";
    assert_eq!(t.call("GET", path, None, None).await.0, 401);
    let (s, r) = t.call("GET", path, Some(&a), None).await;
    assert_eq!(
        (s, &r["ok"], &r["nearest"]),
        (200, &json!(false), &Value::Null)
    );

    let now = talyon_hub::db::now_ms() / 1000;
    let event = |name: &str, currency: &str, importance: &str, minutes: i64| json!({"name": name, "currency": currency, "importance": importance, "timestamp": now + minutes * 60});
    let dir = std::env::temp_dir().join(format!("hub-news-{now}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("news_calendar.json"),
        json!({"updated_ts": now, "events": [
            event("Payrolls", "USD", "high", 40),
            event("Sentiment", "USD", "low", 10),
            event("Rate decision", "JPY", "high", 2),
        ]})
        .to_string(),
    )
    .unwrap();
    t.hub.news.attach_dir(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    let (_, r) = t.call("GET", path, Some(&a), None).await;
    let near = |k: &str| r["nearest"][k].as_f64().unwrap().round();
    assert_eq!(
        (&r["ok"], near("high"), near("any")),
        (&json!(true), 40.0, 10.0),
        "{r}"
    );
    let (_, all) = t.call("GET", "/v1/market/calendar", Some(&a), None).await;
    assert_eq!(
        (all["events"].as_array().unwrap().len(), &all["nearest"]),
        (3, &Value::Null)
    );
}

/// A broker no one has uploaded a profile for: the member finds its server in
/// the public directory, and the hub builds the connection from that.
#[tokio::test]
async fn any_brokers_server_can_be_found_and_used_without_an_uploaded_profile() {
    let t = start().await;
    let (_, a) = t.user(JT, "a@x.io", "customer").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let answer = json!({"result": [{"company": "Raw Trading Ltd", "results": [
        {"name": "ICMarketsSC-Demo", "access": ["a3.example.net:443", "a4.example.net:1950"]},
        {"name": "ICMarketsSC-Old", "access": []}]}]})
    .to_string();
    let app = axum::Router::new().route("/", axum::routing::post(move || async move { answer }));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    t.hub
        .mt5_directory
        .set_config(Some(talyon_hub::mt5_directory::DirectoryConfig::new(
            url, "mt5", "test",
        )));

    let search = "/v1/mt5/servers?q=IC%20Markets";
    assert_eq!(t.call("GET", search, None, None).await.0, 401);
    let (s, found) = t.call("GET", search, Some(&a), None).await;
    assert_eq!(s, 200, "{found}");
    assert_eq!(found["brokers"][0]["company"], "Raw Trading Ltd");
    let server = &found["servers"][0];
    assert_eq!(server["name"], "ICMarketsSC-Demo");
    assert_eq!(server["mode"], "demo");
    let (_, blank) = t.call("GET", "/v1/mt5/servers?q=", Some(&a), None).await;
    assert!(!blank["suggested"].as_array().unwrap().is_empty());
    assert_eq!(blank["servers"], json!([]));

    let mut ids = Vec::new();
    for (login, server) in [
        (7001, "icmarketssc-demo"),
        (7002, "ICMarketsSC-Old"),
        (7003, "Nobody-Demo"),
    ] {
        let (_, r) = t
            .call(
                "POST",
                "/v1/accounts",
                Some(&a),
                Some(json!({"login": login, "server": server, "mode": "demo"})),
            )
            .await;
        ids.push(r["account"]["id"].as_i64().unwrap());
    }
    let profile = |id: i64| format!("/v1/accounts/{id}/native-profile");
    let (s, bundle) = t.call("GET", &profile(ids[0]), Some(&a), None).await;
    assert_eq!(s, 200, "{bundle}");
    assert_eq!(
        bundle["profile"]["account"],
        json!({"login": 7001, "mode": "demo", "server": "ICMarketsSC-Demo"}),
        "the broker's own spelling, which its login compares exactly"
    );
    assert!(
        bundle.to_string().contains("a4.example.net:1950"),
        "{bundle}"
    );
    for id in [ids[1], ids[2]] {
        let (s, r) = t.call("GET", &profile(id), Some(&a), None).await;
        assert!((400..600).contains(&s), "{s} {r}");
    }
}

#[tokio::test]
async fn native_profiles_are_per_brand_and_go_only_to_the_accounts_owner() {
    let t = start().await;
    let (_, staff) = t.user(JT, "staff@x.io", "staff").await;
    let (_, a) = t.user(JT, "a@x.io", "customer").await;
    let (_, b) = t.user(JT, "b@x.io", "customer").await;
    let (_, other) = t.user(TMT, "o@x.io", "customer").await;
    let upload = json!({"broker": "Vantage", "address": "mt5.example.net:443",
        "profile": {"client_build": 6182, "server_build": 5200, "environment": "compat-metadata",
                    "account": {"login": 42, "mode": "demo", "server": "VantageMarkets-Demo"}}});
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/native-profiles",
            Some(&a),
            Some(upload.clone())
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/native-profiles",
            Some(&staff),
            Some(upload.clone())
        )
        .await
        .0,
        400
    );
    let (s, r) = t
        .call(
            "POST",
            "/v1/admin/native-profiles?expect_absent=true",
            Some(&staff),
            Some(upload.clone()),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/native-profiles?expect_absent=true",
            Some(&staff),
            Some(upload)
        )
        .await
        .0,
        409
    );
    let (_, list) = t
        .call("GET", "/v1/admin/native-profiles", Some(&staff), None)
        .await;
    assert!(
        !list.to_string().contains("compat-metadata"),
        "listing shows metadata only"
    );
    let stored: Vec<u8> = t
        .hub
        .db
        .lock()
        .unwrap()
        .query_row(
            q(
                "SELECT ciphertext FROM native_profiles",
                "SELECT VALUE ciphertext FROM native_profiles",
            ),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        !stored.windows(15).any(|w| w == b"compat-metadata"),
        "encrypted at rest"
    );

    let add = |login: i64, server: &str| json!({"login": login, "server": server, "mode": "demo"});
    let mine = t
        .call(
            "POST",
            "/v1/accounts",
            Some(&a),
            Some(add(5555, "VantageMarkets-Demo")),
        )
        .await
        .1["account"]["id"]
        .as_i64()
        .unwrap();
    let no_profile = t
        .call(
            "POST",
            "/v1/accounts",
            Some(&a),
            Some(add(5556, "VantageMarkets-Live")),
        )
        .await
        .1["account"]["id"]
        .as_i64()
        .unwrap();
    let other_brand = t
        .call(
            "POST",
            "/v1/accounts",
            Some(&other),
            Some(add(5555, "VantageMarkets-Demo")),
        )
        .await
        .1["account"]["id"]
        .as_i64()
        .unwrap();

    let resp = t
        .http
        .get(format!("{}/v1/accounts/{mine}/native-profile", t.base))
        .bearer_auth(&a)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["cache-control"], "no-store");
    let bundle: Value = resp.json().await.unwrap();
    assert_eq!(bundle["address"], "mt5.example.net:443");
    assert_eq!(
        bundle["profile"]["account"],
        json!({"login": 5555, "mode": "demo", "server": "VantageMarkets-Demo"})
    );
    assert_eq!(bundle["profile"]["client_build"], 6182);

    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/accounts/{mine}/native-profile"),
            Some(&b),
            None
        )
        .await
        .0,
        404,
        "not someone else's"
    );
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/accounts/{mine}/native-profile"),
            None,
            None
        )
        .await
        .0,
        401
    );
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/accounts/{no_profile}/native-profile"),
            Some(&a),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/accounts/{other_brand}/native-profile"),
            Some(&other),
            None
        )
        .await
        .0,
        404,
        "another brand's profile is not this brand's"
    );
    let (_, audit) = t.call("GET", "/v1/admin/audit", Some(&staff), None).await;
    assert!(
        !audit.to_string().contains("compat-metadata"),
        "the profile never reaches the log"
    );
    let version = list["profiles"][0]["updated_ms"].as_i64().unwrap();
    let delete =
        format!("/v1/admin/native-profiles/VantageMarkets-Demo?expected_updated_ms={version}");
    assert_eq!(
        t.call(
            "DELETE",
            "/v1/admin/native-profiles/VantageMarkets-Demo",
            Some(&staff),
            None
        )
        .await
        .0,
        400
    );
    assert_eq!(t.call("DELETE", &delete, Some(&a), None).await.0, 403);
    assert_eq!(t.call("DELETE", &delete, Some(&staff), None).await.0, 200);
    assert_eq!(t.call("DELETE", &delete, Some(&staff), None).await.0, 409);
    let replacement = json!({"server":"VantageMarkets-Demo","broker":"Vantage","address":"mt5.example.net:443","client_build":6182,"server_build":5300,"environment":"new-compat-metadata"});
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/native-profiles?expect_absent=true",
            Some(&staff),
            Some(replacement.clone())
        )
        .await
        .0,
        200
    );
    let (_, recreated) = t
        .call("GET", "/v1/admin/native-profiles", Some(&staff), None)
        .await;
    assert!(recreated["profiles"][0]["updated_ms"].as_i64().unwrap() > version);
    assert_eq!(t.call("DELETE", &delete, Some(&staff), None).await.0, 409);
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/native-profiles?expected_updated_ms={version}"),
            Some(&staff),
            Some(replacement)
        )
        .await
        .0,
        409
    );
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/accounts/{mine}/native-profile"),
            Some(&a),
            None
        )
        .await
        .1["profile"]["server_build"],
        5300
    );
}

#[tokio::test]
async fn stale_chart_reviews_cannot_overwrite_drawings_settings_or_deletions() {
    let t = start().await;
    let (_, member) = t.user(JT, "review@x.io", "customer").await;
    let (status, created) = t
        .call(
            "POST",
            "/v1/charts",
            Some(&member),
            Some(json!({"symbol":"XAUUSD","visibility":"private"})),
        )
        .await;
    assert_eq!(status, 200, "{created}");
    let id = created["chart"]["id"].as_i64().unwrap();
    let original = created["chart"]["version"].as_i64().unwrap();
    let drawing_path = format!("/v1/charts/{id}/drawings/level");
    assert_eq!(
        t.call("PUT", &drawing_path, Some(&member), Some(level(4390.0)))
            .await
            .0,
        400
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("{drawing_path}?expected_version=0"),
            Some(&member),
            Some(level(4390.0))
        )
        .await
        .0,
        400
    );
    let reviewed_drawing = format!("{drawing_path}?expected_version={original}");
    let (status, saved) = t
        .call("PUT", &reviewed_drawing, Some(&member), Some(level(4390.0)))
        .await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(
        t.call("PUT", &reviewed_drawing, Some(&member), Some(level(4400.0)))
            .await
            .0,
        409
    );
    assert_eq!(
        t.call("DELETE", &reviewed_drawing, Some(&member), None)
            .await
            .0,
        409
    );
    let reviewed_chart = format!("/v1/charts/{id}?expected_version={original}");
    assert_eq!(
        t.call(
            "PATCH",
            &reviewed_chart,
            Some(&member),
            Some(json!({"timeframe":"M5"}))
        )
        .await
        .0,
        409
    );
    assert_eq!(
        t.call("DELETE", &reviewed_chart, Some(&member), None)
            .await
            .0,
        409
    );
    let (_, current) = t
        .call("GET", &format!("/v1/charts/{id}"), Some(&member), None)
        .await;
    assert_eq!(current["version"], saved["version"]);
    assert_eq!(current["drawings"][0], saved["drawing"]);
    assert_eq!(current["chart"]["timeframe"], "H1");
    assert_eq!(
        t.call(
            "DELETE",
            &t.chart_review_path(id, "/drawings/level"),
            Some(&member),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call("DELETE", &t.chart_review_path(id, ""), Some(&member), None)
            .await
            .0,
        200
    );
}

#[tokio::test]
async fn a_rolled_back_chart_change_never_reaches_live_subscribers() {
    let t = start().await;
    let (member_id, member) = t.user(JT, "commit@x.io", "customer").await;
    let (_, created) = t
        .call(
            "POST",
            "/v1/charts",
            Some(&member),
            Some(json!({"symbol":"XAUUSD","visibility":"private"})),
        )
        .await;
    let id = created["chart"]["id"].as_i64().unwrap();
    let (_, mut receiver) = t.hub.fanout.register(member_id, "chart-commit-test");
    // SQLite fails the change at COMMIT (a deferred foreign key): a conflict.
    // SurrealDB has no deferred checks, so its markup write itself fails,
    // inside the same transaction: an error mid-change. Whichever engine
    // answers reads decides the status; the change is undone either way.
    let sqlite = !matches!(
        std::env::var("GD_HUB_TEST_DB").as_deref(),
        Ok("surreal" | "dual-surreal-reads")
    );
    // One statement a call: dual mode runs a batch's first statement only on SQLite.
    {
        let c = t.hub.db.lock().unwrap();
        c.execute_batch(q(
            "CREATE TABLE chart_commit_parent (id INTEGER PRIMARY KEY);",
            "RETURN NONE",
        ))
        .unwrap();
        c.execute_batch(q("CREATE TABLE chart_commit_child (id INTEGER REFERENCES chart_commit_parent(id) DEFERRABLE INITIALLY DEFERRED);", "RETURN NONE"))
            .unwrap();
        c.execute_batch(q(
            "CREATE TRIGGER fail_chart_commit AFTER INSERT ON markup BEGIN INSERT INTO chart_commit_child VALUES (1); END;",
            "DEFINE EVENT fail_chart_commit ON TABLE markup WHEN $event = 'CREATE' THEN { THROW 'forced chart commit failure' }",
        ))
        .unwrap();
    }
    let path = t.chart_review_path(id, "/drawings/level");
    assert_eq!(
        t.call("PUT", &path, Some(&member), Some(level(4390.0)))
            .await
            .0,
        if sqlite { 409 } else { 500 }
    );
    let (_, current) = t
        .call("GET", &format!("/v1/charts/{id}"), Some(&member), None)
        .await;
    assert_eq!(current["version"], created["chart"]["version"]);
    assert_eq!(current["drawings"], json!([]));
    assert!(
        receiver.try_recv().is_err(),
        "rolled-back markup must never be published"
    );
    t.hub
        .db
        .lock()
        .unwrap()
        .execute_batch(q(
            "DROP TRIGGER fail_chart_commit;",
            "REMOVE EVENT fail_chart_commit ON TABLE markup",
        ))
        .unwrap();
    assert_eq!(
        t.call("PUT", &path, Some(&member), Some(level(4390.0)))
            .await
            .0,
        200
    );
    assert!(matches!(
        receiver.try_recv().unwrap(),
        talyon_hub::fanout::Frame::Live(_)
    ));
    assert!(receiver.try_recv().is_err());
}

#[tokio::test]
async fn the_last_owner_stays_and_disabling_a_user_ends_access() {
    let t = start().await;
    let (owner_id, owner) = t.user(TMT, "owner@x.io", "owner").await;
    let (_, staff) = t.user(TMT, "staff@x.io", "staff").await;
    let role = |r: &str| json!({"role": r});
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{owner_id}/role"),
            Some(&owner),
            Some(role("admin"))
        )
        .await
        .0,
        409,
        "the last owner cannot step down"
    );
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/users/{owner_id}"),
            Some(&owner),
            Some(json!({"status": "disabled"}))
        )
        .await
        .0,
        409
    );
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/users/{owner_id}"),
            Some(&staff),
            Some(json!({"status": "disabled"}))
        )
        .await
        .0,
        403,
        "staff are below the owner"
    );
    // With a second owner, the first may step down.
    let (second, _) = t.user(TMT, "owner2@x.io", "owner").await;
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{owner_id}/role"),
            Some(&owner),
            Some(role("admin"))
        )
        .await
        .0,
        200
    );
    let (_, second_tok) = t.login(TMT, "owner2@x.io", "password-1234").await;
    let second_tok = second_tok["access_token"].as_str().unwrap().to_string();
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{second}/role"),
            Some(&second_tok),
            Some(role("admin"))
        )
        .await
        .0,
        409,
        "now the second is the last"
    );

    let (s, r) = t
        .call(
            "POST",
            "/v1/admin/users",
            Some(&staff),
            Some(json!({"email": "client@x.io"})),
        )
        .await;
    assert_eq!(s, 200);
    assert!(r["temporary_password"].as_str().unwrap().len() >= 12);
    let cid = r["user"]["id"].as_i64().unwrap();
    let (_, l) = t
        .login(
            TMT,
            "client@x.io",
            r["temporary_password"].as_str().unwrap(),
        )
        .await;
    let tok = l["access_token"].as_str().unwrap().to_string();
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/users/{cid}"),
            Some(&staff),
            Some(json!({"status": "disabled"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(t.call("GET", "/v1/me", Some(&tok), None).await.0, 401);
}

/// Every route declares its access; every route that is not on the explicit
/// allowlist needs a capability, and the guard refuses a signed-in user
/// without it (and anyone not signed in) before the handler runs.
#[tokio::test]
async fn every_route_declares_its_access_and_the_guard_enforces_it() {
    use talyon_hub::api::{Access, OPEN_ROUTES};
    let t = start().await;
    let table = talyon_hub::api::routes(t.hub.clone()).table;
    for (method, path, access) in &table {
        let listed = OPEN_ROUTES.contains(&(method.as_str(), *path));
        match access {
            Access::Cap(_) => assert!(
                !listed,
                "{method} {path} needs a capability but is on the open list"
            ),
            other => assert!(
                listed,
                "{method} {path} is {other:?} without a capability and not on the open list"
            ),
        }
    }
    for open in OPEN_ROUTES {
        assert!(
            table.iter().any(|(m, p, _)| (m.as_str(), *p) == *open),
            "{open:?} is on the open list but not a route"
        );
    }
    let (_, customer) = t.user(TMT, "c@x.io", "customer").await;
    let (_, jt_staff) = t.user(JT, "s@x.io", "staff").await;
    let mut checked = 0;
    for (method, path, access) in &table {
        let Access::Cap(cap) = access else { continue };
        let url = path
            .replace(":id", "1")
            .replace(":channel", "1")
            .replace(":device", "1")
            .replace(":tenant", TMT)
            .replace(":key", "staff")
            .replace(":server", "x");
        let send = |token: Option<&str>| {
            let mut req = t
                .http
                .request(method.clone(), format!("{}{url}", t.base))
                .header("content-type", "application/json")
                .body("{}");
            if let Some(tok) = token {
                req = req.bearer_auth(tok);
            }
            req.send()
        };
        assert_eq!(
            send(None).await.unwrap().status(),
            401,
            "{method} {path} without a token"
        );
        assert_eq!(
            send(Some(&customer)).await.unwrap().status(),
            403,
            "{method} {path} ({}) for a customer",
            cap.name()
        );
        if cap.scope() == talyon_hub::caps::Scope::Platform {
            assert_eq!(
                send(Some(&jt_staff)).await.unwrap().status(),
                403,
                "{method} {path} for the platform tenant's staff"
            );
        }
        checked += 1;
    }
    assert!(checked > 30, "only {checked} capability routes");
}

#[tokio::test]
async fn account_config_two_way_sync_is_isolated_and_targetable() {
    let t = start().await;
    let (_, owner) = t.user(JT, "owner-cfg@test.invalid", "owner").await;
    let (u1, tok1) = t.user(JT, "alice-cfg@test.invalid", "customer").await;
    let (_, tok2) = t.user(JT, "bob-cfg@test.invalid", "customer").await;

    let (st, a1) = t
        .call(
            "POST",
            "/v1/accounts",
            Some(&tok1),
            Some(json!({"login": 10000001, "server": "Vantage-Demo", "mode": "demo"})),
        )
        .await;
    assert_eq!(st, 200);
    let a1_id = a1["account"]["id"].as_i64().unwrap();
    let (st, a2) = t
        .call(
            "POST",
            "/v1/accounts",
            Some(&tok1),
            Some(json!({"login": 10000003, "server": "Vantage-Live 6", "mode": "real"})),
        )
        .await;
    assert_eq!(st, 200);
    let a2_id = a2["account"]["id"].as_i64().unwrap();

    // An account no app has opened yet says what it runs on, so the website can change it.
    let (st, fresh) = t
        .call(
            "GET",
            &format!("/v1/accounts/{a2_id}/config"),
            Some(&tok1),
            None,
        )
        .await;
    assert_eq!((st, fresh["config"]["version"].as_i64()), (200, Some(0)));
    assert!(fresh["defaults"]["max_quote_age_ms"].is_number());

    // Another user cannot read or write Alice's account config.
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/accounts/{a2_id}/config"),
            Some(&tok2),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/accounts/{a2_id}/config"),
            Some(&tok2),
            Some(json!({"settings": {"signal_daily_loss_pct": 5.0}}))
        )
        .await
        .0,
        404
    );

    // Owner targets ONLY a2 via admin endpoint; secrets are stripped and a1 stays v0.
    let (st, pushed) = t
        .call(
            "PUT",
            &format!("/v1/admin/accounts/{a2_id}/config"),
            Some(&owner),
            Some(json!({
                "force": true,
                "note": "Small live account best-fit setup",
                "settings": {
                    "signal_daily_loss_pct": 6.0,
                    "transport": {"password": "never-stored"},
                    "ai": {"api_key": "sk-never"}
                },
                "rulebook": [{"metric": "daily_loss_pct", "limit": 6.0}]
            })),
        )
        .await;
    assert_eq!(st, 200);
    assert_eq!(pushed["config"]["version"], 1);
    assert_eq!(pushed["config"]["updated_by"], "admin");
    assert!(pushed["config"]["settings"].get("transport").is_none());
    assert!(pushed["config"]["settings"].get("ai").is_none());
    assert_eq!(pushed["config"]["settings"]["signal_daily_loss_pct"], 6.0);

    // a1 is completely untouched (still version 0).
    let (st, a1_cfg) = t
        .call(
            "GET",
            &format!("/v1/accounts/{a1_id}/config"),
            Some(&tok1),
            None,
        )
        .await;
    assert_eq!(st, 200);
    assert_eq!(a1_cfg["config"]["version"], 0);

    // Alice's phone with stale base_version=0 gets 409 Conflict carrying v1 so she pulls first.
    let (st, conflict) = t
        .call(
            "PUT",
            &format!("/v1/accounts/{a2_id}/config"),
            Some(&tok1),
            Some(json!({"base_version": 0, "settings": {"signal_daily_loss_pct": 25.0}})),
        )
        .await;
    assert_eq!(st, 409);
    assert_eq!(conflict["error"], "version_conflict");
    assert_eq!(conflict["current"]["version"], 1);

    // Once Alice syncs to v1, her client push with base_version=1 advances to v2 cleanly.
    let (st, v2) = t
        .call(
            "PUT",
            &format!("/v1/accounts/{a2_id}/config"),
            Some(&tok1),
            Some(json!({"base_version": 1, "settings": {"signal_daily_loss_pct": 5.0}})),
        )
        .await;
    assert_eq!(st, 200);
    assert_eq!(v2["config"]["version"], 2);
    assert_eq!(v2["config"]["updated_by"], "client");
    assert_eq!(v2["config"]["rulebook"][0]["limit"], 6.0);
    let _ = u1;
}

#[tokio::test]
async fn member_creation_returns_the_exact_new_identity_when_search_is_saturated() {
    let t = start().await;
    let (_, staff) = t
        .user(TMT, "member-create-staff@test.invalid", "staff")
        .await;
    let email = "member-returned@test.invalid";
    {
        let c = t.hub.db.lock().unwrap();
        for i in 0..500 {
            store::create_user(
                &c,
                TMT,
                &format!("match-{i}@test.invalid"),
                &format!("Search match {email}"),
                "synthetic-unused-hash",
                "customer",
            )
            .unwrap();
        }
        store::create_user(
            &c,
            JT,
            email,
            "Other brand",
            "synthetic-unused-hash",
            "customer",
        )
        .unwrap();
    }
    let(status,reply)=t.call("POST","/v1/admin/members",Some(&staff),Some(json!({"name":"Created member","email":" MEMBER-RETURNED@TEST.INVALID ","whatsapp":"+44 7700 900321","telegram":"@new_member","accounts":[900123]}))).await;
    assert_eq!(status, 200);
    let id = reply["member"]["id"].as_i64().unwrap();
    let exact = store::user_by_email(&t.hub.db.lock().unwrap(), TMT, email)
        .unwrap()
        .unwrap();
    assert_eq!(id, exact.id);
    assert_eq!(reply["member"]["tenant_id"], TMT);
    assert_eq!(reply["member"]["email"], email);
    assert_eq!(reply["member"]["name"], "Created member");
    assert_eq!(reply["member"]["whatsapp"], "+447700900321");
    assert_eq!(reply["member"]["telegram"], "new_member");
    assert_eq!(reply["member"]["accounts"][0]["user_id"], id);
    assert_eq!(reply["member"]["accounts"][0]["tenant_id"], TMT);
    let wildcard = talyon_hub::members::list(&t.hub.db.lock().unwrap(), TMT, email).unwrap();
    assert_eq!(wildcard.len(), 500);
    assert!(
        wildcard.iter().all(|member| member.user.id != id),
        "bounded search deliberately excludes the newly created member"
    );
    assert!(
        talyon_hub::members::get(&t.hub.db.lock().unwrap(), JT, id)
            .unwrap()
            .is_none()
    );
    let password = reply["temporary_password"].as_str().unwrap();
    let (status, login) = t.login(TMT, email, password).await;
    assert_eq!(status, 200);
    assert_eq!(
        login["user"]["id"], id,
        "temporary password is bound to the returned new member"
    );
}

#[tokio::test]
async fn installed_app_cors_is_exact_opt_in_and_never_authorises_requests() {
    let origin = format!("isolated-app://{}", "a".repeat(56));
    let other = format!("isolated-app://{}", "b".repeat(56));
    let disabled = start().await;
    let response = disabled
        .http
        .request(reqwest::Method::OPTIONS, format!("{}/v1/me", disabled.base))
        .header("Origin", &origin)
        .header("Access-Control-Request-Method", "GET")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    assert!(
        !response
            .headers()
            .contains_key("access-control-allow-origin")
    );
    let t = start_with_options(vec![origin.clone().try_into().unwrap()]).await;
    let response = t
        .http
        .request(
            reqwest::Method::OPTIONS,
            format!("{}/v1/me/password", t.base),
        )
        .header("Origin", &origin)
        .header("Access-Control-Request-Method", "POST")
        .header(
            "Access-Control-Request-Headers",
            "Authorization, Content-Type, X-Tenant",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 204);
    assert_eq!(response.headers()["access-control-allow-origin"], origin);
    assert_eq!(
        response.headers()["access-control-allow-headers"],
        "authorization, content-type, x-tenant"
    );
    assert!(
        !response
            .headers()
            .contains_key("access-control-allow-credentials")
    );
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(
        response.headers()["vary"]
            .to_str()
            .unwrap()
            .contains("Origin")
    );
    for (requested_origin, method, headers) in [
        (&other, "GET", "authorization"),
        (&origin, "TRACE", "authorization"),
        (&origin, "GET", "x-arbitrary"),
        (&format!("{origin}/"), "GET", "authorization"),
    ] {
        let response = t
            .http
            .request(reqwest::Method::OPTIONS, format!("{}/v1/me", t.base))
            .header("Origin", requested_origin)
            .header("Access-Control-Request-Method", method)
            .header("Access-Control-Request-Headers", headers)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert!(
            !response
                .headers()
                .contains_key("access-control-allow-origin")
        );
    }
    let response = t
        .http
        .request(reqwest::Method::OPTIONS, format!("{}/v1/me", t.base))
        .header("Origin", &origin)
        .header("Origin", &origin)
        .header("Access-Control-Request-Method", "GET")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403, "ambiguous origin header is refused");
    let response = t
        .http
        .get(format!("{}/v1/me", t.base))
        .header("Origin", &origin)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401, "CORS grants no identity");
    assert_eq!(response.headers()["access-control-allow-origin"], origin);
    let (member, token) = t.user(JT, "installed-cors@test.invalid", "customer").await;
    for path in [
        "/v1/trading",
        "/v1/trading/connect",
        "/v1/%74rading/connect",
        "/v1/%2574rading/connect",
        "/v1/journals/%2e%2e/trading/connect",
    ] {
        let response = t
            .http
            .get(format!("{}{path}", t.base))
            .header("Origin", &origin)
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            403,
            "installed broker route denied: {path}"
        );
        assert!(
            !response
                .headers()
                .contains_key("access-control-allow-origin")
        );
        let response = t
            .http
            .request(reqwest::Method::OPTIONS, format!("{}{path}", t.base))
            .header("Origin", &origin)
            .header("Access-Control-Request-Method", "POST")
            .header(
                "Access-Control-Request-Headers",
                "authorization, content-type",
            )
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert!(
            !response
                .headers()
                .contains_key("access-control-allow-origin")
        );
    }
    let response = t
        .http
        .get(format!("{}/v1/trading/connect", t.base))
        .header("Origin", &t.base)
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        405,
        "ordinary same-origin method routing is unchanged"
    );
    let response = t
        .http
        .post(format!("{}/v1/trading/connect", t.base))
        .header("Origin", &origin)
        .bearer_auth(&token)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        403,
        "installed POST is denied before connect input or execution"
    );
    assert!(
        !response
            .headers()
            .contains_key("access-control-allow-origin")
    );
    let response = t
        .http
        .get(format!("{}/v1/me", t.base))
        .header("Origin", &origin)
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["access-control-allow-origin"], origin);
    assert_eq!(
        response.json::<Value>().await.unwrap()["user"]["id"],
        member
    );
    let response = t
        .http
        .get(format!("{}/v1/admin/users", t.base))
        .header("Origin", &origin)
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403, "CORS grants no capability");
    assert_eq!(response.headers()["access-control-allow-origin"], origin);
    for requested_origin in [&other, &t.base] {
        let response = t
            .http
            .get(format!("{}/v1/me", t.base))
            .header("Origin", requested_origin)
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            200,
            "normal same-origin API access is unchanged"
        );
        assert!(
            !response
                .headers()
                .contains_key("access-control-allow-origin")
        );
        assert!(
            response
                .headers()
                .get_all("vary")
                .iter()
                .any(|v| v == "Origin")
        );
    }
}

#[tokio::test]
async fn nobody_grants_what_they_lack_or_touches_a_role_above_their_own() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@x.io", "owner").await;
    let (admin_id, admin) = t.user(TMT, "admin@x.io", "admin").await;
    let (owner_id, _) = (
        store::user_by_email(&t.hub.db.lock().unwrap(), TMT, "owner@x.io")
            .unwrap()
            .unwrap()
            .id,
        (),
    );
    let (cust_id, _) = t.user(TMT, "c@x.io", "customer").await;
    // The owner makes a "helper" who can manage roles and promote, and grant channels.
    let helper_caps = json!([
        "roles.manage",
        "users.promote",
        "users.view",
        "users.manage",
        "accounts.view",
        "channels.grant"
    ]);
    let (s, r) = t
        .call(
            "POST",
            "/v1/admin/roles",
            Some(&owner),
            Some(json!({"key": "helper", "name": "Helper", "capabilities": helper_caps})),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    let (helper_id, helper) = t.user(TMT, "h@x.io", "helper").await;

    let new_role = |key: &str, caps: Value| json!({"key": key, "name": key, "capabilities": caps});
    // Granting a capability you lack.
    let (s, r) = t
        .call(
            "POST",
            "/v1/admin/roles",
            Some(&helper),
            Some(new_role("snoop", json!(["accounts.view", "audit.view"]))),
        )
        .await;
    assert_eq!(s, 403, "{r}");
    assert!(r["error"].as_str().unwrap().contains("audit.view"));
    // A subset of your own is fine.
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/roles",
            Some(&helper),
            Some(new_role(
                "verifier",
                json!(["accounts.view", "channels.grant"])
            ))
        )
        .await
        .0,
        200
    );
    // Editing a role above your own, or adding to your own role what you lack.
    assert_eq!(
        t.call(
            "PATCH",
            "/v1/admin/roles/admin",
            Some(&helper),
            Some(json!({"capabilities": ["accounts.view"]}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PATCH",
            "/v1/admin/roles/helper",
            Some(&helper),
            Some(json!({"capabilities": ["audit.view"]}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PATCH",
            "/v1/admin/roles/owner",
            Some(&owner),
            Some(json!({"name": "Boss"}))
        )
        .await
        .0,
        403,
        "the owner role is fixed"
    );
    assert_eq!(
        t.call("DELETE", "/v1/admin/roles/staff", Some(&owner), None)
            .await
            .0,
        403,
        "built-ins stay"
    );
    // Assigning a role above your own, promoting yourself, touching someone above you.
    let role = |r: &str| json!({"role": r});
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{cust_id}/role"),
            Some(&helper),
            Some(role("admin"))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{helper_id}/role"),
            Some(&helper),
            Some(role("admin"))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{helper_id}/role"),
            Some(&helper),
            Some(role("owner"))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{admin_id}/role"),
            Some(&helper),
            Some(role("customer"))
        )
        .await
        .0,
        403,
        "the admin is above the helper"
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{cust_id}/role"),
            Some(&helper),
            Some(role("verifier"))
        )
        .await
        .0,
        200
    );
    // An admin holds every brand capability yet is still below the owner.
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{owner_id}/role"),
            Some(&admin),
            Some(role("customer"))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{cust_id}/role"),
            Some(&admin),
            Some(role("owner"))
        )
        .await
        .0,
        403
    );
    // A brand's role cannot hold a platform capability, even from its owner.
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/roles",
            Some(&owner),
            Some(new_role("xx", json!(["tenants.manage"])))
        )
        .await
        .0,
        403
    );
    // A role in use is not deleted; an unused custom role is.
    assert_eq!(
        t.call("DELETE", "/v1/admin/roles/verifier", Some(&owner), None)
            .await
            .0,
        409
    );
    t.call(
        "PUT",
        &format!("/v1/admin/users/{cust_id}/role"),
        Some(&owner),
        Some(role("customer")),
    )
    .await;
    assert_eq!(
        t.call("DELETE", "/v1/admin/roles/verifier", Some(&owner), None)
            .await
            .0,
        200
    );
    // The role sign-up hands out stays empty, even for the owner.
    assert_eq!(
        t.call(
            "PATCH",
            "/v1/admin/roles/customer",
            Some(&owner),
            Some(json!({"capabilities": ["channels.grant"]}))
        )
        .await
        .0,
        403
    );
    // Every change is audited.
    let (_, audit) = t.call("GET", "/v1/admin/audit", Some(&owner), None).await;
    let actions: Vec<&str> = audit["audit"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["action"].as_str().unwrap())
        .collect();
    for a in ["role.create", "user.role", "role.delete"] {
        assert!(actions.contains(&a), "{a} missing from {actions:?}");
    }
}

#[tokio::test]
async fn a_demotion_takes_effect_on_the_next_request() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@x.io", "owner").await;
    let (staff_id, staff) = t.user(TMT, "staff@x.io", "staff").await;
    assert_eq!(
        t.call("GET", "/v1/admin/accounts", Some(&staff), None)
            .await
            .0,
        200
    );
    let (_, mine) = t
        .call("GET", "/v1/me/capabilities", Some(&staff), None)
        .await;
    assert_eq!(mine["member_id"], staff_id.to_string());
    assert!(
        mine["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("accounts.view"))
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{staff_id}/role"),
            Some(&owner),
            Some(json!({"role": "customer"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call("GET", "/v1/admin/accounts", Some(&staff), None)
            .await
            .0,
        403,
        "the same token, the next request"
    );
    let (_, mine) = t
        .call("GET", "/v1/me/capabilities", Some(&staff), None)
        .await;
    assert_eq!(mine["capabilities"], json!([]));
    assert_eq!(mine["member_id"], staff_id.to_string());
    // Taking a capability off the role does the same for everyone holding it.
    let (_, other_staff) = t.user(TMT, "staff2@x.io", "staff").await;
    assert_eq!(
        t.call("GET", "/v1/admin/users", Some(&other_staff), None)
            .await
            .0,
        200
    );
    t.call(
        "PATCH",
        "/v1/admin/roles/staff",
        Some(&owner),
        Some(json!({"capabilities": ["accounts.view"]})),
    )
    .await;
    assert_eq!(
        t.call("GET", "/v1/admin/users", Some(&other_staff), None)
            .await
            .0,
        403
    );
    assert_eq!(
        t.call("GET", "/v1/admin/accounts", Some(&other_staff), None)
            .await
            .0,
        200
    );
}

#[tokio::test]
async fn a_custom_role_can_grant_channels_without_seeing_the_audit_log() {
    let t = start().await;
    t.channel(&[(TMT, "grant")]);
    let (_, owner) = t.user(TMT, "owner@x.io", "owner").await;
    let (cust_id, _) = t.user(TMT, "c@x.io", "customer").await;
    let (s, _) = t.call("POST", "/v1/admin/roles", Some(&owner), Some(json!({
        "key": "grant_desk", "name": "Grant desk", "capabilities": ["accounts.view", "channels.grant"]}))).await;
    assert_eq!(s, 200);
    let (_, desk) = t.user(TMT, "desk@x.io", "grant_desk").await;
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{cust_id}/grants/{CH}"),
            Some(&desk),
            Some(json!({"allow": true}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call("GET", "/v1/admin/audit", Some(&desk), None).await.0,
        403
    );
    assert_eq!(
        t.call("GET", "/v1/admin/users", Some(&desk), None).await.0,
        403
    );
    let (_, mine) = t
        .call("GET", "/v1/me/capabilities", Some(&desk), None)
        .await;
    assert_eq!(
        mine["capabilities"],
        json!(["accounts.view", "channels.grant"])
    );
    assert_eq!(mine["role"], "grant_desk");
    let (_, all) = t.call("GET", "/v1/capabilities", Some(&desk), None).await;
    assert!(
        all["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "tenants.manage" && c["scope"] == "platform")
    );
}

#[tokio::test]
async fn the_platform_owner_acts_inside_another_brand_and_nobody_else_can() {
    let t = start().await;
    let platform = t.platform().await;
    let (tmt_owner_id, tmt_owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    t.channel(&[(TMT, "grant")]);
    let (cust_id, _) = t.user(TMT, "c@tmt.io", "customer").await;
    let (_, jt_admin) = t.user(JT, "admin@jt.io", "admin").await;
    let jt_admin_id = store::user_by_email(&t.hub.db.lock().unwrap(), JT, "admin@jt.io")
        .unwrap()
        .unwrap()
        .id;

    let (_, mine) = t
        .call("GET", "/v1/me/capabilities", Some(&platform), None)
        .await;
    assert_eq!(
        (
            mine["acts_on_other_brands"].as_bool(),
            mine["tenant"]["platform"].as_bool()
        ),
        (Some(true), Some(true))
    );

    // Inside TMT: users, grants, roles, branding.
    let (s, users) = t
        .req("GET", "/v1/admin/users", Some(&platform), Some(TMT), None)
        .await;
    assert_eq!(s, 200);
    assert!(
        users["users"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| u["tenant_id"] == TMT)
    );
    assert_eq!(
        t.req(
            "PUT",
            &format!("/v1/admin/users/{cust_id}/grants/{CH}"),
            Some(&platform),
            Some(TMT),
            Some(json!({"allow": true}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.req(
            "PUT",
            &format!("/v1/admin/users/{cust_id}/role"),
            Some(&platform),
            Some(TMT),
            Some(json!({"role": "staff"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.req(
            "PUT",
            &format!("/v1/admin/users/{tmt_owner_id}/role"),
            Some(&platform),
            Some(TMT),
            Some(json!({"role": "admin"}))
        )
        .await
        .0,
        409,
        "still TMT's last owner"
    );
    assert_eq!(
        t.req(
            "PATCH",
            "/v1/admin/branding",
            Some(&platform),
            Some(TMT),
            Some(json!({"accent": "#010203"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call("GET", &format!("/v1/tenants/{TMT}"), None, None)
            .await
            .1["accent"],
        "#010203"
    );
    let (_, audit) = t
        .call("GET", "/v1/admin/audit", Some(&tmt_owner), None)
        .await;
    assert!(
        audit.to_string().contains("branding.update"),
        "recorded in TMT's own trail"
    );
    assert_eq!(
        t.req(
            "GET",
            "/v1/admin/users",
            Some(&platform),
            Some("nobrand"),
            None
        )
        .await
        .0,
        404
    );

    // Nobody else crosses: not Talyon' admin, not TMT's owner.
    assert_eq!(
        t.req("GET", "/v1/admin/users", Some(&jt_admin), Some(TMT), None)
            .await
            .0,
        403
    );
    assert_eq!(
        t.req("GET", "/v1/admin/users", Some(&tmt_owner), Some(JT), None)
            .await
            .0,
        403
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{jt_admin_id}/role"),
            Some(&tmt_owner),
            Some(json!({"role": "customer"}))
        )
        .await
        .0,
        404,
        "an id from another brand is not found"
    );
    assert_eq!(
        t.call("GET", "/v1/platform/tenants", Some(&tmt_owner), None)
            .await
            .0,
        403,
        "a brand's owner is not a platform owner"
    );
    // A custom Talyon role with tenants.manage acts in TMT, but below TMT's owner.
    let (s, r) = t.call("POST", "/v1/admin/roles", Some(&platform), Some(json!({
        "key": "brand_ops", "name": "Brand ops", "capabilities": ["tenants.manage", "users.view", "users.promote"]}))).await;
    assert_eq!(s, 200, "{r}");
    let (_, ops) = t.user(JT, "ops@jt.io", "brand_ops").await;
    assert_eq!(
        t.req("GET", "/v1/admin/users", Some(&ops), Some(TMT), None)
            .await
            .0,
        200
    );
    assert_eq!(
        t.req(
            "PUT",
            &format!("/v1/admin/users/{tmt_owner_id}/role"),
            Some(&ops),
            Some(TMT),
            Some(json!({"role": "customer"}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.req("GET", "/v1/admin/accounts", Some(&ops), Some(TMT), None)
            .await
            .0,
        403,
        "tenants.manage is not accounts.view"
    );
}

#[tokio::test]
async fn the_platforms_own_ids_are_not_signal_channels_and_the_old_strategy_channels_retire() {
    let t = start().await;
    // Nothing posted on a platform id is recorded, stored or sent.
    for (id, name) in [
        (-2000000000001i64, "Talyon BTC Strategy"),
        (talyon_hub::ops::STATUS_CHANNEL, "Talyon Desk Status"),
    ] {
        let (s, r) = t
            .call(
                "POST",
                "/signals/inbound",
                Some(INGEST),
                Some(json!({
            "channel_id": id, "channel": name, "message_id": 1, "at_ms": 1_790_000_000_000i64,
            "text": "BTCUSD BUY 84250.00
SL 83800.00
TP 84900.00
(h1_breakout)"})),
            )
            .await;
        assert_eq!(s, 200, "{r}");
        assert_eq!(r["outcome"].as_str(), Some("ignored"), "{r}");
    }
    let (_, owner) = t.user(JT, "owner@talyon.io", "owner").await;
    let (_, page) = t
        .call("GET", "/v1/signals?since=0", Some(&owner), None)
        .await;
    assert_eq!(page["events"].as_array().map(Vec::len), Some(0), "{page}");
    let (_, ch) = t.call("GET", "/v1/channels", Some(&owner), None).await;
    assert!(
        !ch["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == json!(-2000000000001i64)),
        "{ch}"
    );

    // A store from before still holding one, with a post on it: retiring it
    // deletes the channel, its offer and the post, and a second run finds nothing.
    let gold = talyon_hub::ops::RETIRED_CHANNELS[1];
    {
        let c = t.hub.db.lock().unwrap();
        store::put_channel(
            &c,
            &store::Channel {
                id: gold,
                name: "Talyon Gold Strategy".into(),
                default_symbol: "XAUUSD".into(),
                dialect: json!({}),
                enabled: true,
            },
        )
        .unwrap();
        store::offer(&c, JT, gold, "grant", "").unwrap();
        store::put_channel(
            &c,
            &store::Channel {
                id: -101,
                name: "Gold calls".into(),
                default_symbol: "XAUUSD".into(),
                dialect: json!({}),
                enabled: true,
            },
        )
        .unwrap();
        store::insert_event(&c, gold, 1, false, b"h", "call", "{}", 1).unwrap();
    }
    let c = t.hub.db.lock().unwrap();
    assert_eq!(store::retire_channel(&c, gold).unwrap(), (1, 1));
    assert_eq!(
        store::retire_channel(&c, gold).unwrap(),
        (0, 0),
        "running it again changes nothing"
    );
    assert!(store::channel(&c, gold).unwrap().is_none());
    assert!(
        store::channel(&c, -101).unwrap().is_some(),
        "other channels stay"
    );
}

#[tokio::test]
async fn a_service_that_reports_a_fault_reaches_the_owner_as_a_status_notice() {
    let t = start().await;
    let (s, r) = t
        .call(
            "POST",
            "/v1/ingest/heartbeat",
            Some(INGEST),
            Some(json!({"service": "watcher", "ok": false, "detail": "Telegram session refused"})),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    let later = t.hub.now_ms() + 3 * 60_000;
    t.hub.ops.review(t.hub.now_ms());
    let told = t.hub.ops.review(later);
    assert_eq!(told.len(), 1, "{told:?}");
    t.hub.post_status(&told[0].text).unwrap();
    let (_, owner) = t.user(JT, "owner@talyon.io", "owner").await;
    let (_, page) = t
        .call("GET", "/v1/signals?since=0", Some(&owner), None)
        .await;
    let ev = &page["events"][0];
    assert_eq!(ev["kind"].as_str(), Some("status"), "{page}");
    assert_eq!(
        ev["text"].as_str(),
        Some("Telegram watcher is down: Telegram session refused"),
        "{page}"
    );
    let (_, status) = t
        .call("GET", "/v1/platform/status", Some(&owner), None)
        .await;
    assert_eq!(
        status["services"][0]["up"].as_bool(),
        Some(false),
        "{status}"
    );
    let (_, customer) = t.user(JT, "c@talyon.io", "customer").await;
    let (_, theirs) = t
        .call("GET", "/v1/signals?since=0", Some(&customer), None)
        .await;
    assert_eq!(
        theirs["events"].as_array().map(Vec::len),
        Some(0),
        "{theirs}"
    );
}

#[tokio::test]
async fn a_call_is_followed_on_live_prices_into_its_channels_record() {
    let t = start().await;
    let ch = -1001234567890i64;
    {
        let c = t.hub.db.lock().unwrap();
        store::put_channel(
            &c,
            &store::Channel {
                id: ch,
                name: "Gold calls".into(),
                default_symbol: "XAUUSD".into(),
                dialect: json!({}),
                enabled: true,
            },
        )
        .unwrap();
    }
    let now = t.hub.now_ms();
    t.hub.refs.set_live("XAUUSD", 4200.0, now);
    let (s, r) = t
        .call(
            "POST",
            "/signals/inbound",
            Some(INGEST),
            Some(json!({
        "channel_id": ch, "channel": "Gold calls", "message_id": 1, "at_ms": now,
        "text": "XAUUSD BUY 4200.00\nSL 4190.00\nTP 4220.00\n(test)"})),
        )
        .await;
    assert_eq!(r["kind"].as_str(), Some("call"), "{s} {r}");
    // Down to the entry, then up through the target.
    for (i, price) in [4199.0, 4210.0, 4221.0].iter().enumerate() {
        t.hub
            .refs
            .set_live("XAUUSD", *price, now + i as i64 * 5_000);
        t.hub.follow_calls(now + i as i64 * 5_000);
    }
    let (_, owner) = t.user(JT, "owner@talyon.io", "owner").await;
    let (s, page) = t
        .call("GET", "/v1/channels/records?days=7", Some(&owner), None)
        .await;
    assert_eq!(s, 200, "{page}");
    let rec = page["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["channel_id"] == json!(ch))
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        (
            rec["calls"].as_i64(),
            rec["won"].as_i64(),
            rec["win_rate"].as_f64()
        ),
        (Some(1), Some(1), Some(1.0)),
        "{page}"
    );
    assert_eq!(rec["average_r"].as_f64(), Some(2.0), "{page}");
}

#[tokio::test]
async fn a_member_is_removed_and_restored_and_keeps_their_grants() {
    let t = start().await;
    t.channel(&[(JT, "grant")]);
    let (s, reg) = t
        .call(
            "POST",
            "/v1/auth/register",
            None,
            Some(
                json!({"tenant": JT, "email": "m@client.io", "password": "long-enough-pw",
        "name": "Mia", "whatsapp": "+44 7700 900123", "telegram": "@mia_trades"}),
            ),
        )
        .await;
    assert_eq!(s, 200, "{reg}");
    let member = reg["access_token"].as_str().unwrap().to_string();
    let (s, r) = t
        .call(
            "PATCH",
            "/v1/me/profile",
            Some(&member),
            Some(json!({"name": "Mia"})),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(
        (
            r["user"]["whatsapp"].as_str(),
            r["user"]["telegram"].as_str()
        ),
        (Some("+447700900123"), Some("mia_trades")),
        "{r}"
    );
    let (_, owner) = t.user(JT, "owner2@talyon.io", "owner").await;
    t.account(&member, 5001).await;
    let find = |list: &Value| {
        list["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["email"] == "m@client.io")
            .cloned()
            .unwrap()
    };
    let (_, list) = t.call("GET", "/v1/admin/members", Some(&owner), None).await;
    let m = find(&list);
    assert_eq!(
        (m["entitled"].as_bool(), m["accounts"][0]["login"].as_i64()),
        (Some(false), Some(5001)),
        "an account alone entitles nothing: {m}"
    );
    assert!(m["accounts"][0].get("ib_state").is_none(), "{m}");
    let id = m["id"].as_i64().unwrap();
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{id}/grants/{CH}"),
            Some(&owner),
            Some(json!({"allow": true}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        find(
            &t.call("GET", "/v1/admin/members", Some(&owner), None)
                .await
                .1
        )["entitled"],
        true
    );
    let (s, r) = t
        .call(
            "POST",
            &format!("/v1/admin/members/{id}/remove"),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!((s, r["removed"].as_bool()), (200, Some(true)), "{r}");
    assert_eq!(
        find(
            &t.call("GET", "/v1/admin/members", Some(&owner), None)
                .await
                .1
        )["entitled"],
        false
    );
    let (s, r) = t
        .call(
            "POST",
            &format!("/v1/admin/members/{id}/restore"),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!((s, r["restored"].as_bool()), (200, Some(true)), "{r}");
    assert_eq!(
        find(
            &t.call("GET", "/v1/admin/members", Some(&owner), None)
                .await
                .1
        )["entitled"],
        true,
        "restored with the grants kept"
    );
    // Staff add one by hand, with no email: a login is made for them.
    let (s, r) = t
        .call(
            "POST",
            "/v1/admin/members",
            Some(&owner),
            Some(json!({"name": "Ben", "whatsapp": "+447700900456", "accounts": [5002]})),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(
        r["member"]["accounts"][0]["login"].as_i64(),
        Some(5002),
        "{r}"
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/members",
            Some(&owner),
            Some(json!({"name": "Bad", "whatsapp": "07700"}))
        )
        .await
        .0,
        400
    );
    // No bot yet: linking Telegram says so.
    assert_eq!(
        t.call("POST", "/v1/me/telegram/link", Some(&member), None)
            .await
            .0,
        409
    );
}

// ---- shared chart markup ------------------------------------------------------

const T0: i64 = 1_790_000_000;

fn level(price: f64) -> Value {
    json!({"shape": "hline", "points": [[T0, price]], "text": "Support", "colour": "#e0b25c", "alert": true})
}

impl T {
    /// The brand owner sets the brand's switches through the branding screen.
    async fn switches(&self, owner: &str, providers: bool, members: bool, live: bool, copy: bool) {
        let sw = json!({"providers_can_share": providers, "members_can_share": members, "live_streaming": live, "copy_markup": copy,
            "public_scripts": false});
        let (s, b) = self
            .call(
                "PATCH",
                "/v1/admin/branding",
                Some(owner),
                Some(json!({"switches": sw})),
            )
            .await;
        assert_eq!(s, 200, "{b}");
        // Switches left out of the whole set are off (the newer ones default).
        for (k, v) in sw.as_object().unwrap() {
            assert_eq!(b["tenant"]["switches"][k], *v, "{k}");
        }
    }

    /// The brand owner sets the whole set of switches with exactly `on` of
    /// the newer ones (journal, live_calls, hubs_and_events, trader_profiles)
    /// switched on, and everything else off.
    async fn features(&self, owner: &str, tenant: Option<&str>, on: &[&str]) {
        let mut sw = json!({"providers_can_share": false, "members_can_share": false, "live_streaming": false, "copy_markup": false});
        for name in on {
            sw[*name] = json!(true);
        }
        let (s, b) = self
            .req(
                "PATCH",
                "/v1/admin/branding",
                Some(owner),
                tenant,
                Some(json!({"switches": sw})),
            )
            .await;
        assert_eq!(s, 200, "{b}");
        for name in [
            "journal",
            "live_calls",
            "hubs_and_events",
            "trader_profiles",
        ] {
            assert_eq!(
                b["tenant"]["switches"][name],
                json!(on.contains(&name)),
                "{name}"
            );
        }
    }

    /// A request with a raw body; answers the status, content type and bytes.
    async fn raw(
        &self,
        method: &str,
        path: &str,
        token: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> (u16, String, Vec<u8>) {
        let resp = self
            .http
            .request(method.parse().unwrap(), format!("{}{path}", self.base))
            .bearer_auth(token)
            .header("content-type", content_type)
            .body(body)
            .send()
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let kind = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        (status, kind, resp.bytes().await.unwrap().to_vec())
    }

    async fn get_bytes(&self, path: &str, token: &str) -> (u16, String, Vec<u8>) {
        let resp = self
            .http
            .get(format!("{}{path}", self.base))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let kind = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        (status, kind, resp.bytes().await.unwrap().to_vec())
    }

    async fn chart(&self, token: &str, body: Value) -> i64 {
        let (s, b) = self
            .call("POST", "/v1/charts", Some(token), Some(body))
            .await;
        assert_eq!(s, 200, "{b}");
        b["chart"]["id"].as_i64().unwrap()
    }

    async fn visible(&self, token: &str) -> Vec<i64> {
        let (s, b) = self.call("GET", "/v1/charts", Some(token), None).await;
        assert_eq!(s, 200, "{b}");
        let mut ids: Vec<i64> = b["charts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_i64().unwrap())
            .collect();
        ids.sort();
        ids
    }
}

#[tokio::test]
async fn chart_markup_is_shared_only_as_the_brand_and_the_chart_allow() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    let (p_id, p) = t.user(TMT, "provider@tmt.io", "customer").await;
    let (_, f) = t.user(TMT, "follower@tmt.io", "customer").await;
    let (_, m) = t.user(TMT, "member@tmt.io", "customer").await;
    let (_, x) = t.user(JT, "other@talyon.io", "customer").await;

    // Switches are the owner's alone, and start off.
    let (s, _) = t.call("PATCH", "/v1/admin/branding", Some(&admin), Some(json!({"switches": {
        "providers_can_share": true, "members_can_share": true, "live_streaming": true, "copy_markup": true}}))).await;
    assert_eq!(s, 403, "an admin does not set the switches");
    assert_eq!(
        t.call(
            "PATCH",
            "/v1/admin/branding",
            Some(&m),
            Some(json!({"switches": {}}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/users/{p_id}"),
            Some(&admin),
            Some(json!({"provider": true}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/charts",
            Some(&p),
            Some(json!({"symbol": "XAUUSD"}))
        )
        .await
        .0,
        403,
        "switch off: no sharing"
    );
    let private = t
        .chart(&p, json!({"symbol": "XAUUSD", "visibility": "private"}))
        .await;

    t.switches(&owner, true, false, false, false).await;
    let followers = t
        .chart(&p, json!({"symbol": "xauusd", "timeframe": "m15"}))
        .await;
    let brand = t
        .chart(&p, json!({"symbol": "BTCUSD", "visibility": "brand"}))
        .await;
    let (_, b) = t
        .call("GET", &format!("/v1/charts/{followers}"), Some(&p), None)
        .await;
    assert_eq!(
        (
            b["chart"]["visibility"].as_str(),
            b["chart"]["symbol"].as_str(),
            b["chart"]["timeframe"].as_str()
        ),
        (Some("followers"), Some("XAUUSD"), Some("M15")),
        "followers is the default"
    );
    assert!(
        b["chart"]["owner"].get("email").is_none(),
        "an owner is a name, never an email: {b}"
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/charts",
            Some(&m),
            Some(json!({"symbol": "XAUUSD", "visibility": "brand"}))
        )
        .await
        .0,
        403,
        "a member is not a provider"
    );

    // Follows stay inside the brand.
    assert_eq!(
        t.call("PUT", &format!("/v1/follows/{p_id}"), Some(&f), None)
            .await
            .0,
        200
    );
    assert_eq!(
        t.call("PUT", &format!("/v1/follows/{p_id}"), Some(&x), None)
            .await
            .0,
        404,
        "another brand's member cannot follow"
    );
    assert_eq!(
        t.call("PUT", &format!("/v1/follows/{p_id}"), Some(&p), None)
            .await
            .0,
        400
    );
    let (_, fl) = t.call("GET", "/v1/follows", Some(&f), None).await;
    assert_eq!(fl["following"][0]["id"], p_id);
    let (_, pr) = t.call("GET", "/v1/providers", Some(&m), None).await;
    assert_eq!(
        (
            pr["providers"][0]["id"].as_i64(),
            pr["providers"][0]["charts"].as_i64(),
            pr["providers"][0]["following"].as_bool()
        ),
        (Some(p_id), Some(2), Some(false))
    );

    for (chart, price) in [(followers, 4390.0), (brand, 65000.0), (private, 4300.0)] {
        let (s, b) = t
            .call(
                "PUT",
                &t.chart_review_path(chart, "/drawings/d1"),
                Some(&p),
                Some(level(price)),
            )
            .await;
        assert_eq!(s, 200, "{b}");
        assert_eq!(
            (
                b["drawing"]["kind"].as_str(),
                b["drawing"]["colour"].as_str(),
                b["version"].as_i64()
            ),
            (Some("alert"), Some("#E0B25C"), Some(2))
        );
    }

    // Who sees what: owner everything, follower followers+brand, member brand, other brand nothing.
    let mut all = vec![private, followers, brand];
    all.sort();
    assert_eq!(t.visible(&p).await, all);
    let mut shared = vec![followers, brand];
    shared.sort();
    assert_eq!(t.visible(&f).await, shared);
    assert_eq!(t.visible(&m).await, vec![brand]);
    assert!(t.visible(&x).await.is_empty(), "nothing crosses brands");
    for (who, chart, want) in [
        (&m, followers, 404),
        (&m, private, 404),
        (&f, private, 404),
        (&x, brand, 404),
        (&f, followers, 200),
        (&m, brand, 200),
    ] {
        assert_eq!(
            t.call("GET", &format!("/v1/charts/{chart}"), Some(who), None)
                .await
                .0,
            want,
            "chart {chart}"
        );
    }
    let (_, full) = t
        .call("GET", &format!("/v1/charts/{followers}"), Some(&f), None)
        .await;
    assert_eq!(
        (
            full["version"].as_i64(),
            full["drawings"][0]["points"][0][1].as_f64()
        ),
        (Some(2), Some(4390.0))
    );
    // A platform owner reads charts only in their own brand as well.
    let root = t.platform().await;
    assert!(t.visible(&root).await.is_empty());

    // Only the owner writes; a chart the caller cannot see is not there.
    assert_eq!(
        t.call(
            "PUT",
            &t.chart_review_path(brand, "/drawings/d2"),
            Some(&m),
            Some(level(1.0))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PUT",
            &t.chart_review_path(followers, "/drawings/d2"),
            Some(&m),
            Some(level(1.0))
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call(
            "DELETE",
            &t.chart_review_path(brand, "/drawings/d1"),
            Some(&x),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call(
            "PATCH",
            &t.chart_review_path(brand, ""),
            Some(&f),
            Some(json!({"visibility": "private"}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call("DELETE", &t.chart_review_path(brand, ""), Some(&m), None)
            .await
            .0,
        403
    );

    // Turning the switch off unshares at once; the owner keeps their charts.
    t.switches(&owner, false, false, false, false).await;
    assert!(t.visible(&f).await.is_empty());
    assert_eq!(
        t.call("GET", &format!("/v1/charts/{brand}"), Some(&m), None)
            .await
            .0,
        404
    );
    assert_eq!(t.visible(&p).await.len(), 3);
    // Members can share when the brand lets every member.
    t.switches(&owner, false, true, false, false).await;
    assert_eq!(
        t.call(
            "POST",
            "/v1/charts",
            Some(&m),
            Some(json!({"symbol": "XAUUSD", "visibility": "brand"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.visible(&f).await.len(),
        3,
        "P's two shared charts and M's"
    );
    // A member staff removed sees nothing shared.
    {
        let c = t.hub.db.lock().unwrap();
        c.execute(
            q(
                "UPDATE users SET member_status = 'removed' WHERE email = 'follower@tmt.io'",
                "UPDATE users SET member_status = 'removed' WHERE email = 'follower@tmt.io'",
            ),
            [],
        )
        .unwrap();
    }
    assert!(t.visible(&f).await.is_empty());
}

#[tokio::test]
async fn markup_streams_live_with_versions_and_leaves_signal_resume_alone() {
    let t = start().await;
    t.channel(&[(TMT, "grant")]);
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (p_id, p) = t.user(TMT, "provider@tmt.io", "customer").await;
    // An admin receives every channel offered to the brand: here, a follower.
    let (_, f) = t.user(TMT, "follower@tmt.io", "admin").await;
    let (_, m) = t.user(TMT, "member@tmt.io", "customer").await;
    t.call(
        "PATCH",
        &format!("/v1/admin/users/{p_id}"),
        Some(&owner),
        Some(json!({"provider": true})),
    )
    .await;
    t.switches(&owner, true, false, true, false).await;
    t.call("PUT", &format!("/v1/follows/{p_id}"), Some(&f), None)
        .await;
    let live = t.chart(&p, json!({"symbol": "XAUUSD", "live": true})).await;
    let quiet = t
        .chart(&p, json!({"symbol": "XAUUSD", "visibility": "brand"}))
        .await;

    let mut ws_f = t.ws(&f, None).await;
    let mut ws_m = t.ws(&m, None).await;
    let mut ws_p = t.ws(&p, None).await;

    let (_, b) = t
        .call(
            "PUT",
            &t.chart_review_path(live, "/drawings/z1"),
            Some(&p),
            Some(json!({
            "shape": "rect", "points": [[T0, 4400.0], [T0 + 3600, 4380.0]], "text": "Supply"})),
        )
        .await;
    assert_eq!(b["version"], 2);
    let got = ws_f
        .next_json(Duration::from_secs(5))
        .await
        .expect("the follower sees the zone drawn");
    assert_eq!(
        (
            got["type"].as_str(),
            got["chart_id"].as_i64(),
            got["version"].as_i64()
        ),
        (Some("markup"), Some(live), Some(2))
    );
    assert_eq!(
        (
            got["drawing"]["kind"].as_str(),
            got["drawing"]["shape"].as_str(),
            got["drawing"]["id"].as_str()
        ),
        (Some("zone"), Some("rect"), Some("z1"))
    );
    assert!(
        got.get("id").is_none(),
        "a chart frame is never a resume point: {got}"
    );
    assert_eq!(
        ws_p.next_json(Duration::from_secs(5)).await.unwrap()["version"],
        2,
        "the owner's other devices hear it"
    );
    assert!(
        ws_m.next_json(Duration::from_millis(300)).await.is_none(),
        "not a follower: nothing"
    );

    // Not live: only the owner's devices hear of it.
    t.call(
        "PUT",
        &t.chart_review_path(quiet, "/drawings/q1"),
        Some(&p),
        Some(level(4390.0)),
    )
    .await;
    assert_eq!(
        ws_p.next_json(Duration::from_secs(5)).await.unwrap()["chart_id"],
        quiet
    );
    assert!(
        ws_m.next_json(Duration::from_millis(300)).await.is_none(),
        "a chart that is not live does not stream"
    );

    // A signal still arrives and still carries its id.
    let r = t.ingest(10, CALL, false).await;
    let got = ws_f
        .next_json(Duration::from_secs(5))
        .await
        .expect("signal after markup");
    assert_eq!(
        (got["type"].as_str(), got["id"].as_i64()),
        (Some("signal"), r["event_id"].as_i64())
    );

    // Erase, then narrow to private: the follower is told it is gone.
    t.call(
        "DELETE",
        &t.chart_review_path(live, "/drawings/z1"),
        Some(&p),
        None,
    )
    .await;
    let got = ws_f.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (
            got["type"].as_str(),
            got["drawing_id"].as_str(),
            got["version"].as_i64()
        ),
        (Some("markup_deleted"), Some("z1"), Some(3))
    );
    assert_eq!(
        t.call(
            "PATCH",
            &t.chart_review_path(live, ""),
            Some(&p),
            Some(json!({"visibility": "private"}))
        )
        .await
        .0,
        200
    );
    let got = ws_f.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (got["type"].as_str(), got["version"].as_i64()),
        (Some("chart_gone"), Some(4))
    );
    t.call(
        "PUT",
        &t.chart_review_path(live, "/drawings/z2"),
        Some(&p),
        Some(level(4390.0)),
    )
    .await;
    assert!(
        ws_f.next_json(Duration::from_millis(300)).await.is_none(),
        "nothing after gone"
    );
    let (_, full) = t
        .call("GET", &format!("/v1/charts/{live}"), Some(&p), None)
        .await;
    assert_eq!(full["version"], 5, "one version per change");

    // Back to followers; unfollowing makes it gone too.
    t.call(
        "PATCH",
        &t.chart_review_path(live, ""),
        Some(&p),
        Some(json!({"visibility": "followers"})),
    )
    .await;
    assert_eq!(
        ws_f.next_json(Duration::from_secs(5)).await.unwrap()["type"],
        "chart"
    );
    t.call("DELETE", &format!("/v1/follows/{p_id}"), Some(&f), None)
        .await;
    let got = ws_f.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (got["type"].as_str(), got["chart_id"].as_i64()),
        (Some("chart_gone"), Some(live))
    );
    assert!(
        ws_f.next_json(Duration::from_millis(300)).await.is_none(),
        "the brand chart stays visible: no gone for it"
    );
}

#[tokio::test]
async fn a_member_copies_a_chart_only_where_the_brand_allows_it() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (p_id, p) = t.user(TMT, "provider@tmt.io", "customer").await;
    let (m_id, m) = t.user(TMT, "member@tmt.io", "customer").await;
    let (_, x) = t.user(JT, "other@talyon.io", "customer").await;
    t.call(
        "PATCH",
        &format!("/v1/admin/users/{p_id}"),
        Some(&owner),
        Some(json!({"provider": true})),
    )
    .await;
    t.switches(&owner, true, false, false, false).await;
    let chart = t
        .chart(&p, json!({"symbol": "XAUUSD", "visibility": "brand"}))
        .await;
    let private = t
        .chart(&p, json!({"symbol": "XAUUSD", "visibility": "private"}))
        .await;
    t.call(
        "PUT",
        &t.chart_review_path(chart, "/drawings/l1"),
        Some(&p),
        Some(level(4390.0)),
    )
    .await;

    assert_eq!(
        t.call("PUT", &t.chart_review_path(chart, "/copy"), Some(&m), None)
            .await
            .0,
        403,
        "copy switch off"
    );
    t.switches(&owner, true, false, false, true).await;
    assert_eq!(
        t.call(
            "PUT",
            &t.chart_review_path(private, "/copy"),
            Some(&m),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call("PUT", &t.chart_review_path(chart, "/copy"), Some(&x), None)
            .await
            .0,
        404
    );
    assert_eq!(
        t.call("PUT", &t.chart_review_path(chart, "/copy"), Some(&p), None)
            .await
            .0,
        400,
        "already theirs"
    );
    assert_eq!(
        t.call("PUT", &format!("/v1/charts/{chart}/copy"), Some(&m), None)
            .await
            .0,
        400,
        "missing reviewed version"
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/charts/{chart}/copy?expected_version=0"),
            Some(&m),
            None
        )
        .await
        .0,
        400
    );
    let (stale, _) = t
        .call(
            "PUT",
            &format!("/v1/charts/{chart}/copy?expected_version=1"),
            Some(&m),
            None,
        )
        .await;
    assert_eq!(stale, 409);
    assert!(
        !talyon_hub::charts::copying(&t.hub.db.lock().unwrap(), m_id, chart).unwrap(),
        "stale review rolls back the subscription"
    );
    let (s, b) = t
        .call("PUT", &t.chart_review_path(chart, "/copy"), Some(&m), None)
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        (b["version"].as_i64(), b["drawings"][0]["id"].as_str()),
        (Some(2), Some("l1")),
        "the copy starts from the full markup"
    );

    // Not live, but copied: the copier hears every change.
    let mut ws_m = t.ws(&m, None).await;
    t.call(
        "PUT",
        &t.chart_review_path(chart, "/drawings/l2"),
        Some(&p),
        Some(level(4400.0)),
    )
    .await;
    assert_eq!(
        ws_m.next_json(Duration::from_secs(5)).await.unwrap()["version"],
        3
    );
    let (_, list) = t.call("GET", "/v1/charts", Some(&m), None).await;
    assert_eq!(list["charts"][0]["copying"], true);
    // Detached: nothing more.
    assert_eq!(
        t.call(
            "DELETE",
            &t.chart_review_path(chart, "/copy"),
            Some(&m),
            None
        )
        .await
        .0,
        200
    );
    t.call(
        "PUT",
        &t.chart_review_path(chart, "/drawings/l3"),
        Some(&p),
        Some(level(4410.0)),
    )
    .await;
    assert!(ws_m.next_json(Duration::from_millis(300)).await.is_none());
}

#[tokio::test]
async fn markup_is_bounded_plain_and_rate_limited() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    t.switches(&owner, false, true, false, false).await;
    let (_, m) = t.user(TMT, "member@tmt.io", "customer").await;
    let chart = t.chart(&m, json!({"symbol": "XAUUSD"})).await;
    let (t, m) = (&t, &m);
    let put = |id: &str, body: Value| {
        let path = t.chart_review_path(chart, &format!("/drawings/{id}"));
        async move { t.call("PUT", &path, Some(m), Some(body)).await }
    };

    // Only markup: anything else in the body is refused.
    let mut with_pnl = level(4390.0);
    with_pnl["pnl"] = json!(125.5);
    assert_eq!(put("a", with_pnl).await.0, 400);
    let mut with_position = level(4390.0);
    with_position["position"] = json!({"ticket": 1, "volume": 0.1});
    assert_eq!(put("a", with_position).await.0, 400);
    assert_eq!(
        t.call(
            "POST",
            "/v1/charts",
            Some(&m),
            Some(json!({"symbol": "XAUUSD", "orders": []}))
        )
        .await
        .0,
        400
    );
    for (what, body) in [
        (
            "an unshared shape",
            json!({"shape": "fib", "points": [[T0, 1.0], [T0, 2.0]]}),
        ),
        (
            "a zero price",
            json!({"shape": "hline", "points": [[T0, 0.0]]}),
        ),
        (
            "a huge price",
            json!({"shape": "hline", "points": [[T0, 1e12]]}),
        ),
        (
            "a time in milliseconds",
            json!({"shape": "hline", "points": [[T0 * 1000, 4390.0]]}),
        ),
        (
            "too many points",
            json!({"shape": "hline", "points": [[T0, 4390.0], [T0, 4391.0]]}),
        ),
        (
            "a control character",
            json!({"shape": "text", "points": [[T0, 4390.0]], "text": "a\u{1b}[31mb"}),
        ),
        (
            "a newline",
            json!({"shape": "text", "points": [[T0, 4390.0]], "text": "a\nb"}),
        ),
        (
            "long text",
            json!({"shape": "text", "points": [[T0, 4390.0]], "text": "x".repeat(201)}),
        ),
        (
            "a bad colour",
            json!({"shape": "hline", "points": [[T0, 4390.0]], "colour": "red"}),
        ),
        (
            "an unknown timeframe",
            json!({"shape": "hline", "points": [[T0, 4390.0]], "timeframe": "W1"}),
        ),
    ] {
        assert_eq!(put("a", body).await.0, 400, "{what}");
    }
    assert_eq!(
        put("bad%20id", level(4390.0)).await.0,
        400,
        "drawing ids are plain"
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/charts",
            Some(&m),
            Some(json!({"symbol": "XAU USD"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/charts",
            Some(&m),
            Some(json!({"symbol": "XAUUSD", "timeframe": "Y1"}))
        )
        .await
        .0,
        400
    );

    // At most 200 drawings a chart; replacing one is still allowed.
    {
        let c = t.hub.db.lock().unwrap();
        let g = json!({"shape": "hline", "points": [[T0, 4390.0]], "width": 2.0, "alert": false, "timeframe": ""}).to_string();
        for i in 0..200 {
            c.execute(
                q("INSERT INTO markup (chart_id, id, kind, geometry, created_ms, updated_ms) VALUES (?1, ?2, 'level', ?3, 0, 0)",
                  "CREATE markup SET chart_id = $p1, ident = $p2, kind = 'level', geometry = $p3, created_ms = 0, updated_ms = 0"),
                talyon_hub::storage::params![chart, format!("f{i}"), g],
            )
            .unwrap();
        }
    }
    assert_eq!(put("one-more", level(4390.0)).await.0, 400);
    assert_eq!(put("f0", level(4391.0)).await.0, 200);

    // Writes are rate limited per user.
    let mut limited = false;
    for _ in 0..talyon_hub::charts::WRITES_PER_MINUTE {
        if t.call("DELETE", "/v1/follows/999999", Some(&m), None)
            .await
            .0
            == 429
        {
            limited = true;
            break;
        }
    }
    assert!(limited, "the limit is reached within a minute's allowance");
    let (_, other) = t.user(TMT, "other@tmt.io", "customer").await;
    assert_eq!(
        t.call("DELETE", "/v1/follows/999999", Some(&other), None)
            .await
            .0,
        200,
        "per user, not global"
    );
}

/// Each change the API makes to a brand, a user or their MT5 accounts is
/// written to SurrealDB (here a recording sink) after the SQLite write.
#[tokio::test]
async fn brand_user_and_account_changes_reach_the_surreal_mirror() {
    use talyon_hub::surreal::{HubSource, Sink, SinkError, Tuning};
    #[derive(Default)]
    struct Seen(std::sync::Mutex<Vec<String>>);
    #[async_trait::async_trait]
    impl Sink for Seen {
        async fn run(&self, sql: &str) -> Result<(), SinkError> {
            self.0.lock().unwrap().push(sql.to_string());
            Ok(())
        }
    }
    let t = start().await;
    let platform = t.platform().await;
    let seen = Arc::new(Seen::default());
    let source = Arc::new(HubSource {
        hub: Arc::downgrade(&t.hub),
        prefix: String::new(),
    });
    t.hub.mirror.start(
        source,
        seen.clone(),
        Tuning {
            retry: Duration::from_millis(1),
            ..Tuning::default()
        },
    );
    let wait_for = |needle: &'static str| {
        let seen = seen.clone();
        async move {
            for _ in 0..400 {
                if seen.0.lock().unwrap().iter().any(|s| s.contains(needle)) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("never sent: {needle}");
        }
    };
    // Start-up resync: every brand and the platform owner.
    wait_for("UPSERT brand:`tmt`").await;
    wait_for("email = \"root@talyon.io\"").await;

    let (s, b) = t
        .call(
            "POST",
            "/v1/platform/tenants",
            Some(&platform),
            Some(json!({"id": "acme", "name": "Acme Signals"})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    wait_for("RELATE brand:`talyon`->parent_of->brand:`acme`").await;

    let (s, b) = t
        .call(
            "POST",
            "/v1/auth/register",
            None,
            Some(json!({"tenant": TMT, "email": "Mirror@Client.io", "password": "long-enough-pw"})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    wait_for("email = \"mirror@client.io\"").await;
    let token = b["access_token"].as_str().unwrap().to_string();
    t.account(&token, 7_700_123).await;
    wait_for("login = 7700123").await;

    let (s, b) = t
        .req(
            "PATCH",
            "/v1/admin/branding",
            Some(&platform),
            Some(TMT),
            Some(json!({"name": "TMT Renamed"})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    wait_for("name: \"TMT Renamed\"").await;
    let (s, b) = t
        .req(
            "PATCH",
            "/v1/admin/branding",
            Some(&platform),
            Some(TMT),
            Some(json!({"tradingview_snapshots": true})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    wait_for("switches.tradingview_snapshots = true").await;

    let stats = t.hub.mirror.stats();
    assert!(
        stats.enabled && stats.rejected == 0 && stats.failed == 0,
        "{stats:?}"
    );
    // Nothing secret ever leaves: no hash, no token, no second factor.
    for sql in seen.0.lock().unwrap().iter() {
        let low = sql.to_lowercase();
        for word in ["argon2", "password", "token", "totp", "secret"] {
            assert!(!low.contains(word), "{word} in {sql}");
        }
    }
}

// ---- chart scripts --------------------------------------------------------------

const LEVELS: &str = "let n = input_int(\"Length\", 20, 1, 500);\nhline(4390.0, \"Level\");";
const BANDS: &str =
    "let m = input_float(\"Multiplier\", 2.0);\nplot(ema(close, 20) + atr(14) * m, \"Upper\");";

impl T {
    async fn script(&self, token: &str, body: Value) -> i64 {
        let (s, b) = self
            .call("POST", "/v1/scripts", Some(token), Some(body))
            .await;
        assert_eq!(s, 200, "{b}");
        b["script"]["id"].as_i64().unwrap()
    }

    async fn scripts(&self, token: &str, query: &str) -> Vec<i64> {
        let (s, b) = self
            .call("GET", &format!("/v1/scripts{query}"), Some(token), None)
            .await;
        assert_eq!(s, 200, "{b}");
        let mut ids: Vec<i64> = b["scripts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_i64().unwrap())
            .collect();
        ids.sort();
        ids
    }
}

fn sorted(mut v: Vec<i64>) -> Vec<i64> {
    v.sort();
    v
}

#[tokio::test]
async fn scripts_are_shared_only_as_the_brand_and_the_script_allow() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    let (p_id, p) = t.user(TMT, "provider@tmt.io", "customer").await;
    let (_, f) = t.user(TMT, "follower@tmt.io", "customer").await;
    let (_, m) = t.user(TMT, "member@tmt.io", "customer").await;
    let (_, x) = t.user(JT, "other@talyon.io", "customer").await;
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/users/{p_id}"),
            Some(&admin),
            Some(json!({"provider": true}))
        )
        .await
        .0,
        200
    );

    // Private is the default and needs no switch; sharing does.
    let private = t
        .script(&p, json!({"name": "Mine", "source": LEVELS}))
        .await;
    let (s, b) = t
        .call(
            "POST",
            "/v1/scripts",
            Some(&p),
            Some(json!({"name": "Shared", "source": LEVELS, "visibility": "brand"})),
        )
        .await;
    assert_eq!(s, 403, "{b}");
    // A script that does not compile is refused with its line.
    let (s, b) = t
        .call(
            "POST",
            "/v1/scripts",
            Some(&p),
            Some(json!({"name": "Broken", "source": "let a = 1;\nlet b = (;"})),
        )
        .await;
    assert_eq!(s, 400);
    assert!(b["error"].as_str().unwrap().starts_with("line 2"), "{b}");
    // An unknown function compiles; it fails, harmlessly, when run.
    let orders = t
        .script(&p, json!({"name": "Orders", "source": "place_order(1.0);"}))
        .await;

    t.switches(&owner, true, false, false, false).await;
    let followers = t
        .script(
            &p,
            json!({"name": "Levels", "source": LEVELS, "visibility": "followers"}),
        )
        .await;
    let brand = t.script(&p, json!({"name": "ATR Bands", "description": "Bands around an EMA", "source": BANDS, "visibility": "brand"})).await;
    let public = t
        .script(
            &p,
            json!({"name": "Public levels", "source": LEVELS, "visibility": "public"}),
        )
        .await;
    let (s, _) = t
        .call(
            "POST",
            "/v1/scripts",
            Some(&m),
            Some(json!({"name": "x", "source": LEVELS, "visibility": "brand"})),
        )
        .await;
    assert_eq!(s, 403, "a member is not a provider");
    assert_eq!(
        t.call("PUT", &format!("/v1/follows/{p_id}"), Some(&f), None)
            .await
            .0,
        200
    );

    // Owner everything, follower followers+brand+public, member brand+public, another brand nothing.
    assert_eq!(
        t.scripts(&p, "").await,
        sorted(vec![private, orders, followers, brand, public])
    );
    assert_eq!(
        t.scripts(&f, "").await,
        sorted(vec![followers, brand, public])
    );
    assert_eq!(
        t.scripts(&m, "").await,
        sorted(vec![brand, public]),
        "public is the whole brand, as brand is"
    );
    assert!(t.scripts(&x, "").await.is_empty(), "nothing crosses brands");
    for (who, id, want) in [
        (&m, followers, 404),
        (&m, private, 404),
        (&f, private, 404),
        (&x, brand, 404),
        (&f, followers, 200),
        (&m, public, 200),
    ] {
        assert_eq!(
            t.call("GET", &format!("/v1/scripts/{id}"), Some(who), None)
                .await
                .0,
            want,
            "script {id}"
        );
    }
    let (_, full) = t
        .call("GET", &format!("/v1/scripts/{brand}"), Some(&m), None)
        .await;
    assert_eq!(
        (
            full["source"].as_str(),
            full["script"]["owner"]["id"].as_i64()
        ),
        (Some(BANDS), Some(p_id))
    );
    assert!(
        full["script"]["owner"].get("email").is_none(),
        "an owner is a name, never an email: {full}"
    );
    // Search: name or description, any case.
    assert_eq!(t.scripts(&m, "?q=bands").await, vec![brand]);
    assert_eq!(t.scripts(&m, "?q=EMA").await, vec![brand]);
    assert_eq!(t.scripts(&m, "?q=levels").await, vec![public]);
    assert!(t.scripts(&x, "?q=bands").await.is_empty());

    // Only the owner writes; a script the caller cannot see is not there.
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/scripts/{brand}"),
            Some(&m),
            Some(json!({"name": "Mine now"}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/scripts/{followers}"),
            Some(&m),
            Some(json!({"name": "Mine now"}))
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call("DELETE", &format!("/v1/scripts/{brand}"), Some(&x), None)
            .await
            .0,
        404
    );
    assert_eq!(
        t.call("DELETE", &format!("/v1/scripts/{brand}"), Some(&f), None)
            .await
            .0,
        403
    );

    // A new source is a new version; the old one is kept.
    let edited = format!("{BANDS}\nhline(4400.0);");
    let (s, b) = t
        .call(
            "PATCH",
            &format!("/v1/scripts/{brand}"),
            Some(&p),
            Some(json!({"source": edited})),
        )
        .await;
    assert_eq!((s, b["script"]["version"].as_i64()), (200, Some(2)), "{b}");
    let (_, b) = t
        .call(
            "PATCH",
            &format!("/v1/scripts/{brand}"),
            Some(&p),
            Some(json!({"source": edited, "name": "ATR bands"})),
        )
        .await;
    assert_eq!(
        (
            b["script"]["version"].as_i64(),
            b["script"]["name"].as_str()
        ),
        (Some(2), Some("ATR bands")),
        "the same source is no new version"
    );
    let versions: Vec<i64> = b["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, [2, 1]);
    let (_, v1) = t
        .call(
            "GET",
            &format!("/v1/scripts/{brand}/versions/1"),
            Some(&m),
            None,
        )
        .await;
    assert_eq!(v1["source"], BANDS);
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/scripts/{brand}/versions/9"),
            Some(&m),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/scripts/{followers}/versions/1"),
            Some(&m),
            None
        )
        .await
        .0,
        404
    );

    // Copy into my own scripts, linked to the original.
    let (s, copy) = t
        .call("POST", &format!("/v1/scripts/{brand}/fork"), Some(&m), None)
        .await;
    assert_eq!(s, 200, "{copy}");
    let copy_id = copy["script"]["id"].as_i64().unwrap();
    assert_eq!(
        (
            copy["script"]["name"].as_str(),
            copy["script"]["visibility"].as_str(),
            copy["script"]["mine"].as_bool(),
            copy["source"].as_str()
        ),
        (
            Some("ATR bands"),
            Some("private"),
            Some(true),
            Some(edited.as_str())
        )
    );
    let from = &copy["script"]["forked_from"];
    assert_eq!(
        (
            from["id"].as_i64(),
            from["version"].as_i64(),
            from["visible"].as_bool()
        ),
        (Some(brand), Some(2), Some(true)),
        "{from}"
    );
    let (_, again) = t
        .call(
            "POST",
            &format!("/v1/scripts/{brand}/fork"),
            Some(&m),
            Some(json!({})),
        )
        .await;
    assert_eq!(again["script"]["name"], "ATR bands (copy)");
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/scripts/{copy_id}"),
            Some(&m),
            Some(json!({"source": LEVELS}))
        )
        .await
        .0,
        200,
        "the copy is mine to change"
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/scripts/{followers}/fork"),
            Some(&m),
            None
        )
        .await
        .0,
        404,
        "only what I can see"
    );
    assert_eq!(
        t.call("POST", &format!("/v1/scripts/{brand}/fork"), Some(&x), None)
            .await
            .0,
        404
    );

    // Install on my charts, with my input values.
    let (s, b) = t
        .call(
            "PUT",
            &format!("/v1/scripts/{brand}/install"),
            Some(&m),
            Some(json!({"inputs": {"Multiplier": 1.5}})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(b["install"], json!({"Multiplier": 1.5}));
    assert_eq!(t.scripts(&m, "?scope=installed").await, vec![brand]);
    let (_, full) = t
        .call("GET", &format!("/v1/scripts/{brand}"), Some(&m), None)
        .await;
    assert_eq!(full["install"], json!({"Multiplier": 1.5}));
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/scripts/{brand}/install"),
            Some(&m),
            Some(json!({"inputs": {"Multiplier": [1]}}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/scripts/{followers}/install"),
            Some(&m),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/scripts/{public}/install"),
            Some(&m),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/scripts/{public}/install"),
            Some(&m),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(t.scripts(&m, "?scope=installed").await, vec![brand]);
    assert_eq!(
        t.scripts(&m, "?scope=mine").await.len(),
        2,
        "the two copies"
    );

    // Turning sharing off hides them at once, installed or not; my copies stay mine.
    t.switches(&owner, false, false, false, false).await;
    assert!(t.scripts(&m, "?scope=installed").await.is_empty());
    assert_eq!(
        t.call("GET", &format!("/v1/scripts/{brand}"), Some(&m), None)
            .await
            .0,
        404
    );
    let (_, mine) = t
        .call("GET", &format!("/v1/scripts/{copy_id}"), Some(&m), None)
        .await;
    assert_eq!(
        mine["script"]["forked_from"],
        json!({"version": 2, "visible": false}),
        "the link says no more than the viewer may see"
    );
    assert_eq!(
        t.scripts(&p, "").await.len(),
        5,
        "the owner keeps their scripts"
    );

    // Deleting the original leaves the copies, unlinked.
    assert_eq!(
        t.call("DELETE", &format!("/v1/scripts/{brand}"), Some(&p), None)
            .await
            .0,
        200
    );
    t.switches(&owner, true, false, false, false).await;
    let (s, mine) = t
        .call("GET", &format!("/v1/scripts/{copy_id}"), Some(&m), None)
        .await;
    assert_eq!(
        (s, &mine["script"]["forked_from"]),
        (200, &json!({"version": 2, "visible": false}))
    );

    // A member staff removed sees nothing shared.
    assert_eq!(t.scripts(&f, "").await, sorted(vec![followers, public]));
    {
        let c = t.hub.db.lock().unwrap();
        c.execute(
            q(
                "UPDATE users SET member_status = 'removed' WHERE email = 'follower@tmt.io'",
                "UPDATE users SET member_status = 'removed' WHERE email = 'follower@tmt.io'",
            ),
            [],
        )
        .unwrap();
    }
    assert!(t.scripts(&f, "").await.is_empty());
    assert_eq!(
        t.call("GET", &format!("/v1/scripts/{public}"), Some(&f), None)
            .await
            .0,
        404
    );

    // The switch for publishing public scripts beyond the brand later is the owner's.
    let sw = json!({"providers_can_share": true, "members_can_share": false, "live_streaming": false, "copy_markup": false, "public_scripts": true});
    let (s, b) = t
        .call(
            "PATCH",
            "/v1/admin/branding",
            Some(&owner),
            Some(json!({"switches": sw})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    for (k, v) in sw.as_object().unwrap() {
        assert_eq!(b["tenant"]["switches"][k], *v, "{k}");
    }
    assert_eq!(
        b["tenant"]["switches"]["journal"],
        json!(false),
        "a switch left out is off"
    );
    assert!(
        t.scripts(&x, "").await.is_empty(),
        "still nothing crosses brands"
    );
}

#[tokio::test]
async fn scripts_are_bounded_plain_and_rate_limited() {
    let t = start().await;
    let (_, m) = t.user(TMT, "member@tmt.io", "customer").await;
    for (what, body) in [
        (
            "an unknown field",
            json!({"name": "a", "source": LEVELS, "order": {"volume": 1.0}}),
        ),
        ("no source", json!({"name": "a"})),
        ("an empty source", json!({"name": "a", "source": "  "})),
        (
            "a huge source",
            json!({"name": "a", "source": format!("// {}", "x".repeat(64 * 1024))}),
        ),
        ("no name", json!({"name": " ", "source": LEVELS})),
        (
            "a long name",
            json!({"name": "x".repeat(61), "source": LEVELS}),
        ),
        (
            "a control character",
            json!({"name": "a\u{1b}[31m", "source": LEVELS}),
        ),
        (
            "a long description",
            json!({"name": "a", "description": "x".repeat(501), "source": LEVELS}),
        ),
        (
            "an unknown visibility",
            json!({"name": "a", "source": LEVELS, "visibility": "everyone"}),
        ),
    ] {
        assert_eq!(
            t.call("POST", "/v1/scripts", Some(&m), Some(body)).await.0,
            400,
            "{what}"
        );
    }
    let ok = json!({"name": "Levels", "description": "Two\nlines", "source": LEVELS});
    assert_eq!(
        t.call("POST", "/v1/scripts", Some(&m), Some(ok)).await.0,
        200
    );
    let again = json!({"name": "Levels", "source": LEVELS});
    assert_eq!(
        t.call("POST", "/v1/scripts", Some(&m), Some(again)).await.0,
        400,
        "names are unique per owner"
    );

    let (s, ex) = t.call("GET", "/v1/scripts/examples", Some(&m), None).await;
    assert_eq!((s, ex["examples"].as_array().unwrap().len()), (200, 4));
    assert_eq!(
        t.call("GET", "/v1/scripts/examples", None, None).await.0,
        401
    );

    // Writes are rate limited per user.
    let mut limited = false;
    for _ in 0..=talyon_hub::scripts::WRITES_PER_MINUTE {
        if t.call("DELETE", "/v1/scripts/999999/install", Some(&m), None)
            .await
            .0
            == 429
        {
            limited = true;
            break;
        }
    }
    assert!(limited, "the limit is reached within a minute's allowance");
    let (_, other) = t.user(TMT, "other@tmt.io", "customer").await;
    assert_eq!(
        t.call("DELETE", "/v1/scripts/999999/install", Some(&other), None)
            .await
            .0,
        200,
        "per user, not global"
    );
}

// ---- journal, live calls, hubs and events, trader profiles ------------------------

const DAY: i64 = 86_400_000;
const MIN: i64 = 60_000;
const HOUR: i64 = 3_600_000;
const J0: i64 = 1_790_000_000_000;

fn trade(ticket: i64, closed: Option<(i64, f64)>) -> Value {
    let mut t = json!({"ticket": ticket, "symbol": "xauusd", "side": "BUY", "lots": 0.1, "open_price": 4390.0, "stop_loss": 4380.0,
        "opened_ms": J0 + ticket * MIN, "comment": "gd", "origin": "Source VIP"});
    if let Some((after, profit)) = closed {
        t["closed_ms"] = json!(J0 + ticket * MIN + after);
        t["profit"] = json!(profit);
        t["close_price"] = json!(4390.0 + profit / 10.0);
    }
    t
}

impl T {
    /// A customer granted a channel: a member.
    async fn verified(&self, tenant: &str, email: &str, admin: &str, login: i64) -> (i64, String) {
        const MEMBERS: i64 = -1000000000901;
        {
            let c = self.hub.db.lock().unwrap();
            store::put_channel(
                &c,
                &store::Channel {
                    id: MEMBERS,
                    name: "Members".into(),
                    default_symbol: "XAUUSD".into(),
                    dialect: json!({}),
                    enabled: true,
                },
            )
            .unwrap();
            store::offer(&c, tenant, MEMBERS, "grant", "").unwrap();
        }
        let (id, token) = self.user(tenant, email, "customer").await;
        self.account(&token, login).await;
        let (s, b) = self
            .call(
                "PUT",
                &format!("/v1/admin/users/{id}/grants/{MEMBERS}"),
                Some(admin),
                Some(json!({"allow": true})),
            )
            .await;
        assert_eq!(s, 200, "{b}");
        (id, token)
    }

    async fn device(&self, token: &str, endpoint: &str) {
        let sub = json!({"kind": "webpush", "endpoint": endpoint,
            "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "auth": "BTBZMqHH6r4Tts7J_aSIgg"});
        let (s, b) = self
            .call("POST", "/v1/devices", Some(token), Some(sub))
            .await;
        assert_eq!(s, 200, "{b}");
    }
}

#[tokio::test]
async fn the_journal_is_the_members_own_syncs_idempotently_and_sits_behind_its_switch() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    let (me_id, me) = t.user(TMT, "me@tmt.io", "customer").await;
    let (coach_id, coach) = t.user(TMT, "coach@tmt.io", "customer").await;
    let platform = t.platform().await;

    // Off by default: the journal is not there.
    assert_eq!(
        t.call("GET", "/v1/me/journal", Some(&me), None).await.0,
        404
    );
    let sync =
        json!({"account": 5001, "trades": [trade(1, None), trade(2, Some((30 * MIN, 50.0)))]});
    assert_eq!(
        t.call("POST", "/v1/me/journal/sync", Some(&me), Some(sync.clone()))
            .await
            .0,
        404
    );
    t.features(&owner, None, &["journal"]).await;

    let (s, b) = t
        .call("POST", "/v1/me/journal/sync", Some(&me), Some(sync.clone()))
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        (b["created"].as_i64(), b["updated"].as_i64()),
        (Some(2), Some(0)),
        "{b}"
    );
    let first = b["entries"][0]["id"].as_i64().unwrap();
    // The member writes about the open trade.
    let (s, b) = t.call("PATCH", &format!("/v1/me/journal/{first}"), Some(&me), Some(json!({
        "setup": "Breakout", "tags": ["London", "london", "A+"], "mindset_before": 4, "emotions": ["calm"], "notes": "Waited for the retest.\nGood."}))).await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(b["entry"]["tags"], json!(["London", "A+"]));
    assert_eq!(b["entry"]["result"], "open");

    // The same trades again change nothing; the close updates only the numbers.
    let (_, b) = t
        .call("POST", "/v1/me/journal/sync", Some(&me), Some(sync))
        .await;
    assert_eq!(
        (
            b["created"].as_i64(),
            b["updated"].as_i64(),
            b["unchanged"].as_i64()
        ),
        (Some(0), Some(0), Some(2)),
        "{b}"
    );
    let closed = json!({"account": 5001, "trades": [trade(1, Some((10 * MIN, -20.0)))]});
    let (_, b) = t
        .call("POST", "/v1/me/journal/sync", Some(&me), Some(closed))
        .await;
    assert_eq!(
        (b["updated"].as_i64(), b["entries"][0]["id"].as_i64()),
        (Some(1), Some(first)),
        "{b}"
    );
    let (_, b) = t
        .call("GET", &format!("/v1/me/journal/{first}"), Some(&me), None)
        .await;
    let e = &b["entry"];
    assert_eq!(
        (
            e["profit"].as_f64(),
            e["result"].as_str(),
            e["setup"].as_str()
        ),
        (Some(-20.0), Some("loss"), Some("Breakout")),
        "{e}"
    );
    assert_eq!(
        (e["mindset_before"].as_i64(), e["notes"].as_str()),
        (Some(4), Some("Waited for the retest.\nGood.")),
        "notes survive a sync"
    );
    assert_eq!(
        (e["symbol"].as_str(), e["side"].as_str()),
        (Some("XAUUSD"), Some("buy"))
    );
    assert_eq!(e["r"].as_f64(), Some(-0.2), "moved -2 against a 10 stop");

    // A synced trade's numbers come from the account, and it stays.
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/me/journal/{first}"),
            Some(&me),
            Some(json!({"profit": 999}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/me/journal/{first}"),
            Some(&me),
            None
        )
        .await
        .0,
        400
    );
    // Bounded and closed shapes.
    let many: Vec<Value> = (1..=501).map(|i| trade(i, None)).collect();
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/journal/sync",
            Some(&me),
            Some(json!({"account": 5001, "trades": many}))
        )
        .await
        .0,
        400
    );
    let (s, _) = t
        .call(
            "POST",
            "/v1/me/journal",
            Some(&me),
            Some(json!({"symbol": "EURUSD", "side": "buy", "opened_ms": J0, "password": "x"})),
        )
        .await;
    assert_eq!(s, 400, "unknown fields are refused");
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/me/journal/{first}"),
            Some(&me),
            Some(json!({"mindset_after": 9}))
        )
        .await
        .0,
        400
    );

    // A trade logged by hand.
    let (s, b) = t.call("POST", "/v1/me/journal", Some(&me), Some(json!({"symbol": "EURUSD", "side": "sell", "opened_ms": J0 + DAY,
        "closed_ms": J0 + DAY + 5 * MIN, "profit": 30.0, "setup": "breakout", "tags": ["London"], "mindset_after": 2}))).await;
    assert_eq!(s, 200, "{b}");
    let manual = b["entry"]["id"].as_i64().unwrap();
    assert_eq!(
        (b["entry"]["source"].as_str(), b["entry"]["result"].as_str()),
        (Some("manual"), Some("win"))
    );
    let (s, b) = t
        .call(
            "PATCH",
            &format!("/v1/me/journal/{manual}"),
            Some(&me),
            Some(json!({"profit": 35.0, "mindset_after": null})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        (b["entry"]["profit"].as_f64(), &b["entry"]["mindset_after"]),
        (Some(35.0), &Value::Null)
    );

    // Starting balance and the summary.
    let (s, b) = t
        .call(
            "PUT",
            "/v1/me/journal/accounts/5001",
            Some(&me),
            Some(json!({"starting_balance": 1000, "currency": "gbp"})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    let (_, b) = t
        .call(
            "GET",
            "/v1/me/journal/summary?account=5001",
            Some(&me),
            None,
        )
        .await;
    let s5001 = &b["summary"];
    assert_eq!(
        (
            s5001["trades"].as_i64(),
            s5001["wins"].as_i64(),
            s5001["losses"].as_i64()
        ),
        (Some(2), Some(1), Some(1)),
        "{s5001}"
    );
    assert_eq!(
        (
            s5001["net"].as_f64(),
            s5001["win_rate"].as_f64(),
            s5001["starting_balance"].as_f64()
        ),
        (Some(30.0), Some(0.5), Some(1000.0))
    );
    assert_eq!(s5001["balance"].as_f64(), Some(1030.0));
    assert_eq!(s5001["currencies"], json!(["GBP"]));
    // The phone's sync gives the account's currency and fills the balance's;
    // a sync that does not know the stop leaves the stored one.
    let mut no_stop = trade(1, Some((10 * MIN, -20.0)));
    no_stop.as_object_mut().unwrap().remove("stop_loss");
    let (s, b) = t
        .call(
            "POST",
            "/v1/me/journal/sync",
            Some(&me),
            Some(json!({"account": 5001, "currency": "usd", "trades": [no_stop]})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(b["unchanged"].as_i64(), Some(1), "{b}");
    let (_, b) = t
        .call("GET", &format!("/v1/me/journal/{first}"), Some(&me), None)
        .await;
    assert_eq!(b["entry"]["stop_loss"].as_f64(), Some(4380.0), "{b}");
    let (_, b) = t
        .call(
            "GET",
            "/v1/me/journal/summary?account=5001",
            Some(&me),
            None,
        )
        .await;
    assert_eq!(b["summary"]["currencies"], json!(["USD"]), "{b}");
    assert_eq!(b["summary"]["starting_balance"].as_f64(), Some(1000.0));
    // A sync on an account with no starting balance sets none.
    let (_, fresh) = t.user(TMT, "fresh@tmt.io", "customer").await;
    let (s, _) = t
        .call(
            "POST",
            "/v1/me/journal/sync",
            Some(&fresh),
            Some(json!({"account": 5002, "currency": "EUR", "trades": [trade(9, None)]})),
        )
        .await;
    assert_eq!(s, 200);
    let (_, b) = t
        .call(
            "GET",
            "/v1/me/journal/summary?account=5002",
            Some(&fresh),
            None,
        )
        .await;
    assert!(b["summary"]["starting_balance"].is_null(), "{b}");
    let curve: Vec<f64> = s5001["equity"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["balance"].as_f64().unwrap())
        .collect();
    assert_eq!(
        curve,
        vec![980.0, 1030.0],
        "in closing order from the starting balance"
    );
    let (_, b) = t
        .call("GET", "/v1/me/journal/summary", Some(&me), None)
        .await;
    let all = &b["summary"];
    assert_eq!(
        (all["trades"].as_i64(), all["net"].as_f64()),
        (Some(3), Some(65.0)),
        "{all}"
    );
    let breakout = all["by_setup"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["setup"] == "Breakout")
        .unwrap();
    assert_eq!(
        breakout["trades"].as_i64(),
        Some(1),
        "setups are the member's words as written: {all}"
    );
    let london = all["by_tag"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["tag"] == "London")
        .unwrap();
    assert_eq!(
        (london["trades"].as_i64(), london["net"].as_f64()),
        (Some(2), Some(15.0))
    );
    assert_eq!(all["by_day"].as_array().unwrap().len(), 2);
    let (_, b) = t
        .call("GET", "/v1/me/journal?tag=london", Some(&me), None)
        .await;
    assert_eq!(b["entries"].as_array().unwrap().len(), 2);

    // By closing time: opened first and closed last is the newest, and the
    // dates and the pages go the same way.
    let (_, swing) = t.user(TMT, "swing@tmt.io", "customer").await;
    for (symbol, open, close) in [
        ("LONG", J0, Some(J0 + 3 * DAY)),
        ("SHORT", J0 + DAY, Some(J0 + DAY + MIN)),
        ("OPEN", J0 + 2 * DAY, None),
    ] {
        let (s, b) = t
            .call(
                "POST",
                "/v1/me/journal",
                Some(&swing),
                Some(
                    json!({"symbol": symbol, "side": "buy", "opened_ms": open, "closed_ms": close}),
                ),
            )
            .await;
        assert_eq!(s, 200, "{b}");
    }
    let names = |b: &Value| {
        b["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["symbol"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let (mut seen, mut at) = (vec![], String::new());
    for _ in 0..3 {
        let (s, b) = t
            .call(
                "GET",
                &format!("/v1/me/journal?by=closed&limit=1{at}"),
                Some(&swing),
                None,
            )
            .await;
        assert_eq!(s, 200, "{b}");
        seen.extend(names(&b));
        at = format!(
            "&before_ms={}&before_id={}",
            b["next"]["before_ms"], b["next"]["before_id"]
        );
    }
    assert_eq!(seen, ["LONG", "OPEN", "SHORT"]);
    let (_, b) = t
        .call(
            "GET",
            &format!("/v1/me/journal?by=closed&from={}", J0 + 3 * DAY),
            Some(&swing),
            None,
        )
        .await;
    assert_eq!(names(&b), ["LONG"], "closed that day, whenever it opened");
    // Apps from before this still page by when a trade opened.
    let (_, b) = t.call("GET", "/v1/me/journal", Some(&swing), None).await;
    assert_eq!(names(&b), ["OPEN", "SHORT", "LONG"]);

    // Screenshots, the owner's alone.
    let png = talyon_hub::snapshot::testing::png();
    let (s, _, body) = t
        .raw(
            "POST",
            &format!("/v1/me/journal/{first}/images"),
            &me,
            "image/png",
            png.clone(),
        )
        .await;
    assert_eq!(s, 200, "{}", String::from_utf8_lossy(&body));
    let img: Value = serde_json::from_slice(&body).unwrap();
    let url = img["image"]["url"].as_str().unwrap().to_string();
    assert_eq!(
        t.get_bytes(&url, &me).await,
        (200, "image/png".into(), png.clone())
    );
    assert_eq!(
        t.raw(
            "POST",
            &format!("/v1/me/journal/{first}/images"),
            &me,
            "image/png",
            b"not an image".to_vec()
        )
        .await
        .0,
        400
    );

    // Nobody else reads it: not another member, not the brand's admin, not the platform's owner.
    for (who, token, tenant) in [
        ("coach", &coach, None),
        ("admin", &admin, None),
        ("platform", &platform, Some(TMT)),
    ] {
        assert_eq!(
            t.req(
                "GET",
                &format!("/v1/me/journal/{first}"),
                Some(token),
                tenant,
                None
            )
            .await
            .0,
            404,
            "{who}"
        );
        assert_eq!(
            t.req(
                "GET",
                &format!("/v1/journals/{me_id}"),
                Some(token),
                tenant,
                None
            )
            .await
            .0,
            404,
            "{who}"
        );
        assert_eq!(t.get_bytes(&url, token).await.0, 404, "{who}");
        let (_, b) = t
            .req("GET", "/v1/me/journal", Some(token), tenant, None)
            .await;
        assert!(
            b["entries"].as_array().is_none_or(|e| e.is_empty()),
            "{who}: {b}"
        );
    }
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/me/journal/{manual}"),
            Some(&coach),
            None
        )
        .await
        .0,
        404
    );

    // Shared with the coach: read only, until taken back.
    let (s, b) = t
        .call(
            "PUT",
            &format!("/v1/me/journal/shares/{coach_id}"),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(s, 200, "{b}");
    let (s, b) = t
        .call("GET", &format!("/v1/journals/{me_id}"), Some(&coach), None)
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        (
            b["entries"].as_array().unwrap().len(),
            b["summary"]["trades"].as_i64()
        ),
        (3, Some(3))
    );
    let shared_url = b["entries"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|e| e["images"].as_array().unwrap().clone())
        .next()
        .unwrap()["url"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(t.get_bytes(&shared_url, &coach).await.0, 200);
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/me/journal/{first}"),
            Some(&coach),
            Some(json!({"notes": "x"}))
        )
        .await
        .0,
        404
    );
    let (_, b) = t
        .call("GET", "/v1/me/journal/shares", Some(&coach), None)
        .await;
    assert_eq!(b["shared_to_me"][0]["id"].as_i64(), Some(me_id));
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/me/journal/shares/{coach_id}"),
            Some(&me),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call("GET", &format!("/v1/journals/{me_id}"), Some(&coach), None)
            .await
            .0,
        404
    );
    assert_eq!(t.get_bytes(&shared_url, &coach).await.0, 404);
    // Never across brands.
    let (jt_id, _) = t.user(JT, "jt@x.io", "customer").await;
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/me/journal/shares/{jt_id}"),
            Some(&me),
            None
        )
        .await
        .0,
        404
    );

    // The audit log records the share, never the journal.
    let c = t.hub.db.lock().unwrap();
    let audit =
        serde_json::to_string(&store::audit_log(&c, Some(TMT), None, 500).unwrap()).unwrap();
    assert!(
        audit.contains("journal.share") && audit.contains("journal.unshare"),
        "{audit}"
    );
    for word in ["retest", "Breakout", "London", "5001", "-20"] {
        assert!(!audit.contains(word), "{word} in the audit log");
    }
}

#[tokio::test]
async fn live_calls_show_their_links_to_the_entitled_and_remind_once_per_lead() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    let (educator_id, _) = t.user(TMT, "educator@tmt.io", "customer").await;
    let (cust_id, cust) = t.user(TMT, "cust@tmt.io", "customer").await;
    let (member_id, member) = t.verified(TMT, "member@tmt.io", &admin, 700_001).await;
    let now = t.hub.now_ms();

    // Staff schedule calls before launch; customers cannot.
    let call_a = json!({"title": "Gold weekly", "educator_id": educator_id, "starts_ms": now + 2 * 3_600_000, "duration_min": 60,
        "join_url": "https://zoom.us/j/111?pwd=open"});
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/live-calls",
            Some(&cust),
            Some(call_a.clone())
        )
        .await
        .0,
        403
    );
    let (s, b) = t
        .call("POST", "/v1/admin/live-calls", Some(&admin), Some(call_a))
        .await;
    assert_eq!(s, 200, "{b}");
    let a = b["session"]["id"].as_i64().unwrap();
    let a_start = b["session"]["starts_ms"].as_i64().unwrap();
    let (s, b) = t
        .call(
            "POST",
            "/v1/admin/live-calls",
            Some(&admin),
            Some(
                json!({"title": "Members' desk", "starts_ms": now + 3 * 3_600_000,
        "join_url": "https://zoom.us/j/222?pwd=members", "members_only": true}),
            ),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    let bb = b["session"]["id"].as_i64().unwrap();
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/live-calls",
            Some(&admin),
            Some(json!({"title": "x", "starts_ms": now, "join_url": "http://insecure"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/live-calls",
            Some(&admin),
            Some(json!({"title": "x", "starts_ms": now, "educator_id": 999_999}))
        )
        .await
        .0,
        400
    );

    // Off: members see nothing and nobody is reminded.
    assert_eq!(
        t.call("GET", "/v1/live-calls", Some(&cust), None).await.0,
        404
    );
    assert_eq!(
        t.call(
            "PUT",
            "/v1/me/live-alerts",
            Some(&cust),
            Some(json!({"on": true}))
        )
        .await
        .0,
        404
    );
    t.features(&owner, None, &["live_calls"]).await;

    let (s, b) = t.call("GET", "/v1/live-calls", Some(&cust), None).await;
    assert_eq!(s, 200, "{b}");
    let calls = b["sessions"].as_array().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        (calls[0]["id"].as_i64(), calls[0]["join_url"].as_str()),
        (Some(a), Some("https://zoom.us/j/111?pwd=open"))
    );
    assert_eq!(calls[0]["educator"]["id"].as_i64(), Some(educator_id));
    assert_eq!(
        (calls[1]["entitled"].as_bool(), &calls[1]["join_url"]),
        (Some(false), &Value::Null),
        "members only: no link for a customer"
    );
    let (_, b) = t
        .call("GET", &format!("/v1/live-calls/{bb}"), Some(&member), None)
        .await;
    assert_eq!(
        b["session"]["join_url"].as_str(),
        Some("https://zoom.us/j/222?pwd=members")
    );
    let (_, b) = t
        .call("GET", "/v1/live-calls/next", Some(&cust), None)
        .await;
    assert_eq!(
        (b["session"]["id"].as_i64(), b["alerts"].as_bool()),
        (Some(a), Some(false)),
        "{b}"
    );
    assert!(b["now_ms"].as_i64().is_some());

    // Alerts on, and phones to wake.
    for token in [&cust, &member] {
        assert_eq!(
            t.call(
                "PUT",
                "/v1/me/live-alerts",
                Some(token),
                Some(json!({"on": true}))
            )
            .await
            .0,
            200
        );
    }
    t.device(&cust, "https://push.example.com/up/cust").await;
    t.device(&member, "https://push.example.com/up/member")
        .await;

    let sorted_sent = |mut v: talyon_hub::live::Sent| {
        v.sort();
        v
    };
    // A day ahead of both: one reminder each; the members-only one to the member only.
    let sent = sorted_sent(t.hub.send_live_reminders(a_start - 16 * MIN).unwrap());
    assert_eq!(sent, sorted_sent(vec![(a, 1440, 0, 2), (bb, 1440, 0, 1)]));
    assert!(
        t.hub
            .send_live_reminders(a_start - 16 * MIN)
            .unwrap()
            .is_empty(),
        "once"
    );
    assert!(
        t.hub
            .send_live_reminders(a_start - 15 * MIN - 1)
            .unwrap()
            .is_empty()
    );
    // A quarter of an hour ahead of A.
    assert_eq!(
        t.hub.send_live_reminders(a_start - 15 * MIN).unwrap(),
        vec![(a, 15, 0, 2)]
    );
    assert!(
        t.hub
            .send_live_reminders(a_start - 5 * MIN)
            .unwrap()
            .is_empty()
    );
    assert!(
        t.hub.send_live_reminders(a_start + MIN).unwrap().is_empty(),
        "nothing once it started"
    );
    for _ in 0..100 {
        if t.pushes.pushed.lock().unwrap().len() >= 5 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let pushed = t.pushes.pushed.lock().unwrap().clone();
    assert_eq!(pushed.len(), 5, "{pushed:?}");
    assert!(pushed.iter().all(|(_, n)| n.kind == "live_call"
        && n.channel_id == 0
        && n.title.starts_with("Live call in")));
    assert!(
        pushed
            .iter()
            .filter(|(u, _)| *u == cust_id)
            .all(|(_, n)| n.event_id == a),
        "the customer is never told of the members' call"
    );
    assert!(
        pushed
            .iter()
            .any(|(u, n)| *u == member_id && n.event_id == bb && n.body == "Members' desk")
    );
    assert!(
        pushed
            .iter()
            .any(|(_, n)| n.event_id == a && n.title == "Live call in 15 min")
    );

    // Moved: it reminds again at its new time. Alerts off: not them.
    let moved = a_start + DAY;
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/live-calls/{a}"),
            Some(&admin),
            Some(json!({"starts_ms": moved}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "PUT",
            "/v1/me/live-alerts",
            Some(&cust),
            Some(json!({"on": false}))
        )
        .await
        .0,
        200
    );
    // A connected phone hears it on its stream instead of by push.
    let mut ws = t.ws(&member, None).await;
    assert_eq!(
        t.hub.send_live_reminders(moved - 15 * MIN).unwrap(),
        vec![(a, 15, 1, 0)]
    );
    let frame = ws.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (
            frame["type"].as_str(),
            frame["session_id"].as_i64(),
            frame["lead_min"].as_i64()
        ),
        (Some("live_call"), Some(a), Some(15)),
        "{frame}"
    );
    drop(ws);
    // Cancelled, or the switch off: silent.
    let (s, b) = t
        .call(
            "PATCH",
            &format!("/v1/admin/live-calls/{bb}"),
            Some(&admin),
            Some(json!({"status": "cancelled", "starts_ms": moved + DAY})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert!(
        t.hub
            .send_live_reminders(moved + DAY - 15 * MIN)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/live-calls/{bb}"),
            Some(&admin),
            Some(json!({"status": "scheduled"}))
        )
        .await
        .0,
        200
    );
    t.features(&owner, None, &[]).await;
    assert!(
        t.hub
            .send_live_reminders(moved + DAY - 15 * MIN)
            .unwrap()
            .is_empty()
    );
    let (_, b) = t
        .call("GET", "/v1/admin/live-calls", Some(&admin), None)
        .await;
    assert_eq!(
        (
            b["enabled"].as_bool(),
            b["sessions"].as_array().unwrap().len()
        ),
        (Some(false), 2),
        "staff keep working with it off"
    );
    assert_eq!(
        b["sessions"][1]["join_url"].as_str(),
        Some("https://zoom.us/j/222?pwd=members")
    );

    // Another brand never sees them, its switch on or not.
    let platform = t.platform().await;
    t.features(&platform, None, &["live_calls"]).await;
    let (_, jt) = t.user(JT, "jt@x.io", "customer").await;
    assert_eq!(
        t.call("GET", &format!("/v1/live-calls/{a}"), Some(&jt), None)
            .await
            .0,
        404
    );
    let (_, b) = t.call("GET", "/v1/live-calls", Some(&jt), None).await;
    assert_eq!(b["sessions"], json!([]));
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/live-calls/{a}"),
            Some(&platform),
            Some(json!({"title": "x"}))
        )
        .await
        .0,
        404,
        "Talyon' own brand"
    );
}

#[tokio::test]
async fn hubs_and_events_lock_members_only_details_and_hold_their_capacity() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    let (_, cust) = t.user(TMT, "cust@tmt.io", "customer").await;
    let (member_id, member) = t.verified(TMT, "member@tmt.io", &admin, 700_002).await;
    let now = t.hub.now_ms();

    let (s, b) = t
        .call(
            "POST",
            "/v1/admin/hubs",
            Some(&admin),
            Some(json!({"name": "London hub", "city": "London",
        "address": "1 Gold St", "members_only": true})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    let london = b["hub"]["id"].as_i64().unwrap();
    let (_, b) = t
        .call(
            "POST",
            "/v1/admin/hubs",
            Some(&admin),
            Some(json!({"name": "Manchester", "city": "Manchester", "address": "2 Mill Rd"})),
        )
        .await;
    let manchester = b["hub"]["id"].as_i64().unwrap();
    let (s, b) = t.call("POST", "/v1/admin/events", Some(&admin), Some(json!({"title": "UK tour: Manchester", "hub_id": manchester,
        "location": "Room 4", "starts_ms": now + DAY, "ends_ms": now + DAY + 3 * 3_600_000, "capacity": 1}))).await;
    assert_eq!(s, 200, "{b}");
    let e1 = b["event"]["id"].as_i64().unwrap();
    let (_, b) = t.call("POST", "/v1/admin/events", Some(&admin), Some(json!({"title": "Members' evening", "hub_id": london,
        "location": "Top floor", "starts_ms": now + 2 * DAY, "ends_ms": now + 2 * DAY + 3_600_000}))).await;
    let e2 = b["event"]["id"].as_i64().unwrap();
    assert_eq!(
        b["event"]["effective_members_only"].as_bool(),
        Some(true),
        "a members-only hub's events are too"
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/events",
            Some(&admin),
            Some(json!({"title": "x", "starts_ms": now, "ends_ms": now}))
        )
        .await
        .0,
        400
    );

    assert_eq!(
        t.call("GET", "/v1/hubs", Some(&cust), None).await.0,
        404,
        "off by default"
    );
    t.features(&owner, None, &["hubs_and_events"]).await;

    let (_, b) = t.call("GET", "/v1/hubs", Some(&cust), None).await;
    let lon = b["hubs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["id"] == london)
        .unwrap()
        .clone();
    assert_eq!(
        (
            lon["locked"].as_bool(),
            lon["address"].as_str(),
            lon["upcoming"].as_i64()
        ),
        (Some(true), Some(""), Some(1)),
        "{lon}"
    );
    let (_, b) = t
        .call("GET", &format!("/v1/hubs/{london}"), Some(&member), None)
        .await;
    assert_eq!(
        (b["hub"]["locked"].as_bool(), b["hub"]["address"].as_str()),
        (Some(false), Some("1 Gold St"))
    );
    let (_, b) = t
        .call("GET", &format!("/v1/events/{e2}"), Some(&cust), None)
        .await;
    assert_eq!(
        (
            b["event"]["locked"].as_bool(),
            b["event"]["location"].as_str()
        ),
        (Some(true), Some(""))
    );
    assert_eq!(
        t.call("PUT", &format!("/v1/events/{e2}/rsvp"), Some(&cust), None)
            .await
            .0,
        403
    );
    assert_eq!(
        t.call("PUT", &format!("/v1/events/{e2}/rsvp"), Some(&member), None)
            .await
            .0,
        200
    );

    // One place: taken once, idempotent, then full until given back.
    let (s, b) = t
        .call("PUT", &format!("/v1/events/{e1}/rsvp"), Some(&cust), None)
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        (
            b["event"]["going"].as_i64(),
            b["event"]["spots_left"].as_i64(),
            b["event"]["rsvp"].as_bool()
        ),
        (Some(1), Some(0), Some(true))
    );
    assert_eq!(
        t.call("PUT", &format!("/v1/events/{e1}/rsvp"), Some(&cust), None)
            .await
            .1["event"]["going"]
            .as_i64(),
        Some(1)
    );
    let (s, b) = t
        .call("PUT", &format!("/v1/events/{e1}/rsvp"), Some(&member), None)
        .await;
    assert_eq!((s, b["error"].as_str()), (403, Some("this event is full")));
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/events/{e1}/rsvp"),
            Some(&cust),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call("PUT", &format!("/v1/events/{e1}/rsvp"), Some(&member), None)
            .await
            .0,
        200
    );

    let (_, b) = t.call("GET", "/v1/me/rsvps", Some(&member), None).await;
    let mine: Vec<i64> = b["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_i64().unwrap())
        .collect();
    assert_eq!(mine, vec![e1, e2]);
    let (_, b) = t.call("GET", "/v1/events/next", Some(&cust), None).await;
    assert_eq!(b["event"]["id"].as_i64(), Some(e1));
    let (_, b) = t
        .call(
            "GET",
            &format!("/v1/events?hub={manchester}"),
            Some(&cust),
            None,
        )
        .await;
    assert_eq!(b["events"].as_array().unwrap().len(), 1);
    let (_, b) = t
        .call(
            "GET",
            &format!("/v1/admin/events/{e1}/rsvps"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(b["going"][0]["id"].as_i64(), Some(member_id));
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/admin/events/{e1}/rsvps"),
            Some(&cust),
            None
        )
        .await
        .0,
        403
    );

    // Cancelled: no new RSVPs.
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/events/{e1}"),
            Some(&admin),
            Some(json!({"status": "cancelled"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call("PUT", &format!("/v1/events/{e1}/rsvp"), Some(&cust), None)
            .await
            .0,
        400
    );
    let (_, b) = t.call("GET", "/v1/events", Some(&cust), None).await;
    assert!(
        b["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["id"] != e1),
        "cancelled events leave the list"
    );

    // Another brand never sees them.
    let platform = t.platform().await;
    t.features(&platform, None, &["hubs_and_events"]).await;
    let (_, jt) = t.user(JT, "jt@x.io", "customer").await;
    assert_eq!(
        t.call("GET", &format!("/v1/events/{e2}"), Some(&jt), None)
            .await
            .0,
        404
    );
    assert_eq!(
        t.call("PUT", &format!("/v1/events/{e2}/rsvp"), Some(&jt), None)
            .await
            .0,
        404
    );
    assert_eq!(
        t.call("GET", &format!("/v1/hubs/{london}"), Some(&jt), None)
            .await
            .0,
        404
    );
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/admin/hubs/{london}"),
            Some(&platform),
            None
        )
        .await
        .0,
        404
    );
    // Off again: gone for members.
    t.features(&owner, None, &[]).await;
    assert_eq!(
        t.call("GET", "/v1/events", Some(&member), None).await.0,
        404
    );
}

/// A brand with hubs and events on, its staff, and an event made by `body`.
async fn booking_setup(t: &T, body: Value) -> (String, String, i64) {
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    t.features(&owner, None, &["hubs_and_events"]).await;
    let (s, b) = t
        .call("POST", "/v1/admin/events", Some(&admin), Some(body))
        .await;
    assert_eq!(s, 200, "{b}");
    (owner, admin, b["event"]["id"].as_i64().unwrap())
}

async fn put_rsvp(t: &T, ev: i64, tok: String, wait: bool) -> (u16, Value) {
    let path = format!(
        "/v1/events/{ev}/rsvp{}",
        if wait { "?waitlist=true" } else { "" }
    );
    t.call("PUT", &path, Some(&tok), None).await
}

async fn customers(t: &T, n: usize) -> Vec<(i64, String)> {
    let mut out = Vec::new();
    for i in 0..n {
        out.push(t.user(TMT, &format!("m{i}@tmt.io"), "customer").await);
    }
    out
}

async fn wait_pushes(t: &T, n: usize) -> Vec<(i64, talyon_hub::push::PushNote)> {
    for _ in 0..200 {
        if t.pushes.pushed.lock().unwrap().len() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    t.pushes.pushed.lock().unwrap().clone()
}

#[tokio::test]
async fn concurrent_bookings_never_exceed_capacity() {
    let t = start().await;
    let now = t.hub.now_ms();
    let (_, admin, ev) = booking_setup(&t, json!({"title": "Workshop", "starts_ms": now + DAY, "ends_ms": now + DAY + HOUR, "capacity": 3})).await;
    let people = customers(&t, 12).await;

    // Six at once for three places, without the waiting list: three get one.
    let path = format!("/v1/events/{ev}/rsvp");
    let tries = people[..6]
        .iter()
        .map(|(_, tok)| t.call("PUT", &path, Some(tok), None));
    let got: Vec<u16> = futures::future::join_all(tries)
        .await
        .into_iter()
        .map(|(s, _)| s)
        .collect();
    assert_eq!(got.iter().filter(|s| **s == 200).count(), 3, "{got:?}");
    assert_eq!(got.iter().filter(|s| **s == 403).count(), 3, "{got:?}");
    // The rest at once with the waiting list: all wait, in some order, none booked.
    let wpath = format!("/v1/events/{ev}/rsvp?waitlist=true");
    let tries = people[6..]
        .iter()
        .map(|(_, tok)| t.call("PUT", &wpath, Some(tok), None));
    let got = futures::future::join_all(tries).await;
    assert!(
        got.iter()
            .all(|(s, b)| *s == 200 && b["event"]["my_booking"] == "waiting"),
        "{got:?}"
    );
    let mut positions: Vec<i64> = got
        .iter()
        .map(|(_, b)| b["event"]["waiting_position"].as_i64().unwrap())
        .collect();
    positions.sort();
    assert_eq!(positions, vec![1, 2, 3, 4, 5, 6]);

    let (_, b) = t
        .call("GET", &format!("/v1/events/{ev}"), Some(&people[0].1), None)
        .await;
    assert_eq!(
        (
            b["event"]["going"].as_i64(),
            b["event"]["spots_left"].as_i64(),
            b["event"]["waiting"].as_i64()
        ),
        (Some(3), Some(0), Some(6)),
        "{b}"
    );
    // The schema refuses a fourth booked row, whatever writes it.
    {
        let c = t.hub.db.lock().unwrap();
        let err = c
            .execute(
                q("UPDATE meetup_rsvps SET state = 'booked' WHERE meetup_id = ?1 AND state = 'waiting'",
                  "UPDATE meetup_rsvps SET state = 'booked' WHERE meetup_id = $p1 AND state = 'waiting'"),
                [ev],
            )
            .unwrap_err();
        assert!(err.to_string().contains("this event is full"), "{err}");
    }
    // Raising the capacity books the first two waiting; no limit books them all.
    let (s, b) = t
        .call(
            "PATCH",
            &format!("/v1/admin/events/{ev}"),
            Some(&admin),
            Some(json!({"capacity": 5})),
        )
        .await;
    assert_eq!(
        (
            s,
            b["event"]["going"].as_i64(),
            b["event"]["waiting"].as_i64()
        ),
        (200, Some(5), Some(4)),
        "{b}"
    );
    // Lowering it takes no one's place.
    let (_, b) = t
        .call(
            "PATCH",
            &format!("/v1/admin/events/{ev}"),
            Some(&admin),
            Some(json!({"capacity": 1})),
        )
        .await;
    assert_eq!(b["event"]["going"].as_i64(), Some(5));
    let (_, b) = t
        .call(
            "PATCH",
            &format!("/v1/admin/events/{ev}"),
            Some(&admin),
            Some(json!({"capacity": null})),
        )
        .await;
    assert_eq!(
        (b["event"]["going"].as_i64(), b["event"]["waiting"].as_i64()),
        (Some(9), Some(0)),
        "{b}"
    );
}

#[tokio::test]
async fn the_waiting_list_is_served_in_order_and_told() {
    let t = start().await;
    let now = t.hub.now_ms();
    let (_, admin, ev) = booking_setup(&t, json!({"title": "Masterclass", "starts_ms": now + DAY, "ends_ms": now + DAY + HOUR, "capacity": 1})).await;
    let p = customers(&t, 4).await;
    let (a, b, c, d) = (&p[0], &p[1], &p[2], &p[3]);
    let book = |tok: &str, wait: bool| put_rsvp(&t, ev, tok.to_string(), wait);
    let (s, r) = book(&a.1, false).await;
    assert_eq!(
        (
            s,
            r["event"]["my_booking"].as_str(),
            r["event"]["rsvp"].as_bool()
        ),
        (200, Some("booked"), Some(true)),
        "{r}"
    );
    let (s, r) = book(&b.1, false).await;
    assert_eq!(
        (s, r["error"].as_str()),
        (403, Some("this event is full")),
        "a bare booking never joins the list"
    );
    for (who, pos) in [(b, 1), (c, 2), (d, 3)] {
        let (_, r) = book(&who.1, true).await;
        assert_eq!(
            (
                r["event"]["my_booking"].as_str(),
                r["event"]["waiting_position"].as_i64(),
                r["event"]["rsvp"].as_bool()
            ),
            (Some("waiting"), Some(pos), Some(false)),
            "{r}"
        );
    }
    // B leaves and comes back: to the back of the line.
    assert_eq!(
        t.call("DELETE", &format!("/v1/events/{ev}/rsvp"), Some(&b.1), None)
            .await
            .0,
        200
    );
    let (_, r) = book(&b.1, true).await;
    assert_eq!(r["event"]["waiting_position"].as_i64(), Some(3));
    let (_, r) = t
        .call("GET", &format!("/v1/events/{ev}"), Some(&c.1), None)
        .await;
    assert_eq!(r["event"]["waiting_position"].as_i64(), Some(1));

    // C will hear it on the stream, D by push.
    t.device(&c.1, "https://push.example.com/up/c").await;
    let mut ws = t.ws(&c.1, None).await;
    let (s, r) = t
        .call("DELETE", &format!("/v1/events/{ev}/rsvp"), Some(&a.1), None)
        .await;
    assert_eq!(
        (s, r["rsvp"].as_bool(), r["event"]["my_booking"].clone()),
        (200, Some(false), Value::Null),
        "{r}"
    );
    let frame = ws.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (
            frame["type"].as_str(),
            frame["event_id"].as_i64(),
            frame["state"].as_str()
        ),
        (Some("event_booking"), Some(ev), Some("booked")),
        "{frame}"
    );
    let (_, r) = t
        .call("GET", &format!("/v1/events/{ev}"), Some(&c.1), None)
        .await;
    assert_eq!(
        (
            r["event"]["my_booking"].as_str(),
            r["event"]["going"].as_i64(),
            r["event"]["waiting"].as_i64()
        ),
        (Some("booked"), Some(1), Some(2))
    );
    let (_, r) = t
        .call("GET", &format!("/v1/events/{ev}"), Some(&d.1), None)
        .await;
    assert_eq!(r["event"]["waiting_position"].as_i64(), Some(1));
    drop(ws);

    // C cancels while offline: D is booked and pushed.
    t.device(&d.1, "https://push.example.com/up/d").await;
    assert_eq!(
        t.call("DELETE", &format!("/v1/events/{ev}/rsvp"), Some(&c.1), None)
            .await
            .0,
        200
    );
    let pushed = wait_pushes(&t, 1).await;
    assert_eq!(pushed.len(), 1, "{pushed:?}");
    assert_eq!(
        (
            pushed[0].0,
            pushed[0].1.kind.as_str(),
            pushed[0].1.event_id,
            pushed[0].1.title.as_str()
        ),
        (d.0, "event_booking", ev, "You have a place")
    );
    assert_eq!(pushed[0].1.collapse_id(), format!("event-booking-{ev}"));
    // Leaving the waiting list frees nothing and tells nobody.
    assert_eq!(
        t.call("DELETE", &format!("/v1/events/{ev}/rsvp"), Some(&b.1), None)
            .await
            .0,
        200
    );
    let (_, r) = t
        .call(
            "GET",
            &format!("/v1/admin/events/{ev}/rsvps"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(
        (r["booked"].as_i64(), r["waiting"].as_i64()),
        (Some(1), Some(0)),
        "{r}"
    );
    assert_eq!(r["going"][0]["id"].as_i64(), Some(d.0));

    // Once it has started, a cancellation books nobody.
    let (_, r) = book(&b.1, true).await;
    assert_eq!(r["event"]["my_booking"].as_str(), Some("waiting"));
    let (_, r) = t.call("GET", "/v1/me/rsvps", Some(&b.1), None).await;
    assert_eq!(
        r["events"][0]["my_booking"].as_str(),
        Some("waiting"),
        "my list holds waiting places too"
    );
    {
        let c = t.hub.db.lock().unwrap();
        let tx_user = store::user_in(&c, TMT, d.0).unwrap().unwrap();
        let (_, promoted) = talyon_hub::meetups::cancel(&c, &tx_user, ev, now + DAY + 1).unwrap();
        assert!(promoted.is_empty());
    }
}

#[tokio::test]
async fn cut_off_members_only_and_online_links() {
    let t = start().await;
    let now = t.hub.now_ms();
    // Starts in two hours; bookings closed three hours before.
    let (_, admin, closed) = booking_setup(&t, json!({"title": "Breakfast", "starts_ms": now + 2 * HOUR, "ends_ms": now + 3 * HOUR, "cutoff_min": 180})).await;
    let p = customers(&t, 2).await;
    let (_, member) = t.verified(TMT, "member@tmt.io", &admin, 700_010).await;
    let (_, r) = t
        .call("GET", &format!("/v1/events/{closed}"), Some(&p[0].1), None)
        .await;
    assert_eq!(
        (
            r["event"]["booking_open"].as_bool(),
            r["event"]["booking_closes_ms"].as_i64()
        ),
        (Some(false), Some(now + 2 * HOUR - 180 * MIN)),
        "{r}"
    );
    let (s, r) = t
        .call(
            "PUT",
            &format!("/v1/events/{closed}/rsvp?waitlist=true"),
            Some(&p[0].1),
            None,
        )
        .await;
    assert_eq!(
        (s, r["error"].as_str()),
        (400, Some("bookings for this event have closed"))
    );
    // Moved later, it opens; a place taken before the cut-off may still be given back after it.
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/events/{closed}"),
            Some(&admin),
            Some(json!({"cutoff_min": 60}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/events/{closed}/rsvp"),
            Some(&p[0].1),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/events/{closed}"),
            Some(&admin),
            Some(json!({"cutoff_min": 180}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/events/{closed}/rsvp"),
            Some(&p[0].1),
            None
        )
        .await
        .0,
        200
    );

    // Online: the link needs https, shows only once booked, and never to the locked.
    let base = json!({"title": "Online desk", "kind": "online", "starts_ms": now + DAY, "ends_ms": now + DAY + HOUR, "members_only": true, "capacity": 1});
    let mut bad = base.clone();
    assert_eq!(
        t.call("POST", "/v1/admin/events", Some(&admin), Some(bad.clone()))
            .await
            .0,
        400,
        "online needs a link"
    );
    bad["join_url"] = json!("http://insecure.example.com");
    assert_eq!(
        t.call("POST", "/v1/admin/events", Some(&admin), Some(bad))
            .await
            .0,
        400
    );
    let in_person_link = json!({"title": "x", "join_url": "https://meet.example.com/a", "starts_ms": now + DAY, "ends_ms": now + DAY + HOUR});
    assert_eq!(
        t.call(
            "POST",
            "/v1/admin/events",
            Some(&admin),
            Some(in_person_link)
        )
        .await
        .0,
        400
    );
    let mut ok = base.clone();
    ok["join_url"] = json!("https://meet.example.com/desk?pwd=1");
    let (s, r) = t
        .call("POST", "/v1/admin/events", Some(&admin), Some(ok))
        .await;
    assert_eq!(s, 200, "{r}");
    let online = r["event"]["id"].as_i64().unwrap();
    assert_eq!(
        r["event"]["join_url"].as_str(),
        Some("https://meet.example.com/desk?pwd=1"),
        "staff see it"
    );
    let (_, r) = t
        .call("GET", &format!("/v1/events/{online}"), Some(&member), None)
        .await;
    assert_eq!(
        (r["event"]["kind"].as_str(), &r["event"]["join_url"]),
        (Some("online"), &Value::Null),
        "not booked yet: {r}"
    );
    let (s, r) = t
        .call(
            "PUT",
            &format!("/v1/events/{online}/rsvp?waitlist=true"),
            Some(&p[0].1),
            None,
        )
        .await;
    assert_eq!(
        (s, r["error"].as_str()),
        (403, Some("this event is for members only")),
        "nor its waiting list"
    );
    let (_, r) = t
        .call(
            "PUT",
            &format!("/v1/events/{online}/rsvp"),
            Some(&member),
            None,
        )
        .await;
    assert_eq!(
        r["event"]["join_url"].as_str(),
        Some("https://meet.example.com/desk?pwd=1")
    );
    let (_, r) = t
        .call("GET", &format!("/v1/events/{online}"), Some(&p[1].1), None)
        .await;
    assert_eq!(
        (
            r["event"]["locked"].as_bool(),
            &r["event"]["join_url"],
            r["event"]["booking_open"].as_bool()
        ),
        (Some(true), &Value::Null, Some(false))
    );
    let (s, kind, ics) = t
        .get_bytes(&format!("/v1/events/{online}/ics"), &member)
        .await;
    let ics = String::from_utf8(ics).unwrap();
    assert_eq!((s, kind.as_str()), (200, "text/calendar; charset=utf-8"));
    assert!(
        ics.contains("SUMMARY:Online desk\r\n")
            && ics.contains("URL:https://meet.example.com/desk?pwd=1\r\n"),
        "{ics}"
    );
    let (_, _, ics) = t
        .get_bytes(&format!("/v1/events/{online}/ics"), &p[1].1)
        .await;
    assert!(
        !String::from_utf8(ics).unwrap().contains("meet.example.com"),
        "never in a non-booked member's file"
    );
}

#[tokio::test]
async fn a_members_calendar_feed_is_secret_revocable_and_follows_the_switch() {
    let t = start().await;
    let now = t.hub.now_ms();
    let (owner, admin, ev) = booking_setup(&t, json!({"title": "Tour, Leeds", "starts_ms": now + DAY, "ends_ms": now + DAY + HOUR, "capacity": 1})).await;
    let (_, b2) = t
        .call(
            "POST",
            "/v1/admin/events",
            Some(&admin),
            Some(json!({"title": "Not mine", "starts_ms": now + DAY, "ends_ms": now + DAY + HOUR})),
        )
        .await;
    assert!(b2["event"]["id"].as_i64().is_some());
    let p = customers(&t, 2).await;
    assert_eq!(
        t.call("PUT", &format!("/v1/events/{ev}/rsvp"), Some(&p[0].1), None)
            .await
            .0,
        200
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/events/{ev}/rsvp?waitlist=true"),
            Some(&p[1].1),
            None
        )
        .await
        .0,
        200
    );

    let (_, r) = t
        .call("GET", "/v1/me/calendar-feed", Some(&p[1].1), None)
        .await;
    assert_eq!(r, json!({"active": false, "created_ms": null}));
    let (s, r) = t
        .call("POST", "/v1/me/calendar-feed", Some(&p[1].1), None)
        .await;
    assert_eq!((s, r["active"].as_bool()), (200, Some(true)), "{r}");
    let path = r["path"].as_str().unwrap().to_string();
    assert!(
        path.starts_with("/v1/calendar/") && path.ends_with(".ics") && path.len() > 50,
        "{path}"
    );
    let fetch = |path: String| {
        let url = format!("{}{path}", t.base);
        async move {
            let resp = reqwest::get(url).await.unwrap();
            let s = resp.status().as_u16();
            (s, resp.text().await.unwrap())
        }
    };
    let (s, body) = fetch(path.clone()).await;
    assert_eq!(s, 200, "no sign-in: the link is the key");
    assert!(
        body.contains("SUMMARY:Tour\\, Leeds (waiting list\\, number 1)\r\n"),
        "{body}"
    );
    assert!(!body.contains("Not mine"), "only their own places");
    assert!(
        body.contains("X-WR-CALNAME:Partner Brand events\r\n"),
        "{body}"
    );
    assert_eq!(
        fetch("/v1/calendar/not-a-real-token.ics".into()).await.0,
        404
    );
    assert_eq!(
        fetch(path.trim_end_matches(".ics").to_string()).await.0,
        404,
        "the .ics is part of the link"
    );
    // A place opens: the feed says so.
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/events/{ev}/rsvp"),
            Some(&p[0].1),
            None
        )
        .await
        .0,
        200
    );
    assert!(
        fetch(path.clone())
            .await
            .1
            .contains("SUMMARY:Tour\\, Leeds\r\n")
    );
    // Cancelled: still in the feed, marked.
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/events/{ev}"),
            Some(&admin),
            Some(json!({"status": "cancelled"}))
        )
        .await
        .0,
        200
    );
    assert!(fetch(path.clone()).await.1.contains("STATUS:CANCELLED\r\n"));
    // A new link ends the old one; turning it off ends both.
    let (_, r) = t
        .call("POST", "/v1/me/calendar-feed", Some(&p[1].1), None)
        .await;
    let path2 = r["path"].as_str().unwrap().to_string();
    assert_ne!(path, path2);
    assert_eq!(fetch(path.clone()).await.0, 404);
    assert_eq!(fetch(path2.clone()).await.0, 200);
    t.features(&owner, None, &[]).await;
    assert_eq!(fetch(path2.clone()).await.0, 404, "events off: no feed");
    t.features(&owner, None, &["hubs_and_events"]).await;
    assert_eq!(fetch(path2.clone()).await.0, 200);
    assert_eq!(
        t.call("DELETE", "/v1/me/calendar-feed", Some(&p[1].1), None)
            .await
            .1,
        json!({"active": false})
    );
    assert_eq!(fetch(path2).await.0, 404);
}

#[tokio::test]
async fn reminders_go_to_the_booked_a_day_and_an_hour_before() {
    let t = start().await;
    let now = t.hub.now_ms();
    let start_ms = now + 2 * DAY;
    let (owner, admin, ev) = booking_setup(&t, json!({"title": "Leeds tour", "starts_ms": start_ms, "ends_ms": start_ms + HOUR, "capacity": 1})).await;
    let p = customers(&t, 2).await;
    assert_eq!(
        t.call("PUT", &format!("/v1/events/{ev}/rsvp"), Some(&p[0].1), None)
            .await
            .0,
        200
    );
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/events/{ev}/rsvp?waitlist=true"),
            Some(&p[1].1),
            None
        )
        .await
        .0,
        200
    );
    t.device(&p[0].1, "https://push.example.com/up/a").await;
    t.device(&p[1].1, "https://push.example.com/up/b").await;

    assert!(
        t.hub
            .send_event_reminders(start_ms - DAY - MIN)
            .unwrap()
            .is_empty(),
        "too early"
    );
    assert_eq!(
        t.hub.send_event_reminders(start_ms - DAY).unwrap(),
        vec![(ev, 1440, 0, 1)],
        "the booked only"
    );
    assert!(
        t.hub
            .send_event_reminders(start_ms - DAY + MIN)
            .unwrap()
            .is_empty(),
        "once"
    );
    assert!(
        t.hub
            .send_event_reminders(start_ms - 16 * MIN)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        t.hub.send_event_reminders(start_ms - 15 * MIN).unwrap(),
        vec![(ev, 15, 0, 1)]
    );
    assert!(
        t.hub
            .send_event_reminders(start_ms - MIN)
            .unwrap()
            .is_empty()
    );
    assert!(
        t.hub
            .send_event_reminders(start_ms + MIN)
            .unwrap()
            .is_empty(),
        "nothing once it started"
    );
    let pushed = wait_pushes(&t, 2).await;
    assert_eq!(pushed.len(), 2, "{pushed:?}");
    assert!(pushed.iter().all(|(u, n)| *u == p[0].0
        && n.kind == "event_reminder"
        && n.event_id == ev
        && n.body == "Leeds tour"));
    assert_eq!(
        (pushed[0].1.title.as_str(), pushed[1].1.title.as_str()),
        ("Starts in 24 hours", "Starts in 15 min")
    );

    // Moved: reminds again. Switched off, or cancelled: silent.
    let moved = start_ms + DAY;
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/events/{ev}"),
            Some(&admin),
            Some(json!({"starts_ms": moved, "ends_ms": moved + HOUR}))
        )
        .await
        .0,
        200
    );
    t.features(&owner, None, &[]).await;
    assert!(
        t.hub
            .send_event_reminders(moved - 15 * MIN)
            .unwrap()
            .is_empty()
    );
    t.features(&owner, None, &["hubs_and_events"]).await;
    let mut ws = t.ws(&p[0].1, None).await;
    assert_eq!(
        t.hub.send_event_reminders(moved - 10 * MIN).unwrap(),
        vec![(ev, 15, 1, 0)]
    );
    let frame = ws.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (
            frame["type"].as_str(),
            frame["event_id"].as_i64(),
            frame["lead_min"].as_i64()
        ),
        (Some("event_reminder"), Some(ev), Some(15)),
        "{frame}"
    );
    // Cancelling tells the booked and the waiting.
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/events/{ev}"),
            Some(&admin),
            Some(json!({"status": "cancelled"}))
        )
        .await
        .0,
        200
    );
    let frame = ws.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(frame["type"].as_str(), Some("event_cancelled"), "{frame}");
    let pushed = wait_pushes(&t, 3).await;
    assert!(
        pushed
            .iter()
            .any(|(u, n)| *u == p[1].0 && n.kind == "event_cancelled"),
        "{pushed:?}"
    );
    assert!(
        t.hub
            .send_event_reminders(moved - 5 * MIN)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn staff_run_series_attendees_check_in_csv_and_messages_inside_their_brand() {
    let t = start().await;
    let now = t.hub.now_ms();
    let first = now + DAY;
    let starts = [first + 7 * DAY + HOUR, first + 14 * DAY + HOUR];
    let (_, admin, ev) = booking_setup(
        &t,
        json!({"title": "Weekly desk", "starts_ms": first, "ends_ms": first + HOUR, "capacity": 2,
        "repeat": {"every": "week", "count": 3, "starts_ms": starts}}),
    )
    .await;
    let (_, r) = t
        .call(
            "GET",
            &format!("/v1/admin/events?from_ms={now}&to_ms={}", now + 30 * DAY),
            Some(&admin),
            None,
        )
        .await;
    let series: Vec<&Value> = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["series_id"] == json!(ev))
        .collect();
    assert_eq!(series.len(), 3, "{r}");
    assert_eq!(
        series[1]["starts_ms"].as_i64(),
        Some(starts[0]),
        "the device's local times are kept"
    );
    assert_eq!(
        series[2]["ends_ms"].as_i64(),
        Some(starts[1] + HOUR),
        "each keeps the first one's length"
    );
    assert!(series.iter().all(|e| e["repeat_every"] == "week"));
    let (second, third) = (
        series[1]["id"].as_i64().unwrap(),
        series[2]["id"].as_i64().unwrap(),
    );
    let bad = json!({"title": "x", "starts_ms": first, "ends_ms": first + HOUR, "repeat": {"every": "week", "count": 3, "starts_ms": [first + DAY]}});
    assert_eq!(
        t.call("POST", "/v1/admin/events", Some(&admin), Some(bad))
            .await
            .0,
        400
    );

    // Each occurrence has its own bookings.
    let p = customers(&t, 3).await;
    for (_, tok) in &p[..2] {
        assert_eq!(
            t.call("PUT", &format!("/v1/events/{second}/rsvp"), Some(tok), None)
                .await
                .0,
            200
        );
    }
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/events/{second}/rsvp?waitlist=true"),
            Some(&p[2].1),
            None
        )
        .await
        .0,
        200
    );
    let (_, r) = t
        .call("GET", &format!("/v1/events/{third}"), Some(&p[0].1), None)
        .await;
    assert_eq!(
        (
            r["event"]["going"].as_i64(),
            r["event"]["my_booking"].clone()
        ),
        (Some(0), Value::Null)
    );
    // A calendar month for a member; "mine" narrows it.
    let (_, r) = t
        .call(
            "GET",
            &format!("/v1/events?from_ms={now}&to_ms={}", now + 30 * DAY),
            Some(&p[0].1),
            None,
        )
        .await;
    assert_eq!(r["events"].as_array().unwrap().len(), 3);
    let (_, r) = t
        .call(
            "GET",
            &format!(
                "/v1/events?from_ms={now}&to_ms={}&mine=true",
                now + 30 * DAY
            ),
            Some(&p[0].1),
            None,
        )
        .await;
    assert_eq!(
        r["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![second]
    );
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/events?from_ms={now}"),
            Some(&p[0].1),
            None
        )
        .await
        .0,
        400
    );

    // Renamed from the second on: the first keeps its name and times.
    let (s, r) = t
        .call(
            "PATCH",
            &format!("/v1/admin/events/{second}"),
            Some(&admin),
            Some(json!({"title": "Weekly desk (new room)", "series": true})),
        )
        .await;
    assert_eq!(
        (s, r["updated"].as_array().map(Vec::len)),
        (200, Some(2)),
        "{r}"
    );
    let (_, r) = t
        .call("GET", &format!("/v1/events/{ev}"), Some(&p[0].1), None)
        .await;
    assert_eq!(r["event"]["title"].as_str(), Some("Weekly desk"));
    let (_, r) = t
        .call("GET", &format!("/v1/events/{third}"), Some(&p[0].1), None)
        .await;
    assert_eq!(
        (
            r["event"]["title"].as_str(),
            r["event"]["starts_ms"].as_i64()
        ),
        (Some("Weekly desk (new room)"), Some(starts[1]))
    );

    // The list, check-in (booked only), CSV.
    let (_, r) = t
        .call(
            "GET",
            &format!("/v1/admin/events/{second}/rsvps"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(
        (
            r["booked"].as_i64(),
            r["waiting"].as_i64(),
            r["attended"].as_i64()
        ),
        (Some(2), Some(1), Some(0)),
        "{r}"
    );
    assert_eq!(r["attendees"][2]["state"].as_str(), Some("waiting"));
    assert_eq!(r["attendees"][2]["position"].as_i64(), Some(1));
    let check_in = format!("/v1/admin/events/{second}/check-in");
    assert_eq!(
        t.call(
            "POST",
            &check_in,
            Some(&admin),
            Some(json!({"user_id": p[0].0, "attended": true}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "POST",
            &check_in,
            Some(&admin),
            Some(json!({"user_id": p[2].0, "attended": true}))
        )
        .await
        .0,
        400,
        "the waiting are not checked in"
    );
    let (_, r) = t
        .call("GET", &format!("/v1/events/{second}"), Some(&p[0].1), None)
        .await;
    assert_eq!(r["event"]["attended"].as_bool(), Some(true));
    let (s, kind, csv) = t
        .get_bytes(&format!("/v1/admin/events/{second}/attendees.csv"), &admin)
        .await;
    let csv = String::from_utf8(csv).unwrap();
    assert_eq!((s, kind.as_str()), (200, "text/csv; charset=utf-8"));
    assert_eq!(csv.lines().count(), 4, "{csv}");
    assert!(csv.starts_with("name,state,waiting_position,joined_utc,attended\r\n"));
    assert_eq!(csv.matches(",yes").count(), 1);

    // A message to the waiting reaches only them.
    t.device(&p[0].1, "https://push.example.com/up/0").await;
    t.device(&p[2].1, "https://push.example.com/up/2").await;
    let (s, r) = t
        .call(
            "POST",
            &format!("/v1/admin/events/{second}/message"),
            Some(&admin),
            Some(json!({"text": "A second room is opening.", "to": "waiting"})),
        )
        .await;
    assert_eq!(
        (s, r["recipients"].as_i64(), r["pushed"].as_i64()),
        (200, Some(1), Some(1)),
        "{r}"
    );
    let pushed = wait_pushes(&t, 1).await;
    assert_eq!(
        (
            pushed[0].0,
            pushed[0].1.kind.as_str(),
            pushed[0].1.body.as_str()
        ),
        (p[2].0, "event_message", "A second room is opening.")
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/events/{second}/message"),
            Some(&admin),
            Some(json!({"text": " "}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/events/{second}/message"),
            Some(&admin),
            Some(json!({"text": "x", "to": "all"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/admin/events/{second}/rsvps"),
            Some(&p[0].1),
            None
        )
        .await
        .0,
        403
    );

    // Another brand's staff reach none of it.
    let platform = t.platform().await;
    for (m, path, body) in [
        ("GET", format!("/v1/admin/events/{second}/rsvps"), None),
        (
            "GET",
            format!("/v1/admin/events/{second}/attendees.csv"),
            None,
        ),
        (
            "POST",
            format!("/v1/admin/events/{second}/check-in"),
            Some(json!({"user_id": p[1].0, "attended": true})),
        ),
        (
            "POST",
            format!("/v1/admin/events/{second}/message"),
            Some(json!({"text": "hi"})),
        ),
        (
            "DELETE",
            format!("/v1/admin/events/{second}?series=true"),
            None,
        ),
    ] {
        assert_eq!(
            t.call(m, &path, Some(&platform), body).await.0,
            404,
            "{m} {path}"
        );
    }
    let (_, jt) = t.user(JT, "jt@x.io", "customer").await;
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/events/{second}/rsvp?waitlist=true"),
            Some(&jt),
            None
        )
        .await
        .0,
        404
    );

    // Delete from the second on: the first stays.
    let (s, r) = t
        .call(
            "DELETE",
            &format!("/v1/admin/events/{second}?series=true"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(
        (s, r["occurrences"].as_array().map(Vec::len)),
        (200, Some(2)),
        "{r}"
    );
    assert_eq!(
        t.call("GET", &format!("/v1/events/{ev}"), Some(&p[0].1), None)
            .await
            .0,
        200
    );
    assert_eq!(
        t.call("GET", &format!("/v1/events/{third}"), Some(&p[0].1), None)
            .await
            .0,
        404
    );
}

#[tokio::test]
async fn trader_profiles_show_providers_to_their_own_brand() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    let (p_id, pro) = t.user(TMT, "pro@tmt.io", "customer").await;
    let (_, cust) = t.user(TMT, "cust@tmt.io", "customer").await;
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/users/{p_id}"),
            Some(&admin),
            Some(json!({"name": "Omega", "provider": true}))
        )
        .await
        .0,
        200
    );

    let path = json!([{"kind": "course", "title": "Foundations", "course_id": "rf-01"},
        {"kind": "link", "title": "My levels", "url": "https://example.com/levels"}, {"kind": "note", "title": "Then practise", "note": "Demo first."}]);
    let (s, b) = t.call("PATCH", &format!("/v1/admin/traders/{p_id}"), Some(&admin), Some(json!({"headline": "Gold scalper",
        "bio": "Ten years on XAU.\nRisk first.", "specialities": ["XAU", "EMA", "xau"], "path": path}))).await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(b["profile"]["specialities"], json!(["XAU", "EMA"]));
    for bad in [
        json!({"path": [{"kind": "link", "title": "no url"}]}),
        json!({"path": [{"kind": "link", "title": "x", "url": "http://plain"}]}),
        json!({"path": [{"kind": "video", "title": "x"}]}),
        json!({"bio": "x", "password": "y"}),
    ] {
        assert_eq!(
            t.call(
                "PATCH",
                &format!("/v1/admin/traders/{p_id}"),
                Some(&admin),
                Some(bad.clone())
            )
            .await
            .0,
            400,
            "{bad}"
        );
    }

    assert_eq!(
        t.call("GET", "/v1/traders", Some(&cust), None).await.0,
        404,
        "off by default"
    );
    t.features(&owner, None, &["trader_profiles"]).await;
    let (_, b) = t.call("GET", "/v1/traders", Some(&cust), None).await;
    let list = b["traders"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{b}");
    assert_eq!(
        (
            list[0]["id"].as_i64(),
            list[0]["headline"].as_str(),
            list[0]["following"].as_bool()
        ),
        (Some(p_id), Some("Gold scalper"), Some(false))
    );
    assert!(list[0].get("bio").is_none(), "the list is the card");
    let (_, b) = t
        .call("GET", &format!("/v1/traders/{p_id}"), Some(&cust), None)
        .await;
    let titles: Vec<&str> = b["trader"]["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, vec!["Foundations", "My levels", "Then practise"]);
    assert_eq!(
        b["trader"]["bio"].as_str(),
        Some("Ten years on XAU.\nRisk first.")
    );

    // Follow is the existing follow.
    assert_eq!(
        t.call("PUT", &format!("/v1/follows/{p_id}"), Some(&cust), None)
            .await
            .0,
        200
    );
    let (_, b) = t
        .call("GET", &format!("/v1/traders/{p_id}"), Some(&cust), None)
        .await;
    assert_eq!(
        (
            b["trader"]["following"].as_bool(),
            b["trader"]["followers"].as_i64()
        ),
        (Some(true), Some(1))
    );

    // The trader edits their own; a customer has no trader profile.
    let (s, b) = t
        .call(
            "PATCH",
            "/v1/me/trader-profile",
            Some(&pro),
            Some(json!({"learning_notes": "Start with risk."})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        b["profile"]["headline"].as_str(),
        Some("Gold scalper"),
        "a patch keeps what it leaves out"
    );
    assert_eq!(
        t.call(
            "PATCH",
            "/v1/me/trader-profile",
            Some(&cust),
            Some(json!({"bio": "me"}))
        )
        .await
        .0,
        403
    );
    let png = talyon_hub::snapshot::testing::png();
    let (s, _, body) = t
        .raw(
            "PUT",
            "/v1/me/trader-profile/avatar",
            &pro,
            "image/png",
            png.clone(),
        )
        .await;
    assert_eq!(s, 200, "{}", String::from_utf8_lossy(&body));
    assert_eq!(
        t.get_bytes(&format!("/v1/traders/{p_id}/avatar"), &cust)
            .await,
        (200, "image/png".into(), png.clone())
    );
    let mut big = png.clone();
    big.resize(700 * 1024, 0);
    assert_eq!(
        t.raw(
            "PUT",
            "/v1/me/trader-profile/avatar",
            &pro,
            "image/png",
            big
        )
        .await
        .0,
        400
    );

    // Only their own brand sees them; removing the flag hides them.
    let platform = t.platform().await;
    t.features(&platform, None, &["trader_profiles"]).await;
    let (_, jt) = t.user(JT, "jt@x.io", "customer").await;
    assert_eq!(
        t.call("GET", &format!("/v1/traders/{p_id}"), Some(&jt), None)
            .await
            .0,
        404
    );
    assert_eq!(
        t.get_bytes(&format!("/v1/traders/{p_id}/avatar"), &jt)
            .await
            .0,
        404
    );
    assert_eq!(
        t.call("GET", "/v1/traders", Some(&jt), None).await.1["traders"],
        json!([])
    );
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/users/{p_id}"),
            Some(&admin),
            Some(json!({"provider": false}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call("GET", &format!("/v1/traders/{p_id}"), Some(&cust), None)
            .await
            .0,
        404
    );
    let (_, b) = t.call("GET", "/v1/admin/traders", Some(&admin), None).await;
    assert_eq!(
        b["traders"],
        json!([]),
        "only providers are listed for staff"
    );
    let (_, b) = t
        .call(
            "GET",
            &format!("/v1/admin/traders/{p_id}"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(
        (
            b["profile"]["listed"].as_bool(),
            b["profile"]["learning_notes"].as_str()
        ),
        (Some(false), Some("Start with risk."))
    );
}

#[tokio::test]
async fn calls_events_and_profiles_reach_the_mirror_but_journals_and_join_links_never_do() {
    use talyon_hub::surreal::{HubSource, Sink, SinkError, Tuning};
    #[derive(Default)]
    struct Seen(std::sync::Mutex<Vec<String>>);
    #[async_trait::async_trait]
    impl Sink for Seen {
        async fn run(&self, sql: &str) -> Result<(), SinkError> {
            self.0.lock().unwrap().push(sql.to_string());
            Ok(())
        }
    }
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    let (p_id, _) = t.user(TMT, "pro@tmt.io", "customer").await;
    let (_, me) = t.user(TMT, "me@tmt.io", "customer").await;
    let seen = Arc::new(Seen::default());
    t.hub.mirror.start(
        Arc::new(HubSource {
            hub: Arc::downgrade(&t.hub),
            prefix: String::new(),
        }),
        seen.clone(),
        Tuning {
            retry: Duration::from_millis(1),
            ..Tuning::default()
        },
    );
    let wait_for = |needle: String| {
        let seen = seen.clone();
        async move {
            for _ in 0..400 {
                if seen.0.lock().unwrap().iter().any(|s| s.contains(&needle)) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("never sent: {needle}");
        }
    };
    t.features(
        &owner,
        None,
        &[
            "journal",
            "live_calls",
            "hubs_and_events",
            "trader_profiles",
        ],
    )
    .await;
    wait_for("switches.journal = true, switches.live_calls = true, switches.hubs_and_events = true, switches.trader_profiles = true".into()).await;

    let now = t.hub.now_ms();
    let (_, b) = t.call("POST", "/v1/admin/live-calls", Some(&admin), Some(json!({"title": "Gold weekly", "starts_ms": now + DAY,
        "join_url": "https://zoom.us/j/999?pwd=never-mirrored", "recording_url": "https://youtu.be/recorded-never-mirrored"}))).await;
    let call = b["session"]["id"].as_i64().unwrap();
    wait_for(format!("UPSERT live_session:`{call}` CONTENT")).await;
    let (_, b) = t
        .call(
            "POST",
            "/v1/admin/hubs",
            Some(&admin),
            Some(json!({"name": "London hub", "city": "London"})),
        )
        .await;
    let hub = b["hub"]["id"].as_i64().unwrap();
    let (_, b) = t.call("POST", "/v1/admin/events", Some(&admin), Some(json!({"title": "Tour", "hub_id": hub, "starts_ms": now + DAY, "ends_ms": now + 2 * DAY}))).await;
    let event = b["event"]["id"].as_i64().unwrap();
    assert_eq!(
        t.call("PUT", &format!("/v1/events/{event}/rsvp"), Some(&me), None)
            .await
            .0,
        200
    );
    wait_for("->attends->event:`".into()).await;
    wait_for(format!("venue: venue:`{hub}`")).await;
    // An online event's join link and a member's calendar link stay in the hub.
    let (s, b) = t.call("POST", "/v1/admin/events", Some(&admin), Some(json!({"title": "Online", "kind": "online",
        "join_url": "https://meet.example.com/never-mirrored-event", "starts_ms": now + DAY, "ends_ms": now + DAY + HOUR}))).await;
    assert_eq!(s, 200, "{b}");
    let online = b["event"]["id"].as_i64().unwrap();
    assert_eq!(
        t.call("PUT", &format!("/v1/events/{online}/rsvp"), Some(&me), None)
            .await
            .0,
        200
    );
    wait_for(format!("UPSERT event:`{online}` CONTENT")).await;
    wait_for("kind: \"online\"".into()).await;
    let (_, b) = t
        .call("POST", "/v1/me/calendar-feed", Some(&me), None)
        .await;
    let token = b["path"]
        .as_str()
        .unwrap()
        .trim_start_matches("/v1/calendar/")
        .trim_end_matches(".ics")
        .to_string();
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/admin/traders/{p_id}"),
            Some(&admin),
            Some(json!({"bio": "Risk first."}))
        )
        .await
        .0,
        200
    );
    wait_for(format!("UPSERT trader_profile:`{p_id}` CONTENT")).await;
    assert!(
        seen.0.lock().unwrap().iter().all(|s| !s.contains(&token)),
        "a calendar link is never mirrored"
    );
    assert_eq!(
        t.call(
            "PUT",
            "/v1/me/live-alerts",
            Some(&me),
            Some(json!({"on": true}))
        )
        .await
        .0,
        200
    );
    wait_for("live_alerts = true".into()).await;
    let (s, _) = t
        .call(
            "POST",
            "/v1/me/journal/sync",
            Some(&me),
            Some(json!({"account": 5001, "trades": [trade(1, Some((MIN, 12.5)))]})),
        )
        .await;
    assert_eq!(s, 200);
    let (_, b) = t.call("GET", "/v1/me/journal", Some(&me), None).await;
    let entry = b["entries"][0]["id"].as_i64().unwrap();
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/v1/me/journal/{entry}"),
            Some(&me),
            Some(json!({"notes": "private-journal-words"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/admin/live-calls/{call}"),
            Some(&admin),
            None
        )
        .await
        .0,
        200
    );
    wait_for(format!("DELETE live_session:`{call}`")).await;

    let stats = t.hub.mirror.stats();
    assert!(stats.rejected == 0 && stats.failed == 0, "{stats:?}");
    for sql in seen.0.lock().unwrap().iter() {
        for word in [
            "never-mirrored",
            "zoom.us",
            "private-journal-words",
            "journal_",
            "5001",
            "Source VIP",
        ] {
            assert!(!sql.contains(word), "{word} in {sql}");
        }
    }
}

#[tokio::test]
async fn a_synced_trade_carries_its_deals_for_replay_and_older_apps_keep_them() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "replay-owner@tmt.io", "owner").await;
    let (_, me) = t.user(TMT, "replay@tmt.io", "customer").await;
    t.features(&owner, None, &["journal"]).await;
    let mut with = trade(7, Some((30 * MIN, 25.0)));
    with["open_comment"] = json!("VIP #123");
    with["deals"] = json!([
        {"time_ms": J0 + 7 * MIN + 30 * MIN, "volume": 0.05, "price": 4392.5, "type": "out", "comment": "tp"},
        {"time_ms": J0 + 7 * MIN, "volume": 0.1, "price": 4390.0, "type": "in", "comment": "VIP #123"},
        {"time_ms": J0 + 7 * MIN + 10 * MIN, "volume": 0.05, "price": 4391.0, "type": "partial"}]);
    let (s, b) = t
        .call(
            "POST",
            "/v1/me/journal/sync",
            Some(&me),
            Some(json!({"account": 5001, "trades": [with.clone()]})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    let id = b["entries"][0]["id"].as_i64().unwrap();
    let (_, b) = t
        .call("GET", &format!("/v1/me/journal/{id}"), Some(&me), None)
        .await;
    let e = &b["entry"];
    assert_eq!(e["open_comment"], "VIP #123");
    assert_eq!(
        e["deals"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["in", "partial", "out"],
        "oldest first"
    );
    assert_eq!(
        e["deals"][1],
        json!({"time_ms": J0 + 17 * MIN, "volume": 0.05, "price": 4391.0, "type": "partial", "comment": ""})
    );
    let (_, list) = t.call("GET", "/v1/me/journal", Some(&me), None).await;
    assert!(
        list["entries"][0].get("deals").is_none(),
        "a list leaves deals out"
    );
    // An older app sends the trade without them: they stay, and nothing changed.
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/journal/sync",
            Some(&me),
            Some(json!({"account": 5001, "trades": [trade(7, Some((30 * MIN, 25.0)))]})),
        )
        .await;
    assert_eq!(b["unchanged"], 1, "{b}");
    let (_, b) = t
        .call("GET", &format!("/v1/me/journal/{id}"), Some(&me), None)
        .await;
    assert_eq!(
        (
            b["entry"]["deals"].as_array().unwrap().len(),
            &b["entry"]["open_comment"]
        ),
        (3, &json!("VIP #123"))
    );
    // A computer that cannot tell which channel opened it leaves what the phone said.
    let mut unknown = trade(7, Some((30 * MIN, 26.0)));
    unknown["origin"] = json!("");
    unknown["comment"] = json!("");
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/journal/sync",
            Some(&me),
            Some(json!({"account": 5001, "trades": [unknown]})),
        )
        .await;
    assert_eq!(b["updated"], 1, "{b}");
    let (_, b) = t
        .call("GET", &format!("/v1/me/journal/{id}"), Some(&me), None)
        .await;
    let e = &b["entry"];
    assert_eq!(
        (&e["origin"], &e["comment"], &e["profit"]),
        (&json!("Source VIP"), &json!("gd"), &json!(26.0))
    );
    // New deals alone are a change.
    with["deals"] =
        json!([{"time_ms": J0 + 7 * MIN, "volume": 0.1, "price": 4390.0, "type": "in"}]);
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/journal/sync",
            Some(&me),
            Some(json!({"account": 5001, "trades": [with.clone()]})),
        )
        .await;
    assert_eq!(b["updated"], 1, "{b}");
    assert_eq!(
        t.call("GET", &format!("/v1/me/journal/{id}"), Some(&me), None)
            .await
            .1["entry"]["deals"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // A manual entry has none.
    let (_, m) = t
        .call(
            "POST",
            "/v1/me/journal",
            Some(&me),
            Some(json!({"symbol": "EURUSD", "side": "buy", "opened_ms": J0})),
        )
        .await;
    let mid = m["entry"]["id"].as_i64().unwrap();
    assert_eq!(
        t.call("GET", &format!("/v1/me/journal/{mid}"), Some(&me), None)
            .await
            .1["entry"]["deals"],
        json!([])
    );
    // Checked shapes.
    for bad in [
        json!({"time_ms": J0, "volume": 0.1, "price": 4390.0, "type": "sideways"}),
        json!({"time_ms": 5, "volume": 0.1, "price": 4390.0, "type": "in"}),
        json!({"time_ms": J0, "volume": -1, "price": 4390.0, "type": "in"}),
        json!({"time_ms": J0, "volume": 0.1, "price": 0, "type": "in"}),
        json!({"time_ms": J0, "volume": 0.1, "price": 4390.0, "type": "in", "ticket": 9}),
    ] {
        with["deals"] = json!([bad]);
        assert_eq!(
            t.call(
                "POST",
                "/v1/me/journal/sync",
                Some(&me),
                Some(json!({"account": 5001, "trades": [with.clone()]}))
            )
            .await
            .0,
            400,
            "{bad}"
        );
    }
    let many: Vec<Value> = (0..201)
        .map(|i| json!({"time_ms": J0 + i, "volume": 0.01, "price": 4390.0, "type": "partial"}))
        .collect();
    with["deals"] = json!(many);
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/journal/sync",
            Some(&me),
            Some(json!({"account": 5001, "trades": [with]}))
        )
        .await
        .0,
        400
    );
}

// ---- order flow ----------------------------------------------------------------

fn of_flow(t: &T) -> Arc<talyon_hub::orderflow::Flow> {
    let f = talyon_hub::orderflow::Flow::new(
        talyon_orderflow::engine::btc_three_venues("BTCUSD"),
        talyon_hub::orderflow::Limits {
            bytes: 64 << 20,
            keep_ms: 3_600_000,
        },
    );
    t.hub.orderflow.add(f.clone());
    f
}

/// One second of a tiny market on venue 0: a book, one buy, the column closes.
fn of_second(f: &talyon_hub::orderflow::Flow, t0: i64, s: i64) {
    use talyon_orderflow::{Aggressor, BookMsg, Level, Normalized, Trade, VenueId};
    if s == 0 {
        f.push(
            VenueId(0),
            Normalized::Book(BookMsg::Snapshot {
                seq: 0,
                bids: vec![Level {
                    price: 8_000_000,
                    qty: 100_000_000,
                }],
                asks: vec![Level {
                    price: 8_000_100,
                    qty: 200_000_000,
                }],
            }),
            t0,
        );
    }
    let at = t0 + s * 1000 + 10;
    f.push(
        VenueId(0),
        Normalized::Trade(Trade {
            venue: VenueId(0),
            recv_ms: at,
            venue_ms: at,
            price: 8_000_100,
            qty: 10_000_000,
            aggressor: Aggressor::Buy,
        }),
        at,
    );
    f.advance(at + 990);
}

impl Ws {
    async fn send_json(&mut self, v: Value) {
        use futures::SinkExt;
        self.0
            .send(tokio_tungstenite::tungstenite::Message::Text(v.to_string()))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn order_flow_follows_the_brand_switch_and_comes_with_a_backlog() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, member) = t.user(TMT, "m@tmt.io", "customer").await;
    let sub = json!({"type": "orderflow_subscribe", "sym": "BTCUSD", "venues": [0, 1, 2], "kinds": ["heat", "trades", "bar", "dom", "status"], "back_s": 600});

    // Off by default: refused, listed as off, history not there.
    let mut ws = t.ws(&member, None).await;
    ws.send_json(sub.clone()).await;
    let r = ws.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (r["type"].as_str(), r["reason"].as_str()),
        (Some("orderflow_refused"), Some("off"))
    );
    let (s, b) = t.call("GET", "/v1/orderflow", Some(&member), None).await;
    assert_eq!((s, b["enabled"].clone()), (200, json!(false)));
    assert_eq!(
        t.call(
            "GET",
            "/v1/orderflow/history?sym=BTCUSD&from=0&to=1",
            Some(&member),
            None
        )
        .await
        .0,
        404
    );

    // On, but the hub reads no feed yet.
    let (s, b) = t.call("PATCH", "/v1/admin/branding", Some(&owner), Some(json!({"switches": {"providers_can_share": false, "members_can_share": false, "live_streaming": false, "copy_markup": false, "orderflow": true}}))).await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(b["tenant"]["switches"]["orderflow"], true);
    ws.send_json(sub.clone()).await;
    assert_eq!(
        ws.next_json(Duration::from_secs(5)).await.unwrap()["reason"],
        "not_running"
    );

    // An older app that leaves the switch out keeps it as it is.
    let (s, b) = t.call("PATCH", "/v1/admin/branding", Some(&owner), Some(json!({"switches": {"providers_can_share": false, "members_can_share": false, "live_streaming": false, "copy_markup": false}}))).await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(b["tenant"]["switches"]["orderflow"], true);

    // Running: meta, the backlog, backlog_end, then live frames.
    let f = of_flow(&t);
    let t0 = t.hub.now_ms() - 30_000;
    for s in 0..20 {
        of_second(&f, t0, s);
    }
    ws.send_json(sub.clone()).await;
    let meta = ws.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (
            meta["type"].as_str(),
            meta["k"].as_str(),
            meta["source"].as_str()
        ),
        (Some("orderflow"), Some("meta"), Some("Exchange data"))
    );
    assert!(meta.to_string().contains("Exchange 1"));
    let mut backlog = Vec::new();
    loop {
        let v = ws.next_json(Duration::from_secs(5)).await.unwrap();
        if v["k"] == "backlog_end" {
            break;
        }
        backlog.push(v);
    }
    assert!(
        backlog.iter().filter(|v| v["k"] == "heat").count() >= 19,
        "{}",
        backlog.len()
    );
    assert!(backlog.iter().any(|v| v["k"] == "dom"));
    assert!(
        backlog.iter().all(|v| v["k"] != "tape"),
        "only the kinds asked for"
    );
    of_second(&f, t0, 20);
    let live = ws.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(live["type"], "orderflow");
    assert!(live.get("id").is_none(), "never a resume point");

    // The same backlog over SSE, compressed only for a client that asks.
    let sse = |z: &str| {
        let url = format!(
            "{}/v1/stream/sse?orderflow=BTCUSD&kinds=heat,dom&back_s=600{z}",
            t.base
        );
        let req = t.http.get(url).bearer_auth(&member);
        let want = if z.is_empty() {
            "backlog_end"
        } else {
            "event: orderflow_z"
        };
        async move {
            let mut r = req.header("accept-encoding", "gzip").send().await.unwrap();
            assert!(r.headers().get("content-encoding").is_none(), "a stream");
            let mut text = String::new();
            while !(text.contains(want) && text.ends_with("\n\n")) {
                let c = tokio::time::timeout(Duration::from_secs(5), r.chunk());
                text += std::str::from_utf8(&c.await.unwrap().unwrap().unwrap()).unwrap();
            }
            text
        }
    };
    let data = |text: &str, event: &str| -> Vec<String> {
        text.split("\n\n")
            .filter(|b| b.lines().any(|l| l == format!("event: {event}")))
            .filter_map(|b| b.lines().find_map(|l| l.strip_prefix("data: ")))
            .map(str::to_string)
            .collect()
    };
    let plain = data(&sse("").await, "orderflow");
    let packed = sse("&z=1").await;
    assert!(data(&packed, "orderflow").is_empty());
    let mut lines = String::new();
    for d in data(&packed, "orderflow_z") {
        use base64::Engine as _;
        let raw = base64::engine::general_purpose::STANDARD.decode(d).unwrap();
        std::io::Read::read_to_string(&mut flate2::read::DeflateDecoder::new(&raw[..]), &mut lines)
            .unwrap();
    }
    assert_eq!(lines.lines().collect::<Vec<_>>(), plain);

    // History, at one and at fifteen seconds.
    let (s, b) = t
        .call(
            "GET",
            &format!(
                "/v1/orderflow/history?sym=BTCUSD&from={t0}&to={}&kinds=heat,trades&res=15000",
                t0 + 30_000
            ),
            Some(&member),
            None,
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert!(
        b["frames"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["k"] == "heat" && f["d"] == 15000),
        "{b}"
    );
    assert_eq!(
        t.call(
            "GET",
            &format!(
                "/v1/orderflow/history?sym=BTCUSD&from={t0}&to={}&res=7000",
                t0 + 1
            ),
            Some(&member),
            None
        )
        .await
        .0,
        400
    );
    let (_, b) = t.call("GET", "/v1/orderflow", Some(&member), None).await;
    assert_eq!(
        (b["enabled"].clone(), b["symbols"][0]["sym"].clone()),
        (json!(true), json!("BTCUSD"))
    );

    // Unsubscribe stops the frames.
    ws.send_json(json!({"type": "orderflow_unsubscribe"})).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    while let Ok(Some(_)) = tokio::time::timeout(
        Duration::from_millis(100),
        ws.next_json(Duration::from_millis(100)),
    )
    .await
    {}
    of_second(&f, t0, 21);
    assert!(
        ws.next_json(Duration::from_millis(500)).await.is_none(),
        "nothing after unsubscribing"
    );

    // Another brand with the switch off is still refused.
    let (_, other) = t.user(JT, "c@jt.io", "customer").await;
    let mut ws2 = t.ws(&other, None).await;
    ws2.send_json(sub).await;
    assert_eq!(
        ws2.next_json(Duration::from_secs(5)).await.unwrap()["reason"],
        "off"
    );
}

/// The first `orderflow` event on the SSE stream with `?orderflow=sym`.
async fn sse_orderflow(t: &T, token: &str, sym: &str) -> Value {
    const NL: char = 10u8 as char;
    let mark = format!("event: orderflow{NL}data: ");
    let mut resp = t
        .http
        .get(format!("{}/v1/stream/sse?orderflow={sym}", t.base))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let mut text = String::new();
    let end = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < end {
        let Ok(Ok(Some(chunk))) = tokio::time::timeout(Duration::from_secs(5), resp.chunk()).await
        else {
            break;
        };
        text.push_str(&String::from_utf8_lossy(&chunk));
        if let Some(i) = text.find(mark.as_str()) {
            let rest = &text[i + mark.len()..];
            if let Some(j) = rest.find(NL) {
                return serde_json::from_str(&rest[..j]).unwrap();
            }
        }
    }
    panic!("no orderflow event: {text}");
}

#[tokio::test]
async fn bitcoin_order_flow_listed_users_only_whatever_the_brand_switch() {
    let t = start().await;
    let (owner_id, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, member) = t.user(TMT, "m@tmt.io", "customer").await;
    let f = of_flow(&t);
    let t0 = t.hub.now_ms() - 30_000;
    for s in 0..20 {
        of_second(&f, t0, s);
    }
    let sub = json!({"type": "orderflow_subscribe", "sym": "BTCUSD"});
    let sweep = json!({"symbol": "BTCUSD", "trigger": {"type": "orderflow", "event": "sweep"}});

    // Only the owner is listed; the brand switch is off.
    *t.hub.btc_users.write().unwrap() = vec![owner_id];
    let mut ws = t.ws(&owner, None).await;
    ws.send_json(sub.clone()).await;
    assert_eq!(
        ws.next_json(Duration::from_secs(5)).await.unwrap()["k"],
        "meta",
        "the listed user gets it with the switch off"
    );
    assert_eq!(sse_orderflow(&t, &owner, "BTCUSD").await["k"], "meta");
    let (_, b) = t.call("GET", "/v1/orderflow", Some(&owner), None).await;
    assert_eq!(
        (b["enabled"].clone(), b["symbols"][0]["sym"].clone()),
        (json!(true), json!("BTCUSD"))
    );
    let (_, b) = t
        .call("GET", "/v1/orderflow/live?sym=BTCUSD", Some(&owner), None)
        .await;
    assert_eq!(b["live"], true, "{b}");
    let (s, b) = t
        .call("POST", "/v1/me/alerts", Some(&owner), Some(sweep.clone()))
        .await;
    assert_eq!(s, 201, "{b}");
    assert_eq!(
        t.call("GET", "/v1/me/alerts", Some(&owner), None).await.1["orderflow"],
        true
    );

    // A member of the same brand is refused everywhere, as when it is off,
    // and the brand switch on does not change that.
    for switch in [false, true] {
        {
            let c = t.hub.db.lock().unwrap();
            c.execute(
                q(
                    "UPDATE tenants SET orderflow = ?2 WHERE id = ?1",
                    "UPDATE tenants SET orderflow = $p2 WHERE id = type::record('tenants', $p1)",
                ),
                talyon_hub::storage::params![TMT, switch as i64],
            )
            .unwrap();
        }
        let mut ws = t.ws(&member, None).await;
        ws.send_json(sub.clone()).await;
        let r = ws.next_json(Duration::from_secs(5)).await.unwrap();
        assert_eq!(
            (r["type"].as_str(), r["reason"].as_str()),
            (Some("orderflow_refused"), Some("off")),
            "switch {switch}"
        );
        assert_eq!(
            sse_orderflow(&t, &member, "BTCUSD").await["reason"],
            "off",
            "switch {switch}"
        );
        let (_, b) = t.call("GET", "/v1/orderflow", Some(&member), None).await;
        assert_eq!(
            (
                b["enabled"].clone(),
                b["symbols"].as_array().map(|a| a.len())
            ),
            (json!(false), Some(0)),
            "switch {switch}"
        );
        assert_eq!(
            t.call(
                "GET",
                &format!(
                    "/v1/orderflow/history?sym=BTCUSD&from={t0}&to={}",
                    t0 + 1000
                ),
                Some(&member),
                None
            )
            .await
            .0,
            404
        );
        let (_, b) = t
            .call("GET", "/v1/orderflow/live?sym=BTCUSD", Some(&member), None)
            .await;
        assert_eq!(
            (b["live"].clone(), b["reason"].clone()),
            (json!(false), json!("off")),
            "the phone's engine treats it as no live feed"
        );
        assert_eq!(
            t.call("POST", "/v1/me/alerts", Some(&member), Some(sweep.clone()))
                .await
                .0,
            400,
            "switch {switch}"
        );
        assert_eq!(
            t.call("GET", "/v1/me/alerts", Some(&member), None).await.1["orderflow"],
            false
        );
    }

    // An empty list: the brand switch decides, as before (it is on now).
    t.hub.btc_users.write().unwrap().clear();
    let mut ws = t.ws(&member, None).await;
    ws.send_json(sub).await;
    assert_eq!(
        ws.next_json(Duration::from_secs(5)).await.unwrap()["k"],
        "meta"
    );
    assert_eq!(
        t.call("POST", "/v1/me/alerts", Some(&member), Some(sweep))
            .await
            .0,
        201
    );
}

#[tokio::test]
async fn a_member_flooded_with_order_flow_still_gets_signals() {
    let t = start().await;
    t.channel(&[(JT, "grant")]);
    let (_, owner) = t.user(JT, "owner@talyon.io", "owner").await;
    {
        let c = t.hub.db.lock().unwrap();
        c.execute(
            q(
                "UPDATE tenants SET orderflow = 1 WHERE id = ?1",
                "UPDATE tenants SET orderflow = 1 WHERE id = type::record('tenants', $p1)",
            ),
            [JT],
        )
        .unwrap();
    }
    let f = of_flow(&t);
    let mut ws = t.ws(&owner, None).await;
    ws.send_json(json!({"type": "orderflow_subscribe", "sym": "BTCUSD"}))
        .await;
    assert_eq!(
        ws.next_json(Duration::from_secs(5)).await.unwrap()["k"],
        "meta"
    );
    // Far more frames than the stream may queue, without reading any.
    let t0 = t.hub.now_ms();
    for s in 0..3000 {
        of_second(&f, t0, s);
    }
    t.ingest(1, CALL, false).await;
    let mut gaps = 0;
    let mut got_signal = false;
    while let Some(v) = ws.next_json(Duration::from_secs(5)).await {
        if v["type"] == "signal" {
            got_signal = true;
            break;
        }
        if v["k"] == "gap" {
            gaps += 1;
        }
    }
    assert!(
        got_signal,
        "the signal arrives through the flood (gaps seen: {gaps})"
    );
    of_second(&f, t0, 3000);
    assert!(
        ws.next_json(Duration::from_secs(5)).await.is_some(),
        "the stream stays open and order flow resumes"
    );
}

#[tokio::test]
async fn brand_licensed_gold_reaches_only_its_certified_members_and_is_reported() {
    let t = start().await;
    let (_, owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (member_id, member) = t.user(TMT, "m@tmt.io", "customer").await;
    let (_, outsider) = t.user(JT, "c@jt.io", "customer").await;
    let gold = talyon_hub::orderflow::Flow::new(
        {
            let mut c = talyon_orderflow::engine::comex_gold("GC");
            c.symbol = "XAUUSD".into();
            c
        },
        talyon_hub::orderflow::Limits {
            bytes: 8 << 20,
            keep_ms: 3_600_000,
        },
    );
    t.hub.orderflow.add_for(TMT, gold.clone());
    let sub = json!({"type": "orderflow_subscribe", "sym": "XAUUSD"});

    // Switch off: the questions are not there and gold is refused.
    assert_eq!(
        t.call("GET", "/v1/me/orderflow/certification", Some(&member), None)
            .await
            .0,
        404
    );
    let mut ws = t.ws(&member, None).await;
    ws.send_json(sub.clone()).await;
    assert_eq!(
        ws.next_json(Duration::from_secs(5)).await.unwrap()["reason"],
        "off"
    );

    // On, but the member has not answered: asked to certify.
    t.hub
        .db
        .lock()
        .unwrap()
        .execute(
            talyon_hub::storage::q(
                "UPDATE tenants SET orderflow_gold_hub = 1 WHERE id = ?1",
                "UPDATE tenants SET orderflow_gold_hub = 1 WHERE id = type::record('tenants', $p1)",
            ),
            [TMT],
        )
        .unwrap();
    ws.send_json(sub.clone()).await;
    assert_eq!(
        ws.next_json(Duration::from_secs(5)).await.unwrap()["reason"],
        "certify"
    );
    let (s, b) = t.call("GET", "/v1/orderflow", Some(&member), None).await;
    assert_eq!(
        (s, b["brand_gold"].clone()),
        (200, json!({"offered": true, "certified": false}))
    );
    let (s, q) = t
        .call("GET", "/v1/me/orderflow/certification", Some(&member), None)
        .await;
    assert_eq!(s, 200, "{q}");
    assert_eq!(q["questions"].as_array().unwrap().len(), 5);

    // A professional answer is still refused.
    let mut answers = json!({});
    for k in q["questions"].as_array().unwrap() {
        answers[k["key"].as_str().unwrap()] = json!(false);
    }
    let mut pro = answers.clone();
    pro["for_business"] = json!(true);
    let (s, b) = t
        .call(
            "PUT",
            "/v1/me/orderflow/certification",
            Some(&member),
            Some(json!({"answers": pro})),
        )
        .await;
    assert_eq!(
        (s, b["certification"]["status"].clone()),
        (200, json!("professional"))
    );
    ws.send_json(sub.clone()).await;
    assert_eq!(
        ws.next_json(Duration::from_secs(5)).await.unwrap()["reason"],
        "certify"
    );

    // Non-professional: served, labelled as futures, and recorded.
    let (s, b) = t
        .call(
            "PUT",
            "/v1/me/orderflow/certification",
            Some(&member),
            Some(json!({"answers": answers})),
        )
        .await;
    assert_eq!(
        (s, b["certification"]["status"].clone()),
        (200, json!("non_professional"))
    );
    // Reading history alone is reported too.
    let now = t.hub.now_ms();
    let (s, _) = t
        .call(
            "GET",
            &format!(
                "/v1/orderflow/history?sym=XAUUSD&from={}&to={now}",
                now - 60_000
            ),
            Some(&member),
            None,
        )
        .await;
    assert_eq!(s, 200);
    {
        let month = talyon_hub::orderflow::licence::month_of(now);
        let csv = talyon_hub::orderflow::licence::usage_csv(&t.hub.db.lock().unwrap(), TMT, &month)
            .unwrap();
        assert_eq!(csv.lines().count(), 2, "history is recorded: {csv}");
    }
    ws.send_json(sub.clone()).await;
    let meta = ws.next_json(Duration::from_secs(5)).await.unwrap();
    assert_eq!(
        (meta["k"].as_str(), meta["source"].as_str()),
        (Some("meta"), Some("COMEX gold futures order flow"))
    );
    let month = talyon_hub::orderflow::licence::month_of(t.hub.now_ms());
    let resp = t
        .http
        .get(format!("{}/v1/admin/orderflow/usage?month={month}", t.base))
        .bearer_auth(&owner)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let csv = resp.text().await.unwrap();
    assert!(csv.contains(&format!("{month},{member_id},\"m@tmt.io\",\"COMEX gold futures depth and trades\",non_professional")), "{csv}");
    assert_eq!(
        t.http
            .get(format!("{}/v1/admin/orderflow/usage?month={month}", t.base))
            .bearer_auth(&member)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        t.http
            .get(format!("{}/v1/admin/orderflow/usage?month=2026-1", t.base))
            .bearer_auth(&owner)
            .send()
            .await
            .unwrap()
            .status(),
        400
    );

    // Another brand never sees it, even with its own switch on.
    t.hub
        .db
        .lock()
        .unwrap()
        .execute(
            talyon_hub::storage::q(
                "UPDATE tenants SET orderflow_gold_hub = 1 WHERE id = ?1",
                "UPDATE tenants SET orderflow_gold_hub = 1 WHERE id = type::record('tenants', $p1)",
            ),
            [JT],
        )
        .unwrap();
    let mut ws2 = t.ws(&outsider, None).await;
    ws2.send_json(sub).await;
    assert_eq!(
        ws2.next_json(Duration::from_secs(5)).await.unwrap()["reason"],
        "certify"
    );
    let (_, b) = t.call("GET", "/v1/orderflow", Some(&outsider), None).await;
    assert_eq!(b["brand_gold"]["offered"], false);
}

/// GET with an optional token and Range; answers status, content type, Content-Range and bytes.
async fn fetch_app(
    t: &T,
    path: &str,
    token: Option<&str>,
    range: Option<&str>,
) -> (u16, String, String, Vec<u8>) {
    let mut req = t.http.get(format!("{}{path}", t.base));
    if let Some(tok) = token {
        req = req.bearer_auth(tok);
    }
    if let Some(r) = range {
        req = req.header("range", r);
    }
    let resp = req.send().await.unwrap();
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string()
    };
    let (status, kind, range) = (
        resp.status().as_u16(),
        header("content-type"),
        header("content-range"),
    );
    (status, kind, range, resp.bytes().await.unwrap().to_vec())
}

fn publish(dir: &std::path::Path, rel: &str, body: &[u8]) {
    let path = dir.join("apps").join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

#[tokio::test]
async fn stable_feeds_stay_public_and_test_feeds_need_the_capability_in_that_brand() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    publish(d, "talyon/latest.json", br#"{"version_code": 100}"#);
    publish(d, "talyon/app.apk", b"stable-native-apk");
    publish(d, "talyon/test/latest.json", br#"{"version_code": 200}"#);
    publish(d, "talyon/test/app.apk", b"test-native-apk");
    publish(
        d,
        "talyon/rn/stable/latest.json",
        br#"{"version_code": 300}"#,
    );
    publish(d, "talyon/rn/stable/app.apk", b"stable-rn-apk");
    publish(
        d,
        "talyon/rn/stable/bundle.json",
        br#"{"bundle_version": 301}"#,
    );
    publish(d, "talyon/rn/stable/index.android.bundle", b"stable-bundle");
    publish(d, "talyon/rn/test/latest.json", br#"{"version_code": 400}"#);
    publish(
        d,
        "talyon/rn/test/bundle.json",
        br#"{"bundle_version": 401}"#,
    );
    publish(
        d,
        "talyon/rn/test/index.android.bundle",
        b"test-bundle-0123456789",
    );
    publish(d, "tmt/test/latest.json", br#"{"version_code": 500}"#);
    const PATCH: &str = "patch-0123456789abcdef-fedcba9876543210.zst";
    publish(d, &format!("talyon/{PATCH}"), b"stable-patch");
    publish(d, &format!("talyon/test/{PATCH}"), b"test-patch");
    let t = start_with_data_dir(d).await;
    let (_, owner) = t.user(JT, "owner-builds@test.invalid", "owner").await;
    let (_, admin) = t.user(JT, "admin-builds@test.invalid", "admin").await;
    let (_, customer) = t.user(JT, "customer-builds@test.invalid", "customer").await;
    let (_, tmt_owner) = t.user(TMT, "tmt-owner-builds@test.invalid", "owner").await;

    // Stable, exactly as phones already installed ask for it: no sign-in.
    let (s, kind, _, body) = fetch_app(&t, "/v1/app/talyon/latest.json", None, None).await;
    assert_eq!(
        (s, kind.as_str(), body.as_slice()),
        (
            200,
            "application/json",
            br#"{"version_code": 100}"#.as_slice()
        )
    );
    let (s, kind, _, body) = fetch_app(&t, "/v1/app/talyon/app.apk", None, None).await;
    assert_eq!(
        (s, kind.as_str(), body.as_slice()),
        (
            200,
            "application/vnd.android.package-archive",
            b"stable-native-apk".as_slice()
        )
    );
    let (s, _, range, body) = fetch_app(&t, "/v1/app/talyon/app.apk", None, Some("bytes=7-")).await;
    assert_eq!(
        (s, range.as_str(), body.as_slice()),
        (206, "bytes 7-16/17", b"native-apk".as_slice())
    );

    // Delta patches the feed names: public on stable, resumable, and only the patch pattern.
    let (s, kind, _, body) =
        fetch_app(&t, &format!("/v1/app/talyon/patch/{PATCH}"), None, None).await;
    assert_eq!(
        (s, kind.as_str(), body.as_slice()),
        (200, "application/octet-stream", b"stable-patch".as_slice())
    );
    let (s, _, range, body) = fetch_app(
        &t,
        &format!("/v1/app/talyon/patch/{PATCH}"),
        None,
        Some("bytes=7-"),
    )
    .await;
    assert_eq!(
        (s, range.as_str(), body.as_slice()),
        (206, "bytes 7-11/12", b"patch".as_slice())
    );
    for path in [
        "/v1/app/talyon/patch/app.apk",
        "/v1/app/talyon/patch/latest.json",
        "/v1/app/talyon/patch/..%2Fapp.apk",
        "/v1/app/talyon/patch/patch-0123456789abcdef-0000000000000000.zst",
        "/v1/app/tmt/patch/patch-0123456789abcdef-fedcba9876543210.zst",
    ] {
        assert_eq!(fetch_app(&t, path, None, None).await.0, 404, "{path}");
    }
    assert_eq!(
        fetch_app(&t, &format!("/v1/app/talyon/test/{PATCH}"), None, None)
            .await
            .0,
        401,
        "test patches need the sign-in"
    );

    // The React Native app's stable channel is public too, bundle included.
    for (file, want) in [
        ("latest.json", br#"{"version_code": 300}"#.as_slice()),
        ("app.apk", b"stable-rn-apk"),
        ("bundle.json", br#"{"bundle_version": 301}"#),
        ("index.android.bundle", b"stable-bundle"),
    ] {
        let (s, _, _, body) =
            fetch_app(&t, &format!("/v1/app/talyon/rn/stable/{file}"), None, None).await;
        assert_eq!((s, body.as_slice()), (200, want), "{file}");
    }
    let (_, kind, _, _) = fetch_app(
        &t,
        "/v1/app/talyon/rn/stable/index.android.bundle",
        None,
        None,
    )
    .await;
    assert_eq!(kind, "application/octet-stream");

    // Test builds: signed out 401, without the capability 403, the owner 200.
    for path in [
        "/v1/app/talyon/test/latest.json",
        "/v1/app/talyon/rn/test/bundle.json",
    ] {
        assert_eq!(fetch_app(&t, path, None, None).await.0, 401, "{path}");
        assert_eq!(
            fetch_app(&t, path, Some(&customer), None).await.0,
            403,
            "{path}"
        );
        assert_eq!(
            fetch_app(&t, path, Some(&admin), None).await.0,
            403,
            "admins are not given test builds by default: {path}"
        );
        assert_eq!(
            fetch_app(&t, path, Some(&owner), None).await.0,
            200,
            "{path}"
        );
    }
    let (s, _, _, body) = fetch_app(&t, "/v1/app/talyon/test/app.apk", Some(&owner), None).await;
    assert_eq!((s, body.as_slice()), (200, b"test-native-apk".as_slice()));
    let (s, _, _, body) = fetch_app(
        &t,
        &format!("/v1/app/talyon/test/{PATCH}"),
        Some(&owner),
        None,
    )
    .await;
    assert_eq!((s, body.as_slice()), (200, b"test-patch".as_slice()));
    let (s, _, range, body) = fetch_app(
        &t,
        "/v1/app/talyon/rn/test/index.android.bundle",
        Some(&owner),
        Some("bytes=12-"),
    )
    .await;
    assert_eq!(
        (s, range.as_str(), body.as_slice()),
        (206, "bytes 12-21/22", b"0123456789".as_slice()),
        "a test bundle download resumes"
    );

    // Another brand's owner holds the capability in their own brand only.
    assert_eq!(
        fetch_app(
            &t,
            "/v1/app/talyon/test/latest.json",
            Some(&tmt_owner),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(
        fetch_app(&t, "/v1/app/tmt/test/latest.json", Some(&tmt_owner), None)
            .await
            .0,
        200
    );
    assert_eq!(
        fetch_app(&t, "/v1/app/tmt/test/latest.json", Some(&owner), None)
            .await
            .0,
        404
    );

    // The owner grants it: the admin role gets it and the admin's next call is let through.
    let (_, roles) = t.call("GET", "/v1/admin/roles", Some(&owner), None).await;
    let mut caps: Vec<Value> = roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == "admin")
        .unwrap()["capabilities"]
        .as_array()
        .unwrap()
        .clone();
    caps.push(json!("app.test_builds"));
    let (s, r) = t
        .call(
            "PATCH",
            "/v1/admin/roles/admin",
            Some(&owner),
            Some(json!({"capabilities": caps})),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(
        fetch_app(&t, "/v1/app/talyon/test/latest.json", Some(&admin), None)
            .await
            .0,
        200
    );
    let (_, mine) = t
        .call("GET", "/v1/me/capabilities", Some(&admin), None)
        .await;
    assert!(
        mine["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("app.test_builds")),
        "{mine}"
    );

    // Only the fixed names: nothing else in the folder, no bundle for the native app, nothing missing.
    publish(d, "talyon/test/secret.txt", b"no");
    for path in [
        "/v1/app/talyon/test/secret.txt",
        "/v1/app/talyon/test/bundle.json",
        "/v1/app/talyon/rn/stable/..%2F..%2Fhub.db",
        "/v1/app/talyon/rn/test/app.apk",
        "/v1/app/tmt/rn/stable/latest.json",
    ] {
        assert_eq!(
            fetch_app(&t, path, Some(&owner), None).await.0,
            404,
            "{path}"
        );
    }
}

#[tokio::test]
async fn model_files_are_public_plain_names_and_resume_with_ranges() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::create_dir_all(d.join("models")).unwrap();
    std::fs::write(d.join("models").join("voice.bin"), b"0123456789").unwrap();
    std::fs::write(d.join("hub.db.txt"), b"secret").unwrap();
    let t = start_with_data_dir(d).await;
    let get = |path: &str, range: Option<&str>| {
        let mut req = t.http.get(format!("{}{path}", t.base));
        if let Some(r) = range {
            req = req.header("range", r);
        }
        async move { req.send().await.unwrap() }
    };

    let r = get("/v1/models/voice.bin", None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["accept-ranges"], "bytes");
    assert_eq!(r.headers()["content-length"], "10");
    assert_eq!(r.headers()["content-type"], "application/octet-stream");
    assert_eq!(r.headers()["cache-control"], "public, max-age=86400");
    let etag = r.headers()["etag"].to_str().unwrap().to_string();
    assert_eq!(r.bytes().await.unwrap().as_ref(), b"0123456789");

    let r = get("/v1/models/voice.bin", Some("bytes=2-5")).await;
    assert_eq!(
        (
            r.status().as_u16(),
            r.headers()["content-range"].to_str().unwrap(),
            r.headers()["content-length"].to_str().unwrap()
        ),
        (206, "bytes 2-5/10", "4")
    );
    assert_eq!(r.bytes().await.unwrap().as_ref(), b"2345");

    let r = get("/v1/models/voice.bin", Some("bytes=7-")).await;
    assert_eq!(
        (
            r.status().as_u16(),
            r.headers()["content-range"].to_str().unwrap()
        ),
        (206, "bytes 7-9/10")
    );
    assert_eq!(r.bytes().await.unwrap().as_ref(), b"789");

    let r = get("/v1/models/voice.bin", Some("bytes=10-")).await;
    assert_eq!(
        (
            r.status().as_u16(),
            r.headers()["content-range"].to_str().unwrap()
        ),
        (416, "bytes */10")
    );
    assert_eq!(
        get("/v1/models/voice.bin", Some("bytes=50-60"))
            .await
            .status(),
        416
    );

    let r = t
        .http
        .get(format!("{}/v1/models/voice.bin", t.base))
        .header("if-none-match", &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 304);

    for path in [
        "/v1/models/..%2Fhub.db.txt",
        "/v1/models/%2e%2e",
        "/v1/models/a..b",
        "/v1/models/sub%2Fvoice.bin",
        "/v1/models/missing.bin",
        "/v1/models/models",
    ] {
        assert_eq!(get(path, None).await.status(), 404, "{path}");
    }
}

#[tokio::test]
async fn price_alerts_are_the_members_own_and_one_move_notifies_once() {
    let t = start().await;
    let (me_id, me) = t.user(TMT, "alerts@tmt.io", "customer").await;
    let (_, other) = t.user(JT, "other@jt.io", "customer").await;
    t.device(&me, "https://push.example.com/up/alerts").await;

    // Signed out: nothing.
    assert_eq!(t.call("GET", "/v1/me/alerts", None, None).await.0, 401);
    // Made on the website, seen by the phone: one list per member.
    let (s, b) = t.call("POST", "/v1/me/alerts", Some(&me), Some(json!({"symbol": "XAUUSDm",
        "trigger": {"type": "cross", "level": 2400.0, "direction": "either"}, "repeat": "every", "cooldown_ms": 0, "note": "London"}))).await;
    assert_eq!(s, 201, "{b}");
    let id = b["alert"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        (
            b["alert"]["version"].as_i64(),
            b["alert"]["status"].as_str()
        ),
        (Some(1), Some("watching"))
    );
    let (s, b) = t
        .call(
            "POST",
            "/v1/me/alerts",
            Some(&me),
            Some(json!({"symbol": "BTCUSD", "trigger": {"type": "orderflow", "event": "sweep"}})),
        )
        .await;
    assert_eq!(s, 400, "order flow is off for this brand: {b}");
    let (s, b) = t
        .call(
            "POST",
            "/v1/me/alerts",
            Some(&me),
            Some(json!({"symbol": "XAUUSD", "trigger": {"type": "above", "level": -1}})),
        )
        .await;
    assert_eq!(s, 400, "{b}");

    // Another member, even in another brand, never sees or touches it.
    let (s, b) = t.call("GET", "/v1/me/alerts", Some(&other), None).await;
    assert_eq!((s, b["alerts"].as_array().map(|a| a.len())), (200, Some(0)));
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/me/alerts/{id}"),
            Some(&other),
            Some(json!({"symbol": "XAUUSD", "trigger": {"type": "above", "level": 1.0}}))
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call("DELETE", &format!("/v1/me/alerts/{id}"), Some(&other), None)
            .await
            .0,
        404
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/me/alerts/{id}/claim"),
            Some(&other),
            Some(json!({"trigger_id": "x", "version": 1}))
        )
        .await
        .0,
        404
    );

    // The phone saw it cross and claims it: it notifies; its retry says the same.
    let claim =
        json!({"trigger_id": format!("{id}:1:1000"), "version": 1, "at_ms": 1000, "price": 2401.0});
    let (s, b) = t
        .call(
            "POST",
            &format!("/v1/me/alerts/{id}/claim"),
            Some(&me),
            Some(claim.clone()),
        )
        .await;
    assert_eq!(
        (s, b["notify"].as_bool(), b["reason"].as_str()),
        (200, Some(true), Some("first"))
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/me/alerts/{id}/claim"),
            Some(&me),
            Some(claim)
        )
        .await
        .1["notify"],
        true
    );
    // The hub's own feed sees the same move: no second notification.
    let now = t.hub.now_ms();
    t.hub.refs.set_live("XAUUSD", 2399.0, now);
    t.hub.check_price_alerts(now);
    t.hub.refs.set_live("XAUUSD", 2401.0, now + 1);
    t.hub.check_price_alerts(now + 1);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        t.pushes
            .pushed
            .lock()
            .unwrap()
            .iter()
            .all(|(_, n)| n.kind != "price_alert"),
        "the phone already told the member"
    );

    // Moved (a dragged line): a new version, and the backstop fires it while the phone sleeps.
    let (s, b) = t
        .call(
            "PUT",
            &format!("/v1/me/alerts/{id}"),
            Some(&me),
            Some(json!({"symbol": "XAUUSDm",
        "trigger": {"type": "cross", "level": 2405.0, "direction": "either"}, "note": "London"})),
        )
        .await;
    assert_eq!((s, b["alert"]["version"].as_i64()), (200, Some(2)), "{b}");
    let later = t.hub.now_ms();
    t.hub.refs.set_live("XAUUSD", 2402.0, later);
    t.hub.check_price_alerts(later);
    t.hub.refs.set_live("XAUUSD", 2406.0, later + 1);
    t.hub.check_price_alerts(later + 1);
    for _ in 0..50 {
        if t.pushes
            .pushed
            .lock()
            .unwrap()
            .iter()
            .any(|(_, n)| n.kind == "price_alert")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pushed: Vec<_> = t
        .pushes
        .pushed
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, n)| n.kind == "price_alert")
        .cloned()
        .collect();
    assert_eq!(pushed.len(), 1);
    assert_eq!(pushed[0].0, me_id);
    let note = &pushed[0].1;
    assert_eq!(
        (
            note.title.as_str(),
            note.alert.as_ref().map(|a| a.symbol.as_str())
        ),
        ("Gold price alert", Some("XAUUSDm"))
    );
    assert!(
        note.body.starts_with("Price crossed above 2405") && note.body.ends_with("London"),
        "{}",
        note.body
    );
    assert!(
        note.collapse_id().starts_with("alert-"),
        "never a signal's collapse id"
    );
    // A phone that saw the same move a moment later is told not to notify.
    let (_, b) = t
        .call(
            "POST",
            &format!("/v1/me/alerts/{id}/claim"),
            Some(&me),
            Some(json!({"trigger_id": format!("{id}:2:5"), "version": 2, "at_ms": 5})),
        )
        .await;
    assert_eq!(
        (b["notify"].as_bool(), b["reason"].as_str()),
        (Some(false), Some("duplicate"))
    );
    let (_, b) = t.call("GET", "/v1/me/alerts", Some(&me), None).await;
    assert_eq!(b["alerts"][0]["fired_count"], 1);

    assert_eq!(
        t.call("DELETE", &format!("/v1/me/alerts/{id}"), Some(&me), None)
            .await
            .0,
        200
    );
    assert_eq!(
        t.call("GET", "/v1/me/alerts", Some(&me), None).await.1["alerts"]
            .as_array()
            .map(|a| a.len()),
        Some(0)
    );
}

#[tokio::test]
async fn a_member_downloads_their_data_and_deletes_their_account() {
    let t = start().await;
    let (id, tok) = t.user(TMT, "ada@tmt.io", "customer").await;
    t.account(&tok, 4242).await;
    let (_, tmt_owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    let (_, jt_admin) = t.user(JT, "admin@jt.io", "admin").await;

    let (s, data) = t.call("GET", "/v1/me/data", Some(&tok), None).await;
    assert_eq!(s, 200, "{data}");
    assert_eq!(data["data"]["account"][0]["email"], "ada@tmt.io");
    assert_eq!(data["data"]["mt5_accounts"][0]["login"], 4242);
    assert!(!data.to_string().contains("password_hash") && !data.to_string().contains("argon2"));

    // Staff of another brand cannot answer for, or erase, this member.
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/admin/users/{id}/data"),
            Some(&jt_admin),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/users/{id}/erase"),
            Some(&jt_admin),
            Some(json!({"confirm": "ERASE"}))
        )
        .await
        .0,
        404
    );
    // Their own owner can (a subject-access request); members cannot.
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/admin/users/{id}/data"),
            Some(&tmt_owner),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/admin/users/{id}/data"),
            Some(&tok),
            None
        )
        .await
        .0,
        403
    );

    // Deleting needs the word and the password.
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/delete",
            Some(&tok),
            Some(json!({"password": "password-1234", "confirm": "yes"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/delete",
            Some(&tok),
            Some(json!({"password": "wrong-password", "confirm": "DELETE"}))
        )
        .await
        .0,
        400
    );
    let (s, r) = t
        .call(
            "POST",
            "/v1/me/delete",
            Some(&tok),
            Some(json!({"password": "password-1234", "confirm": "DELETE"})),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    // Signed out, and the login is gone.
    assert_eq!(t.call("GET", "/v1/me", Some(&tok), None).await.0, 401);
    assert_eq!(t.login(TMT, "ada@tmt.io", "password-1234").await.0, 401);
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/admin/users/{id}"),
            Some(&tmt_owner),
            None
        )
        .await
        .0,
        404
    );
    let (_, audit) = t
        .call("GET", "/v1/admin/audit", Some(&tmt_owner), None)
        .await;
    let text = audit.to_string();
    assert!(
        text.contains("account.erase") && text.contains("account.export"),
        "{text}"
    );
    assert!(
        !text.contains("ada@tmt.io"),
        "the audit names nobody: {text}"
    );
    // The same email may register again as a new person.
    let (again, _) = t.user(TMT, "ada@tmt.io", "customer").await;
    assert_ne!(again, id);
}

#[tokio::test]
async fn staff_erase_a_user_of_their_own_brand_with_a_confirmation() {
    let t = start().await;
    let (id, _tok) = t.user(TMT, "bob@tmt.io", "customer").await;
    let (_, tmt_owner) = t.user(TMT, "owner@tmt.io", "owner").await;
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/users/{id}/erase"),
            Some(&tmt_owner),
            Some(json!({"confirm": "erase please"}))
        )
        .await
        .0,
        400
    );
    let (s, r) = t
        .call(
            "POST",
            &format!("/v1/admin/users/{id}/erase"),
            Some(&tmt_owner),
            Some(json!({"confirm": "ERASE"})),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/users/{id}/erase"),
            Some(&tmt_owner),
            Some(json!({"confirm": "ERASE"}))
        )
        .await
        .0,
        404
    );
    // The brand's only owner cannot erase themselves.
    let (s, r) = t
        .call(
            "POST",
            "/v1/me/delete",
            Some(&tmt_owner),
            Some(json!({"password": "password-1234", "confirm": "DELETE"})),
        )
        .await;
    assert_eq!(s, 409, "{r}");
}

#[tokio::test]
async fn data_downloads_are_rate_limited() {
    let t = start().await;
    let (_, tok) = t.user(TMT, "eve@tmt.io", "customer").await;
    for _ in 0..5 {
        assert_eq!(t.call("GET", "/v1/me/data", Some(&tok), None).await.0, 200);
    }
    assert_eq!(t.call("GET", "/v1/me/data", Some(&tok), None).await.0, 429);
}

/// The backtested Telegram traders: members see the traders of the channels
/// they may see, `channels.manage` every trader, archived ones flagged; only
/// that capability may replace the list, and only with a valid one.
#[tokio::test]
#[ignore = "needs the trader catalogue from a private brand pack"]
async fn telegram_traders_follow_the_channels_a_member_may_see() {
    const FORUM: i64 = -1001000000001;
    let dir = std::env::temp_dir().join(format!("gd-hub-telegram-traders-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let t = start_with_data_dir(&dir).await;
    {
        let c = t.hub.db.lock().unwrap();
        store::put_channel(
            &c,
            &store::Channel {
                id: FORUM,
                name: "SIGNAL FORUM".into(),
                default_symbol: "XAUUSD".into(),
                dialect: json!({}),
                enabled: true,
            },
        )
        .unwrap();
        store::offer(&c, JT, FORUM, "grant", "").unwrap();
    }
    let path = "/v1/telegram-traders";
    assert_eq!(t.call("GET", path, None, None).await.0, 401);

    // A member with no grant sees nobody.
    let (_, admin) = t.user(JT, "traders-admin@x.io", "admin").await;
    let (member_id, member) = t.user(JT, "traders-member@x.io", "customer").await;
    let (s, none) = t.call("GET", path, Some(&member), None).await;
    assert_eq!(s, 200, "{none}");
    assert_eq!(none["traders"], json!([]));

    // Granted SIGNAL FORUM: its six traders, each keyed by channel and source.
    assert_eq!(
        t.call(
            "PUT",
            &format!("/v1/admin/users/{member_id}/grants/{FORUM}"),
            Some(&admin),
            Some(json!({"allow": true}))
        )
        .await
        .0,
        200
    );
    let (_, mine) = t.call("GET", path, Some(&member), None).await;
    let rows = mine["traders"].as_array().unwrap();
    assert!(
        rows.len() >= 2 && rows.iter().all(|r| r["channel_id"] == FORUM),
        "{mine}"
    );
    let personal = rows
        .iter()
        .find(|r| r["source"] == "personal")
        .expect("Personal trade ideas");
    assert_eq!(personal["name"], "DeskAlpha · ONYX");
    for key in [
        "sum_r",
        "profit_factor",
        "win_pct",
        "first_half_r",
        "second_half_r",
        "filled",
        "from",
        "to",
        "baseline",
        "verdict",
    ] {
        assert!(personal.get(key).is_some(), "missing {key}");
    }
    assert!(mine["note"].as_str().unwrap().contains("not a forecast"));

    // The platform owner sees every trader, granted or not.
    let platform = t.platform().await;
    let (_, every) = t.call("GET", path, Some(&platform), None).await;
    let every = every["traders"].as_array().unwrap();
    assert!(every.len() >= rows.len() && rows.iter().all(|r| every.contains(r)));

    // Replacing the list: channels.manage only, checked, then served.
    let admin_path = "/v1/admin/telegram-traders";
    let fresh = json!({"generated_by": "test", "traders": [{"channel_id": FORUM, "source": "vip", "name": "DeskAlpha · VIP set-ups", "verdict": "follow", "archived": false, "sum_r": 9.0}]});
    assert_eq!(
        t.call("PUT", admin_path, Some(&member), Some(fresh.clone()))
            .await
            .0,
        403
    );
    assert_eq!(
        t.call("PUT", admin_path, Some(&admin), Some(fresh.clone()))
            .await
            .0,
        403
    );
    let (s, refused) = t
        .call(
            "PUT",
            admin_path,
            Some(&platform),
            Some(json!({"traders": [{"channel_id": FORUM, "name": "X", "verdict": "buy"}]})),
        )
        .await;
    assert_eq!(s, 400, "{refused}");
    assert_eq!(
        t.call("GET", path, Some(&member), None).await.1["traders"],
        mine["traders"],
        "a refused list changes nothing"
    );
    let (s, saved) = t
        .call("PUT", admin_path, Some(&platform), Some(fresh))
        .await;
    assert_eq!(s, 200, "{saved}");
    let (_, now) = t.call("GET", path, Some(&member), None).await;
    assert_eq!(now["traders"].as_array().unwrap().len(), 1);
    assert_eq!(now["traders"][0]["verdict"], "follow");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_phone_sends_its_logs_once_and_staff_of_its_brand_read_them() {
    let t = start().await;
    let (_, admin) = t.user(TMT, "admin@tmt.io", "admin").await;
    let (me_id, me) = t.user(TMT, "me@tmt.io", "customer").await;
    let (_, other) = t.user(TMT, "other@tmt.io", "customer").await;
    let row = |id: &str, kind: &str, at: i64| {
        json!({"id": id, "at_ms": at, "level": "error", "kind": kind, "message": "Order refused: market closed",
        "account": 10000001, "currency": "USD", "detail": {"retcode": 10018, "token": "never kept"}})
    };
    let batch = json!({"device": {"id": "dev-1", "model": "Pixel 8", "app_version": "1.4.0"},
        "logs": [row("e1", "order", J0), row("e2", "snapshot", J0 + MIN)]});
    let (s, b) = t
        .call("POST", "/v1/me/device-logs", Some(&me), Some(batch.clone()))
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        (b["stored"].as_i64(), b["duplicates"].as_i64()),
        (Some(2), Some(0)),
        "{b}"
    );
    let (_, b) = t
        .call("POST", "/v1/me/device-logs", Some(&me), Some(batch))
        .await;
    assert_eq!(
        (b["stored"].as_i64(), b["duplicates"].as_i64()),
        (Some(0), Some(2)),
        "sent twice, stored once: {b}"
    );
    // Too many rows at once is refused whole.
    let many: Vec<Value> = (0..201)
        .map(|i| row(&format!("m{i}"), "order", J0))
        .collect();
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/device-logs",
            Some(&me),
            Some(json!({"logs": many}))
        )
        .await
        .0,
        400
    );
    // Signed out: no.
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/device-logs",
            None,
            Some(json!({"logs": []}))
        )
        .await
        .0,
        401
    );

    // Staff read them newest first, filtered; a member may not.
    let path = format!("/v1/admin/users/{me_id}/device-logs");
    let (s, b) = t.call("GET", &path, Some(&admin), None).await;
    assert_eq!(s, 200, "{b}");
    let logs = b["logs"].as_array().unwrap();
    assert_eq!(
        logs.iter()
            .map(|l| l["event_id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["e2", "e1"]
    );
    assert_eq!(logs[0]["device_model"], "Pixel 8");
    assert_eq!(logs[0]["detail"]["retcode"], 10018);
    assert_eq!(logs[0]["detail"]["token"], "(removed)");
    let (_, b) = t
        .call(
            "GET",
            &format!("{path}?kind=order&account=10000001"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(b["logs"].as_array().unwrap().len(), 1, "{b}");
    let (_, b) = t
        .call(
            "GET",
            &format!("{path}?since={}", J0 + MIN),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(b["logs"].as_array().unwrap().len(), 1, "{b}");
    assert_eq!(t.call("GET", &path, Some(&other), None).await.0, 403);
}

#[tokio::test]
async fn one_device_holds_an_accounts_lease_and_the_next_is_told_which() {
    let t = start().await;
    let (_, me) = t.user(TMT, "me@tmt.io", "customer").await;
    let (_, other) = t.user(TMT, "other@tmt.io", "customer").await;
    let (_, outsider) = t.user(JT, "out@talyon.io", "customer").await;
    let ask = |device: &str, name: &str| json!({"login": 10000001, "server": "Demo-Server", "device_id": device, "device_name": name});
    let read = "/v1/me/account-lease?login=10000001&server=demo-server";

    // Nobody holds it yet.
    let (s, b) = t.call("GET", read, Some(&me), None).await;
    assert_eq!(s, 200, "{b}");
    assert!(b["lease"].is_null(), "{b}");

    // The first phone arms.
    let (s, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/take",
            Some(&me),
            Some(ask("phone-a", "Pixel 7")),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        (
            b["granted"].as_bool(),
            b["lease"]["device_name"].as_str(),
            b["lease"]["mine"].as_bool()
        ),
        (Some(true), Some("Pixel 7"), Some(true)),
        "{b}"
    );
    assert_eq!(
        (b["heartbeat_ms"].as_i64(), b["ttl_ms"].as_i64()),
        (Some(60_000), Some(180_000)),
        "{b}"
    );
    let taken = b["lease"]["taken_ms"].as_i64().unwrap();
    assert_eq!(
        b["lease"]["expires_ms"].as_i64(),
        Some(b["now_ms"].as_i64().unwrap() + 180_000),
        "{b}"
    );

    // The member's second phone, and another member of the brand, are told who has it.
    let (s, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/take",
            Some(&me),
            Some(ask("phone-b", "Galaxy S24")),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        (
            b["granted"].as_bool(),
            b["lease"]["device_name"].as_str(),
            b["lease"]["mine"].as_bool()
        ),
        (Some(false), Some("Pixel 7"), Some(false)),
        "{b}"
    );
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/take",
            Some(&other),
            Some(ask("phone-a", "Copy")),
        )
        .await;
    assert_eq!(
        (b["granted"].as_bool(), b["lease"]["device_name"].as_str()),
        (Some(false), Some("Pixel 7")),
        "{b}"
    );
    // A renew by a device that does not hold it is refused the same way.
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/renew",
            Some(&me),
            Some(ask("phone-b", "")),
        )
        .await;
    assert_eq!(b["granted"].as_bool(), Some(false), "{b}");
    // Another brand's lease on the same login is its own.
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/take",
            Some(&outsider),
            Some(ask("phone-z", "Other brand")),
        )
        .await;
    assert_eq!(b["granted"].as_bool(), Some(true), "{b}");

    // The holder renews: still its lease, taken when it first was.
    let (s, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/renew",
            Some(&me),
            Some(json!({"login": 10000001, "server": "DEMO-SERVER", "device_id": "phone-a"})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        (
            b["granted"].as_bool(),
            b["lease"]["taken_ms"].as_i64(),
            b["lease"]["device_name"].as_str()
        ),
        (Some(true), Some(taken), Some("Pixel 7")),
        "{b}"
    );

    // Anyone in the brand can read who holds it; `mine` only for the holder's device.
    let (_, b) = t
        .call("GET", &format!("{read}&device_id=phone-a"), Some(&me), None)
        .await;
    assert_eq!(
        (
            b["lease"]["device_name"].as_str(),
            b["lease"]["mine"].as_bool()
        ),
        (Some("Pixel 7"), Some(true)),
        "{b}"
    );
    let (_, b) = t.call("GET", read, Some(&other), None).await;
    assert_eq!(
        (
            b["lease"]["device_name"].as_str(),
            b["lease"]["mine"].as_bool()
        ),
        (Some("Pixel 7"), Some(false)),
        "{b}"
    );
    assert!(
        b["lease"].get("device_id").is_none() && b["lease"].get("user_id").is_none(),
        "{b}"
    );

    // The member sees what trades for them, and asks that device to disarm. Nobody else can.
    let disarm = || Some(json!({"login": 10000001, "server": "Demo-Server"}));
    let (_, b) = t
        .call("GET", "/v1/me/account-leases", Some(&other), None)
        .await;
    assert_eq!(b["leases"], json!([]), "{b}");
    let (s, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/disarm",
            Some(&other),
            disarm(),
        )
        .await;
    assert_eq!((s, b["asked"].as_bool()), (200, Some(false)), "{b}");
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/renew",
            Some(&me),
            Some(ask("phone-a", "")),
        )
        .await;
    assert_eq!(b["disarm"].as_bool(), Some(false), "{b}");
    let (_, b) = t
        .call("POST", "/v1/me/account-lease/disarm", Some(&me), disarm())
        .await;
    assert_eq!(b["asked"].as_bool(), Some(true), "{b}");
    let (_, b) = t
        .call(
            "GET",
            "/v1/me/account-leases?device_id=phone-b",
            Some(&me),
            None,
        )
        .await;
    assert_eq!(
        (
            b["leases"][0]["device_name"].as_str(),
            b["leases"][0]["disarming"].as_bool(),
            b["leases"][0]["mine"].as_bool()
        ),
        (Some("Pixel 7"), Some(true), Some(false)),
        "{b}"
    );
    assert!(b["leases"][0].get("device_id").is_none(), "{b}");
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/renew",
            Some(&me),
            Some(ask("phone-a", "")),
        )
        .await;
    assert_eq!(
        (b["granted"].as_bool(), b["disarm"].as_bool()),
        (Some(true), Some(true)),
        "{b}"
    );

    // Only the holder releases; then the second phone can arm.
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/release",
            Some(&me),
            Some(ask("phone-b", "")),
        )
        .await;
    assert_eq!(b["released"].as_bool(), Some(false), "{b}");
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/release",
            Some(&other),
            Some(ask("phone-a", "")),
        )
        .await;
    assert_eq!(b["released"].as_bool(), Some(false), "{b}");
    let (s, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/release",
            Some(&me),
            Some(ask("phone-a", "")),
        )
        .await;
    assert_eq!((s, b["released"].as_bool()), (200, Some(true)), "{b}");
    let (_, b) = t
        .call(
            "POST",
            "/v1/me/account-lease/take",
            Some(&me),
            Some(ask("phone-b", "Galaxy S24")),
        )
        .await;
    assert_eq!(
        (b["granted"].as_bool(), b["disarm"].as_bool()),
        (Some(true), Some(false)),
        "{b}"
    );

    // Signed out, a body with a password, and no account: refused.
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/account-lease/take",
            None,
            Some(ask("phone-a", "Pixel 7"))
        )
        .await
        .0,
        401
    );
    assert_eq!(t.call("GET", read, None, None).await.0, 401);
    let mut with_password = ask("phone-a", "Pixel 7");
    with_password["password"] = json!("hunter2");
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/account-lease/take",
            Some(&me),
            Some(with_password)
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/account-lease/take",
            Some(&me),
            Some(json!({"login": 0, "server": "Demo-Server", "device_id": "phone-a"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call(
            "GET",
            "/v1/me/account-lease?login=10000001&server=",
            Some(&me),
            None
        )
        .await
        .0,
        400
    );
}

#[tokio::test]
async fn an_access_token_opens_its_owners_account_to_mcp_and_nothing_else() {
    let t = start().await;
    let (alice, tok) = t.user(JT, "mcp-a@test.invalid", "customer").await;
    let (_, other) = t.user(JT, "mcp-b@test.invalid", "customer").await;
    let mine = t.account(&tok, 10000001).await;
    let theirs = t.account(&other, 26162957).await;
    let make = |password: &str, scopes: Value| json!({"password": password, "name": "Assistant", "scopes": scopes, "days": 30});
    let at = "/v1/me/access-tokens";
    assert_ne!(
        t.call(
            "POST",
            at,
            Some(&tok),
            Some(make("wrong-password", json!([])))
        )
        .await
        .0,
        201
    );
    assert_eq!(
        t.call(
            "POST",
            at,
            Some(&tok),
            Some(make("password-1234", json!(["arm"])))
        )
        .await
        .0,
        400
    );
    let (st, full) = t
        .call(
            "POST",
            at,
            Some(&tok),
            Some(make(
                "password-1234",
                json!(["settings", "views", "disarm"]),
            )),
        )
        .await;
    assert_eq!(st, 201, "{full}");
    let full = full["token"].as_str().unwrap().to_string();
    let (_, reader) = t
        .call(
            "POST",
            at,
            Some(&tok),
            Some(make("password-1234", json!([]))),
        )
        .await;
    let reader_id = reader["id"].as_i64().unwrap();
    let reader = reader["token"].as_str().unwrap().to_string();
    let (_, listed) = t.call("GET", at, Some(&tok), None).await;
    assert_eq!(listed["tokens"].as_array().unwrap().len(), 2);
    assert!(!listed.to_string().contains(&full));

    // A token is not a session, and a session is not a token.
    assert_eq!(t.call("GET", "/v1/me", Some(&full), None).await.0, 401);
    assert_eq!(
        t.call(
            "POST",
            at,
            Some(&full),
            Some(make("password-1234", json!([])))
        )
        .await
        .0,
        401
    );
    let refused = t
        .http
        .post(format!("{}/v1/mcp", t.base))
        .bearer_auth(&tok)
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 401);
    assert_eq!(refused.headers()["www-authenticate"], "Bearer");
    let get = t
        .http
        .get(format!("{}/v1/mcp", t.base))
        .bearer_auth(&full)
        .send()
        .await
        .unwrap();
    assert_eq!(get.status(), 405);
    let foreign = t
        .http
        .post(format!("{}/v1/mcp", t.base))
        .bearer_auth(&full)
        .header("origin", "https://evil.test")
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), 403);

    // The older protocol.
    let rpc = |method: &str, params: Value| json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let (st, init) = t
        .call(
            "POST",
            "/v1/mcp",
            Some(&full),
            Some(rpc("initialize", json!({"protocolVersion": "2025-06-18"}))),
        )
        .await;
    assert_eq!(
        (st, init["result"]["protocolVersion"].as_str()),
        (200, Some("2025-06-18")),
        "{init}"
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/mcp",
            Some(&full),
            Some(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        )
        .await
        .0,
        202
    );
    let names = |v: &Value| {
        v["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let (_, all) = t
        .call(
            "POST",
            "/v1/mcp",
            Some(&full),
            Some(rpc("tools/list", json!({}))),
        )
        .await;
    assert!(
        names(&all).contains(&"set_strategy".into())
            && !names(&all).contains(&"create_alert".into())
    );
    let (_, few) = t
        .call(
            "POST",
            "/v1/mcp",
            Some(&reader),
            Some(rpc("tools/list", json!({}))),
        )
        .await;
    assert!(
        !names(&few).contains(&"set_strategy".into())
            && names(&few).contains(&"list_accounts".into())
    );

    // The stateless one: the headers must match the body.
    let meta = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}});
    let send = |version: &str, method: &str, body: Value| {
        t.http
            .post(format!("{}/v1/mcp", t.base))
            .bearer_auth(&full)
            .header("mcp-protocol-version", version)
            .header("mcp-method", method)
            .json(&body)
            .send()
    };
    let found = send(
        "2026-07-28",
        "server/discover",
        rpc("server/discover", json!({"_meta": meta})),
    )
    .await
    .unwrap();
    assert_eq!(found.status(), 200);
    let found: Value = found.json().await.unwrap();
    assert_eq!(found["result"]["resultType"], "complete");
    let wrong = send(
        "2026-07-28",
        "tools/call",
        rpc("server/discover", json!({"_meta": meta})),
    )
    .await
    .unwrap();
    assert_eq!(wrong.status(), 400);
    assert_eq!(
        wrong.json::<Value>().await.unwrap()["error"]["code"],
        -32020
    );
    let later = json!({"io.modelcontextprotocol/protocolVersion": "2099-01-01", "io.modelcontextprotocol/clientCapabilities": {}});
    let later = send(
        "2099-01-01",
        "server/discover",
        rpc("server/discover", json!({"_meta": later})),
    )
    .await
    .unwrap();
    assert_eq!(later.status(), 400);
    assert_eq!(
        later.json::<Value>().await.unwrap()["error"]["code"],
        -32022
    );

    // Tools: the owner's own account, and only what the token may do.
    let call = |token: String, name: &str, args: Value| {
        let body = rpc("tools/call", json!({"name": name, "arguments": args}));
        let t = &t;
        async move { t.call("POST", "/v1/mcp", Some(&token), Some(body)).await.1["result"].clone() }
    };
    let accounts = call(full.clone(), "list_accounts", json!({})).await;
    assert_eq!(
        accounts["structuredContent"]["accounts"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "{accounts}"
    );
    assert_eq!(
        call(full.clone(), "get_settings", json!({"account_id": theirs})).await["isError"],
        true
    );
    let settings = json!({"signal_daily_loss_pct": 5.0, "signal_channels": [{"id": -1001, "name": "Test", "mode": "off"}]});
    let (st, put) = t
        .call(
            "PUT",
            &format!("/v1/accounts/{mine}/config"),
            Some(&tok),
            Some(json!({"settings": settings})),
        )
        .await;
    assert_eq!(st, 200, "{put}");
    let version =
        call(full.clone(), "get_settings", json!({"account_id": mine})).await["structuredContent"]
            ["config"]["version"]
            .as_i64()
            .unwrap();
    let on = json!({"account_id": mine, "channel_id": -1001, "mode": "notify"});
    assert_eq!(
        call(reader.clone(), "set_channel", on.clone()).await["isError"],
        true,
        "read only"
    );
    let set = call(full.clone(), "set_channel", on).await;
    assert_eq!(set["isError"], false, "{set}");
    let change = |base: i64, changes: Value| json!({"account_id": mine, "base_version": base, "changes": changes});
    assert_eq!(
        call(
            full.clone(),
            "update_settings",
            change(version, json!({"signal_daily_loss_pct": 4.0}))
        )
        .await["isError"],
        true,
        "stale"
    );
    assert_eq!(
        call(
            full.clone(),
            "update_settings",
            change(version + 1, json!({"no_such_setting": 1}))
        )
        .await["isError"],
        true
    );
    let saved = call(
        full.clone(),
        "update_settings",
        change(version + 1, json!({"signal_daily_loss_pct": 4.0})),
    )
    .await;
    assert_eq!(saved["isError"], false, "{saved}");
    let (_, now) = t
        .call(
            "GET",
            &format!("/v1/accounts/{mine}/config"),
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(
        now["config"]["settings"]["signal_channels"][0]["mode"], "notify",
        "{now}"
    );
    assert_eq!(now["config"]["settings"]["signal_daily_loss_pct"], 4.0);

    // Views: saved and opened here, seen by every device; the rest of the document stays.
    let ws = json!({"base_version": 0, "workspace": {"views": [], "pine_scripts": [{"id": "p"}]}});
    let (st, put) = t
        .call("PUT", "/v1/me/chart-workspace", Some(&tok), Some(ws))
        .await;
    assert_eq!(st, 200, "{put}");
    let view = call(
        full.clone(),
        "save_view",
        json!({"name": "Gold day", "symbol": "xauusd", "timeframe": "H1", "activate": true}),
    )
    .await;
    let id = view["structuredContent"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, doc) = t
        .call("GET", "/v1/me/chart-workspace", Some(&tok), None)
        .await;
    assert!(
        doc.to_string().contains("pine_scripts") && doc.to_string().contains("XAUUSD"),
        "{doc}"
    );
    assert_eq!(
        call(full.clone(), "list_views", json!({})).await["structuredContent"]["active_id"],
        id.as_str()
    );
    assert_eq!(
        call(full.clone(), "delete_view", json!({"id": id})).await["isError"],
        false
    );
    assert_eq!(
        call(full.clone(), "disarm", json!({"account_id": mine})).await["structuredContent"]["asked"],
        false,
        "nothing is armed"
    );

    // Deleting a token ends it; so does everything that ends the sessions.
    assert_eq!(
        t.call("DELETE", &format!("{at}/{reader_id}"), Some(&other), None)
            .await
            .0,
        404,
        "not someone else's"
    );
    assert_eq!(
        t.call("DELETE", &format!("{at}/{reader_id}"), Some(&tok), None)
            .await
            .0,
        200
    );
    let list = rpc("tools/list", json!({}));
    assert_eq!(
        t.call("POST", "/v1/mcp", Some(&reader), Some(list.clone()))
            .await
            .0,
        401
    );
    store::revoke_user_sessions(&t.hub.db.lock().unwrap(), alice).unwrap();
    assert_eq!(
        t.call("POST", "/v1/mcp", Some(&full), Some(list)).await.0,
        401
    );
}

#[tokio::test]
async fn a_members_own_computer_answers_only_them() {
    let t = start().await;
    let (alice, tok) = t.user(JT, "pc-a@test.invalid", "customer").await;
    let (_, other) = t.user(JT, "pc-b@test.invalid", "customer").await;
    let (st, pair) = t
        .call(
            "POST",
            "/v1/computers/pair",
            None,
            Some(json!({"name": "Study PC", "os": "windows"})),
        )
        .await;
    assert_eq!(st, 200, "{pair}");
    let (code, secret) = (pair["code"].clone(), pair["secret"].clone());
    let poll = || {
        t.call(
            "POST",
            "/v1/computers/pair/poll",
            None,
            Some(json!({"secret": secret})),
        )
    };
    assert_eq!(poll().await.1["status"], "waiting");
    let approve = |password: &str| json!({"code": code, "password": password});
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/computers/look",
            Some(&tok),
            Some(json!({"code": code}))
        )
        .await
        .1["name"],
        "Study PC"
    );
    assert_ne!(
        t.call(
            "POST",
            "/v1/me/computers/pair",
            Some(&tok),
            Some(approve("wrong-password"))
        )
        .await
        .0,
        201
    );
    assert_eq!(poll().await.1["status"], "waiting");
    let (st, made) = t
        .call(
            "POST",
            "/v1/me/computers/pair",
            Some(&tok),
            Some(approve("password-1234")),
        )
        .await;
    assert_eq!(st, 201, "{made}");
    let id = made["id"].as_i64().unwrap();
    let key = poll().await.1["token"].as_str().unwrap().to_string();
    assert_eq!(poll().await.1["status"], "expired", "collected once");
    // Pairing is the only way to get that permission.
    let make =
        json!({"password": "password-1234", "name": "x", "scopes": ["computer"], "days": 30});
    assert_eq!(
        t.call("POST", "/v1/me/access-tokens", Some(&tok), Some(make))
            .await
            .0,
        400
    );
    let (_, plain) = t
        .call(
            "POST",
            "/v1/me/access-tokens",
            Some(&tok),
            Some(json!({"password": "password-1234", "name": "x", "scopes": [], "days": 30})),
        )
        .await;

    let dial = |key: String| {
        let mut req = format!("{}/v1/computer/ws", t.base.replace("http", "ws"))
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("authorization", format!("Bearer {key}").parse().unwrap());
        tokio_tungstenite::connect_async(req)
    };
    assert!(
        dial(plain["token"].as_str().unwrap().into()).await.is_err(),
        "an ordinary token is not a computer"
    );
    assert!(dial(tok.clone()).await.is_err(), "nor is a session");
    let at = format!("/v1/me/computers/{id}/ask");
    let question = json!({"op": "status", "args": {"n": 1}});
    assert_eq!(
        t.call("POST", &at, Some(&tok), Some(question.clone()))
            .await
            .0,
        503,
        "offline"
    );
    let (ws, _) = dial(key.clone()).await.unwrap();
    let pc = tokio::spawn(async move {
        use futures::SinkExt;
        use tokio_tungstenite::tungstenite::Message;
        let mut ws = ws;
        ws.send(Message::Text(
            json!({"type": "hello", "tools": [{"id": "claude"}]}).to_string(),
        ))
        .await
        .unwrap();
        while let Some(Ok(m)) = ws.next().await {
            let Message::Text(text) = m else { continue };
            let v: Value = serde_json::from_str(&text).unwrap();
            ws.send(Message::Text(
                json!({"id": v["id"], "ok": {"echo": v["args"], "op": v["op"]}}).to_string(),
            ))
            .await
            .unwrap();
        }
    });
    let mut online = false;
    for _ in 0..100 {
        let (_, l) = t.call("GET", "/v1/me/computers", Some(&tok), None).await;
        online = l["computers"][0]["tools"][0]["id"] == "claude";
        if online {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(online);
    let (st, said) = t
        .call("POST", &at, Some(&tok), Some(question.clone()))
        .await;
    assert_eq!((st, &said["echo"]["n"]), (200, &json!(1)), "{said}");
    assert_eq!(
        t.call(
            "POST",
            &at,
            Some(&tok),
            Some(json!({"op": "shell", "args": {}}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        t.call("POST", &at, Some(&other), Some(question.clone()))
            .await
            .0,
        404
    );
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/v1/me/computers/{id}"),
            Some(&other),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(
        t.call("GET", "/v1/me/computers", Some(&other), None)
            .await
            .1["computers"],
        json!([])
    );
    assert_eq!(
        t.call("POST", &at, Some(&key), Some(question.clone()))
            .await
            .0,
        401,
        "a computer asks nobody"
    );

    // Signing out everywhere ends the pairing.
    store::revoke_user_sessions(&t.hub.db.lock().unwrap(), alice).unwrap();
    assert!(dial(key).await.is_err());
    t.hub.computers.drop_token(id);
    tokio::time::timeout(Duration::from_secs(5), pc)
        .await
        .expect("the connection closes")
        .unwrap();
}

#[tokio::test]
async fn stateless_pine_endpoints_run_without_trading_core() {
    let t = start().await;
    let bars: Vec<Value> = (0..40)
        .map(|i| {
            let p = 2600.0 + i as f64 * 1.5;
            json!({"time": 1_700_000_000 + i * 900, "open": p, "high": p + 2.0, "low": p - 2.0, "close": p + 0.8, "volume": 100.0})
        })
        .collect();
    let src = "//@version=5\nindicator(\"Test EMA\", overlay=true)\nlen = input.int(5, \"Len\")\nplot(ta.ema(close, len), \"EMA\", color=color.blue)\n";
    let (st, out) = t
        .call(
            "POST",
            "/v1/pine/run",
            None,
            Some(json!({
                "source": src, "symbol": "XAUUSD", "tf": "M15", "bars": bars, "inputs": {"len": 7}
            })),
        )
        .await;
    assert_eq!(st, 200, "{out}");
    assert_eq!(out["title"], "Test EMA");
    assert_eq!(out["overlay"], true);
    assert!(!out["plots"].as_array().unwrap().is_empty(), "{out}");

    let (st, generated) = t
        .call(
            "POST",
            "/v1/pine/generate",
            None,
            Some(json!({
                "prompt": "EMA 9 and 21 crossover with 2R target"
            })),
        )
        .await;
    assert_eq!(st, 200, "{generated}");
    assert!(
        generated["source"]
            .as_str()
            .unwrap_or("")
            .contains("ta.ema"),
        "{generated}"
    );
}

/// The apps read a missing figure as nought, so a renamed one would show "0 of 0"
/// instead of failing: every name they read is checked here.
#[tokio::test]
async fn the_ais_record_is_for_members_and_names_every_figure_the_apps_read() {
    let t = start().await;
    let now = t.hub.now_ms();
    let call = talyon_hub::ai_record::Call {
        symbol: "XAUUSD".into(),
        mode: "auto".into(),
        side: "buy".into(),
        made_by: "rule".into(),
        rule: "r".into(),
        confidence: 0.6,
        entry: 4200.0,
        stop: 4190.0,
        target: 4220.0,
        feed: "test".into(),
        scheduled: false,
        state: "open".into(),
        opened_ms: now - 60_000,
        expires_ms: now + 3_600_000,
        closed_ms: None,
        exit_price: None,
        r: None,
        withdrawn: false,
    };
    {
        let c = t.hub.db.lock().unwrap();
        assert!(talyon_hub::ai_record::note(&c, &call).unwrap());
        c.execute(
            "UPDATE ai_calls SET state = 'target', closed_ms = opened_ms + 1, exit_price = 4220.0, r = 2.0",
            [],
        )
        .unwrap();
        let next = talyon_hub::ai_record::Call {
            opened_ms: now,
            ..call
        };
        assert!(talyon_hub::ai_record::note(&c, &next).unwrap());
    }
    assert_eq!(t.call("GET", "/v1/ai/record", None, None).await.0, 401);
    let (_, member) = t.user(JT, "member@talyon.io", "customer").await;
    let (s, r) = t.call("GET", "/v1/ai/record", Some(&member), None).await;
    assert_eq!(s, 200, "{r}");
    let has = |v: &Value, keys: &[&str]| {
        for k in keys {
            assert!(v.get(k).is_some(), "{k} is missing from {v}");
        }
    };
    let figures = [
        "calls",
        "finished",
        "won",
        "lost",
        "win_rate",
        "net_r",
        "average_r",
        "profit_factor",
        "max_drawdown_r",
        "worst_losing_run",
        "verdict",
    ];
    has(&r["total"], &figures);
    assert_eq!(
        (
            &r["total"]["calls"],
            &r["total"]["finished"],
            &r["total"]["won"]
        ),
        (&json!(2), &json!(1), &json!(1))
    );
    assert_eq!(r["total"]["net_r"], 2.0);
    has(&r["groups"][0], &["symbol", "made_by"]);
    has(&r["groups"][0], &figures);
    for (list, state) in [("open", "open"), ("finished", "target")] {
        assert_eq!(r[list].as_array().map(Vec::len), Some(1), "{r}");
        has(
            &r[list][0],
            &["symbol", "side", "entry", "stop", "target", "r"],
        );
        assert_eq!(r[list][0]["state"], state);
    }
    assert!(!r["swept_markets"].as_array().unwrap().is_empty());
    assert_eq!(r["sweep_minutes"], 15);
    assert!(r["since_ms"].is_i64() && r["server_ms"].is_i64() && r["enough_calls"].is_u64());
}

/// The AI says wait, and why, instead of calling a trade it has no grounds for.
#[tokio::test]
async fn the_ai_route_waits_on_old_prices_a_loss_limit_and_markets_with_no_tested_model() {
    let t = start().await;
    let (_, token) = t.user(JT, "ai@talyon.io", "customer").await;
    let now = t.hub.now_ms();
    let open = now / 1000 / 900 * 900;
    let put = |symbol: &str, last_open: i64, live: bool| {
        let bars: Vec<Value> = (0..300)
            .map(|i| {
                let c = 1000.0 + f64::from(i) * 0.5;
                json!({"time": last_open - i64::from(299 - i) * 900, "open": c - 0.4, "high": c + 1.0, "low": c - 1.0, "close": c, "volume": 50.0})
            })
            .collect();
        t.hub.public_bars_cache.lock().unwrap().insert(
            format!("{symbol}:M15:300"),
            (now, serde_json::to_string(&bars).unwrap()),
        );
        if live {
            t.hub
                .public_refs
                .set_live_quote(symbol, 1149.4, 1149.6, "test", now);
        }
    };
    let ask = |symbol: &str, extra: Value| {
        let mut body = json!({"symbol": symbol, "timeframe": "M15", "prompt": "Draw my entry"});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };

    put("BTCUSD", open - 86_400, true);
    let (s, r) = t
        .call(
            "POST",
            "/v1/ai/route",
            Some(&token),
            Some(ask("BTCUSD", json!({}))),
        )
        .await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(
        (&r["action"], &r["levels"]),
        (&json!("WAIT"), &Value::Null),
        "{r}"
    );
    assert_eq!(r["chart_actions"], json!([]));
    assert!(
        r["answer"]
            .as_str()
            .unwrap()
            .contains("market is closed or its prices have stopped"),
        "{r}"
    );

    put("BTCUSD", open, true);
    let limit =
        json!({"discipline": {"current_consecutive_losses": 3, "max_consecutive_losses": 3}});
    let (_, r) = t
        .call(
            "POST",
            "/v1/ai/route",
            Some(&token),
            Some(ask("BTCUSD", limit)),
        )
        .await;
    assert_eq!(
        (&r["action"], &r["chart_actions"]),
        (&json!("WAIT"), &json!([])),
        "{r}"
    );
    assert!(
        r["answer"].as_str().unwrap().contains("losses in a row"),
        "{r}"
    );

    put("XAUUSD", open, true);
    let (_, r) = t
        .call(
            "POST",
            "/v1/ai/route",
            Some(&token),
            Some(json!({"symbol": "XAUUSD", "timeframe": "M15", "prompt": "How is gold doing?"})),
        )
        .await;
    assert_eq!(r["action"], "WAIT", "{r}");
    // Nothing asked, or nothing it understands: no market view.
    for said in ["", "hello"] {
        let body = json!({"symbol": "XAUUSD", "timeframe": "M15", "prompt": said});
        let (_, u) = t
            .call("POST", "/v1/ai/route", Some(&token), Some(body))
            .await;
        assert_eq!(
            (&u["intent"], &u["chart_actions"], &u["bullets"]),
            (&json!("unclear"), &json!([]), &json!([])),
            "{u}"
        );
        assert!(!u["answer"].as_str().unwrap().contains("XAUUSD"), "{u}");
    }
    assert!(
        r["answer"]
            .as_str()
            .unwrap()
            .contains("Its last 20 15-minute candles ran from"),
        "{r}"
    );
    assert_eq!(r["non_decision"]["macro_regime"], Value::Null);

    // Bitcoin's own model has no evidence, so even on its own candles nobody is told to buy.
    let hourly: Vec<Value> = (0..300)
        .map(|i| {
            let c = 1000.0 + f64::from(i) * 0.5;
            json!({"time": now / 3_600_000 * 3_600 - i64::from(299 - i) * 3_600, "open": c - 0.4, "high": c + 1.0, "low": c - 1.0, "close": c, "volume": 50.0})
        })
        .collect();
    t.hub.public_bars_cache.lock().unwrap().insert(
        "BTCUSD:H1:300".into(),
        (now, serde_json::to_string(&hourly).unwrap()),
    );
    let asked =
        json!({"question": "Should I buy bitcoin now?", "symbol": "BTCUSD", "mode": "swing"});
    let (_, b) = t
        .call("POST", "/v1/ai/ask", Some(&token), Some(asked))
        .await;
    assert_eq!(b["answer"]["decision"]["action"], "WAIT", "{b}");
    assert!(
        b["answer"]["answer"].as_str().unwrap().contains("MTF ("),
        "{b}"
    );
    assert!(
        b["answer"]["answer"].as_str().unwrap().contains("Buy est"),
        "{b}"
    );
    assert!(
        b["answer"]["answer"].as_str().unwrap().contains("Sell est"),
        "{b}"
    );
    let (_, m) = t.call("GET", "/v1/ai/models", Some(&token), None).await;
    assert_eq!(
        (&m["rules"], &m["models"], &m["teachings"]),
        (&json!([]), &json!([]), &json!([]))
    );
    assert!(m["supported_symbols"].as_array().unwrap().len() > 10);

    // The public feeds have no weekly candles and sent 15-minute ones in their place.
    let (_, w) = t
        .call(
            "POST",
            "/v1/ai/route",
            Some(&token),
            Some(json!({"symbol": "XAUUSD", "timeframe": "W1", "prompt": "How is gold doing?"})),
        )
        .await;
    assert_eq!(
        (&w["action"], &w["bars_used"]),
        (&json!("WAIT"), &json!(0)),
        "{w}"
    );
    assert!(
        w["answer"]
            .as_str()
            .unwrap()
            .contains("don't have enough weekly price history"),
        "{w}"
    );
    assert_eq!(r["non_decision"]["tilt_guard"], Value::Null);
}
