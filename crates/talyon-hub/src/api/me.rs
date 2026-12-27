//! What a signed-in user does for themselves, and the ingest endpoint.
//! Everything here is the caller's own, inside the caller's own tenant.

use axum::Json;
use axum::extract::{Path, Query, State as AxState};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use talyon_core::signals::inbox::Inbound;

use super::{ApiError, ApiResult, Caller, State};
use crate::caps::{Cap, Scope};
use crate::{entitle, hub, profiles, store};

pub async fn me(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let accounts = store::accounts_of(&c, caller.user.id)?;
    let channels = entitle::channels_for(&c, caller.user.id)?;
    // Whether this caller is served Bitcoin order flow. With `[orderflow]
    // btc_users` set that list alone decides, whatever the brand's switch, so
    // the app reads this rather than the switch to show the chart heatmap.
    let orderflow_btc = crate::charts::in_good_standing(&caller.user)
        && crate::orderflow::btc_allowed(
            &c,
            &hub.btc_users(),
            caller.user.id,
            &caller.user.tenant_id,
        )?;
    Ok(Json(json!({
        "user": caller.user,
        "tenant": store::tenant(&c, &caller.user.tenant_id)?,
        "accounts": accounts,
        "entitled_channels": channels,
        "orderflow_btc": orderflow_btc,
    })))
}

pub async fn accounts(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"accounts": store::accounts_of(&c, caller.user.id)?}),
    ))
}

/// An MT5 account, as a phone adds it. There is deliberately no password
/// field, and unknown fields are refused, so a client that sends one gets an
/// error rather than having it silently accepted (and possibly logged).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewAccount {
    login: i64,
    server: String,
    #[serde(default)]
    broker: String,
    /// "demo" | "contest" | "real".
    #[serde(default = "d_mode")]
    mode: String,
}

fn d_mode() -> String {
    "real".into()
}

pub async fn add_account(
    AxState(hub): AxState<State>,
    caller: Caller,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    // Parsed by hand so a body carrying a password is refused without the
    // password ever reaching an error message.
    let raw: Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::bad("body must be JSON"))?;
    if raw
        .as_object()
        .is_some_and(|o| o.keys().any(|k| k.to_lowercase().contains("pass")))
    {
        return Err(ApiError::bad(
            "account registration accepts only login, server, broker and mode; broker passwords are only accepted by the temporary trading connection",
        ));
    }
    let req: NewAccount = serde_json::from_value(raw)
        .map_err(|_| ApiError::bad("expected {login, server, broker?, mode?}"))?;
    let server = req.server.trim();
    profiles::check_server(server).map_err(ApiError::bad)?;
    if req.login <= 0 {
        return Err(ApiError::bad("login must be a positive number"));
    }
    if !matches!(req.mode.as_str(), "demo" | "contest" | "real") {
        return Err(ApiError::bad("mode must be demo, contest or real"));
    }
    let tenant = caller.user.tenant_id.as_str();
    let c = hub.db.lock().unwrap();
    if store::accounts_of(&c, caller.user.id)?.len() >= 20 {
        return Err(ApiError::bad("too many accounts"));
    }
    let id = store::add_account(
        &c,
        tenant,
        caller.user.id,
        req.login,
        server,
        req.broker.trim(),
        &req.mode,
    )
    .map_err(|e| match ApiError::from(e) {
        e if e.0 == StatusCode::CONFLICT => ApiError::conflict(
            "this MT5 account is already registered; contact support if it is yours",
        ),
        e => e,
    })?;
    hub.mirror.note(crate::surreal::Key::User(caller.user.id));
    store::audit(
        &c,
        tenant,
        Some(caller.user.id),
        "account.add",
        &format!("account:{id}"),
        json!({"login": req.login, "server": server}),
    )?;
    Ok(Json(json!({"account": store::account_in(&c, tenant, id)?})))
}

/// One of the caller's own accounts; anyone else's is "not found".
fn own_account(
    c: &crate::storage::Connection,
    caller: &Caller,
    id: i64,
) -> ApiResult<store::Account> {
    store::account_in(c, &caller.user.tenant_id, id)?
        .filter(|a| a.user_id == caller.user.id)
        .ok_or_else(ApiError::not_found)
}

pub async fn delete_account(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let acct = own_account(&c, &caller, id)?;
    store::delete_account(&c, &caller.user.tenant_id, id)?;
    hub.fanout.trading.disconnect_account(id);
    hub.mirror.note(crate::surreal::Key::User(caller.user.id));
    store::audit(
        &c,
        &caller.user.tenant_id,
        Some(caller.user.id),
        "account.delete",
        &format!("account:{id}"),
        json!({"login": acct.login, "server": acct.server}),
    )?;
    Ok(Json(json!({"ok": true})))
}

