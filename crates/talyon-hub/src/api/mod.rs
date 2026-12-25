//! The HTTP surface. Routes are listed in docs/HUB.md.
//!
//! Every route is registered through [`Routes::add`] with the access it
//! needs, and that declaration *is* the guard: a layer on the route checks
//! it before the handler runs.
//!
//! - `Public`: no sign-in (health, branding, sign-in itself, the admin page).
//! - `Ingest`: the watcher's ingest token.
//! - `SelfUser`: any signed-in user acting on their own things.
//! - `Cap(c)`: a signed-in user whose role holds capability `c` now, read
//!   from the database on this request. The layer also settles which tenant
//!   the request acts on: the caller's own, or -- for a holder of
//!   `tenants.manage` in the platform tenant -- the one named in `X-Tenant`.
//!
//! Handlers read the result as a [`Caller`] or an [`Actor`]; they never
//! authenticate for themselves. A test enumerates [`Routes::table`] and fails
//! on any route that is not `Cap` unless it is on an explicit allowlist.

mod access_tokens;
mod account_config;
mod admin;
mod affiliates;
pub(crate) mod ai_desk;
pub(crate) mod auth;
mod brand;
mod chart_workspace;
mod charts;
mod companies;
mod computers;
mod cors;
mod journal;
mod live;
mod mcp;
mod me;
mod meetups;
mod members;
mod orderflow;
mod paper;
mod partners;
mod platform;
mod price_alerts;
mod privacy;
mod scripts;
mod security;
pub mod site;
mod social;
mod stream;
mod telegram_traders;
pub mod telemetry;
mod traders;
mod trading;
mod training;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, FromRequestParts, Request, State as AxState};
use axum::handler::Handler;
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, patch, post, put};
use axum::{Json, Router};
use serde_json::json;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{
    DefaultPredicate, NotForContentType, Predicate, SizeAbove,
};

use crate::auth::Claims;
use crate::caps::{self, Cap, Scope};
use crate::hub::Hub;
use crate::store::{self, User};

pub type State = Arc<Hub>;

/// What a route needs. See the module docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Public,
    Ingest,
    SelfUser,
    /// A member's access token (access_tokens.rs), never a session.
    Token,
    Cap(Cap),
}

/// The router, and the table of what every route declared.
pub struct Routes {
    hub: State,
    router: Router<State>,
    pub table: Vec<(Method, &'static str, Access)>,
}

impl Routes {
    fn new(hub: State) -> Self {
        Self {
            hub,
            router: Router::new(),
            table: Vec::new(),
        }
    }

    fn add<H, T>(mut self, method: Method, path: &'static str, access: Access, handler: H) -> Self
    where
        H: Handler<T, State>,
        T: 'static,
    {
        let route: MethodRouter<State> = match method.as_str() {
            "GET" => get(handler),
            "POST" => post(handler),
            "PUT" => put(handler),
            "PATCH" => patch(handler),
            "DELETE" => delete(handler),
            m => panic!("unsupported method {m}"),
        };
        let route = match access {
            Access::Public => route,
            _ => route.route_layer(middleware::from_fn_with_state(
                (self.hub.clone(), access),
                guard,
            )),
        };
        let route = if path == "/v1/trading/core/*path" && method == Method::POST {
            route.layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024))
        } else {
            route
        };
        self.router = self.router.route(path, route);
        self.table.push((method, path, access));
        self
    }

    pub fn into_router(self) -> Router {
        // The brand websites answer what no route does; see `site`.
        self.router
            .fallback(site::fallback)
            .layer(middleware::from_fn_with_state(
                self.hub.clone(),
                cors::installed,
            ))
            .layer(axum::extract::DefaultBodyLimit::max(2 * 1024 * 1024))
            .layer(compression())
            .with_state(self.hub)
    }
}

/// Gzip for replies over a packet or so. The members' edge is an ocean away
/// from the hub, and each doubling of a reply beyond the first 14 KB costs
/// another round trip. Never event streams (they must not wait in a
/// compressor), nor images, app packages and archives (compressed already).
fn compression() -> tower_http::compression::CompressionLayer<impl Predicate> {
    CompressionLayer::new().compress_when(
        DefaultPredicate::new()
            .and(SizeAbove::new(1024))
            .and(NotForContentType::const_new(
                "application/vnd.android.package-archive",
            ))
            .and(NotForContentType::const_new("application/octet-stream"))
            .and(NotForContentType::const_new("application/zip"))
            .and(NotForContentType::const_new(
                "application/vnd.debian.binary-package",
            ))
            .and(NotForContentType::const_new("application/x-rpm"))
            .and(NotForContentType::const_new(
                "application/x-apple-diskimage",
            ))
            .and(NotForContentType::const_new(
                "application/vnd.microsoft.portable-executable",
            ))
            .and(NotForContentType::const_new("font/")),
    )
}

pub fn router(hub: Arc<Hub>) -> Router {
    routes(hub).into_router()
}

