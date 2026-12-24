//! The hub's shared state and the ingest path: message in, event stored,
//! streamed to connected entitled users, pushed to the rest.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::storage::Connection;
use serde::Serialize;
use talyon_core::signals::inbox::Inbound;
use talyon_core::signals::parse::Draft;

use crate::auth::{RateLimiter, TokenSigner};
use crate::config::Config;
use crate::fanout::Fanout;
use crate::push::{PushNote, PushResult, Pusher};
use crate::signal::{self, Kind, ReaderConfig, References};
use crate::snapshot::{self, SnapshotId};
use crate::{db, entitle, store};

pub struct Limits {
    pub login_ip: RateLimiter,
    pub login_email: RateLimiter,
    pub register_ip: RateLimiter,
    pub refresh_ip: RateLimiter,
    /// Sign in with Google, Facebook or X: each trip counts three times.
    pub social_ip: RateLimiter,
    /// Second-factor answers, per client address.
    pub mfa_ip: RateLimiter,
    /// Reset-code requests, per address and per brand+email.
    pub forgot_ip: RateLimiter,
    pub forgot_email: RateLimiter,
    /// Reset-code answers, per address.
    pub reset_ip: RateLimiter,
    /// Chart and markup writes, follows and copies, per user.
    pub charts_user: RateLimiter,
    /// Chart script writes, forks and installs, per user.
    pub scripts_user: RateLimiter,
    /// Journal writes, per user (a sync counts once).
    pub journal_user: RateLimiter,
    /// Live-call alerts and event RSVPs, per user.
    pub community_user: RateLimiter,
    /// Trader profile, path and avatar changes, per user.
    pub traders_user: RateLimiter,
    pub trading_user: RateLimiter,
    /// Browser broker tunnels, per user (native_tunnel.rs).
    pub tunnel_user: RateLimiter,
    /// MT5 broker searches, per user: typing a name asks several times.
    pub mt5_search_user: RateLimiter,
    /// Price alert writes and claims, per user.
    pub alerts_user: RateLimiter,
    /// Data downloads and account deletion attempts, per user (privacy.rs).
    pub privacy_user: RateLimiter,
    /// Batches of phone logs, per user (device_logs.rs).
    pub device_logs_user: RateLimiter,
    /// Account lease calls, per user (account_lease.rs).
    pub lease_user: RateLimiter,
    /// MCP calls, per user (api/mcp.rs).
    pub mcp_user: RateLimiter,
    /// Access tokens made and deleted, per user.
    pub token_changes_user: RateLimiter,
    /// Computers asking for a pairing code, and waiting on one (computers.rs).
    pub computer_pair_ip: RateLimiter,
    pub computer_poll_ip: RateLimiter,
    /// Questions passed on to a member's own computer.
    pub computer_ask_user: RateLimiter,
    /// White-label applications (partners.rs).
    pub partner_ip: RateLimiter,
    pub partner_email: RateLimiter,
    pub partner_confirm_ip: RateLimiter,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            login_ip: RateLimiter::new(20, Duration::from_secs(300)),
            login_email: RateLimiter::new(8, Duration::from_secs(900)),
            register_ip: RateLimiter::new(5, Duration::from_secs(3600)),
            refresh_ip: RateLimiter::new(60, Duration::from_secs(300)),
            mfa_ip: RateLimiter::new(20, Duration::from_secs(300)),
            forgot_ip: RateLimiter::new(10, Duration::from_secs(3600)),
            forgot_email: RateLimiter::new(3, Duration::from_secs(3600)),
            reset_ip: RateLimiter::new(20, Duration::from_secs(900)),
            social_ip: RateLimiter::new(60, Duration::from_secs(900)),
            charts_user: RateLimiter::new(
                crate::charts::WRITES_PER_MINUTE,
                Duration::from_secs(60),
            ),
            scripts_user: RateLimiter::new(
                crate::scripts::WRITES_PER_MINUTE,
                Duration::from_secs(60),
            ),
            journal_user: RateLimiter::new(
                crate::journal::WRITES_PER_MINUTE,
                Duration::from_secs(60),
            ),
            community_user: RateLimiter::new(
                crate::meetups::WRITES_PER_MINUTE,
                Duration::from_secs(60),
            ),
            traders_user: RateLimiter::new(30, Duration::from_secs(60)),
            trading_user: RateLimiter::new(6, Duration::from_secs(60)),
            tunnel_user: RateLimiter::new(
                crate::native_tunnel::TICKETS_PER_MINUTE,
                Duration::from_secs(60),
            ),
            mt5_search_user: RateLimiter::new(60, Duration::from_secs(60)),
            alerts_user: RateLimiter::new(
                crate::price_alerts::WRITES_PER_MINUTE,
                Duration::from_secs(60),
            ),
            privacy_user: RateLimiter::new(5, Duration::from_secs(3600)),
            device_logs_user: RateLimiter::new(
                crate::device_logs::UPLOADS_PER_MINUTE,
                Duration::from_secs(60),
            ),
            lease_user: RateLimiter::new(
                crate::account_lease::CALLS_PER_MINUTE,
                Duration::from_secs(60),
            ),
            mcp_user: RateLimiter::new(
                crate::access_tokens::CALLS_PER_MINUTE,
                Duration::from_secs(60),
            ),
            token_changes_user: RateLimiter::new(
                crate::access_tokens::CHANGES_PER_HOUR,
                Duration::from_secs(3600),
            ),
            computer_pair_ip: RateLimiter::new(10, Duration::from_secs(600)),
            computer_poll_ip: RateLimiter::new(400, Duration::from_secs(600)),
            computer_ask_user: RateLimiter::new(240, Duration::from_secs(60)),
            partner_ip: RateLimiter::new(5, Duration::from_secs(3600)),
            partner_email: RateLimiter::new(3, Duration::from_secs(3600)),
            partner_confirm_ip: RateLimiter::new(20, Duration::from_secs(3600)),
        }
    }
}