/// The native connection bundle for one of the caller's own accounts, from
/// the caller's own tenant's profiles.
///
/// See [`profiles::resolve`]: a broker nobody has set up works too. The
/// bundle's server name is the broker's own spelling, which the login needs.
pub async fn native_profile(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let mut span =
        talyon_otel::SpanBuilder::start("hub.mt5.native_profile", talyon_otel::SpanKind::Server)
            .attr("mt5.account_id", id)
            .attr("tenant.id", &caller.user.tenant_id);
    let failed = |span: talyon_otel::SpanBuilder, why: &str| {
        super::telemetry::emit_hub_span(
            &hub,
            span.error(why),
            &caller.user.tenant_id,
            Some(caller.user.id),
            Some(&caller.user.email),
        );
    };
    let owned = {
        let c = hub.db.lock().unwrap();
        own_account(&c, &caller, id)
    };
    let acct = match owned {
        Ok(a) => a,
        Err(e) => {
            failed(span, &e.1);
            return Err(e);
        }
    };
    span.set_attr("mt5.login", acct.login);
    span.set_attr("mt5.server", &acct.server);
    span.set_attr("mt5.mode", &acct.mode);
    let profiles::Route {
        template,
        address,
        server,
        source,
    } = match profiles::resolve(&hub, &acct).await {
        Ok(found) => found,
        Err(profiles::Unresolved::NoAddress) => {
            let msg = format!(
                "no MT5 server called {} was found; pick it from the broker's list",
                acct.server
            );
            failed(span, &msg);
            return Err(ApiError(StatusCode::NOT_FOUND, msg));
        }
        Err(profiles::Unresolved::Unreadable(e)) => {
            tracing::error!(server = %acct.server, "native profile unreadable: {e}");
            failed(span, &format!("native profile unreadable: {e}"));
            return Err(ApiError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "profile unavailable".into(),
            ));
        }
    };
    span.set_attr("mt5.profile_source", source);
    span.set_attr("mt5.resolved_address", &address);
    span.set_attr("mt5.client_build", template.client_build);
    span.set_attr("mt5.server_build", template.server_build);
    let c = hub.db.lock().unwrap();
    store::audit(
        &c,
        &acct.tenant_id,
        Some(caller.user.id),
        "native_profile.fetch",
        &format!("account:{id}"),
        json!({"server": server, "address": address, "source": source}),
    )?;
    super::telemetry::emit_hub_span(
        &hub,
        span.ok(),
        &caller.user.tenant_id,
        Some(caller.user.id),
        Some(&caller.user.email),
    );
    let body = template.bundle(&address, acct.login, &server, &acct.mode);
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response())
}

/// The channels the caller may see, by the caller's tenant's names for them.
pub async fn channels(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let ids = entitle::channels_for(&c, caller.user.id)?;
    let sees_all = store::caps_of_user(&c, &caller.user)?.contains(&Cap::ChannelsManage);
    let setups = hub.channel_setups.lock().unwrap().clone();
    let offers = store::offers(&c, &caller.user.tenant_id)?;
    let pins = crate::pins::all(&c)?;
    let with_dialect = |setup: Option<&Value>, dialect: &Value| -> Option<Value> {
        let has_dialect = dialect.as_object().is_some_and(|m| !m.is_empty());
        if !has_dialect {
            return setup.cloned();
        }
        let mut obj = setup
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        obj.insert("dialect".to_string(), dialect.clone());
        Some(Value::Object(obj))
    };
    let all_channels = store::list_channels(&c)?;
    let list: Vec<Value> = if sees_all {
        // A channel not offered to the caller's brand has no brand policy: trailing allowed.
        let trailing = |id: i64| {
            offers
                .iter()
                .find(|o| o.channel_id == id)
                .is_none_or(|o| o.trailing_allowed)
        };
        all_channels
            .into_iter()
            .filter(|ch| ids.contains(&ch.id))
            .map(|ch| {
                let setup = with_dialect(setups.get(&ch.id), &ch.dialect);
                json!({"id": ch.id, "name": ch.name, "default_symbol": ch.default_symbol, "dialect": ch.dialect, "setup": setup, "trailing_allowed": trailing(ch.id), "pinned": crate::pins::served(&pins, ch.id)})
            })
            .collect()
    } else {
        let dialect_by_id: std::collections::HashMap<i64, Value> = all_channels
            .into_iter()
            .map(|ch| (ch.id, ch.dialect))
            .collect();
        offers
            .into_iter()
            .filter(|o| ids.contains(&o.channel_id))
            .map(|o| {
                let dialect = dialect_by_id
                    .get(&o.channel_id)
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let setup = with_dialect(setups.get(&o.channel_id), &dialect);
                json!({"id": o.channel_id, "name": o.name, "default_symbol": o.default_symbol, "dialect": dialect, "setup": setup, "trailing_allowed": o.trailing_allowed, "pinned": crate::pins::served(&pins, o.channel_id)})
            })
            .collect()
    };
    Ok(Json(json!({"channels": list})))
}

#[derive(Deserialize)]
pub struct Since {
    #[serde(default)]
    pub since: Option<i64>,
    #[serde(default)]
    pub limit: Option<usize>,
    /// A history page instead: events before this id, newest first. `0`
    /// starts from the newest. Takes the place of `since`.
    #[serde(default)]
    pub before: Option<i64>,
    /// Only this channel's events (with `before`); one the caller may not
    /// see gives an empty page.
    #[serde(default)]
    pub channel: Option<i64>,
}

/// Catch-up after a push or a reconnect: entitled events after `since`,
/// oldest first. With `before`, a history page: newest first.
pub async fn signals(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<Since>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let rows = match q.before {
        Some(before) => {
            if q.since.is_some() {
                return Err(ApiError::bad("give since or before, not both"));
            }
            hub::history_for(
                &c,
                &caller.user,
                Some(before).filter(|b| *b > 0),
                q.channel,
                limit,
            )?
        }
        None if q.channel.is_some() => return Err(ApiError::bad("channel goes with before")),
        None => hub::events_for(&c, &caller.user, q.since.unwrap_or(0).max(0), limit)?,
    };
    let events: Vec<Value> = rows
        .iter()
        .filter_map(|(_, b)| serde_json::from_str(b).ok())
        .collect();
    Ok(Json(
        json!({"events": events, "latest_id": store::latest_event_id(&c)?}),
    ))
}

/// A signal's TradingView snapshot, for a member who receives the signal in
/// a brand that shows snapshots. Anything else is "not found", so the route
/// says nothing about signals the caller does not get.
pub async fn signal_image(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let c = hub.db.lock().unwrap();
    let shows = store::tenant(&c, &caller.user.tenant_id)?.is_some_and(|t| t.tradingview_snapshots);
    let (channel, kind, bytes) = crate::snapshot::image_of_event(&c, id)?
        .filter(|_| shows)
        .ok_or_else(ApiError::not_found)?;
    if !entitle::channels_for(&c, caller.user.id)?.contains(&channel) {
        return Err(ApiError::not_found());
    }
    Ok((
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "private, max-age=86400".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CONTENT_DISPOSITION, "inline".to_string()),
        ],
        bytes,
    )
        .into_response())
}

