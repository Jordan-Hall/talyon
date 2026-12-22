use super::store::{MemoryStore, SecretStore};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const PASSWORD: &str = "s3cret\"pass\\word";
const SERVER: &str = "Example-Live 2";

type Seen = Arc<Mutex<Vec<(String, String, Option<String>, Option<String>)>>>;
type Answer =
    dyn Fn(&str, &str, Option<&str>, Option<&str>) -> Result<(u16, String), ()> + Send + Sync;

/// A server made of a function; it keeps every request it was sent.
#[derive(Clone)]
struct Fake {
    seen: Seen,
    answer: Arc<Answer>,
}

impl Http for Fake {
    fn send(
        &self,
        method: &str,
        url: &str,
        body: Option<String>,
        token: Option<&str>,
    ) -> Result<(u16, String), ()> {
        lock(&self.seen).push((
            method.into(),
            url.into(),
            body.clone(),
            token.map(Into::into),
        ));
        (self.answer)(method, url, body.as_deref(), token)
    }
}

fn fake(
    answer: impl Fn(&str, &str, Option<&str>, Option<&str>) -> Result<(u16, String), ()>
        + Send
        + Sync
        + 'static,
) -> Fake {
    Fake {
        seen: Seen::default(),
        answer: Arc::new(answer),
    }
}

#[derive(Clone, Default)]
struct FakeEngine {
    configs: Arc<Mutex<Vec<String>>>,
    stops: Arc<AtomicUsize>,
    fail: Option<String>,
}

impl Engine for FakeEngine {
    fn start(&self, config: &str) -> Result<u16, String> {
        lock(&self.configs).push(config.into());
        self.fail.clone().map_or(Ok(7777), Err)
    }
    fn stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
    }
}

fn tokens(access: &str, refresh: &str, access_for: i64) -> String {
    json!({"access_token": access, "access_expires_in": access_for, "refresh_token": refresh, "refresh_expires_in": 86400,
           "user": {"id": 5, "tenant_id": "acme", "email": "a@example.com", "name": "A"}})
    .to_string()
}

fn bundle_for(login: i64, server: &str) -> String {
    json!({"address": "203.0.113.5:443,mt5.example.com:443",
           "profile": {"client_build": 6182, "server_build": 5830, "environment": "synthetic",
                       "account": {"login": login, "server": server, "mode": "real"}}})
    .to_string()
}

/// A brand that knows one account and can connect any.
fn brand() -> Fake {
    fake(|method, url, body, _| {
        let path = url.trim_start_matches("https://hub.example.com");
        Ok((
            200,
            match (method, path) {
                ("POST", "/v1/auth/login") => tokens("a1", "r1", 3600),
                ("POST", "/v1/auth/logout") => "{}".into(),
                ("GET", "/v1/accounts") => {
                    json!({"accounts": [{"id": 9, "login": 111, "server": SERVER, "broker": "Example", "mode": "real"}]})
                        .to_string()
                }
                ("POST", "/v1/accounts") => {
                    let mut made: Value = serde_json::from_str(body.unwrap()).unwrap();
                    made["id"] = json!(10);
                    json!({"account": made}).to_string()
                }
                ("GET", "/v1/accounts/9/native-profile") => bundle_for(111, SERVER),
                ("GET", "/v1/accounts/10/native-profile") => bundle_for(222, "Other-Demo"),
                ("GET", p) if p.starts_with("/v1/mt5/servers?q=") => {
                    json!({"servers": [{"name": SERVER, "company": "Example Ltd", "mode": "real", "addresses": ["x:443"]}, {"name": ""}],
                           "suggested": [{"name": "Example", "query": "example"}], "truncated": false})
                        .to_string()
                }
                _ => return Ok((404, "{}".into())),
            },
        ))
    })
}

fn root() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gd-accounts-{}", random_hex(8)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn desk_with(root: &Path, web: Fake, engine: FakeEngine, store: Box<dyn SecretStore>) -> Desk {
    Desk::new(
        root.into(),
        "Acme",
        Some(SavedHub {
            url: "https://hub.example.com/".into(),
            tenant: "acme".into(),
        }),
        Arc::new(web),
        Box::new(fake(|_, _, _, _| Err(()))),
        Secrets::new(store),
        Box::new(engine),
    )
}

fn desk(root: &Path, web: Fake, engine: FakeEngine) -> Desk {
    desk_with(root, web, engine, Box::new(MemoryStore::default()))
}

fn ok(desk: &Desk, request: Value) -> Value {
    let answer = desk.call(&request);
    assert_eq!(answer["ok"], true, "{request} -> {answer}");
    answer
}