pub struct Hub {
    pub cfg: Config,
    pub db: Mutex<Connection>,
    pub signer: TokenSigner,
    pub profile_key: [u8; 32],
    /// SHA-256 of the ingest token; None refuses all ingest.
    pub ingest_token: Option<Vec<u8>>,
    pub fanout: Fanout,
    pub pusher: Arc<dyn Pusher>,
    pub mailer: Arc<dyn crate::mail::Mailer>,
    /// The VAPID public key for apps, when Web Push is configured.
    pub vapid_public: Option<String>,
    /// Checks a Web Push endpoint against the allowlist.
    pub webpush_allowed: Box<dyn Fn(&str) -> bool + Send + Sync>,
    pub refs: References,
    /// Standalone public / commercial market-data quotes & tick broadcast channel,
    /// physically isolated from `refs` (which receives the owner's personal `gd-desk` ticks).
    pub public_refs: References,
    pub last_calls: Mutex<HashMap<i64, Draft>>,
    /// Each channel's trade setup as the desk runs it (take-profit plan,
    /// layers, offsets: everything but its mode), for phones adding the channel.
    pub channel_setups: Mutex<HashMap<i64, serde_json::Value>>,
    /// Disarms asked for from another of a member's apps.
    pub disarm_asks: crate::account_lease::DisarmAsks,
    pub limits: Limits,
    /// Which parts of the desk are up; see `ops`.
    pub ops: crate::ops::Ops,
    /// Which slow steps the owners have been told of; see `speed`.
    pub speed: crate::speed::Watch,
    /// For chart history from the desk (`/v1/market/bars`).
    pub http: reqwest::Client,
    /// TradingView snapshots being fetched; see `snapshot`.
    pub snapshots: snapshot::Snapshots,
    /// Brands, users and MT5 accounts copied to SurrealDB; off unless
    /// configured. See `surreal`.
    pub mirror: crate::surreal::Mirror,
    /// Order flow per instrument; empty unless `[orderflow]` turns a feed on.
    pub orderflow: crate::orderflow::OrderFlow,
    /// What listed companies earn (`[companies]`), kept half a day each.
    pub companies: crate::companies::Companies,
    /// The week's economic releases, fetched once here for everyone.
    pub news: Arc<talyon_core::calendar_feed::NewsFeed>,
    /// The price-alert backstop's memory between quotes; see `price_alerts`.
    pub alert_watch: crate::price_alerts::Watch,
    /// Whether order-flow alerts are paused for a stopped live feed.
    pub flow_pause: crate::price_alerts::FlowPause,
    /// `[orderflow] btc_users`, read at start: the only users served the
    /// Bitcoin order flow when not empty. See `orderflow::btc_allowed`.
    pub btc_users: std::sync::RwLock<Vec<i64>>,
    /// Short-lived idempotency cache for mobile refresh-token retries:
    /// SHA-256(old_refresh_token) -> (attempt_id, family, expires_ms, Tokens).
    /// Prevents a dropped 4G/Wi-Fi response or app kill mid-refresh from
    /// revoking the session while keeping reuse detection intact.
    pub refresh_retries: Mutex<HashMap<Vec<u8>, (String, String, i64, crate::api::auth::Tokens)>>,
    /// Sign in with Google, Facebook or X; see `social`.
    pub social: crate::social::Social,
    /// Zero-knowledge blind WebSocket-to-TCP relay manager for browser WASM mt5-native clients.
    /// Members' own computers that are connected; see `computers`.
    pub computers: crate::computers::Computers,
    /// MT5 brokers and their servers, looked up and kept.
    pub mt5_directory: crate::mt5_directory::Directory,
    pub native_tunnels: Arc<crate::native_tunnel::TunnelManager>,
    /// Short 30s cache for standalone public market bars (`/v1/public/market/bars`),
    /// completely decoupled from the owner's personal `gd-desk`.
    pub public_bars_cache: Mutex<HashMap<String, (i64, String)>>,
    /// OpenTelemetry OTLP/HTTP trace exporter (off unless OTEL_EXPORTER_OTLP_ENDPOINT is set).
    pub otel: talyon_otel::OtelExporter,
}

/// What the ingest answers. `outcome` uses the desk's words so the watcher's
/// log reads the same for both.
#[derive(Debug, Serialize, PartialEq)]
pub struct IngestResult {
    pub outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    pub delivered: usize,
    pub pushed: usize,
}

impl IngestResult {
    fn ignored(reason: &str) -> Self {
        Self {
            outcome: "ignored",
            reason: Some(reason.into()),
            event_id: None,
            kind: None,
            delivered: 0,
            pushed: 0,
        }
    }
}

impl Hub {
    pub fn now_ms(&self) -> i64 {
        db::now_ms()
    }

    /// Take one message from the watcher (or any ingester).
    pub async fn ingest(
        self: &Arc<Self>,
        msg: Inbound,
    ) -> Result<IngestResult, crate::storage::Error> {
        // The platform's own ids are never a channel anyone posts on: not
        // recorded, not stored, not sent.
        if msg.channel_id <= crate::ops::PLATFORM_IDS_FROM {
            return Ok(IngestResult::ignored("not a signal channel"));
        }
        if msg.text.len() > 16 * 1024 {
            return Ok(IngestResult::ignored("message too long"));
        }
        let received = self.now_ms();
        let text_hash = crate::auth::sha256(msg.text.as_bytes());
        let event_users = {
            let c = self.db.lock().unwrap();
            store::note_channel(&c, msg.channel_id, &msg.channel)?;
            // A forum topic is a channel of its own (see `topic_channel`);
            // the engines are handed the message as posted and find it too.
            // A removed group takes its topics with it: none is added.
            if store::channel_removed(&c, msg.channel_id)? {
                return Ok(IngestResult::ignored("channel removed"));
            }
            let posted = msg.clone();
            let msg = self.topic_channel(&c, msg)?;
            if store::channel_removed(&c, msg.channel_id)? {
                return Ok(IngestResult::ignored("channel removed"));
            }
            // The watcher replays after a restart; an edit that changes nothing
            // is Telegram noise.
            if let Some(prev) = store::last_event_for(&c, msg.channel_id, msg.message_id)? {
                if !msg.edited || prev == text_hash {
                    return Ok(IngestResult::ignored("already seen"));
                }
            }
            let Some(ch) = store::channel(&c, msg.channel_id)? else {
                return Ok(IngestResult::ignored("unknown channel"));
            };
            if !ch.enabled {
                return Ok(IngestResult::ignored("channel is not enabled on the hub"));
            }
            let mut event = {
                let mut last = self.last_calls.lock().unwrap();
                let cfg = ReaderConfig {
                    default_symbol: &ch.default_symbol,
                    dialect: &ch.dialect,
                };
                self.refs.fall_back_to(&self.public_refs, received);
                signal::read(&msg, &cfg, &self.refs, &mut last, received)
            };
            // The platform's name for the channel; each tenant may relabel it.
            if !ch.name.is_empty() {
                event.channel = ch.name.clone();
            }
            if msg.channel_id != posted.channel_id {
                event.parent_channel_id = Some(posted.channel_id);
            }
            let id = store::insert_event(
                &c,
                msg.channel_id,
                msg.message_id,
                msg.edited,
                &text_hash,
                event.kind.as_str(),
                "",
                received,
            )?;
            // The channel's post to here: the first leg of every signal's trip.
            // Over two minutes is a watcher catching up after a restart, which
            // the ops watch reports, not a slow step.
            if !msg.edited && msg.at_ms > 0 && received - msg.at_ms <= 120_000 {
                crate::speed::record(
                    &c,
                    0,
                    "hub",
                    crate::speed::Kind::ToHub,
                    "",
                    received - msg.at_ms,
                    received,
                )?;
            }
            event.id = id;
            let body = serde_json::to_string(&event).expect("event json");
            store::set_event_body(&c, id, &body)?;
            if event.kind == Kind::None {
                return Ok(IngestResult {
                    outcome: "ignored",
                    reason: Some("not a signal".into()),
                    event_id: Some(id),
                    kind: Some(Kind::None),
                    delivered: 0,
                    pushed: 0,
                });
            }
            // A first posting of a call is followed on live prices for the
            // channel's record; an edit is the same call again.
            if let (Kind::Call, Some(call), false) = (event.kind, &event.call, msg.edited) {
                if let Some(price) = self.refs.live(&call.symbol, received) {
                    if let Some(t) = crate::outcomes::Tracked::from_call(
                        id,
                        msg.channel_id,
                        call,
                        price,
                        received,
                    ) {
                        crate::outcomes::save(&c, &t)?;
                    }
                }
            }
            let users = entitle::users_for(&c, msg.channel_id)?;
            let (image_for, fetch) = self.attach_snapshot(&c, &event, &users)?;
            (
                event,
                users,
                store::labels(&c, msg.channel_id)?,
                image_for,
                fetch,
                posted,
            )
        };
        let (event, users, labels, image_for, fetch, posted) = event_users;
        self.fanout.trading.forward(&users, &posted);
        // The signal goes out first; its snapshot, if it must be fetched, follows.
        let (delivered, pushed) = self.distribute(&event, &users, &labels, &image_for)?;
        if let Some(snap) = fetch {
            self.spawn_snapshot_fetch(snap);
        }
        Ok(IngestResult {
            outcome: "queued",
            reason: None,
            event_id: Some(event.id),
            kind: Some(event.kind),
            delivered,
            pushed,
        })
    }