pub async fn devices(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    Ok(Json(
        json!({"devices": store::devices_of(&c, caller.user.id)?}),
    ))
}

/// Register a phone for wake-up pushes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum NewDevice {
    /// UnifiedPush: the endpoint from the distributor, and the Web Push keys
    /// the app generated (base64url).
    Webpush {
        endpoint: String,
        p256dh: String,
        auth: String,
    },
    /// iOS: the APNs device token (hex), for this tenant's app.
    Apns { token: String },
}

pub async fn add_device(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(req): Json<NewDevice>,
) -> ApiResult<Json<Value>> {
    let (kind, address, p256dh, auth) = match req {
        NewDevice::Webpush {
            endpoint,
            p256dh,
            auth,
        } => {
            if endpoint.len() > 2048 || !(hub.webpush_allowed)(&endpoint) {
                return Err(ApiError::bad(
                    "this push endpoint's server is not allowed; see /v1/push/config",
                ));
            }
            use base64::Engine as _;
            let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
            let key_ok = b64
                .decode(p256dh.trim_end_matches('='))
                .is_ok_and(|k| k.len() == 65);
            let auth_ok = b64
                .decode(auth.trim_end_matches('='))
                .is_ok_and(|k| k.len() == 16);
            if !key_ok || !auth_ok {
                return Err(ApiError::bad(
                    "p256dh must be a 65-byte P-256 key and auth 16 bytes, base64url",
                ));
            }
            ("webpush", endpoint, p256dh, auth)
        }
        NewDevice::Apns { token } => {
            if !crate::push::apns::Apns::valid_token(&token) {
                return Err(ApiError::bad("not an APNs device token"));
            }
            ("apns", token.to_lowercase(), String::new(), String::new())
        }
    };
    let c = hub.db.lock().unwrap();
    // Bound to this session: signing it out stops the pushes.
    let id = store::put_device(
        &c,
        &caller.user.tenant_id,
        caller.user.id,
        &caller.claims.fam,
        kind,
        &address,
        &p256dh,
        &auth,
    )?;
    Ok(Json(json!({"id": id, "kind": kind})))
}

pub async fn delete_device(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    if !store::devices_of(&c, caller.user.id)?
        .iter()
        .any(|d| d.id == id)
    {
        return Err(ApiError::not_found());
    }
    store::delete_device(&c, id)?;
    Ok(Json(json!({"ok": true})))
}

/// What an app needs to set up push: the VAPID key to give its distributor,
/// and whether its brand's iOS app can be reached.
pub async fn push_config(AxState(hub): AxState<State>, caller: Caller) -> Json<Value> {
    Json(json!({
        "webpush": hub.vapid_public.as_ref().map(|k| json!({"vapid_public_key": k, "allowed_origins": hub.cfg.webpush.as_ref().map(|w| w.allowed_origins.clone()).unwrap_or_default()})),
        "apns": hub.cfg.apns.iter().any(|a| a.tenant == caller.user.tenant_id),
    }))
}

/// A message from the Telegram watcher: the same shape the desk's
/// `/signals/inbound` takes. The route's guard checks the ingest token.
pub async fn ingest(
    AxState(hub): AxState<State>,
    Json(msg): Json<Inbound>,
) -> ApiResult<Json<crate::hub::IngestResult>> {
    Ok(Json(hub.ingest(msg).await?))
}

/// The watcher's pinned posts for one channel: the whole set, replacing
/// what the hub held (pins.rs). Never read as a trade.
pub async fn ingest_pins(
    AxState(hub): AxState<State>,
    Json(input): Json<crate::pins::PinsIn>,
) -> ApiResult<Json<Value>> {
    if input.channel_id <= crate::ops::PLATFORM_IDS_FROM {
        return Ok(Json(json!({"ok": true, "stored": 0})));
    }
    let c = hub.db.lock().unwrap();
    let stored = crate::pins::replace(&c, &input, hub.now_ms())?;
    Ok(Json(json!({"ok": true, "stored": stored})))
}

/// Every capability there is, so an owner's role editor can list them.
pub async fn capability_list(_caller: Caller) -> Json<Value> {
    let list: Vec<Value> = Cap::ALL
        .iter()
        .map(|c| json!({"name": c.name(), "scope": c.scope(), "description": c.describe()}))
        .collect();
    Json(json!({"capabilities": list}))
}

/// What the caller may do now, so an app shows only the admin screens they
/// can use. Read from the database, not the token.
pub async fn my_capabilities(
    AxState(hub): AxState<State>,
    caller: Caller,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let caps = store::caps_of_user(&c, &caller.user)?;
    let tenant = store::tenant(&c, &caller.user.tenant_id)?;
    let platform = tenant.as_ref().is_some_and(|t| t.platform);
    Ok(Json(json!({
        "tenant": tenant,
        "member_id": caller.user.id.to_string(),
        "role": caller.user.role,
        "role_name": caller.user.role_name,
        "owner": caller.user.is_owner(),
        "capabilities": caps,
        // Holders of tenants.manage may act inside any brand with X-Tenant.
        "acts_on_other_brands": platform && caps.contains(&Cap::TenantsManage),
        "platform_capabilities": caps.iter().filter(|c| c.scope() == Scope::Platform).collect::<Vec<_>>(),
    })))
}

#[derive(serde::Deserialize)]
pub struct RecordQuery {
    #[serde(default = "thirty")]
    days: i64,
}

fn thirty() -> i64 {
    30
}

/// How the calls of each channel the caller receives turned out, followed on
/// the desk's live prices: an estimate of the channel, not of any account.
pub async fn channel_records(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<RecordQuery>,
) -> ApiResult<Json<Value>> {
    let days = q.days.clamp(1, 365);
    let c = hub.db.lock().unwrap();
    let channels = crate::entitle::channels_for(&c, caller.user.id)?;
    let since = hub.now_ms() - days * 86_400_000;
    let records = crate::outcomes::records(&c, &channels, since)?;
    Ok(Json(json!({
        "days": days,
        "records": records,
        "note": "Followed on mid prices every 5 seconds: a stop or target touched for less than that, and the spread, are missed.",
    })))
}

