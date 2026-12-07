//! Password reset and two-step sign-in, end to end over HTTP, with email
//! caught in memory.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use talyon_hub::hub::Hub;
use talyon_hub::mail::MemoryMail;
use talyon_hub::push::testing::RecordingPusher;
use talyon_hub::{mfa, store};

const JT: &str = "talyon";
const TMT: &str = "tmt";
const PW: &str = "password-1234";

struct T {
    hub: Arc<Hub>,
    outbox: Arc<MemoryMail>,
    base: String,
    http: reqwest::Client,
}

async fn start() -> T {
    let (hub, outbox) = talyon_hub::for_tests_with_mail(
        Arc::new(RecordingPusher::default()),
        "ingest-token-for-tests-0123456789",
    );
    store::create_tenant(&hub.db.lock().unwrap(), TMT, "Partner Brand", "#3366FF").unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app =
        talyon_hub::api::router(hub.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    T {
        hub,
        outbox,
        base: format!("http://{addr}"),
        http: reqwest::Client::new(),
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

    async fn login(&self, tenant: &str, email: &str, password: &str) -> (u16, Value) {
        self.call(
            "POST",
            "/v1/auth/login",
            None,
            Some(json!({"tenant": tenant, "email": email, "password": password})),
        )
        .await
    }

    fn make_user(&self, tenant: &str, email: &str, role: &str) -> i64 {
        let hash = talyon_hub::auth::hash_password(PW).unwrap();
        store::create_user(&self.hub.db.lock().unwrap(), tenant, email, "", &hash, role).unwrap()
    }

    async fn signed_in(&self, tenant: &str, email: &str, role: &str) -> (i64, Value) {
        let id = self.make_user(tenant, email, role);
        let (s, b) = self.login(tenant, email, PW).await;
        assert_eq!(s, 200, "{b}");
        (id, b)
    }

    /// The mail sent to `to` since the outbox was last read, waiting briefly
    /// because mail goes out after the answer.
    async fn mail_to(&self, to: &str) -> Vec<(String, String)> {
        for _ in 0..50 {
            let got: Vec<(String, String)> = self
                .outbox
                .sent
                .lock()
                .unwrap()
                .iter()
                .filter(|m| m.0 == to)
                .map(|m| (m.1.clone(), m.2.clone()))
                .collect();
            if !got.is_empty() {
                self.outbox.sent.lock().unwrap().retain(|m| m.0 != to);
                return got;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Vec::new()
    }

    async fn code_to(&self, to: &str) -> String {
        let mail = self.mail_to(to).await;
        let text = &mail.last().unwrap_or_else(|| panic!("no mail to {to}")).1;
        text.split(|c: char| !c.is_ascii_digit())
            .filter(|w| w.len() == 6 || w.len() == 8)
            .next()
            .unwrap()
            .to_string()
    }
}

fn tok(v: &Value) -> &str {
    v["access_token"].as_str().unwrap()
}

fn base32_decode(s: &str) -> Vec<u8> {
    let (mut out, mut buf, mut bits) = (Vec::new(), 0u32, 0u32);
    for c in s.chars() {
        let v = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".find(c).unwrap() as u32;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            out.push((buf >> (bits - 8)) as u8);
            bits -= 8;
        }
    }
    out
}

fn totp(secret: &[u8], steps_ahead: i64) -> String {
    format!(
        "{:06}",
        mfa::code_at(secret, mfa::step_at(talyon_hub::db::now_ms()) + steps_ahead)
    )
}

#[tokio::test]
async fn forgot_answers_the_same_whether_or_not_the_email_has_a_login() {
    let t = start().await;
    t.make_user(JT, "known@x.io", "customer");
    let a = t
        .call(
            "POST",
            "/v1/auth/forgot",
            None,
            Some(json!({"tenant": JT, "email": "known@x.io"})),
        )
        .await;
    let b = t
        .call(
            "POST",
            "/v1/auth/forgot",
            None,
            Some(json!({"tenant": JT, "email": "nobody@x.io"})),
        )
        .await;
    assert_eq!(a, b, "no difference to read");
    assert_eq!(a.0, 200);
    let mail = t.mail_to("known@x.io").await;
    assert_eq!(mail.len(), 1);
    assert!(!mail[0].1.contains("http"), "no hub address in the mail");
    assert!(t.mail_to("nobody@x.io").await.is_empty());
}

#[tokio::test]
async fn a_reset_code_works_once_ends_every_session_and_signs_no_one_in() {
    let t = start().await;
    let (_, before) = t.signed_in(JT, "r@x.io", "customer").await;
    t.call(
        "POST",
        "/v1/auth/forgot",
        None,
        Some(json!({"tenant": JT, "email": "r@x.io"})),
    )
    .await;
    let code = t.code_to("r@x.io").await;
    assert_eq!(code.len(), 8);
    let reset = |code: String, pw: &str| json!({"tenant": JT, "email": "r@x.io", "code": code, "password": pw});
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/reset",
            None,
            Some(reset("00000000".into(), "new-password-99"))
        )
        .await
        .0,
        400
    );
    let (s, b) = t
        .call(
            "POST",
            "/v1/auth/reset",
            None,
            Some(reset(code.clone(), "new-password-99")),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert!(b.get("access_token").is_none(), "a reset does not sign in");
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/reset",
            None,
            Some(reset(code, "another-password-1"))
        )
        .await
        .0,
        400,
        "used once"
    );
    let refresh = json!({"refresh_token": before["refresh_token"]});
    assert_eq!(
        t.call("POST", "/v1/auth/refresh", None, Some(refresh))
            .await
            .0,
        401,
        "old sessions ended"
    );
    assert_eq!(t.login(JT, "r@x.io", PW).await.0, 401);
    assert_eq!(t.login(JT, "r@x.io", "new-password-99").await.0, 200);
    assert!(
        t.mail_to("r@x.io")
            .await
            .iter()
            .any(|m| m.0.contains("password was reset")),
        "told about it"
    );
}

