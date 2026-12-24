//! Sign in with Google, Facebook and X, end to end over HTTP, against
//! providers this file plays itself.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Form, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use talyon_hub::hub::Hub;
use talyon_hub::mail::MemoryMail;
use talyon_hub::push::testing::RecordingPusher;
use talyon_hub::social::{Endpoints, Provider, Social};
use talyon_hub::store;

const JT: &str = "talyon";
const TMT: &str = "tmt";
const PW: &str = "password-1234";

/// What the pretend providers were last asked, and what they answer.
#[derive(Default)]
struct Fake {
    subject: String,
    nonce: String,
    audience: String,
    asked: Vec<(HeaderMap, Vec<(String, String)>)>,
}
type Shared = Arc<Mutex<Fake>>;

async fn token(
    State(f): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<Vec<(String, String)>>,
) -> Json<Value> {
    let mut f = f.lock().unwrap();
    f.asked.push((headers, form));
    let claims = json!({"iss": "https://accounts.google.com", "aud": f.audience, "exp": 4102444800i64,
        "nonce": f.nonce, "sub": f.subject, "email": "ann@gmail.example"});
    Json(
        json!({"access_token": "provider-token", "id_token": format!("h.{}.s", URL_SAFE_NO_PAD.encode(claims.to_string()))}),
    )
}
async fn facebook_me(State(f): State<Shared>) -> Json<Value> {
    Json(json!({"id": f.lock().unwrap().subject, "name": "Ann Example"}))
}
async fn x_me(State(f): State<Shared>) -> Json<Value> {
    Json(json!({"data": {"id": f.lock().unwrap().subject, "username": "ann"}}))
}

struct T {
    hub: Arc<Hub>,
    outbox: Arc<MemoryMail>,
    base: String,
    fake: Shared,
}

/// A browser: it keeps the one cookie this needs and follows nothing.
struct Browser {
    http: reqwest::Client,
    base: String,
    cookie: Option<String>,
}

struct Got {
    status: u16,
    body: Value,
    location: String,
    cookies: Vec<String>,
}