#[derive(serde::Deserialize)]
pub struct BarsQuery {
    symbol: String,
    tf: String,
    #[serde(default = "five_hundred")]
    count: u32,
    before: Option<i64>,
}

fn five_hundred() -> u32 {
    500
}

/// Chart history for any signed-in user, from the desk's store.
#[derive(Deserialize)]
pub struct CalendarQuery {
    #[serde(default)]
    symbol: String,
}

/// The week's economic releases. With a symbol, also how many minutes away the
/// nearest one that moves it is: `nearest` is null while no calendar has been
/// fetched, so nobody reads "unknown" as "no news".
pub async fn calendar(
    AxState(hub): AxState<State>,
    _caller: Caller,
    Query(q): Query<CalendarQuery>,
) -> ApiResult<Json<Value>> {
    if q.symbol.len() > 40 {
        return Err(ApiError::bad("symbol: 40 characters at most"));
    }
    let now = hub.now_ms() / 1000;
    let snap = hub.news.snapshot_at(hub.now_ms());
    let mut out = snap.json(now);
    let nearest = snap
        .calendar
        .as_ref()
        .filter(|_| !q.symbol.is_empty())
        .map(|c| {
            let minutes = |high| c.minutes_to(&q.symbol, high, now as f64);
            json!({ "high": minutes(true), "any": minutes(false) })
        });
    out["nearest"] = json!(nearest);
    Ok(Json(out))
}

pub async fn market_bars(
    AxState(hub): AxState<State>,
    _caller: Caller,
    Query(q): Query<BarsQuery>,
) -> Response {
    let ok = |s: &str| {
        !s.is_empty()
            && s.len() <= 20
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
    };
    if !ok(&q.symbol) || !ok(&q.tf) {
        return (StatusCode::BAD_REQUEST, "bad symbol or timeframe").into_response();
    }
    let mut query = format!(
        "symbol={}&tf={}&count={}",
        q.symbol,
        q.tf,
        q.count.clamp(1, 5000)
    );
    if let Some(b) = q.before {
        query.push_str(&format!("&before={b}"));
    }
    match hub.market_bars(&query).await {
        Ok((200, body)) => ([(header::CONTENT_TYPE, "application/json")], body).into_response(),
        Ok((status, _)) => {
            (StatusCode::BAD_GATEWAY, format!("desk answered {status}")).into_response()
        }
        Err(e) => (StatusCode::BAD_GATEWAY, e).into_response(),
    }
}

/// Public read-only reference bars for Guest / Paper Chart mode (limited to safe
/// reference symbols & capped at 500 bars). Strictly decoupled from the owner's
/// personal `gd-desk` broker session unless `market_data.allow_desk_public_fallback`
/// is explicitly enabled.
pub async fn public_market_bars(
    AxState(hub): AxState<State>,
    Query(q): Query<BarsQuery>,
) -> Response {
    let sym = q.symbol.trim().to_ascii_uppercase();
    let tf = q.tf.trim().to_ascii_uppercase();
    let allowed = matches!(
        sym.as_str(),
        "XAUUSD"
            | "GOLD"
            | "XAGUSD"
            | "BTCUSD"
            | "ETHUSD"
            | "EURUSD"
            | "GBPUSD"
            | "USDJPY"
            | "GBPJPY"
            | "AUDUSD"
            | "USDCAD"
            | "EURJPY"
            | "US30"
            | "NAS100"
            | "SP500"
            | "SPX500"
            | "GER40"
            | "UK100"
            | "USOIL"
    );
    let tf_ok = !tf.is_empty() && tf.len() <= 8 && tf.chars().all(|c| c.is_ascii_alphanumeric());
    if !allowed || !tf_ok {
        return (StatusCode::BAD_REQUEST, "public preview supports XAUUSD, XAGUSD, BTCUSD, ETHUSD, EURUSD, GBPUSD, USDJPY, GBPJPY, AUDUSD, USDCAD, EURJPY, US30, NAS100, SP500, GER40, USOIL").into_response();
    }
    let count = q.count.clamp(1, 500);
    if hub.cfg.market_data.allow_desk_public_fallback {
        let mut query = format!("symbol={sym}&tf={tf}&count={count}");
        if let Some(b) = q.before {
            query.push_str(&format!("&before={b}"));
        }
        return match hub.market_bars(&query).await {
            Ok((200, body)) => ([(header::CONTENT_TYPE, "application/json")], body).into_response(),
            Ok((status, _)) => {
                (StatusCode::BAD_GATEWAY, format!("desk answered {status}")).into_response()
            }
            Err(e) => (StatusCode::BAD_GATEWAY, e).into_response(),
        };
    }

    // Standalone public/commercial bars with 30s in-memory cache (never touches personal gd-desk).
    let canon = match sym.as_str() {
        "GOLD" => "XAUUSD",
        "SP500" => "SPX500",
        other => other,
    };
    let cache_key = format!("{canon}:{tf}:{count}");
    let now_ms = hub.now_ms();
    if let Some((at_ms, cached)) = hub.public_bars_cache.lock().unwrap().get(&cache_key) {
        if now_ms - *at_ms < 30_000 {
            return ([(header::CONTENT_TYPE, "application/json")], cached.clone()).into_response();
        }
    }

    match fetch_standalone_public_bars(&hub.http, canon, &tf, count as usize).await {
        Ok(bars) if !bars.is_empty() => {
            let body = serde_json::to_string(&bars).unwrap_or_else(|_| "[]".into());
            {
                let mut cache = hub.public_bars_cache.lock().unwrap();
                if cache.len() > 256 {
                    cache.retain(|_, (at, _)| now_ms - *at < 30_000);
                }
                cache.insert(cache_key, (now_ms, body.clone()));
            }
            ([(header::CONTENT_TYPE, "application/json")], body).into_response()
        }
        Ok(_) => (
            StatusCode::BAD_GATEWAY,
            "no public market candles available",
        )
            .into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, e).into_response(),
    }
}

