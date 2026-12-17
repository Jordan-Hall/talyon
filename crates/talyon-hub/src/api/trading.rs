use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State as AxState};
use axum::http::{Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use futures::StreamExt;
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use talyon_core::host::{self, HostConfig};
use talyon_core::settings::TransportConfig;
use tokio::sync::watch;

use super::{ApiError, ApiResult, Caller, State};
use crate::{
    auth, profiles, store,
    trading::{self, Mode, Session, Status},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connect {
    account_id: i64,
    password: String,
    #[serde(default)]
    transport: Mode,
}

fn owned(hub: &State, caller: &Caller, id: i64) -> ApiResult<store::Account> {
    let db = hub.db.lock().unwrap();
    store::account_in(&db, &caller.user.tenant_id, id)?
        .filter(|a| a.user_id == caller.user.id)
        .ok_or_else(ApiError::not_found)
}

pub async fn connect(
    AxState(hub): AxState<State>,
    caller: Caller,
    body: Bytes,
) -> ApiResult<Json<Status>> {
    if !hub.cfg.allow_server_trading {
        return Err(ApiError::bad(
            "Server-side broker login is disabled. Connect and trade directly from your browser, phone, or desktop app.",
        ));
    }
    if !hub.limits.trading_user.allow(&caller.user.id.to_string()) {
        return Err(ApiError::too_many());
    }
    let req: Connect = serde_json::from_slice(&body)
        .map_err(|_| ApiError::bad("expected account_id, password and optional transport"))?;
    if req.password.is_empty() || req.password.len() > 256 {
        return Err(ApiError::bad(
            "a broker password is required (at most 256 bytes)",
        ));
    }
    let account = owned(&hub, &caller, req.account_id)?;
    // Serialization spans connect/identity verification, so concurrent logins cannot
    // start two writers for one login before either is registered.
    let _connecting = hub.fanout.trading.connecting.lock().await;
    if let Some(existing) = hub.fanout.trading.get(caller.user.id, &caller.claims.fam) {
        if !live(&hub, &existing) {
            hub.fanout
                .trading
                .disconnect_family(existing.user, &existing.family);
        } else if existing.account == req.account_id && existing.mode == req.transport {
            *existing.touched.lock().unwrap() = Instant::now();
            return Ok(Json(existing.status()));
        } else {
            return Err(ApiError::conflict(
                "disconnect the current trading account before connecting another",
            ));
        }
    }
    if hub.fanout.trading.busy(account.login, &account.server) {
        return Err(ApiError::conflict(
            "this broker account already has a connected web trading session",
        ));
    }
    let tenant_key = auth::sha256(account.tenant_id.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let broker_key = auth::sha256(
        format!("{}@{}", account.login, account.server.to_ascii_lowercase()).as_bytes(),
    )
    .iter()
    .map(|b| format!("{b:02x}"))
    .collect::<String>();
    let dir = hub
        .cfg
        .data_dir
        .join("trading")
        .join(tenant_key)
        .join(account.user_id.to_string())
        .join(account.id.to_string())
        .join(broker_key);
    std::fs::create_dir_all(&dir).map_err(|_| {
        ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "trading storage unavailable".into(),
        )
    })?;
    let transport = match req.transport {
        Mode::Webterm => TransportConfig::WebTerm {
            login: account.login as u64,
            password: req.password,
            server: account.server.clone(),
        },
        Mode::Native => {
            let (template, specific) = {
                let db = hub.db.lock().unwrap();
                let platform = store::platform_tenant(&db)?.id;
                let mut found = None;
                for (tenant, server) in [
                    (&account.tenant_id, account.server.as_str()),
                    (&account.tenant_id, profiles::ANY_SERVER),
                    (&platform, account.server.as_str()),
                    (&platform, profiles::ANY_SERVER),
                ] {
                    if let Some((nonce, ciphertext)) = store::get_profile(&db, tenant, server)? {
                        let template =
                            profiles::open(&hub.profile_key, tenant, server, &nonce, &ciphertext)
                                .map_err(|_| ApiError::bad("native broker profile unavailable"))?;
                        found = Some((template, server != profiles::ANY_SERVER));
                        break;
                    }
                }
                found.ok_or_else(|| {
                    ApiError::bad("native trading is not configured for this broker")
                })?
            };
            let address = if specific {
                template.address.clone()
            } else {
                tokio::time::timeout(Duration::from_secs(15), profiles::discover(&account.server))
                    .await
                    .ok()
                    .flatten()
                    .ok_or_else(|| ApiError::bad("native broker address unavailable"))?
            };
            let profile_path = dir.join("native-profile.json");
            let profile = template.bundle(&address, account.login, &account.server, &account.mode)
                ["profile"]
                .clone();
            std::fs::write(
                &profile_path,
                serde_json::to_vec(&profile)
                    .map_err(|_| ApiError::bad("native broker profile unavailable"))?,
            )
            .map_err(|_| ApiError::bad("native broker profile unavailable"))?;
            TransportConfig::Mt5Native {
                address,
                login: account.login as u64,
                password: req.password,
                client_build: template.client_build as u16,
                login_profile_path: profile_path.to_string_lossy().into_owned(),
                server: account.server.clone(),
            }
        }
    };
    let cfg = HostConfig {
        engine_id: format!("web:{}:{}", account.user_id, account.id),
        bind: "127.0.0.1:0".into(),
        token: auth::random_token(32),
        data_dir: dir,
        transport: Some(transport),
        stream_on_demand: true,
        clear_arm_intent_on_start: true,
        ..Default::default()
    };
    let transport_label = match req.transport {
        Mode::Native => "native",
        Mode::Webterm => "webterm",
    };
    let mut span =
        talyon_otel::SpanBuilder::start("hub.mt5.web_connect", talyon_otel::SpanKind::Server)
            .attr("tenant.id", &account.tenant_id)
            .attr("mt5.account_id", account.id)
            .attr("mt5.login", account.login)
            .attr("mt5.server", &account.server)
            .attr("mt5.mode", &account.mode)
            .attr("mt5.transport", transport_label);
    let mut handle = match host::start(cfg).await {
        Ok(h) => h,
        Err(e) => {
            let err_text = talyon_otel::clip_str(&e.to_string(), 600);
            span.set_attr("mt5.stage", "host_start");
            let rec = span.error(format!("host::start failed: {err_text}"));
            super::telemetry::emit_hub_span(
                &hub,
                rec.clone(),
                &account.tenant_id,
                Some(caller.user.id),
                Some(&caller.user.email),
            );
            let db = hub.db.lock().unwrap();
            let _ = crate::device_logs::record(
                &db,
                &account.tenant_id,
                caller.user.id,
                &crate::device_logs::Batch {
                    device: crate::device_logs::DeviceIn {
                        id: "web-trading".into(),
                        model: "web".into(),
                        app_version: "hub".into(),
                    },
                    logs: vec![crate::device_logs::LogIn {
                        id: format!("otel-{}", rec.span_id),
                        at_ms: hub.now_ms(),
                        level: "error".into(),
                        kind: "mt5_login".into(),
                        message: format!(
                            "Web MT5 host start failed on {}: {err_text}",
                            account.server
                        ),
                        detail: serde_json::json!({ "stage": "host_start", "server": account.server, "transport": transport_label, "trace_id": rec.trace_id }),
                        account: account.login,
                        currency: String::new(),
                    }],
                },
                hub.now_ms(),
            );
            return Err(ApiError::bad("trading engine could not start"));
        }
    };
    let verified =
        tokio::time::timeout(Duration::from_secs(45), handle.engine.refresh_snapshot()).await;
    if !matches!(verified, Ok(Ok(()))) || !identity(&handle.engine, &account) {
        let snap_info = handle
            .engine
            .snapshot()
            .map(|s| format!("got login={} server={}", s.login, s.server));
        let reason = match &verified {
            Err(_) => "timeout after 45s waiting for broker snapshot".to_string(),
            Ok(Err(e)) => format!(
                "refresh_snapshot error: {}",
                talyon_otel::clip_str(&e.to_string(), 500)
            ),
            Ok(Ok(())) => format!(
                "account identity mismatch ({})",
                snap_info.unwrap_or_else(|| "no snapshot".into())
            ),
        };
        span.set_attr("mt5.stage", "verify_snapshot");
        let rec = span.error(&reason);
        super::telemetry::emit_hub_span(
            &hub,
            rec.clone(),
            &account.tenant_id,
            Some(caller.user.id),
            Some(&caller.user.email),
        );
        {
            let db = hub.db.lock().unwrap();
            let _ = crate::device_logs::record(
                &db,
                &account.tenant_id,
                caller.user.id,
                &crate::device_logs::Batch {
                    device: crate::device_logs::DeviceIn {
                        id: "web-trading".into(),
                        model: "web".into(),
                        app_version: "hub".into(),
                    },
                    logs: vec![crate::device_logs::LogIn {
                        id: format!("otel-{}", rec.span_id),
                        at_ms: hub.now_ms(),
                        level: "error".into(),
                        kind: "mt5_login".into(),
                        message: format!("Web MT5 connect failed on {}: {reason}", account.server),
                        detail: serde_json::json!({ "stage": "verify_snapshot", "server": account.server, "transport": transport_label, "trace_id": rec.trace_id }),
                        account: account.login,
                        currency: String::new(),
                    }],
                },
                hub.now_ms(),
            );
        }
        handle.stop_now();
        return Err(ApiError::bad(
            "broker connection failed or returned a different account",
        ));
    }
    span.set_attr("mt5.stage", "connected");
    super::telemetry::emit_hub_span(
        &hub,
        span.ok(),
        &account.tenant_id,
        Some(caller.user.id),
        Some(&caller.user.email),
    );
    // Hydrate this account's saved DB config (settings only; transport stays local and engine stays disarmed).
    let cloud_cfg = {
        let db = hub.db.lock().unwrap();
        crate::account_config::get(&db, &account).ok()
    };
    if let Some(cfg) = cloud_cfg.filter(|c| c.version > 0 && c.settings.is_object()) {
        if let Ok(cur_val) = serde_json::to_value(handle.engine.settings()) {
            let merged = crate::account_config::merge_into_engine_settings(&cur_val, &cfg.settings);
            if let Ok(next_settings) =
                serde_json::from_value::<talyon_core::settings::Settings>(merged)
            {
                let _ = handle.engine.update_settings(next_settings);
            }
        }
    }
    let (ended, _) = watch::channel(false);
    let (signals, mut messages) = tokio::sync::mpsc::channel(256);
    let session = Arc::new(Session {
        user: caller.user.id,
        family: caller.claims.fam.clone(),
        tenant: account.tenant_id,
        account: account.id,
        login: account.login,
        server: account.server,
        mode: req.transport,
        handle: Mutex::new(handle),
        ended,
        touched: Mutex::new(Instant::now()),
        lease: Mutex::new(None),
        signals,
    });
    // Logout or suspension during a slow broker handshake must not resurrect a session.
    {
        let db = hub.db.lock().unwrap();
        if !live_locked(&hub, &db, &session) {
            session.end();
            return Err(ApiError::unauthorized());
        }
        hub.fanout.trading.insert(session.clone());
    }
    let engine = session.handle.lock().unwrap().engine.clone();
    let mut ended = session.ended.subscribe();
    let weak_hub = Arc::downgrade(&hub);
    let weak_session = Arc::downgrade(&session);
    tokio::spawn(async move {
        loop {
            let message = tokio::select! {
                _ = ended.wait_for(|v| *v) => break,
                message = messages.recv() => match message { Some(message) => message, None => break },
            };
            let (Some(hub), Some(session)) = (weak_hub.upgrade(), weak_session.upgrade()) else {
                break;
            };
            let entitled = {
                let db = hub.db.lock().unwrap();
                crate::entitle::channels_for(&db, session.user)
                    .is_ok_and(|ids| ids.contains(&message.channel_id))
            };
            if !live(&hub, &session) || !entitled {
                continue;
            }
            tokio::select! { _ = ended.wait_for(|v| *v) => break, _ = engine.on_signal(message) => {} }
        }
    });
    start_expiry(&hub, &session);
    Ok(Json(session.status()))
}

fn identity(engine: &talyon_core::engine::Engine, account: &store::Account) -> bool {
    engine
        .snapshot()
        .is_some_and(|s| s.login == account.login && s.server.eq_ignore_ascii_case(&account.server))
}

fn live(hub: &State, session: &Session) -> bool {
    let db = hub.db.lock().unwrap();
    live_locked(hub, &db, session)
}

fn live_locked(hub: &State, db: &crate::storage::Connection, session: &Session) -> bool {
    !*session.ended.borrow()
        && store::user_by_id(db, session.user)
            .ok()
            .flatten()
            .is_some_and(|u| u.active() && u.tenant_id == session.tenant)
        && store::tenant(&db, &session.tenant)
            .ok()
            .flatten()
            .is_some_and(|t| t.active())
        && store::session_live(db, session.user, &session.family, hub.now_ms()).unwrap_or(false)
        && store::account_in(&db, &session.tenant, session.account)
            .ok()
            .flatten()
            .is_some_and(|a| {
                a.user_id == session.user
                    && a.login == session.login
                    && a.server.eq_ignore_ascii_case(&session.server)
            })
        && session.touched.lock().unwrap().elapsed() < trading::IDLE
}

/// A browser session as the account's lease names it. The refresh family is
/// a secret of the sign-in, so the lease holds its hash.
fn lease_ask(session: &Session) -> crate::account_lease::LeaseIn {
    let family: String = auth::sha256(session.family.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    crate::account_lease::LeaseIn {
        login: session.login,
        server: session.server.clone(),
        device_id: format!("web-{family}"),
        device_name: "the web app".into(),
    }
}

/// Takes or renews the account's lease for this session. None: the store
/// could not answer, which never stops a session trading.
fn take_lease(hub: &State, session: &Session) -> Option<crate::account_lease::Taken> {
    let db = hub.db.lock().unwrap();
    crate::account_lease::take(
        &db,
        &session.tenant,
        session.user,
        &lease_ask(session),
        hub.now_ms(),
    )
    .ok()?
    .ok()
}

fn release_lease(hub: &State, session: &Session) {
    if session.lease.lock().unwrap().take().is_some() {
        let db = hub.db.lock().unwrap();
        if let Ok(Ok(true)) =
            crate::account_lease::release(&db, &session.tenant, session.user, &lease_ask(session))
        {
            hub.disarm_asks
                .clear(&session.tenant, session.login, &session.server);
        }
    }
}

/// The account's lease follows the engine: held and renewed while it is
/// armed, given up when it is not. Armed while another device holds the
/// lease (a phone armed first): this session disarms and stays disarmed.
fn keep_lease(hub: &State, session: &Session) {
    let engine = session.handle.lock().unwrap().engine.clone();
    if !engine.armed() {
        release_lease(hub, session);
        return;
    }
    let asked = hub
        .disarm_asks
        .any(&session.tenant, session.login, &session.server);
    if !asked
        && session
            .lease
            .lock()
            .unwrap()
            .is_some_and(|due| Instant::now() < due)
    {
        return;
    }
    let heartbeat = Duration::from_millis(crate::account_lease::HEARTBEAT_MS as u64);
    match take_lease(hub, session) {
        Some(crate::account_lease::Taken::Held(by)) => {
            *session.lease.lock().unwrap() = None;
            engine.disarm("armed_elsewhere");
            let _ = engine.ledger.kv_set("arm_intent", "");
            tracing::warn!(
                "browser session for login {} disarmed: {}",
                session.login,
                by.held_words()
            );
        }
        Some(crate::account_lease::Taken::Granted(lease)) => {
            *session.lease.lock().unwrap() = Some(Instant::now() + heartbeat);
            if hub.disarm_asks.asked(&session.tenant, &lease) {
                engine.disarm("asked_from_another_app");
                let _ = engine.ledger.kv_set("arm_intent", "");
                release_lease(hub, session);
                tracing::info!(
                    "browser session for login {} disarmed from another of the member's apps",
                    session.login
                );
            } else if asked {
                // Asked of an arming that is over.
                hub.disarm_asks
                    .clear(&session.tenant, session.login, &session.server);
            }
        }
        None => {}
    }
}

fn start_expiry(hub: &State, session: &Arc<Session>) {
    let weak_hub = Arc::downgrade(hub);
    let weak_session = Arc::downgrade(session);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let (Some(hub), Some(session)) = (weak_hub.upgrade(), weak_session.upgrade()) else {
                break;
            };
            if *session.ended.borrow() {
                release_lease(&hub, &session);
                break;
            }
            if !live(&hub, &session) {
                hub.fanout
                    .trading
                    .disconnect_family(session.user, &session.family);
                release_lease(&hub, &session);
                break;
            }
            keep_lease(&hub, &session);
        }
    });
}

