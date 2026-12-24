//! talyon-hub: the multi-tenant centre of the Talyon trading & charting platform.
//!
//! - **Tenants.** The platform serves several client businesses (brands);
//!   each has its own branding, admins, staff, customers and native
//!   profiles, isolated from the others in every query.
//! - **Identity.** Users sign in to the hub per brand (argon2 passwords,
//!   short-lived access tokens, rotating refresh tokens).
//! - **MT5 accounts.** Users register their own login/server/broker. The hub
//!   registry never takes an MT5 password. Browser trading holds the supplied
//!   password only in its authenticated session's in-memory transport.
//! - **Entitlement.** Channel access follows from the channels the platform
//!   offers the brand and the grants its staff give (entitle.rs). Every
//!   introducing-broker feature (sync, reports, lists, account verification,
//!   IB-wide channels) was removed in Nov 2026; old ib_* columns stay unread.
//! - **Signals.** Telegram is read once, centrally; each message goes through
//!   gd-core's own channel readers and the result is streamed (WebSocket/SSE)
//!   to every entitled phone that is connected, and pushed (UnifiedPush or
//!   APNs) to those that are not.
//! - **Native profiles.** Staff-managed, encrypted at rest, handed to a phone
//!   for its own account only.

pub mod access_tokens;
pub mod account_config;
pub mod account_lease;
pub mod affiliates;
pub mod ai_record;
pub mod api;
pub mod auth;
pub mod browser_policy;
pub mod caps;
pub mod chart_workspace;
pub mod charts;
pub mod community;
pub mod companies;
pub mod computers;
pub mod config;
pub mod db;
pub mod device_logs;
pub mod domains;
pub mod entitle;
pub mod fanout;
pub mod hub;
pub mod ics;
pub mod journal;
pub mod live;
pub mod mail;
pub mod meetups;
pub mod members;
pub mod mfa;
pub mod mt5_directory;
pub mod native_tunnel;
pub mod ops;
pub mod orderflow;
pub mod outcomes;
pub mod paper;
pub mod partners;
pub mod pins;
pub mod price_alerts;
pub mod privacy;
pub mod profiles;
pub mod push;
pub mod quiet;
pub mod scripts;
pub mod signal;
pub mod snapshot;
pub mod social;
pub mod speed;
pub mod storage;
pub mod store;
pub mod surreal;
pub mod telegram;
pub mod traders;
pub mod trading;
pub mod training;

use std::sync::{Arc, Mutex};

use config::Config;
use hub::{Hub, Limits};
use push::{Dispatcher, HttpPost, Pusher, ReqwestPost};

pub const TOKEN_KEY: &str = "token.key";
pub const PROFILE_KEY: &str = "profile.key";
pub const INGEST_TOKEN: &str = "ingest.token";

