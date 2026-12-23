//! TradingView snapshots on signals (platform spec, stage 5).
//!
//! A channel often posts a chart with its call as a TradingView snapshot link
//! (`tradingview.com/x/<id>/`, or the image itself on
//! `s3.tradingview.com/snapshots/...`). When a brand has the
//! `tradingview_snapshots` switch on, the hub fetches that image once, keeps
//! it, and shows it to the brand's members with the signal.
//!
//! Safety, in order:
//!
//! - Only the snapshot id is taken from the message. The URLs fetched are
//!   built here from that id, never copied from the text.
//! - Every URL fetched, and every redirect hop, must be https on an
//!   allow-listed TradingView host (no user, no odd port).
//! - Bodies are capped (5 MB for an image, 1 MB for the page) while they are
//!   read, with a timeout on the whole request.
//! - An image must say it is an image and its bytes must be a PNG, JPEG or
//!   WebP. Nothing else is stored.
//! - From the snapshot page only its own `og:image` is read, and only when it
//!   is the same snapshot's image on the allow-listed host.
//! - One fetch per snapshot: the result, success or failure, is kept, and
//!   posts that repeat a link while it is being fetched wait for that fetch.
//!
//! Delivery comes first: the signal is sent before the fetch starts, and the
//! image follows as a `signal_image` frame (and a replacing push) when ready.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use crate::storage::{Connection, OptionalExtension, params, q};
use async_trait::async_trait;

/// The largest image kept.
pub const MAX_IMAGE: usize = 5 * 1024 * 1024;
/// The largest snapshot page read, for its `og:image`.
pub const MAX_PAGE: usize = 1024 * 1024;
/// The whole request, connect to last byte.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// Fetches at once, across every link.
const CONCURRENT: usize = 2;

/// A TradingView snapshot id: letters and digits, as TradingView writes it
/// (case matters).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SnapshotId(String);

impl SnapshotId {
    pub fn parse(id: &str) -> Option<Self> {
        ((6..=16).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric()))
            .then(|| Self(id.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Where TradingView keeps the image: a folder named for the id's first
    /// character, lower-cased.
    pub fn image_url(&self) -> String {
        let folder = self.0[..1].to_ascii_lowercase();
        format!(
            "https://s3.tradingview.com/snapshots/{folder}/{}.png",
            self.0
        )
    }

    /// The snapshot's page, whose `og:image` names the image.
    pub fn page_url(&self) -> String {
        format!("https://www.tradingview.com/x/{}/", self.0)
    }
}

/// A host the hub will fetch from: TradingView's site, a one-label language
/// subdomain of it (`uk.`, `in.`), and its snapshot store.
pub fn allowed_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    if matches!(
        host.as_str(),
        "tradingview.com" | "www.tradingview.com" | "s3.tradingview.com"
    ) {
        return true;
    }
    host.strip_suffix(".tradingview.com").is_some_and(|label| {
        (2..=3).contains(&label.len()) && label.bytes().all(|b| b.is_ascii_lowercase())
    })
}

/// A URL the hub may request: https, an allowed host, the default port, no
/// user or password.
pub fn allowed_url(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else {
        return false;
    };
    u.scheme() == "https"
        && u.username().is_empty()
        && u.password().is_none()
        && u.port().is_none()
        && u.host_str().is_some_and(allowed_host)
}

/// The snapshot a link names, if it is a TradingView snapshot link.
fn snapshot_in(link: &str) -> Option<SnapshotId> {
    let with_scheme = if link.contains("://") {
        link.to_string()
    } else {
        format!("https://{link}")
    };
    let u = reqwest::Url::parse(&with_scheme).ok()?;
    if !matches!(u.scheme(), "https" | "http")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
    {
        return None;
    }
    let host = u.host_str()?.to_ascii_lowercase();
    if !allowed_host(&host) {
        return None;
    }
    let segs: Vec<&str> = u.path_segments()?.filter(|s| !s.is_empty()).collect();
    match (host.as_str(), segs.as_slice()) {
        ("s3.tradingview.com", ["snapshots", folder, file]) => {
            let (id, ext) = file.rsplit_once('.')?;
            let id = SnapshotId::parse(id)?;
            let same_folder = folder.len() == 1 && folder.eq_ignore_ascii_case(&id.0[..1]);
            (same_folder
                && matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "webp"
                ))
            .then_some(id)
        }
        ("s3.tradingview.com", _) => None,
        (_, ["x", id]) => SnapshotId::parse(id),
        _ => None,
    }
}