    /// The message moved onto its forum topic's channel (gd-core
    /// `signals::topics`), the topic recorded the first time it posts, off.
    /// General and posts outside any forum keep the channel's own id. An edit
    /// or a reply to a post the hub holds under the group's own id stays
    /// there, so a call from before topics were channels keeps its thread.
    fn topic_channel(
        &self,
        c: &crate::storage::Connection,
        mut msg: Inbound,
    ) -> Result<Inbound, crate::storage::Error> {
        let key = talyon_core::signals::topics::channel_key(msg.channel_id, msg.topic_id);
        if key == msg.channel_id {
            return Ok(msg);
        }
        let answers = msg.answers();
        let held = |id: i64| store::last_event_for(c, msg.channel_id, id).map(|e| e.is_some());
        if (msg.edited && held(msg.message_id)?) || answers.map(held).transpose()?.unwrap_or(false)
        {
            return Ok(msg);
        }
        store::note_topic_channel(c, key, msg.topic.as_deref(), &msg.channel)?;
        msg.channel_id = key;
        Ok(msg)
    }

    /// Stream an event to its connected users and push to the rest: one
    /// delivery per tenant, each carrying that tenant's name for the channel,
    /// and its snapshot image for the tenants in `image_for`.
    fn distribute(
        self: &Arc<Self>,
        event: &signal::SignalEvent,
        users: &[(i64, String)],
        labels: &HashMap<String, String>,
        image_for: &HashSet<String>,
    ) -> Result<(usize, usize), crate::storage::Error> {
        // Deliver ALL live WebSocket frames across every brand FIRST so no
        // connected trader ever waits behind offline push DB/HTTP work.
        let mut delivered = 0usize;
        let mut offline_batches = Vec::new();
        for (tenant, users) in by_tenant(users) {
            let mut ev = event.clone();
            ev.channel = crate::db::channel_name_for(
                tenant,
                labels.get(tenant).map(String::as_str).unwrap_or(""),
                &ev.channel,
            );
            if image_for.contains(tenant) {
                ev.image_url = Some(snapshot::image_path(ev.id));
            }
            let body: Arc<str> = Arc::from(serde_json::to_string(&ev).expect("event json"));
            let d = self
                .fanout
                .deliver(&users, crate::fanout::Frame::Event(ev.id, body));
            delivered += d.delivered.len();
            if !d.offline.is_empty() {
                offline_batches.push((d.offline, note_for(&ev, ev.kind.as_str())));
            }
        }
        let mut pushed = 0usize;
        for (offline, note) in offline_batches {
            pushed += self.push_offline(&offline, note)?;
        }
        Ok((delivered, pushed))
    }

    /// Link a signal to the TradingView snapshot it posts, when a brand that
    /// receives it has the switch on. Returns the brands whose members get
    /// the image with the signal (it is already held), and the snapshot to
    /// fetch now if nobody is fetching it yet.
    fn attach_snapshot(
        &self,
        c: &Connection,
        event: &signal::SignalEvent,
        users: &[(i64, String)],
    ) -> Result<(HashSet<String>, Option<SnapshotId>), crate::storage::Error> {
        let Some(snap) = snapshot::first_link(&event.text) else {
            return Ok((HashSet::new(), None));
        };
        let on = snapshot::brands_on(c)?;
        if !users.iter().any(|(_, t)| on.contains(t)) {
            return Ok((HashSet::new(), None));
        }
        match snapshot::cached(c, &snap)? {
            Some(snapshot::Cached::Ready) => {
                snapshot::link(c, event.id, &snap, true)?;
                Ok((on, None))
            }
            // Tried once and failed: one fetch per link.
            Some(snapshot::Cached::Failed) => Ok((HashSet::new(), None)),
            None => {
                snapshot::link(c, event.id, &snap, false)?;
                Ok((HashSet::new(), self.snapshots.claim(&snap).then_some(snap)))
            }
        }
    }

    /// Fetch a snapshot in the background; when it lands, every signal waiting
    /// on it gets its image as a `signal_image` frame, or a push for phones
    /// with no stream open.
    pub fn spawn_snapshot_fetch(self: &Arc<Self>, snap: SnapshotId) {
        let hub = self.clone();
        tokio::spawn(async move {
            let result = hub.snapshots.fetch(&snap).await;
            if let Err(e) = hub.snapshot_fetched(&snap, result) {
                tracing::warn!(snapshot = snap.as_str(), "snapshot not stored: {e}");
            }
        });
    }

    fn snapshot_fetched(
        self: &Arc<Self>,
        snap: &SnapshotId,
        result: Result<snapshot::Image, String>,
    ) -> Result<(), crate::storage::Error> {
        let now = self.now_ms();
        let updates = {
            let c = self.db.lock().unwrap();
            let saved = match &result {
                Ok(img) => snapshot::save_image(&c, snap, img, now),
                Err(e) => {
                    tracing::warn!(snapshot = snap.as_str(), "snapshot not fetched: {e}");
                    snapshot::save_failure(&c, snap, e, now)
                }
            };
            // Released under the database lock, so an ingest sees either the
            // fetch still running or its stored result.
            self.snapshots.release(snap);
            saved?;
            let waiting = snapshot::take_waiting(&c, snap)?;
            if result.is_err() {
                return Ok(());
            }
            let on = snapshot::brands_on(&c)?;
            let mut updates = Vec::new();
            for id in waiting {
                let Some(body) = store::event_body(&c, id)? else {
                    continue;
                };
                let Ok(event) = serde_json::from_str::<signal::SignalEvent>(&body) else {
                    continue;
                };
                let users: Vec<(i64, String)> = entitle::users_for(&c, event.channel_id)?
                    .into_iter()
                    .filter(|(_, t)| on.contains(t))
                    .collect();
                let labels = store::labels(&c, event.channel_id)?;
                updates.push((event, users, labels));
            }
            updates
        };
        for (event, users, labels) in updates {
            for (tenant, users) in by_tenant(&users) {
                let mut ev = event.clone();
                if let Some(label) = labels.get(tenant) {
                    ev.channel = label.clone();
                }
                let url = snapshot::image_path(ev.id);
                ev.image_url = Some(url.clone());
                let frame = serde_json::json!({
                    "type": "signal_image", "event_id": ev.id, "channel_id": ev.channel_id, "image_url": url,
                });
                let d = self.fanout.deliver(
                    &users,
                    crate::fanout::Frame::SignalImage(Arc::from(frame.to_string())),
                );
                self.push_offline(&d.offline, note_for(&ev, "signal_image"))?;
            }
        }
        Ok(())
    }

    /// Tell the platform's owners something about the desk's own health.
    pub fn post_status(self: &Arc<Self>, text: &str) -> Result<i64, crate::storage::Error> {
        use crate::ops::{STATUS_CHANNEL, STATUS_CHANNEL_NAME};
        let now = self.now_ms();
        let (event, users) = {
            let c = self.db.lock().unwrap();
            store::ensure_status_channel(&c)?;
            let hash = crate::auth::sha256(format!("{now}{text}").as_bytes());
            let id = store::insert_event(
                &c,
                STATUS_CHANNEL,
                now,
                false,
                &hash,
                Kind::Status.as_str(),
                "",
                now,
            )?;
            let event = signal::SignalEvent {
                frame: "signal".into(),
                id,
                kind: Kind::Status,
                channel_id: STATUS_CHANNEL,
                channel: STATUS_CHANNEL_NAME.into(),
                message_id: now,
                reply_to: None,
                edited: false,
                voice: false,
                at_ms: now,
                received_ms: now,
                text: text.into(),
                call: None,
                actions: Vec::new(),
                repeat: false,
                reference_price: None,
                image_url: None,
                topic_id: None,
                parent_channel_id: None,
                topic: None,
            };
            store::set_event_body(&c, id, &serde_json::to_string(&event).expect("event json"))?;
            (event, entitle::users_for(&c, STATUS_CHANNEL)?)
        };
        self.distribute(&event, &users, &HashMap::new(), &HashSet::new())?;
        Ok(event.id)
    }