#[tokio::test]
async fn a_reset_code_locks_after_five_wrong_tries_and_a_new_one_voids_the_old() {
    let t = start().await;
    t.make_user(JT, "l@x.io", "customer");
    let forgot = json!({"tenant": JT, "email": "l@x.io"});
    t.call("POST", "/v1/auth/forgot", None, Some(forgot.clone()))
        .await;
    let first = t.code_to("l@x.io").await;
    t.call("POST", "/v1/auth/forgot", None, Some(forgot.clone()))
        .await;
    let second = t.code_to("l@x.io").await;
    let reset = |code: &str| json!({"tenant": JT, "email": "l@x.io", "code": code, "password": "new-password-99"});
    if first != second {
        assert_eq!(
            t.call("POST", "/v1/auth/reset", None, Some(reset(&first)))
                .await
                .0,
            400,
            "the old code is void"
        );
    }
    for _ in 0..5 {
        assert_eq!(
            t.call("POST", "/v1/auth/reset", None, Some(reset("11111111")))
                .await
                .0,
            400
        );
    }
    assert_eq!(
        t.call("POST", "/v1/auth/reset", None, Some(reset(&second)))
            .await
            .0,
        400,
        "locked after five wrong tries"
    );
}

#[tokio::test]
async fn an_authenticator_app_guards_sign_in_and_each_code_works_once() {
    let t = start().await;
    let (_, me) = t.signed_in(JT, "a@x.io", "customer").await;
    let (_, other) = t.login(JT, "a@x.io", PW).await;
    let bad = t
        .call(
            "POST",
            "/v1/me/security/totp/start",
            Some(tok(&me)),
            Some(json!({"password": "wrong-password"})),
        )
        .await;
    assert_eq!(bad.0, 401);
    let (s, start) = t
        .call(
            "POST",
            "/v1/me/security/totp/start",
            Some(tok(&me)),
            Some(json!({"password": PW})),
        )
        .await;
    assert_eq!(s, 200, "{start}");
    assert!(
        start["uri"]
            .as_str()
            .unwrap()
            .starts_with("otpauth://totp/Talyon:a%40x.io?")
    );
    let secret = base32_decode(start["secret"].as_str().unwrap());
    let stored: Vec<u8> = t
        .hub
        .db
        .lock()
        .unwrap()
        .query_row(
            talyon_hub::storage::q(
                "SELECT totp_secret FROM users WHERE email = 'a@x.io'",
                "SELECT VALUE totp_secret FROM users WHERE email = 'a@x.io'",
            ),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        !stored.windows(secret.len()).any(|w| w == secret.as_slice()),
        "encrypted at rest"
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/security/totp/confirm",
            Some(tok(&me)),
            Some(json!({"code": "000000"}))
        )
        .await
        .0,
        400
    );
    let (s, on) = t
        .call(
            "POST",
            "/v1/me/security/totp/confirm",
            Some(tok(&me)),
            Some(json!({"code": totp(&secret, 0)})),
        )
        .await;
    assert_eq!(s, 200, "{on}");
    let recovery: Vec<String> = on["recovery_codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_string())
        .collect();
    assert_eq!(recovery.len(), 10);
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/refresh",
            None,
            Some(json!({"refresh_token": other["refresh_token"]}))
        )
        .await
        .0,
        401,
        "other sessions ended"
    );
    assert_eq!(
        t.call("GET", "/v1/me/security", Some(tok(&me)), None)
            .await
            .1["totp"],
        true,
        "this session carries on"
    );

    let (s, ch) = t.login(JT, "a@x.io", PW).await;
    assert_eq!(s, 200);
    assert_eq!(ch["mfa_required"], true);
    assert!(ch.get("access_token").is_none());
    assert_eq!(ch["methods"], json!(["totp", "recovery"]));
    let answer = |token: &Value, method: &str, code: &str| json!({"mfa_token": token, "method": method, "code": code});
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/mfa",
            None,
            Some(answer(&ch["mfa_token"], "totp", "123456"))
        )
        .await
        .0,
        401
    );
    let code = totp(&secret, 1);
    let (s, signed) = t
        .call(
            "POST",
            "/v1/auth/mfa",
            None,
            Some(answer(&ch["mfa_token"], "totp", &code)),
        )
        .await;
    assert_eq!(s, 200, "{signed}");
    assert!(signed["access_token"].is_string());
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/mfa",
            None,
            Some(answer(&ch["mfa_token"], "totp", &code))
        )
        .await
        .0,
        401,
        "a challenge is answered once"
    );

    let (_, again) = t.login(JT, "a@x.io", PW).await;
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/mfa",
            None,
            Some(answer(&again["mfa_token"], "totp", &code))
        )
        .await
        .0,
        401,
        "the same code twice"
    );
    let (s, _) = t
        .call(
            "POST",
            "/v1/auth/mfa",
            None,
            Some(answer(
                &again["mfa_token"],
                "recovery",
                &recovery[0].to_uppercase(),
            )),
        )
        .await;
    assert_eq!(s, 200, "a recovery code, however it is typed");
    let (_, third) = t.login(JT, "a@x.io", PW).await;
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/mfa",
            None,
            Some(answer(&third["mfa_token"], "recovery", &recovery[0]))
        )
        .await
        .0,
        401,
        "recovery codes work once"
    );
}

