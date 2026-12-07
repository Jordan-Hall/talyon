//! The SurrealDB mirror against a real SurrealDB. Skipped unless
//! GD_HUB_SURREAL_IT=1; credentials come from SURREAL_* in the environment
//! or from the env file named by GD_HUB_SURREAL_ENV. Everything it writes is
//! under brands whose slug starts `test-`, deleted again at the end.
//!
//!   GD_HUB_SURREAL_IT=1 GD_HUB_SURREAL_ENV=../../../secrets/surrealdb.env cargo test -p gd-hub --test surreal_it

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures::FutureExt;
use serde_json::Value;
use talyon_hub::hub::Hub;
use talyon_hub::push::testing::RecordingPusher;
use talyon_hub::store;
use talyon_hub::surreal::{HttpSink, HubSource, Key, SurrealConfig, Tuning};

const PREFIX: &str = "test-";
const SERVER: &str = "TEST-ItServer";

fn config() -> SurrealConfig {
    let mut file = HashMap::new();
    if let Ok(path) = std::env::var("GD_HUB_SURREAL_ENV") {
        let text = std::fs::read_to_string(&path).expect("GD_HUB_SURREAL_ENV file");
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            if let Some((k, v)) = line.split_once('=') {
                file.insert(
                    k.trim().to_string(),
                    v.trim().trim_matches(['"', '\'']).to_string(),
                );
            }
        }
    }
    let get = |k: &str| {
        std::env::var(k)
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| file.get(k).cloned())
    };
    let mut cfg = SurrealConfig::from_lookup(get)
        .expect("SurrealDB settings")
        .expect("SurrealDB is not configured");
    cfg.slug_prefix = PREFIX.into();
    cfg
}

/// Brands with the test prefix, their users and edges, and accounts only they used.
const CLEAN: &str = "
LET $b = SELECT VALUE id FROM brand WHERE string::starts_with(slug, 'test-');
LET $u = SELECT VALUE id FROM user WHERE brand IN $b;
LET $a = array::distinct(SELECT VALUE out FROM uses WHERE in IN $u);
LET $kept = SELECT VALUE out FROM uses WHERE out IN $a AND in NOT IN $u;
LET $gone = array::complement($a, $kept);
DELETE uses WHERE in IN $u RETURN NONE;
DELETE follows WHERE in IN $u OR out IN $u RETURN NONE;
DELETE mt5_account WHERE id IN $gone RETURN NONE;
DELETE user WHERE id IN $u RETURN NONE;
DELETE parent_of WHERE in IN $b OR out IN $b RETURN NONE;
DELETE brand WHERE id IN $b RETURN NONE;
RETURN { brands: count($b), users: count($u), accounts: count($gone) };";

async fn one(db: &HttpSink, sql: &str) -> Value {
    db.query(sql)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .pop()
        .unwrap()
}

