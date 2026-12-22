//! Zero-knowledge blind WebSocket-to-TCP byte relay for client-side browser WASM
//! (`mt5-native`) broker connections.
//!
//! Security model:
//! - The browser's `mt5_native` WASM performs the entire MT5 cryptographic handshake,
//!   Diffie-Hellman / AES session encryption, login, and HMAC-SHA256 trade signing
//!   end-to-end inside the client browser.
//! - `gd-hub` NEVER sees the user's MT5 password, session key, trade key, or plaintext
//!   orders — it only pipes opaque encrypted binary frames between the authenticated
//!   browser WebSocket and a validated public broker TCP endpoint.
//! - DNS is resolved and validated ONCE when issuing the single-use 60s tunnel ticket,
//!   and the WebSocket connects directly to the pinned `SocketAddr` (preventing DNS
//!   rebinding and SSRF to loopback/RFC1918/link-local/metadata addresses).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State as AxState};
use axum::response::IntoResponse;
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::api::{ApiError, ApiResult, Caller, State};

const TICKET_TTL: Duration = Duration::from_secs(60);
/// Short, because a login tries the next access point when one does not answer.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const IDLE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const MAX_TUNNELS_PER_USER: usize = 4;
/// One login may try each of a server's access points in turn, a ticket each.
pub const TICKETS_PER_MINUTE: u32 = 24;
const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024 + 9;

#[derive(Clone)]
struct PendingTicket {
    user_id: i64,
    addr: SocketAddr,
    expires: Instant,
}

#[derive(Default)]
pub struct TunnelManager {
    tickets: Mutex<HashMap<String, PendingTicket>>,
    active_by_user: Mutex<HashMap<i64, usize>>,
}

struct ActiveGuard {
    mgr: Arc<TunnelManager>,
    user_id: i64,
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        let mut map = self.mgr.active_by_user.lock().unwrap();
        if let Some(count) = map.get_mut(&self.user_id) {
            if *count <= 1 {
                map.remove(&self.user_id);
            } else {
                *count -= 1;
            }
        }
    }
}

impl TunnelManager {
    pub fn issue(&self, user_id: i64, addr: SocketAddr) -> String {
        let now = Instant::now();
        let mut map = self.tickets.lock().unwrap();
        map.retain(|_, v| v.expires > now);
        let token = uuid::Uuid::new_v4().simple().to_string();
        map.insert(
            token.clone(),
            PendingTicket {
                user_id,
                addr,
                expires: now + TICKET_TTL,
            },
        );
        token
    }

    fn redeem(self: &Arc<Self>, token: &str) -> Option<(SocketAddr, ActiveGuard)> {
        let now = Instant::now();
        let ticket = {
            let mut map = self.tickets.lock().unwrap();
            map.retain(|_, v| v.expires > now);
            map.remove(token)?
        };
        if ticket.expires <= now {
            return None;
        }
        let mut active = self.active_by_user.lock().unwrap();
        let count = active.entry(ticket.user_id).or_insert(0);
        if *count >= MAX_TUNNELS_PER_USER {
            return None;
        }
        *count += 1;
        Some((
            ticket.addr,
            ActiveGuard {
                mgr: self.clone(),
                user_id: ticket.user_id,
            },
        ))
    }
}

/// Strictly permit only globally routable unicast IPs (no loopback, RFC1918,
/// link-local/cloud metadata 169.254.169.254, CGNAT, multicast, or reserved ranges).
pub fn is_public_broker_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    if ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || ip.is_unspecified()
    {
        return false;
    }
    // 100.64.0.0/10 CGNAT, 198.18.0.0/15 benchmark, 192.0.0.0/24 IETF, 240.0.0.0/4 reserved
    if a == 0
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240
    {
        return false;
    }
    true
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    let seg0 = ip.segments()[0];
    // fc00::/7 unique local, fe80::/10 link local, fec0::/10 site local, 2001:db8::/32 docs
    if (seg0 & 0xfe00) == 0xfc00
        || (seg0 & 0xffc0) == 0xfe80
        || (seg0 & 0xffc0) == 0xfec0
        || (seg0 == 0x2001 && ip.segments()[1] == 0x0db8)
    {
        return false;
    }
    true
}

pub fn valid_broker_host(host: &str) -> bool {
    let h = host.trim();
    !h.is_empty()
        && h.len() <= 253
        && !h.eq_ignore_ascii_case("localhost")
        && !h.ends_with(".local")
        && !h.ends_with(".internal")
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
}

pub fn valid_broker_port(port: u16) -> bool {
    port == 443 || port == 444 || (700..=799).contains(&port) || port >= 1024
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketReq {
    pub host: String,
    pub port: u16,
}

/// `POST /v1/trading/tunnel-ticket`: validate a public MT5 broker host:port and
/// issue a single-use 60-second ticket for the blind encrypted WebSocket relay.
pub async fn create_ticket(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<TicketReq>,
) -> ApiResult<Json<Value>> {
    if !hub.limits.tunnel_user.allow(&caller.user.id.to_string()) {
        return Err(ApiError::too_many());
    }
    let host = req.host.trim();
    if !valid_broker_host(host) || !valid_broker_port(req.port) {
        return Err(ApiError::bad(
            "Provide a valid public broker host and port (443, 444, 700-799, or 1024-65535).",
        ));
    }
    let resolved: Vec<SocketAddr> = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host, req.port)),
    )
    .await
    .map_err(|_| ApiError::bad("Broker host DNS lookup timed out."))?
    .map_err(|_| ApiError::bad("Broker host could not be resolved."))?
    .collect();

    let Some(addr) = resolved.into_iter().find(|a| is_public_broker_ip(a.ip())) else {
        return Err(ApiError::bad(
            "Broker host did not resolve to a permitted public IP address.",
        ));
    };

    let ticket = hub.native_tunnels.issue(caller.user.id, addr);
    Ok(Json(json!({
        "ticket": ticket,
        "path": format!("/v1/trading/native-tunnel?ticket={ticket}"),
        "ttl_seconds": TICKET_TTL.as_secs(),
    })))
}

