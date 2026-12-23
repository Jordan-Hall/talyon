//! The live stream: WebSocket first, Server-Sent Events as the fallback.
//!
//! On connect the stream sends a `hello` frame, then any entitled events
//! after the resume point (`?since=` or `Last-Event-ID`), then live events as
//! they arrive. A heartbeat every 25 s keeps Cloudflare (idle cut-off ~100 s)
//! and mobile NATs from dropping it. When the access token expires the stream
//! sends `reauth` and closes; the app refreshes and reconnects with its last
//! event id, so nothing is lost.
//!
//! Chart markup frames ([`Frame::Live`]) and snapshot image updates
//! ([`Frame::SignalImage`]) ride the same stream but are live only: no id, no
//! backlog, and they never move the resume point.
//!
//! Order flow is opt-in per connection (an `orderflow_subscribe` message on
//! the WebSocket, `?orderflow=` on SSE) and lossy: its frames come from a
//! separate broadcast channel, are served only after signals (`biased`), and
//! a stream that falls behind skips ahead with a `gap` frame instead of
//! being closed. See crate::orderflow.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State as AxState};
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use tokio::sync::mpsc;

use serde::Deserialize;

use super::me::Since;
use super::{ApiResult, Caller, State};
use crate::fanout::{Beat, Frame};
use crate::store;

const HEARTBEAT: Duration = Duration::from_secs(10);
/// The largest message a client may send on the stream (a subscribe request).
const MAX_CLIENT_TEXT: usize = 4096;
const BACKLOG: usize = 500;

fn resume_point(q: &Since, headers: &HeaderMap) -> Option<i64> {
    q.since.or_else(|| {
        headers
            .get("last-event-id")?
            .to_str()
            .ok()?
            .trim()
            .parse()
            .ok()
    })
}

/// Register for live frames, then read the backlog: registering first means
/// an event that lands in between is in one or the other (duplicates are
/// dropped by id), never in neither.
/// The stream belongs to the caller's session (refresh family): signing that
/// session out closes it at once.
fn open(
    hub: &State,
    user: &crate::store::User,
    family: &str,
    since: Option<i64>,
) -> ApiResult<(u64, mpsc::Receiver<Frame>, Vec<(i64, Arc<str>)>, i64, Beat)> {
    let (id, rx, beat) = hub.fanout.register_beat(user.id, family);
    let c = hub.db.lock().unwrap();
    let latest = store::latest_event_id(&c)?;
    let backlog = match since {
        Some(s) => crate::hub::events_for(&c, user, s, BACKLOG)?
            .into_iter()
            .map(|(id, b)| (id, Arc::from(b)))
            .collect(),
        None => Vec::new(),
    };
    Ok((id, rx, backlog, latest, beat))
}

struct Guard {
    hub: State,
    user: i64,
    id: u64,
    /// Touched when a write completes (SSE) or the app is heard from (WebSocket).
    beat: Beat,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.hub.fanout.unregister(self.user, self.id);
    }
}

pub async fn websocket(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<Since>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let (conn, rx, backlog, latest, beat) = open(
        &hub,
        &caller.user,
        &caller.claims.fam,
        resume_point(&q, &headers),
    )?;
    let guard = Guard {
        hub: hub.clone(),
        user: caller.user.id,
        id: conn,
        beat,
    };
    let expires_in = Duration::from_millis((caller.claims.exp_ms - hub.now_ms()).max(0) as u64);
    let user = caller.user;
    Ok(ws
        .on_upgrade(move |socket| run_ws(socket, guard, user, rx, backlog, latest, expires_in))
        .into_response())
}

/// What a client message on the stream asks for.
enum Ask {
    Subscribe(crate::orderflow::Request),
    Unsubscribe,
    Nothing,
}