    /// In `dual` mode, every `[database] drift_check_minutes`: compare SQLite
    /// and SurrealDB table by table (storage::migrate::verify, under the
    /// database lock, so both sides are read at the same moment). The log
    /// has every result; owners hear when the two start or stop agreeing.
    pub fn spawn_drift_check(self: &Arc<Self>) {
        let minutes = self.cfg.database.drift_check_minutes;
        if self.cfg.database.mode != "dual" || minutes == 0 {
            return;
        }
        let hub = self.clone();
        tokio::spawn(async move {
            let mut drifting = false;
            loop {
                tokio::time::sleep(Duration::from_secs(minutes * 60)).await;
                let h = hub.clone();
                // One table at a time under the lock, so requests wait at most one table's read.
                let checked = tokio::task::spawn_blocking(move || -> crate::storage::Result<_> {
                    let (tables, failed, unported) = {
                        let c = h.db.lock().unwrap();
                        let crate::storage::Backend::Dual(d) = &c.backend else {
                            return Err(crate::storage::Error::Backend("not in dual mode".into()));
                        };
                        let tables = crate::storage::schema::tables(&d.sqlite)
                            .map_err(crate::storage::sqlite::error)?;
                        (
                            tables,
                            d.drift
                                .failed_writes
                                .load(std::sync::atomic::Ordering::Relaxed),
                            d.drift.unported.load(std::sync::atomic::Ordering::Relaxed),
                        )
                    };
                    let mut report = crate::storage::migrate::Report::default();
                    for t in &tables {
                        let c = h.db.lock().unwrap();
                        let crate::storage::Backend::Dual(d) = &c.backend else {
                            unreachable!("the mode does not change while running")
                        };
                        report.checked.push(crate::storage::migrate::check_table(
                            &d.sqlite, &d.surreal, t, 3,
                        )?);
                    }
                    let c = h.db.lock().unwrap();
                    let crate::storage::Backend::Dual(d) = &c.backend else {
                        unreachable!("the mode does not change while running")
                    };
                    report.counters =
                        crate::storage::migrate::check_counters(&d.sqlite, &d.surreal, &tables)?;
                    Ok((report, failed, unported))
                })
                .await;
                let (report, failed, unported) = match checked {
                    Ok(Ok(r)) => r,
                    Ok(Err(e)) => {
                        tracing::warn!("drift check: {e}");
                        continue;
                    }
                    Err(e) => {
                        tracing::warn!("drift check: {e}");
                        continue;
                    }
                };
                let summary = crate::storage::migrate::summary(&report);
                if report.ok() {
                    tracing::info!(%summary, failed_writes = failed, unported, "drift check: SQLite and SurrealDB agree");
                } else {
                    tracing::warn!(%summary, failed_writes = failed, unported, "drift check: SQLite and SurrealDB differ");
                }
                if report.ok() == drifting {
                    drifting = !report.ok();
                    let text = if drifting {
                        let tables: Vec<String> =
                            report.drifted().iter().map(|c| c.table.clone()).collect();
                        format!(
                            "Database check: SurrealDB differs from SQLite in {} ({} failed writes). SQLite still answers; see the hub log.",
                            tables.join(", "),
                            failed
                        )
                    } else {
                        "Database check: SurrealDB and SQLite agree again.".to_string()
                    };
                    if let Err(e) = hub.post_status(&text) {
                        tracing::warn!("drift notice: {e}");
                    }
                }
            }
        });
    }

