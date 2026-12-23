//! The three public crypto feeds (Bitcoin, and the coins in
//! `talyon_orderflow::crypto::COINS`): sockets, reconnects, snapshots, resyncs.
//! Each coin has its own sockets, engine task and flow.
//!
//! One task per venue owns its socket and sends raw text, stamped with the
//! time it arrived, to one engine task. The engine task owns the readers and
//! the engine, so the order of messages is the order they were received.
//! When the engine finds a gap it asks the venue's task to resync: the
//! update-id venue fetches a fresh REST snapshot (at most one per 10 s); the
//! others reconnect, which brings a fresh snapshot with the subscription.
//!
//! Text queued for the engine is bounded. If the engine ever falls that far
//! behind, the venue's text is dropped and its book is reset, rather than
//! letting memory grow.
//!
//! Internal names only: logs say which feed; users see "Exchange N".
use std::sync::Arc;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use talyon_orderflow::crypto::{self, Coin};
use talyon_orderflow::venues::BtcFeeds;
use talyon_orderflow::{BookMsg, Normalized, VenueId};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use super::{Flow, Limits};
use crate::hub::Hub;

const QUEUE: usize = 20_000;
const SILENCE: Duration = Duration::from_secs(30);
const SNAPSHOT_GAP: Duration = Duration::from_secs(10);

#[derive(Debug)]
enum FeedMsg {
    /// A new connection: the venue's book must start again.
    Connected(usize),
    Text(usize, String, i64),
    /// A REST snapshot for the update-id venue.
    Snapshot(String, i64),
}

#[derive(Debug, Clone)]
struct Venue {
    name: &'static str,
    /// Which coin, for logs.
    coin: &'static str,
    url: String,
    subscribe: Vec<String>,
    /// The update-id venue's REST snapshot; empty for the others.
    snapshot_url: String,
}

/// Internal feed names, numbered as the engine numbers the venues.
const NAMES: [&str; 3] = ["coinbase", "kraken", "binance"];

fn venues(c: &Coin) -> [Venue; 3] {
    [
        Venue {
            name: NAMES[0],
            coin: c.unit,
            url: "wss://advanced-trade-ws.coinbase.com".into(),
            subscribe: c.coinbase_subscribe(),
            snapshot_url: String::new(),
        },
        Venue {
            name: NAMES[1],
            coin: c.unit,
            url: "wss://ws.kraken.com/v2".into(),
            subscribe: c.kraken_subscribe(),
            snapshot_url: String::new(),
        },
        Venue {
            name: NAMES[2],
            coin: c.unit,
            // Binance.US: Binance.com refuses the server's address ("restricted location", 14 Nov 2026).
            url: c.binance_url(),
            subscribe: Vec::new(),
            snapshot_url: c.binance_snapshot_url(),
        },
    ]
}

/// Start crypto order flow when `[orderflow] btc = true`: Bitcoin and every
/// other coin in `crypto::COINS`. Bitcoin keeps `keep_mb` of history; each
/// other coin half of it. Members' order-flow alerts follow Bitcoin only.
pub fn spawn(hub: &Arc<Hub>) {
    if !hub.cfg.orderflow.btc {
        return;
    }
    let keep_ms = hub.cfg.orderflow.keep_minutes.max(5) * 60_000;
    let mb = hub.cfg.orderflow.keep_mb.max(8);
    for coin in crypto::COINS {
        let btc = coin == crypto::BTC;
        let limits = Limits {
            bytes: if btc { mb } else { (mb / 2).max(8) } * 1024 * 1024,
            keep_ms,
        };
        let flow = Flow::new(coin.three_venues(coin.sym), limits);
        hub.orderflow.add(flow.clone());
        let (tx, rx) = mpsc::channel::<FeedMsg>(QUEUE);
        let mut resyncs = Vec::new();
        for (i, v) in venues(&coin).into_iter().enumerate() {
            let (rtx, rrx) = mpsc::channel::<()>(4);
            resyncs.push(rtx);
            tokio::spawn(venue_task(i, v, tx.clone(), rrx, hub.http.clone()));
        }
        if btc {
            tokio::spawn(alert_task(hub.clone(), flow.clone()));
            tokio::spawn(pause_task(hub.clone(), flow.clone()));
        }
        tokio::spawn(engine_task(coin, flow, rx, resyncs));
        tracing::info!(coin = coin.unit, "order flow: crypto feeds started");
    }
}