/// The first TradingView snapshot a message links to. One image per signal:
/// a channel posts its chart once.
pub fn first_link(text: &str) -> Option<SnapshotId> {
    text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | '|'
            )
    })
    .map(|w| w.trim_end_matches(['.', ',', ';', ':', '!', '?']))
    .filter(|w| w.to_ascii_lowercase().contains("tradingview.com/"))
    .find_map(snapshot_in)
}

/// The kind of image a brand's logo is, or why it cannot be one.
pub fn logo_type(bytes: &[u8]) -> Result<&'static str, String> {
    let kind = sniff_image(bytes).ok_or("the logo must be a PNG, JPEG or WebP image")?;
    if bytes.len() > 256 * 1024 {
        return Err("the logo must be at most 256 KB".into());
    }
    Ok(kind)
}

/// PNG, JPEG or WebP by its first bytes; nothing else is kept or served.
pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// The media type a server declared, without parameters, lower-cased.
fn media_type(content_type: &str) -> String {
    let t = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if t == "image/jpg" {
        "image/jpeg".into()
    } else {
        t
    }
}

/// A response as the fetcher read it.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// One capped GET. Behind a trait so the rules are tested without a network.
#[async_trait]
pub trait Fetcher: Send + Sync {
    /// Refuses (Err) a body over `max_bytes` rather than truncating it.
    async fn get(&self, url: &str, max_bytes: usize) -> Result<Fetched, String>;
}

/// The real fetcher: https only, redirects followed only to allow-listed
/// hosts (three at most), a timeout, and a size cap enforced while reading.
pub struct HttpFetcher(reqwest::Client);

impl HttpFetcher {
    pub fn new() -> Self {
        let policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 3 {
                attempt.error("too many redirects")
            } else if allowed_url(attempt.url().as_str()) {
                attempt.follow()
            } else {
                attempt.error("redirect off the TradingView allow-list")
            }
        });
        Self(
            reqwest::Client::builder()
                .https_only(true)
                .redirect(policy)
                .timeout(TIMEOUT)
                .connect_timeout(Duration::from_secs(5))
                .user_agent(concat!(
                    "talyon-hub/",
                    env!("CARGO_PKG_VERSION"),
                    " (signal snapshot; one fetch per link)"
                ))
                .build()
                .expect("snapshot http client"),
        )
    }
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Fetcher for HttpFetcher {
    async fn get(&self, url: &str, max_bytes: usize) -> Result<Fetched, String> {
        if !allowed_url(url) {
            return Err("not an allow-listed https URL".into());
        }
        let mut resp = self
            .0
            .get(url)
            .send()
            .await
            .map_err(|e| format!("request failed: {}", e.without_url()))?;
        let status = resp.status().as_u16();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        if resp.content_length().is_some_and(|n| n > max_bytes as u64) {
            return Err(format!("larger than {max_bytes} bytes"));
        }
        let mut body = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("read failed: {}", e.without_url()))?
        {
            if body.len() + chunk.len() > max_bytes {
                return Err(format!("larger than {max_bytes} bytes"));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Fetched {
            status,
            content_type,
            body,
        })
    }
}

/// A fetcher that never goes out: the default in tests.
pub struct NoFetch;

#[async_trait]
impl Fetcher for NoFetch {
    async fn get(&self, _url: &str, _max_bytes: usize) -> Result<Fetched, String> {
        Err("fetching is off".into())
    }
}

/// A snapshot image, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