fn sign_in(desk: &Desk) -> Value {
    ok(
        desk,
        json!({"op": "sign_in", "email": " a@example.com ", "password": "brand-pass"}),
    )
}

/// A store that outlives the app, as the real one does.
#[derive(Clone, Default)]
struct Kept(Arc<MemoryStore>);

impl SecretStore for Kept {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        self.0.get(key)
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.set(key, value)
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        self.0.delete(key)
    }
}

struct Broken;

impl SecretStore for Broken {
    fn get(&self, _: &str) -> Result<Option<String>, String> {
        Err("locked".into())
    }
    fn set(&self, _: &str, _: &str) -> Result<(), String> {
        Err("locked".into())
    }
    fn delete(&self, _: &str) -> Result<(), String> {
        Err("locked".into())
    }
}

#[test]
fn a_broker_account_connects_view_only_and_its_password_goes_nowhere_else() {
    let (root, web, engine) = (root(), brand(), FakeEngine::default());
    let desk = desk(&root, web.clone(), engine.clone());
    let state = sign_in(&desk)["state"].clone();
    assert_eq!(state["member"]["email"], "a@example.com");
    // The account the brand already knows is offered with only a password to type.
    assert_eq!(state["registered"][0]["login"], 111);

    let found = ok(&desk, json!({"op": "search", "q": "exa mple&x=1"}));
    assert_eq!(found["result"]["servers"].as_array().unwrap().len(), 1);
    assert_eq!(found["result"]["servers"][0]["reachable"], true);
    assert!(lock(&web.seen)
        .last()
        .unwrap()
        .1
        .ends_with("/v1/mt5/servers?q=exa+mple%26x%3D1"));

    let state = ok(
        &desk,
        json!({"op": "connect", "login": 111, "server": SERVER.to_lowercase(), "password": PASSWORD}),
    )["state"]
        .clone();
    assert_eq!(state["accounts"][0]["active"], true);
    assert_eq!(state["accounts"][0]["real"], true);
    assert_eq!(state["registered"], json!([]));
    assert_eq!(state["connected"], true);

    // The keys the Windows app starts the engine with.
    let config: Value = serde_json::from_str(&lock(&engine.configs)[0]).unwrap();
    assert_eq!(config["require_fresh_arm"], true);
    assert_eq!(config["stream_on_demand"], true);
    assert_eq!(config["bind"], "127.0.0.1:0");
    let transport = &config["transport"];
    assert_eq!(transport["kind"], "mt5_native");
    assert_eq!(transport["client_build"], 6182);
    assert_eq!(transport["login"], 111);
    assert_eq!(transport["server"], SERVER);
    assert_eq!(transport["password"], PASSWORD);
    assert_eq!(
        engine.stops.load(Ordering::SeqCst),
        1,
        "the engine before it is stopped first"
    );
    serde_json::from_value::<talyon_core::host::HostConfig>(config.clone()).unwrap();
    let profile =
        std::fs::read_to_string(transport["login_profile_path"].as_str().unwrap()).unwrap();
    let profile: Value = serde_json::from_str(&profile).unwrap();
    assert_eq!(profile["account"]["read_only"], true);

    // Not in a request, not in a file, not in an answer; nor is the engine's token.
    let token = config["token"].as_str().unwrap();
    let saved = std::fs::read_to_string(root.join("accounts.json")).unwrap();
    let sent = format!("{:?}", lock(&web.seen));
    for text in [&saved, &sent, &state.to_string(), &profile.to_string()] {
        assert!(!text.contains("s3cret") && !text.contains(token));
    }
    assert!(!saved.contains("r1"), "nor the refresh token");
}