#[tokio::test]
async fn a_challenge_takes_five_tries_and_a_reset_still_asks_for_the_second_factor() {
    let t = start().await;
    let (_, me) = t.signed_in(JT, "f@x.io", "customer").await;
    let (_, start) = t
        .call(
            "POST",
            "/v1/me/security/totp/start",
            Some(tok(&me)),
            Some(json!({"password": PW})),
        )
        .await;
    let secret = base32_decode(start["secret"].as_str().unwrap());
    t.call(
        "POST",
        "/v1/me/security/totp/confirm",
        Some(tok(&me)),
        Some(json!({"code": totp(&secret, 0)})),
    )
    .await;

    let (_, ch) = t.login(JT, "f@x.io", PW).await;
    for _ in 0..5 {
        t.call(
            "POST",
            "/v1/auth/mfa",
            None,
            Some(json!({"mfa_token": ch["mfa_token"], "method": "totp", "code": "000000"})),
        )
        .await;
    }
    let late = json!({"mfa_token": ch["mfa_token"], "method": "totp", "code": totp(&secret, 1)});
    assert_eq!(
        t.call("POST", "/v1/auth/mfa", None, Some(late)).await.0,
        401,
        "spent after five tries"
    );

    t.call(
        "POST",
        "/v1/auth/forgot",
        None,
        Some(json!({"tenant": JT, "email": "f@x.io"})),
    )
    .await;
    let code = t.code_to("f@x.io").await;
    t.call(
        "POST",
        "/v1/auth/reset",
        None,
        Some(json!({"tenant": JT, "email": "f@x.io", "code": code, "password": "new-password-99"})),
    )
    .await;
    let (_, after) = t.login(JT, "f@x.io", "new-password-99").await;
    assert_eq!(
        after["mfa_required"], true,
        "a reset leaves the second factor in place"
    );
}