impl Browser {
    async fn call(
        &mut self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Got {
        let mut req = self
            .http
            .request(method.parse().unwrap(), format!("{}{path}", self.base));
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        if let Some(c) = &self.cookie {
            req = req.header("cookie", c);
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.unwrap();
        let cookies: Vec<String> = resp
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|v| v.to_str().unwrap().to_string())
            .collect();
        if let Some(c) = cookies.iter().find(|c| c.starts_with("gd_social=")) {
            self.cookie = Some(c.split(';').next().unwrap().to_string());
        }
        Got {
            status: resp.status().as_u16(),
            location: resp
                .headers()
                .get("location")
                .map(|v| v.to_str().unwrap().to_string())
                .unwrap_or_default(),
            body: resp.json().await.unwrap_or(Value::Null),
            cookies,
        }
    }

    /// Presses the button and comes back as `subject`; where the site is then.
    async fn trip(&mut self, t: &T, start: &str, subject: &str, token: Option<&str>) -> Got {
        let body = token.map(|_| json!({"password": PW}));
        let got = self.call("POST", start, token, body).await;
        assert_eq!(got.status, 200, "{}", got.body);
        let url = got.body["url"].as_str().unwrap().to_string();
        t.answer_as(&url, subject);
        let provider = start.split('/').rev().nth(1).unwrap();
        self.call(
            "GET",
            &format!(
                "/v1/auth/social/{provider}/callback?code=the-code&state={}",
                param(&url, "state")
            ),
            None,
            None,
        )
        .await
    }
}

fn param(url: &str, name: &str) -> String {
    reqwest::Url::parse(url)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

async fn start() -> T {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let theirs = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", theirs.local_addr().unwrap());
    let fake: Shared = Arc::new(Mutex::new(Fake {
        audience: "client-google".into(),
        ..Default::default()
    }));
    let app = Router::new()
        .route("/token", post(token))
        .route("/facebook/me", get(facebook_me))
        .route("/x/me", get(x_me))
        .with_state(fake.clone());
    tokio::spawn(async move { axum::serve(theirs, app).await.unwrap() });
    let social = Social::new(
        &base,
        Provider::ALL
            .into_iter()
            .map(|p| {
                let ends = Endpoints {
                    authorize: format!("{at}/{}/authorize", p.id()),
                    token: format!("{at}/token"),
                    me: format!("{at}/{}/me", p.id()),
                };
                (p, format!("client-{}", p.id()), "shh".to_string(), ends)
            })
            .collect(),
    );
    let (hub, outbox) = talyon_hub::for_tests_with_social(
        Arc::new(RecordingPusher::default()),
        "ingest-token-for-tests-0123456789",
        "127.0.0.1",
        TMT,
        social,
    );
    store::create_tenant(&hub.db.lock().unwrap(), TMT, "Partner Brand", "#3366FF").unwrap();
    let app =
        talyon_hub::api::router(hub.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    T {
        hub,
        outbox,
        base,
        fake,
    }
}

impl T {
    fn browser(&self) -> Browser {
        Browser {
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            base: self.base.clone(),
            cookie: None,
        }
    }
    fn answer_as(&self, url: &str, subject: &str) {
        let mut f = self.fake.lock().unwrap();
        f.subject = subject.into();
        f.nonce = param(url, "nonce");
    }
    fn make_user(&self, tenant: &str, email: &str) -> i64 {
        let hash = talyon_hub::auth::hash_password(PW).unwrap();
        store::create_user(
            &self.hub.db.lock().unwrap(),
            tenant,
            email,
            "",
            &hash,
            "customer",
        )
        .unwrap()
    }
    async fn token_of(&self, tenant: &str, email: &str) -> String {
        let got = self
            .browser()
            .call(
                "POST",
                "/v1/auth/login",
                None,
                Some(json!({"tenant": tenant, "email": email, "password": PW})),
            )
            .await;
        assert_eq!(got.status, 200, "{}", got.body);
        got.body["access_token"].as_str().unwrap().to_string()
    }
    /// A member of the site's brand with `provider` connected as `subject`.
    async fn connected(&self, email: &str, provider: &str, subject: &str) -> (i64, String) {
        let id = self.make_user(TMT, email);
        let tok = self.token_of(TMT, email).await;
        let mut b = self.browser();
        let back = b
            .trip(
                self,
                &format!("/v1/me/social/{provider}/start"),
                subject,
                Some(&tok),
            )
            .await;
        assert_eq!(back.location, "/account/security?social=done");
        let got = b
            .call("POST", "/v1/me/social/finish", Some(&tok), None)
            .await;
        assert_eq!(got.status, 200, "{}", got.body);
        (id, tok)
    }
    fn users(&self) -> usize {
        let c = self.hub.db.lock().unwrap();
        ["ann@example.com", "ann@gmail.example", "bob@example.com"]
            .iter()
            .map(|e| store::users_by_email(&c, e).unwrap().len())
            .sum()
    }
}

const GOOGLE: &str = "/v1/auth/social/google/start";
const FINISH: &str = "/v1/auth/social/finish";

#[tokio::test]
async fn each_provider_signs_in_the_member_who_connected_it() {
    let t = start().await;
    for (p, label) in [
        ("google", "ann@gmail.example"),
        ("facebook", "Ann Example"),
        ("x", "@ann"),
    ] {
        let email = format!("{p}@example.com");
        let (id, tok) = t.connected(&email, p, "subject-7").await;
        let mut b = t.browser();
        let back = b
            .trip(&t, &format!("/v1/auth/social/{p}/start"), "subject-7", None)
            .await;
        assert_eq!(
            (back.status, back.location.as_str()),
            (303, "/sign-in?social=done")
        );
        let got = b.call("POST", FINISH, None, None).await;
        assert_eq!(got.status, 200, "{}", got.body);
        assert_eq!(got.body["user"]["id"], id);
        assert!(got.cookies.iter().any(|c| c.starts_with("gd_sso_")));
        // The answer works once.
        assert_eq!(b.call("POST", FINISH, None, None).await.status, 401);
        let mine = b.call("GET", "/v1/me/social", Some(&tok), None).await.body;
        assert_eq!(mine["offered"], json!(["google", "facebook", "x"]));
        assert_eq!(mine["connected"][0]["label"], label);
        assert!(mine["connected"][0]["last_used_ms"].is_i64());
    }
    // The secret goes to the provider the way each one asks for it.
    let asked = &t.fake.lock().unwrap().asked;
    let field = |form: &Vec<(String, String)>, k: &str| {
        form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone())
    };
    let google = &asked[0].1;
    assert_eq!(field(google, "client_secret").as_deref(), Some("shh"));
    assert!(field(google, "code_verifier").is_some());
    assert_eq!(
        field(google, "redirect_uri"),
        Some(format!("{}/v1/auth/social/google/callback", t.base))
    );
    let x = asked.last().unwrap();
    assert!(x.0["authorization"].to_str().unwrap().starts_with("Basic "));
    assert_eq!(field(&x.1, "client_secret"), None);
}

#[tokio::test]
async fn an_account_nobody_connected_gets_in_nowhere_and_makes_no_login() {
    let t = start().await;
    // The same address as the Google account: still not a match.
    t.make_user(TMT, "ann@gmail.example");
    let before = t.users();
    let mut b = t.browser();
    b.trip(&t, GOOGLE, "stranger", None).await;
    let got = b.call("POST", FINISH, None, None).await;
    assert_eq!(got.status, 403, "{}", got.body);
    assert!(
        got.body["error"]
            .as_str()
            .unwrap()
            .contains("isn’t connected here yet")
    );
    assert_eq!(t.users(), before);
}

#[tokio::test]
async fn an_answer_is_for_the_browser_that_asked_and_works_once() {
    let t = start().await;
    t.connected("ann@example.com", "google", "7").await;
    let mut mine = t.browser();
    let url = mine.call("POST", GOOGLE, None, None).await.body["url"]
        .as_str()
        .unwrap()
        .to_string();
    t.answer_as(&url, "7");
    let back = format!(
        "/v1/auth/social/google/callback?code=c&state={}",
        param(&url, "state")
    );
    // Someone else opens the link; that also spends it.
    let asked = t.fake.lock().unwrap().asked.len();
    let mut other = t.browser();
    other.cookie = Some("gd_social=not-it".into());
    assert_eq!(
        other.call("GET", &back, None, None).await.location,
        "/sign-in?social=failed"
    );
    assert_eq!(
        mine.call("GET", &back, None, None).await.location,
        "/sign-in?social=failed"
    );
    assert_eq!(
        t.fake.lock().unwrap().asked.len(),
        asked,
        "no code was traded"
    );
    assert_eq!(mine.call("POST", FINISH, None, None).await.status, 401);
    // Made-up and missing states, and saying no at the provider.
    for (q, how) in [
        ("code=c&state=made-up", "failed"),
        ("code=c", "failed"),
        ("error=access_denied", "cancelled"),
    ] {
        let got = mine
            .call(
                "GET",
                &format!("/v1/auth/social/google/callback?{q}"),
                None,
                None,
            )
            .await;
        assert_eq!(got.location, format!("/sign-in?social={how}"));
    }
    // Another provider's callback cannot use this one's state.
    let url = mine.call("POST", GOOGLE, None, None).await.body["url"]
        .as_str()
        .unwrap()
        .to_string();
    let got = mine
        .call(
            "GET",
            &format!(
                "/v1/auth/social/x/callback?code=c&state={}",
                param(&url, "state")
            ),
            None,
            None,
        )
        .await;
    assert_eq!(got.location, "/sign-in?social=failed");
}

#[tokio::test]
async fn a_google_answer_for_another_app_or_sign_in_is_refused() {
    let t = start().await;
    t.connected("ann@example.com", "google", "7").await;
    let mut b = t.browser();
    t.fake.lock().unwrap().audience = "another-app".into();
    assert_eq!(
        b.trip(&t, GOOGLE, "7", None).await.location,
        "/sign-in?social=failed"
    );
    assert_eq!(b.call("POST", FINISH, None, None).await.status, 401);
    t.fake.lock().unwrap().audience = "client-google".into();
    let url = b.call("POST", GOOGLE, None, None).await.body["url"]
        .as_str()
        .unwrap()
        .to_string();
    t.answer_as(&url, "7");
    t.fake.lock().unwrap().nonce = "from-another-sign-in".into();
    let back = format!(
        "/v1/auth/social/google/callback?code=c&state={}",
        param(&url, "state")
    );
    assert_eq!(
        b.call("GET", &back, None, None).await.location,
        "/sign-in?social=failed"
    );
}

#[tokio::test]
async fn two_step_sign_in_still_asks_for_the_second_step() {
    let t = start().await;
    let (id, _) = t.connected("ann@example.com", "google", "7").await;
    store::set_email_codes(&t.hub.db.lock().unwrap(), id, true).unwrap();
    let mut b = t.browser();
    b.trip(&t, GOOGLE, "7", None).await;
    let got = b.call("POST", FINISH, None, None).await;
    assert_eq!(got.status, 200);
    assert_eq!(got.body["mfa_required"], true);
    assert!(got.body.get("access_token").is_none());
    assert!(!got.cookies.iter().any(|c| c.starts_with("gd_sso_")));
}

#[tokio::test]
async fn a_disabled_login_and_another_brands_stay_out() {
    let t = start().await;
    let (id, _) = t.connected("ann@example.com", "google", "7").await;
    store::set_user_fields(
        &t.hub.db.lock().unwrap(),
        TMT,
        id,
        None,
        Some("disabled"),
        None,
    )
    .unwrap();
    let mut b = t.browser();
    b.trip(&t, GOOGLE, "7", None).await;
    assert_eq!(b.call("POST", FINISH, None, None).await.status, 403);
    // Connected, but to a login at a brand this site does not serve.
    let other = t.make_user(JT, "bob@example.com");
    {
        let c = t.hub.db.lock().unwrap();
        let bob = store::user_by_id(&c, other).unwrap().unwrap();
        let who = talyon_hub::social::Identity {
            provider: Provider::Google,
            subject: "8".into(),
            label: String::new(),
        };
        talyon_hub::social::connect(&c, &bob, &who, 1).unwrap();
    }
    b.trip(&t, GOOGLE, "8", None).await;
    assert_eq!(b.call("POST", FINISH, None, None).await.status, 403);
}

#[tokio::test]
async fn connecting_needs_the_password_the_same_member_and_a_free_account() {
    let t = start().await;
    t.connected("ann@example.com", "google", "7").await;
    t.make_user(TMT, "bob@example.com");
    let bob = t.token_of(TMT, "bob@example.com").await;
    let start = "/v1/me/social/google/start";
    let mut b = t.browser();
    let wrong = b
        .call(
            "POST",
            start,
            Some(&bob),
            Some(json!({"password": "not my password"})),
        )
        .await;
    assert_eq!(wrong.status, 401);
    assert_eq!(
        b.call("POST", start, None, Some(json!({"password": PW})))
            .await
            .status,
        401
    );
    // Ann's Google account cannot also be Bob's.
    b.trip(&t, start, "7", Some(&bob)).await;
    assert_eq!(
        b.call("POST", "/v1/me/social/finish", Some(&bob), None)
            .await
            .status,
        409
    );
    // Bob started it, so Ann cannot finish it, and it signs nobody in.
    b.trip(&t, start, "8", Some(&bob)).await;
    let ann = t.token_of(TMT, "ann@example.com").await;
    assert_eq!(
        b.call("POST", "/v1/me/social/finish", Some(&ann), None)
            .await
            .status,
        401
    );
    assert_eq!(b.call("POST", FINISH, None, None).await.status, 401);
    assert_eq!(
        b.call("POST", "/v1/me/social/finish", Some(&bob), None)
            .await
            .status,
        200
    );
    // One Google account each.
    b.trip(&t, start, "9", Some(&bob)).await;
    assert_eq!(
        b.call("POST", "/v1/me/social/finish", Some(&bob), None)
            .await
            .status,
        409
    );
    // The change is not silent, and it can be undone.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        t.outbox
            .sent
            .lock()
            .unwrap()
            .iter()
            .any(|m| m.0 == "bob@example.com" && m.1.contains("Google connected"))
    );
    let off = "/v1/me/social/google/disconnect";
    assert_eq!(
        b.call("POST", off, Some(&bob), Some(json!({"password": "nope"})))
            .await
            .status,
        401
    );
    assert_eq!(
        b.call("POST", off, Some(&bob), Some(json!({"password": PW})))
            .await
            .status,
        200
    );
    b.trip(&t, GOOGLE, "8", None).await;
    assert_eq!(b.call("POST", FINISH, None, None).await.status, 403);
}

#[tokio::test]
async fn a_reset_password_disconnects_everything() {
    let t = start().await;
    let (id, _) = t.connected("ann@example.com", "google", "7").await;
    t.outbox.sent.lock().unwrap().clear();
    let mut b = t.browser();
    b.call(
        "POST",
        "/v1/auth/forgot",
        None,
        Some(json!({"tenant": TMT, "email": "ann@example.com"})),
    )
    .await;
    let mut code = String::new();
    for _ in 0..50 {
        if let Some(m) = t
            .outbox
            .sent
            .lock()
            .unwrap()
            .iter()
            .find(|m| m.1.contains("reset code"))
        {
            code =
                m.2.split(|c: char| !c.is_ascii_digit())
                    .find(|w| w.len() == 8)
                    .unwrap()
                    .into();
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let body = json!({"tenant": TMT, "email": "ann@example.com", "code": code, "password": "a new password"});
    assert_eq!(
        b.call("POST", "/v1/auth/reset", None, Some(body))
            .await
            .status,
        200
    );
    assert!(
        talyon_hub::social::list(&t.hub.db.lock().unwrap(), id)
            .unwrap()
            .is_empty()
    );
    b.trip(&t, GOOGLE, "7", None).await;
    assert_eq!(b.call("POST", FINISH, None, None).await.status, 403);
}

#[tokio::test]
async fn it_is_in_the_members_download_and_goes_with_the_account() {
    let t = start().await;
    let (id, tok) = t
        .connected("ann@example.com", "google", "subject-in-export")
        .await;
    let data = t
        .browser()
        .call("GET", "/v1/me/data", Some(&tok), None)
        .await;
    assert!(
        data.body.to_string().contains("subject-in-export"),
        "{}",
        data.body
    );
    let got = t
        .browser()
        .call(
            "POST",
            "/v1/me/delete",
            Some(&tok),
            Some(json!({"password": PW, "confirm": "DELETE"})),
        )
        .await;
    assert_eq!(got.status, 200, "{}", got.body);
    assert!(
        talyon_hub::social::list(&t.hub.db.lock().unwrap(), id)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn it_is_offered_on_its_own_address_only() {
    let t = start().await;
    let http = reqwest::Client::new();
    let site: Value = http
        .get(format!("{}/v1/site", t.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(site["site"]["social"], json!(["google", "facebook", "x"]));
    let elsewhere = http
        .post(format!("{}{GOOGLE}", t.base))
        .header("host", "other.example")
        .send()
        .await
        .unwrap();
    assert_eq!(elsewhere.status().as_u16(), 404);
    let got = t
        .browser()
        .call("POST", "/v1/auth/social/myspace/start", None, None)
        .await;
    assert_eq!(got.status, 404);
}