/// Build the hub from its config, opening the database and reading secrets.
pub fn load(cfg: Config) -> Result<Arc<Hub>, String> {
    cfg.check()?;
    std::fs::create_dir_all(&cfg.data_dir)
        .map_err(|e| format!("{}: {e}", cfg.data_dir.display()))?;
    std::fs::create_dir_all(&cfg.secrets_dir)
        .map_err(|e| format!("{}: {e}", cfg.secrets_dir.display()))?;
    let conn = db::open_configured(&cfg.database, &cfg.data_dir)?;
    let token_key = auth::load_or_create_key(&cfg.secret(TOKEN_KEY)).map_err(|e| e.to_string())?;
    let profile_key =
        auth::load_or_create_key(&cfg.secret(PROFILE_KEY)).map_err(|e| e.to_string())?;
    let ingest = std::fs::read_to_string(cfg.secret(INGEST_TOKEN))
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| t.len() >= 24);
    if ingest.is_none() {
        tracing::warn!(
            "no ingest token at {}; run `talyon-hub init` -- ingest is refused until then",
            cfg.secret(INGEST_TOKEN).display()
        );
    }
    let http: Arc<dyn HttpPost> = Arc::new(ReqwestPost::new());
    let webpush = match &cfg.webpush {
        Some(w) => {
            let pem = std::fs::read_to_string(cfg.secret(&w.vapid_key_file)).map_err(|_| {
                format!(
                    "webpush is configured but {} is missing; run `talyon-hub vapid-keygen`",
                    cfg.secret(&w.vapid_key_file).display()
                )
            })?;
            let key = push::jwt::load_key(&pem)?;
            Some(push::webpush::WebPush::new(
                key,
                w.contact.clone(),
                &w.allowed_origins,
                http.clone(),
            )?)
        }
        None => None,
    };
    let mut apns = std::collections::HashMap::new();
    for a in &cfg.apns {
        let pem = std::fs::read_to_string(cfg.secret(&a.key_file)).map_err(|_| {
            format!(
                "apns for {} is configured but {} is missing",
                a.tenant,
                cfg.secret(&a.key_file).display()
            )
        })?;
        let key = push::jwt::load_key(&pem)?;
        let sender = push::apns::Apns::new(
            key,
            a.key_id.clone(),
            a.team_id.clone(),
            a.topic.clone(),
            a.sandbox,
            http.clone(),
        );
        if apns.insert(a.tenant.clone(), sender).is_some() {
            return Err(format!("apns is configured twice for tenant {}", a.tenant));
        }
    }
    let vapid_public = webpush.as_ref().map(|w| w.public_key().to_string());
    let allowed: Vec<String> = cfg
        .webpush
        .as_ref()
        .map(|w| w.allowed_origins.clone())
        .unwrap_or_default();
    let pusher: Arc<dyn Pusher> = Arc::new(Dispatcher { webpush, apns });
    let mailer: Arc<dyn mail::Mailer> = match &cfg.mail {
        Some(m) if m.provider == "resend" => {
            let key = std::fs::read_to_string(cfg.secret(&m.resend_key_file)).map_err(|_| {
                format!(
                    "mail is configured but {} is missing",
                    cfg.secret(&m.resend_key_file).display()
                )
            })?;
            Arc::new(mail::Resend::new(key.trim().to_string(), m.from.clone()))
        }
        Some(m) if m.provider == "ses" => {
            let text = std::fs::read_to_string(cfg.secret(&m.ses_key_file)).map_err(|_| {
                format!(
                    "mail is configured but {} is missing",
                    cfg.secret(&m.ses_key_file).display()
                )
            })?;
            let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
            let (Some(id), Some(secret)) = (lines.next(), lines.next()) else {
                return Err(format!(
                    "{} needs the access key id on one line and the secret on the next",
                    m.ses_key_file
                ));
            };
            Arc::new(mail::Ses::new(
                id.to_string(),
                secret.to_string(),
                m.ses_region.clone(),
                m.from.clone(),
            ))
        }
        Some(m) if m.provider == "smtp" => {
            Arc::new(mail::Smtp::new(mail::smtp_settings(&cfg, m)?)?)
        }
        Some(m) => {
            return Err(format!(
                "mail provider must be smtp, ses or resend, not {}",
                m.provider
            ));
        }
        None => Arc::new(mail::NoMail),
    };
    let fetcher: Arc<dyn snapshot::Fetcher> = Arc::new(snapshot::HttpFetcher::new());
    Ok(build(
        cfg,
        conn,
        token_key,
        profile_key,
        ingest.as_deref(),
        pusher,
        mailer,
        fetcher,
        vapid_public,
        allowed,
    ))
}

#[allow(clippy::too_many_arguments)]
pub fn build(
    cfg: Config,
    conn: crate::storage::Connection,
    token_key: [u8; 32],
    profile_key: [u8; 32],
    ingest_token: Option<&str>,
    pusher: Arc<dyn Pusher>,
    mailer: Arc<dyn mail::Mailer>,
    fetcher: Arc<dyn snapshot::Fetcher>,
    vapid_public: Option<String>,
    allowed_origins: Vec<String>,
) -> Arc<Hub> {
    let allowed: Vec<String> = allowed_origins
        .iter()
        .filter_map(|o| push::webpush::origin(o))
        .collect();
    let fixed_refs: std::collections::HashMap<String, f64> = cfg
        .reference
        .fixed
        .iter()
        .map(|(k, v)| (k.to_uppercase(), *v))
        .collect();
    let refs = signal::References::new(fixed_refs.clone());
    let public_refs = signal::References::new(fixed_refs);
    let mut expected = cfg.ops.expect.clone();
    if cfg.reference.desk_url.is_some() {
        expected.push(ops::DESK.into());
    }
    let ops = ops::Ops::new(&expected, db::now_ms());
    if let Err(e) = store::ensure_status_channel(&conn) {
        tracing::warn!("status channel: {e}");
    }
    let btc_users = std::sync::RwLock::new(cfg.orderflow.btc_users.clone());
    let social = social::Social::from_config(&cfg);
    Arc::new(Hub {
        cfg,
        db: Mutex::new(conn),
        signer: auth::TokenSigner::new(token_key),
        profile_key,
        ingest_token: ingest_token.map(|t| auth::sha256(t.as_bytes())),
        fanout: Default::default(),
        pusher,
        mailer,
        vapid_public,
        webpush_allowed: Box::new(move |url| {
            push::webpush::origin(url).is_some_and(|o| allowed.contains(&o))
        }),
        refs,
        public_refs,
        last_calls: Mutex::new(Default::default()),
        channel_setups: Mutex::new(Default::default()),
        disarm_asks: Default::default(),
        limits: Limits::default(),
        ops,
        speed: Default::default(),
        mirror: Default::default(),
        http: reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .expect("http client"),
        snapshots: snapshot::Snapshots::new(fetcher),
        orderflow: Default::default(),
        companies: Default::default(),
        news: Arc::new(talyon_core::calendar_feed::NewsFeed::from_env()),
        alert_watch: Default::default(),
        flow_pause: Default::default(),
        btc_users,
        refresh_retries: Mutex::new(Default::default()),
        social,
        computers: Default::default(),
        mt5_directory: Default::default(),
        native_tunnels: Default::default(),
        public_bars_cache: Mutex::new(Default::default()),
        otel: talyon_otel::OtelExporter::from_env("talyon-hub", env!("CARGO_PKG_VERSION")),
    })
}

