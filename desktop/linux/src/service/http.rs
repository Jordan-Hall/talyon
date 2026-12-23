//! One small way to ask over HTTP, for the hub, the public prices and the
//! engine on this computer.

use reqwest::blocking::{Client, Response};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::sync::LazyLock;
use std::time::Duration;

use crate::core::hub::{error_text, HubError};
use crate::core::markets::SseReader;
use crate::core::orders::Answer;

fn client(seconds: u64, loopback: bool) -> Client {
    // The limit is on each read, so a stream lasts for as long as it speaks.
    let b = Client::builder()
        .timeout(Duration::from_secs(seconds))
        .connect_timeout(Duration::from_secs(10))
        .user_agent("TalyonDesktop/1.0");
    let b = if loopback { b.no_proxy() } else { b };
    b.build().expect("the TLS library is part of this program")
}

static WEB: LazyLock<Client> = LazyLock::new(|| client(30, false));
static WEB_STREAM: LazyLock<Client> = LazyLock::new(|| client(90, false));
// Loopback only, never through a proxy.
static ENGINE: LazyLock<Client> = LazyLock::new(|| client(75, true));
static ENGINE_STATE: LazyLock<Client> = LazyLock::new(|| client(8, true));
static ENGINE_SLOW: LazyLock<Client> = LazyLock::new(|| client(360, true));

pub enum To {
    Web,
    Engine,
    State,
    /// Testing a strategy over months of candles, or asking an AI.
    Slow,
}

fn send(
    to: &To,
    method: &str,
    url: &str,
    token: Option<&str>,
    brand: Option<&str>,
    body: Option<&Value>,
) -> Result<Response, String> {
    let client: &Client = match to {
        To::Web => &WEB,
        To::Engine => &ENGINE,
        To::State => &ENGINE_STATE,
        To::Slow => &ENGINE_SLOW,
    };
    let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
    let mut r = client.request(method, url);
    if let Some(t) = token {
        r = r.bearer_auth(t);
    }
    // Staff of the platform may act for another brand.
    if let Some(b) = brand {
        r = r.header("X-Tenant", b);
    }
    if let Some(b) = body {
        r = r.json(b);
    }
    // The address can hold what was typed, so it is left out of the message.
    r.send().map_err(|e| e.without_url().to_string())
}

pub fn ask(
    to: To,
    method: &str,
    url: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> Result<Answer, String> {
    ask_as(to, method, url, token, None, body)
}

fn ask_as(
    to: To,
    method: &str,
    url: &str,
    token: Option<&str>,
    brand: Option<&str>,
    body: Option<&Value>,
) -> Result<Answer, String> {
    let r = send(&to, method, url, token, brand, body)?;
    let status = r.status().as_u16();
    let body = r.text().map_err(|e| e.without_url().to_string())?;
    Ok(Answer { status, body })
}

/// The hub's answer, or why not in its own words.
pub fn hub(
    base: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> Result<Value, HubError> {
    hub_as(base, method, path, token, None, body)
}

/// The same for another brand, when one is given.
pub fn hub_as(
    base: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    brand: Option<&str>,
    body: Option<&Value>,
) -> Result<Value, HubError> {
    let a = ask_as(
        To::Web,
        method,
        &format!("{base}{path}"),
        token,
        brand,
        body,
    )
    .map_err(|_| HubError::new(0, "could not reach the server"))?;
    if !a.ok() {
        return Err(HubError::new(a.status, error_text(&a.body, a.status)));
    }
    if a.body.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&a.body).map_err(|_| HubError::unreadable())
}

pub fn bytes(
    base: &str,
    path: &str,
    token: &str,
    brand: Option<&str>,
) -> Result<Vec<u8>, HubError> {
    if !path.starts_with('/') {
        return Err(HubError::new(0, "the picture could not be read"));
    }
    let r = send(
        &To::Web,
        "GET",
        &format!("{base}{path}"),
        Some(token),
        brand,
        None,
    )
    .map_err(|_| HubError::new(0, "could not reach the server"))?;
    let status = r.status().as_u16();
    if !r.status().is_success() {
        return Err(HubError::new(
            status,
            error_text(&r.text().unwrap_or_default(), status),
        ));
    }
    r.bytes()
        .map(|b| b.to_vec())
        .map_err(|_| HubError::unreadable())
}

pub fn send_bytes(
    base: &str,
    method: reqwest::Method,
    path: &str,
    token: &str,
    brand: Option<&str>,
    bytes: Vec<u8>,
    kind: &str,
) -> Result<Value, HubError> {
    let mut r = WEB
        .request(method, format!("{base}{path}"))
        .bearer_auth(token);
    if let Some(b) = brand {
        r = r.header("X-Tenant", b);
    }
    let r = r
        .header("content-type", kind)
        .body(bytes)
        .send()
        .map_err(|_| HubError::new(0, "could not reach the server"))?;
    let status = r.status().as_u16();
    let text = r
        .text()
        .map_err(|_| HubError::new(0, "could not reach the server"))?;
    if !(200..300).contains(&status) {
        return Err(HubError::new(status, error_text(&text, status)));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|_| HubError::unreadable())
}

/// Follows a stream of events until it ends, fails, or `each` says to stop.
pub fn follow(
    url: &str,
    token: Option<&str>,
    loopback: bool,
    mut each: impl FnMut(&str, &str) -> bool,
) -> Result<(), String> {
    let client: &Client = if loopback { &ENGINE_SLOW } else { &WEB_STREAM };
    let mut r = client.get(url).header("accept", "text/event-stream");
    if let Some(t) = token {
        r = r.bearer_auth(t);
    }
    let r = r
        .send()
        .and_then(Response::error_for_status)
        .map_err(|e| e.without_url().to_string())?;
    let mut events = SseReader::default();
    for line in BufReader::new(r).lines() {
        let line = line.map_err(|e| e.to_string())?;
        if let Some((name, data)) = events.push(&line) {
            if !each(&name, &data) {
                return Ok(());
            }
        }
    }
    Ok(())
}
