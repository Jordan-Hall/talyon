//! The brand websites over HTTP: the domain picks the brand, only a built
//! site's own files are served, the API keeps its JSON "not found", and the
//! newest-first signal history the site reads.

use std::net::SocketAddr;
use std::sync::Arc;

use serde_json::{Value, json};
use talyon_hub::config::Config;
use talyon_hub::hub::Hub;
use talyon_hub::push::testing::RecordingPusher;
use talyon_hub::storage::q;
use talyon_hub::store;

const INGEST: &str = "ingest-token-for-tests-0123456789";
const CH: i64 = -1000000000001;

struct T {
    hub: Arc<Hub>,
    base: String,
    http: reqwest::Client,
    _site: tempfile::TempDir,
}

async fn start() -> T {
    start_with_origins(&[]).await
}

async fn start_with_origins(origins: &[&str]) -> T {
    let site = tempfile::tempdir().unwrap();
    std::fs::write(
        site.path().join("index.html"),
        "<!doctype html><title>site</title>",
    )
    .unwrap();
    std::fs::create_dir(site.path().join("assets")).unwrap();
    std::fs::write(
        site.path().join("assets").join("index-abc123.js"),
        "console.log(1)",
    )
    .unwrap();
    std::fs::write(
        site.path().join("assets").join("codec-abc123.wasm"),
        b"\0asm\x01\0\0\0",
    )
    .unwrap();
    std::fs::write(site.path().parent().unwrap().join("outside.txt"), "secret").ok();

    let mut cfg = Config::default();
    cfg.web.broker_websocket_origins = origins
        .iter()
        .map(|origin| (*origin).to_string().try_into().unwrap())
        .collect();
    cfg.web.dir = Some(site.path().to_path_buf());
    cfg.data_dir = site.path().join("data");
    for (host, brand) in [
        ("talyon.example", "talyon"),
        ("tmt.example", "tmt"),
        ("gone.example", "gone"),
    ] {
        cfg.web.domains.insert(host.into(), brand.into());
    }
    let hub = talyon_hub::build(
        cfg,
        talyon_hub::db::open_in_memory().unwrap(),
        [1; 32],
        [2; 32],
        Some(INGEST),
        Arc::new(RecordingPusher::default()),
        Arc::new(talyon_hub::mail::NoMail),
        Arc::new(talyon_hub::snapshot::testing::FakeFetcher::default()),
        None,
        vec![],
    );
    {
        let c = hub.db.lock().unwrap();
        store::create_tenant(&c, "tmt", "Partner Brand", "#3366FF").unwrap();
        store::create_tenant(&c, "gone", "Gone Brand", "#112233").unwrap();
        c.execute(
            q(
                "UPDATE tenants SET status = 'suspended' WHERE id = 'gone'",
                "UPDATE tenants:gone SET status = 'suspended'",
            ),
            [],
        )
        .unwrap();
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
        _site: site,
    }
}

impl T {
    async fn get(&self, host: &str, path: &str) -> reqwest::Response {
        self.http
            .get(format!("{}{path}", self.base))
            .header("host", host)
            .send()
            .await
            .unwrap()
    }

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
        (
            resp.status().as_u16(),
            resp.json().await.unwrap_or(Value::Null),
        )
    }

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
}

#[tokio::test]
async fn configured_broker_origins_are_exact_in_headers_and_discovery() {
    let t = start_with_origins(&["wss://broker.example:444"]).await;
    let response = t.get("tmt.example", "/trade").await;
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers()["content-security-policy"],
        talyon_hub::browser_policy::content_security_policy(
            talyon_hub::api::site::CONTENT_SECURITY_POLICY,
            &t.hub.cfg.web.broker_websocket_origins
        )
    );
    let brand: Value = t.get("tmt.example", "/v1/site").await.json().await.unwrap();
    assert_eq!(
        brand["broker_websocket_origins"],
        json!(["wss://broker.example:444"])
    );
    let default = start().await;
    assert_eq!(
        default.get("tmt.example", "/trade").await.headers()["content-security-policy"],
        talyon_hub::api::site::CONTENT_SECURITY_POLICY
    );
}