    /// Every 30 s: are the desk's services up? Owners hear of a change.
    pub fn spawn_ops_watch(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let now = hub.now_ms();
                let mut notices: Vec<String> =
                    hub.ops.review(now).into_iter().map(|n| n.text).collect();
                let slow = {
                    let c = hub.db.lock().unwrap();
                    hub.speed.review(&c, now)
                };
                match slow {
                    Ok(s) => notices.extend(s),
                    Err(e) => tracing::warn!("speed review: {e}"),
                }
                for text in notices {
                    tracing::warn!("{text}");
                    if let Err(e) = hub.post_status(&text) {
                        tracing::warn!("status not posted: {e}");
                    }
                }
            }
        });
    }

    /// Wake the phones of users with no stream open, and only those still
    /// signed in: a device is woken while the session that registered it
    /// lasts. Sends run in the background so the watcher's post returns at
    /// once; returns how many devices were tried.
    pub(crate) fn push_offline(
        self: &Arc<Self>,
        users: &[i64],
        note: PushNote,
    ) -> Result<usize, crate::storage::Error> {
        let devices = {
            let c = self.db.lock().unwrap();
            let now = self.now_ms();
            let mut all = Vec::new();
            for u in users {
                all.extend(store::live_devices_of(&c, *u, now)?);
            }
            all
        };
        if devices.is_empty() {
            return Ok(0);
        }
        let n = devices.len();
        let hub = self.clone();
        tokio::spawn(async move {
            let sends = devices.iter().map(|d| {
                crate::push::push_retrying(hub.pusher.as_ref(), d, &note, crate::push::RETRY_AFTER)
            });
            let results = futures::future::join_all(sends).await;
            for (d, r) in devices.iter().zip(results) {
                match r {
                    PushResult::Gone => {
                        let c = hub.db.lock().unwrap();
                        let _ = store::delete_device(&c, d.id);
                    }
                    PushResult::Failed(e) | PushResult::Transient(e) => {
                        tracing::warn!(device = d.id, kind = %d.kind, "push failed: {e}")
                    }
                    PushResult::Sent | PushResult::NotConfigured => {}
                }
            }
        });
        Ok(n)
    }

    /// Chart history from the desk's store: market data, the same for every
    /// account on the broker, and there in milliseconds where a phone's own
    /// session asks the broker a month at a time.
    pub async fn market_bars(&self, query: &str) -> Result<(u16, String), String> {
        let Some(base) = self.cfg.reference.desk_url.as_deref() else {
            return Err("no desk configured".into());
        };
        let token = self
            .cfg
            .reference
            .desk_token_file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(self.cfg.secret(f)).ok())
            .map(|t| t.trim().to_string())
            .unwrap_or_default();
        let mut req = self.http.get(format!(
            "{}/bars?{query}&stored=true",
            base.trim_end_matches('/')
        ));
        if !token.is_empty() {
            req = req.bearer_auth(token);
        }
        let resp = req.send().await.map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        Ok((status, resp.text().await.map_err(|e| e.to_string())?))
    }

    /// Move every followed call on the latest live prices.
    pub fn follow_calls(&self, now_ms: i64) {
        let c = self.db.lock().unwrap();
        let Ok(open) = crate::outcomes::following(&c) else {
            return;
        };
        for mut t in open {
            let Some(price) = self.refs.live(&t.symbol, now_ms) else {
                continue;
            };
            if t.step(price, now_ms) {
                if let Err(e) = crate::outcomes::save(&c, &t) {
                    tracing::warn!("call outcome not saved: {e}");
                }
            }
        }
    }

    /// The price-alert backstop on the hub's own prices: every alert whose
    /// market has a fresh price is checked, and a firing no device has told
    /// the member of is pushed to their phones.
    pub fn check_price_alerts(self: &Arc<Self>, now_ms: i64) {
        let prices = self.refs.live_all(now_ms);
        if prices.is_empty() {
            return;
        }
        let due = {
            let c = self.db.lock().unwrap();
            let _ = self.alert_watch.prune(&c);
            self.alert_watch.on_prices(&c, &prices, now_ms)
        };
        self.push_alerts(due);
    }

    /// One order-flow mark on Bitcoin against members' order-flow alerts.
    pub fn check_flow_alerts(self: &Arc<Self>, mark: &str, price: f64, qty: f64, at_ms: i64) {
        let now = self.now_ms();
        let due = {
            let c = self.db.lock().unwrap();
            let listed = self.btc_users();
            let on =
                |u: i64, t: &str| crate::orderflow::btc_allowed(&c, &listed, u, t).unwrap_or(false);
            self.alert_watch
                .on_mark(&c, mark, price, qty, at_ms, now, on)
        };
        self.push_alerts(due);
    }

    /// `[orderflow] btc_users` as it stands.
    pub fn btc_users(&self) -> Vec<i64> {
        self.btc_users.read().unwrap().clone()
    }

    /// Whether the live Bitcoin order flow behind order-flow alerts is running.
    pub fn alert_flow_live(&self, now_ms: i64) -> bool {
        self.orderflow
            .get("BTCUSD")
            .is_some_and(|f| f.is_live(now_ms))
    }

    /// Order-flow alerts follow the live feed: when it stops, each member
    /// with one is told once that they are paused; when it is back they run
    /// again with no notice.
    pub fn check_flow_pause(self: &Arc<Self>, live: bool) {
        match self.flow_pause.observe(live) {
            Some(crate::price_alerts::FlowChange::Paused) => {
                let users = {
                    let c = self.db.lock().unwrap();
                    let listed = self.btc_users();
                    let on = |u: i64, t: &str| {
                        crate::orderflow::btc_allowed(&c, &listed, u, t).unwrap_or(false)
                    };
                    crate::price_alerts::flow_alert_members(&c, on)
                };
                tracing::warn!("order flow: live feed stopped; order-flow alerts paused");
                match users {
                    Ok(users) if !users.is_empty() => {
                        if let Err(e) =
                            self.push_offline(&users, crate::price_alerts::flow_pause_note())
                        {
                            tracing::warn!("alert pause notice: {e}");
                        }
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!("alert pause notice: {e}"),
                }
            }
            Some(crate::price_alerts::FlowChange::Resumed) => {
                tracing::info!("order flow: live feed back; order-flow alerts resumed")
            }
            None => {}
        }
    }

    fn push_alerts(self: &Arc<Self>, due: crate::storage::Result<Vec<crate::price_alerts::Due>>) {
        match due {
            Ok(due) => {
                for d in due {
                    let (title, body) = d.rule.fire_text(&d.fire);
                    talyon_core::alert_rules::post_webhook(
                        &d.rule,
                        &title,
                        &body,
                        d.fire.price,
                        d.fire.at_ms,
                    );
                    if let Err(e) = self.push_offline(&[d.user_id], d.note()) {
                        tracing::warn!("price alert push: {e}");
                    }
                }
            }
            Err(e) => tracing::warn!("price alert backstop: {e}"),
        }
    }

    /// Live Bid/Ask quotes for public endpoints and Paper Practice.
    /// Reads exclusively from `public_refs` (Kraken/Coinbase WS, Commercial APIs, Yahoo fallback),
    /// only merging the owner's personal `gd-desk` (`refs`) when `allow_desk_public_fallback = true`.
    pub fn public_market_quotes(&self, now_ms: i64) -> HashMap<String, crate::signal::LiveQuote> {
        let mut live = self.public_refs.live_quotes(now_ms);
        if self.cfg.market_data.allow_desk_public_fallback {
            for (sym, q) in self.refs.live_quotes(now_ms) {
                live.insert(sym, q);
            }
        }
        live
    }

    /// Ask the AI desk about its markets just after every 15-minute candle closes, so its
    /// track record does not depend on who asked, or when.
    pub fn spawn_ai_sweep(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                let wait = crate::ai_record::until_next_sweep_ms(hub.now_ms());
                tokio::time::sleep(Duration::from_millis(wait)).await;
                crate::api::ai_desk::sweep(&hub, true).await;
            }
        });
    }

    /// Keep live Bid/Ask quotes streaming across ALL 15 core multi-asset markets
    /// (free built-in tick-by-tick WebSockets + public fallback + optional commercial feed)
    /// and run the 24/7 server-side Paper Practice SL/TP & PropGuard auto-executor.
    pub fn spawn_reference_poller(self: &Arc<Self>) {
        let ws_seen: Arc<std::sync::Mutex<HashMap<&'static str, i64>>> =
            Arc::new(std::sync::Mutex::new(HashMap::new()));

        // 1. Sub-second 24/7 Crypto live Bid/Ask WebSocket (Coinbase Exchange public ticker — free, no key).
        spawn_coinbase_tick_ws(self.clone(), ws_seen.clone());

        // 2. Sub-second 24/7 Spot Gold (PAXG/USD -> XAUUSD), FX Majors & Crypto WebSocket
        //    (Kraken WebSocket v2 public ticker — free, no key, zero Yahoo polling for live pairs).
        spawn_kraken_tick_ws(self.clone(), ws_seen.clone());

        // 3. 1-second broker tick poll (when gd-desk is configured) + 5-second concurrent public
        //    multi-asset fallback (Silver, Indices, Oil, Yen crosses) + 1-second Paper SL/TP executor.
        let desk_url = self.cfg.reference.desk_url.clone();
        let token = self
            .cfg
            .reference
            .desk_token_file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(self.cfg.secret(f)).ok())
            .map(|t| t.trim().to_string())
            .unwrap_or_default();
        let hub = self.clone();
        tokio::spawn(async move {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .expect("client");
            let base = desk_url.map(|u| u.trim_end_matches('/').to_string());
            let mut round = 0u64;
            loop {
                if let Some(ref base_url) = base {
                    // The channel setups change rarely: every five minutes.
                    if round % 300 == 0 {
                        let mut req = client.get(format!("{base_url}/settings"));
                        if !token.is_empty() {
                            req = req.bearer_auth(&token);
                        }
                        if let Ok(resp) = req.send().await {
                            if let Ok(v) = resp.json::<serde_json::Value>().await {
                                *hub.channel_setups.lock().unwrap() = setups(&v);
                            }
                        }
                    }
                    let mut req = client.get(format!("{base_url}/state"));
                    if !token.is_empty() {
                        req = req.bearer_auth(&token);
                    }
                    if let Ok(resp) = req.send().await.and_then(|r| r.error_for_status()) {
                        if let Ok(v) = resp.json::<serde_json::Value>().await {
                            hub.ops.desk_read(newest_price_ms(&v), hub.now_ms());
                            if let Some(quotes) = v.get("quotes").and_then(|q| q.as_object()) {
                                let now = hub.now_ms();
                                for (sym, q) in quotes {
                                    let (bid, ask) = (
                                        q["bid"].as_f64().unwrap_or(0.0),
                                        q["ask"].as_f64().unwrap_or(0.0),
                                    );
                                    if bid > 0.0 && ask > 0.0 {
                                        hub.refs.set_live_quote(
                                            sym,
                                            bid,
                                            ask,
                                            "live_broker_feed",
                                            quoted_ms(q, now),
                                        );
                                    }
                                }
                                if round % 5 == 0 {
                                    hub.follow_calls(now);
                                    hub.check_price_alerts(now);
                                }
                            }
                        }
                    }
                }
                // Refresh standalone public/commercial market-data quotes independently of gd-desk
                // (every 5s for free public fallback to avoid upstream 429s; every 2s for licensed
                // commercial providers like TraderMade or Twelve Data).
                let md_interval = if hub.cfg.market_data.provider.eq_ignore_ascii_case("public") {
                    5
                } else {
                    2
                };
                if round % md_interval == 0 {
                    refresh_public_paper_quotes(&client, &hub, &ws_seen).await;
                }
                // Server-side Paper Practice SL/TP & PropGuard Auto-Executor (24/7, 1s precision).
                {
                    let now = hub.now_ms();
                    let live_map = hub.public_market_quotes(now);
                    let c = hub.db.lock().unwrap();
                    let _ = crate::paper::evaluate_open_positions(&c, &live_map, now);
                    if let Err(e) = crate::ai_record::follow(&c, &live_map, now) {
                        tracing::warn!("AI calls not followed: {e}");
                    }
                }
                round += 1;
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
    }
}

/// Real-time millisecond Bid/Ask WebSocket ticker from Coinbase Exchange (free, zero API key)
/// for 24/7 live crypto ticks (`BTCUSD`, `ETHUSD`) pushed straight to `hub.refs` -> SSE clients.
fn spawn_coinbase_tick_ws(
    hub: Arc<Hub>,
    ws_seen: Arc<std::sync::Mutex<HashMap<&'static str, i64>>>,
) {
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    tokio::spawn(async move {
        let mut backoff = Duration::from_secs(2);
        loop {
            match tokio_tungstenite::connect_async("wss://ws-feed.exchange.coinbase.com").await {
                Ok((mut ws, _)) => {
                    backoff = Duration::from_secs(2);
                    let sub = serde_json::json!({
                        "type": "subscribe",
                        "product_ids": ["BTC-USD", "ETH-USD"],
                        "channels": ["ticker"],
                    });
                    if ws.send(Message::Text(sub.to_string())).await.is_err() {
                        tokio::time::sleep(backoff).await;
                        continue;
                    }
                    while let Some(msg) = ws.next().await {
                        let txt = match msg {
                            Ok(Message::Text(t)) => t,
                            Ok(Message::Close(_)) | Err(_) => break,
                            _ => continue,
                        };
                        let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else {
                            continue;
                        };
                        if v["type"].as_str() != Some("ticker") {
                            continue;
                        }
                        let sym: &'static str = match v["product_id"].as_str() {
                            Some("BTC-USD") => "BTCUSD",
                            Some("ETH-USD") => "ETHUSD",
                            _ => continue,
                        };
                        let bid = v["best_bid"]
                            .as_str()
                            .and_then(|s| s.parse::<f64>().ok())
                            .unwrap_or(0.0);
                        let ask = v["best_ask"]
                            .as_str()
                            .and_then(|s| s.parse::<f64>().ok())
                            .unwrap_or(0.0);
                        if !(bid > 0.0 && ask >= bid) {
                            continue;
                        }
                        let (b, a) = (bid, ask);
                        let now = hub.now_ms();
                        ws_seen.lock().unwrap().insert(sym, now);
                        hub.public_refs
                            .set_live_quote(sym, b, a, "public_market_feed", now);
                    }
                }
                Err(_) => {}
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(30));
        }
    });
}