/// One allow-listed, capped GET through the fetcher.
async fn get_checked(fetcher: &dyn Fetcher, url: &str, max: usize) -> Result<Fetched, String> {
    if !allowed_url(url) {
        return Err(format!("{url} is not on the allow-list"));
    }
    let f = fetcher.get(url, max).await?;
    if f.body.len() > max {
        return Err(format!("larger than {max} bytes"));
    }
    if !(200..300).contains(&f.status) {
        return Err(format!("HTTP {}", f.status));
    }
    Ok(f)
}

/// An image response: declared as an image, and its bytes agree.
fn as_image(f: Fetched) -> Result<Image, String> {
    let declared = media_type(&f.content_type);
    if !declared.starts_with("image/") {
        return Err(format!("not an image ({declared})"));
    }
    let sniffed = sniff_image(&f.body).ok_or("not a PNG, JPEG or WebP image")?;
    if declared != sniffed {
        return Err(format!("declared {declared} but the bytes are {sniffed}"));
    }
    Ok(Image {
        content_type: sniffed,
        bytes: f.body,
    })
}

/// The page's `og:image`, if it is this snapshot's own image.
fn og_image(html: &str, id: &SnapshotId) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let at = lower.find("og:image")?;
    let tag_start = lower[..at].rfind('<')?;
    let tag_end = at + lower[at..].find('>')?;
    let tag = &html[tag_start..tag_end];
    let content = tag.to_ascii_lowercase().find("content=")? + "content=".len();
    let rest = &tag[content..];
    let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let url = rest[1..].split(quote).next()?.trim().replace("&amp;", "&");
    (allowed_url(&url) && snapshot_in(&url).as_ref() == Some(id)).then_some(url)
}

/// Fetch a snapshot's image: straight from where TradingView keeps it, else
/// through its page's own `og:image`.
pub async fn fetch(fetcher: &dyn Fetcher, id: &SnapshotId) -> Result<Image, String> {
    let direct = id.image_url();
    let first = match get_checked(fetcher, &direct, MAX_IMAGE)
        .await
        .and_then(as_image)
    {
        Ok(img) => return Ok(img),
        Err(e) => e,
    };
    let page = get_checked(fetcher, &id.page_url(), MAX_PAGE)
        .await
        .map_err(|e| format!("{first}; page: {e}"))?;
    if !media_type(&page.content_type).starts_with("text/html") {
        return Err(format!("{first}; page is not HTML"));
    }
    let html = String::from_utf8_lossy(&page.body);
    let Some(url) = og_image(&html, id) else {
        return Err(format!("{first}; page names no image of this snapshot"));
    };
    if url == direct {
        return Err(first);
    }
    get_checked(fetcher, &url, MAX_IMAGE)
        .await
        .and_then(as_image)
}

/// Fetches in flight, so a link posted twice is fetched once, and a limit on
/// how many run at once.
pub struct Snapshots {
    pub fetcher: std::sync::Arc<dyn Fetcher>,
    inflight: Mutex<HashSet<String>>,
    permits: tokio::sync::Semaphore,
}

impl Snapshots {
    pub fn new(fetcher: std::sync::Arc<dyn Fetcher>) -> Self {
        Self {
            fetcher,
            inflight: Mutex::new(HashSet::new()),
            permits: tokio::sync::Semaphore::new(CONCURRENT),
        }
    }

    /// True when the caller should fetch `id` (nobody else is).
    pub fn claim(&self, id: &SnapshotId) -> bool {
        self.inflight.lock().unwrap().insert(id.0.clone())
    }

    pub fn release(&self, id: &SnapshotId) {
        self.inflight.lock().unwrap().remove(&id.0);
    }

    pub async fn fetch(&self, id: &SnapshotId) -> Result<Image, String> {
        let _permit = self
            .permits
            .acquire()
            .await
            .map_err(|_| "closed".to_string())?;
        fetch(self.fetcher.as_ref(), id).await
    }
}

// ---- storage ---------------------------------------------------------------