#[test]
fn a_new_account_is_registered_without_its_password_and_the_same_one_twice_is_one_row() {
    let (root, web, engine) = (root(), brand(), FakeEngine::default());
    let desk = desk(&root, web.clone(), engine);
    sign_in(&desk);
    let request = json!({"op": "connect", "login": 222, "server": "Other-Demo", "broker": "Other", "password": PASSWORD, "name": "Test"});
    ok(&desk, request.clone());
    let made = lock(&web.seen)
        .iter()
        .find(|r| r.0 == "POST" && r.1.ends_with("/v1/accounts"))
        .cloned()
        .unwrap();
    let body: Value = serde_json::from_str(&made.2.unwrap()).unwrap();
    // The brand's own server decides "real"; the name of this one says demo.
    assert_eq!(
        body,
        json!({"login": 222, "server": "Other-Demo", "broker": "Other", "mode": "demo"})
    );
    let mut again = request;
    again["name"] = json!("");
    let state = ok(&desk, again)["state"].clone();
    assert_eq!(state["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(state["accounts"][0]["name"], "Test");
    let id = state["accounts"][0]["id"].clone();
    let state = ok(&desk, json!({"op": "remove", "id": id}))["state"].clone();
    assert_eq!(state["accounts"], json!([]));
    assert_eq!(state["connected"], false);
}

#[test]
fn a_profile_for_another_account_or_an_unknown_server_is_refused() {
    let (root, engine) = (root(), FakeEngine::default());
    let desk = desk(&root, brand(), engine.clone());
    // Before signing in: says so, and starts nothing.
    let refused =
        desk.call(&json!({"op": "connect", "login": 111, "server": SERVER, "password": PASSWORD}));
    assert!(refused["error"]
        .as_str()
        .unwrap()
        .starts_with("Sign in to Acme first."));
    sign_in(&desk);
    // The brand's answer for a new login is a profile for 222 on Other-Demo.
    let refused = desk.call(
        &json!({"op": "connect", "login": 333, "server": "Third-Live", "password": PASSWORD}),
    );
    assert!(refused["error"]
        .as_str()
        .unwrap()
        .contains("another account"));
    assert!(lock(&engine.configs).is_empty());

    let mut bundle: Value = serde_json::from_str(&bundle_for(111, SERVER)).unwrap();
    assert!(bundle::import(&bundle, "x".into(), "").is_ok());
    for (key, value) in [
        ("client_build", json!(1)),
        ("server_build", json!(0)),
        ("environment", json!("")),
        ("f28", json!("old")),
    ] {
        let mut bad = bundle.clone();
        bad["profile"][key] = value;
        assert!(bundle::import(&bad, "x".into(), "").is_err(), "{key}");
    }
    bundle["address"] = json!("user@host:443");
    assert!(bundle::import(&bundle, "x".into(), "").is_err());
}

#[test]
fn an_engine_that_cannot_start_never_repeats_the_password() {
    let root = root();
    let engine = FakeEngine {
        fail: Some(format!("bad value {PASSWORD}")),
        ..FakeEngine::default()
    };
    let desk = desk(&root, brand(), engine);
    sign_in(&desk);
    let answer =
        desk.call(&json!({"op": "connect", "login": 111, "server": SERVER, "password": PASSWORD}));
    assert_eq!(answer["ok"], false);
    assert!(!answer.to_string().contains("s3cret"));
    // It stays on the list, shown as failed: made-up prices do not stand in.
    assert_eq!(answer["state"]["accounts"][0]["active"], true);
    let live = desk.live("");
    assert_eq!(live["status"]["link"], "down");
}

#[test]
fn the_app_opens_again_on_the_account_in_use() {
    let (root, store) = (root(), Kept::default());
    let engine = FakeEngine::default();
    {
        let desk = desk_with(&root, brand(), engine.clone(), Box::new(store.clone()));
        // Nothing saved: the example chart.
        assert_eq!(
            ok(&desk, json!({"op": "start"}))["state"]["connected"],
            false
        );
        sign_in(&desk);
        ok(
            &desk,
            json!({"op": "connect", "login": 111, "server": SERVER, "password": PASSWORD}),
        );
    }
    let desk = desk_with(&root, brand(), engine.clone(), Box::new(store));
    let state = ok(&desk, json!({"op": "start"}))["state"].clone();
    assert_eq!(state["member"]["email"], "a@example.com");
    assert_eq!(state["connected"], true);
    let configs = lock(&engine.configs);
    let last: Value = serde_json::from_str(configs.last().unwrap()).unwrap();
    assert_eq!(last["transport"]["password"], PASSWORD);
    assert_eq!(configs.len(), 3);
}

#[test]
fn without_a_password_store_it_still_connects_and_says_it_will_not_remember() {
    let root = root();
    let engine = FakeEngine::default();
    let desk = desk_with(&root, brand(), engine.clone(), Box::new(Broken));
    sign_in(&desk);
    let state = ok(
        &desk,
        json!({"op": "connect", "login": 111, "server": SERVER, "password": PASSWORD}),
    )["state"]
        .clone();
    assert!(state["note"].is_string());
    drop(desk);
    // A locked store is not a sign-out.
    let desk = desk_with(&root, brand(), engine, Box::new(Broken));
    let answer = desk.call(&json!({"op": "start"}));
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["state"]["member"]["email"], "a@example.com");
}

fn hub(web: Fake, secrets: &Arc<Secrets>) -> Hub {
    Hub::new(
        "https://hub.example.com",
        "acme",
        Arc::new(web),
        Arc::clone(secrets),
        None,
    )
}

fn secrets() -> Arc<Secrets> {
    Arc::new(Secrets::new(Box::new(MemoryStore::default())))
}

#[test]
fn callers_who_find_the_token_old_at_the_same_moment_share_one_refresh() {
    let web = fake(|_, url, _, token| {
        if url.ends_with("/v1/auth/login") {
            // Already inside the margin: the first call has to refresh.
            Ok((200, tokens("a1", "r1", 10)))
        } else if url.ends_with("/v1/auth/refresh") {
            std::thread::sleep(std::time::Duration::from_millis(50));
            Ok((200, tokens("a2", "r2", 3600)))
        } else {
            assert_eq!(token, Some("a2"));
            Ok((200, json!({"accounts": []}).to_string()))
        }
    });
    let hub = hub(web.clone(), &secrets());
    hub.sign_in("a@example.com", "x").ok().unwrap();
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| hub.accounts().unwrap());
        }
    });
    let refreshes = lock(&web.seen)
        .iter()
        .filter(|r| r.1.ends_with("/v1/auth/refresh"))
        .count();
    assert_eq!(refreshes, 1);
}