#[tokio::test]
async fn email_codes_confirm_the_address_then_sign_in_with_a_code() {
    let t = start().await;
    let (_, me) = t.signed_in(JT, "e@x.io", "customer").await;
    assert_eq!(
        t.call(
            "POST",
            "/v1/me/security/email/start",
            Some(tok(&me)),
            Some(json!({"password": PW}))
        )
        .await
        .0,
        200
    );
    let code = t.code_to("e@x.io").await;
    let (s, on) = t
        .call(
            "POST",
            "/v1/me/security/email/confirm",
            Some(tok(&me)),
            Some(json!({"code": code})),
        )
        .await;
    assert_eq!(s, 200, "{on}");
    assert_eq!(on["recovery_codes"].as_array().unwrap().len(), 10);
    t.mail_to("e@x.io").await;

    let (_, ch) = t.login(JT, "e@x.io", PW).await;
    assert_eq!(ch["methods"], json!(["email", "recovery"]));
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/mfa/email",
            None,
            Some(json!({"mfa_token": ch["mfa_token"]}))
        )
        .await
        .0,
        200
    );
    let code = t.code_to("e@x.io").await;
    let (s, signed) = t
        .call(
            "POST",
            "/v1/auth/mfa",
            None,
            Some(json!({"mfa_token": ch["mfa_token"], "method": "email", "code": code})),
        )
        .await;
    assert_eq!(s, 200, "{signed}");

    let (s, off) = t
        .call(
            "POST",
            "/v1/me/security/off",
            Some(tok(&signed)),
            Some(json!({"password": PW, "method": "email"})),
        )
        .await;
    assert_eq!(s, 200, "{off}");
    let status = t
        .call("GET", "/v1/me/security", Some(tok(&signed)), None)
        .await
        .1;
    assert_eq!(
        status["recovery_left"], 0,
        "no second factor, no recovery codes"
    );
    assert!(t.login(JT, "e@x.io", PW).await.1["access_token"].is_string());
}

#[tokio::test]
async fn staff_reset_two_step_sign_in_only_for_users_no_higher_than_themselves() {
    let t = start().await;
    let (_, admin) = t.signed_in(TMT, "admin@tmt.io", "admin").await;
    let (cust, cust_session) = t.signed_in(TMT, "c@tmt.io", "customer").await;
    let owner = t.make_user(TMT, "owner@tmt.io", "owner");
    let (_, start) = t
        .call(
            "POST",
            "/v1/me/security/totp/start",
            Some(tok(&cust_session)),
            Some(json!({"password": PW})),
        )
        .await;
    let secret = base32_decode(start["secret"].as_str().unwrap());
    t.call(
        "POST",
        "/v1/me/security/totp/confirm",
        Some(tok(&cust_session)),
        Some(json!({"code": totp(&secret, 0)})),
    )
    .await;
    assert_eq!(t.login(TMT, "c@tmt.io", PW).await.1["mfa_required"], true);

    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/users/{owner}/reset-2fa"),
            Some(tok(&admin)),
            None
        )
        .await
        .0,
        403,
        "not above yourself"
    );
    let (s, b) = t
        .call(
            "POST",
            &format!("/v1/admin/users/{cust}/reset-2fa"),
            Some(tok(&admin)),
            None,
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert!(
        t.login(TMT, "c@tmt.io", PW).await.1["access_token"].is_string(),
        "password alone again"
    );

    let jt_user = t.make_user(JT, "j@x.io", "customer");
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/users/{jt_user}/reset-2fa"),
            Some(tok(&admin)),
            None
        )
        .await
        .0,
        404,
        "not another brand's"
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/v1/admin/users/{cust}/send-reset"),
            Some(tok(&admin)),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(t.code_to("c@tmt.io").await.len(), 8);
}