#[tokio::test]
async fn a_brand_domain_gets_the_site_with_its_security_headers() {
    let t = start().await;
    let r = t.get("talyon.example", "/").await;
    assert_eq!(r.status(), 200);
    let h = r.headers().clone();
    assert!(h["content-type"].to_str().unwrap().starts_with("text/html"));
    let csp = h["content-security-policy"].to_str().unwrap();
    assert!(
        csp.contains("script-src 'self'")
            && !csp.contains("unsafe-inline")
            && csp.contains("frame-ancestors 'none'"),
        "{csp}"
    );
    assert!(
        csp.contains("script-src 'self' 'wasm-unsafe-eval'") && !csp.contains("'unsafe-eval'"),
        "WASM compilation must not enable JavaScript eval: {csp}"
    );
    assert!(
        csp.contains("connect-src 'self'"),
        "broker origins require a separate explicit allowlist: {csp}"
    );
    assert!(
        csp.contains("frame-src 'none';"),
        "nothing may supply frames: {csp}"
    );
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert_eq!(h["x-frame-options"], "DENY");
    assert_eq!(
        h["cache-control"], "no-cache",
        "the page is checked every time"
    );
    assert!(r.text().await.unwrap().contains("<title>site</title>"));

    // An app page is the same index.html, the port is ignored, case too.
    let r = t.get("Talyon.Example:443", "/signals").await;
    assert_eq!(r.status(), 200);
    assert!(r.text().await.unwrap().contains("<title>site</title>"));

    let r = t.get("tmt.example", "/assets/index-abc123.js").await;
    assert_eq!(r.status(), 200);
    assert!(
        r.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/javascript")
    );
    assert_eq!(
        r.headers()["cache-control"],
        "public, max-age=31536000, immutable"
    );
}

#[tokio::test]
async fn browser_codecs_are_served_with_streaming_wasm_mime_and_security_headers() {
    let t = start().await;
    let response = t.get("talyon.example", "/assets/codec-abc123.wasm").await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "application/wasm");
    assert_eq!(
        response.headers()["cache-control"],
        "public, max-age=31536000, immutable"
    );
    assert!(
        response.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("'wasm-unsafe-eval'")
    );
    assert_eq!(response.bytes().await.unwrap().as_ref(), b"\0asm\x01\0\0\0");
    let head = t
        .http
        .head(format!("{}/assets/codec-abc123.wasm", t.base))
        .header("host", "talyon.example")
        .send()
        .await
        .unwrap();
    assert_eq!(head.status(), 200);
    assert_eq!(head.headers()["content-type"], "application/wasm");
    assert!(head.bytes().await.unwrap().is_empty());
    assert_eq!(
        t.get("gone.example", "/assets/codec-abc123.wasm")
            .await
            .status(),
        404
    );
}

#[tokio::test]
async fn no_site_for_unknown_hosts_suspended_brands_or_paths_outside_it() {
    let t = start().await;
    assert_eq!(
        t.get("elsewhere.example", "/").await.status(),
        404,
        "a host not listed"
    );
    assert_eq!(
        t.get("127.0.0.1", "/").await.status(),
        404,
        "the bare address"
    );
    assert_eq!(
        t.get("gone.example", "/").await.status(),
        404,
        "a suspended brand"
    );
    assert_eq!(
        t.get("talyon.example", "/assets/missing.js").await.status(),
        404
    );
    for bad in [
        "/../outside.txt",
        "/assets/%2e%2e/%2e%2e/outside.txt",
        "/assets/..%2f..%2foutside.txt",
        "/.env",
    ] {
        assert_eq!(t.get("talyon.example", bad).await.status(), 404, "{bad}");
    }
    // A write is never the site's.
    let r = t
        .http
        .post(format!("{}/", t.base))
        .header("host", "talyon.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
}

#[tokio::test]
async fn the_api_keeps_its_json_not_found_on_a_brand_domain() {
    let t = start().await;
    let r = t.get("talyon.example", "/v1/nothing-here").await;
    assert_eq!(r.status(), 404);
    assert!(
        r.headers().get("content-security-policy").is_none(),
        "not a site page"
    );
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "not found");
    // Real API routes still answer on a brand domain.
    let r = t.get("talyon.example", "/health").await;
    assert_eq!(r.json::<Value>().await.unwrap()["ok"], true);
}

#[tokio::test]
async fn the_site_learns_its_brand_from_its_domain() {
    let t = start().await;
    let r = t.get("tmt.example", "/v1/site").await;
    assert_eq!(r.status(), 200);
    let b: Value = r.json().await.unwrap();
    assert_eq!(b["id"], "tmt");
    assert_eq!(b["name"], "Partner Brand");
    assert_eq!(b["accent"], "#3366FF");
    assert!(
        b.get("status").is_none() && b.get("platform").is_none(),
        "only the public fields: {b}"
    );
    assert_eq!(t.get("elsewhere.example", "/v1/site").await.status(), 404);
    assert_eq!(t.get("gone.example", "/v1/site").await.status(), 404);
}