/// Every route with its declared access.
pub fn routes(hub: Arc<Hub>) -> Routes {
    use crate::caps::Cap as C;
    use Access::{Ingest, Public, SelfUser};
    let cap = Access::Cap;
    let (g, p, u, pa, d) = (
        Method::GET,
        Method::POST,
        Method::PUT,
        Method::PATCH,
        Method::DELETE,
    );
    Routes::new(hub)
        .add(g.clone(), "/health", Public, || async {
            Json(json!({"ok": true, "service": "talyon-hub"}))
        })
        .add(g.clone(), "/admin", Public, admin::page)
        .add(g.clone(), "/v1/site", Public, site::site)
        .add(g.clone(), "/v1/tls/check", Public, site::tls_check)
        .add(g.clone(), "/v1/tenants/:tenant", Public, brand::brand)
        .add(g.clone(), "/v1/tenants/:tenant/logo", Public, brand::logo)
        .add(
            g.clone(),
            "/v1/app/:tenant/latest.json",
            Public,
            brand::app_feed,
        )
        .add(g.clone(), "/v1/app/:tenant/app.apk", Public, brand::app_apk)
        .add(
            g.clone(),
            "/v1/app/:tenant/patch/:file",
            Public,
            brand::app_patch,
        )
        .add(
            g.clone(),
            "/v1/app/:tenant/test/:file",
            cap(C::AppTestBuilds),
            brand::native_test,
        )
        .add(
            g.clone(),
            "/v1/app/:tenant/rn/stable/:file",
            Public,
            brand::rn_stable,
        )
        .add(
            g.clone(),
            "/v1/app/:tenant/rn/test/:file",
            cap(C::AppTestBuilds),
            brand::rn_test,
        )
        .add(g.clone(), "/v1/models/:file", Public, brand::model_file)
        .add(
            g.clone(),
            "/v1/models/markets/:file",
            Public,
            brand::market_model_file,
        )
        .add(g.clone(), "/v1/ai/models", SelfUser, ai_desk::list_models)
        .add(g.clone(), "/v1/ai/scan", SelfUser, ai_desk::scan_markets)
        .add(g.clone(), "/v1/ai/record", SelfUser, ai_desk::record)
        .add(p.clone(), "/v1/ai/decide", SelfUser, ai_desk::decide)
        .add(p.clone(), "/v1/ai/ask", SelfUser, ai_desk::ask)
        .add(p.clone(), "/v1/ai/route", SelfUser, ai_desk::route)
        .add(
            p.clone(),
            "/v1/ai/paper-execute",
            SelfUser,
            ai_desk::paper_execute,
        )
        .add(g.clone(), "/pkg/*path", Public, brand::pkg_file)
        .add(
            g.clone(),
            "/v1/public/market/bars",
            Public,
            me::public_market_bars,
        )
        .add(
            g.clone(),
            "/v1/public/market/quotes",
            Public,
            me::public_market_quotes,
        )
        .add(
            g.clone(),
            "/v1/public/market/ticks",
            Public,
            me::public_market_ticks,
        )
        .add(
            g.clone(),
            "/v1/public/training/catalogue",
            Public,
            training::public_catalogue,
        )
        // Stateless sandboxed Pine Script runner/backtester/offline composer for all charts.
        .add(p.clone(), "/v1/pine/run", Public, scripts::pine_run)
        .add(
            p.clone(),
            "/v1/pine/backtest",
            Public,
            scripts::pine_backtest,
        )
        .add(
            p.clone(),
            "/v1/pine/generate",
            Public,
            scripts::pine_generate,
        )
        .add(g.clone(), "/v1/training/me", SelfUser, training::get_me)
        .add(
            p.clone(),
            "/v1/training/risk-gate",
            SelfUser,
            training::submit_risk_gate,
        )
        .add(
            p.clone(),
            "/v1/training/lessons/:id/complete",
            SelfUser,
            training::complete_lesson,
        )
        .add(
            p.clone(),
            "/v1/training/quizzes/:id/attempt",
            SelfUser,
            training::submit_quiz,
        )
        .add(
            p.clone(),
            "/v1/training/drills/:id/submit",
            SelfUser,
            training::submit_drill,
        )
        .add(g.clone(), "/v1/training/coach", SelfUser, training::coach)
        // Hub-backed multi-account paper practice accounts (crate::paper).
        .add(g.clone(), "/v1/paper/accounts", SelfUser, paper::list)
        .add(p.clone(), "/v1/paper/accounts", SelfUser, paper::create)
        .add(
            pa.clone(),
            "/v1/paper/accounts/:id",
            SelfUser,
            paper::update,
        )
        .add(d.clone(), "/v1/paper/accounts/:id", SelfUser, paper::delete)
        .add(
            p.clone(),
            "/v1/paper/accounts/:id/reset",
            SelfUser,
            paper::reset,
        )
        .add(
            p.clone(),
            "/v1/paper/accounts/:id/orders",
            SelfUser,
            paper::place_order,
        )
        .add(
            g.clone(),
            "/v1/paper/accounts/:id/config",
            SelfUser,
            paper::get_config,
        )
        .add(
            u.clone(),
            "/v1/paper/accounts/:id/config",
            SelfUser,
            paper::put_config,
        )
        .add(
            pa.clone(),
            "/v1/paper/accounts/:id/orders/:order_id",
            SelfUser,
            paper::modify_order,
        )
        .add(
            d.clone(),
            "/v1/paper/accounts/:id/orders/:order_id",
            SelfUser,
            paper::cancel_order,
        )
        .add(
            pa.clone(),
            "/v1/paper/accounts/:id/positions/:pos_id",
            SelfUser,
            paper::modify_position,
        )
        .add(
            p.clone(),
            "/v1/paper/accounts/:id/positions/:pos_id/close",
            SelfUser,
            paper::close_position,
        )
        .add(
            g.clone(),
            "/v1/admin/training/courses",
            cap(C::ChannelsManage),
            training::admin_courses,
        )
        .add(
            u.clone(),
            "/v1/admin/training/courses",
            cap(C::ChannelsManage),
            training::admin_upsert_course,
        )
        .add(
            d.clone(),
            "/v1/admin/training/courses/:id",
            cap(C::ChannelsManage),
            training::admin_delete_course,
        )
        .add(
            g.clone(),
            "/v1/admin/training/risk-reviews",
            cap(C::UsersView),
            training::admin_risk_reviews,
        )
        .add(
            p.clone(),
            "/v1/admin/training/risk-reviews/:user_id/clear",
            cap(C::UsersManage),
            training::admin_clear_hold,
        )
        .add(p.clone(), "/v1/auth/register", Public, auth::register)
        .add(p.clone(), "/v1/auth/login", Public, auth::login)
        .add(p.clone(), "/v1/auth/refresh", Public, auth::refresh)
        .add(p.clone(), "/v1/auth/logout", Public, auth::logout)
        .add(
            p.clone(),
            "/v1/auth/sso/exchange",
            Public,
            auth::sso_exchange,
        )
        .add(g.clone(), "/v1/auth/forward", Public, auth::forward_auth)
        .add(p.clone(), "/v1/auth/forgot", Public, security::forgot)
        .add(p.clone(), "/v1/auth/reset", Public, security::reset)
        .add(p.clone(), "/v1/auth/mfa", Public, security::answer)
        .add(
            p.clone(),
            "/v1/auth/social/:provider/start",
            Public,
            social::start,
        )
        .add(
            g.clone(),
            "/v1/auth/social/:provider/callback",
            Public,
            social::callback,
        )
        .add(p.clone(), "/v1/auth/social/finish", Public, social::finish)
        .add(g.clone(), "/v1/me/social", SelfUser, social::status)
        .add(
            p.clone(),
            "/v1/me/social/finish",
            SelfUser,
            social::connect_finish,
        )
        .add(
            p.clone(),
            "/v1/me/social/:provider/start",
            SelfUser,
            social::connect_start,
        )
        .add(
            p.clone(),
            "/v1/me/social/:provider/disconnect",
            SelfUser,
            social::disconnect,
        )
        .add(
            p.clone(),
            "/v1/auth/mfa/email",
            Public,
            security::email_code,
        )
        .add(p.clone(), "/v1/ingest/telegram", Ingest, me::ingest)
        .add(
            p.clone(),
            "/v1/ingest/telegram/pins",
            Ingest,
            me::ingest_pins,
        )
        .add(
            p.clone(),
            "/v1/ingest/heartbeat",
            Ingest,
            platform::heartbeat,
        )
        // The desk's path, so the watcher's --hub URL works the same way.
        .add(p.clone(), "/signals/inbound", Ingest, me::ingest)
        .add(g.clone(), "/v1/capabilities", SelfUser, me::capability_list)
        .add(g.clone(), "/v1/me", SelfUser, me::me)
        .add(
            g.clone(),
            "/v1/me/capabilities",
            SelfUser,
            me::my_capabilities,
        )
        .add(
            p.clone(),
            "/v1/me/password",
            SelfUser,
            auth::change_password,
        )
        .add(p.clone(), "/v1/me/logout-all", SelfUser, auth::logout_all)
        .add(
            g.clone(),
            "/v1/me/access-tokens",
            SelfUser,
            access_tokens::list,
        )
        .add(
            p.clone(),
            "/v1/me/access-tokens",
            SelfUser,
            access_tokens::create,
        )
        .add(
            d.clone(),
            "/v1/me/access-tokens/:id",
            SelfUser,
            access_tokens::delete,
        )
        .add(p.clone(), "/v1/mcp", Access::Token, mcp::post)
        .add(
            p.clone(),
            "/v1/computers/pair",
            Public,
            computers::pair_start,
        )
        .add(
            p.clone(),
            "/v1/computers/pair/poll",
            Public,
            computers::pair_poll,
        )
        .add(
            g.clone(),
            "/v1/computer/ws",
            Access::Token,
            computers::websocket,
        )
        .add(g.clone(), "/v1/me/computers", SelfUser, computers::list)
        .add(
            p.clone(),
            "/v1/me/computers/look",
            SelfUser,
            computers::pair_look,
        )
        .add(
            p.clone(),
            "/v1/me/computers/pair",
            SelfUser,
            computers::pair_approve,
        )
        .add(
            p.clone(),
            "/v1/me/computers/:id/ask",
            SelfUser,
            computers::ask,
        )
        .add(
            d.clone(),
            "/v1/me/computers/:id",
            SelfUser,
            computers::remove,
        )
        .add(g.clone(), "/v1/me/security", SelfUser, security::status)
        .add(
            p.clone(),
            "/v1/me/security/totp/start",
            SelfUser,
            security::totp_start,
        )
        .add(
            p.clone(),
            "/v1/me/security/totp/confirm",
            SelfUser,
            security::totp_confirm,
        )
        .add(
            p.clone(),
            "/v1/me/security/email/start",
            SelfUser,
            security::email_start,
        )
        .add(
            p.clone(),
            "/v1/me/security/email/confirm",
            SelfUser,
            security::email_confirm,
        )
        .add(
            p.clone(),
            "/v1/me/security/off",
            SelfUser,
            security::turn_off,
        )
        .add(
            p.clone(),
            "/v1/me/security/recovery-codes",
            SelfUser,
            security::new_recovery_codes,
        )
        .add(g.clone(), "/v1/accounts", SelfUser, me::accounts)
        .add(p.clone(), "/v1/trading/connect", SelfUser, trading::connect)
        .add(
            p.clone(),
            "/v1/trading/tunnel-ticket",
            SelfUser,
            crate::native_tunnel::create_ticket,
        )
        .add(
            g.clone(),
            "/v1/trading/native-tunnel",
            Public,
            crate::native_tunnel::tunnel_ws,
        )
        .add(
            p.clone(),
            "/v1/trading/disconnect",
            SelfUser,
            trading::disconnect,
        )
        .add(g.clone(), "/v1/trading/status", SelfUser, trading::status)
        .add(
            g.clone(),
            "/v1/trading/core/*path",
            SelfUser,
            trading::proxy,
        )
        .add(
            p.clone(),
            "/v1/trading/core/*path",
            SelfUser,
            trading::proxy,
        )
        .add(
            u.clone(),
            "/v1/trading/core/*path",
            SelfUser,
            trading::proxy,
        )
        .add(
            d.clone(),
            "/v1/trading/core/*path",
            SelfUser,
            trading::proxy,
        )
        .add(p.clone(), "/v1/accounts", SelfUser, me::add_account)
        .add(d.clone(), "/v1/accounts/:id", SelfUser, me::delete_account)
        .add(
            g.clone(),
            "/v1/accounts/:id/native-profile",
            SelfUser,
            me::native_profile,
        )
        .add(
            g.clone(),
            "/v1/accounts/:id/config",
            SelfUser,
            account_config::get_mine,
        )
        .add(
            u.clone(),
            "/v1/accounts/:id/config",
            SelfUser,
            account_config::put_mine,
        )
        .add(
            g.clone(),
            "/v1/me/chart-workspace",
            SelfUser,
            chart_workspace::get_mine,
        )
        .add(
            u.clone(),
            "/v1/me/chart-workspace",
            SelfUser,
            chart_workspace::put_mine,
        )
        .add(g.clone(), "/v1/channels", SelfUser, me::channels)
        .add(
            g.clone(),
            "/v1/channels/records",
            SelfUser,
            me::channel_records,
        )
        // Backtested Telegram traders (api::telegram_traders): by the channels the caller may see.
        .add(
            g.clone(),
            "/v1/telegram-traders",
            SelfUser,
            telegram_traders::list,
        )
        .add(
            u.clone(),
            "/v1/admin/telegram-traders",
            cap(C::ChannelsManage),
            telegram_traders::put,
        )
        .add(g.clone(), "/v1/market/bars", SelfUser, me::market_bars)
        .add(g.clone(), "/v1/market/calendar", SelfUser, me::calendar)
        .add(p.clone(), "/v1/me/speed", SelfUser, me::speed_report)
        .add(p.clone(), "/v1/me/device-logs", SelfUser, me::device_logs)
        .add(
            p.clone(),
            "/v1/me/telemetry/traces",
            SelfUser,
            telemetry::ingest_traces,
        )
        // Which device trades an MT5 account (crate::account_lease).
        .add(
            g.clone(),
            "/v1/me/account-lease",
            SelfUser,
            me::lease_holder,
        )
        .add(
            p.clone(),
            "/v1/me/account-lease/take",
            SelfUser,
            me::lease_take,
        )
        .add(
            p.clone(),
            "/v1/me/account-lease/renew",
            SelfUser,
            me::lease_take,
        )
        .add(
            p.clone(),
            "/v1/me/account-lease/release",
            SelfUser,
            me::lease_release,
        )
        .add(
            p.clone(),
            "/v1/me/account-lease/disarm",
            SelfUser,
            me::lease_disarm,
        )
        .add(
            g.clone(),
            "/v1/me/account-leases",
            SelfUser,
            me::leases_mine,
        )
        .add(
            pa.clone(),
            "/v1/me/profile",
            SelfUser,
            members::update_profile,
        )
        // UK GDPR (crate::privacy): the caller's own data, and erasing it.
        .add(g.clone(), "/v1/me/data", SelfUser, privacy::my_data)
        .add(p.clone(), "/v1/me/delete", SelfUser, privacy::delete_me)
        .add(
            g.clone(),
            "/v1/me/stats-consent",
            SelfUser,
            privacy::get_stats_consent,
        )
        .add(
            u.clone(),
            "/v1/me/stats-consent",
            SelfUser,
            privacy::put_stats_consent,
        )
        .add(
            p.clone(),
            "/v1/me/telegram/link",
            SelfUser,
            members::telegram_link,
        )
        .add(
            g.clone(),
            "/v1/admin/members",
            cap(C::UsersView),
            members::list,
        )
        .add(
            p.clone(),
            "/v1/admin/members",
            cap(C::UsersManage),
            members::create,
        )
        .add(
            pa.clone(),
            "/v1/admin/members/:id",
            cap(C::UsersManage),
            members::update,
        )
        .add(
            p.clone(),
            "/v1/admin/members/:id/remove",
            cap(C::UsersManage),
            members::remove,
        )
        .add(
            p.clone(),
            "/v1/admin/members/:id/restore",
            cap(C::UsersManage),
            members::restore,
        )
        .add(
            g.clone(),
            "/v1/admin/telegram",
            cap(C::BrandingManage),
            members::get_bot,
        )
        .add(
            u.clone(),
            "/v1/admin/telegram",
            cap(C::BrandingManage),
            members::put_bot,
        )
        .add(g.clone(), "/v1/signals", SelfUser, me::signals)
        .add(
            g.clone(),
            "/v1/signals/:id/image",
            SelfUser,
            me::signal_image,
        )
        .add(g.clone(), "/v1/devices", SelfUser, me::devices)
        .add(p.clone(), "/v1/devices", SelfUser, me::add_device)
        .add(d.clone(), "/v1/devices/:id", SelfUser, me::delete_device)
        .add(g.clone(), "/v1/push/config", SelfUser, me::push_config)
        .add(g.clone(), "/v1/stream", SelfUser, stream::websocket)
        .add(g.clone(), "/v1/stream/sse", SelfUser, stream::sse)
        // Order flow (crate::orderflow): gated by the brand switch in the handler.
        .add(
            g.clone(),
            "/v1/market-info",
            SelfUser,
            companies::market_info,
        )
        .add(g.clone(), "/v1/orderflow", SelfUser, orderflow::list)
        .add(
            g.clone(),
            "/v1/orderflow/history",
            SelfUser,
            orderflow::history,
        )
        .add(g.clone(), "/v1/orderflow/live", SelfUser, orderflow::live)
        .add(
            g.clone(),
            "/v1/me/orderflow/certification",
            SelfUser,
            orderflow::certification,
        )
        .add(
            u.clone(),
            "/v1/me/orderflow/certification",
            SelfUser,
            orderflow::certify,
        )
        .add(
            g.clone(),
            "/v1/admin/orderflow/usage",
            cap(C::UsersView),
            orderflow::usage,
        )
        // Shared chart markup (crate::charts): the rules are per chart, not per role.
        .add(g.clone(), "/v1/charts", SelfUser, charts::list)
        .add(p.clone(), "/v1/charts", SelfUser, charts::create)
        .add(
            p.clone(),
            "/v1/charts/share-view",
            SelfUser,
            charts::share_view,
        )
        .add(
            g.clone(),
            "/v1/charts/shared/:slug",
            SelfUser,
            charts::shared_view,
        )
        .add(g.clone(), "/v1/charts/:id", SelfUser, charts::get)
        .add(pa.clone(), "/v1/charts/:id", SelfUser, charts::update)
        .add(d.clone(), "/v1/charts/:id", SelfUser, charts::delete)
        .add(
            u.clone(),
            "/v1/charts/:id/drawings/:drawing",
            SelfUser,
            charts::put_drawing,
        )
        .add(
            d.clone(),
            "/v1/charts/:id/drawings/:drawing",
            SelfUser,
            charts::delete_drawing,
        )
        .add(u.clone(), "/v1/charts/:id/copy", SelfUser, charts::copy)
        .add(d.clone(), "/v1/charts/:id/copy", SelfUser, charts::uncopy)
        .add(g.clone(), "/v1/follows", SelfUser, charts::follows)
        .add(u.clone(), "/v1/follows/:user", SelfUser, charts::follow)
        .add(d.clone(), "/v1/follows/:user", SelfUser, charts::unfollow)
        .add(g.clone(), "/v1/providers", SelfUser, charts::providers)
        // Chart scripts & Pine marketplace (crate::scripts): per script, like charts.
        .add(g.clone(), "/v1/scripts", SelfUser, scripts::list)
        .add(p.clone(), "/v1/scripts", SelfUser, scripts::create)
        .add(
            g.clone(),
            "/v1/scripts/examples",
            SelfUser,
            scripts::examples,
        )
        .add(
            g.clone(),
            "/v1/scripts/marketplace",
            SelfUser,
            scripts::marketplace,
        )
        .add(g.clone(), "/v1/scripts/:id", SelfUser, scripts::get)
        .add(pa.clone(), "/v1/scripts/:id", SelfUser, scripts::update)
        .add(d.clone(), "/v1/scripts/:id", SelfUser, scripts::delete)
        .add(
            g.clone(),
            "/v1/scripts/:id/versions/:version",
            SelfUser,
            scripts::version,
        )
        .add(p.clone(), "/v1/scripts/:id/fork", SelfUser, scripts::fork)
        .add(
            u.clone(),
            "/v1/scripts/:id/install",
            SelfUser,
            scripts::install,
        )
        .add(
            d.clone(),
            "/v1/scripts/:id/install",
            SelfUser,
            scripts::uninstall,
        )
        .add(p.clone(), "/v1/scripts/:id/boost", SelfUser, scripts::boost)
        .add(
            d.clone(),
            "/v1/scripts/:id/boost",
            SelfUser,
            scripts::unboost,
        )
        .add(
            p.clone(),
            "/v1/scripts/:id/trial",
            SelfUser,
            scripts::start_trial,
        )
        .add(p.clone(), "/v1/scripts/:id/run", SelfUser, scripts::run)
        .add(
            p.clone(),
            "/v1/scripts/:id/backtest",
            SelfUser,
            scripts::backtest,
        )
        .add(
            p.clone(),
            "/v1/scripts/:id/verify",
            SelfUser,
            scripts::verify,
        )
        // The trade journal (crate::journal): the caller's own, by user id only.
        // Price alerts (crate::price_alerts): the caller's own, by user id only.
        .add(g.clone(), "/v1/me/alerts", SelfUser, price_alerts::list)
        .add(p.clone(), "/v1/me/alerts", SelfUser, price_alerts::create)
        .add(
            u.clone(),
            "/v1/me/alerts/:id",
            SelfUser,
            price_alerts::update,
        )
        .add(
            d.clone(),
            "/v1/me/alerts/:id",
            SelfUser,
            price_alerts::delete,
        )
        .add(
            p.clone(),
            "/v1/me/alerts/:id/claim",
            SelfUser,
            price_alerts::claim,
        )
        .add(g.clone(), "/v1/me/journal", SelfUser, journal::list)
        .add(p.clone(), "/v1/me/journal", SelfUser, journal::create)
        .add(p.clone(), "/v1/me/journal/sync", SelfUser, journal::sync)
        .add(
            g.clone(),
            "/v1/me/journal/summary",
            SelfUser,
            journal::summary,
        )
        .add(
            g.clone(),
            "/v1/me/journal/accounts",
            SelfUser,
            journal::accounts,
        )
        .add(
            u.clone(),
            "/v1/me/journal/accounts/:id",
            SelfUser,
            journal::put_account,
        )
        .add(
            d.clone(),
            "/v1/me/journal/accounts/:id",
            SelfUser,
            journal::delete_account,
        )
        .add(
            g.clone(),
            "/v1/me/journal/shares",
            SelfUser,
            journal::shares,
        )
        .add(
            u.clone(),
            "/v1/me/journal/shares/:id",
            SelfUser,
            journal::share,
        )
        .add(
            d.clone(),
            "/v1/me/journal/shares/:id",
            SelfUser,
            journal::unshare,
        )
        .add(
            g.clone(),
            "/v1/me/journal/images/:id",
            SelfUser,
            journal::image,
        )
        .add(
            d.clone(),
            "/v1/me/journal/images/:id",
            SelfUser,
            journal::delete_image,
        )
        .add(g.clone(), "/v1/me/journal/:id", SelfUser, journal::get)
        .add(pa.clone(), "/v1/me/journal/:id", SelfUser, journal::update)
        .add(d.clone(), "/v1/me/journal/:id", SelfUser, journal::delete)
        .add(
            p.clone(),
            "/v1/me/journal/:id/images",
            SelfUser,
            journal::add_image,
        )
        .add(g.clone(), "/v1/journals/:id", SelfUser, journal::shared)
        .add(
            g.clone(),
            "/v1/journals/:id/images/:image",
            SelfUser,
            journal::shared_image,
        )
        // Live calls (crate::live).
        .add(g.clone(), "/v1/live-calls", SelfUser, live::list)
        .add(g.clone(), "/v1/live-calls/next", SelfUser, live::next)
        .add(g.clone(), "/v1/live-calls/:id", SelfUser, live::get)
        .add(g.clone(), "/v1/me/live-alerts", SelfUser, live::alerts)
        .add(u.clone(), "/v1/me/live-alerts", SelfUser, live::set_alerts)
        // Hubs and events (crate::meetups).
        .add(g.clone(), "/v1/hubs", SelfUser, meetups::hubs)
        .add(g.clone(), "/v1/hubs/:id", SelfUser, meetups::hub_detail)
        .add(g.clone(), "/v1/events", SelfUser, meetups::events)
        .add(g.clone(), "/v1/events/next", SelfUser, meetups::next)
        .add(g.clone(), "/v1/events/:id", SelfUser, meetups::event)
        .add(u.clone(), "/v1/events/:id/rsvp", SelfUser, meetups::rsvp)
        .add(d.clone(), "/v1/events/:id/rsvp", SelfUser, meetups::unrsvp)
        .add(g.clone(), "/v1/me/rsvps", SelfUser, meetups::my_rsvps)
        .add(
            g.clone(),
            "/v1/events/:id/ics",
            SelfUser,
            meetups::event_ics,
        )
        .add(g.clone(), "/v1/me/calendar-feed", SelfUser, meetups::feed)
        .add(
            p.clone(),
            "/v1/me/calendar-feed",
            SelfUser,
            meetups::new_feed,
        )
        .add(
            d.clone(),
            "/v1/me/calendar-feed",
            SelfUser,
            meetups::end_feed,
        )
        // A member's calendar feed: its secret link is the only key (crate::ics).
        .add(
            g.clone(),
            "/v1/calendar/:file",
            Public,
            meetups::public_feed,
        )
        // Trader profiles (crate::traders); follow is /v1/follows.
        .add(g.clone(), "/v1/traders", SelfUser, traders::list)
        .add(g.clone(), "/v1/traders/:id", SelfUser, traders::get)
        .add(
            g.clone(),
            "/v1/traders/:id/avatar",
            SelfUser,
            traders::avatar,
        )
        .add(g.clone(), "/v1/me/trader-profile", SelfUser, traders::mine)
        .add(
            pa.clone(),
            "/v1/me/trader-profile",
            SelfUser,
            traders::update_mine,
        )
        .add(
            u.clone(),
            "/v1/me/trader-profile/avatar",
            SelfUser,
            traders::put_my_avatar,
        )
        .add(
            d.clone(),
            "/v1/me/trader-profile/avatar",
            SelfUser,
            traders::delete_my_avatar,
        )
        // Staff: calls, hubs, events and trader profiles.
        .add(
            g.clone(),
            "/v1/admin/live-calls",
            cap(C::LiveManage),
            live::admin_list,
        )
        .add(
            p.clone(),
            "/v1/admin/live-calls",
            cap(C::LiveManage),
            live::admin_create,
        )
        .add(
            pa.clone(),
            "/v1/admin/live-calls/:id",
            cap(C::LiveManage),
            live::admin_update,
        )
        .add(
            d.clone(),
            "/v1/admin/live-calls/:id",
            cap(C::LiveManage),
            live::admin_delete,
        )
        .add(
            g.clone(),
            "/v1/admin/hubs",
            cap(C::EventsManage),
            meetups::admin_hubs,
        )
        .add(
            p.clone(),
            "/v1/admin/hubs",
            cap(C::EventsManage),
            meetups::admin_create_hub,
        )
        .add(
            pa.clone(),
            "/v1/admin/hubs/:id",
            cap(C::EventsManage),
            meetups::admin_update_hub,
        )
        .add(
            d.clone(),
            "/v1/admin/hubs/:id",
            cap(C::EventsManage),
            meetups::admin_delete_hub,
        )
        .add(
            g.clone(),
            "/v1/admin/events",
            cap(C::EventsManage),
            meetups::admin_events,
        )
        .add(
            p.clone(),
            "/v1/admin/events",
            cap(C::EventsManage),
            meetups::admin_create_event,
        )
        .add(
            pa.clone(),
            "/v1/admin/events/:id",
            cap(C::EventsManage),
            meetups::admin_update_event,
        )
        .add(
            d.clone(),
            "/v1/admin/events/:id",
            cap(C::EventsManage),
            meetups::admin_delete_event,
        )
        .add(
            g.clone(),
            "/v1/admin/events/:id/rsvps",
            cap(C::EventsManage),
            meetups::admin_rsvps,
        )
        .add(
            g.clone(),
            "/v1/admin/events/:id/attendees.csv",
            cap(C::EventsManage),
            meetups::admin_attendees_csv,
        )
        .add(
            p.clone(),
            "/v1/admin/events/:id/check-in",
            cap(C::EventsManage),
            meetups::admin_check_in,
        )
        .add(
            p.clone(),
            "/v1/admin/events/:id/message",
            cap(C::EventsManage),
            meetups::admin_message,
        )
        .add(
            g.clone(),
            "/v1/admin/traders",
            cap(C::TradersManage),
            traders::admin_list,
        )
        .add(
            g.clone(),
            "/v1/admin/traders/:id",
            cap(C::TradersManage),
            traders::admin_get,
        )
        .add(
            pa.clone(),
            "/v1/admin/traders/:id",
            cap(C::TradersManage),
            traders::admin_update,
        )
        .add(
            u.clone(),
            "/v1/admin/traders/:id/avatar",
            cap(C::TradersManage),
            traders::admin_put_avatar,
        )
        .add(
            d.clone(),
            "/v1/admin/traders/:id/avatar",
            cap(C::TradersManage),
            traders::admin_delete_avatar,
        )
        // A brand's administration.
        .add(
            g.clone(),
            "/v1/admin/users",
            cap(C::UsersView),
            admin::users,
        )
        .add(
            p.clone(),
            "/v1/admin/users",
            cap(C::UsersManage),
            admin::create_user,
        )
        .add(
            g.clone(),
            "/v1/admin/users/:id",
            cap(C::UsersView),
            admin::user,
        )
        .add(
            pa.clone(),
            "/v1/admin/users/:id",
            cap(C::UsersManage),
            admin::update_user,
        )
        .add(
            u.clone(),
            "/v1/admin/users/:id/role",
            cap(C::UsersPromote),
            admin::assign_role,
        )
        .add(
            p.clone(),
            "/v1/admin/users/:id/sessions/revoke",
            cap(C::SessionsRevoke),
            admin::revoke_sessions,
        )
        .add(
            p.clone(),
            "/v1/admin/users/:id/send-reset",
            cap(C::UsersManage),
            admin::send_reset,
        )
        .add(
            p.clone(),
            "/v1/admin/users/:id/reset-2fa",
            cap(C::UsersManage),
            admin::reset_two_factor,
        )
        .add(
            g.clone(),
            "/v1/admin/users/:id/data",
            cap(C::UsersManage),
            privacy::user_data,
        )
        .add(
            p.clone(),
            "/v1/admin/users/:id/erase",
            cap(C::UsersManage),
            privacy::erase_user,
        )
        .add(
            g.clone(),
            "/v1/admin/users/:id/grants",
            cap(C::UsersView),
            admin::grants,
        )
        .add(
            u.clone(),
            "/v1/admin/users/:id/grants/:channel",
            cap(C::ChannelsGrant),
            admin::set_grant,
        )
        .add(
            d.clone(),
            "/v1/admin/users/:id/grants/:channel",
            cap(C::ChannelsGrant),
            admin::remove_grant,
        )
        .add(
            g.clone(),
            "/v1/admin/users/:id/devices",
            cap(C::PushManage),
            admin::devices,
        )
        .add(
            d.clone(),
            "/v1/admin/users/:id/devices/:device",
            cap(C::PushManage),
            admin::delete_device,
        )
        .add(
            g.clone(),
            "/v1/admin/users/:id/device-logs",
            cap(C::UsersView),
            admin::device_logs,
        )
        .add(
            g.clone(),
            "/v1/admin/telemetry/status",
            cap(C::UsersView),
            telemetry::status,
        )
        .add(
            g.clone(),
            "/v1/admin/roles",
            cap(C::UsersView),
            admin::roles,
        )
        .add(
            p.clone(),
            "/v1/admin/roles",
            cap(C::RolesManage),
            admin::create_role,
        )
        .add(
            pa.clone(),
            "/v1/admin/roles/:key",
            cap(C::RolesManage),
            admin::update_role,
        )
        .add(
            d.clone(),
            "/v1/admin/roles/:key",
            cap(C::RolesManage),
            admin::delete_role,
        )
        .add(
            g.clone(),
            "/v1/admin/accounts",
            cap(C::AccountsView),
            admin::accounts,
        )
        .add(
            g.clone(),
            "/v1/admin/accounts/:id/config",
            cap(C::AccountsView),
            account_config::admin_get,
        )
        .add(
            u.clone(),
            "/v1/admin/accounts/:id/config",
            cap(C::UsersManage),
            account_config::admin_put,
        )
        .add(
            g.clone(),
            "/v1/admin/channels",
            cap(C::ChannelsGrant),
            admin::channels,
        )
        .add(
            u.clone(),
            "/v1/admin/channels/:id",
            cap(C::ChannelsLabel),
            admin::set_channel,
        )
        .add(
            u.clone(),
            "/v1/admin/channels/:id/trailing",
            cap(C::ChannelsTrailing),
            admin::set_trailing,
        )
        .add(
            g.clone(),
            "/v1/admin/native-profiles",
            cap(C::ProfilesManage),
            admin::profiles,
        )
        .add(
            p.clone(),
            "/v1/admin/native-profiles",
            cap(C::ProfilesManage),
            admin::put_profile,
        )
        .add(
            d.clone(),
            "/v1/admin/native-profiles/:server",
            cap(C::ProfilesManage),
            admin::delete_profile,
        )
        .add(
            g.clone(),
            "/v1/admin/audit",
            cap(C::AuditView),
            admin::audit,
        )
        .add(
            pa.clone(),
            "/v1/admin/branding",
            cap(C::BrandingManage),
            admin::update_branding,
        )
        .add(
            u.clone(),
            "/v1/admin/branding/logo",
            cap(C::BrandingManage),
            admin::put_logo,
        )
        // Across brands.
        // White-label plans and applications: anyone may ask, the platform's owner decides.
        .add(g.clone(), "/v1/partners/plans", Public, partners::plans)
        .add(p.clone(), "/v1/partners/apply", Public, partners::apply)
        .add(p.clone(), "/v1/partners/confirm", Public, partners::confirm)
        .add(p.clone(), "/v1/affiliates/join", Public, affiliates::join)
        .add(p.clone(), "/v1/affiliates/code", Public, affiliates::ask)
        .add(
            p.clone(),
            "/v1/affiliates/confirm",
            Public,
            affiliates::confirm,
        )
        .add(
            g.clone(),
            "/v1/platform/affiliates",
            cap(C::TenantsManage),
            affiliates::list,
        )
        .add(
            p.clone(),
            "/v1/platform/affiliates/:id/decide",
            cap(C::TenantsManage),
            affiliates::decide,
        )
        .add(
            p.clone(),
            "/v1/platform/affiliates/:id/paid",
            cap(C::TenantsManage),
            affiliates::settle,
        )
        .add(
            p.clone(),
            "/v1/platform/partners/:id/payments",
            cap(C::TenantsManage),
            affiliates::payment,
        )
        .add(
            p.clone(),
            "/v1/platform/payments/:id/refund",
            cap(C::TenantsManage),
            affiliates::refund,
        )
        .add(
            g.clone(),
            "/v1/platform/partners",
            cap(C::TenantsManage),
            partners::list,
        )
        .add(
            p.clone(),
            "/v1/platform/partners/:id/approve",
            cap(C::TenantsManage),
            partners::approve,
        )
        .add(
            p.clone(),
            "/v1/platform/partners/:id/reject",
            cap(C::TenantsManage),
            partners::reject,
        )
        .add(
            u.clone(),
            "/v1/platform/partners/:id/address",
            cap(C::TenantsManage),
            partners::address,
        )
        .add(g.clone(), "/v1/mt5/servers", SelfUser, me::mt5_servers)
        .add(
            g.clone(),
            "/v1/platform/tenants",
            cap(C::TenantsManage),
            platform::tenants,
        )
        .add(
            p.clone(),
            "/v1/platform/tenants",
            cap(C::TenantsManage),
            platform::create_tenant,
        )
        .add(
            pa.clone(),
            "/v1/platform/tenants/:tenant",
            cap(C::TenantsManage),
            platform::update_tenant,
        )
        .add(
            p.clone(),
            "/v1/platform/tenants/:tenant/users",
            cap(C::TenantsManage),
            platform::create_tenant_user,
        )
        .add(
            g.clone(),
            "/v1/platform/tenants/:tenant/domains",
            cap(C::TenantsManage),
            platform::list_tenant_domains,
        )
        .add(
            p.clone(),
            "/v1/platform/tenants/:tenant/domains",
            cap(C::TenantsManage),
            platform::add_tenant_domain,
        )
        .add(
            p.clone(),
            "/v1/platform/tenants/:tenant/domains/:host/verify",
            cap(C::TenantsManage),
            platform::verify_tenant_domain,
        )
        .add(
            d.clone(),
            "/v1/platform/tenants/:tenant/domains/:host",
            cap(C::TenantsManage),
            platform::delete_tenant_domain,
        )
        .add(
            u.clone(),
            "/v1/platform/tenants/:tenant/channels/:channel",
            cap(C::ChannelsOffer),
            platform::offer,
        )
        .add(
            d.clone(),
            "/v1/platform/tenants/:tenant/channels/:channel",
            cap(C::ChannelsOffer),
            platform::withdraw,
        )
        .add(
            g.clone(),
            "/v1/platform/channels",
            cap(C::ChannelsManage),
            platform::channels,
        )
        .add(
            p.clone(),
            "/v1/platform/channels/import",
            cap(C::ChannelsManage),
            platform::import_channels,
        )
        .add(
            u.clone(),
            "/v1/platform/channels/:id",
            cap(C::ChannelsManage),
            platform::put_channel,
        )
        .add(
            d.clone(),
            "/v1/platform/channels/:id",
            cap(C::ChannelsManage),
            platform::remove_channel,
        )
        .add(
            g.clone(),
            "/v1/platform/status",
            cap(C::ChannelsManage),
            platform::status,
        )
        .add(
            g.clone(),
            "/v1/platform/speed",
            cap(C::ChannelsManage),
            platform::speed,
        )
        .add(
            g.clone(),
            "/v1/platform/diagnostics",
            cap(C::AuditViewAll),
            platform::diagnostics,
        )
        .add(
            g.clone(),
            "/v1/platform/performance",
            cap(C::AuditViewAll),
            platform::performance,
        )
        .add(
            g,
            "/v1/platform/audit",
            cap(C::AuditViewAll),
            platform::audit,
        )
}