/// Real-time millisecond Bid/Ask WebSocket v2 ticker from Kraken (free, zero API key, 24/7)
/// covering physical-gold-backed spot (`PAXG/USD` -> `XAUUSD`), major FX pairs (`EURUSD`,
/// `GBPUSD`, `USDJPY`, `AUDUSD`, `USDCAD`), and backup crypto (`BTCUSD`, `ETHUSD`).
/// Automatically skips abnormally wide/illiquid books (> 0.4% spread) so Yahoo spot fallback
/// handles thin off-hours FX books cleanly.
fn spawn_kraken_tick_ws(hub: Arc<Hub>, ws_seen: Arc<std::sync::Mutex<HashMap<&'static str, i64>>>) {
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    tokio::spawn(async move {
        let mut backoff = Duration::from_secs(2);
        loop {
            match tokio_tungstenite::connect_async("wss://ws.kraken.com/v2").await {
                Ok((mut ws, _)) => {
                    backoff = Duration::from_secs(2);
                    let sub = serde_json::json!({
                        "method": "subscribe",
                        "params": {
                            "channel": "ticker",
                            // Every best bid/ask change, not only trades: a quiet market still has a price.
                            "event_trigger": "bbo",
                            "symbol": [
                                "PAXG/USD",
                                "EUR/USD",
                                "GBP/USD",
                                "USD/JPY",
                                "AUD/USD",
                                "USD/CAD",
                                "BTC/USD",
                                "ETH/USD",
                            ],
                        },
                    });
                    if ws.send(Message::Text(sub.to_string())).await.is_err() {
                        tokio::time::sleep(backoff).await;
                        continue;
                    }
                    while let Some(msg) = ws.next().await {
                        let txt = match msg {
                            Ok(Message::Text(t)) => t,
                            Ok(Message::Close(_)) | Err(_) => break,
                            _ => continue,
                        };
                        let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else {
                            continue;
                        };
                        if v["channel"].as_str() != Some("ticker") {
                            continue;
                        }
                        let Some(items) = v["data"].as_array() else {
                            continue;
                        };
                        let now = hub.now_ms();
                        for item in items {
                            let sym: &'static str = match item["symbol"].as_str() {
                                Some("PAXG/USD") => "XAUUSD",
                                Some("EUR/USD") => "EURUSD",
                                Some("GBP/USD") => "GBPUSD",
                                Some("USD/JPY") => "USDJPY",
                                Some("AUD/USD") => "AUDUSD",
                                Some("USD/CAD") => "USDCAD",
                                Some("BTC/USD") => "BTCUSD",
                                Some("ETH/USD") => "ETHUSD",
                                _ => continue,
                            };
                            let bid = item["bid"].as_f64().unwrap_or(0.0);
                            let ask = item["ask"].as_f64().unwrap_or(0.0);
                            if !(bid.is_finite() && ask.is_finite() && bid > 0.0 && ask >= bid) {
                                continue;
                            }
                            // Guard against thin/illiquid off-hours order books (e.g. weekend USD/JPY)
                            if (ask - bid) / bid > 0.004 {
                                continue;
                            }
                            ws_seen.lock().unwrap().insert(sym, now);
                            hub.public_refs.set_live_quote(
                                sym,
                                bid,
                                ask,
                                "public_market_feed",
                                now,
                            );
                        }
                    }
                }
                Err(_) => {}
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(30));
        }
    });
}

