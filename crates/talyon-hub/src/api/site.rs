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

/// What the site may load: only its own files, the hub on the same origin,
/// and an optional user-run loopback relay on localhost/127.0.0.1. No frames,
/// no inline script or style, and no plug-ins.
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; \
font-src 'self'; connect-src 'self' ws://127.0.0.1:* ws://localhost:* ws://[::1]:* wss://127.0.0.1:* wss://localhost:* wss://[::1]:*; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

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
    Ok(Json(site_info(&hub, &t, &host)))
}

/// What the site is told about itself: `GET /v1/site`, and inside index.html.
fn site_info(hub: &Hub, t: &store::Tenant, host: &str) -> Value {
    let mut brand = super::brand::public_brand(t);
    brand["site"] = site_offer(hub, t);
    brand["site"]["social"] = serde_json::json!(hub.social.offered(host));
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

/// One page of the site as search engines and link previews are told of it.
/// `web/src/app/pages.json` is the same file for the browser's side; a web
/// test keeps the two equal.
#[derive(Debug, Clone, Deserialize)]
struct SitePage {
    path: String,
    /// `{name}` in any text is the brand's name.
    title: String,
    description: String,
    heading: String,
    text: Vec<String>,
    /// `/social/<image>-1.jpg`. Talyon's own artwork, so only its pages use it.
    image: String,
    image_alt: String,
    index: bool,
    /// The part of the site this page belongs to, when not every brand has it.
    #[serde(default)]
    needs: Option<String>,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SitePages {
    /// The first part of every address the app answers.
    sections: Vec<String>,
    pages: Vec<SitePage>,
}

static PAGES: std::sync::LazyLock<SitePages> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("pages.json")).expect("pages.json is checked by a test")
});

/// The site as one visitor's address sees it.
struct SiteView<'a> {
    tenant: &'a store::Tenant,
    /// The brand's main address, which every page names as its own: the same
    /// page also opens on `live.` and `training.`.
    root: &'a str,
    host: &'a str,
    /// `GET /v1/site` for this brand.
    info: &'a Value,
}

impl SiteView<'_> {
    fn has(&self, part: &str) -> bool {
        self.info["site"][part].as_bool().unwrap_or(false)
    }

    /// Talyon itself, not a brand running on it (`isHouse` on the web).
    fn house(&self) -> bool {
        self.tenant.name == "Talyon"
    }

    fn offers(&self, page: &SitePage) -> bool {
        page.needs.as_deref().is_none_or(|part| match part {
            // About Talyon's own models, so no other brand's site shows it.
            "house" => self.house(),
            part => self.has(part),
        })
    }

    fn page(&self, path: &str) -> Option<&'static SitePage> {
        let path = match path.trim_end_matches('/') {
            "" if self.host.starts_with("training.") => "/training",
            "" => "/",
            p => p,
        };
        PAGES
            .pages
            .iter()
            .find(|p| p.path == path && self.offers(p))
    }

    fn text(&self, s: &str) -> String {
        s.replace("{name}", &self.tenant.name)
    }
}

/// Whether the app answers this address, or only says "not found".
fn known_page(path: &str) -> bool {
    let first = path.trim_start_matches('/').split('/').next().unwrap_or("");
    first.is_empty() || PAGES.sections.iter().any(|s| s == first)
}

/// The brand's main address for a host: `live.brand.com` is `brand.com`, but
/// only while that is the same brand's.
fn root_host(hub: &Hub, host: &str, brand: &str) -> String {
    const PARTS: &[&str] = &[
        "www",
        "live",
        "app",
        "trade",
        "training",
        "monitoring",
        "api",
    ];
    if let Some((first, rest)) = host.split_once('.') {
        let same = || matches!(brand_for_host(hub, rest), Ok(Some(t)) if t.id == brand);
        if PARTS.contains(&first) && rest.contains('.') && same() {
            return rest.to_string();
        }
    }
    host.to_string()
}

/// `robots.txt`. Private pages are not listed: each says `noindex` itself,
/// which a crawler only sees if it may read the page. The logo and the few
/// answers public pages are drawn from stay open.
fn render_robots_txt(host: &str, root: &str) -> String {
    if host.starts_with("monitoring.") || host.starts_with("api.") {
        return "User-agent: *\nDisallow: /\n".to_string();
    }
    format!(
        "User-agent: *\nDisallow: /v1/\nDisallow: /admin\nAllow: /v1/tenants/\nAllow: /v1/site\nAllow: /v1/public/\nAllow: /v1/partners/plans\nAllow: /v1/app/\n\nSitemap: https://{root}/sitemap.xml\n"
    )
}