/// What the hub knows of a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cached {
    Ready,
    Failed,
}

pub fn cached(c: &Connection, id: &SnapshotId) -> crate::storage::Result<Option<Cached>> {
    c.query_row(
        q(
            "SELECT state FROM snapshots WHERE id = ?1",
            "SELECT VALUE state FROM snapshots WHERE id = type::record('snapshots', $p1)",
        ),
        [id.as_str()],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .map(|s| {
        s.map(|s| {
            if s == "ready" {
                Cached::Ready
            } else {
                Cached::Failed
            }
        })
    })
}

pub fn save_image(
    c: &Connection,
    id: &SnapshotId,
    img: &Image,
    now_ms: i64,
) -> crate::storage::Result<()> {
    c.execute(
        q("INSERT OR REPLACE INTO snapshots (id, state, content_type, bytes, size, error, fetched_ms) VALUES (?1, 'ready', ?2, ?3, ?4, '', ?5)",
          "UPSERT type::record('snapshots', $p1) CONTENT { state: 'ready', content_type: $p2, bytes: $p3, size: $p4, error: '', fetched_ms: $p5 }"),
        params![id.as_str(), img.content_type, img.bytes, img.bytes.len() as i64, now_ms],
    )?;
    Ok(())
}

pub fn save_failure(
    c: &Connection,
    id: &SnapshotId,
    error: &str,
    now_ms: i64,
) -> crate::storage::Result<()> {
    let error: String = error.chars().take(300).collect();
    c.execute(
        q("INSERT OR REPLACE INTO snapshots (id, state, error, fetched_ms) VALUES (?1, 'failed', ?2, ?3)",
          "UPSERT type::record('snapshots', $p1) CONTENT { state: 'failed', content_type: '', size: 0, error: $p2, fetched_ms: $p3 }"),
        params![id.as_str(), error, now_ms],
    )?;
    Ok(())
}

/// Attach a snapshot to an event. `notified`: its image already went out with it.
pub fn link(
    c: &Connection,
    event_id: i64,
    id: &SnapshotId,
    notified: bool,
) -> crate::storage::Result<()> {
    c.execute(
        q("INSERT OR REPLACE INTO event_snapshots (event_id, snapshot_id, notified) VALUES (?1, ?2, ?3)",
          "LET $r = (SELECT VALUE id FROM event_snapshots WHERE event_id = $p1)[0];
           IF $r = NONE { CREATE event_snapshots SET event_id = $p1, snapshot_id = $p2, notified = $p3 } ELSE { UPDATE $r SET event_id = $p1, snapshot_id = $p2, notified = $p3 }"),
        params![event_id, id.as_str(), notified],
    )?;
    Ok(())
}

/// Events waiting on this snapshot's image, now marked as told.
pub fn take_waiting(c: &Connection, id: &SnapshotId) -> crate::storage::Result<Vec<i64>> {
    let ids: Vec<i64> = {
        let mut st = c.prepare(q(
            "SELECT event_id FROM event_snapshots WHERE snapshot_id = ?1 AND notified = 0 ORDER BY event_id",
            "SELECT VALUE event_id FROM event_snapshots WHERE snapshot_id = $p1 AND notified = 0 ORDER BY event_id",
        ))?;
        let rows = st.query_map([id.as_str()], |r| r.get(0))?;
        rows.collect::<crate::storage::Result<_>>()?
    };
    c.execute(
        q(
            "UPDATE event_snapshots SET notified = 1 WHERE snapshot_id = ?1",
            "UPDATE event_snapshots SET notified = 1 WHERE snapshot_id = $p1",
        ),
        [id.as_str()],
    )?;
    Ok(ids)
}

/// Of events after `since`, those with an image ready.
pub fn ready_events_since(c: &Connection, since: i64) -> crate::storage::Result<HashSet<i64>> {
    let mut st = c.prepare(
        q("SELECT es.event_id FROM event_snapshots es JOIN snapshots s ON s.id = es.snapshot_id
         WHERE es.event_id > ?1 AND s.state = 'ready'",
          "SELECT VALUE event_id FROM event_snapshots WHERE event_id > $p1 AND type::record('snapshots', snapshot_id).state = 'ready'"),
    )?;
    let rows = st.query_map([since], |r| r.get(0))?;
    rows.collect()
}

/// An event's image and its channel, when the image is ready.
pub fn image_of_event(
    c: &Connection,
    event_id: i64,
) -> crate::storage::Result<Option<(i64, String, Vec<u8>)>> {
    c.query_row(
        q("SELECT e.channel_id, s.content_type, s.bytes FROM event_snapshots es
         JOIN snapshots s ON s.id = es.snapshot_id JOIN events e ON e.id = es.event_id
         WHERE es.event_id = ?1 AND s.state = 'ready'",
          "SELECT VALUE [type::record('events', event_id).channel_id, type::record('snapshots', snapshot_id).content_type, type::record('snapshots', snapshot_id).bytes]
           FROM event_snapshots WHERE event_id = $p1 AND type::record('snapshots', snapshot_id).state = 'ready'
             AND record::exists(type::record('events', event_id))"),
        [event_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
}

/// Brands with the switch on.
pub fn brands_on(c: &Connection) -> crate::storage::Result<HashSet<String>> {
    let mut st = c.prepare(q(
        "SELECT id FROM tenants WHERE tradingview_snapshots = 1",
        "SELECT VALUE id FROM tenants WHERE tradingview_snapshots = 1",
    ))?;
    let rows = st.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// Where a member reads an event's image (relative to the hub).
pub fn image_path(event_id: i64) -> String {
    format!("/v1/signals/{event_id}/image")
}

/// Test doubles.
pub mod testing {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    /// Answers from a table, records every URL asked for, and can hold every
    /// answer until released.
    #[derive(Default)]
    pub struct FakeFetcher {
        pub answers: Mutex<HashMap<String, Result<Fetched, String>>>,
        pub calls: Mutex<Vec<String>>,
        pub gate: Option<Arc<tokio::sync::Notify>>,
    }

    impl FakeFetcher {
        pub fn with(answers: &[(&str, Result<Fetched, String>)]) -> Self {
            Self {
                answers: Mutex::new(
                    answers
                        .iter()
                        .map(|(u, a)| (u.to_string(), a.clone()))
                        .collect(),
                ),
                ..Default::default()
            }
        }

        pub fn gated(mut self, gate: Arc<tokio::sync::Notify>) -> Self {
            self.gate = Some(gate);
            self
        }

        pub fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl Fetcher for FakeFetcher {
        async fn get(&self, url: &str, max_bytes: usize) -> Result<Fetched, String> {
            self.calls.lock().unwrap().push(url.to_string());
            if let Some(g) = &self.gate {
                g.notified().await;
            }
            let answer = self
                .answers
                .lock()
                .unwrap()
                .get(url)
                .cloned()
                .unwrap_or(Ok(Fetched {
                    status: 404,
                    content_type: "text/plain".into(),
                    body: Vec::new(),
                }));
            // As the real one: a body over the cap is refused, not cut.
            answer.and_then(|f| {
                if f.body.len() > max_bytes {
                    Err(format!("larger than {max_bytes} bytes"))
                } else {
                    Ok(f)
                }
            })
        }
    }

    /// A minimal valid PNG header and some bytes.
    pub fn png() -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
        b.extend_from_slice(&[0u8; 64]);
        b
    }

    pub fn ok(content_type: &str, body: Vec<u8>) -> Result<Fetched, String> {
        Ok(Fetched {
            status: 200,
            content_type: content_type.into(),
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn id(s: &str) -> SnapshotId {
        SnapshotId::parse(s).unwrap()
    }

    #[test]
    fn snapshot_links_are_found_in_their_usual_forms() {
        let cases = [
            (
                "XAUUSD BUY 4390 https://www.tradingview.com/x/AbCd1234/",
                Some("AbCd1234"),
            ),
            ("chart: tradingview.com/x/Zz9Yy8Xx", Some("Zz9Yy8Xx")),
            ("(https://uk.tradingview.com/x/Q1w2E3r4/)", Some("Q1w2E3r4")),
            (
                "https://s3.tradingview.com/snapshots/a/AbCd1234.png.",
                Some("AbCd1234"),
            ),
            (
                "http://www.tradingview.com/x/AbCd1234/?utm=1",
                Some("AbCd1234"),
            ),
            (
                "two https://tradingview.com/x/First123/ https://tradingview.com/x/Second12/",
                Some("First123"),
            ),
            // Not snapshots.
            (
                "https://www.tradingview.com/chart/XAUUSD/AbCd1234-idea/",
                None,
            ),
            ("https://www.tradingview.com/x/ab/", None),
            ("https://www.tradingview.com/x/AbCd12!4/", None),
            ("https://s3.tradingview.com/snapshots/b/AbCd1234.png", None),
            ("https://s3.tradingview.com/snapshots/a/AbCd1234.svg", None),
            ("https://s3.tradingview.com/x/AbCd1234/", None),
            // Look-alike hosts and tricks.
            ("https://tradingview.com.evil.io/x/AbCd1234/", None),
            ("https://eviltradingview.com/x/AbCd1234/", None),
            ("https://tradingview.com@evil.io/x/AbCd1234/", None),
            ("https://user@www.tradingview.com/x/AbCd1234/", None),
            ("https://www.tradingview.com:8443/x/AbCd1234/", None),
            ("https://a.b.tradingview.com/x/AbCd1234/", None),
            ("ftp://www.tradingview.com/x/AbCd1234/", None),
            ("no link at all", None),
        ];
        for (text, want) in cases {
            assert_eq!(
                first_link(text).as_ref().map(SnapshotId::as_str),
                want,
                "{text}"
            );
        }
    }

    #[test]
    fn only_https_on_the_tradingview_hosts_is_fetchable() {
        for ok in [
            "https://s3.tradingview.com/snapshots/a/AbCd1234.png",
            "https://www.tradingview.com/x/AbCd1234/",
            "https://tradingview.com/x/AbCd1234/",
            "https://in.tradingview.com/x/AbCd1234/",
        ] {
            assert!(allowed_url(ok), "{ok}");
        }
        for bad in [
            "http://s3.tradingview.com/snapshots/a/AbCd1234.png",
            "https://s3.tradingview.com:444/snapshots/a/AbCd1234.png",
            "https://evil.io/snapshots/a/AbCd1234.png",
            "https://tradingview.com.evil.io/",
            "https://x:y@www.tradingview.com/",
            "https://169.254.169.254/latest/meta-data/",
            "https://localhost/",
            "file:///etc/passwd",
            "not a url",
        ] {
            assert!(!allowed_url(bad), "{bad}");
        }
        assert_eq!(
            id("AbCd1234").image_url(),
            "https://s3.tradingview.com/snapshots/a/AbCd1234.png"
        );
        assert_eq!(
            id("Zz9Yy8Xx").page_url(),
            "https://www.tradingview.com/x/Zz9Yy8Xx/"
        );
    }

    #[tokio::test]
    async fn the_image_is_fetched_from_the_url_the_hub_builds() {
        let s = id("AbCd1234");
        let f = FakeFetcher::with(&[(&s.image_url(), ok("image/png", png()))]);
        let img = fetch(&f, &s).await.unwrap();
        assert_eq!(img.content_type, "image/png");
        assert_eq!(f.calls(), vec![s.image_url()]);
    }

    #[tokio::test]
    async fn size_and_type_limits_hold() {
        let s = id("AbCd1234");
        // Too big: refused, and the page is tried (which is missing here).
        let mut huge = png();
        huge.resize(MAX_IMAGE + 1, 0);
        let f = FakeFetcher::with(&[(&s.image_url(), ok("image/png", huge))]);
        assert!(fetch(&f, &s).await.unwrap_err().contains("larger than"));
        // Exactly the cap is fine.
        let mut max = png();
        max.resize(MAX_IMAGE, 0);
        assert!(
            fetch(
                &FakeFetcher::with(&[(&s.image_url(), ok("image/png", max))]),
                &s
            )
            .await
            .is_ok()
        );
        // Not declared as an image.
        let f = FakeFetcher::with(&[(&s.image_url(), ok("text/html", png()))]);
        assert!(fetch(&f, &s).await.unwrap_err().contains("not an image"));
        // Declared as an image, but the bytes are not one (an SVG with script).
        let f = FakeFetcher::with(&[(
            &s.image_url(),
            ok("image/svg+xml", b"<svg onload=alert(1)>".to_vec()),
        )]);
        assert!(fetch(&f, &s).await.is_err());
        // Declared PNG, bytes JPEG.
        let f = FakeFetcher::with(&[(
            &s.image_url(),
            ok("image/png", vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 0]),
        )]);
        assert!(fetch(&f, &s).await.unwrap_err().contains("declared"));
        // A charset parameter and image/jpg are read as what they mean.
        let f = FakeFetcher::with(&[(
            &s.image_url(),
            ok(
                "image/jpg; charset=binary",
                vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 0],
            ),
        )]);
        assert_eq!(fetch(&f, &s).await.unwrap().content_type, "image/jpeg");
    }

    #[tokio::test]
    async fn the_page_is_read_only_for_its_own_snapshots_image() {
        let s = id("AbCd1234");
        let alt = "https://s3.tradingview.com/snapshots/a/AbCd1234.jpg";
        let page = |img: &str| {
            ok("text/html; charset=utf-8", format!(r#"<html><head><meta property="og:image" content="{img}"><a href="https://evil.io/">x</a></head></html>"#).into_bytes())
        };
        // The direct image is missing; the page names this snapshot's image.
        let f = FakeFetcher::with(&[
            (&s.page_url(), page(alt)),
            (alt, ok("image/jpeg", vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 0])),
        ]);
        assert!(fetch(&f, &s).await.is_ok());
        assert_eq!(
            f.calls(),
            vec![s.image_url(), s.page_url(), alt.to_string()]
        );
        // A page naming another host, or another snapshot, is not followed.
        for img in [
            "https://evil.io/a.png",
            "https://s3.tradingview.com/snapshots/o/Other123.png",
            "http://s3.tradingview.com/snapshots/a/AbCd1234.jpg",
        ] {
            let f = FakeFetcher::with(&[(&s.page_url(), page(img)), (img, ok("image/png", png()))]);
            assert!(fetch(&f, &s).await.is_err(), "{img}");
            assert_eq!(
                f.calls().len(),
                2,
                "{img}: only the image and the page were asked for"
            );
        }
        // A page that is not HTML is not read.
        let f = FakeFetcher::with(&[(&s.page_url(), ok("application/json", b"{}".to_vec()))]);
        assert!(fetch(&f, &s).await.unwrap_err().contains("not HTML"));
    }

    #[test]
    fn logos_and_snapshots_share_one_sniffer() {
        assert_eq!(sniff_image(&png()), Some("image/png"));
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff_image(b"GIF89a"), None);
        assert_eq!(sniff_image(b"<svg"), None);
    }

    /// Opt-in: `GD_HUB_LIVE_TRADINGVIEW=<snapshot id>` fetches one real snapshot.
    #[tokio::test]
    async fn live_tradingview_fetch() {
        let Ok(raw) = std::env::var("GD_HUB_LIVE_TRADINGVIEW") else {
            return;
        };
        let s = first_link(&raw)
            .or_else(|| SnapshotId::parse(raw.trim()))
            .expect("a snapshot id or link");
        let img = fetch(&HttpFetcher::new(), &s).await.expect("live fetch");
        eprintln!(
            "live snapshot {}: {} bytes, {}",
            s.as_str(),
            img.bytes.len(),
            img.content_type
        );
        assert!(!img.bytes.is_empty());
    }
}