async fn fetch_standalone_public_bars(
    http: &reqwest::Client,
    symbol: &str,
    tf: &str,
    count: usize,
) -> Result<Vec<Value>, String> {
    // 1. Coinbase Exchange public candles for 24/7 crypto
    if matches!(symbol, "BTCUSD" | "ETHUSD") {
        let pair = if symbol == "BTCUSD" {
            "BTC-USD"
        } else {
            "ETH-USD"
        };
        let gran = match tf {
            "M1" => 60,
            "M5" => 300,
            "M15" | "M30" => 900,
            "H1" | "H4" => 3600,
            "D1" => 86400,
            _ => 900,
        };
        // Coinbase has no 30-minute or 4-hour candles: those are built here from shorter ones,
        // over enough pages of 300 to keep a useful history.
        let pages = match tf {
            "M30" => 2,
            "H4" => 4,
            // One page is 300 with the candle still being drawn, so 300 finished ones need a second.
            _ if count >= 300 => 2,
            _ => 1,
        };
        let mut rows: Vec<Vec<f64>> = Vec::new();
        for page in 0..pages {
            let mut url = format!(
                "https://api.exchange.coinbase.com/products/{pair}/candles?granularity={gran}"
            );
            if let Some(oldest) = rows
                .iter()
                .filter_map(|r| r.first())
                .map(|t| *t as i64)
                .min()
                .filter(|_| page > 0)
            {
                url += &format!("&start={}&end={}", oldest - 300 * gran, oldest - gran);
            }
            let got = async {
                let resp = http
                    .get(&url)
                    .header("User-Agent", "talyon-hub/1.0")
                    .send()
                    .await
                    .map_err(|e| format!("coinbase candles: {e}"))?;
                resp.json::<Vec<Vec<f64>>>()
                    .await
                    .map_err(|e| format!("coinbase parse: {e}"))
            }
            .await;
            match got {
                Ok(more) if more.is_empty() => break,
                Ok(more) => rows.extend(more),
                Err(e) if page == 0 => return Err(e),
                Err(_) => break,
            }
        }
        let mut bars: Vec<(i64, Value)> = rows
            .into_iter()
            .filter_map(|r| {
                if r.len() < 5 { return None; }
                let (t, lo, hi, op, cl) = (r[0] as i64, r[1], r[2], r[3], r[4]);
                let vol = r.get(5).copied().unwrap_or(0.0);
                if !(op > 0.0 && hi > 0.0 && lo > 0.0 && cl > 0.0) { return None; }
                Some((t, json!({ "time": t, "open": op, "high": hi, "low": lo, "close": cl, "volume": vol })))
            })
            .collect();
        bars.sort_by_key(|(t, _)| *t);
        bars.dedup_by_key(|(t, _)| *t);
        let mut out = merge_bars(bars.into_iter().map(|(_, v)| v).collect(), tf);
        if out.len() > count {
            out = out.split_off(out.len() - count);
        }
        return Ok(out);
    }

    // 2. Kraken public OHLC candles for Spot Gold (PAXG/USD) & FX Majors so historical
    //    candles match the live Kraken v2 WebSocket ticks to the exact cent/pip 24/7.
    //    Falls through cleanly to Yahoo Finance v8 if Kraken returns an error or empty data.
    if let Some(kraken_pair) = match symbol {
        "XAUUSD" => Some("PAXGUSD"),
        "EURUSD" => Some("EURUSD"),
        "GBPUSD" => Some("GBPUSD"),
        "AUDUSD" => Some("AUDUSD"),
        "USDCAD" => Some("USDCAD"),
        _ => None,
    } {
        let interval = match tf {
            "M1" => 1,
            "M5" => 5,
            "M15" => 15,
            "M30" => 30,
            "H1" => 60,
            "H4" => 240,
            "D1" => 1440,
            _ => 15,
        };
        let url =
            format!("https://api.kraken.com/0/public/OHLC?pair={kraken_pair}&interval={interval}");
        if let Ok(resp) = http
            .get(&url)
            .header("User-Agent", "talyon-hub/1.0")
            .send()
            .await
        {
            if let Ok(v) = resp.json::<Value>().await {
                if let Some(obj) = v["result"].as_object() {
                    if let Some(rows) = obj
                        .iter()
                        .find(|(k, _)| k.as_str() != "last")
                        .and_then(|(_, val)| val.as_array())
                    {
                        let mut out = Vec::with_capacity(rows.len());
                        for r in rows {
                            let Some(arr) = r.as_array() else { continue };
                            if arr.len() < 7 {
                                continue;
                            }
                            let Some(t) = arr[0].as_i64() else { continue };
                            let parse = |idx: usize| {
                                arr.get(idx).and_then(|x| {
                                    x.as_str()
                                        .and_then(|s| s.parse::<f64>().ok())
                                        .or_else(|| x.as_f64())
                                })
                            };
                            let (Some(op), Some(hi), Some(lo), Some(cl)) =
                                (parse(1), parse(2), parse(3), parse(4))
                            else {
                                continue;
                            };
                            if !(op.is_finite()
                                && hi.is_finite()
                                && lo.is_finite()
                                && cl.is_finite()
                                && op > 0.0)
                            {
                                continue;
                            }
                            let vol = parse(6).unwrap_or(0.0);
                            out.push(json!({ "time": t, "open": op, "high": hi, "low": lo, "close": cl, "volume": vol }));
                        }
                        if !out.is_empty() {
                            if out.len() > count {
                                out = out.split_off(out.len() - count);
                            }
                            return Ok(out);
                        }
                    }
                }
            }
        }
    }

    // 3. Yahoo Finance v8 public chart candles for Silver, Yen crosses, Indices, Oil & fallback
    let ticker = match symbol {
        // Gold's stream is spot; Yahoo only has the future, tens of dollars away.
        "XAUUSD" => return Err("gold candles are unavailable right now".into()),
        "XAGUSD" => "SI=F",
        "EURUSD" => "EURUSD=X",
        "GBPUSD" => "GBPUSD=X",
        "USDJPY" => "JPY=X",
        "GBPJPY" => "GBPJPY=X",
        "AUDUSD" => "AUDUSD=X",
        "USDCAD" => "CAD=X",
        "EURJPY" => "EURJPY=X",
        "US30" => "%5EDJI",
        "NAS100" => "%5ENDX",
        "SPX500" => "%5EGSPC",
        "GER40" => "%5EGDAXI",
        "UK100" => "%5EFTSE",
        "USOIL" => "CL=F",
        _ => return Err("unsupported public symbol".into()),
    };
    let (interval, range) = match tf {
        "M1" => ("1m", "1d"),
        "M5" => ("5m", "5d"),
        "M15" => ("15m", "5d"),
        "M30" => ("30m", "1mo"),
        "H1" => ("60m", "1mo"),
        "H4" => ("60m", "3mo"),
        "D1" => ("1d", "1y"),
        _ => ("15m", "5d"),
    };
    let url = format!(
        "https://query1.finance.yahoo.com/v8/finance/chart/{ticker}?interval={interval}&range={range}"
    );
    let resp = http
        .get(&url)
        .header("User-Agent", "Mozilla/5.0")
        .send()
        .await
        .map_err(|e| format!("market bars fetch: {e}"))?;
    let v: Value = resp
        .json()
        .await
        .map_err(|e| format!("market bars parse: {e}"))?;
    let res = &v["chart"]["result"][0];
    let times = res["timestamp"]
        .as_array()
        .ok_or_else(|| "missing timestamps".to_string())?;
    let q0 = &res["indicators"]["quote"][0];
    let opens = q0["open"]
        .as_array()
        .ok_or_else(|| "missing opens".to_string())?;
    let highs = q0["high"]
        .as_array()
        .ok_or_else(|| "missing highs".to_string())?;
    let lows = q0["low"]
        .as_array()
        .ok_or_else(|| "missing lows".to_string())?;
    let closes = q0["close"]
        .as_array()
        .ok_or_else(|| "missing closes".to_string())?;
    let vols = q0["volume"].as_array();

    let mut out = Vec::with_capacity(times.len());
    for i in 0..times.len() {
        let Some(t) = times[i].as_i64() else { continue };
        let (Some(op), Some(hi), Some(lo), Some(cl)) = (
            opens.get(i).and_then(|x| x.as_f64()),
            highs.get(i).and_then(|x| x.as_f64()),
            lows.get(i).and_then(|x| x.as_f64()),
            closes.get(i).and_then(|x| x.as_f64()),
        ) else {
            continue;
        };
        if !(op.is_finite() && hi.is_finite() && lo.is_finite() && cl.is_finite() && op > 0.0) {
            continue;
        }
        let vol = vols
            .and_then(|a| a.get(i))
            .and_then(|x| x.as_f64())
            .unwrap_or(0.0);
        out.push(
            json!({ "time": t, "open": op, "high": hi, "low": lo, "close": cl, "volume": vol }),
        );
    }
    let mut out = if tf == "H4" { merge_bars(out, tf) } else { out };
    if out.len() > count {
        out = out.split_off(out.len() - count);
    }
    Ok(out)
}