#[derive(Deserialize)]
pub struct TunnelQuery {
    pub ticket: String,
}

/// `GET /v1/trading/native-tunnel?ticket=...`: blind encrypted binary WebSocket-to-TCP pipe.
pub async fn tunnel_ws(
    AxState(hub): AxState<State>,
    Query(q): Query<TunnelQuery>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    let Some((addr, guard)) = hub.native_tunnels.redeem(q.ticket.trim()) else {
        return (
            axum::http::StatusCode::UNAUTHORIZED,
            "Invalid, expired, or over-limit tunnel ticket.",
        )
            .into_response();
    };
    ws.max_message_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| run_pipe(socket, addr, guard))
}

async fn run_pipe(socket: WebSocket, addr: SocketAddr, _guard: ActiveGuard) {
    let Ok(Ok(stream)) = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await
    else {
        let mut s = socket;
        let _ = s.send(Message::Close(None)).await;
        return;
    };
    let _ = stream.set_nodelay(true);
    let (mut tcp_r, mut tcp_w) = stream.into_split();
    let (mut ws_tx, mut ws_rx) = socket.split();

    let tcp_to_ws = async {
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            match tokio::time::timeout(IDLE_TIMEOUT, tcp_r.read(&mut buf)).await {
                Ok(Ok(0)) | Err(_) => break,
                Ok(Ok(n)) => {
                    if ws_tx
                        .send(Message::Binary(buf[..n].to_vec()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Ok(Err(_)) => break,
            }
        }
        let _ = ws_tx.send(Message::Close(None)).await;
    };

    let ws_to_tcp = async {
        loop {
            match tokio::time::timeout(IDLE_TIMEOUT, ws_rx.next()).await {
                Ok(Some(Ok(Message::Binary(bytes)))) => {
                    if bytes.len() > MAX_FRAME_BYTES {
                        break;
                    }
                    if tcp_w.write_all(&bytes).await.is_err() {
                        break;
                    }
                }
                Ok(Some(Ok(Message::Ping(_)))) | Ok(Some(Ok(Message::Pong(_)))) => continue,
                Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) | Err(_) => break,
                Ok(Some(Ok(Message::Text(_)))) => break,
            }
        }
        let _ = tcp_w.shutdown().await;
    };

    tokio::select! {
        _ = tcp_to_ws => {}
        _ = ws_to_tcp => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_private_loopback_metadata_and_accepts_public_ips() {
        assert!(!is_public_broker_ip("127.0.0.1".parse().unwrap()));
        assert!(!is_public_broker_ip("10.0.0.5".parse().unwrap()));
        assert!(!is_public_broker_ip("172.16.0.1".parse().unwrap()));
        assert!(!is_public_broker_ip("192.168.1.10".parse().unwrap()));
        assert!(!is_public_broker_ip("169.254.169.254".parse().unwrap()));
        assert!(!is_public_broker_ip("100.64.0.1".parse().unwrap()));
        assert!(!is_public_broker_ip("::1".parse().unwrap()));
        assert!(!is_public_broker_ip("fe80::1".parse().unwrap()));
        assert!(!is_public_broker_ip("fc00::1".parse().unwrap()));
        assert!(is_public_broker_ip("1.1.1.1".parse().unwrap()));
        assert!(is_public_broker_ip("8.8.8.8".parse().unwrap()));
        assert!(is_public_broker_ip("2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn ticket_is_single_use_and_respects_user_cap() {
        let mgr = Arc::new(TunnelManager::default());
        let addr: SocketAddr = "1.1.1.1:443".parse().unwrap();
        let t = mgr.issue(7, addr);
        let (a, g1) = mgr.redeem(&t).unwrap();
        assert_eq!(a, addr);
        // Single-use: second redeem fails
        assert!(mgr.redeem(&t).is_none());
        let mut guards = vec![g1];
        for _ in 1..MAX_TUNNELS_PER_USER {
            let tk = mgr.issue(7, addr);
            guards.push(mgr.redeem(&tk).unwrap().1);
        }
        // Over limit fails
        let extra = mgr.issue(7, addr);
        assert!(mgr.redeem(&extra).is_none());
        drop(guards);
        let after = mgr.issue(7, addr);
        assert!(mgr.redeem(&after).is_some());
    }

    #[test]
    fn valid_broker_port_allows_mt5_and_blocks_system_ports() {
        for p in [443, 444, 700, 701, 705, 736, 745, 1024, 1950, 4430, 65535] {
            assert!(valid_broker_port(p), "port {p} should be allowed");
        }
        for p in [0, 22, 25, 53, 80, 110, 143, 445, 587, 699, 800, 993, 1023] {
            assert!(!valid_broker_port(p), "port {p} should be blocked");
        }
    }
}
