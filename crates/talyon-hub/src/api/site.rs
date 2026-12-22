//! The brand websites. One built site (web/dist, `[web] dir`) is served on
//! every brand's own domain; the domain picks the brand (`[web.domains]`).
//!
//! The site's files are the router's fallback, not routes in the table: the
//! table is the API, and every API path is matched before this runs. So the
//! fallback refuses every path under the API's own prefixes, answers only GET
//! and HEAD, and only on the domain of an active brand.

use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::{Query, Request, State as AxState};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::Value;

use super::{ApiError, ApiResult, State};
use crate::hub::Hub;
use crate::store;

/// What the site may load: only its own files and the hub on the same
/// origin. No frames, no inline script or style, and no plug-ins.
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; \
font-src 'self'; connect-src 'self'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// Paths that belong to the API or the staff page, never to the site: these
/// and everything under them. (The watcher's `/signals/inbound` is the one
/// API path outside them; the site's own `/signals` page is not under it.)
const RESERVED: &[&str] = &["/v1", "/admin", "/health", "/signals/inbound"];

/// The host a request was made to: lower case, without a port. Only the
/// request's own host, never a forwarded header a client could set.
pub fn request_host(uri: &Uri, headers: &HeaderMap) -> Option<String> {
    let raw = uri
        .host()
        .map(str::to_string)
        .or_else(|| headers.get(header::HOST)?.to_str().ok().map(str::to_string))?;
    let host = match raw.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => raw.as_str(),
    };
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// The active brand whose domain (or subdomain of a registered apex domain)
/// this host belongs to.
pub fn brand_for_host(hub: &Hub, host: &str) -> ApiResult<Option<store::Tenant>> {
    let id = match hub.cfg.web.domains.get(host) {
        Some(id) => Some(id),
        None => {
            // First-class SaaS custom CNAME domains (tenant_domains) or approved partner addresses.
            let c = hub.db.lock().unwrap();
            if let Some(id) = crate::domains::brand_for_domain(&c, host)? {
                return Ok(store::tenant(&c, &id)?.filter(|t| t.active()));
            }
            if let Some(id) = crate::partners::brand_at(&c, host)? {
                return Ok(store::tenant(&c, &id)?.filter(|t| t.active()));
            }
            drop(c);
            // Longest matching registered suffix so a single white-label apex
            // entry ("brand.com" = "brand") covers www., live., monitoring.,
            // training., and api. subdomains automatically.
            hub.cfg
                .web
                .domains
                .iter()
                .filter(|(domain, _)| {
                    host.len() > domain.len() + 1
                        && host.ends_with(domain.as_str())
                        && host.as_bytes()[host.len() - domain.len() - 1] == b'.'
                })
                .max_by_key(|(domain, _)| domain.len())
                .map(|(_, id)| id)
        }
    };
    let Some(id) = id else { return Ok(None) };
    let c = hub.db.lock().unwrap();
    Ok(store::tenant(&c, id)?.filter(|t| t.active()))
}