async fn settled(hub: &Hub, written: u64) {
    for _ in 0..600 {
        let s = hub.mirror.stats();
        assert_eq!((s.rejected, s.failed), (0, 0), "{s:?}");
        if s.written >= written && s.pending == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the mirror never caught up: {:?}", hub.mirror.stats());
}

#[tokio::test]
async fn mirror_writes_brands_users_and_accounts_to_surrealdb() {
    if std::env::var("GD_HUB_SURREAL_IT").as_deref() != Ok("1") {
        eprintln!("skipped: set GD_HUB_SURREAL_IT=1 to run against a real SurrealDB");
        return;
    }
    let cfg = config();
    let db = HttpSink::new(cfg.clone());
    one(&db, CLEAN).await;
    let result = std::panic::AssertUnwindSafe(scenario(cfg, &db))
        .catch_unwind()
        .await;
    let cleaned = one(&db, CLEAN).await;
    eprintln!("cleaned up: {cleaned}");
    if let Err(p) = result {
        std::panic::resume_unwind(p);
    }
    let left = one(
        &db,
        "RETURN count(SELECT id FROM brand WHERE string::starts_with(slug, 'test-'));",
    )
    .await;
    assert_eq!(left, 0);
}

async fn scenario(cfg: SurrealConfig, db: &HttpSink) {
    let hub = talyon_hub::for_tests(
        Arc::new(RecordingPusher::default()),
        "ingest-token-for-tests-0123456789",
    );
    // Hub ids far above any real hub's, so the unique hub_id index never meets a real user.
    let base = 9_000_000_000 + (std::process::id() as i64 % 100_000) * 1000;
    let (owner, member) = {
        let c = hub.db.lock().unwrap();
        store::create_tenant(&c, "itbrand", "Integration Brand", "#3366CC").unwrap();
        let owner = store::create_user(
            &c,
            "itbrand",
            "Owner@Example.Test",
            "It Owner",
            "hash-never-sent",
            "owner",
        )
        .unwrap();
        let member = store::create_user(
            &c,
            "itbrand",
            "member@example.test",
            "It Member",
            "hash-never-sent",
            "customer",
        )
        .unwrap();
        c.execute("UPDATE users SET id = id + ?1", [base]).unwrap();
        store::add_account(
            &c,
            "itbrand",
            member + base,
            900_000_101,
            SERVER,
            "TestBroker",
            "demo",
        )
        .unwrap();
        // Login only (an old row): waits for its server.
        store::add_account(
            &c,
            "itbrand",
            member + base,
            900_000_199,
            "",
            "Vantage",
            "real",
        )
        .unwrap();
        (owner + base, member + base)
    };
    let source = Arc::new(HubSource {
        hub: Arc::downgrade(&hub),
        prefix: PREFIX.into(),
    });
    let tuning = Tuning {
        retry: Duration::from_millis(200),
        ..Tuning::default()
    };
    hub.mirror
        .start(source, Arc::new(HttpSink::new(cfg)), tuning)
        .unwrap();
    // talyon, itbrand, two users.
    settled(&hub, 4).await;

    let brand = one(db, "SELECT name, slug, platform, colours.primary AS accent, ->parent_of->brand.slug AS children, <-parent_of<-brand.slug AS parent FROM ONLY brand:`test-itbrand`;").await;
    assert_eq!(brand["name"], "TEST Integration Brand", "{brand}");
    assert_eq!(brand["platform"], false);
    assert_eq!(brand["accent"], "#3366CC");
    assert_eq!(brand["parent"], serde_json::json!(["test-talyon"]));
    assert_eq!(one(db, "RETURN brand:`test-talyon`.platform;").await, true);

    let users = one(db, "SELECT hub_id, email, role, hub_role, status, ->uses->mt5_account.login AS logins FROM user WHERE brand = brand:`test-itbrand` ORDER BY hub_id;").await;
    let users = users.as_array().unwrap();
    assert_eq!(users.len(), 2, "{users:?}");
    assert_eq!(
        (
            users[0]["hub_id"].as_i64(),
            users[0]["email"].as_str(),
            users[0]["role"].as_str()
        ),
        (Some(owner), Some("owner@example.test"), Some("owner"))
    );
    assert_eq!(
        (
            users[1]["hub_id"].as_i64(),
            users[1]["role"].as_str(),
            users[1]["hub_role"].as_str()
        ),
        (Some(member), Some("member"), Some("customer"))
    );
    assert_eq!(
        users[1]["logins"],
        serde_json::json!([900_000_101]),
        "{users:?}"
    );

    // The records hold only what the schema defines: no hash, no second factor.
    let fields = one(db, "SELECT * FROM user WHERE brand = brand:`test-itbrand`;").await;
    for u in fields.as_array().unwrap() {
        let keys: Vec<&str> = u.as_object().unwrap().keys().map(String::as_str).collect();
        for k in &keys {
            assert!(
                [
                    "id",
                    "brand",
                    "name",
                    "email",
                    "role",
                    "hub_role",
                    "hub_id",
                    "status",
                    "created",
                    "provider",
                    "live_alerts"
                ]
                .contains(k),
                "unexpected field {k}"
            );
        }
    }
    let acct = one(db, &format!("SELECT login, server, broker, mode FROM ONLY mt5_account WHERE server = '{SERVER}' AND login = 900000101 LIMIT 1;")).await;
    assert_eq!(
        (acct["broker"].as_str(), acct["mode"].as_str()),
        (Some("TestBroker"), Some("demo")),
        "{acct}"
    );

    // Changes: rename the brand, take the member off, add a second account.
    let before = hub.mirror.stats().written;
    {
        let c = hub.db.lock().unwrap();
        store::update_tenant(
            &c,
            "itbrand",
            Some("Integration Renamed"),
            None,
            None,
            Some("closed"),
        )
        .unwrap();
        talyon_hub::members::remove(&c, "itbrand", member).unwrap();
        store::add_account(
            &c,
            "itbrand",
            member,
            900_000_102,
            SERVER,
            "TestBroker",
            "real",
        )
        .unwrap();
    }
    hub.mirror.note(Key::Brand("itbrand".into()));
    hub.mirror.note(Key::User(member));
    settled(&hub, before + 2).await;
    let b = one(
        db,
        "SELECT name, registration FROM ONLY brand:`test-itbrand`;",
    )
    .await;
    assert_eq!(
        (b["name"].as_str(), b["registration"].as_str()),
        (Some("TEST Integration Renamed"), Some("closed"))
    );
    let m = one(db, &format!("SELECT status, array::sort(->uses->mt5_account.login) AS logins FROM ONLY user WHERE hub_id = {member} LIMIT 1;")).await;
    assert_eq!(m["status"], "disabled");
    assert_eq!(m["logins"], serde_json::json!([900_000_101, 900_000_102]));

    // Idempotent: a full resync changes no counts.
    let count = "RETURN { users: count(SELECT id FROM user WHERE brand = brand:`test-itbrand`), uses: count(SELECT id FROM uses WHERE in.brand = brand:`test-itbrand`), parents: count(SELECT id FROM parent_of WHERE out = brand:`test-itbrand`), accounts: count(SELECT id FROM mt5_account WHERE server = 'TEST-ItServer') };";
    let counted = one(db, count).await;
    let before = hub.mirror.stats();
    hub.mirror.resync();
    settled(&hub, before.written + 4).await;
    assert_eq!(hub.mirror.stats().resyncs, before.resyncs + 1);
    assert_eq!(one(db, count).await, counted);
    assert_eq!(
        counted,
        serde_json::json!({"users": 2, "uses": 2, "parents": 1, "accounts": 2})
    );
    eprintln!("mirror stats: {:?}", hub.mirror.stats());
}