fn current(hub: &State, caller: &Caller) -> ApiResult<Arc<Session>> {
    let session = hub
        .fanout
        .trading
        .get(caller.user.id, &caller.claims.fam)
        .ok_or_else(|| ApiError::conflict("connect a trading account first"))?;
    if !live(hub, &session) {
        hub.fanout
            .trading
            .disconnect_family(session.user, &session.family);
        return Err(ApiError::unauthorized());
    }
    Ok(session)
}

pub async fn status(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Status>> {
    let session = hub.fanout.trading.get(caller.user.id, &caller.claims.fam);
    if let Some(session) = session {
        if live(&hub, &session) {
            return Ok(Json(
                session
                    .status()
                    .with_server_trading(hub.cfg.allow_server_trading),
            ));
        }
        hub.fanout
            .trading
            .disconnect_family(session.user, &session.family);
    }
    Ok(Json(
        Status::disconnected().with_server_trading(hub.cfg.allow_server_trading),
    ))
}

pub async fn disconnect(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Status>> {
    hub.fanout
        .trading
        .disconnect_family(caller.user.id, &caller.claims.fam);
    Ok(Json(
        Status::disconnected().with_server_trading(hub.cfg.allow_server_trading),
    ))
}

pub async fn proxy(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(path): Path<String>,
    method: Method,
    uri: Uri,
    body: Bytes,
) -> ApiResult<Response> {
    if !trading::allowed(method.as_str(), &path) {
        return Err(ApiError::not_found());
    }
    let session = current(&hub, &caller)?;
    if (method == Method::GET && path == "state")
        || (method != Method::GET && !matches!(path.as_str(), "watch" | "network" | "scripts/run"))
    {
        *session.touched.lock().unwrap() = Instant::now();
    }
    let (addr, token, engine) = {
        let handle = session.handle.lock().unwrap();
        (handle.addr, handle.token.clone(), handle.engine.clone())
    };
    // Arming takes the account's lease first: a phone armed on this account
    // keeps it, and this session says where.
    if method == Method::POST && path == "arm" {
        match take_lease(&hub, &session) {
            Some(crate::account_lease::Taken::Held(by)) => {
                return Err(ApiError::conflict(by.held_words()));
            }
            Some(crate::account_lease::Taken::Granted(_)) => {
                *session.lease.lock().unwrap() = Some(
                    Instant::now()
                        + Duration::from_millis(crate::account_lease::HEARTBEAT_MS as u64),
                );
                hub.disarm_asks
                    .clear(&session.tenant, session.login, &session.server);
            }
            None => {}
        }
    }
    if method != Method::GET
        && !matches!(
            path.as_str(),
            "scripts/run" | "research/portfolio" | "network" | "disarm" | "execution/pause"
        )
    {
        let verified =
            tokio::time::timeout(Duration::from_secs(30), engine.refresh_snapshot()).await;
        let account = owned(&hub, &caller, session.account)?;
        if !matches!(verified, Ok(Ok(()))) || !identity(&engine, &account) {
            session.end();
            hub.fanout
                .trading
                .disconnect_family(session.user, &session.family);
            return Err(ApiError::conflict(
                "broker account identity unavailable; reconnect before trading",
            ));
        }
    }
    let mut ended = session.ended.subscribe();
    if *ended.borrow() {
        return Err(ApiError::unauthorized());
    }
    let mut url = format!("http://{addr}/{path}");
    if let Some(query) = uri.query() {
        url.push('?');
        url.push_str(query);
    }
    // No forwarding caller headers, tokens, destinations or automatic mutation retries.
    // Reuse a shared no-redirect HTTP client so local desk proxies keep TCP connections pooled.
    static PROXY_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = PROXY_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(16)
            .build()
            .expect("trading proxy http client")
    });
    let request = client
        .request(method.clone(), url)
        .bearer_auth(token)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body);
    let expires = Duration::from_millis((caller.claims.exp_ms - hub.now_ms()).max(0) as u64);
    let response = tokio::select! {
        _ = ended.wait_for(|v| *v) => return Err(ApiError::unauthorized()),
        _ = tokio::time::sleep(expires) => return Err(ApiError::unauthorized()),
        result = request.send() => result.map_err(|_| ApiError(StatusCode::BAD_GATEWAY, "trading connection unavailable".into()))?,
    };
    let status = response.status();
    // 2-way sync: when web trading saves settings, mirror the sanitized trading config
    // to account_configs and notify the user's phone stream so both devices stay in lockstep.
    let saves = (method == Method::PUT && path == "settings")
        || (method == Method::POST
            && matches!(path.as_str(), "trade-groups" | "trade-groups/split"));
    if saves && status.is_success() {
        if let Ok(settings_val) = serde_json::to_value(engine.settings()) {
            let synced = {
                let db = hub.db.lock().unwrap();
                store::account_in(&db, &session.tenant, session.account)
                    .ok()
                    .flatten()
                    .and_then(|acct| {
                        crate::account_config::put(
                            &db,
                            &acct,
                            &crate::account_config::PutInput {
                                base_version: None,
                                force: true,
                                settings: settings_val,
                                rulebook: None,
                                note: None,
                                updated_by: "web".into(),
                                updated_actor: Some(caller.user.id),
                            },
                            hub.now_ms(),
                        )
                        .ok()
                        .and_then(Result::ok)
                        .map(|saved| (acct, saved))
                    })
            };
            if let Some((acct, saved)) = synced {
                super::account_config::notify_updated(&hub, &acct, &saved);
            }
        }
    }
    let content_type = response.headers().get(header::CONTENT_TYPE).cloned();
    let expires = Duration::from_millis((caller.claims.exp_ms - hub.now_ms()).max(0) as u64);
    let stream = response.bytes_stream().take_until(async move {
        tokio::select! { _ = ended.wait_for(|v| *v) => {}, _ = tokio::time::sleep(expires) => {} }
    });
    let mut result = (status, Body::from_stream(stream)).into_response();
    if let Some(value) = content_type {
        result.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    result
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Claims;
    use crate::push::testing::RecordingPusher;
    use serde_json::json;
    use talyon_core::settings::Settings;

    fn caller(hub: &State, email: &str, family: &str) -> Caller {
        let db = hub.db.lock().unwrap();
        let user =
            store::create_user(&db, "talyon", email, "", "unused-test-hash", "customer").unwrap();
        store::insert_refresh(
            &db,
            user,
            family,
            family.as_bytes(),
            hub.now_ms() + 60_000,
            "browser",
        )
        .unwrap();
        Caller {
            user: store::user_by_id(&db, user).unwrap().unwrap(),
            claims: Claims {
                sub: user,
                fam: family.into(),
                exp_ms: hub.now_ms() + 60_000,
            },
        }
    }

    #[tokio::test]
    async fn trading_ingress_stamps_owned_identity_and_does_not_send_to_other_members() {
        let hub = crate::for_tests(Arc::new(RecordingPusher::default()), "test-ingest");
        let owner = caller(&hub, "source@test", "source-family");
        let other = caller(&hub, "other@test", "other-family");
        let dir = tempfile::tempdir().unwrap();
        let (session, mut messages) = simulated_with_messages(&hub, &owner, dir.path(), 1).await;
        let inbound = talyon_core::signals::inbox::Inbound {
            source: Some(talyon_core::signals::inbox::Source::Hub {
                hub_id: "forged".into(),
                tenant_id: "other".into(),
                member_id: other.user.id,
            }),
            channel_id: -1,
            message_id: 1,
            text: "BUY".into(),
            ..Default::default()
        };
        hub.fanout
            .trading
            .forward(&[(other.user.id, owner.user.tenant_id.clone())], &inbound);
        assert!(messages.try_recv().is_err());
        hub.fanout
            .trading
            .forward(&[(owner.user.id, "wrong-brand".into())], &inbound);
        assert!(messages.try_recv().is_err());
        hub.fanout
            .trading
            .forward(&[(owner.user.id, owner.user.tenant_id.clone())], &inbound);
        let delivered = messages.try_recv().unwrap();
        assert_eq!(
            delivered.source,
            Some(talyon_core::signals::inbox::Source::Hub {
                hub_id: "embedded_hub".into(),
                tenant_id: owner.user.tenant_id.clone(),
                member_id: owner.user.id,
            })
        );
        assert_eq!(delivered.text, inbound.text);
        session.end();
    }

    async fn simulated(hub: &State, caller: &Caller, dir: &std::path::Path) -> Arc<Session> {
        simulated_for_login(hub, caller, dir, 1).await
    }

    async fn simulated_for_login(
        hub: &State,
        caller: &Caller,
        dir: &std::path::Path,
        login: i64,
    ) -> Arc<Session> {
        simulated_with_messages(hub, caller, dir, login).await.0
    }

    async fn simulated_with_messages(
        hub: &State,
        caller: &Caller,
        dir: &std::path::Path,
        login: i64,
    ) -> (
        Arc<Session>,
        tokio::sync::mpsc::Receiver<talyon_core::signals::inbox::Inbound>,
    ) {
        let account = store::add_account(
            &hub.db.lock().unwrap(),
            &caller.user.tenant_id,
            caller.user.id,
            login,
            "Sim",
            "test",
            "demo",
        )
        .unwrap();
        let cfg = HostConfig {
            engine_id: format!("test-{account}"),
            bind: "127.0.0.1:0".into(),
            token: auth::random_token(32),
            data_dir: dir.to_owned(),
            transport: Some(TransportConfig::Sim),
            fetch_news: false,
            clear_arm_intent_on_start: true,
            ..Default::default()
        };
        let sim = talyon_core::transport::sim::SimTransport::default();
        sim.push_tick("XAUUSD", 2000.0, 2000.2, hub.now_ms());
        let mut settings = Settings::default();
        settings.transport = TransportConfig::Sim;
        let handle = host::start_with(
            cfg,
            settings,
            Arc::new(talyon_core::ledger::Ledger::open(&dir.join("ledger.db")).unwrap()),
            Arc::new(talyon_core::candles::BarStore::open_memory().unwrap()),
            Arc::new(sim),
        )
        .await
        .unwrap();
        handle.engine.refresh_snapshot().await.unwrap();
        let (ended, _) = watch::channel(false);
        let (signals, _messages) = tokio::sync::mpsc::channel(2);
        let session = Arc::new(Session {
            user: caller.user.id,
            family: caller.claims.fam.clone(),
            tenant: caller.user.tenant_id.clone(),
            account,
            login,
            server: "Sim".into(),
            mode: Mode::Native,
            handle: Mutex::new(handle),
            ended,
            touched: Mutex::new(Instant::now()),
            lease: Mutex::new(None),
            signals,
        });
        hub.fanout.trading.insert(session.clone());
        (session, _messages)
    }

    #[tokio::test]
    async fn server_side_broker_login_is_refused_unless_the_owner_switched_it_on() {
        let hub = crate::for_tests(
            Arc::new(RecordingPusher::default()),
            "test-ingest-token-0123456789",
        );
        assert!(
            !hub.cfg.allow_server_trading,
            "server trading must be off by default"
        );
        let owner = caller(&hub, "owner@test.io", "family-owner");
        let request = Bytes::from(json!({"account_id":1,"password":"memory-only"}).to_string());
        let refused = connect(AxState(hub.clone()), owner, request)
            .await
            .err()
            .unwrap();
        assert_eq!(refused.0, StatusCode::BAD_REQUEST);
        assert!(
            refused.1.contains("Server-side broker login is disabled"),
            "{}",
            refused.1
        );
        assert!(!refused.1.contains("memory-only"));
    }

    #[tokio::test]
    async fn trading_ownership_family_revocation_and_idempotent_connect() {
        let hub = crate::for_tests_server_trading(
            Arc::new(RecordingPusher::default()),
            "test-ingest-token-0123456789",
        );
        let owner = caller(&hub, "owner@test.io", "family-owner");
        let other = caller(&hub, "other@test.io", "family-other");
        let dir = tempfile::tempdir().unwrap();
        let session = simulated(&hub, &owner, dir.path()).await;
        assert!(hub.fanout.trading.busy(1, "sim"));
        assert_eq!(
            owned(&hub, &other, session.account).err().unwrap().0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(current(&hub, &other).err().unwrap().0, StatusCode::CONFLICT);
        let request =
            Bytes::from(json!({"account_id":session.account,"password":"memory-only"}).to_string());
        let result = connect(AxState(hub.clone()), owner.clone(), request.clone())
            .await
            .unwrap()
            .0;
        assert!(result.connected);
        let mut sibling = owner.clone();
        sibling.claims.fam = "family-sibling".into();
        store::insert_refresh(
            &hub.db.lock().unwrap(),
            owner.user.id,
            &sibling.claims.fam,
            b"sibling",
            hub.now_ms() + 60_000,
            "browser",
        )
        .unwrap();
        let duplicate =
            Bytes::from(json!({"account_id":session.account,"password":"memory-only"}).to_string());
        assert_eq!(
            connect(AxState(hub.clone()), sibling, duplicate)
                .await
                .err()
                .unwrap()
                .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            connect(AxState(hub.clone()), other.clone(), request)
                .await
                .err()
                .unwrap()
                .0,
            StatusCode::NOT_FOUND
        );
        let bad = Bytes::from(json!({"account_id":session.account,"password":"never-log-this","url":"http://localhost/"}).to_string());
        let error = connect(AxState(hub.clone()), owner.clone(), bad)
            .await
            .err()
            .unwrap();
        assert!(!error.1.contains("never-log-this"));
        hub.fanout
            .disconnect_family(owner.user.id, &owner.claims.fam);
        assert!(*session.ended.borrow());
        assert!(!session.handle.lock().unwrap().engine.armed());
        assert!(!hub.fanout.trading.busy(1, "Sim"));
        assert!(
            !status(AxState(hub.clone()), owner.clone())
                .await
                .unwrap()
                .0
                .connected
        );
        assert!(!disconnect(AxState(hub), owner).await.unwrap().0.connected);
    }

    #[tokio::test]
    async fn trading_proxy_preserves_methods_and_stream_ends_on_logout() {
        let hub = crate::for_tests(
            Arc::new(RecordingPusher::default()),
            "test-ingest-token-0123456789",
        );
        let owner = caller(&hub, "stream@test.io", "family-stream");
        let dir = tempfile::tempdir().unwrap();
        let session = simulated(&hub, &owner, dir.path()).await;
        let denied = proxy(
            AxState(hub.clone()),
            owner.clone(),
            Path("signals/inbound".into()),
            Method::POST,
            Uri::from_static("/v1/trading/core/signals/inbound"),
            Bytes::from_static(b"{}"),
        )
        .await;
        assert_eq!(denied.err().unwrap().0, StatusCode::NOT_FOUND);
        let response = proxy(
            AxState(hub.clone()),
            owner.clone(),
            Path("settings".into()),
            Method::PUT,
            Uri::from_static("/v1/trading/core/settings"),
            Bytes::from(serde_json::to_vec(&Settings::default()).unwrap()),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response = proxy(
            AxState(hub.clone()),
            owner.clone(),
            Path("events".into()),
            Method::GET,
            Uri::from_static("/v1/trading/core/events"),
            Bytes::new(),
        )
        .await
        .unwrap();
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/event-stream"
        );
        let mut body = response.into_body().into_data_stream();
        hub.fanout
            .disconnect_family(owner.user.id, &owner.claims.fam);
        let stopped = tokio::time::timeout(Duration::from_secs(2), async {
            while body.next().await.is_some() {}
        })
        .await;
        assert!(stopped.is_ok());
        assert!(*session.ended.borrow());
    }

    #[tokio::test]
    async fn trading_state_heartbeat_keeps_active_desk_alive_but_passive_streams_expire() {
        let hub = crate::for_tests(
            Arc::new(RecordingPusher::default()),
            "test-ingest-token-0123456789",
        );
        let owner = caller(&hub, "heartbeat@test.io", "family-heartbeat");
        let dir = tempfile::tempdir().unwrap();
        let session = simulated(&hub, &owner, dir.path()).await;
        let almost_idle = Instant::now() - (trading::IDLE - Duration::from_secs(60));
        *session.touched.lock().unwrap() = almost_idle;
        let response = proxy(
            AxState(hub.clone()),
            owner.clone(),
            Path("state".into()),
            Method::GET,
            Uri::from_static("/v1/trading/core/state"),
            Bytes::new(),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let heartbeat = *session.touched.lock().unwrap();
        assert!(heartbeat > almost_idle + Duration::from_secs(60));
        assert!(live(&hub, &session));

        let response = proxy(
            AxState(hub.clone()),
            owner.clone(),
            Path("events".into()),
            Method::GET,
            Uri::from_static("/v1/trading/core/events"),
            Bytes::new(),
        )
        .await
        .unwrap();
        assert!(
            status(AxState(hub.clone()), owner)
                .await
                .unwrap()
                .0
                .connected
        );
        assert_eq!(
            *session.touched.lock().unwrap(),
            heartbeat,
            "SSE and status must not extend idle expiry"
        );
        let mut ended = session.ended.subscribe();
        *session.touched.lock().unwrap() = Instant::now() - trading::IDLE;
        start_expiry(&hub, &session);
        assert!(
            tokio::time::timeout(Duration::from_secs(5), ended.wait_for(|v| *v))
                .await
                .is_ok()
        );
        assert!(
            hub.fanout
                .trading
                .get(session.user, &session.family)
                .is_none()
        );
        let mut body = response.into_body().into_data_stream();
        assert!(
            tokio::time::timeout(Duration::from_secs(5), async {
                while body.next().await.is_some() {}
            })
            .await
            .is_ok()
        );
    }

    #[tokio::test]
    async fn trading_session_expires_on_deleted_account_or_idle_and_never_rearms() {
        let hub = crate::for_tests(
            Arc::new(RecordingPusher::default()),
            "test-ingest-token-0123456789",
        );
        let owner = caller(&hub, "expiry@test.io", "family-expiry");
        let dir = tempfile::tempdir().unwrap();
        let session = simulated(&hub, &owner, dir.path()).await;
        let engine = session.handle.lock().unwrap().engine.clone();
        engine.ledger.kv_set("arm_intent", "old-intent").unwrap();
        *session.touched.lock().unwrap() = Instant::now() - trading::IDLE;
        assert!(!live(&hub, &session));
        assert!(
            !status(AxState(hub.clone()), owner.clone())
                .await
                .unwrap()
                .0
                .connected
        );
        assert_eq!(
            engine.ledger.kv_get("arm_intent").unwrap().as_deref(),
            Some("")
        );
        assert!(*session.ended.borrow());
        engine
            .ledger
            .kv_set("arm_intent", "new-session-intent")
            .unwrap();
        session.end();
        assert_eq!(
            engine.ledger.kv_get("arm_intent").unwrap().as_deref(),
            Some("new-session-intent")
        );
    }

    #[tokio::test]
    async fn trading_proxy_connection_loss_is_ambiguous_not_a_client_rejection() {
        let hub = crate::for_tests(
            Arc::new(RecordingPusher::default()),
            "test-ingest-token-0123456789",
        );
        let owner = caller(&hub, "gateway@test.io", "family-gateway");
        let dir = tempfile::tempdir().unwrap();
        let session = simulated(&hub, &owner, dir.path()).await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let unavailable = listener.local_addr().unwrap();
        drop(listener);
        session.handle.lock().unwrap().addr = unavailable;
        let result = proxy(
            AxState(hub.clone()),
            owner,
            Path("state".into()),
            Method::GET,
            Uri::from_static("/v1/trading/core/state"),
            Bytes::new(),
        )
        .await;
        assert_eq!(result.err().unwrap().0, StatusCode::BAD_GATEWAY);
    }

    #[tokio::test]
    async fn a_browser_session_holds_the_accounts_lease_while_armed_and_yields_to_a_phone() {
        use crate::account_lease::{self as lease, AccountQuery, LeaseIn, Taken};
        let hub = crate::for_tests(
            Arc::new(RecordingPusher::default()),
            "test-ingest-token-0123456789",
        );
        let owner = caller(&hub, "lease@test.io", "family-lease");
        let dir = tempfile::tempdir().unwrap();
        let session = simulated_for_login(&hub, &owner, dir.path(), 7).await;
        let engine = session.handle.lock().unwrap().engine.clone();
        let ack = talyon_core::engine::ArmAck {
            warning_read: true,
            real_account: false,
        };
        let holder = |hub: &State| {
            let db = hub.db.lock().unwrap();
            lease::holder(
                &db,
                &owner.user.tenant_id,
                owner.user.id,
                &AccountQuery {
                    login: 7,
                    server: "sim".into(),
                    device_id: String::new(),
                },
                hub.now_ms(),
            )
            .unwrap()
            .unwrap()
            .map(|l| l.device_name)
        };
        let phone = LeaseIn {
            login: 7,
            server: "Sim".into(),
            device_id: "phone-a".into(),
            device_name: "Pixel 7".into(),
        };

        // Not armed: it holds nothing.
        keep_lease(&hub, &session);
        assert_eq!(holder(&hub), None);
        // Armed: it holds the lease, and gives it up when disarmed.
        engine.arm(&ack).unwrap();
        keep_lease(&hub, &session);
        assert_eq!(holder(&hub).as_deref(), Some("the web app"));
        {
            let db = hub.db.lock().unwrap();
            let refused = lease::take(
                &db,
                &owner.user.tenant_id,
                owner.user.id,
                &phone,
                hub.now_ms(),
            )
            .unwrap()
            .unwrap();
            assert!(
                matches!(refused, Taken::Held(_)),
                "a phone cannot arm while the browser trades"
            );
        }
        engine.disarm("user");
        keep_lease(&hub, &session);
        assert_eq!(holder(&hub), None);

        // Disarmed from another of the member's apps: at once, it gives the lease up and stays disarmed.
        engine.arm(&ack).unwrap();
        keep_lease(&hub, &session);
        let held = {
            let db = hub.db.lock().unwrap();
            lease::held_by(&db, &owner.user.tenant_id, owner.user.id, "", hub.now_ms()).unwrap()
        };
        hub.disarm_asks.ask(&owner.user.tenant_id, &held[0]);
        keep_lease(&hub, &session);
        assert!(!engine.armed());
        assert_eq!(holder(&hub), None);
        assert!(!hub.disarm_asks.any(&owner.user.tenant_id, 7, "Sim"));

        // A phone armed first: arming here is refused with where, and nothing is sent to the engine.
        {
            let db = hub.db.lock().unwrap();
            assert!(matches!(
                lease::take(
                    &db,
                    &owner.user.tenant_id,
                    owner.user.id,
                    &phone,
                    hub.now_ms()
                )
                .unwrap()
                .unwrap(),
                Taken::Granted(_)
            ));
        }
        let refused = proxy(
            AxState(hub.clone()),
            owner.clone(),
            Path("arm".into()),
            Method::POST,
            "/v1/trading/core/arm".parse().unwrap(),
            Bytes::from(json!({"warning_read": true, "real_account": false}).to_string()),
        )
        .await
        .err()
        .expect("refused");
        assert_eq!(
            (refused.0, refused.1.as_str()),
            (
                StatusCode::CONFLICT,
                "Armed on Pixel 7. Disarm it there first."
            )
        );
        assert!(!engine.armed());
        // Armed some other way while the phone holds it: disarmed, and it stays so.
        engine.arm(&ack).unwrap();
        keep_lease(&hub, &session);
        assert!(!engine.armed());
        assert!(
            engine
                .ledger
                .kv_get("arm_intent")
                .unwrap()
                .unwrap_or_default()
                .is_empty()
        );
        assert_eq!(
            holder(&hub).as_deref(),
            Some("Pixel 7"),
            "the phone keeps its lease"
        );
    }

    #[tokio::test]
    async fn trading_proxy_refuses_a_different_broker_identity_before_orders() {
        let hub = crate::for_tests(
            Arc::new(RecordingPusher::default()),
            "test-ingest-token-0123456789",
        );
        let owner = caller(&hub, "identity@test.io", "family-identity");
        let dir = tempfile::tempdir().unwrap();
        let session = simulated_for_login(&hub, &owner, dir.path(), 2).await;
        session
            .handle
            .lock()
            .unwrap()
            .engine
            .arm(&talyon_core::engine::ArmAck {
                warning_read: true,
                real_account: false,
            })
            .unwrap();
        let response = proxy(
            AxState(hub.clone()),
            owner,
            Path("mutate".into()),
            Method::POST,
            Uri::from_static("/v1/trading/core/mutate"),
            Bytes::from(json!({"client_mutation_id":"wrong-account-order", "command":{"type":"market","symbol":"XAUUSD","side":"buy","volume":0.01,"sl":1990.0,"tp":2020.0}}).to_string()),
        )
        .await;
        assert_eq!(response.err().unwrap().0, StatusCode::CONFLICT);
        assert!(*session.ended.borrow());
        assert!(
            session
                .handle
                .lock()
                .unwrap()
                .engine
                .snapshot()
                .unwrap()
                .positions
                .is_empty()
        );
        assert!(!hub.fanout.trading.busy(2, "Sim"));
    }

    #[tokio::test]
    async fn trading_proxy_mutation_id_retries_execute_once_in_mobile_core() {
        let hub = crate::for_tests(
            Arc::new(RecordingPusher::default()),
            "test-ingest-token-0123456789",
        );
        let owner = caller(&hub, "orders@test.io", "family-orders");
        let dir = tempfile::tempdir().unwrap();
        let session = simulated(&hub, &owner, dir.path()).await;
        let engine = session.handle.lock().unwrap().engine.clone();
        engine
            .arm(&talyon_core::engine::ArmAck {
                warning_read: true,
                real_account: false,
            })
            .unwrap();
        let request = Bytes::from(json!({"client_mutation_id":"retry-one", "command":{"type":"market","symbol":"XAUUSD","side":"buy","volume":0.01,"sl":1990.0,"tp":2020.0,"comment":"simulated"}}).to_string());
        let mut replies = Vec::new();
        for _ in 0..2 {
            let response = proxy(
                AxState(hub.clone()),
                owner.clone(),
                Path("mutate".into()),
                Method::POST,
                Uri::from_static("/v1/trading/core/mutate"),
                request.clone(),
            )
            .await
            .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            replies.push(
                axum::body::to_bytes(response.into_body(), 65536)
                    .await
                    .unwrap(),
            );
        }
        assert_eq!(replies[0], replies[1]);
        engine.refresh_snapshot().await.unwrap();
        assert_eq!(engine.snapshot().unwrap().positions.len(), 1);
        hub.fanout.disconnect(owner.user.id);
        assert!(
            engine
                .arm(&talyon_core::engine::ArmAck {
                    warning_read: true,
                    real_account: false
                })
                .is_err()
        );
        assert!(!engine.armed());
    }

    #[tokio::test]
    async fn trading_host_initial_settings_migration_never_persists_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let secret = "broker-secret-must-never-be-saved";
        let mut handle = host::start(HostConfig {
            bind: "127.0.0.1:0".into(),
            data_dir: dir.path().to_owned(),
            fetch_news: false,
            transport: Some(TransportConfig::WebTerm {
                login: 0,
                server: "credential-test.invalid".into(),
                password: secret.into(),
            }),
            clear_arm_intent_on_start: true,
            ..Default::default()
        })
        .await
        .unwrap();
        let settings = handle.engine.ledger.kv_get("settings").unwrap().unwrap();
        assert!(!settings.contains(secret));
        assert!(
            !serde_json::to_string(&handle.engine.settings())
                .unwrap()
                .contains(secret)
        );
        handle.stop_now();
        drop(handle);
        let bytes = std::fs::read(dir.path().join("ledger.db")).unwrap();
        assert!(!bytes.windows(secret.len()).any(|v| v == secret.as_bytes()));
    }
}