/// The shared apex domain (e.g. `talyon.example`) owned by `tenant_id`
/// that covers `host`, used to scope the cross-subdomain SSO cookie without
/// ever leaking across brands or into public suffixes.
pub fn sso_cookie_domain(hub: &Hub, host: &str, tenant_id: &str) -> Option<String> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || host.parse::<std::net::IpAddr>().is_ok() {
        return None;
    }
    // Shortest domain registered to this tenant in config or DB (`tenant_domains`)
    // that equals or suffixes `host` (must have at least one dot so we never set a TLD cookie).
    let cfg_match = hub
        .cfg
        .web
        .domains
        .iter()
        .filter(|(domain, id)| {
            id.as_str() == tenant_id
                && domain.contains('.')
                && (host == **domain
                    || (host.len() > domain.len() + 1
                        && host.ends_with(domain.as_str())
                        && host.as_bytes()[host.len() - domain.len() - 1] == b'.'))
        })
        .min_by_key(|(domain, _)| domain.len())
        .map(|(domain, _)| domain.clone());

    let db_match = {
        let c = hub.db.lock().unwrap();
        crate::domains::cookie_domain_for_tenant(&c, &host, tenant_id)
            .ok()
            .flatten()
    };

    match (cfg_match, db_match) {
        (Some(a), Some(b)) => Some(if a.len() <= b.len() { a } else { b }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Resolve the SSO cookie's tenant namespace and optional shared Domain
/// attribute for a user in `tenant_id` signing in on `host`.
///
/// 1. If `host` belongs to a domain directly registered to `tenant_id`, use
///    that tenant's own cookie and apex domain.
/// 2. Otherwise, if `host` belongs to the active platform tenant's domain
///    (single-domain multi-brand hosting), scope the cookie to the platform
///    tenant's shared domain so members of any active brand share SSO across
///    the platform's subdomains.
/// 3. Non-platform white-label domains remain strictly brand-isolated.
pub fn sso_cookie_scope(hub: &Hub, host: &str, tenant_id: &str) -> (String, Option<String>) {
    if let Some(domain) = sso_cookie_domain(hub, host, tenant_id) {
        return (tenant_id.to_string(), Some(domain));
    }
    if let Ok(Some(host_brand)) = brand_for_host(hub, host) {
        if host_brand.platform {
            let domain = sso_cookie_domain(hub, host, &host_brand.id);
            return (host_brand.id, domain);
        }
    }
    (tenant_id.to_string(), None)
}

#[derive(Deserialize)]
pub struct TlsCheckQuery {
    domain: String,
}

/// `GET /v1/tls/check?domain=<host>`: on-demand TLS / reverse-proxy allow-list
/// endpoint (Caddy `on_demand_tls.ask`, Traefik, or Cloudflare for SaaS).
/// Returns 200 OK only when `domain` resolves to an active brand.
pub async fn tls_check(
    AxState(hub): AxState<State>,
    Query(q): Query<TlsCheckQuery>,
) -> ApiResult<Json<Value>> {
    let host = crate::domains::normalize_host(&q.domain);
    if !crate::partners::valid_host(&host) {
        return Err(ApiError::not_found());
    }
    let t = brand_for_host(&hub, &host)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "domain": host,
        "tenant_id": t.id,
    })))
}

/// `GET /v1/site`: the brand of the domain the site was loaded from, in the
/// same shape as `GET /v1/tenants/{brand}`.
pub async fn site(
    AxState(hub): AxState<State>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let host = request_host(&uri, &headers).ok_or_else(ApiError::not_found)?;
    let t = brand_for_host(&hub, &host)?.ok_or_else(ApiError::not_found)?;
    Ok(Json(site_info(&hub, &t)))
}

/// What the site is told about itself: `GET /v1/site`, and inside index.html.
fn site_info(hub: &Hub, t: &store::Tenant) -> Value {
    let mut brand = super::brand::public_brand(t);
    brand["site"] = site_offer(hub, t);
    brand["broker_websocket_origins"] = serde_json::json!(hub.cfg.web.broker_websocket_origins);
    brand
}

/// What this brand's public website is called and offers for download.
fn site_offer(hub: &Hub, t: &store::Tenant) -> Value {
    let s = hub.cfg.web.sites.get(&t.id).cloned().unwrap_or_default();
    serde_json::json!({
        "name": s.name.unwrap_or_else(|| t.name.clone()),
        "app": s.app.unwrap_or_else(|| t.id.clone()),
        "signal_free": s.signal_free,
        "training": s.training,
        "partners": t.platform && !hub.cfg.partners.plans.is_empty(),
        "shared_login": t.platform,
        "package": s.package,
        "package_files": s.package_files,
    })
}

