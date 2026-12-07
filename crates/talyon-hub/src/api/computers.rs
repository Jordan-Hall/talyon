//! `/v1/me/computers`: pair a computer, ask it, remove it. Pairing needs the
//! member's password. See `crate::computers`.

use std::net::SocketAddr;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, State as AxState};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, Caller, State, client_ip};
use crate::access_tokens::{self as tokens, Holder};
use crate::computers::{self, Poll, SCOPE};
use crate::store;

const BEAT: std::time::Duration = std::time::Duration::from_secs(25);

fn label(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

#[derive(Deserialize)]
pub struct Start {
    name: String,
    #[serde(default)]
    os: String,
}

pub async fn pair_start(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<Start>,
) -> ApiResult<Json<Value>> {
    if !hub
        .limits
        .computer_pair_ip
        .allow(&client_ip(&hub, &headers, peer))
    {
        return Err(ApiError::too_many());
    }
    let name = label(&req.name, 60);
    let name = if name.is_empty() {
        "Computer".to_string()
    } else {
        name
    };
    let (code, secret) = hub
        .computers
        .start(&name, &label(&req.os, 20), hub.now_ms())
        .ok_or_else(ApiError::too_many)?;
    Ok(Json(
        json!({"code": code, "secret": secret, "expires_in": computers::PAIR_MS / 1000}),
    ))
}

#[derive(Deserialize)]
pub struct Wait {
    secret: String,
}

pub async fn pair_poll(
    AxState(hub): AxState<State>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<Wait>,
) -> ApiResult<Json<Value>> {
    if !hub
        .limits
        .computer_poll_ip
        .allow(&client_ip(&hub, &headers, peer))
    {
        return Err(ApiError::too_many());
    }
    Ok(Json(match hub.computers.poll(&req.secret, hub.now_ms()) {
        Poll::Waiting => json!({"status": "waiting"}),
        Poll::Gone => json!({"status": "expired"}),
        Poll::Done(token) => json!({"status": "paired", "token": token}),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Code {
    code: String,
}

const NO_CODE: &str = "that code is wrong or has run out; get a new one on the computer";

/// Which computer is asking, for the member to check before they say yes.
pub async fn pair_look(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<Code>,
) -> ApiResult<Json<Value>> {
    super::journal::limit(&hub.limits.token_changes_user, &caller, "pairing attempts")?;
    let (name, os) = hub
        .computers
        .look(&req.code, hub.now_ms())
        .ok_or_else(|| ApiError::bad(NO_CODE))?;
    Ok(Json(json!({"name": name, "os": os})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approve {
    code: String,
    password: String,
}

pub async fn pair_approve(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<Approve>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    super::journal::limit(&hub.limits.token_changes_user, &caller, "pairing attempts")?;
    let (name, _) = hub
        .computers
        .look(&req.code, hub.now_ms())
        .ok_or_else(|| ApiError::bad(NO_CODE))?;
    super::security::confirm_password(&hub, &caller.user, req.password).await?;
    let c = hub.db.lock().unwrap();
    // As for any token: a session that ended while the password was checked may not leave one behind.
    let still = store::user_by_id(&c, caller.user.id)?
        .is_some_and(|u| u.active() && u.password_hash == caller.user.password_hash)
        && store::family_live(&c, &caller.claims.fam)?;
    if !still {
        return Err(ApiError::unauthorized());
    }
    let (token, id) =
        tokens::create_computer(&c, &caller.user, &name, hub.now_ms())?.map_err(ApiError::bad)?;
    if !hub.computers.approve(&req.code, token, hub.now_ms()) {
        tokens::delete(&c, caller.user.id, id)?;
        return Err(ApiError::bad(NO_CODE));
    }
    store::audit(
        &c,
        &caller.user.tenant_id,
        Some(caller.user.id),
        "computer.pair",
        &format!("access_token:{id}"),
        json!({"name": name}),
    )?;
    Ok((StatusCode::CREATED, Json(json!({"id": id, "name": name}))))
}

pub async fn list(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let mine = {
        let c = hub.db.lock().unwrap();
        tokens::list(&c, caller.user.id, hub.now_ms())?
    };
    let computers: Vec<Value> = mine.iter().filter(|t| t.scopes.iter().any(|s| s == SCOPE)).map(|t| {
        let hello = hub.computers.hello(t.id);
        json!({
            "id": t.id, "name": t.name, "paired_ms": t.created_ms, "expires_ms": t.expires_ms, "online": hello.is_some(),
            "tools": hello.map(|h| h["tools"].clone()).unwrap_or_else(|| json!([])),
        })
    }).collect();
    Ok(Json(json!({"computers": computers})))
}

pub async fn remove(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    super::journal::limit(&hub.limits.token_changes_user, &caller, "pairing attempts")?;
    let c = hub.db.lock().unwrap();
    let mine = tokens::list(&c, caller.user.id, hub.now_ms())?;
    if !mine
        .iter()
        .any(|t| t.id == id && t.scopes.iter().any(|s| s == SCOPE))
        || !tokens::delete(&c, caller.user.id, id)?
    {
        return Err(ApiError::not_found());
    }
    hub.computers.drop_token(id);
    store::audit(
        &c,
        &caller.user.tenant_id,
        Some(caller.user.id),
        "computer.remove",
        &format!("access_token:{id}"),
        json!({}),
    )?;
    Ok(Json(json!({"deleted": id})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    op: String,
    #[serde(default)]
    args: Value,
}

pub async fn ask(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    super::journal::limit(
        &hub.limits.computer_ask_user,
        &caller,
        "requests to your computer",
    )?;
    if body.len() > computers::MAX_BYTES {
        return Err(ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            "that message is too long".into(),
        ));
    }
    let req: Ask =
        serde_json::from_slice(&body).map_err(|_| ApiError::bad("expected op and args"))?;
    if !computers::OPS.contains(&req.op.as_str()) {
        return Err(ApiError::bad("unknown op"));
    }
    let mine = {
        let c = hub.db.lock().unwrap();
        tokens::list(&c, caller.user.id, hub.now_ms())?
    };
    if !mine
        .iter()
        .any(|t| t.id == id && t.scopes.iter().any(|s| s == SCOPE))
    {
        return Err(ApiError::not_found());
    }
    match hub.computers.ask(id, &req.op, &req.args).await {
        Ok(v) if v["error"].is_string() => Err(ApiError::bad(label(
            v["error"].as_str().unwrap_or_default(),
            600,
        ))),
        Ok(v) => Ok(Json(v["ok"].clone())),
        Err(why) => Err(ApiError(StatusCode::SERVICE_UNAVAILABLE, why.into())),
    }
}

pub async fn websocket(
    AxState(hub): AxState<State>,
    Extension(holder): Extension<Holder>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    // Only the app on the computer connects here, never a web page.
    if !holder.may(SCOPE) || headers.contains_key("origin") {
        return Err(ApiError::forbid("this is for paired computers"));
    }
    let presented = super::bearer(&headers).unwrap_or_default().to_string();
    Ok(ws
        .max_message_size(computers::MAX_BYTES)
        .max_frame_size(computers::MAX_BYTES)
        .on_upgrade(move |socket| run(socket, hub, holder.token.id, presented))
        .into_response())
}

async fn run(mut socket: WebSocket, hub: State, token: i64, presented: String) {
    let (conn, mut rx) = hub.computers.connect(token);
    let mut beat = tokio::time::interval(BEAT);
    beat.tick().await;
    let mut heard = std::time::Instant::now();
    loop {
        tokio::select! {
            out = rx.recv() => match out {
                Some(text) => if socket.send(Message::Text(text)).await.is_err() { break },
                // Removed, or the same computer connected again.
                None => { let _ = socket.send(Message::Close(None)).await; break }
            },
            _ = beat.tick() => {
                let live = {
                    let c = hub.db.lock().unwrap();
                    matches!(tokens::holder(&c, &presented, hub.now_ms()), Ok(Some(h)) if h.may(SCOPE))
                };
                if !live || heard.elapsed() > BEAT * 3 || socket.send(Message::Ping(Vec::new())).await.is_err() { break }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(t))) => { heard = std::time::Instant::now(); hub.computers.heard(token, conn, &t) }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => heard = std::time::Instant::now(),
            },
        }
    }
    hub.computers.disconnect(token, conn);
}