/// Builds 30-minute and 4-hour candles from shorter ones in time order; other lengths pass through.
fn merge_bars(bars: Vec<Value>, tf: &str) -> Vec<Value> {
    let step = match tf {
        "M30" => 1800,
        "H4" => 14400,
        _ => return bars,
    };
    let mut out: Vec<Value> = Vec::new();
    for b in bars {
        let Some(t) = b["time"].as_i64() else {
            continue;
        };
        let start = t - t.rem_euclid(step);
        match out.last_mut() {
            Some(last) if last["time"].as_i64() == Some(start) => {
                let f = |v: &Value| v.as_f64().unwrap_or(0.0);
                last["high"] = json!(f(&last["high"]).max(f(&b["high"])));
                last["low"] = json!(f(&last["low"]).min(f(&b["low"])));
                last["volume"] = json!(f(&last["volume"]) + f(&b["volume"]));
                last["close"] = b["close"].clone();
            }
            _ => {
                let mut b = b;
                b["time"] = json!(start);
                out.push(b)
            }
        }
    }
    out
}

#[cfg(test)]
mod bar_tests {
    use super::*;

    #[test]
    fn four_hour_candles_are_built_from_hours_on_the_clock() {
        let bar = |h: i64, o: f64, hi: f64, lo: f64, c: f64| json!({"time": h * 3600, "open": o, "high": hi, "low": lo, "close": c, "volume": 1.0});
        let out = merge_bars(
            vec![
                bar(3, 1.0, 2.0, 0.5, 1.5),
                bar(4, 5.0, 6.0, 4.0, 5.5),
                bar(5, 5.5, 9.0, 3.0, 8.0),
            ],
            "H4",
        );
        assert_eq!(
            out,
            vec![
                json!({"time": 0, "open": 1.0, "high": 2.0, "low": 0.5, "close": 1.5, "volume": 1.0}),
                json!({"time": 14400, "open": 5.0, "high": 9.0, "low": 3.0, "close": 8.0, "volume": 2.0}),
            ]
        );
        assert_eq!(merge_bars(vec![bar(3, 1.0, 2.0, 0.5, 1.5)], "H1").len(), 1);
    }
}

/// Read standalone public/commercial quotes (physically isolated from `gd-desk` unless opted in).
fn public_only_quotes(
    hub: &State,
    now_ms: i64,
) -> std::collections::HashMap<String, crate::signal::LiveQuote> {
    hub.public_market_quotes(now_ms)
}

/// `GET /v1/public/market/quotes`: free, anonymous snapshot of live Bid/Ask quotes
/// across all 15 core multi-asset markets (strictly decoupled from personal gd-desk).
pub async fn public_market_quotes(AxState(hub): AxState<State>) -> Json<Value> {
    let now_ms = hub.now_ms();
    let live = public_only_quotes(&hub, now_ms);
    let symbols = crate::paper::quotes_json(&live);
    Json(json!({ "symbols": symbols, "server_ms": now_ms }))
}