#[test]
fn a_lost_answer_is_asked_for_again_as_the_same_attempt_and_only_a_401_signs_out() {
    let tries = Arc::new(AtomicUsize::new(0));
    let (kept, count) = (secrets(), Arc::clone(&tries));
    let saved = Arc::clone(&kept);
    let web = fake(move |_, url, body, _| {
        if url.ends_with("/v1/auth/login") {
            return Ok((200, tokens("a1", "r1", 10)));
        }
        if !url.ends_with("/v1/auth/refresh") {
            return Ok((200, json!({"accounts": []}).to_string()));
        }
        let body: Value = serde_json::from_str(body.unwrap()).unwrap();
        let attempt = body["attempt_id"].as_str().unwrap();
        assert!(!attempt.is_empty());
        // Saved before the server is asked.
        assert!(saved.get("session").unwrap().unwrap().contains(attempt));
        match count.fetch_add(1, Ordering::SeqCst) {
            0 => Err(()),
            1 => Ok((200, tokens("a2", "r2", 10))),
            _ => Ok((401, json!({"error": "spent"}).to_string())),
        }
    });
    let hub = hub(web.clone(), &kept);
    hub.sign_in("a@example.com", "x").ok().unwrap();
    assert_eq!(hub.accounts().unwrap_err().code, 0);
    assert!(
        hub.member().is_some(),
        "a lost connection is not a sign-out"
    );
    hub.accounts().unwrap();
    let sent: Vec<Value> = lock(&web.seen)
        .iter()
        .filter(|r| r.1.ends_with("/v1/auth/refresh"))
        .map(|r| serde_json::from_str(r.2.as_ref().unwrap()).unwrap())
        .collect();
    assert_eq!(sent[0], sent[1]);
    assert_eq!(hub.accounts().unwrap_err().code, 401);
    assert!(matches!(hub.signed_in(), SignedIn::Ended(_)));
    assert_eq!(kept.get("session").unwrap(), None);
    let last: Value = {
        let seen = lock(&web.seen);
        serde_json::from_str(seen.last().unwrap().2.as_ref().unwrap()).unwrap()
    };
    assert_eq!(last["refresh_token"], "r2");
    assert_ne!(last["attempt_id"], sent[0]["attempt_id"]);
}

#[test]
fn a_second_factor_is_asked_for_and_answered() {
    let web = fake(|_, url, body, _| {
        let body: Value = body.map_or(Value::Null, |b| serde_json::from_str(b).unwrap());
        if url.ends_with("/v1/auth/login") {
            Ok((200, json!({"mfa_required": true, "mfa_token": "m1", "methods": ["totp", "email"], "expires_in": 600}).to_string()))
        } else if url.ends_with("/v1/auth/mfa/email") {
            Ok((200, "{}".into()))
        } else if url.ends_with("/v1/auth/mfa") {
            assert_eq!(body["mfa_token"], "m1");
            if body["code"] == "123456" {
                Ok((200, tokens("a1", "r1", 3600)))
            } else {
                Ok((400, json!({"error": "that code is not right"}).to_string()))
            }
        } else {
            Ok((200, json!({"accounts": []}).to_string()))
        }
    });
    let root = root();
    let desk = desk(&root, web, FakeEngine::default());
    let state = sign_in(&desk)["state"].clone();
    assert_eq!(state["code_methods"], json!(["totp", "email"]));
    assert_eq!(state["member"], Value::Null);
    ok(&desk, json!({"op": "email_code"}));
    let wrong = desk.call(&json!({"op": "answer", "method": "totp", "code": "000000"}));
    assert_eq!(wrong["error"], "That code is not right.");
    assert!(
        wrong["state"]["code_methods"].is_array(),
        "it can be tried again"
    );
    let state = ok(
        &desk,
        json!({"op": "answer", "method": "totp", "code": " 123456 "}),
    )["state"]
        .clone();
    assert_eq!(state["member"]["name"], "A");
    assert_eq!(state["code_methods"], Value::Null);
}