/// Fetches standalone public or commercial market-data quotes across all 15 core
/// multi-asset markets without touching the owner's personal `gd-desk` broker session.
///
/// Provider priority (`[market_data]` in config):
/// 1. `"tradermade"` + `api_key_file`: commercial Spot Bid/Ask batch endpoint
/// 2. `"twelvedata"` + `api_key_file`: commercial multi-asset batch quote endpoint
/// 3. `"public"` (default): Coinbase WS + Kraken v2 WS (Gold, FX Majors, Crypto) + Yahoo Finance v8 spot fallback
async fn refresh_public_paper_quotes(
    client: &reqwest::Client,
    hub: &Hub,
    ws_seen: &Arc<std::sync::Mutex<HashMap<&'static str, i64>>>,
) {
    let now = hub.now_ms();
    let existing = hub.refs.live_quotes(now);
    let ws_snapshot = ws_seen.lock().unwrap().clone();
    let allow_desk = hub.cfg.market_data.allow_desk_public_fallback;
    let broker_fresh = |sym: &str| {
        allow_desk
            && existing
                .get(sym)
                .is_some_and(|q| q.source == "live_broker_feed" && now - q.at_ms < 60_000)
    };
    let ws_fresh = |sym: &str| {
        ws_snapshot
            .get(sym)
            .is_some_and(|&at_ms| now - at_ms < 25_000)
    };

    // 0. Optional licensed commercial market-data provider (TraderMade or Twelve Data)
    let api_key = hub
        .cfg
        .market_data
        .api_key_file
        .as_deref()
        .and_then(|f| std::fs::read_to_string(hub.cfg.secret(f)).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(key) = api_key {
        let provider = hub.cfg.market_data.provider.trim().to_ascii_lowercase();
        if provider == "tradermade" {
            const TM_PAIRS: &[(&str, &str)] = &[
                ("XAUUSD", "XAUUSD"),
                ("XAGUSD", "XAGUSD"),
                ("EURUSD", "EURUSD"),
                ("GBPUSD", "GBPUSD"),
                ("USDJPY", "USDJPY"),
                ("GBPJPY", "GBPJPY"),
                ("AUDUSD", "AUDUSD"),
                ("USDCAD", "USDCAD"),
                ("US30", "USA30"),
                ("NAS100", "USATEC"),
                ("SPX500", "USA500"),
                ("GER40", "GER30"),
                ("USOIL", "OIL"),
            ];
            let list = TM_PAIRS
                .iter()
                .map(|(_, t)| *t)
                .collect::<Vec<_>>()
                .join(",");
            let url = format!(
                "https://marketdata.tradermade.com/api/v1/live?currency={list}&api_key={key}"
            );
            if let Ok(resp) = client
                .get(&url)
                .header("User-Agent", "talyon-hub/1.0")
                .send()
                .await
            {
                if let Ok(v) = resp.json::<serde_json::Value>().await {
                    if let Some(quotes) = v["quotes"].as_array() {
                        let ts = hub.now_ms();
                        let mut any = false;
                        for (idx, q) in quotes.iter().enumerate() {
                            if let Some(&(sym, _)) = TM_PAIRS.get(idx) {
                                let bid = q["bid"].as_f64().unwrap_or(0.0);
                                let ask = q["ask"].as_f64().unwrap_or(0.0);
                                if bid.is_finite() && ask.is_finite() && bid > 0.0 && ask > 0.0 {
                                    hub.public_refs.set_live_quote(
                                        sym,
                                        bid,
                                        ask,
                                        "commercial_market_feed",
                                        ts,
                                    );
                                    any = true;
                                }
                            }
                        }
                        if any {
                            return;
                        }
                    }
                }
            }
        } else if provider == "twelvedata" {
            const TD_PAIRS: &[(&str, &str)] = &[
                ("XAUUSD", "XAU/USD"),
                ("XAGUSD", "XAG/USD"),
                ("EURUSD", "EUR/USD"),
                ("GBPUSD", "GBP/USD"),
                ("USDJPY", "USD/JPY"),
                ("GBPJPY", "GBP/JPY"),
                ("AUDUSD", "AUD/USD"),
                ("USDCAD", "USD/CAD"),
                ("US30", "DJI"),
                ("NAS100", "NDX"),
                ("SPX500", "SPX"),
                ("GER40", "GDAXI"),
                ("USOIL", "WTI/USD"),
            ];
            let list = TD_PAIRS
                .iter()
                .map(|(_, t)| *t)
                .collect::<Vec<_>>()
                .join(",");
            let url = format!("https://api.twelvedata.com/quote?symbol={list}&apikey={key}");
            if let Ok(resp) = client
                .get(&url)
                .header("User-Agent", "talyon-hub/1.0")
                .send()
                .await
            {
                if let Ok(v) = resp.json::<serde_json::Value>().await {
                    let ts = hub.now_ms();
                    let mut any = false;
                    for &(sym, ticker) in TD_PAIRS {
                        // A shut market has no price now.
                        if v[ticker]["is_market_open"].as_bool() != Some(true) {
                            continue;
                        }
                        if let Some(p) = v[ticker]["close"]
                            .as_str()
                            .and_then(|s| s.parse::<f64>().ok())
                        {
                            if p.is_finite() && p > 0.0 {
                                hub.public_refs.set_live_quote(
                                    sym,
                                    p,
                                    p,
                                    "commercial_last_price",
                                    ts,
                                );
                                any = true;
                            }
                        }
                    }
                    if any {
                        return;
                    }
                }
            }
        }
    }

    // 1. 24/7 Crypto spot fallback via Coinbase REST if WS is reconnecting
    for (sym, pair) in [("BTCUSD", "BTC-USD"), ("ETHUSD", "ETH-USD")] {
        if broker_fresh(sym) || ws_fresh(sym) {
            continue;
        }
        let url = format!("https://api.exchange.coinbase.com/products/{pair}/ticker");
        if let Ok(resp) = client
            .get(&url)
            .header("User-Agent", "talyon-hub/1.0")
            .send()
            .await
        {
            if let Ok(v) = resp.json::<serde_json::Value>().await {
                let side = |k: &str| v[k].as_str().and_then(|s| s.parse::<f64>().ok());
                if let (Some(bid), Some(ask)) = (side("bid"), side("ask")) {
                    if bid > 0.0 && ask >= bid {
                        hub.public_refs.set_live_quote(
                            sym,
                            bid,
                            ask,
                            "public_market_feed",
                            hub.now_ms(),
                        );
                    }
                }
            }
        }
    }

    // 2. Gold stays on the same spot market as its stream and candles. Yahoo only has the future
    //    (GC=F), tens of dollars away, so switching to it would print a false spike.
    if !broker_fresh("XAUUSD") && !ws_fresh("XAUUSD") {
        let url = "https://api.kraken.com/0/public/Ticker?pair=PAXGUSD";
        if let Ok(resp) = client
            .get(url)
            .header("User-Agent", "talyon-hub/1.0")
            .send()
            .await
        {
            if let Ok(v) = resp.json::<serde_json::Value>().await {
                if let Some((bid, ask)) = kraken_top(&v) {
                    hub.public_refs.set_live_quote(
                        "XAUUSD",
                        bid,
                        ask,
                        "public_market_feed",
                        hub.now_ms(),
                    );
                }
            }
        }
    }

    // 3. Silver, Forex, Indices & Oil concurrently via Yahoo Finance v8 live chart meta
    const YAHOO_MAP: &[(&str, &str)] = &[
        ("XAGUSD", "SI=F"),
        ("EURUSD", "EURUSD=X"),
        ("GBPUSD", "GBPUSD=X"),
        ("USDJPY", "JPY=X"),
        ("GBPJPY", "GBPJPY=X"),
        ("AUDUSD", "AUDUSD=X"),
        ("USDCAD", "CAD=X"),
        ("US30", "%5EDJI"),
        ("NAS100", "%5ENDX"),
        ("SPX500", "%5EGSPC"),
        ("GER40", "%5EGDAXI"),
        ("USOIL", "CL=F"),
    ];
    let futs = YAHOO_MAP
        .iter()
        .filter(|&&(sym, _)| !broker_fresh(sym) && !ws_fresh(sym))
        .map(|&(sym, ticker)| async move {
            let url = format!(
                "https://query1.finance.yahoo.com/v8/finance/chart/{ticker}?interval=1m&range=1d"
            );
            if let Ok(resp) = client
                .get(&url)
                .header("User-Agent", "Mozilla/5.0")
                .send()
                .await
            {
                if let Ok(v) = resp.json::<serde_json::Value>().await {
                    // A last price only, at the time it traded: a shut market's grows old and drops out.
                    if let Some((p, at_ms)) = yahoo_last(&v) {
                        hub.public_refs.set_live_quote(
                            sym,
                            p,
                            p,
                            "public_last_price",
                            at_ms.min(hub.now_ms()),
                        );
                    }
                }
            }
        });
    futures::future::join_all(futs).await;
}

/// Yahoo's last traded price and when it traded.
fn yahoo_last(v: &serde_json::Value) -> Option<(f64, i64)> {
    let meta = &v["chart"]["result"][0]["meta"];
    let (price, at) = (
        meta["regularMarketPrice"].as_f64()?,
        meta["regularMarketTime"].as_i64()?,
    );
    (price.is_finite() && price > 0.0 && at > 0).then_some((price, at * 1000))
}

/// Best bid and ask from Kraken's REST ticker; none when the book is empty or too wide to trust.
fn kraken_top(v: &serde_json::Value) -> Option<(f64, f64)> {
    let pair = v["result"].as_object()?.values().next()?;
    let side = |k: &str| pair[k][0].as_str()?.parse::<f64>().ok();
    let (bid, ask) = (side("b")?, side("a")?);
    (bid.is_finite() && ask.is_finite() && bid > 0.0 && ask >= bid && (ask - bid) / bid <= 0.004)
        .then_some((bid, ask))
}

/// Users grouped by their tenant.
fn by_tenant(users: &[(i64, String)]) -> HashMap<&str, Vec<i64>> {
    let mut out: HashMap<&str, Vec<i64>> = HashMap::new();
    for (u, t) in users {
        out.entry(t.as_str()).or_default().push(*u);
    }
    out
}

/// A push for one tenant's view of an event.
fn note_for(event: &signal::SignalEvent, kind: &str) -> PushNote {
    PushNote {
        event_id: event.id,
        channel_id: event.channel_id,
        kind: kind.into(),
        title: if event.channel.is_empty() {
            "Signal".into()
        } else {
            event.channel.clone()
        },
        body: event.summary(),
        image_url: event.image_url.clone(),
        alert: None,
    }
}

/// When the broker sent this price. The desk repeats its last one for as long as
/// its broker link is down, so the time it was read says nothing: gold stood at
/// 3603.54 as a live price for 15 hours from 22 Dec 2026. A quote with no time
/// (an older desk) counts as read now.
fn quoted_ms(quote: &serde_json::Value, now_ms: i64) -> i64 {
    quote["time_ms"]
        .as_i64()
        .filter(|t| *t > 0)
        .map_or(now_ms, |t| t.min(now_ms))
}

/// When the desk's Bitcoin price was quoted (it trades all week), else its
/// newest price of any symbol.
fn newest_price_ms(state: &serde_json::Value) -> Option<i64> {
    let quotes = state.get("quotes")?.as_object()?;
    let time = |q: &serde_json::Value| q["time_ms"].as_i64().filter(|t| *t > 0);
    quotes
        .get("BTCUSD")
        .and_then(time)
        .or_else(|| quotes.values().filter_map(time).max())
}

/// Each channel's setup from a desk's settings, keyed by channel id: the
/// channel's own keys but its id, name and mode, which are the phone's, and
/// the desk's entry experiments.
pub fn setups(settings: &serde_json::Value) -> HashMap<i64, serde_json::Value> {
    settings["signal_channels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let id = c["id"].as_i64()?;
            let mut setup = c.as_object()?.clone();
            // Entry experiments on the desk (an offset, our own ladder) stay on
            // the desk: a phone takes a channel's calls as posted.
            for k in [
                "id",
                "name",
                "mode",
                "entry_offset_pips",
                "offset_moves_stop",
                "layer_gap_pips",
            ] {
                setup.remove(k);
            }
            Some((id, serde_json::Value::Object(setup)))
        })
        .collect()
}