/// The file a site path names, inside `root`: a strict character set, no
/// `..`, no percent escapes, no drive letters or backslashes. `/` and any
/// path without a file extension is a page of the app, served index.html.
pub fn site_file(root: &Path, path: &str) -> Option<PathBuf> {
    if RESERVED
        .iter()
        .any(|p| path == *p || path.starts_with(&format!("{p}/")))
    {
        return None;
    }
    let rel = path.strip_prefix('/')?;
    if rel.len() > 200
        || !rel
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'-' | b'_'))
    {
        return None;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts
        .iter()
        .any(|p| *p == ".." || *p == "." || p.starts_with('.'))
    {
        return None;
    }
    let last = parts.last().copied().unwrap_or("");
    if rel.is_empty() || !last.contains('.') {
        return Some(root.join("index.html"));
    }
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    Some(parts.iter().fold(root.to_path_buf(), |acc, p| acc.join(p)))
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Host-aware `robots.txt`: indexes the apex landing page & `training.*` public
/// curriculum/calculators while preventing duplicate indexing of `live.*`/`monitoring.*`.
pub fn render_robots_txt(host: &str) -> String {
    let h = host.trim().to_ascii_lowercase();
    if h.starts_with("monitoring.") || h.starts_with("live.") || h.starts_with("api.") {
        return "User-agent: *\nDisallow: /\n".to_string();
    }
    if h.starts_with("training.") {
        return format!(
            "User-agent: *\nAllow: /$\nAllow: /training\nAllow: /training/tools\nAllow: /training/course/\nAllow: /terms\nAllow: /licences\nDisallow: /account\nDisallow: /monitor\nDisallow: /crm\nDisallow: /v1/\n\nSitemap: https://{h}/sitemap.xml\n"
        );
    }
    format!(
        "User-agent: *\nAllow: /$\nAllow: /app\nAllow: /partners\nAllow: /training\nAllow: /training/tools\nAllow: /training/course/\nAllow: /terms\nAllow: /licences\nDisallow: /account\nDisallow: /chart\nDisallow: /trade\nDisallow: /journal\nDisallow: /signals\nDisallow: /monitor\nDisallow: /crm\nDisallow: /sign-in\nDisallow: /create-account\nDisallow: /v1/\n\nSitemap: https://{h}/sitemap.xml\n"
    )
}

/// Host-aware XML sitemap listing every public indexable route for this brand domain.
pub fn render_sitemap_xml(host: &str) -> String {
    let h = host.trim().to_ascii_lowercase();
    let entries: Vec<(&str, &str, &str)> = if h.starts_with("training.") {
        vec![
            ("/", "1.0", "weekly"),
            ("/training/tools", "0.95", "weekly"),
            ("/training/course/risk-foundation", "0.9", "weekly"),
            ("/training/course/trade-management", "0.85", "weekly"),
            ("/training/course/charting-structure", "0.85", "weekly"),
            ("/training/course/broker-mechanics", "0.8", "monthly"),
            ("/training/course/gold-fundamentals", "0.85", "weekly"),
            ("/training/course/orderflow-mastery", "0.85", "weekly"),
            ("/training/course/prop-survival", "0.85", "weekly"),
            ("/training/course/pine-script-lab", "0.85", "weekly"),
            ("/training/course/psychology-review", "0.85", "weekly"),
            ("/terms", "0.5", "monthly"),
        ]
    } else {
        vec![
            ("/", "1.0", "weekly"),
            ("/app", "0.9", "weekly"),
            ("/partners", "0.7", "monthly"),
            ("/training", "0.9", "weekly"),
            ("/training/tools", "0.85", "weekly"),
            ("/terms", "0.5", "monthly"),
            ("/licences", "0.4", "monthly"),
        ]
    };
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for (path, prio, freq) in entries {
        xml.push_str(&format!(
            "  <url>\n    <loc>https://{h}{path}</loc>\n    <changefreq>{freq}</changefreq>\n    <priority>{prio}</priority>\n  </url>\n"
        ));
    }
    xml.push_str("</urlset>\n");
    xml
}

/// Text made safe inside an HTML element or a quoted attribute.
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// What the page says about itself before any script runs: what a link
/// preview, a search engine and the browser tab read. All of it the brand's.
fn brand_head(t: &store::Tenant, host: &str) -> String {
    let name = html_escape(&t.name);
    let about = format!("{name}: trade, chart and follow your signals on web, phone and desktop.");
    let origin = html_escape(&format!("https://{host}"));
    let meta = |kind: &str, key: &str, value: &str| {
        format!("<meta {kind}=\"{key}\" content=\"{value}\" />\n")
    };
    let mut head =
        format!("<title>{name}</title>\n<link rel=\"manifest\" href=\"/site.webmanifest\" />\n");
    head += &meta("name", "description", &about);
    head += &meta("name", "theme-color", &html_escape(&t.accent));
    head += &meta("property", "og:type", "website");
    head += &meta("property", "og:site_name", &name);
    head += &meta("property", "og:title", &name);
    head += &meta("property", "og:description", &about);
    head += &meta("property", "og:url", &format!("{origin}/"));
    head += &meta("name", "twitter:card", "summary");
    head += &meta("name", "twitter:title", &name);
    head += &meta("name", "twitter:description", &about);
    if t.has_logo {
        let logo = format!("/v1/tenants/{}/logo", html_escape(&t.id));
        head += &format!(
            "<link rel=\"icon\" href=\"{logo}\" />\n<link rel=\"apple-touch-icon\" href=\"{logo}\" />\n"
        );
        head += &meta("property", "og:image", &format!("{origin}{logo}"));
        head += &meta("name", "twitter:image", &format!("{origin}{logo}"));
    }
    head
}

/// index.html with its marked block replaced by the brand's own, and the
/// answer of `GET /v1/site` in a meta tag: the app starts without asking. A build
/// without the marks is served as it is.
fn brand_page(page: Vec<u8>, t: &store::Tenant, host: &str, info: &Value) -> Vec<u8> {
    const START: &str = "<!--brand-head-->";
    const END: &str = "<!--/brand-head-->";
    let Ok(text) = std::str::from_utf8(&page) else {
        return page;
    };
    let (Some(a), Some(b)) = (text.find(START), text.find(END)) else {
        return page;
    };
    if b < a {
        return page;
    }
    format!(
        "{}{}<meta name=\"hub-site\" content=\"{}\" />\n{}",
        &text[..a],
        brand_head(t, host),
        html_escape(&info.to_string()),
        &text[b + END.len()..]
    )
    .into_bytes()
}

/// The installed website's name, colour and icon.
fn brand_manifest(t: &store::Tenant) -> Value {
    let icons: Vec<Value> = if t.has_logo {
        vec![serde_json::json!({ "src": format!("/v1/tenants/{}/logo", t.id), "sizes": "any" })]
    } else {
        Vec::new()
    };
    serde_json::json!({
        "name": t.name, "short_name": t.name, "start_url": "/", "display": "standalone",
        "background_color": "#0b0f17", "theme_color": t.accent, "icons": icons,
    })
}

fn with_site_headers(
    mut resp: Response,
    cache: &'static str,
    origins: &[crate::browser_policy::BrokerWebSocketOrigin],
) -> Response {
    let h = resp.headers_mut();
    let policy = crate::browser_policy::content_security_policy(CONTENT_SECURITY_POLICY, origins);
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_str(&policy)
            .expect("validated broker origins produce a valid CSP header"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    resp
}

/// The router's fallback: a site file on a brand's domain, else the API's
/// JSON "not found".
pub async fn fallback(AxState(hub): AxState<State>, req: Request) -> Response {
    let not_found = || ApiError::not_found().into_response();
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        return not_found();
    }
    let Some(root) = hub.cfg.web.dir.clone() else {
        return not_found();
    };
    let Some(host) = request_host(req.uri(), req.headers()) else {
        return not_found();
    };
    let own_name;
    let brand = match brand_for_host(&hub, &host) {
        Ok(Some(mut t)) => {
            own_name = t.name.clone();
            if let Some(name) = hub.cfg.web.sites.get(&t.id).and_then(|s| s.name.clone()) {
                t.name = name;
            }
            t
        }
        Ok(None) => return not_found(),
        Err(e) => return e.into_response(),
    };
    let req_path = req.uri().path();
    if req_path == "/robots.txt" {
        let body = if *req.method() == Method::HEAD {
            Vec::new()
        } else {
            render_robots_txt(&host).into_bytes()
        };
        return with_site_headers(
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                body,
            )
                .into_response(),
            "public, max-age=3600",
            &hub.cfg.web.broker_websocket_origins,
        );
    }
    if req_path == "/sitemap.xml" {
        let body = if *req.method() == Method::HEAD {
            Vec::new()
        } else {
            render_sitemap_xml(&host).into_bytes()
        };
        return with_site_headers(
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
                body,
            )
                .into_response(),
            "public, max-age=3600",
            &hub.cfg.web.broker_websocket_origins,
        );
    }
    if req_path == "/site.webmanifest" {
        let body = if *req.method() == Method::HEAD {
            Vec::new()
        } else {
            brand_manifest(&brand).to_string().into_bytes()
        };
        return with_site_headers(
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "application/manifest+json")],
                body,
            )
                .into_response(),
            "no-cache",
            &hub.cfg.web.broker_websocket_origins,
        );
    }
    let Some(file) = site_file(&root, req_path) else {
        return not_found();
    };
    let Ok(bytes) = tokio::fs::read(&file).await else {
        return not_found();
    };
    let bytes = if file.file_name().is_some_and(|n| n == "index.html") {
        // As `GET /v1/site` answers: under the brand's own name.
        let mut t = brand.clone();
        t.name = own_name;
        brand_page(bytes, &brand, &host, &site_info(&hub, &t))
    } else {
        bytes
    };
    // Built assets carry a content hash in their name, so they never change.
    let cache = if req.uri().path().starts_with("/assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let body = if *req.method() == Method::HEAD {
        Vec::new()
    } else {
        bytes
    };
    with_site_headers(
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, content_type(&file))],
            body,
        )
            .into_response(),
        cache,
        &hub.cfg.web.broker_websocket_origins,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_and_its_install_prompt_carry_only_the_brand_asked_for() {
        let c = crate::db::open_in_memory().unwrap();
        store::create_tenant(&c, "tmt", "T<M> & \"T\"", "#112233").unwrap();
        let mut t = store::tenant(&c, "tmt").unwrap().unwrap();
        t.has_logo = true;
        // The built page is not in the hub's own source tree.
        let built = "<head><!--brand-head--><title>Trading platform</title><!--/brand-head--><script src=\"/app.js\"></script></head>";
        let page = String::from_utf8(brand_page(
            built.into(),
            &t,
            "tmt.example",
            &serde_json::json!({"id": "tmt", "name": "T<M> & \"T\""}),
        ))
        .unwrap();
        assert!(
            page.contains("<title>T&lt;M&gt; &amp; &quot;T&quot;</title>"),
            "{page}"
        );
        assert!(page.contains("https://tmt.example/v1/tenants/tmt/logo"));
        assert!(
            page.contains("<meta name=\"hub-site\" content=\"{&quot;id&quot;:&quot;tmt&quot;,&quot;name&quot;:&quot;T&lt;M&gt; &amp; \\&quot;T\\&quot;&quot;}\" />"),
            "{page}"
        );
        assert!(!page.contains("Trading platform") && !page.contains("brand-head"));
        assert!(
            page.contains("src=\"/app.js\""),
            "the app itself is untouched"
        );
        for other in ["talyon", "talyon", "kedge"] {
            assert!(!page.to_lowercase().contains(other), "{other}");
        }
        assert_eq!(
            brand_page(b"plain".to_vec(), &t, "x", &Value::Null),
            b"plain"
        );
        let m = brand_manifest(&t);
        assert_eq!(
            (m["name"].as_str(), m["theme_color"].as_str()),
            (Some("T<M> & \"T\""), Some("#112233"))
        );
        t.has_logo = false;
        assert_eq!(brand_manifest(&t)["icons"], serde_json::json!([]));
    }

    #[test]
    fn site_paths_stay_inside_the_built_folder() {
        let root = Path::new("/srv/web");
        let index = Some(root.join("index.html"));
        assert_eq!(site_file(root, "/"), index);
        assert_eq!(
            site_file(root, "/signals"),
            index,
            "an app page is index.html"
        );
        assert_eq!(site_file(root, "/channels/42"), index);
        assert_eq!(
            site_file(root, "/signals"),
            index,
            "the site's page, not the watcher's path"
        );
        assert_eq!(
            site_file(root, "/assets/index-abc123.js"),
            Some(root.join("assets").join("index-abc123.js"))
        );
        for bad in [
            "/../hub.db",
            "/assets/../../hub.db",
            "/assets/%2e%2e/hub.db",
            "/assets\\..\\hub.db",
            "/C:/Windows/win.ini",
            "/.env",
            "/assets//x.js",
            "/v1/whatever",
            "/v1",
            "/admin",
            "/health",
            "/signals/inbound",
        ] {
            assert_eq!(site_file(root, bad), None, "{bad}");
        }
    }

    #[test]
    fn the_host_is_the_requests_own_without_its_port() {
        let mut h = HeaderMap::new();
        h.insert(
            header::HOST,
            HeaderValue::from_static("Talyon.Example:8443"),
        );
        assert_eq!(
            request_host(&Uri::from_static("/"), &h).as_deref(),
            Some("talyon.example")
        );
        h.insert("x-forwarded-host", HeaderValue::from_static("tmt.example"));
        assert_eq!(
            request_host(&Uri::from_static("/"), &h).as_deref(),
            Some("talyon.example"),
            "a forwarded host is ignored"
        );
        assert_eq!(
            request_host(&Uri::from_static("/"), &HeaderMap::new()),
            None
        );
    }

    #[test]
    fn seo_robots_and_sitemap_are_host_aware_and_block_app_subdomains() {
        let apex_robots = render_robots_txt("talyon.example");
        assert!(apex_robots.contains("Allow: /$"));
        assert!(apex_robots.contains("Sitemap: https://talyon.example/sitemap.xml"));
        assert!(apex_robots.contains("Disallow: /monitor"));

        let live_robots = render_robots_txt("live.talyon.example");
        assert!(live_robots.contains("Disallow: /"));

        let mon_robots = render_robots_txt("monitoring.talyon.example");
        assert!(mon_robots.contains("Disallow: /"));

        let sitemap = render_sitemap_xml("talyon.example");
        assert!(sitemap.contains("<loc>https://talyon.example/</loc>"));
        assert!(sitemap.contains("<loc>https://talyon.example/app</loc>"));
        assert!(sitemap.contains("<loc>https://talyon.example/terms</loc>"));
    }
}