#[test]
fn a_build_with_no_brand_asks_for_a_server_and_never_one_in_the_clear() {
    let root = root();
    let desk = Desk::new(
        root,
        "Kedge",
        None,
        Arc::new(brand()),
        Box::new(fake(|_, _, _, _| Err(()))),
        Secrets::new(Box::new(MemoryStore::default())),
        Box::new(FakeEngine::default()),
    );
    let answer = desk.call(&json!({"op": "sign_in", "email": "a", "password": "b"}));
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["state"]["needs_server"], true);
    let clear =
        desk.call(&json!({"op": "set_hub", "url": "http://hub.example.com", "tenant": "acme"}));
    assert_eq!(clear["ok"], false);
    ok(
        &desk,
        json!({"op": "set_hub", "url": "hub.example.com", "tenant": "acme"}),
    );
    assert_eq!(sign_in(&desk)["state"]["needs_server"], false);
}

#[test]
fn money_and_market_names() {
    assert_eq!(money(1234567.891, "usd"), "$1,234,567.89");
    assert_eq!(money(-2.13, "GBP"), "−£2.13");
    assert_eq!(money(-0.001, "CHF"), "0.00 CHF");
    assert_eq!(money(100.0, ""), "100.00");
    assert!(same_market("XAUUSD+", "xauusd") && same_market("XAUUSD.r", "XAUUSD"));
    assert!(!same_market("XAUUSDX", "XAUUSD") && !same_market("XAU", "XAUUSD"));
    assert!(!same_market("XAUUSD", ""));
}

/// The real engine, on this computer's own address.
#[test]
fn the_example_chart_has_candles_and_a_broker_account_cannot_be_armed() {
    let _only = lock(&crate::ONE_HOST_AT_A_TIME);
    crate::stop_host();
    let root = root();
    let desk = Desk::new(
        root,
        "Acme",
        None,
        Arc::new(brand()),
        Box::new(WebHttp::local()),
        Secrets::new(Box::new(MemoryStore::default())),
        Box::new(InProcess),
    );
    ok(&desk, json!({"op": "start"}));
    let bars = ok(
        &desk,
        json!({"op": "bars", "symbol": "XAUUSD", "timeframe": "M15", "count": 50}),
    );
    let bars: Vec<talyon_studies::Bar> = serde_json::from_value(bars["result"].clone()).unwrap();
    assert!(!bars.is_empty());
    let live = desk.live("XAUUSD");
    assert_eq!(live["status"]["link"], "example", "{live}");
    // Its made-up money is never shown as anyone's.
    assert!(live.get("balance").is_none());
    desk.stop();

    // A broker account at an address that never answers: running, and not armable.
    let bundle: Value = serde_json::from_str(
        &bundle_for(111, SERVER).replace("203.0.113.5:443,mt5.example.com:443", "127.0.0.1:9"),
    )
    .unwrap();
    let account = bundle::import(&bundle, "x".into(), "").unwrap();
    desk.switch_to(account, PASSWORD).unwrap();
    assert_eq!(
        crate::arm_with_biometric(true, "test"),
        Err(crate::VIEW_ONLY.into())
    );
    let live = desk.live("XAUUSD");
    assert_ne!(live["status"]["link"], "connected");
    assert!(live.get("balance").is_none());
    desk.stop();
}

/// Run by .github/workflows/apps.yml as two processes, saving in the first and
/// reading in the second: a store that forgets when the app closes fails here.
#[test]
#[ignore = "uses this computer's real password store"]
fn the_system_store_saves() {
    let store = store::system_store("org.kedge.desktop.selftest");
    store.set("mt5.selftest", PASSWORD).unwrap();
    store.set("mt5.selftest", "newer").unwrap();
}

#[test]
#[ignore = "uses this computer's real password store"]
fn the_system_store_still_has_it() {
    let store = store::system_store("org.kedge.desktop.selftest");
    assert_eq!(store.get("mt5.selftest").unwrap().as_deref(), Some("newer"));
    store.delete("mt5.selftest").unwrap();
    assert_eq!(store.get("mt5.selftest").unwrap(), None);
    store.delete("mt5.selftest").unwrap();
}