#[tokio::test]
async fn signal_history_is_newest_first_entitled_and_named_by_the_brand() {
    let t = start().await;
    {
        let c = t.hub.db.lock().unwrap();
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
        store::offer(&c, "talyon", CH, "grant", "").unwrap();
        store::offer(&c, "tmt", CH, "grant", "TMT Gold").unwrap();
    }
    for (i, price) in [4390, 4391, 4392].iter().enumerate() {
        let (s, b) = t
            .call("POST", "/signals/inbound", Some(INGEST), Some(json!({
                "channel_id": CH, "channel": "Source VIP", "message_id": 100 + i as i64, "edited": false,
                "at_ms": 1_700_000_000_000i64, "text": format!("XAUUSD BUY {price}\nSL 4380\nTP 4400"), "reply_to": null, "voice": false})))
            .await;
        assert_eq!(s, 200, "{b}");
    }
    let jt = t.user("talyon", "boss@talyon.io", "owner").await;
    let tmt = t.user("tmt", "boss@tmt.example", "admin").await;
    let customer = t.user("tmt", "new@tmt.example", "customer").await;

    let (s, page) = t
        .call("GET", "/v1/signals?before=0&limit=2", Some(&jt), None)
        .await;
    assert_eq!(s, 200, "{page}");
    let ids: Vec<i64> = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(ids[0] > ids[1], "newest first: {ids:?}");
    let (_, older) = t
        .call(
            "GET",
            &format!("/v1/signals?before={}&limit=10", ids[1]),
            Some(&jt),
            None,
        )
        .await;
    let rest: Vec<i64> = older["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_i64().unwrap())
        .collect();
    assert_eq!(rest.len(), 1);
    assert!(rest[0] < ids[1]);

    // Another brand reads the same events under its own name for the channel.
    let (_, theirs) = t
        .call("GET", "/v1/signals?before=0", Some(&tmt), None)
        .await;
    let names: Vec<&str> = theirs["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["channel"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["TMT Gold"; 3]);
    let (_, ours) = t.call("GET", "/v1/signals?before=0", Some(&jt), None).await;
    assert!(
        ours["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["channel"] == "Source VIP")
    );

    // One channel's page; a channel the caller may not see is simply empty.
    let (_, one) = t
        .call(
            "GET",
            &format!("/v1/signals?before=0&channel={CH}"),
            Some(&tmt),
            None,
        )
        .await;
    assert_eq!(one["events"].as_array().unwrap().len(), 3);
    let (_, other) = t
        .call(
            "GET",
            "/v1/signals?before=0&channel=-1009999",
            Some(&tmt),
            None,
        )
        .await;
    assert_eq!(other["events"], json!([]));
    assert_eq!(
        t.call(
            "GET",
            &format!("/v1/signals?since=0&channel={CH}"),
            Some(&tmt),
            None
        )
        .await
        .0,
        400
    );
    let (_, none) = t
        .call(
            "GET",
            &format!("/v1/signals?before=0&channel={CH}"),
            Some(&customer),
            None,
        )
        .await;
    assert_eq!(
        none["events"],
        json!([]),
        "a channel filter never widens what a caller sees"
    );

    // A customer with no grant sees nothing.
    let (_, none) = t
        .call("GET", "/v1/signals?before=0", Some(&customer), None)
        .await;
    assert_eq!(none["events"], json!([]));

    // `since` still means what the apps use it for, and both at once is refused.
    let (_, forward) = t.call("GET", "/v1/signals?since=0", Some(&jt), None).await;
    let fwd: Vec<i64> = forward["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_i64().unwrap())
        .collect();
    assert!(fwd.windows(2).all(|w| w[0] < w[1]), "oldest first: {fwd:?}");
    assert_eq!(
        t.call("GET", "/v1/signals?since=0&before=0", Some(&jt), None)
            .await
            .0,
        400
    );
}

/// Large text replies are gzipped for a client that takes it; small ones,
/// and any reply to a client that does not ask, go as they are.
#[tokio::test]
async fn large_replies_are_compressed_and_small_ones_are_not() {
    let t = start().await;
    let big = "let a = 1;\n".repeat(4_000);
    let assets = t.hub.cfg.web.dir.clone().unwrap().join("assets");
    std::fs::write(assets.join("big-abc123.js"), &big).unwrap();
    let ask = |path: &'static str, gzip: bool| {
        let mut r = t
            .http
            .get(format!("{}{path}", t.base))
            .header("host", "tmt.example");
        if gzip {
            r = r.header("accept-encoding", "gzip");
        }
        r.send()
    };
    let r = ask("/assets/big-abc123.js", true).await.unwrap();
    assert_eq!(r.headers()["content-encoding"], "gzip");
    assert_eq!(
        r.headers()["cache-control"],
        "public, max-age=31536000, immutable"
    );
    let sent = r.bytes().await.unwrap();
    assert!(sent.len() * 10 < big.len(), "{}", sent.len());
    let mut back = String::new();
    std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&sent[..]), &mut back).unwrap();
    assert_eq!(back, big);
    let r = ask("/assets/big-abc123.js", false).await.unwrap();
    assert!(r.headers().get("content-encoding").is_none());
    assert_eq!(r.text().await.unwrap(), big);
    let r = ask("/health", true).await.unwrap();
    assert!(r.headers().get("content-encoding").is_none());
}

/// The Linux package lists, the signing key and the install script arrive
/// whole when compressed, as every download through the public address is.
#[tokio::test]
async fn package_text_files_arrive_whole_when_compressed() {
    let t = start().await;
    let pkg = t.hub.cfg.data_dir.join("pkg");
    for (file, kind) in [
        ("gpg.asc", "application/pgp-keys"),
        ("rpm/repodata/repomd.xml", "application/xml"),
        ("apt/dists/stable/InRelease", "text/plain"),
        ("install.sh", "text/x-shellscript"),
    ] {
        let path = pkg.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = format!("{file} line\n").repeat(9_000);
        std::fs::write(&path, &text).unwrap();
        for gzip in [true, false] {
            let mut r = t.http.get(format!("{}/pkg/{file}", t.base));
            if gzip {
                r = r.header("accept-encoding", "gzip");
            }
            let r = r.send().await.unwrap();
            assert_eq!(r.status(), 200, "{file}");
            assert!(
                r.headers()["content-type"]
                    .to_str()
                    .unwrap()
                    .starts_with(kind)
            );
            assert_eq!(r.headers().contains_key("content-encoding"), gzip, "{file}");
            let sent = r.bytes().await.expect(file);
            let mut back = String::new();
            if gzip {
                std::io::Read::read_to_string(
                    &mut flate2::read::GzDecoder::new(&sent[..]),
                    &mut back,
                )
                .unwrap();
            } else {
                back = String::from_utf8(sent.to_vec()).unwrap();
            }
            assert!(back == text, "{file} came back different");
        }
    }
    let ask = |file: &'static str, range: Option<&'static str>| {
        let mut r = t
            .http
            .get(format!("{}/pkg/{file}", t.base))
            .header("accept-encoding", "gzip");
        if let Some(range) = range {
            r = r.header("range", range);
        }
        r.send()
    };
    let r = ask("gpg.asc", Some("bytes=8-4007")).await.unwrap();
    assert_eq!(r.status(), 206);
    let whole = std::fs::read(pkg.join("gpg.asc")).unwrap();
    assert_eq!(&r.bytes().await.unwrap()[..], &whole[8..4008]);
    std::fs::write(pkg.join("empty.asc"), "").unwrap();
    let r = ask("empty.asc", None).await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.bytes().await.unwrap().is_empty());
}

/// The page carries what `/v1/site` would answer, so the app need not ask.
#[tokio::test]
async fn the_page_carries_the_site_answer() {
    let t = start().await;
    let dir = t.hub.cfg.web.dir.clone().unwrap();
    std::fs::write(
        dir.join("index.html"),
        "<head><!--brand-head--><!--/brand-head--></head>",
    )
    .unwrap();
    let page = t.get("tmt.example", "/").await.text().await.unwrap();
    let at = page.find("name=\"hub-site\" content=\"").expect("the tag") + 25;
    let text = page[at..]
        .split('"')
        .next()
        .unwrap()
        .replace("&quot;", "\"")
        .replace("&amp;", "&");
    let inside: Value = serde_json::from_str(&text).unwrap();
    let asked: Value = t.get("tmt.example", "/v1/site").await.json().await.unwrap();
    assert_eq!(inside, asked);
}