/// `GET /v1/public/market/ticks`: free, anonymous real-time tick-by-tick SSE stream
/// pushing an immediate `snapshot` of all 15 markets followed by live `tick` frames
/// from standalone public/commercial market feeds (decoupled from personal gd-desk).
pub async fn public_market_ticks(
    AxState(hub): AxState<State>,
) -> axum::response::Sse<
    impl futures::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
> {
    use axum::response::sse::{Event, KeepAlive, Sse};
    use futures::StreamExt;
    use tokio_stream::wrappers::BroadcastStream;

    let now_ms = hub.now_ms();
    let allow_desk = hub.cfg.market_data.allow_desk_public_fallback;
    let rx = if allow_desk {
        hub.refs.subscribe_ticks()
    } else {
        hub.public_refs.subscribe_ticks()
    };
    let live = public_only_quotes(&hub, now_ms);
    let snap = crate::paper::quotes_json(&live);
    let first = futures::stream::once(async move {
        Ok::<Event, std::convert::Infallible>(
            Event::default()
                .event("snapshot")
                .data(json!({ "symbols": snap, "server_ms": now_ms }).to_string()),
        )
    });
    let live_stream = BroadcastStream::new(rx).filter_map(move |item| async move {
        match item {
            Ok(tick) => {
                if !allow_desk && tick.source == "live_broker_feed" {
                    return None;
                }
                serde_json::to_string(&tick).ok().map(|data| {
                    Ok::<Event, std::convert::Infallible>(Event::default().event("tick").data(data))
                })
            }
            Err(_) => None,
        }
    });
    Sse::new(first.chain(live_stream)).keep_alive(
        KeepAlive::new()
            .interval(std::time::Duration::from_secs(15))
            .text("keepalive"),
    )
}

/// A phone's timings for the last minute.
pub async fn speed_report(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(r): Json<crate::speed::Report>,
) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    crate::speed::record_report(&c, caller.user.id, &r, hub.now_ms())?;
    Ok(Json(json!({"ok": true})))
}

/// A batch of what the caller's phone saw (crate::device_logs).
pub async fn device_logs(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(b): Json<crate::device_logs::Batch>,
) -> ApiResult<Json<Value>> {
    super::journal::limit(&hub.limits.device_logs_user, &caller, "log uploads")?;
    if b.logs.len() > crate::device_logs::MAX_BATCH {
        return Err(ApiError::bad(format!(
            "send at most {} rows at once",
            crate::device_logs::MAX_BATCH
        )));
    }
    let c = hub.db.lock().unwrap();
    let stored =
        crate::device_logs::record(&c, &caller.user.tenant_id, caller.user.id, &b, hub.now_ms())?;
    Ok(Json(json!(stored)))
}

fn lease_refused(e: crate::account_lease::Refused) -> ApiError {
    match e {
        crate::account_lease::Refused::Bad(m) => ApiError::bad(m),
    }
}

fn lease_body(body: &axum::body::Bytes) -> ApiResult<crate::account_lease::LeaseIn> {
    serde_json::from_slice(body)
        .map_err(|_| ApiError::bad("expected {login, server, device_id, device_name?}"))
}

/// Take the account's lease for the caller's device when it arms, or renew
/// it while it stays armed (crate::account_lease). `granted: false` names
/// the device that holds it.
pub async fn lease_take(
    AxState(hub): AxState<State>,
    caller: Caller,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    use crate::account_lease::{self as lease, Taken};
    super::journal::limit(&hub.limits.lease_user, &caller, "account lease calls")?;
    let input = lease_body(&body)?;
    let now = hub.now_ms();
    let c = hub.db.lock().unwrap();
    let taken = lease::take(&c, &caller.user.tenant_id, caller.user.id, &input, now)?
        .map_err(lease_refused)?;
    let (granted, held) = match taken {
        Taken::Granted(l) => (true, l),
        Taken::Held(l) => (false, l),
    };
    let disarm = granted && hub.disarm_asks.asked(&caller.user.tenant_id, &held);
    Ok(Json(
        json!({"granted": granted, "disarm": disarm, "lease": held, "now_ms": now, "heartbeat_ms": lease::HEARTBEAT_MS, "ttl_ms": lease::TTL_MS}),
    ))
}

/// Give the lease up when the caller's device disarms.
pub async fn lease_release(
    AxState(hub): AxState<State>,
    caller: Caller,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    super::journal::limit(&hub.limits.lease_user, &caller, "account lease calls")?;
    let input = lease_body(&body)?;
    let c = hub.db.lock().unwrap();
    let released =
        crate::account_lease::release(&c, &caller.user.tenant_id, caller.user.id, &input)?
            .map_err(lease_refused)?;
    if released {
        hub.disarm_asks
            .clear(&caller.user.tenant_id, input.login, &input.server);
    }
    Ok(Json(json!({"released": released})))
}

#[derive(serde::Deserialize)]
pub struct LeasesQuery {
    #[serde(default)]
    device_id: String,
}