#[derive(Debug)]
pub struct ApiError(pub StatusCode, pub String);

impl ApiError {
    pub fn bad(msg: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, msg.into())
    }
    pub fn not_found() -> Self {
        Self(StatusCode::NOT_FOUND, "not found".into())
    }
    pub fn forbidden() -> Self {
        Self(StatusCode::FORBIDDEN, "forbidden".into())
    }
    pub fn forbid(msg: impl Into<String>) -> Self {
        Self(StatusCode::FORBIDDEN, msg.into())
    }
    pub fn unauthorized() -> Self {
        Self(StatusCode::UNAUTHORIZED, "unauthorized".into())
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, msg.into())
    }
    pub fn too_many() -> Self {
        Self(
            StatusCode::TOO_MANY_REQUESTS,
            "too many attempts; wait and try again".into(),
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

impl From<crate::storage::Error> for ApiError {
    fn from(e: crate::storage::Error) -> Self {
        match &e {
            crate::storage::Error::Constraint(_) => {
                return ApiError::conflict("already exists");
            }
            crate::storage::Error::QueryReturnedNoRows => return ApiError::not_found(),
            _ => {}
        }
        tracing::error!("database error: {e}");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("authorization")?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

/// A signed-in, active user of an active tenant.
#[derive(Clone)]
pub struct Caller {
    pub user: User,
    pub claims: Claims,
}

/// A signed-in user holding the route's capability, and the tenant the
/// request acts on.
#[derive(Clone)]
pub struct Actor {
    pub caller: Caller,
    /// The tenant acted on: the caller's own, or one named by a platform owner.
    pub tenant: String,
    /// The caller's capabilities, as they are in the database now.
    pub caps: Vec<Cap>,
    /// An owner here: of this tenant, or of the platform acting in it.
    pub is_owner: bool,
}

impl Actor {
    pub fn id(&self) -> i64 {
        self.caller.user.id
    }
    pub fn has(&self, cap: Cap) -> bool {
        self.caps.contains(&cap)
    }
    pub fn holder(&self) -> caps::Holder<'_> {
        caps::Holder {
            caps: &self.caps,
            is_owner: self.is_owner,
        }
    }
}

fn authenticate(hub: &Hub, headers: &HeaderMap) -> ApiResult<Caller> {
    let token = bearer(headers).ok_or_else(ApiError::unauthorized)?;
    let claims = hub
        .signer
        .verify(token, hub.now_ms())
        .ok_or_else(ApiError::unauthorized)?;
    let c = hub.db.lock().unwrap();
    let user = store::user_by_id(&c, claims.sub)?.ok_or_else(ApiError::unauthorized)?;
    // Logout and "revoke sessions" end the access token with its family.
    if !user.active() || !store::family_live(&c, &claims.fam)? {
        return Err(ApiError::unauthorized());
    }
    if !store::tenant(&c, &user.tenant_id)?.is_some_and(|t| t.active()) {
        return Err(ApiError::forbid("this brand is suspended"));
    }
    Ok(Caller { user, claims })
}

fn authorise(hub: &Hub, headers: &HeaderMap, caller: Caller, cap: Cap) -> ApiResult<Actor> {
    let c = hub.db.lock().unwrap();
    let named = headers
        .get("x-tenant")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|t| !t.is_empty());
    authorise_in(&c, named, caller, cap)
}

fn authorise_in(
    c: &crate::storage::Connection,
    named: Option<&str>,
    caller: Caller,
    cap: Cap,
) -> ApiResult<Actor> {
    let caps = store::caps_of_user(&c, &caller.user)?;
    let own = store::tenant(&c, &caller.user.tenant_id)?.ok_or_else(ApiError::unauthorized)?;
    let tenant = match named {
        Some(t) if t != own.id => {
            // Only the platform's holders of tenants.manage act inside another brand.
            if !(own.platform && caps.contains(&Cap::TenantsManage)) {
                return Err(ApiError::forbid("you may only act on your own brand"));
            }
            store::tenant(&c, t)?.ok_or_else(ApiError::not_found)?.id
        }
        _ => own.id.clone(),
    };
    if cap.scope() == Scope::Platform && !own.platform {
        return Err(ApiError::forbid(format!(
            "missing capability {}",
            cap.name()
        )));
    }
    if !caps.contains(&cap) {
        return Err(ApiError::forbid(format!(
            "missing capability {}",
            cap.name()
        )));
    }
    let is_owner = caller.user.is_owner() && (tenant == own.id || own.platform);
    Ok(Actor {
        caller,
        tenant,
        caps,
        is_owner,
    })
}

/// Recheck authority in the mutation transaction after an external await.
fn revalidate_actor(
    c: &crate::storage::Connection,
    actor: &Actor,
    cap: Cap,
    now_ms: i64,
) -> ApiResult<()> {
    let user = store::user_by_id(c, actor.id())?.ok_or_else(ApiError::unauthorized)?;
    if !user.active()
        || user.tenant_id != actor.caller.user.tenant_id
        || actor.caller.claims.exp_ms <= now_ms
        || !store::family_live(c, &actor.caller.claims.fam)?
    {
        return Err(ApiError::unauthorized());
    }
    for tenant in [&user.tenant_id, &actor.tenant] {
        if !store::tenant(c, tenant)?.is_some_and(|tenant| tenant.active()) {
            return Err(ApiError::forbid("this brand is suspended"));
        }
    }
    let caller = Caller {
        user,
        claims: actor.caller.claims.clone(),
    };
    authorise_in(c, Some(&actor.tenant), caller, cap)?;
    Ok(())
}

#[cfg(test)]
mod authority_tests {
    use super::*;

    #[test]
    fn authority_captured_before_await_cannot_survive_demotion_logout_or_expiry() {
        let c = crate::db::open_in_memory().unwrap();
        let id =
            store::create_user(&c, "talyon", "actor@test.invalid", "Actor", "h", "owner").unwrap();
        store::insert_refresh(&c, id, "actor-family", &[1; 32], i64::MAX, "fixture").unwrap();
        let caller = Caller {
            user: store::user_by_id(&c, id).unwrap().unwrap(),
            claims: Claims {
                sub: id,
                fam: "actor-family".into(),
                exp_ms: 10_000,
            },
        };
        let actor = authorise_in(&c, None, caller, Cap::BrandingManage).unwrap();
        revalidate_actor(&c, &actor, Cap::BrandingManage, 1).unwrap();
        assert_eq!(
            revalidate_actor(&c, &actor, Cap::BrandingManage, 10_000)
                .unwrap_err()
                .0,
            StatusCode::UNAUTHORIZED
        );
        let customer = store::role_by_key(&c, "talyon", "customer")
            .unwrap()
            .unwrap();
        store::set_user_role(&c, "talyon", id, customer.id).unwrap();
        assert_eq!(
            revalidate_actor(&c, &actor, Cap::BrandingManage, 1)
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );
        store::set_user_role(&c, "talyon", id, actor.caller.user.role_id).unwrap();
        store::revoke_family(&c, "actor-family").unwrap();
        assert_eq!(
            revalidate_actor(&c, &actor, Cap::BrandingManage, 1)
                .unwrap_err()
                .0,
            StatusCode::UNAUTHORIZED
        );
    }

    #[test]
    fn a_captured_platform_scope_needs_current_cross_brand_authority() {
        let c = crate::db::open_in_memory().unwrap();
        store::create_tenant(&c, "tmt", "TMT", "#112233").unwrap();
        let id = store::create_user(
            &c,
            "talyon",
            "platform@test.invalid",
            "Platform",
            "h",
            "owner",
        )
        .unwrap();
        store::insert_refresh(&c, id, "platform-family", &[2; 32], i64::MAX, "fixture").unwrap();
        let caller = Caller {
            user: store::user_by_id(&c, id).unwrap().unwrap(),
            claims: Claims {
                sub: id,
                fam: "platform-family".into(),
                exp_ms: 10_000,
            },
        };
        let actor = authorise_in(&c, Some("tmt"), caller, Cap::BrandingManage).unwrap();
        revalidate_actor(&c, &actor, Cap::BrandingManage, 1).unwrap();
        store::set_role_caps(&c, actor.caller.user.role_id, &[Cap::BrandingManage]).unwrap();
        assert_eq!(
            revalidate_actor(&c, &actor, Cap::BrandingManage, 1)
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );
    }
}

async fn guard(
    AxState((hub, access)): AxState<(State, Access)>,
    mut req: Request,
    next: Next,
) -> Response {
    let result = (|| -> ApiResult<()> {
        match access {
            Access::Public => {}
            Access::Ingest => {
                let presented = bearer(req.headers()).map(|t| crate::auth::sha256(t.as_bytes()));
                match (&hub.ingest_token, presented) {
                    (Some(want), Some(got)) if *want == got => {}
                    _ => return Err(ApiError::unauthorized()),
                }
            }
            Access::SelfUser => {
                let caller = authenticate(&hub, req.headers())?;
                password_chosen(&caller, req.method(), req.uri().path())?;
                req.extensions_mut().insert(caller);
            }
            Access::Token => {
                let token = bearer(req.headers()).ok_or_else(ApiError::unauthorized)?;
                let holder = {
                    let c = hub.db.lock().unwrap();
                    crate::access_tokens::holder(&c, token, hub.now_ms())?
                        .ok_or_else(ApiError::unauthorized)?
                };
                if !hub.limits.mcp_user.allow(&holder.user.id.to_string()) {
                    return Err(ApiError::too_many());
                }
                req.extensions_mut().insert(holder);
            }
            Access::Cap(cap) => {
                let caller = authenticate(&hub, req.headers())?;
                password_chosen(&caller, req.method(), req.uri().path())?;
                let actor = authorise(&hub, req.headers(), caller.clone(), cap)?;
                req.extensions_mut().insert(caller);
                req.extensions_mut().insert(actor);
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => next.run(req).await,
        Err(e) => {
            let refused = access == Access::Token && e.0 == StatusCode::UNAUTHORIZED;
            let mut response = e.into_response();
            if refused {
                response.headers_mut().insert(
                    axum::http::header::WWW_AUTHENTICATE,
                    axum::http::HeaderValue::from_static("Bearer"),
                );
            }
            response
        }
    }
}

/// What someone still holding a one-time password may do: read who they are
/// and choose their own password. Everything else is refused until they have.
pub const WHILE_PASSWORD_TEMPORARY: &[(&str, &str)] =
    &[("GET", "/v1/me"), ("POST", "/v1/me/password")];

/// The error code apps look for to show "Choose your own password".
pub const PASSWORD_CHANGE_REQUIRED: &str = "password_change_required";

fn password_chosen(caller: &Caller, method: &Method, path: &str) -> ApiResult<()> {
    if !caller.user.must_change_password
        || WHILE_PASSWORD_TEMPORARY
            .iter()
            .any(|(m, p)| *m == method.as_str() && *p == path)
    {
        return Ok(());
    }
    Err(ApiError::forbid(PASSWORD_CHANGE_REQUIRED))
}

/// Only reachable on a route the guard authenticated; anywhere else it is a
/// bug in the route table, and says so rather than letting anyone through.
fn undeclared() -> ApiError {
    ApiError(
        StatusCode::INTERNAL_SERVER_ERROR,
        "route declared without access".into(),
    )
}

#[axum::async_trait]
impl FromRequestParts<State> for Caller {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _: &State) -> Result<Self, ApiError> {
        parts
            .extensions
            .get::<Caller>()
            .cloned()
            .ok_or_else(undeclared)
    }
}

#[axum::async_trait]
impl FromRequestParts<State> for Actor {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _: &State) -> Result<Self, ApiError> {
        parts
            .extensions
            .get::<Actor>()
            .cloned()
            .ok_or_else(undeclared)
    }
}

/// The client address for rate limiting.
pub fn client_ip(hub: &Hub, headers: &HeaderMap, peer: Option<ConnectInfo<SocketAddr>>) -> String {
    let peer = peer
        .map(|p| p.0.ip())
        .unwrap_or(std::net::IpAddr::from([127, 0, 0, 1]));
    let name = hub.cfg.client_ip_header.as_str();
    let forwarded = if name.is_empty() {
        None
    } else {
        headers.get(name).and_then(|v| v.to_str().ok())
    };
    let trusted: Vec<crate::auth::Cidr> = hub
        .cfg
        .trusted_proxies
        .iter()
        .filter_map(|c| crate::auth::Cidr::parse(c))
        .collect();
    crate::auth::client_ip_via(peer, forwarded, &trusted).to_string()
}

/// Make a login with a one-time password for staff to hand over.
pub async fn make_user(
    hub: &State,
    tenant: &str,
    email: &str,
    name: &str,
    role_key: &str,
) -> ApiResult<(i64, String)> {
    let email =
        store::normalise_email(email).ok_or_else(|| ApiError::bad("a valid email is required"))?;
    let temporary = crate::auth::random_token(12);
    let t = temporary.clone();
    let hash = tokio::task::spawn_blocking(move || crate::auth::hash_password(&t))
        .await
        .map_err(|_| ApiError::bad("hash"))?
        .map_err(ApiError::bad)?;
    let c = hub.db.lock().unwrap();
    let id = store::create_user(&c, tenant, &email, name.trim(), &hash, role_key).map_err(|e| {
        match ApiError::from(e) {
            e if e.0 == StatusCode::CONFLICT => {
                ApiError::conflict("that email already has a login for this brand")
            }
            e => e,
        }
    })?;
    store::require_password_change(&c, id)?;
    hub.mirror.note(crate::surreal::Key::User(id));
    Ok((id, temporary))
}

/// Routes that need no capability, by design. Anything else must declare one.
pub const OPEN_ROUTES: &[(&str, &str)] = &[
    ("POST", "/v1/auth/social/:provider/start"),
    ("GET", "/v1/auth/social/:provider/callback"),
    ("POST", "/v1/auth/social/finish"),
    ("GET", "/v1/me/social"),
    ("POST", "/v1/me/social/finish"),
    ("POST", "/v1/me/social/:provider/start"),
    ("POST", "/v1/me/social/:provider/disconnect"),
    ("GET", "/health"),
    ("GET", "/admin"),
    ("GET", "/v1/site"),
    ("GET", "/v1/tls/check"),
    ("GET", "/v1/tenants/:tenant"),
    ("GET", "/v1/tenants/:tenant/logo"),
    ("GET", "/v1/partners/plans"),
    ("POST", "/v1/partners/apply"),
    ("POST", "/v1/partners/confirm"),
    ("POST", "/v1/affiliates/join"),
    ("POST", "/v1/affiliates/code"),
    ("POST", "/v1/affiliates/confirm"),
    ("GET", "/v1/app/:tenant/latest.json"),
    ("GET", "/v1/app/:tenant/app.apk"),
    ("GET", "/v1/app/:tenant/patch/:file"),
    ("GET", "/v1/app/:tenant/rn/stable/:file"),
    // Desktop installers and the Linux package repositories: public downloads, like the APK.
    ("GET", "/pkg/*path"),
    ("GET", "/v1/models/:file"),
    ("GET", "/v1/models/markets/:file"),
    ("GET", "/v1/ai/models"),
    ("GET", "/v1/ai/scan"),
    ("GET", "/v1/ai/record"),
    ("POST", "/v1/ai/decide"),
    ("POST", "/v1/ai/ask"),
    ("POST", "/v1/ai/route"),
    ("POST", "/v1/ai/paper-execute"),
    ("GET", "/v1/public/market/bars"),
    ("GET", "/v1/public/market/quotes"),
    ("GET", "/v1/public/market/ticks"),
    ("GET", "/v1/public/training/catalogue"),
    ("POST", "/v1/pine/run"),
    ("POST", "/v1/pine/backtest"),
    ("POST", "/v1/pine/generate"),
    ("GET", "/v1/training/me"),
    ("POST", "/v1/training/risk-gate"),
    ("POST", "/v1/training/lessons/:id/complete"),
    ("POST", "/v1/training/quizzes/:id/attempt"),
    ("POST", "/v1/training/drills/:id/submit"),
    ("GET", "/v1/training/coach"),
    ("GET", "/v1/paper/accounts"),
    ("POST", "/v1/paper/accounts"),
    ("PATCH", "/v1/paper/accounts/:id"),
    ("DELETE", "/v1/paper/accounts/:id"),
    ("POST", "/v1/paper/accounts/:id/reset"),
    ("POST", "/v1/paper/accounts/:id/orders"),
    ("GET", "/v1/paper/accounts/:id/config"),
    ("PUT", "/v1/paper/accounts/:id/config"),
    ("PATCH", "/v1/paper/accounts/:id/orders/:order_id"),
    ("DELETE", "/v1/paper/accounts/:id/orders/:order_id"),
    ("PATCH", "/v1/paper/accounts/:id/positions/:pos_id"),
    ("POST", "/v1/paper/accounts/:id/positions/:pos_id/close"),
    ("POST", "/v1/auth/register"),
    ("POST", "/v1/auth/login"),
    ("POST", "/v1/auth/refresh"),
    ("POST", "/v1/auth/logout"),
    ("POST", "/v1/auth/sso/exchange"),
    ("GET", "/v1/auth/forward"),
    ("POST", "/v1/auth/forgot"),
    ("POST", "/v1/auth/reset"),
    ("POST", "/v1/auth/mfa"),
    ("POST", "/v1/auth/mfa/email"),
    ("POST", "/v1/ingest/telegram"),
    ("POST", "/v1/ingest/telegram/pins"),
    ("POST", "/v1/ingest/heartbeat"),
    ("POST", "/signals/inbound"),
    ("GET", "/v1/capabilities"),
    ("GET", "/v1/me"),
    ("GET", "/v1/me/capabilities"),
    ("POST", "/v1/me/password"),
    ("POST", "/v1/me/logout-all"),
    ("GET", "/v1/me/access-tokens"),
    ("POST", "/v1/me/access-tokens"),
    ("DELETE", "/v1/me/access-tokens/:id"),
    ("POST", "/v1/mcp"),
    ("POST", "/v1/computers/pair"),
    ("POST", "/v1/computers/pair/poll"),
    ("GET", "/v1/computer/ws"),
    ("GET", "/v1/me/computers"),
    ("POST", "/v1/me/computers/look"),
    ("POST", "/v1/me/computers/pair"),
    ("POST", "/v1/me/computers/:id/ask"),
    ("DELETE", "/v1/me/computers/:id"),
    ("GET", "/v1/me/security"),
    ("POST", "/v1/me/security/totp/start"),
    ("POST", "/v1/me/security/totp/confirm"),
    ("POST", "/v1/me/security/email/start"),
    ("POST", "/v1/me/security/email/confirm"),
    ("POST", "/v1/me/security/off"),
    ("POST", "/v1/me/security/recovery-codes"),
    ("GET", "/v1/accounts"),
    ("GET", "/v1/mt5/servers"),
    ("POST", "/v1/trading/connect"),
    ("POST", "/v1/trading/tunnel-ticket"),
    ("GET", "/v1/trading/native-tunnel"),
    ("POST", "/v1/trading/disconnect"),
    ("GET", "/v1/trading/status"),
    ("GET", "/v1/trading/core/*path"),
    ("POST", "/v1/trading/core/*path"),
    ("PUT", "/v1/trading/core/*path"),
    ("DELETE", "/v1/trading/core/*path"),
    ("POST", "/v1/accounts"),
    ("DELETE", "/v1/accounts/:id"),
    ("GET", "/v1/accounts/:id/native-profile"),
    ("GET", "/v1/accounts/:id/config"),
    ("PUT", "/v1/accounts/:id/config"),
    ("GET", "/v1/me/chart-workspace"),
    ("PUT", "/v1/me/chart-workspace"),
    ("GET", "/v1/channels"),
    ("GET", "/v1/channels/records"),
    // Filtered in the handler by the channels the caller may see.
    ("GET", "/v1/telegram-traders"),
    ("GET", "/v1/market/bars"),
    ("GET", "/v1/market/calendar"),
    ("POST", "/v1/me/speed"),
    ("POST", "/v1/me/device-logs"),
    ("POST", "/v1/me/telemetry/traces"),
    // The caller's own brand; the hub cannot prove whose login it is (account_lease.rs).
    ("GET", "/v1/me/account-lease"),
    ("POST", "/v1/me/account-lease/take"),
    ("POST", "/v1/me/account-lease/renew"),
    ("POST", "/v1/me/account-lease/release"),
    ("POST", "/v1/me/account-lease/disarm"),
    ("GET", "/v1/me/account-leases"),
    ("PATCH", "/v1/me/profile"),
    ("GET", "/v1/me/data"),
    ("POST", "/v1/me/delete"),
    ("GET", "/v1/me/stats-consent"),
    ("PUT", "/v1/me/stats-consent"),
    ("POST", "/v1/me/telegram/link"),
    ("GET", "/v1/signals"),
    // Checked in the handler: the caller's brand shows snapshots and the
    // caller receives the signal's channel.
    ("GET", "/v1/signals/:id/image"),
    ("GET", "/v1/devices"),
    ("POST", "/v1/devices"),
    ("DELETE", "/v1/devices/:id"),
    ("GET", "/v1/push/config"),
    ("GET", "/v1/stream"),
    ("GET", "/v1/stream/sse"),
    // Checked in the handler: the brand switch and the member in good standing.
    ("GET", "/v1/orderflow"),
    // Public filings; nothing of anyone's.
    ("GET", "/v1/market-info"),
    ("GET", "/v1/orderflow/history"),
    ("GET", "/v1/orderflow/live"),
    // The brand switch is checked in the handler; the caller's own answers.
    ("GET", "/v1/me/orderflow/certification"),
    ("PUT", "/v1/me/orderflow/certification"),
    ("GET", "/v1/charts"),
    ("POST", "/v1/charts"),
    ("POST", "/v1/charts/share-view"),
    ("GET", "/v1/charts/shared/:slug"),
    ("GET", "/v1/charts/:id"),
    ("PATCH", "/v1/charts/:id"),
    ("DELETE", "/v1/charts/:id"),
    ("PUT", "/v1/charts/:id/drawings/:drawing"),
    ("DELETE", "/v1/charts/:id/drawings/:drawing"),
    ("PUT", "/v1/charts/:id/copy"),
    ("DELETE", "/v1/charts/:id/copy"),
    ("GET", "/v1/follows"),
    ("PUT", "/v1/follows/:user"),
    ("DELETE", "/v1/follows/:user"),
    ("GET", "/v1/providers"),
    ("GET", "/v1/scripts"),
    ("POST", "/v1/scripts"),
    ("GET", "/v1/scripts/examples"),
    ("GET", "/v1/scripts/marketplace"),
    ("GET", "/v1/scripts/:id"),
    ("PATCH", "/v1/scripts/:id"),
    ("DELETE", "/v1/scripts/:id"),
    ("GET", "/v1/scripts/:id/versions/:version"),
    ("POST", "/v1/scripts/:id/fork"),
    ("PUT", "/v1/scripts/:id/install"),
    ("DELETE", "/v1/scripts/:id/install"),
    ("POST", "/v1/scripts/:id/boost"),
    ("DELETE", "/v1/scripts/:id/boost"),
    ("POST", "/v1/scripts/:id/trial"),
    ("POST", "/v1/scripts/:id/run"),
    ("POST", "/v1/scripts/:id/backtest"),
    ("POST", "/v1/scripts/:id/verify"),
    // The caller's own price alerts.
    ("GET", "/v1/me/alerts"),
    ("POST", "/v1/me/alerts"),
    ("PUT", "/v1/me/alerts/:id"),
    ("DELETE", "/v1/me/alerts/:id"),
    ("POST", "/v1/me/alerts/:id/claim"),
    // The caller's own journal; a shared one is checked in the handler.
    ("GET", "/v1/me/journal"),
    ("POST", "/v1/me/journal"),
    ("POST", "/v1/me/journal/sync"),
    ("GET", "/v1/me/journal/summary"),
    ("GET", "/v1/me/journal/accounts"),
    ("PUT", "/v1/me/journal/accounts/:id"),
    ("DELETE", "/v1/me/journal/accounts/:id"),
    ("GET", "/v1/me/journal/shares"),
    ("PUT", "/v1/me/journal/shares/:id"),
    ("DELETE", "/v1/me/journal/shares/:id"),
    ("GET", "/v1/me/journal/images/:id"),
    ("DELETE", "/v1/me/journal/images/:id"),
    ("GET", "/v1/me/journal/:id"),
    ("PATCH", "/v1/me/journal/:id"),
    ("DELETE", "/v1/me/journal/:id"),
    ("POST", "/v1/me/journal/:id/images"),
    ("GET", "/v1/journals/:id"),
    ("GET", "/v1/journals/:id/images/:image"),
    // Members' views; links and members-only details checked in the handler.
    ("GET", "/v1/live-calls"),
    ("GET", "/v1/live-calls/next"),
    ("GET", "/v1/live-calls/:id"),
    ("GET", "/v1/me/live-alerts"),
    ("PUT", "/v1/me/live-alerts"),
    ("GET", "/v1/hubs"),
    ("GET", "/v1/hubs/:id"),
    ("GET", "/v1/events"),
    ("GET", "/v1/events/next"),
    ("GET", "/v1/events/:id"),
    ("PUT", "/v1/events/:id/rsvp"),
    ("DELETE", "/v1/events/:id/rsvp"),
    ("GET", "/v1/me/rsvps"),
    ("GET", "/v1/events/:id/ics"),
    ("GET", "/v1/me/calendar-feed"),
    ("POST", "/v1/me/calendar-feed"),
    ("DELETE", "/v1/me/calendar-feed"),
    ("GET", "/v1/calendar/:file"),
    ("GET", "/v1/traders"),
    ("GET", "/v1/traders/:id"),
    ("GET", "/v1/traders/:id/avatar"),
    // A provider's own profile: checked in the handler.
    ("GET", "/v1/me/trader-profile"),
    ("PATCH", "/v1/me/trader-profile"),
    ("PUT", "/v1/me/trader-profile/avatar"),
    ("DELETE", "/v1/me/trader-profile/avatar"),
];