#[tokio::test]
async fn a_white_label_brand_exists_only_after_the_owner_approves_it() {
    let (mut hub, outbox) = talyon_hub::for_tests_with_mail(
        Arc::new(RecordingPusher::default()),
        "ingest-token-for-tests-0123456789",
    );
    let cfg: talyon_hub::config::Config = toml::from_str(include_str!(
        "../../../deploy/hub/talyon-hub.test.toml.example"
    ))
    .unwrap();
    cfg.partners.check().unwrap();
    Arc::get_mut(&mut hub)
        .expect("the only hold on the hub")
        .cfg
        .partners = cfg.partners;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app =
        talyon_hub::api::router(hub.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let t = T {
        hub,
        outbox,
        base,
        http: reqwest::Client::new(),
    };

    let (_, owner) = t.signed_in(JT, "owner@jt.io", "owner").await;
    let (_, admin) = t.signed_in(JT, "admin@jt.io", "admin").await;
    let (s, plans) = t.call("GET", "/v1/partners/plans", None, None).await;
    assert_eq!(s, 200, "{plans}");
    assert_eq!(plans["plans"].as_array().unwrap().len(), 3);

    let ask = |fax: &str, plan: &str| {
        Some(
            json!({"brand": "North Desk", "contact": "Sam", "email": "sam@north.io", "plan": plan, "billing": "annual", "company_fax": fax}),
        )
    };
    assert_eq!(
        t.call("POST", "/v1/partners/apply", None, ask("", "invented"))
            .await
            .0,
        400
    );
    assert_eq!(
        t.call("POST", "/v1/partners/apply", None, ask("555", "pro"))
            .await
            .0,
        200,
        "a robot learns nothing"
    );
    let (s, asked) = t
        .call("POST", "/v1/partners/apply", None, ask("", "pro"))
        .await;
    assert_eq!(s, 200, "{asked}");
    let code = t.code_to("sam@north.io").await;
    let wrong = if code == "00000000" {
        "11111111"
    } else {
        "00000000"
    };
    let send = |c: &str| Some(json!({"token": asked["token"], "code": c}));
    assert_eq!(
        t.call("POST", "/v1/partners/confirm", None, send(wrong))
            .await
            .0,
        400
    );
    let list = || t.call("GET", "/v1/platform/partners", Some(tok(&owner)), None);
    assert_eq!(
        list().await.1["applications"],
        json!([]),
        "unconfirmed is not shown"
    );
    assert_eq!(
        t.call("POST", "/v1/partners/confirm", None, send(&code))
            .await
            .0,
        200
    );
    assert_eq!(
        t.call("POST", "/v1/partners/confirm", None, send(&code))
            .await
            .0,
        400,
        "a code works once"
    );
    assert!(
        !t.mail_to("owner@jt.io").await.is_empty(),
        "the owner is told"
    );

    // A partner joins free; their code works once the owner approves it.
    let join = Some(json!({"name": "Ann", "email": "ann@seller.io"}));
    let (s, j) = t.call("POST", "/v1/affiliates/join", None, join).await;
    assert_eq!(s, 200, "{j}");
    let ann_code = t.code_to("ann@seller.io").await;
    let enter = || Some(json!({"token": j["token"], "code": ann_code}));
    let (s, st) = t
        .call("POST", "/v1/affiliates/confirm", None, enter())
        .await;
    assert_eq!((s, st["status"].as_str()), (200, Some("waiting")), "{st}");
    assert_eq!(
        t.call("POST", "/v1/affiliates/confirm", None, enter())
            .await
            .0,
        400,
        "a code works once"
    );
    let people = || t.call("GET", "/v1/platform/affiliates", Some(tok(&owner)), None);
    let ann = people().await.1["partners"][0].clone();
    let sell = |email: &str| {
        Some(
            json!({"brand": "South", "contact": "Z", "email": email, "plan": "pro", "billing": "monthly", "introduced_by": ann["code"]}),
        )
    };
    assert_eq!(
        t.call("POST", "/v1/partners/apply", None, sell("z@south.io"))
            .await
            .0,
        400,
        "not approved yet"
    );
    let decide = format!("/v1/platform/affiliates/{}/decide", ann["id"]);
    assert_eq!(
        t.call(
            "POST",
            &decide,
            Some(tok(&admin)),
            Some(json!({"status": "approved"}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "POST",
            &decide,
            Some(tok(&owner)),
            Some(json!({"status": "approved"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call("POST", "/v1/partners/apply", None, sell("ann@seller.io"))
            .await
            .0,
        400,
        "not your own code"
    );
    assert_eq!(
        t.call("POST", "/v1/partners/apply", None, sell("z@south.io"))
            .await
            .0,
        200
    );
    assert_eq!(
        people().await.1["partners"][0]["earned"],
        0,
        "nothing for joining or applying"
    );

    let app = list().await.1["applications"][0].clone();
    assert_eq!(app["status"], "waiting");
    assert_eq!(app["terms"]["plan"]["monthly"], 14900);
    assert!(
        store::tenant(&t.hub.db.lock().unwrap(), "northdesk")
            .unwrap()
            .is_none(),
        "nothing before approval"
    );
    let path = format!("/v1/platform/partners/{}", app["id"]);
    let id = Some(json!({"tenant": "northdesk"}));
    assert_eq!(
        t.call(
            "POST",
            &format!("{path}/approve"),
            Some(tok(&admin)),
            id.clone()
        )
        .await
        .0,
        403,
        "the owner decides"
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("{path}/approve"),
            Some(tok(&owner)),
            Some(json!({"tenant": JT}))
        )
        .await
        .0,
        409
    );
    let (s, b) = t
        .call(
            "POST",
            &format!("{path}/approve"),
            Some(tok(&owner)),
            id.clone(),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(
        t.call("POST", &format!("{path}/approve"), Some(tok(&owner)), id)
            .await
            .0,
        409,
        "once only"
    );
    assert_eq!(
        t.call("POST", &format!("{path}/reject"), Some(tok(&owner)), None)
            .await
            .0,
        409
    );
    let pay = Some(json!({"reference": "INV-1", "amount": 14900, "paid_ms": 1}));
    assert_eq!(
        t.call(
            "POST",
            &format!("{path}/payments"),
            Some(tok(&admin)),
            pay.clone()
        )
        .await
        .0,
        403
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("{path}/payments"),
            Some(tok(&owner)),
            pay.clone()
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.call("POST", &format!("{path}/payments"), Some(tok(&owner)), pay)
            .await
            .0,
        409,
        "once per reference"
    );
    assert_eq!(
        people().await.1["partners"][0]["earned"],
        0,
        "nobody introduced this brand"
    );
    let mail = t.mail_to("sam@north.io").await;
    assert!(
        !mail[0].1.contains("http"),
        "no address is claimed before there is one"
    );

    let (s, b) = t
        .call(
            "PUT",
            &format!("{path}/address"),
            Some(tok(&owner)),
            Some(json!({"address": "trade.north.io"})),
        )
        .await;
    assert_eq!(s, 200, "{b}");
    assert!(
        t.mail_to("sam@north.io").await[0]
            .1
            .contains("https://trade.north.io")
    );
    let at = |path: &str| {
        t.http
            .get(format!("{}{path}", t.base))
            .header("host", "trade.north.io")
            .send()
    };
    let site: Value = at("/v1/site").await.unwrap().json().await.unwrap();
    assert_eq!(site["id"], "northdesk", "{site}");
    assert_eq!(
        at("/v1/partners/plans").await.unwrap().status(),
        404,
        "a brand does not sell ours"
    );
    assert_eq!(
        t.call(
            "POST",
            "/v1/auth/forgot",
            None,
            Some(json!({"tenant": "northdesk", "email": "sam@north.io"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        t.code_to("sam@north.io").await.len(),
        8,
        "they choose their own password"
    );
}

#[tokio::test]
async fn commission_comes_only_from_real_payments_and_never_exceeds_the_pool() {
    use talyon_hub::affiliates as f;
    assert_eq!(f::split(10_000, 15, 0, true), (1_500, 0));
    assert_eq!(f::split(10_000, 15, 5, true), (1_000, 500));
    assert_eq!(f::split(10_000, 15, 5, false), (1_500, 0));
    for n in 0..500 {
        let (a, b) = f::split(n, 15, 7, true);
        assert!(a >= 0 && b >= 0 && a + b == n * 15 / 100);
    }
    let (hub, _) = talyon_hub::for_tests_with_mail(
        Arc::new(RecordingPusher::default()),
        "ingest-token-for-tests-0123456789",
    );
    let c = hub.db.lock().unwrap();
    let mut ids: Vec<i64> = vec![];
    for n in ["top", "mid", "seller"] {
        let a = f::Affiliate {
            id: 0,
            code: n.into(),
            name: n.into(),
            email: format!("{n}@x.io"),
            website: String::new(),
            upline: ids.last().copied(),
            status: String::new(),
            created_ms: 1,
            decided_ms: None,
        };
        let id = f::add(&c, &a, n, "h").unwrap();
        f::decide(&c, id, "unconfirmed", "approved", 1).unwrap();
        ids.push(id);
    }
    let seller = ids[2];
    let terms = json!({"affiliate": {"id": seller, "upline": ids[1], "percent": 15, "months": 12, "override_percent": 5}});
    let owed = |id| f::owed(&f::entries(&c).unwrap(), id);
    let pay = f::record(&c, 1, &terms, "A", 10_000, 1_000, 1_000)
        .unwrap()
        .unwrap();
    assert_eq!(
        (owed(seller), owed(ids[1]), owed(ids[0])),
        (1_000, 500, 0),
        "the chain stops after one step"
    );
    assert!(
        f::record(&c, 1, &terms, "A", 10_000, 1_000, 1_000)
            .unwrap()
            .is_none()
    );
    assert!(
        !f::settle(&c, seller, 999, 2_000).unwrap(),
        "only what was seen"
    );
    assert!(f::settle(&c, seller, 1_000, 2_000).unwrap());
    assert!(f::refund(&c, pay, 3_000).unwrap() && !f::refund(&c, pay, 3_000).unwrap());
    assert_eq!(
        (owed(seller), owed(ids[1])),
        (-1_000, 0),
        "a refund takes paid commission back"
    );
    f::record(&c, 1, &terms, "B", 10_000, 4_000, 4_000).unwrap();
    f::record(&c, 1, &terms, "C", 10_000, 4_000 + 366 * 86_400_000, 5_000).unwrap();
    assert_eq!(
        owed(seller),
        0,
        "B earned it back; C is past the twelve months"
    );
    f::close(&c, ids[1], 6_000).unwrap();
    f::record(&c, 2, &terms, "D", 10_000, 6_000, 6_000).unwrap();
    assert_eq!(
        (owed(seller), owed(ids[1])),
        (1_500, 500),
        "a closed partner earns nothing more"
    );
}

#[tokio::test]
async fn old_unfinished_applications_are_forgotten() {
    use talyon_hub::partners as p;
    let (hub, _) = talyon_hub::for_tests_with_mail(
        Arc::new(RecordingPusher::default()),
        "ingest-token-for-tests-0123456789",
    );
    let c = hub.db.lock().unwrap();
    let none = String::new;
    let a = p::Application {
        id: 0,
        brand: "B".into(),
        contact: "C".into(),
        email: "c@b.io".into(),
        website: none(),
        message: none(),
        introduced_by: none(),
        plan: "pro".into(),
        billing: "monthly".into(),
        terms: json!({}),
        status: none(),
        tenant_id: None,
        address: None,
        created_ms: 1_000,
        decided_ms: None,
    };
    let id = p::add(&c, &a, "t", "c").unwrap();
    assert_eq!(p::forget_old(&c, 2_000).unwrap(), 0);
    assert!(
        p::confirm(&c, "t", "c", 1_000 + p::CODE_MS + 1)
            .unwrap()
            .is_none(),
        "too late"
    );
    assert_eq!(
        p::forget_old(&c, 1_001 + p::KEEP_UNCONFIRMED_MS).unwrap(),
        1
    );
    assert!(p::one(&c, id).unwrap().is_none());
    assert!(
        p::valid_host("trade.north.io") && !p::valid_host("10.0.0.1") && !p::valid_host("a b.io")
    );
}