/// What trades for the caller now, on any of their devices.
pub async fn leases_mine(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(query): Query<LeasesQuery>,
) -> ApiResult<Json<Value>> {
    super::journal::limit(&hub.limits.lease_user, &caller, "account lease calls")?;
    let now = hub.now_ms();
    let held = {
        let c = hub.db.lock().unwrap();
        crate::account_lease::held_by(
            &c,
            &caller.user.tenant_id,
            caller.user.id,
            query.device_id.trim(),
            now,
        )?
    };
    let leases: Vec<Value> = held
        .iter()
        .map(|l| {
            let mut v = json!(l);
            v["disarming"] = json!(hub.disarm_asks.asked(&caller.user.tenant_id, l));
            v
        })
        .collect();
    Ok(Json(json!({"leases": leases, "now_ms": now})))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DisarmIn {
    login: i64,
    server: String,
}

/// Asks the caller's device that trades an account to disarm it. The device
/// does it and gives its lease up; until then the lease shows `disarming`.
pub async fn lease_disarm(
    AxState(hub): AxState<State>,
    caller: Caller,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    super::journal::limit(&hub.limits.lease_user, &caller, "account lease calls")?;
    let ask: DisarmIn =
        serde_json::from_slice(&body).map_err(|_| ApiError::bad("expected {login, server}"))?;
    let server = crate::account_lease::server_key(&ask.server);
    let held = {
        let c = hub.db.lock().unwrap();
        crate::account_lease::held_by(&c, &caller.user.tenant_id, caller.user.id, "", hub.now_ms())?
    };
    let Some(lease) = held
        .into_iter()
        .find(|l| l.login == ask.login && l.server == server)
    else {
        return Ok(Json(json!({"asked": false})));
    };
    hub.disarm_asks.ask(&caller.user.tenant_id, &lease);
    let notice =
        json!({"type": "account_disarm", "login": lease.login, "server": lease.server}).to_string();
    hub.fanout.deliver(
        &[caller.user.id],
        crate::fanout::Frame::Notice("account_disarm", std::sync::Arc::from(notice)),
    );
    Ok(Json(json!({"asked": true})))
}

/// Which device holds an account's lease now, if any.
pub async fn lease_holder(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(query): Query<crate::account_lease::AccountQuery>,
) -> ApiResult<Json<Value>> {
    super::journal::limit(&hub.limits.lease_user, &caller, "account lease calls")?;
    let now = hub.now_ms();
    let c = hub.db.lock().unwrap();
    let held =
        crate::account_lease::holder(&c, &caller.user.tenant_id, caller.user.id, &query, now)?
            .map_err(lease_refused)?;
    Ok(Json(json!({"lease": held, "now_ms": now})))
}

#[derive(Deserialize)]
pub struct Mt5ServerSearchQuery {
    #[serde(default)]
    q: String,
}

/// `GET /v1/mt5/servers?q=<broker or server name>`: MT5 brokers and the
/// servers each one runs, so an account is added by picking and not typing.
///
/// `brokers` groups the servers by company, best match first; `servers` is the
/// same list flat. Without `q`, only `suggested` is filled: brokers to offer
/// before anything is typed, each with the `query` that finds its servers.
pub async fn mt5_servers(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(query): Query<Mt5ServerSearchQuery>,
) -> ApiResult<Json<Value>> {
    if !hub
        .limits
        .mt5_search_user
        .allow(&caller.user.id.to_string())
    {
        return Err(ApiError::too_many());
    }
    let found = hub.mt5_directory.search(&query.q).await;
    let servers: Vec<_> = found.brokers.iter().flat_map(|b| &b.servers).collect();
    let suggested: Vec<Value> = if query.q.trim().is_empty() {
        crate::mt5_directory::SUGGESTED
            .iter()
            .map(|(name, query)| json!({"name": name, "query": query}))
            .collect()
    } else {
        Vec::new()
    };
    Ok(Json(json!({
        "servers": servers,
        "brokers": found.brokers,
        "truncated": found.truncated,
        "suggested": suggested,
    })))
}

/// Internal helper for `/v1/ai/*` handlers: fetch live OHLC bars as `talyon_core::model::Bar`
/// reusing the hub's 30s in-memory public cache (or desk fallback when enabled).
pub(crate) async fn fetch_bars_for_ai(
    hub: &crate::hub::Hub,
    symbol: &str,
    tf: &str,
    count: usize,
) -> Vec<talyon_core::model::Bar> {
    let sym = symbol.trim().to_ascii_uppercase();
    let canon = match sym.as_str() {
        "GOLD" => "XAUUSD",
        "SP500" => "SPX500",
        other => other,
    };
    let count = count.clamp(30, 500);
    let parse_bars = |vals: &[Value]| -> Vec<talyon_core::model::Bar> {
        vals.iter()
            .filter_map(|v| {
                Some(talyon_core::model::Bar {
                    time: v.get("time")?.as_i64()?,
                    open: v.get("open")?.as_f64()?,
                    high: v.get("high")?.as_f64()?,
                    low: v.get("low")?.as_f64()?,
                    close: v.get("close")?.as_f64()?,
                    volume: v.get("volume").and_then(|x| x.as_f64()).unwrap_or(1.0),
                })
            })
            .collect()
    };

    if hub.cfg.market_data.allow_desk_public_fallback {
        let query = format!("symbol={canon}&tf={tf}&count={count}");
        if let Ok((200, body)) = hub.market_bars(&query).await {
            if let Ok(vals) = serde_json::from_str::<Vec<Value>>(&body) {
                let bars = parse_bars(&vals);
                if !bars.is_empty() {
                    return bars;
                }
            }
        }
    }

    let cache_key = format!("{canon}:{tf}:{count}");
    let now_ms = hub.now_ms();
    if let Some((at_ms, cached)) = hub.public_bars_cache.lock().unwrap().get(&cache_key) {
        if now_ms - *at_ms < 30_000 {
            if let Ok(vals) = serde_json::from_str::<Vec<Value>>(cached) {
                return parse_bars(&vals);
            }
        }
    }

    // The public feeds answer any other timeframe with 15-minute candles.
    if !matches!(tf, "M1" | "M5" | "M15" | "M30" | "H1" | "H4" | "D1") {
        return Vec::new();
    }
    if let Ok(vals) = fetch_standalone_public_bars(&hub.http, canon, tf, count).await {
        if !vals.is_empty() {
            if let Ok(body) = serde_json::to_string(&vals) {
                let mut cache = hub.public_bars_cache.lock().unwrap();
                if cache.len() > 256 {
                    cache.retain(|_, (at, _)| now_ms - *at < 30_000);
                }
                cache.insert(cache_key, (now_ms, body));
            }
            return parse_bars(&vals);
        }
    }
    Vec::new()
}