/// Stored events for one user, each carrying their tenant's name for its
/// channel. (event id, JSON)
pub fn events_for(
    c: &Connection,
    user: &store::User,
    since: i64,
    limit: usize,
) -> crate::storage::Result<Vec<(i64, String)>> {
    entitled_events(c, user, |channels| {
        store::events_since(c, since, channels, limit)
    })
}

/// A history page, newest first: the user's entitled events before `before`
/// (from the newest when None), of one channel when `channel` is given,
/// named as the user's brand names them.
pub fn history_for(
    c: &Connection,
    user: &store::User,
    before: Option<i64>,
    channel: Option<i64>,
    limit: usize,
) -> crate::storage::Result<Vec<(i64, String)>> {
    entitled_events(c, user, |channels| {
        let only: Vec<i64> = channels
            .iter()
            .copied()
            .filter(|id| channel.is_none_or(|want| *id == want))
            .collect();
        store::events_before(c, before, &only, limit)
    })
}

/// The one entitlement filter and brand relabel every event read goes through.
fn entitled_events(
    c: &Connection,
    user: &store::User,
    read: impl FnOnce(&[i64]) -> crate::storage::Result<Vec<(i64, i64, String)>>,
) -> crate::storage::Result<Vec<(i64, String)>> {
    let channels = entitle::channels_for(c, user.id)?;
    let names: HashMap<i64, String> = store::offers(c, &user.tenant_id)?
        .into_iter()
        .filter(|o| !o.label.is_empty())
        .map(|o| (o.channel_id, o.label))
        .collect();
    let rows = read(&channels)?;
    // A channel this brand has not named shows the neutral name, never the source's.
    let unnamed = (user.tenant_id != crate::db::PLATFORM_TENANT)
        .then(|| crate::db::UNNAMED_CHANNEL.to_string());
    // Snapshot images for whichever page was read: from its oldest event on.
    let images = match rows.iter().map(|(id, _, _)| *id).min() {
        Some(oldest)
            if store::tenant(c, &user.tenant_id)?.is_some_and(|t| t.tradingview_snapshots) =>
        {
            snapshot::ready_events_since(c, oldest - 1)?
        }
        _ => HashSet::new(),
    };
    Ok(rows
        .into_iter()
        .map(|(id, channel, body)| {
            let image = images.contains(&id).then(|| snapshot::image_path(id));
            (
                id,
                view(body, names.get(&channel).or(unnamed.as_ref()), image),
            )
        })
        .collect())
}

/// A stored event as one tenant sees it: its name for the channel, and the
/// snapshot image when the tenant shows them.
fn view(body: String, label: Option<&String>, image_url: Option<String>) -> String {
    if label.is_none() && image_url.is_none() {
        return body;
    }
    match serde_json::from_str::<serde_json::Value>(&body) {
        Ok(mut v) => {
            if let Some(label) = label {
                v["channel"] = serde_json::Value::String(label.clone());
            }
            if let Some(url) = image_url {
                v["image_url"] = serde_json::Value::String(url);
            }
            v.to_string()
        }
        Err(_) => body,
    }
}

#[cfg(test)]
mod setup_tests {
    use serde_json::json;

    #[test]
    fn a_last_price_keeps_its_own_time() {
        let meta = |m: serde_json::Value| {
            super::yahoo_last(&serde_json::json!({"chart": {"result": [{"meta": m}]}}))
        };
        assert_eq!(
            meta(serde_json::json!({"regularMarketPrice": 31.2, "regularMarketTime": 1764000000})),
            Some((31.2, 1_764_000_000_000))
        );
        assert_eq!(meta(serde_json::json!({"regularMarketPrice": 31.2})), None);
    }

    #[test]
    fn a_desk_price_its_broker_stopped_sending_is_not_live() {
        let now = 1_790_000_000_000;
        let refs = crate::signal::References::new(Default::default());
        let put = |q: serde_json::Value| {
            refs.set_live_quote(
                "XAUUSD",
                3603.0,
                3604.0,
                "live_broker_feed",
                super::quoted_ms(&q, now),
            )
        };
        put(json!({"time_ms": now - 15 * 3_600_000}));
        assert_eq!(refs.live("XAUUSD", now), None);
        put(json!({"time_ms": now - 2_000}));
        assert_eq!(refs.live("XAUUSD", now), Some(3603.5));
        put(json!({}));
        assert_eq!(refs.live("XAUUSD", now), Some(3603.5));
        // A broker clock running ahead cannot keep a price live for longer.
        assert_eq!(
            super::quoted_ms(&json!({"time_ms": now + 9_000_000}), now),
            now
        );
    }

    #[test]
    fn gold_falls_back_to_spot_and_refuses_a_broken_book() {
        let book = |b: &str, a: &str| serde_json::json!({"error": [], "result": {"PAXGUSD": {"a": [a, "1", "1.0"], "b": [b, "1", "1.0"]}}});
        assert_eq!(
            super::kraken_top(&book("3639.71", "3639.72")),
            Some((3639.71, 3639.72))
        );
        assert_eq!(super::kraken_top(&book("3600", "3700")), None, "too wide");
        assert_eq!(super::kraken_top(&book("3640", "3639")), None, "crossed");
        assert_eq!(
            super::kraken_top(&serde_json::json!({"error": ["EService:Unavailable"]})),
            None
        );
    }

    #[test]
    fn a_setup_is_the_desk_channel_without_its_mode() {
        let desk = json!({"signal_channels": [
            {"id": -1001, "name": "VIP", "mode": "auto", "max_layers": 3, "exit": {"ladder": true}},
            {"name": "no id"}
        ]});
        let s = super::setups(&desk);
        assert_eq!(s.len(), 1);
        assert_eq!(
            s[&-1001],
            json!({"max_layers": 3, "exit": {"ladder": true}})
        );
    }
}