/// Every page this brand wants found, at its main address.
fn render_sitemap_xml(site: &SiteView) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for page in PAGES.pages.iter().filter(|p| p.index && site.offers(p)) {
        xml.push_str(&format!(
            "  <url><loc>https://{}{}</loc></url>\n",
            site.root, page.path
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
fn brand_head(site: &SiteView, path: &str) -> String {
    let t = site.tenant;
    let page = site.page(path);
    // A private page's link preview is the home page's; it is never indexed.
    let shown = page.unwrap_or(&PAGES.pages[0]);
    let origin = format!("https://{}", site.root);
    let url = format!("{origin}{}", shown.path);
    let title = site.text(&shown.title);
    let about = site.text(&shown.description);
    let index = page.is_some_and(|p| p.index)
        && !["live.", "monitoring.", "api."]
            .iter()
            .any(|h| site.host.starts_with(h));
    let meta = |kind: &str, key: &str, value: &str| {
        format!(
            "<meta {kind}=\"{key}\" content=\"{}\" />\n",
            html_escape(value)
        )
    };
    let mut head = format!(
        "<title>{}</title>\n<link rel=\"manifest\" href=\"/site.webmanifest\" />\n",
        html_escape(&title)
    );
    head += &meta("name", "description", &about);
    head += &meta(
        "name",
        "robots",
        if index {
            "index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1"
        } else {
            "noindex, nofollow"
        },
    );
    head += &format!(
        "<link rel=\"canonical\" href=\"{}\" />\n",
        html_escape(&url)
    );
    head += &meta("name", "theme-color", &t.accent);
    head += &meta("property", "og:type", "website");
    head += &meta("property", "og:locale", "en_GB");
    head += &meta("property", "og:site_name", &t.name);
    head += &meta("property", "og:title", &title);
    head += &meta("property", "og:description", &about);
    head += &meta("property", "og:url", &url);
    head += &meta("name", "twitter:title", &title);
    head += &meta("name", "twitter:description", &about);
    let logo = t.has_logo.then(|| format!("/v1/tenants/{}/logo", t.id));
    if let Some(logo) = &logo {
        let logo = html_escape(logo);
        head += &format!(
            "<link rel=\"icon\" href=\"{logo}\" />\n<link rel=\"apple-touch-icon\" href=\"{logo}\" />\n"
        );
    }
    if site.house() {
        let image = format!("{origin}/social/{}-1.jpg", shown.image);
        head += &meta("name", "twitter:card", "summary_large_image");
        head += &meta("property", "og:image", &image);
        head += &meta("property", "og:image:type", "image/jpeg");
        head += &meta("property", "og:image:width", "1200");
        head += &meta("property", "og:image:height", "630");
        head += &meta("property", "og:image:alt", &shown.image_alt);
        head += &meta("name", "twitter:image", &image);
        head += &meta("name", "twitter:image:alt", &shown.image_alt);
    } else {
        head += &meta("name", "twitter:card", "summary");
        if let Some(logo) = &logo {
            head += &meta("property", "og:image", &format!("{origin}{logo}"));
            head += &meta("name", "twitter:image", &format!("{origin}{logo}"));
        }
    }
    if index {
        // Data, not a script, so the policy allows it. `<` is escaped so no
        // text can close the element.
        let data = structured_data(site, shown, &origin, logo.as_deref());
        head += &format!(
            "<script type=\"application/ld+json\">{}</script>\n",
            data.to_string().replace('<', "\\u003c")
        );
    }
    head
}

/// The same facts for search engines, in schema.org's words.
fn structured_data(site: &SiteView, page: &SitePage, origin: &str, logo: Option<&str>) -> Value {
    use serde_json::json;
    let name = &site.tenant.name;
    let org = format!("{origin}/#organization");
    let url = format!("{origin}{}", page.path);
    let mut owner =
        json!({ "@type": "Organization", "@id": org, "name": name, "url": format!("{origin}/") });
    if let Some(logo) = logo {
        owner["logo"] = json!(format!("{origin}{logo}"));
    }
    let mut graph = vec![owner];
    if page.path == "/" {
        graph.push(json!({
            "@type": "WebSite", "@id": format!("{origin}/#website"), "name": name,
            "url": format!("{origin}/"), "inLanguage": "en-GB", "publisher": { "@id": org },
        }));
        if site.house() {
            graph.push(json!({
                "@type": "SoftwareApplication", "name": name, "url": format!("{origin}/"),
                "description": site.text(&page.description), "applicationCategory": "FinanceApplication",
                "operatingSystem": "Web, Android", "publisher": { "@id": org },
                "image": format!("{origin}/social/{}-1.jpg", page.image),
                "offers": { "@type": "Offer", "price": "0", "priceCurrency": "GBP" },
            }));
        }
    }
    if page.kind.as_deref() == Some("course") {
        graph.push(json!({
            "@type": "Course", "name": page.heading, "description": site.text(&page.description),
            "url": url, "inLanguage": "en-GB", "isAccessibleForFree": true, "provider": { "@id": org },
        }));
    }
    if let Some(parent) = page
        .parent
        .as_ref()
        .and_then(|path| PAGES.pages.iter().find(|p| &p.path == path))
    {
        let crumb = |n: u8, label: &str, path: &str| json!({ "@type": "ListItem", "position": n, "name": label, "item": format!("{origin}{path}") });
        let short = |p: &SitePage| p.title.split(" | ").next().unwrap_or(&p.title).to_string();
        graph.push(json!({
            "@type": "BreadcrumbList",
            "itemListElement": [crumb(1, name, "/"), crumb(2, &short(parent), &parent.path), crumb(3, &page.heading, &page.path)],
        }));
    }
    json!({ "@context": "https://schema.org", "@graph": graph })
}

/// The page in plain words, for a reader that runs no scripts.
fn plain_page(site: &SiteView, path: &str) -> String {
    let Some(page) = site.page(path) else {
        return String::new();
    };
    let mut out = format!("<h1>{}</h1>\n", html_escape(&site.text(&page.heading)));
    for line in &page.text {
        out += &format!("<p>{}</p>\n", html_escape(&site.text(line)));
    }
    out += "<ul>\n";
    for p in PAGES.pages.iter().filter(|p| p.index && site.offers(p)) {
        out += &format!(
            "<li><a href=\"{}\">{}</a></li>\n",
            p.path,
            html_escape(&site.text(&p.heading))
        );
    }
    out + "</ul>\n"
}

/// `text` with everything between a pair of marks, and the marks, replaced.
fn fill(text: String, mark: &str, with: &str) -> String {
    let (start, end) = (format!("<!--{mark}-->"), format!("<!--/{mark}-->"));
    match (text.find(&start), text.find(&end)) {
        (Some(a), Some(b)) if a < b => format!("{}{with}{}", &text[..a], &text[b + end.len()..]),
        _ => text,
    }
}

/// index.html with its marked blocks replaced by the brand's own, and the
/// answer of `GET /v1/site` in a meta tag: the app starts without asking. A build
/// without the marks is served as it is.
fn brand_page(page: Vec<u8>, site: &SiteView, path: &str) -> Vec<u8> {
    let text = match String::from_utf8(page) {
        Ok(text) => text,
        Err(e) => return e.into_bytes(),
    };
    let head = format!(
        "{}<meta name=\"hub-site\" content=\"{}\" />\n",
        brand_head(site, path),
        html_escape(&site.info.to_string())
    );
    let text = fill(text, "brand-head", &head);
    fill(text, "brand-page", &plain_page(site, path)).into_bytes()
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
    if req_path == "/favicon.ico" && brand.has_logo {
        let logo = format!("/v1/tenants/{}/logo", brand.id);
        return axum::response::Redirect::temporary(&logo).into_response();
    }
    // As `GET /v1/site` answers: under the brand's own name.
    let info = {
        let mut t = brand.clone();
        t.name = own_name;
        site_info(&hub, &t, &host)
    };
    let root_name = root_host(&hub, &host, &brand.id);
    let site = SiteView {
        tenant: &brand,
        root: &root_name,
        host: &host,
        info: &info,
    };
    if req_path == "/robots.txt" {
        let body = if *req.method() == Method::HEAD {
            Vec::new()
        } else {
            render_robots_txt(&host, &root_name).into_bytes()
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
            render_sitemap_xml(&site).into_bytes()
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
    let is_page = file.file_name().is_some_and(|n| n == "index.html");
    let bytes = if is_page {
        brand_page(bytes, &site, req_path)
    } else {
        bytes
    };
    // The app still draws its own "not found" page.
    let status = if is_page && req_path != "/index.html" && !known_page(req_path) {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::OK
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
        (status, [(header::CONTENT_TYPE, content_type(&file))], body).into_response(),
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
        let info = serde_json::json!({"id": "tmt", "name": "T<M> & \"T\""});
        let site = SiteView {
            tenant: &t,
            root: "tmt.example",
            host: "tmt.example",
            info: &info,
        };
        let page = String::from_utf8(brand_page(built.into(), &site, "/")).unwrap();
        assert!(
            page.contains("<title>T&lt;M&gt; &amp; &quot;T&quot;: the MT5"),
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
        for path in PAGES
            .pages
            .iter()
            .map(|p| p.path.as_str())
            .chain(["/trade"])
        {
            let page = String::from_utf8(brand_page(built.into(), &site, path)).unwrap();
            for other in ["talyon", "/social/", "github", "kedge"] {
                assert!(!page.to_lowercase().contains(other), "{path}: {other}");
            }
            let data = page
                .split("ld+json\">")
                .nth(1)
                .and_then(|s| s.split("</script>").next());
            if let Some(data) = data {
                let data: Value = serde_json::from_str(data).unwrap();
                assert_eq!(data["@graph"][0]["name"], "T<M> & \"T\"");
            }
        }
        assert_eq!(brand_page(b"plain".to_vec(), &site, "/"), b"plain");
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
    fn every_public_page_has_its_own_preview_and_private_ones_stay_out_of_search() {
        let c = crate::db::open_in_memory().unwrap();
        store::create_tenant(&c, "house", "Talyon", "#112233").unwrap();
        let mut t = store::tenant(&c, "house").unwrap().unwrap();
        t.has_logo = true;
        let info = serde_json::json!({"site": {"training": true, "partners": true}});
        let on = |host| SiteView {
            tenant: &t,
            root: "talyon.example",
            host,
            info: &info,
        };
        let site = on("talyon.example");
        let mut seen = std::collections::HashSet::new();
        for p in &PAGES.pages {
            let head = brand_head(&site, &p.path);
            let url = format!("https://talyon.example{}", p.path);
            assert!(
                head.contains(&format!("property=\"og:url\" content=\"{url}\"")),
                "{head}"
            );
            assert!(head.contains(&format!("rel=\"canonical\" href=\"{url}\"")));
            assert!(head.contains(&format!(
                "content=\"https://talyon.example/social/{}-1.jpg\"",
                p.image
            )));
            assert_eq!(
                head.contains("content=\"index, follow"),
                p.index,
                "{}",
                p.path
            );
            assert!(!head.contains("{name}"));
            assert!(
                seen.insert(&p.title) && seen.insert(&p.description),
                "{} repeats",
                p.path
            );
            assert!(known_page(&p.path));
            assert!(
                p.parent
                    .iter()
                    .all(|x| PAGES.pages.iter().any(|p| &p.path == x))
            );
        }
        for private in ["/trade", "/settings/accounts", "/nope"] {
            assert!(brand_head(&site, private).contains("content=\"noindex, nofollow\""));
        }
        assert!(brand_head(&on("live.talyon.example"), "/").contains("noindex"));
        // The training address opens the training page, and says where it lives.
        assert!(
            brand_head(&on("training.talyon.example"), "/")
                .contains("rel=\"canonical\" href=\"https://talyon.example/training\"")
        );
        assert!(
            plain_page(&site, "/").contains("<h1>You set the limit. Talyon holds you to it.</h1>")
        );
        assert!(!known_page("/nope") && !known_page("/apps") && known_page("/journal/41"));
    }

    #[test]
    fn robots_and_sitemap_name_only_what_the_brand_has() {
        let c = crate::db::open_in_memory().unwrap();
        store::create_tenant(&c, "acme", "Acme", "#112233").unwrap();
        let t = store::tenant(&c, "acme").unwrap().unwrap();
        let map = |info: Value| {
            render_sitemap_xml(&SiteView {
                tenant: &t,
                root: "acme.example",
                host: "acme.example",
                info: &info,
            })
        };
        let all = map(serde_json::json!({"site": {"training": true, "partners": true}}));
        for path in [
            "/",
            "/app",
            "/chart",
            "/affiliates",
            "/training/course/risk-foundation",
        ] {
            assert!(
                all.contains(&format!("<loc>https://acme.example{path}</loc>")),
                "{path}"
            );
        }
        assert!(!all.contains("/sign-in"));
        assert!(!all.contains("/benchmarks"), "Talyon's own page");
        let few = map(Value::Null);
        assert!(few.contains("/app<") && !few.contains("/training") && !few.contains("/partners"));

        let robots = render_robots_txt("acme.example", "acme.example");
        assert!(robots.contains("Sitemap: https://acme.example/sitemap.xml"));
        assert!(robots.contains("Allow: /v1/tenants/") && !robots.contains("/chart"));
        assert!(
            render_robots_txt("monitoring.acme.example", "acme.example").ends_with("Disallow: /\n")
        );
    }
}