/// A hub in memory, for tests. It never fetches anything from the network.
pub fn for_tests(pusher: Arc<dyn Pusher>, ingest_token: &str) -> Arc<Hub> {
    for_tests_with_mail(pusher, ingest_token).0
}

/// A hub in memory whose email lands in the returned outbox.
pub fn for_tests_with_mail(
    pusher: Arc<dyn Pusher>,
    ingest_token: &str,
) -> (Arc<Hub>, Arc<mail::MemoryMail>) {
    for_tests_with(pusher, ingest_token, Arc::new(snapshot::NoFetch))
}

/// A hub in memory that fetches snapshots through `fetcher`.
pub fn for_tests_with_fetcher(
    pusher: Arc<dyn Pusher>,
    ingest_token: &str,
    fetcher: Arc<dyn snapshot::Fetcher>,
) -> Arc<Hub> {
    for_tests_with(pusher, ingest_token, fetcher).0
}

/// A hub in memory whose owner switched server-side broker sessions on. Off
/// is the default everywhere else: trading runs on the client.
pub fn for_tests_server_trading(pusher: Arc<dyn Pusher>, ingest_token: &str) -> Arc<Hub> {
    for_tests_cfg(pusher, ingest_token, Arc::new(snapshot::NoFetch), true).0
}

/// A hub in memory for brand `tenant` on `host`, whose social sign-in talks to
/// the test's own providers.
pub fn for_tests_with_social(
    pusher: Arc<dyn Pusher>,
    ingest_token: &str,
    host: &str,
    tenant: &str,
    social: social::Social,
) -> (Arc<Hub>, Arc<mail::MemoryMail>) {
    let (mut hub, outbox) = for_tests_cfg(pusher, ingest_token, Arc::new(snapshot::NoFetch), false);
    let h = Arc::get_mut(&mut hub).expect("a hub nobody else holds yet");
    h.cfg.web.domains.insert(host.into(), tenant.into());
    h.social = social;
    (hub, outbox)
}

fn for_tests_with(
    pusher: Arc<dyn Pusher>,
    ingest_token: &str,
    fetcher: Arc<dyn snapshot::Fetcher>,
) -> (Arc<Hub>, Arc<mail::MemoryMail>) {
    for_tests_cfg(pusher, ingest_token, fetcher, false)
}

fn for_tests_cfg(
    pusher: Arc<dyn Pusher>,
    ingest_token: &str,
    fetcher: Arc<dyn snapshot::Fetcher>,
    server_trading: bool,
) -> (Arc<Hub>, Arc<mail::MemoryMail>) {
    let outbox = Arc::new(mail::MemoryMail::default());
    let mut cfg = Config::default();
    cfg.allow_server_trading = server_trading;
    cfg.reference.fixed.insert("XAUUSD".into(), 4390.0);
    let hub = build(
        cfg,
        db::open_in_memory().expect("db"),
        [1; 32],
        [2; 32],
        Some(ingest_token),
        pusher,
        outbox.clone(),
        fetcher,
        Some("test-vapid-key".into()),
        vec!["https://push.example.com".into()],
    );
    hub.mt5_directory.set_config(None);
    (hub, outbox)
}