fn ask(text: &str) -> Ask {
    if text.len() > MAX_CLIENT_TEXT {
        return Ask::Nothing;
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return Ask::Nothing;
    };
    match v.get("type").and_then(serde_json::Value::as_str) {
        Some("orderflow_subscribe") => crate::orderflow::Request::from_json(&v)
            .map(Ask::Subscribe)
            .unwrap_or(Ask::Nothing),
        Some("orderflow_unsubscribe") => Ask::Unsubscribe,
        _ => Ask::Nothing,
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_ws(
    mut socket: WebSocket,
    guard: Guard,
    user: store::User,
    mut rx: mpsc::Receiver<Frame>,
    backlog: Vec<(i64, Arc<str>)>,
    latest: i64,
    expires_in: Duration,
) {
    let hello =
        json!({"type": "hello", "latest_id": latest, "heartbeat_secs": HEARTBEAT.as_secs()})
            .to_string();
    if socket.send(Message::Text(hello)).await.is_err() {
        return;
    }
    let mut last = 0i64;
    for (id, body) in backlog {
        last = id;
        if socket.send(Message::Text(body.to_string())).await.is_err() {
            return;
        }
    }
    let mut beat = tokio::time::interval(HEARTBEAT);
    beat.tick().await;
    let expiry = tokio::time::sleep(expires_in);
    tokio::pin!(expiry);
    let mut flow: Option<crate::orderflow::Subscription> = None;
    loop {
        tokio::select! {
            // Signals first: order flow never holds them up.
            biased;
            frame = rx.recv() => match frame {
                Some(Frame::Event(id, body)) if id > last => {
                    last = id;
                    if socket.send(Message::Text(body.to_string())).await.is_err() { return; }
                }
                Some(Frame::Event(..)) => {}
                Some(Frame::Live(body) | Frame::SignalImage(body) | Frame::Notice(_, body)) => {
                    if socket.send(Message::Text(body.to_string())).await.is_err() { return; }
                }
                // Closed by the hub: signed out, user disabled, or fell too far behind.
                None => { let _ = socket.send(Message::Close(None)).await; return; }
            },
            _ = beat.tick() => {
                let ping = json!({"type": "ping", "last_id": last}).to_string();
                if socket.send(Message::Text(ping)).await.is_err() { return; }
                // A protocol ping too: the app's reply (a pong) proves the connection is alive.
                if socket.send(Message::Ping(Vec::new())).await.is_err() { return; }
            }
            _ = &mut expiry => {
                let _ = socket.send(Message::Text(json!({"type": "reauth"}).to_string())).await;
                let _ = socket.send(Message::Close(None)).await;
                return;
            }
            incoming = socket.recv() => match { if matches!(incoming, Some(Ok(_))) { guard.beat.touch(); } incoming } {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(Message::Text(t))) => match ask(&t) {
                    Ask::Subscribe(req) => {
                        flow = None;
                        match crate::orderflow::open(&guard.hub, &user, &req, guard.hub.now_ms()) {
                            Ok((sub, first)) => {
                                for f in first {
                                    if socket.send(Message::Text(f.to_string())).await.is_err() { return; }
                                }
                                flow = Some(sub);
                            }
                            Err(refusal) => { if socket.send(Message::Text(refusal)).await.is_err() { return; } }
                        }
                    }
                    Ask::Unsubscribe => flow = None,
                    Ask::Nothing => {}
                },
                // The app may send its own pings; nothing else is expected.
                Some(Ok(_)) => {}
            },
            f = crate::orderflow::next(&mut flow) => if let Some(f) = f {
                if socket.send(Message::Text(f.to_string())).await.is_err() { return; }
            },
        }
    }
}

/// Backlog frames in one compressed event: a few milliseconds of work.
const BACKLOG_BATCH: usize = 256;

/// `?orderflow=BTCUSD&venues=0,1,2&kinds=heat,dom&back_s=600` on SSE.
#[derive(Debug, Default, Deserialize)]
pub struct OrderflowQuery {
    orderflow: Option<String>,
    venues: Option<String>,
    kinds: Option<String>,
    back_s: Option<i64>,
    /// 1: the backlog may come as `orderflow_z` events (see
    /// [`crate::orderflow::deflated`]). An hour of it is megabytes of JSON.
    z: Option<u8>,
}

pub async fn sse(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<Since>,
    Query(of): Query<OrderflowQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (conn, mut rx, backlog, latest, beat) = open(
        &hub,
        &caller.user,
        &caller.claims.fam,
        resume_point(&q, &headers),
    )?;
    let flow_open = of.orderflow.as_deref().map(|sym| {
        let req = crate::orderflow::Request::from_query(
            sym,
            of.venues.as_deref(),
            of.kinds.as_deref(),
            of.back_s,
        );
        crate::orderflow::open(&hub, &caller.user, &req, hub.now_ms())
    });
    let guard = Guard {
        hub: hub.clone(),
        user: caller.user.id,
        id: conn,
        beat,
    };
    let expires_in = Duration::from_millis((caller.claims.exp_ms - hub.now_ms()).max(0) as u64);
    let stream = async_stream(move |tx| async move {
        let _guard = guard;
        let hello = Event::default()
            .event("hello")
            .data(json!({"type": "hello", "latest_id": latest}).to_string());
        if tx.send(hello).await.is_err() {
            return;
        }
        let mut last = 0i64;
        for (id, body) in backlog {
            last = id;
            if tx
                .send(
                    Event::default()
                        .id(id.to_string())
                        .event("signal")
                        .data(body.to_string()),
                )
                .await
                .is_err()
            {
                return;
            }
        }
        let mut flow = None;
        match flow_open {
            Some(Ok((sub, first))) if of.z == Some(1) => {
                for frames in first.chunks(BACKLOG_BATCH) {
                    let data = crate::orderflow::deflated(frames);
                    if tx
                        .send(Event::default().event("orderflow_z").data(data))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                flow = Some(sub);
            }
            Some(Ok((sub, first))) => {
                for f in first {
                    if tx
                        .send(Event::default().event("orderflow").data(f.to_string()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                flow = Some(sub);
            }
            Some(Err(refusal)) => {
                if tx
                    .send(Event::default().event("orderflow").data(refusal))
                    .await
                    .is_err()
                {
                    return;
                }
            }
            None => {}
        }
        let expiry = tokio::time::sleep(expires_in);
        tokio::pin!(expiry);
        let mut beat = tokio::time::interval(HEARTBEAT);
        beat.tick().await;
        let beat_guard = _guard.beat.clone();
        loop {
            tokio::select! {
                biased;
                frame = rx.recv() => match frame {
                    Some(Frame::Event(id, body)) if id > last => {
                        last = id;
                        if tx.send(Event::default().id(id.to_string()).event("signal").data(body.to_string())).await.is_err() { return; }
                    }
                    Some(Frame::Event(..)) => {}
                    // No id: Last-Event-ID stays the last signal's.
                    Some(Frame::Live(body)) => {
                        if tx.send(Event::default().event("chart").data(body.to_string())).await.is_err() { return; }
                    }
                    // An update to an event already sent (its snapshot image): no id either.
                    Some(Frame::SignalImage(body)) => {
                        if tx.send(Event::default().event("signal_image").data(body.to_string())).await.is_err() { return; }
                    }
                    // A notice (a live call about to start): no id either.
                    Some(Frame::Notice(name, body)) => {
                        if tx.send(Event::default().event(name).data(body.to_string())).await.is_err() { return; }
                    }
                    None => return,
                },
                _ = &mut expiry => {
                    let _ = tx.send(Event::default().event("reauth").data("{\"type\":\"reauth\"}")).await;
                    return;
                }
                _ = tx.closed() => return,
                // A write that completes shows the connection is being read; one
                // that never does (a full queue behind a dead socket) leaves it stale.
                _ = beat.tick() => {
                    if tx.send(Event::default().comment("ping")).await.is_err() { return; }
                    beat_guard.touch();
                }
                f = crate::orderflow::next(&mut flow) => if let Some(f) = f {
                    if tx.send(Event::default().event("orderflow").data(f.to_string())).await.is_err() { return; }
                },
            }
        }
    });
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(HEARTBEAT).text("ping"))
        .into_response())
}

/// A stream fed by a task, ending when the task does.
fn async_stream<F, Fut>(
    f: F,
) -> impl futures::Stream<Item = Result<Event, std::convert::Infallible>>
where
    F: FnOnce(mpsc::Sender<Event>) -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(f(tx));
    tokio_stream::StreamExt::map(tokio_stream::wrappers::ReceiverStream::new(rx), Ok)
}