/// Large trades, sweeps and icebergs on Bitcoin, for members' order-flow
/// price alerts (`crate::price_alerts`). Marks come per venue; one event
/// seen on three venues is one notification, because a claim within the
/// dedupe window of another never notifies.
async fn alert_task(hub: Arc<Hub>, flow: Arc<Flow>) {
    let mut rx = flow.subscribe();
    let price_scale = 10f64.powi(flow.cfg.price_decimals as i32);
    let qty_scale = 10f64.powi(flow.cfg.qty_decimals as i32);
    loop {
        match rx.recv().await {
            Ok(item) => {
                if let talyon_orderflow::engine::Output::Mark(m) = &item.out {
                    hub.check_flow_alerts(
                        m.kind.code(),
                        m.price as f64 / price_scale,
                        m.qty as f64 / qty_scale,
                        m.at_ms,
                    );
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        }
    }
}

/// Order-flow alerts pause while the live feed is stopped and resume by
/// themselves; members hear once per pause (`Hub::check_flow_pause`).
async fn pause_task(hub: Arc<Hub>, flow: Arc<Flow>) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
    loop {
        tick.tick().await;
        hub.check_flow_pause(flow.is_live(hub.now_ms()));
    }
}

/// Start each brand's licensed gold feed (`[[orderflow.gold]]`). The vendor
/// token is read from the secrets directory and kept in memory only.
pub fn spawn_gold(hub: &Arc<Hub>) {
    let limits = Limits {
        bytes: hub.cfg.orderflow.keep_mb.max(8) * 1024 * 1024,
        keep_ms: hub.cfg.orderflow.keep_minutes.max(5) * 60_000,
    };
    for g in &hub.cfg.orderflow.gold {
        if g.provider != "dxfeed" {
            tracing::warn!(tenant = %g.tenant, provider = %g.provider, "order flow: gold provider not available on the hub (only dxfeed)");
            continue;
        }
        if !matches!(g.symbol.as_str(), "GC" | "MGC") || !g.url.starts_with("wss://") {
            tracing::warn!(tenant = %g.tenant, "order flow: gold feed needs symbol GC or MGC and a wss:// url");
            continue;
        }
        let token = match std::fs::read_to_string(hub.cfg.secret(&g.key_file)) {
            Ok(t) => t.trim().to_string(),
            Err(_) => {
                tracing::warn!(tenant = %g.tenant, "order flow: gold key file missing; feed not started");
                continue;
            }
        };
        let mut cfg = talyon_orderflow::engine::comex_gold(&g.symbol);
        // Members ask for gold by the chart's name.
        cfg.symbol = "XAUUSD".into();
        let flow = Flow::new(cfg, limits);
        hub.orderflow.add_for(&g.tenant, flow.clone());
        tokio::spawn(gold_task(
            flow,
            g.symbol.clone(),
            g.url.clone(),
            token,
            g.tenant.clone(),
        ));
        tracing::info!(tenant = %g.tenant, "order flow: brand gold feed started");
    }
}

async fn gold_task(flow: Arc<Flow>, root: String, url: String, token: String, tenant: String) {
    use talyon_orderflow::dxlink::{self, DxLinkReader, Notice};
    let mut reader = DxLinkReader::new(VenueId(0), flow.cfg.price_decimals);
    let mut backoff = Duration::from_secs(1);
    let source = "glbx";
    loop {
        let contract = talyon_orderflow::roll::front(crate::db::now_ms());
        let symbol = contract.dxlink(&root);
        match tokio_tungstenite::connect_async(url.as_str()).await {
            Ok((mut ws, _)) => {
                let _ = flow.push(VenueId(0), reader.reset(), crate::db::now_ms());
                let mut ok = true;
                for m in dxlink::handshake(Some(&token), &symbol, source) {
                    if ws.send(Message::Text(m)).await.is_err() {
                        ok = false;
                        break;
                    }
                }
                let mut tick = tokio::time::interval(Duration::from_millis(250));
                let mut keep = tokio::time::interval(Duration::from_secs(20));
                let mut msgs = Vec::new();
                while ok {
                    let gaps = tokio::select! {
                        m = tokio::time::timeout(Duration::from_secs(90), ws.next()) => match m {
                            Ok(Some(Ok(Message::Text(t)))) => {
                                let at = crate::db::now_ms();
                                msgs.clear();
                                match reader.read(&t, at, &mut msgs) {
                                    Ok(Some(Notice::Unauthorized)) => { tracing::warn!(%tenant, "order flow: gold token refused"); ok = false; }
                                    Ok(Some(Notice::Error(e))) => tracing::warn!(%tenant, %e, "order flow: gold feed error"),
                                    Ok(_) => {}
                                    Err(e) => tracing::warn!(%tenant, %e, "order flow: unreadable gold message"),
                                }
                                let mut g = Vec::new();
                                for n in msgs.drain(..) { g.extend(flow.push(VenueId(0), n, at)); }
                                g
                            }
                            Ok(Some(Ok(Message::Ping(p)))) => { let _ = ws.send(Message::Pong(p)).await; Vec::new() }
                            Ok(Some(Ok(_))) => Vec::new(),
                            _ => { ok = false; Vec::new() }
                        },
                        _ = tick.tick() => {
                            if crate::db::now_ms() >= contract.roll_ms { ok = false; }
                            flow.advance(crate::db::now_ms())
                        }
                        _ = keep.tick() => { if ws.send(Message::Text(dxlink::keepalive())).await.is_err() { ok = false; } Vec::new() }
                    };
                    if !gaps.is_empty() {
                        // Ask for the book again.
                        for m in [
                            dxlink::subscription("remove", &symbol, source),
                            dxlink::subscription("add", &symbol, source),
                        ] {
                            if ws.send(Message::Text(m)).await.is_err() {
                                ok = false;
                            }
                        }
                    }
                }
                backoff = Duration::from_secs(1);
            }
            Err(e) => tracing::warn!(%tenant, %e, "order flow: gold connect failed"),
        }
        let _ = flow.push(VenueId(0), reader.reset(), crate::db::now_ms());
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

async fn engine_task(
    coin: Coin,
    flow: Arc<Flow>,
    mut rx: mpsc::Receiver<FeedMsg>,
    resyncs: Vec<mpsc::Sender<()>>,
) {
    let mut feeds = BtcFeeds::for_coin(&coin);
    let mut msgs = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut bad = 0u64;
    loop {
        let gaps = tokio::select! {
            m = rx.recv() => match m {
                None => return,
                Some(FeedMsg::Connected(i)) => {
                    if i == 0 { feeds.sequenced.reset_connection(); }
                    // The old book is void; the new connection brings (or fetches)
                    // its own snapshot, so this "gap" needs no resync.
                    let _ = flow.push(VenueId(i as u8), Normalized::Book(BookMsg::Reset), crate::db::now_ms());
                    Vec::new()
                }
                Some(FeedMsg::Text(i, text, at)) => read(&flow, &mut feeds, &mut msgs, NAMES[i], &text, at, &mut bad),
                Some(FeedMsg::Snapshot(text, at)) => read(&flow, &mut feeds, &mut msgs, "binance_rest", &text, at, &mut bad),
            },
            _ = tick.tick() => flow.advance(crate::db::now_ms()),
        };
        for (venue, gap) in gaps {
            tracing::warn!(
                coin = coin.unit,
                venue = NAMES.get(venue.0 as usize).copied().unwrap_or("?"),
                ?gap,
                "order flow: book gap, resyncing"
            );
            if let Some(r) = resyncs.get(venue.0 as usize) {
                let _ = r.try_send(());
            }
        }
    }
}

fn read(
    flow: &Flow,
    feeds: &mut BtcFeeds,
    msgs: &mut Vec<Normalized>,
    source: &str,
    text: &str,
    at: i64,
    bad: &mut u64,
) -> Vec<(VenueId, talyon_orderflow::book::Gap)> {
    msgs.clear();
    let venue = match feeds.read(source, text, at, msgs) {
        Ok(Some(v)) => v,
        Ok(None) => return Vec::new(),
        Err(e) => {
            *bad += 1;
            if bad.is_power_of_two() {
                tracing::warn!(source, ?e, count = *bad, "order flow: unreadable message");
            }
            return Vec::new();
        }
    };
    let mut gaps = Vec::new();
    for n in msgs.drain(..) {
        gaps.extend(flow.push(venue, n, at));
    }
    gaps
}

async fn venue_task(
    i: usize,
    v: Venue,
    tx: mpsc::Sender<FeedMsg>,
    mut resync: mpsc::Receiver<()>,
    http: reqwest::Client,
) {
    let mut backoff = Duration::from_secs(1);
    let mut last_snapshot: Option<tokio::time::Instant> = None;
    loop {
        match tokio_tungstenite::connect_async(v.url.as_str()).await {
            Ok((mut ws, _)) => {
                tracing::info!(feed = v.name, coin = v.coin, "order flow: connected");
                if tx.send(FeedMsg::Connected(i)).await.is_err() {
                    return;
                }
                let mut ok = true;
                for s in &v.subscribe {
                    if ws.send(Message::Text(s.clone())).await.is_err() {
                        ok = false;
                        break;
                    }
                }
                // The update-id venue's snapshot comes over REST, a moment after the diffs start.
                let mut want_snapshot = v.subscribe.is_empty();
                let started = tokio::time::Instant::now();
                while ok {
                    tokio::select! {
                        m = tokio::time::timeout(SILENCE, ws.next()) => match m {
                            Ok(Some(Ok(Message::Text(t)))) => {
                                let at = crate::db::now_ms();
                                if tx.try_send(FeedMsg::Text(i, t, at)).is_err() {
                                    tracing::warn!(feed = v.name, coin = v.coin, "order flow: engine behind, resetting this feed");
                                    ok = false;
                                }
                            }
                            Ok(Some(Ok(Message::Ping(p)))) => { let _ = ws.send(Message::Pong(p)).await; }
                            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) | Err(_) => ok = false,
                            Ok(Some(Ok(_))) => {}
                        },
                        r = resync.recv() => match r {
                            None => return,
                            Some(()) if v.subscribe.is_empty() => want_snapshot = true,
                            Some(()) => ok = false,
                        },
                    }
                    if want_snapshot
                        && started.elapsed() > Duration::from_millis(800)
                        && last_snapshot.is_none_or(|t| t.elapsed() > SNAPSHOT_GAP)
                    {
                        want_snapshot = false;
                        last_snapshot = Some(tokio::time::Instant::now());
                        match http
                            .get(v.snapshot_url.as_str())
                            .send()
                            .await
                            .and_then(|r| r.error_for_status())
                        {
                            Ok(r) => match r.text().await {
                                Ok(body) => {
                                    if tx
                                        .send(FeedMsg::Snapshot(body, crate::db::now_ms()))
                                        .await
                                        .is_err()
                                    {
                                        return;
                                    }
                                }
                                Err(e) => {
                                    tracing::warn!(feed = v.name, %e, "order flow: snapshot body");
                                    want_snapshot = true;
                                }
                            },
                            Err(e) => {
                                tracing::warn!(feed = v.name, %e, "order flow: snapshot");
                                want_snapshot = true;
                            }
                        }
                    }
                }
                tracing::info!(feed = v.name, coin = v.coin, "order flow: disconnected");
                backoff = Duration::from_secs(1);
            }
            Err(e) => {
                tracing::warn!(feed = v.name, coin = v.coin, %e, "order flow: connect failed")
            }
        }
        tokio::time::sleep(backoff + Duration::from_millis(rand::random::<u64>() % 1000)).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}
