//! The engine's own news feed: the Forex Factory weekly calendar, fetched here.
//!
//! The calendar used to come only from a file the Python feed
//! (`src/calendar_feed.py`) writes, and that feed runs in one service on one
//! server. A phone running this engine, or the desk container, had no such
//! file, so the News screen and the chart's news markers were empty even on a
//! day of high-impact releases. Now every engine fetches the feed itself.
//!
//! Rules, in order:
//! - `RISK_EVENTS_FILE` (default `state/risk_events.json`), when the file
//!   exists and is current, wins, and nothing is fetched: the desk keeps its
//!   file, and the server does not poll the feed twice from one address. A
//!   file older than six hours, or one that does not parse, no longer blanks
//!   the calendar: the engine fetches and serves its own copy.
//! - Otherwise the engine downloads the weekly JSON every 30 minutes, and backs
//!   off (exponential, jittered, capped at two hours) when that fails. The feed
//!   rate-limits, so it is never asked more than once per five minutes, across
//!   restarts too: the time of the last attempt is saved.
//! - The last good copy is kept through failures and saved in the data
//!   directory, so a restarted phone has news before its first fetch.
//!
//! [`normalize_events`] is a port of the Python feed's `normalize_events`, and
//! the saved file has the same shape as the one the Python feed writes.

use crate::calendar::{Calendar, Event};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub const DEFAULT_URL: &str = "https://nfs.faireconomy.media/ff_calendar_thisweek.json";
/// How often a working feed is read again.
pub const REFRESH_MS: i64 = 30 * 60_000;
/// The feed rate-limits; no engine asks it more often than this.
pub const MIN_GAP_MS: i64 = 5 * 60_000;
/// The longest wait between attempts while the feed keeps failing.
pub const MAX_BACKOFF_MS: i64 = 2 * 3_600_000;
/// Data older than this is flagged as stale to the app.
pub const STALE_AFTER_SECS: i64 = 2 * 3600;
/// A calendar file older than this has lost its writer; the engine fetches.
pub const FILE_STALE_SECS: i64 = 6 * 3600;
/// Every currency the feed carries that a traded pair can follow.
pub const DEFAULT_CURRENCIES: &str = "USD,EUR,GBP,JPY,AUD,NZD,CAD,CHF,CNY";
const SAVED_FILE: &str = "news_calendar.json";
const ATTEMPT_FILE: &str = "news_last_attempt.json";
const MAX_BODY_BYTES: usize = 2_000_000;

// ---------------------------------------------------------------------------
// Time: the feed writes ISO 8601 with an offset ("2026-09-11T08:30:00-04:00").
// ---------------------------------------------------------------------------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn digits(s: &str, n: usize) -> Option<i64> {
    (s.len() == n && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// Parse the ISO forms Python's `datetime.fromisoformat` accepts for this feed:
/// a date, optionally a time (`T` or space, seconds and fraction optional), and
/// an optional `Z`, `+HH:MM` or `+HHMM`. No offset means UTC, as in the feed.
pub fn parse_iso(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.len() < 10 || !text.is_char_boundary(10) {
        return None;
    }
    let (date, rest) = text.split_at(10);
    let db = date.as_bytes();
    if db[4] != b'-' || db[7] != b'-' {
        return None;
    }
    let (y, mo, d) = (
        digits(&date[0..4], 4)?,
        digits(&date[5..7], 2)?,
        digits(&date[8..10], 2)?,
    );
    if !(1..=12).contains(&mo) || d < 1 || d > days_in_month(y, mo) {
        return None;
    }
    let (mut secs, mut offset) = (0f64, 0i64);
    if !rest.is_empty() {
        let sep = rest.as_bytes()[0];
        if sep != b'T' && sep != b' ' {
            return None;
        }
        let rest = &rest[1..];
        // Split the clock from the offset at the first Z, + or -.
        let cut = rest.find(['Z', 'z', '+', '-']).unwrap_or(rest.len());
        let (clock, tz) = rest.split_at(cut);
        let mut parts = clock.split(':');
        let h = digits(parts.next()?, 2)?;
        let mi = match parts.next() {
            Some(p) => digits(p, 2)?,
            None => 0,
        };
        let s: f64 = match parts.next() {
            Some(p) => {
                let (whole, frac) = p.split_once(['.', ',']).unwrap_or((p, ""));
                let w = digits(whole, 2)? as f64;
                if frac.is_empty() {
                    if p.len() != 2 {
                        return None;
                    }
                    w
                } else {
                    if !frac.bytes().all(|b| b.is_ascii_digit()) || frac.len() > 9 {
                        return None;
                    }
                    w + format!("0.{frac}").parse::<f64>().ok()?
                }
            }
            None => 0.0,
        };
        if parts.next().is_some() || h > 23 || mi > 59 || s >= 60.0 {
            return None;
        }
        secs = (h * 3600 + mi * 60) as f64 + s;
        if !tz.is_empty() {
            if tz.eq_ignore_ascii_case("z") {
                offset = 0;
            } else {
                let sign = if tz.starts_with('-') { -1 } else { 1 };
                let body = tz[1..].replace(':', "");
                let (oh, om) = match body.len() {
                    2 => (digits(&body, 2)?, 0),
                    4 => (digits(&body[..2], 2)?, digits(&body[2..], 2)?),
                    _ => return None,
                };
                if oh > 23 || om > 59 {
                    return None;
                }
                offset = sign * (oh * 3600 + om * 60);
            }
        }
    }
    Some((days_from_civil(y, mo, d) * 86_400) as f64 + secs - offset as f64)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        4 | 6 | 9 | 11 => 30,
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        _ => 31,
    }
}

/// UTC ISO text the way Python's `datetime.isoformat()` writes it:
/// `2026-09-25T09:15:00+00:00`, with microseconds only when there are some.
pub fn iso_utc(ts: f64) -> String {
    let whole = ts.floor() as i64;
    let micros = ((ts - whole as f64) * 1e6).round() as i64;
    let (whole, micros) = if micros >= 1_000_000 {
        (whole + 1, 0)
    } else {
        (whole, micros)
    };
    let days = whole.div_euclid(86_400);
    let sod = whole.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let clock = format!("{:02}:{:02}:{:02}", sod / 3600, sod % 3600 / 60, sod % 60);
    if micros > 0 {
        format!("{y:04}-{m:02}-{d:02}T{clock}.{micros:06}+00:00")
    } else {
        format!("{y:04}-{m:02}-{d:02}T{clock}+00:00")
    }
}

/// `_timestamp` in the Python feed: unix seconds (or milliseconds) as a number
/// or numeric text, else ISO text. Zero, negative and unparseable are `None`.
pub fn parse_timestamp(raw: &Value) -> Option<f64> {
    let numeric = match raw {
        Value::Null => return None,
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    if let Some(v) = numeric.filter(|v| v.is_finite()) {
        let v = if v > 1e12 { v / 1000.0 } else { v };
        return (v > 0.0).then_some(v);
    }
    match raw {
        Value::String(s) => parse_iso(
            s.strip_suffix('Z')
                .map(|t| format!("{t}+00:00"))
                .as_deref()
                .unwrap_or(s),
        ),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Normalising: a faithful port of `normalize_events` in src/calendar_feed.py.
// ---------------------------------------------------------------------------

/// Python truthiness for a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python `str()` of a JSON value, near enough for the fields that are text.
fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        other => other.to_string(),
    }
}

/// `row.get(a) or row.get(b) or ... or ""`, as text.
fn first_truthy(row: &serde_json::Map<String, Value>, keys: &[&str]) -> String {
    keys.iter()
        .filter_map(|k| row.get(*k))
        .find(|v| truthy(v))
        .map(py_str)
        .unwrap_or_default()
}

/// A forecast/previous/actual as the calendar holds it: text, or nothing.
fn value_text(v: Option<&Value>) -> Option<String> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(other) => Some(other.to_string()),
    }
}

/// Which currencies and impacts the engine keeps. Both lower/upper-cased
/// once here so the comparison below is exact, as in the Python feed.
#[derive(Debug, Clone)]
pub struct Filter {
    pub currencies: HashSet<String>,
    pub impacts: HashSet<String>,
}

impl Filter {
    pub fn new(currencies: &str, impacts: &str) -> Self {
        Filter {
            currencies: currencies
                .split(',')
                .map(|p| p.trim().to_uppercase())
                .filter(|p| !p.is_empty())
                .collect(),
            impacts: impacts
                .split(',')
                .map(|p| p.trim().to_lowercase())
                .filter(|p| !p.is_empty())
                .collect(),
        }
    }

    /// `CALENDAR_CURRENCIES` (default every major the desk trades: the old
    /// USD,EUR,GBP left yen, aussie and other pairs with no news pause) and
    /// `CALENDAR_IMPACTS`. The impact default is wider than the Python feed's
    /// "High": the app filters by importance itself (its Medium+ and low
    /// options would otherwise always be empty), and the blackout rule
    /// counts high only unless the owner widens it. Holidays are dropped.
    pub fn from_env() -> Self {
        let c = std::env::var("CALENDAR_CURRENCIES").unwrap_or_else(|_| DEFAULT_CURRENCIES.into());
        let i = std::env::var("CALENDAR_IMPACTS").unwrap_or_else(|_| "High,Medium,Low".into());
        Filter::new(&c, &i)
    }
}

/// Keep the rows that pass the filter, in the calendar's shape, oldest first.
pub fn normalize_events(rows: &[Value], filter: &Filter) -> Vec<Event> {
    let mut out: Vec<Event> = Vec::new();
    for row in rows {
        let Some(row) = row.as_object() else { continue };
        let currency = first_truthy(row, &["currency", "country"])
            .trim()
            .to_uppercase();
        let impact = first_truthy(row, &["impact", "importance"])
            .trim()
            .to_lowercase();
        if !filter.currencies.is_empty() && !filter.currencies.contains(&currency) {
            continue;
        }
        if !filter.impacts.is_empty() && !filter.impacts.contains(&impact) {
            continue;
        }
        // `row.get("timestamp", row.get("date", row.get("time")))`: the first
        // key that is *present* wins, even when its value is null.
        let raw = row
            .get("timestamp")
            .or_else(|| row.get("date"))
            .or_else(|| row.get("time"))
            .unwrap_or(&Value::Null);
        let Some(ts) = parse_timestamp(raw) else {
            continue;
        };
        let name = first_truthy(row, &["title", "name", "event"])
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        out.push(Event {
            name,
            currency,
            importance: impact,
            timestamp: ts,
            forecast: value_text(row.get("forecast")),
            previous: value_text(row.get("previous")),
            actual: value_text(row.get("actual")),
        });
    }
    out.sort_by(|a, b| a.timestamp.total_cmp(&b.timestamp));
    out
}

fn env_f64(name: &str, default: f64, minimum: f64) -> f64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(default)
        .max(minimum)
}

/// `validate_source_freshness`: refuse a feed that is last week's, or one that
/// is entirely too far ahead. A stale feed must not replace a good copy.
pub fn validate_source_freshness(rows: &[Value], now_secs: f64) -> Result<(), String> {
    let ts: Vec<f64> = rows
        .iter()
        .filter_map(|r| r.as_object())
        .filter_map(|r| {
            parse_timestamp(
                r.get("timestamp")
                    .or_else(|| r.get("date"))
                    .or_else(|| r.get("time"))
                    .unwrap_or(&Value::Null),
            )
        })
        .collect();
    if ts.is_empty() {
        return Err("calendar_source_has_no_parseable_timestamps".into());
    }
    let newest = ts.iter().cloned().fold(f64::MIN, f64::max);
    let oldest = ts.iter().cloned().fold(f64::MAX, f64::min);
    let max_past = env_f64("CALENDAR_SOURCE_MAX_PAST_HOURS", 36.0, 12.0) * 3600.0;
    let max_future = env_f64("CALENDAR_SOURCE_MAX_FUTURE_DAYS", 8.0, 1.0) * 86_400.0;
    if newest < now_secs - max_past {
        return Err(format!("calendar_source_stale:{:.0}s", now_secs - newest));
    }
    if oldest > now_secs + max_future {
        return Err("calendar_source_entirely_too_far_in_future".into());
    }
    Ok(())
}

/// The body checks in `fetch_calendar`: the rate-limit page, HTML, non-JSON,
/// and a payload that is not a list. Returns the object rows.
pub fn parse_body(content_type: &str, raw: &[u8]) -> Result<Vec<Value>, String> {
    let trimmed = raw.trim_ascii_start();
    if raw.windows(14).any(|w| w == b"Request Denied")
        || trimmed.to_ascii_lowercase().starts_with(b"<!doctype html")
    {
        return Err("calendar_source_rate_limited_or_html".into());
    }
    let ct = content_type.to_lowercase();
    if !ct.contains("json") && !(trimmed.starts_with(b"[") || trimmed.starts_with(b"{")) {
        return Err(format!("calendar_source_not_json:{ct}"));
    }
    let payload: Value =
        serde_json::from_slice(raw).map_err(|e| format!("calendar_source_bad_json:{e}"))?;
    let Value::Array(rows) = payload else {
        return Err("calendar_source_payload_not_list".into());
    };
    Ok(rows.into_iter().filter(|r| r.is_object()).collect())
}

/// The file shape the Python feed writes, so the saved copy could itself be
/// pointed at by `RISK_EVENTS_FILE`, and one reader serves both.
pub fn file_json(source: &str, updated_ts: f64, events: &[Event]) -> Value {
    json!({
        "schema_version": 1,
        "source": source,
        "updated_ts": updated_ts,
        "updated_gmt": iso_utc(updated_ts),
        "events": events.iter().map(|e| json!({
            "timestamp": e.timestamp,
            "time": iso_utc(e.timestamp),
            "currency": e.currency,
            "importance": e.importance,
            "name": e.name,
            "forecast": e.forecast,
            "previous": e.previous,
            "actual": e.actual,
        })).collect::<Vec<_>>(),
    })
}

/// How long past weeks stay in the saved calendar, so the month view and
/// last month's numbers survive the feed's this-week-only window.
pub const HISTORY_DAYS: f64 = 100.0;

/// The fresh week, plus every earlier event from the last copy that is
/// before the fresh week's first event and under [`HISTORY_DAYS`] old.
/// The feed's own rows always win for the week it covers.
pub fn keep_history(old: &[Event], fresh: Vec<Event>, now_secs: f64) -> Vec<Event> {
    let Some(first) = fresh.iter().map(|e| e.timestamp).reduce(f64::min) else {
        return fresh;
    };
    let cutoff = now_secs - HISTORY_DAYS * 86_400.0;
    let mut out: Vec<Event> = old
        .iter()
        .filter(|e| e.timestamp < first && e.timestamp >= cutoff)
        .cloned()
        .collect();
    out.extend(fresh);
    out.sort_by(|a, b| a.timestamp.total_cmp(&b.timestamp));
    out
}

// ---------------------------------------------------------------------------
// Fetching.
// ---------------------------------------------------------------------------

#[async_trait::async_trait]
pub trait Fetch: Send + Sync {
    /// The feed's rows, or a short reason it could not be read.
    async fn fetch(&self) -> Result<Vec<Value>, String>;
}

pub struct HttpFetch {
    client: reqwest::Client,
    url: String,
}

impl HttpFetch {
    pub fn new(url: &str) -> Self {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(env_f64(
                "CALENDAR_HTTP_TIMEOUT_SECONDS",
                15.0,
                3.0,
            ) as u64))
            .user_agent("gold-desk-calendar/1.0")
            .build()
            .expect("reqwest client");
        HttpFetch {
            client,
            url: url.to_string(),
        }
    }

    /// `CALENDAR_SOURCE_URL`, else the Forex Factory weekly JSON.
    pub fn from_env() -> Self {
        let url = std::env::var("CALENDAR_SOURCE_URL")
            .ok()
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty());
        HttpFetch::new(url.as_deref().unwrap_or(DEFAULT_URL))
    }
}

#[async_trait::async_trait]
impl Fetch for HttpFetch {
    async fn fetch(&self) -> Result<Vec<Value>, String> {
        let resp = self
            .client
            .get(&self.url)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    "timed out".to_string()
                } else {
                    format!("no connection ({e})")
                }
            })?;
        let status = resp.status();
        if status.as_u16() == 429 {
            return Err("the news source is rate-limiting (HTTP 429)".into());
        }
        if !status.is_success() {
            return Err(format!("the news source answered HTTP {}", status.as_u16()));
        }
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = resp
            .bytes()
            .await
            .map_err(|e| format!("download cut off ({e})"))?;
        if body.len() > MAX_BODY_BYTES {
            return Err("calendar_source_too_large".into());
        }
        parse_body(&ct, &body)
    }
}

// ---------------------------------------------------------------------------
// The feed state: one source for `/calendar` and the engine's news rules.
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct FeedState {
    /// The last good calendar and when it was fetched (unix ms).
    good: Option<(Calendar, i64)>,
    last_attempt_ms: Option<i64>,
    last_error: Option<String>,
    failures: u32,
    next_attempt_ms: i64,
}

/// What the engine knows about the calendar right now.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub calendar: Option<Calendar>,
    /// "file" (RISK_EVENTS_FILE), "feed" (fetched by this engine) or "none".
    pub source: &'static str,
    pub path: Option<String>,
    /// When the data was produced, unix seconds.
    pub updated_ts: Option<f64>,
    /// Why the last attempt to get news failed, if it did.
    pub last_error: Option<String>,
    pub last_attempt_ts: Option<f64>,
    pub next_attempt_ts: Option<f64>,
    /// Whether this engine fetches the feed at all.
    pub fetching: bool,
}

impl Snapshot {
    pub fn age_secs(&self, now_secs: i64) -> Option<i64> {
        self.updated_ts.map(|u| (now_secs - u as i64).max(0))
    }

    /// The calendar and how fresh it is, as every app reads it.
    pub fn json(&self, now_secs: i64) -> Value {
        let cal = self.calendar.clone().unwrap_or_default();
        json!({
            "ok": self.calendar.is_some(),
            "source": self.source,
            "updated_ts": self.updated_ts.unwrap_or(0.0),
            "age_secs": self.age_secs(now_secs),
            "stale": self.age_secs(now_secs).is_some_and(|a| a > STALE_AFTER_SECS),
            "refresh_failed": self.last_error.is_some(),
            "last_attempt_ts": self.last_attempt_ts,
            "next_attempt_ts": self.next_attempt_ts,
            "note": self.note(now_secs),
            // The weekly feed publishes no actual figures; the app says so instead of "not out yet".
            "has_actuals": cal.events.iter().any(|e| e.actual.as_deref().is_some_and(|a| !a.trim().is_empty())),
            "events": cal.readings(now_secs),
        })
    }

    /// One plain-English line for the app, or `None` when all is well.
    pub fn note(&self, now_secs: i64) -> Option<String> {
        let age = self.age_secs(now_secs).map(human_age);
        let retry = self
            .next_attempt_ts
            .map(|t| human_age((t as i64 - now_secs).max(60)));
        let last_error = self.last_error.as_deref().map(plain_reason);
        match (&self.calendar, &last_error) {
            (None, Some(e)) => Some(match retry {
                Some(r) if self.fetching => {
                    format!("Could not load news: {e}. Trying again in {r}.")
                }
                _ => format!("Could not load news: {e}."),
            }),
            (None, None) if self.fetching => {
                Some("Fetching news for the first time; this takes a few seconds.".into())
            }
            (None, None) => Some(
                "No news on this engine: there is no calendar file and fetching is off.".into(),
            ),
            (Some(_), Some(e)) => Some(format!(
                "Could not refresh news ({e}). Showing the copy from {} ago.",
                age.unwrap_or_else(|| "an unknown time".into())
            )),
            (Some(_), None) => match self.age_secs(now_secs) {
                Some(a) if a > STALE_AFTER_SECS => Some(format!("News is {} old.", human_age(a))),
                _ => None,
            },
        }
    }
}

/// The feed's failure codes in words; anything else is already words. The
/// raw code stays in `/calendar`'s `error` field for diagnosis.
pub fn plain_reason(code: &str) -> String {
    let c = code.trim();
    if c.starts_with("calendar_source_rate_limited_or_html") {
        "the news source is limiting requests".into()
    } else if c.starts_with("calendar_source_stale") {
        "this week's calendar is not out yet".into()
    } else if c.starts_with("calendar_source_entirely_too_far_in_future") {
        "the news source sent a calendar for the wrong week".into()
    } else if c.starts_with("calendar_source_") {
        "the news source sent something that is not a calendar".into()
    } else {
        c.to_string()
    }
}

/// "4 min", "2 h 5 min", "3 days".
pub fn human_age(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 3600 {
        let m = (secs / 60).max(1);
        format!("{m} min")
    } else if secs < 86_400 {
        let (h, m) = (secs / 3600, secs % 3600 / 60);
        if m == 0 {
            format!("{h} h")
        } else {
            format!("{h} h {m} min")
        }
    } else {
        let d = secs / 86_400;
        if d == 1 {
            "1 day".into()
        } else {
            format!("{d} days")
        }
    }
}

/// The wait after `failures` failed attempts in a row: 5, 10, 20, 40 ... min,
/// capped at two hours, stretched by up to a quarter so a fleet of phones
/// that failed together does not retry together. Never under five minutes.
pub fn backoff_ms(failures: u32, jitter: f64) -> i64 {
    let base = MIN_GAP_MS
        .saturating_mul(1i64 << failures.saturating_sub(1).min(20))
        .min(MAX_BACKOFF_MS);
    let stretched = base as f64 * (1.0 + 0.25 * jitter.clamp(0.0, 1.0));
    (stretched as i64).max(MIN_GAP_MS)
}

/// What one refresh did.
#[derive(Debug, Clone, PartialEq)]
pub enum Refresh {
    Updated {
        events: usize,
    },
    Failed(String),
    /// Not attempted: under five minutes since the last attempt.
    RateLimited,
    /// Not attempted: `RISK_EVENTS_FILE` is in charge.
    FileOverride,
}

pub struct NewsFeed {
    state: Mutex<FeedState>,
    dir: Mutex<Option<PathBuf>>,
    filter: Filter,
    source: String,
    fetching: AtomicBool,
}

impl NewsFeed {
    pub fn new(filter: Filter) -> Self {
        let source = std::env::var("CALENDAR_SOURCE_URL")
            .ok()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_URL.into());
        NewsFeed {
            state: Mutex::new(FeedState::default()),
            dir: Mutex::new(None),
            filter,
            source,
            fetching: AtomicBool::new(false),
        }
    }

    pub fn from_env() -> Self {
        NewsFeed::new(Filter::from_env())
    }

    /// The calendar file: `RISK_EVENTS_FILE`, else `state/risk_events.json`
    /// (where the desk's Python feed writes), when it is there.
    pub fn override_path() -> Option<PathBuf> {
        let p = std::env::var("RISK_EVENTS_FILE")
            .ok()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty());
        let p = PathBuf::from(p.as_deref().unwrap_or("state/risk_events.json"));
        p.exists().then_some(p)
    }

    /// The calendar file, read, and whether it is current. A file whose
    /// writer has stopped (older than [`FILE_STALE_SECS`]) or that does not
    /// parse does not stop this engine fetching: a dead file is exactly how
    /// the News screen went empty before.
    fn read_override(now_ms: i64) -> Option<(PathBuf, Result<Calendar, String>, bool)> {
        let path = Self::override_path()?;
        let cal = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|raw| Calendar::from_json(&raw));
        let current = matches!(&cal, Ok(c) if c.updated_ts * 1000.0 >= (now_ms - FILE_STALE_SECS * 1000) as f64);
        Some((path, cal, current))
    }

    /// Keep the last good copy in `dir`, and load what an earlier run saved.
    pub fn attach_dir(&self, dir: &Path) {
        *self.dir.lock().unwrap() = Some(dir.to_path_buf());
        let saved = std::fs::read_to_string(dir.join(SAVED_FILE))
            .ok()
            .and_then(|raw| Calendar::from_json(&raw).ok());
        let attempt = std::fs::read_to_string(dir.join(ATTEMPT_FILE))
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.get("last_attempt_ms").and_then(|x| x.as_i64()));
        let mut st = self.state.lock().unwrap();
        if let Some(cal) = saved {
            let fetched = (cal.updated_ts * 1000.0) as i64;
            st.next_attempt_ms = st.next_attempt_ms.max(fetched + REFRESH_MS);
            st.good = Some((cal, fetched));
        }
        if let Some(a) = attempt {
            st.last_attempt_ms = Some(a);
            st.next_attempt_ms = st.next_attempt_ms.max(a + MIN_GAP_MS);
        }
    }

    pub fn set_fetching(&self, on: bool) {
        self.fetching.store(on, Ordering::SeqCst);
    }

    /// The calendar every reader uses: the calendar file while it is current,
    /// else the last good fetched copy (else a stale file, better than none).
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot_at(crate::engine::now_ms())
    }

    pub fn snapshot_at(&self, now_ms: i64) -> Snapshot {
        let file = Self::read_override(now_ms);
        let st = self.state.lock().unwrap();
        let mut snap = Snapshot {
            last_attempt_ts: st.last_attempt_ms.map(|m| m as f64 / 1000.0),
            next_attempt_ts: Some(st.next_attempt_ms as f64 / 1000.0),
            fetching: self.fetching.load(Ordering::SeqCst),
            ..Default::default()
        };
        if let Some((path, cal, current)) = file {
            if current || st.good.is_none() {
                snap.source = "file";
                snap.path = Some(path.display().to_string());
                if current {
                    snap.fetching = false;
                    snap.next_attempt_ts = None;
                } else {
                    snap.last_error = st.last_error.clone();
                }
                match cal {
                    Ok(cal) => {
                        snap.updated_ts = (cal.updated_ts > 0.0).then_some(cal.updated_ts);
                        snap.calendar = Some(cal);
                    }
                    Err(e) => {
                        snap.last_error = Some(format!(
                            "the calendar file {} could not be read ({e})",
                            path.display()
                        ))
                    }
                }
                return snap;
            }
        }
        snap.source = if st.good.is_some() { "feed" } else { "none" };
        snap.last_error = st.last_error.clone();
        if let Some((cal, fetched)) = &st.good {
            snap.updated_ts = Some(*fetched as f64 / 1000.0);
            snap.calendar = Some(cal.clone());
        }
        snap
    }

    /// Whether a fetch is due at `now_ms`.
    pub fn due(&self, now_ms: i64) -> bool {
        let st = self.state.lock().unwrap();
        now_ms >= st.next_attempt_ms && st.last_attempt_ms.is_none_or(|a| now_ms - a >= MIN_GAP_MS)
    }

    pub fn next_attempt_ms(&self) -> i64 {
        self.state.lock().unwrap().next_attempt_ms
    }

    /// Fetch once, unless the file is in charge or the feed was asked under
    /// five minutes ago. `jitter` in [0, 1) spreads the retry after a failure.
    pub async fn refresh(&self, fetcher: &dyn Fetch, now_ms: i64, jitter: f64) -> Refresh {
        if Self::read_override(now_ms).is_some_and(|(_, _, current)| current) {
            return Refresh::FileOverride;
        }
        {
            let mut st = self.state.lock().unwrap();
            if st.last_attempt_ms.is_some_and(|a| now_ms - a < MIN_GAP_MS) {
                return Refresh::RateLimited;
            }
            st.last_attempt_ms = Some(now_ms);
            // A second caller racing this one sees the attempt and backs off.
            st.next_attempt_ms = st.next_attempt_ms.max(now_ms + MIN_GAP_MS);
        }
        self.save_attempt(now_ms);
        let result = fetcher.fetch().await.and_then(|rows| {
            validate_source_freshness(&rows, now_ms as f64 / 1000.0)?;
            Ok(normalize_events(&rows, &self.filter))
        });
        let mut st = self.state.lock().unwrap();
        match result {
            Ok(events) => {
                let n = events.len();
                let events = keep_history(
                    st.good
                        .as_ref()
                        .map(|(c, _)| c.events.as_slice())
                        .unwrap_or(&[]),
                    events,
                    now_ms as f64 / 1000.0,
                );
                let updated_ts = now_ms as f64 / 1000.0;
                self.save_good(updated_ts, &events);
                st.good = Some((Calendar { events, updated_ts }, now_ms));
                st.last_error = None;
                st.failures = 0;
                st.next_attempt_ms = now_ms + REFRESH_MS;
                Refresh::Updated { events: n }
            }
            Err(e) => {
                st.failures = st.failures.saturating_add(1);
                st.next_attempt_ms = now_ms + backoff_ms(st.failures, jitter);
                st.last_error = Some(e.clone());
                Refresh::Failed(e)
            }
        }
    }

    fn save_attempt(&self, now_ms: i64) {
        if let Some(dir) = self.dir.lock().unwrap().clone() {
            let _ = write_atomic(
                &dir.join(ATTEMPT_FILE),
                &json!({"last_attempt_ms": now_ms}).to_string(),
            );
        }
    }

    fn save_good(&self, updated_ts: f64, events: &[Event]) {
        if let Some(dir) = self.dir.lock().unwrap().clone() {
            let body = file_json(&self.source, updated_ts, events).to_string();
            if let Err(e) = write_atomic(&dir.join(SAVED_FILE), &body) {
                tracing::warn!(target: "talyon_core::news", "saving the news calendar: {e}");
            }
        }
    }

    /// Fetch on schedule until shut down.
    pub async fn run(
        self: std::sync::Arc<Self>,
        fetcher: std::sync::Arc<dyn Fetch>,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) {
        self.set_fetching(true);
        loop {
            let now = crate::engine::now_ms();
            if self.due(now) {
                let jitter: f64 = rand::random();
                match self.refresh(&*fetcher, now, jitter).await {
                    Refresh::Updated { events } => {
                        tracing::info!(target: "talyon_core::news", "news calendar refreshed: {events} events")
                    }
                    Refresh::Failed(e) => {
                        tracing::warn!(target: "talyon_core::news", "news calendar refresh failed: {e}; next try in {} s", (self.next_attempt_ms() - now) / 1000)
                    }
                    _ => {}
                }
            }
            let wait =
                (self.next_attempt_ms() - crate::engine::now_ms()).clamp(1_000, 60_000) as u64;
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_millis(wait)) => {}
                _ = shutdown.changed() => break,
            }
        }
        self.set_fetching(false);
    }
}

fn write_atomic(path: &Path, body: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    const FIXTURE: &str = include_str!("../tests/fixtures/ff_calendar_thisweek.json");
    /// 2026-09-30 12:00 UTC: the fixture's week, before Core PCE at 12:30.
    const NOW_MS: i64 = 1_790_769_600_000;

    fn rows() -> Vec<Value> {
        parse_body("application/json", FIXTURE.as_bytes()).unwrap()
    }

    fn all_impacts() -> Filter {
        Filter::new("USD,EUR,GBP", "high,medium,low")
    }

    /// The tests that touch `RISK_EVENTS_FILE` must not run beside the ones
    /// that assume it is unset.
    static ENV: Mutex<()> = Mutex::new(());

    struct Fake {
        calls: AtomicUsize,
        answers: Mutex<Vec<Result<Vec<Value>, String>>>,
    }

    impl Fake {
        fn new(answers: Vec<Result<Vec<Value>, String>>) -> Arc<Self> {
            Arc::new(Fake {
                calls: AtomicUsize::new(0),
                answers: Mutex::new(answers),
            })
        }
        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl Fetch for Fake {
        async fn fetch(&self) -> Result<Vec<Value>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let mut a = self.answers.lock().unwrap();
            if a.is_empty() {
                Err("no answer scripted".into())
            } else {
                a.remove(0)
            }
        }
    }

    #[test]
    fn the_clock_is_read_with_its_offset() {
        assert_eq!(
            parse_iso("2026-09-11T08:30:00-04:00"),
            Some(1_789_129_800.0)
        );
        assert_eq!(
            parse_iso("2026-09-11T12:30:00+00:00"),
            Some(1_789_129_800.0)
        );
        assert_eq!(
            parse_iso("2026-09-11T12:30:00"),
            Some(1_789_129_800.0),
            "naive is UTC"
        );
        assert_eq!(parse_iso("2026-09-11 22:30:00+1000"), Some(1_789_129_800.0));
        assert_eq!(
            parse_iso("2026-09-11T12:30:00.5+00:00"),
            Some(1_789_129_800.5)
        );
        assert_eq!(parse_iso("2026-09-11"), Some(1_789_084_800.0));
        assert_eq!(parse_iso("2026-02-30T00:00:00"), None);
        assert_eq!(parse_iso("Tentative"), None);
        assert_eq!(parse_iso(""), None);
    }

    #[test]
    fn timestamps_take_every_form_the_python_feed_takes() {
        assert_eq!(
            parse_timestamp(&json!(1_790_327_700.0)),
            Some(1_790_327_700.0)
        );
        assert_eq!(
            parse_timestamp(&json!(1_790_327_700_000i64)),
            Some(1_790_327_700.0),
            "milliseconds"
        );
        assert_eq!(parse_timestamp(&json!("1790327700")), Some(1_790_327_700.0));
        assert_eq!(
            parse_timestamp(&json!("2026-09-25T09:15:00Z")),
            Some(1_790_327_700.0)
        );
        assert_eq!(parse_timestamp(&json!(0)), None);
        assert_eq!(parse_timestamp(&json!(-5)), None);
        assert_eq!(parse_timestamp(&Value::Null), None);
        assert_eq!(parse_timestamp(&json!("All Day")), None);
    }

    #[test]
    fn output_time_is_written_as_python_writes_it() {
        assert_eq!(iso_utc(1_790_327_700.0), "2026-09-25T09:15:00+00:00");
        assert_eq!(iso_utc(1_790_327_700.5), "2026-09-25T09:15:00.500000+00:00");
    }

    // The cases in tests/test_calendar_feed.py, ported.
    #[test]
    fn it_keeps_high_impact_events_in_the_chosen_currencies() {
        let rows = vec![
            json!({"title": "Core CPI m/m", "country": "USD", "date": "2026-09-11T08:30:00-04:00", "impact": "High", "forecast": "0.3%", "previous": "0.2%"}),
            json!({"title": "Low impact event", "country": "USD", "date": "2026-09-11T09:00:00-04:00", "impact": "Low"}),
            json!({"title": "High AUD event", "country": "AUD", "date": "2026-09-11T10:00:00+10:00", "impact": "High"}),
        ];
        let events = normalize_events(&rows, &Filter::new("USD,EUR,GBP", "high"));
        assert_eq!(events.len(), 1);
        let e = &events[0];
        assert_eq!(e.currency, "USD");
        assert_eq!(
            e.importance, "high",
            "lower-cased, which is what the app compares against"
        );
        assert_eq!(e.name, "Core CPI m/m");
        assert_eq!(e.timestamp, 1_789_129_800.0);
        assert_eq!(e.forecast.as_deref(), Some("0.3%"));
        assert_eq!(e.actual, None);
    }

    #[test]
    fn events_are_sorted_by_utc_time() {
        let rows = vec![
            json!({"title": "Later", "country": "USD", "date": "2026-09-11T10:00:00-04:00", "impact": "High"}),
            json!({"title": "Earlier", "country": "USD", "date": "2026-09-11T08:00:00-04:00", "impact": "High"}),
        ];
        let names: Vec<String> = normalize_events(&rows, &Filter::new("USD", "high"))
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, vec!["Earlier", "Later"]);
    }

    #[test]
    fn past_weeks_are_kept_for_the_month_view_and_the_feed_wins_its_own_week() {
        let e = |name: &str, ts: f64| Event {
            name: name.into(),
            currency: "USD".into(),
            importance: "high".into(),
            timestamp: ts,
            forecast: None,
            previous: None,
            actual: None,
        };
        let now = 200.0 * 86_400.0;
        let old = vec![
            e("too old", now - 120.0 * 86_400.0),
            e("last week", now - 7.0 * 86_400.0),
            e("this week, old copy", now),
        ];
        let fresh = vec![e("this week", now - 86_400.0), e("later", now + 86_400.0)];
        let names: Vec<String> = keep_history(&old, fresh, now)
            .into_iter()
            .map(|x| x.name)
            .collect();
        assert_eq!(names, ["last week", "this week", "later"]);
        assert!(
            keep_history(&old, vec![], now).is_empty(),
            "an empty week keeps nothing new"
        );
    }

    #[test]
    fn a_week_that_is_over_is_refused() {
        let now = 1_789_128_000.0; // 2026-09-11 12:00 UTC
        let old = vec![
            json!({"title": "Old", "country": "USD", "date": "2026-09-05T08:00:00-04:00", "impact": "High"}),
        ];
        assert!(
            validate_source_freshness(&old, now)
                .unwrap_err()
                .starts_with("calendar_source_stale")
        );
        let current = vec![
            json!({"title": "Current", "country": "USD", "date": "2026-09-11T08:30:00-04:00", "impact": "High"}),
            json!({"title": "Tomorrow", "country": "USD", "date": "2026-09-12T08:30:00-04:00", "impact": "High"}),
        ];
        assert!(validate_source_freshness(&current, now).is_ok());
    }

    #[test]
    fn python_fallbacks_are_kept_exactly() {
        let rows = vec![
            // An empty currency falls back to country, as `or` does.
            json!({"title": "A", "currency": "", "country": "usd", "date": "2026-09-11T08:30:00Z", "impact": "HIGH"}),
            // A present-but-null timestamp does NOT fall back to date: skipped.
            json!({"title": "B", "country": "USD", "timestamp": null, "date": "2026-09-11T08:30:00Z", "impact": "High"}),
            // No title: name, then event.
            json!({"event": "  C  ", "country": "USD", "time": 1_789_129_800, "impact": "High"}),
            // Nameless rows are dropped.
            json!({"title": "   ", "country": "USD", "date": "2026-09-11T08:30:00Z", "impact": "High"}),
            // A numeric forecast is kept as text, so the saved file still parses.
            json!({"title": "D", "country": "USD", "date": "2026-09-11T09:30:00Z", "impact": "High", "forecast": 0.3}),
            json!("not an object"),
        ];
        let events = normalize_events(&rows, &Filter::new("USD", "high"));
        let names: Vec<&str> = events.iter().map(|e| e.name.as_str()).collect();
        // A 08:30, D 09:30, C 12:30 UTC.
        assert_eq!(names, vec!["A", "D", "C"]);
        assert_eq!(events[0].currency, "USD");
        assert_eq!(events[0].importance, "high");
        assert_eq!(events[1].forecast.as_deref(), Some("0.3"));
    }

    #[test]
    fn the_real_feed_sample_gives_todays_high_impact_releases() {
        let rows = rows();
        assert_eq!(rows.len(), 142);
        validate_source_freshness(&rows, NOW_MS as f64 / 1000.0).unwrap();
        let events = normalize_events(&rows, &all_impacts());
        assert!(
            events
                .iter()
                .all(|e| ["USD", "EUR", "GBP"].contains(&e.currency.as_str()))
        );
        assert!(
            events.iter().all(|e| e.importance != "holiday"),
            "holidays are not news"
        );
        assert!(events.windows(2).all(|w| w[0].timestamp <= w[1].timestamp));
        let high: Vec<(&str, f64)> = events
            .iter()
            .filter(|e| e.importance == "high")
            .map(|e| (e.name.as_str(), e.timestamp))
            .collect();
        // Wednesday 30 Sep, 08:30 New York = 12:30 UTC; Friday's jobs report.
        let pce = 1_790_771_400.0;
        let nfp = 1_790_944_200.0;
        assert_eq!(
            high,
            vec![
                ("Core PCE Price Index m/m", pce),
                ("Final GDP q/q", pce),
                ("Average Hourly Earnings m/m", nfp),
                ("Non-Farm Employment Change", nfp),
                ("Unemployment Rate", nfp),
            ]
        );
        // And the same file, through the reader `/calendar` uses.
        let cal = Calendar::from_json(
            &file_json(DEFAULT_URL, NOW_MS as f64 / 1000.0, &events).to_string(),
        )
        .unwrap();
        let soon: Vec<_> = cal
            .readings(NOW_MS / 1000)
            .into_iter()
            .filter(|r| r.importance == "high" && r.seconds_away > 0)
            .collect();
        assert_eq!(soon[0].name, "Core PCE Price Index m/m");
        assert_eq!(soon[0].seconds_away, 1800);
        assert_eq!(soon[0].forecast, Some(0.3));
    }

    #[test]
    fn the_rate_limit_page_and_html_are_failures_not_empty_weeks() {
        assert_eq!(
            parse_body("text/html", b"<!DOCTYPE html><html>").unwrap_err(),
            "calendar_source_rate_limited_or_html"
        );
        assert_eq!(
            parse_body("text/plain", b"Request Denied").unwrap_err(),
            "calendar_source_rate_limited_or_html"
        );
        assert_eq!(
            parse_body("application/json", b"{\"a\":1}").unwrap_err(),
            "calendar_source_payload_not_list"
        );
        assert!(
            parse_body("text/plain", b"hello")
                .unwrap_err()
                .starts_with("calendar_source_not_json")
        );
    }

    #[test]
    fn failure_codes_reach_the_owner_as_words() {
        let snap = |e: &str| Snapshot {
            calendar: Some(Calendar::default()),
            updated_ts: Some(0.0),
            last_error: Some(e.into()),
            ..Default::default()
        };
        assert_eq!(
            snap("calendar_source_rate_limited_or_html")
                .note(600)
                .unwrap(),
            "Could not refresh news (the news source is limiting requests). Showing the copy from 10 min ago."
        );
        assert!(
            snap("calendar_source_stale:131000s")
                .note(600)
                .unwrap()
                .contains("this week's calendar is not out yet")
        );
        assert!(
            snap("calendar_source_bad_json:eof")
                .note(600)
                .unwrap()
                .contains("not a calendar")
        );
        assert!(snap("timed out").note(600).unwrap().contains("(timed out)"));
    }

    #[test]
    fn backoff_doubles_from_five_minutes_to_two_hours_with_jitter() {
        assert_eq!(backoff_ms(1, 0.0), 5 * 60_000);
        assert_eq!(backoff_ms(2, 0.0), 10 * 60_000);
        assert_eq!(backoff_ms(3, 0.0), 20 * 60_000);
        assert_eq!(backoff_ms(10, 0.0), MAX_BACKOFF_MS);
        assert_eq!(backoff_ms(u32::MAX, 0.0), MAX_BACKOFF_MS);
        assert_eq!(
            backoff_ms(1, 0.999_999),
            (5.0 * 60_000.0 * 1.249_999_75) as i64
        );
        assert!(backoff_ms(0, 0.0) >= MIN_GAP_MS);
    }

    #[tokio::test]
    async fn it_never_asks_the_feed_twice_in_five_minutes_and_keeps_the_last_good_copy() {
        let _g = ENV.lock().unwrap_or_else(|p| p.into_inner());
        unsafe { std::env::remove_var("RISK_EVENTS_FILE") };
        let feed = NewsFeed::new(all_impacts());
        let fake = Fake::new(vec![
            Ok(rows()),
            Err("timed out".into()),
            Err("timed out".into()),
            Ok(rows()),
        ]);
        let mut now = NOW_MS;

        assert!(feed.due(now));
        assert_eq!(
            feed.refresh(&*fake, now, 0.0).await,
            Refresh::Updated { events: 96 }
        );
        assert_eq!(feed.next_attempt_ms(), now + REFRESH_MS);
        // Called again at once: refused without a request.
        assert_eq!(
            feed.refresh(&*fake, now + 60_000, 0.0).await,
            Refresh::RateLimited
        );
        assert_eq!(fake.calls(), 1);
        assert!(!feed.due(now + 29 * 60_000));

        now += REFRESH_MS;
        assert!(feed.due(now));
        assert_eq!(
            feed.refresh(&*fake, now, 0.5).await,
            Refresh::Failed("timed out".into())
        );
        // The good copy stays, and the reason is visible.
        let snap = feed.snapshot();
        assert_eq!(snap.calendar.as_ref().unwrap().events.len(), 96);
        assert_eq!(snap.last_error.as_deref(), Some("timed out"));
        let note = snap.note(now / 1000).unwrap();
        assert!(
            note.starts_with(
                "Could not refresh news (timed out). Showing the copy from 30 min ago"
            ),
            "{note}"
        );
        // First failure: five minutes, stretched by the jitter.
        assert_eq!(feed.next_attempt_ms(), now + backoff_ms(1, 0.5));
        assert!(!feed.due(now + 5 * 60_000));

        now = feed.next_attempt_ms();
        assert_eq!(
            feed.refresh(&*fake, now, 0.0).await,
            Refresh::Failed("timed out".into())
        );
        assert_eq!(
            feed.next_attempt_ms(),
            now + 10 * 60_000,
            "second failure waits twice as long"
        );

        now = feed.next_attempt_ms();
        assert!(matches!(
            feed.refresh(&*fake, now, 0.0).await,
            Refresh::Updated { .. }
        ));
        assert!(
            feed.snapshot().last_error.is_none(),
            "a success clears the failure"
        );
        assert_eq!(
            feed.next_attempt_ms(),
            now + REFRESH_MS,
            "and the schedule is back to every 30 min"
        );
        assert_eq!(fake.calls(), 4);
    }

    #[tokio::test]
    async fn a_stale_week_does_not_replace_a_good_copy() {
        let _g = ENV.lock().unwrap_or_else(|p| p.into_inner());
        unsafe { std::env::remove_var("RISK_EVENTS_FILE") };
        let feed = NewsFeed::new(all_impacts());
        let fake = Fake::new(vec![Ok(rows()), Ok(rows())]);
        feed.refresh(&*fake, NOW_MS, 0.0).await;
        // Nine days later the same body is last week's.
        let later = NOW_MS + 9 * 86_400_000;
        assert!(
            matches!(feed.refresh(&*fake, later, 0.0).await, Refresh::Failed(e) if e.starts_with("calendar_source_stale"))
        );
        assert_eq!(feed.snapshot().calendar.unwrap().events.len(), 96);
    }

    #[tokio::test]
    async fn with_nothing_yet_the_app_is_told_why() {
        let _g = ENV.lock().unwrap_or_else(|p| p.into_inner());
        unsafe { std::env::remove_var("RISK_EVENTS_FILE") };
        let feed = NewsFeed::new(all_impacts());
        feed.set_fetching(true);
        assert!(
            feed.snapshot()
                .note(NOW_MS / 1000)
                .unwrap()
                .starts_with("Fetching news")
        );
        let fake = Fake::new(vec![Err(
            "the news source is rate-limiting (HTTP 429)".into()
        )]);
        feed.refresh(&*fake, NOW_MS, 0.0).await;
        let snap = feed.snapshot();
        assert!(snap.calendar.is_none());
        assert_eq!(
            snap.note(NOW_MS / 1000).unwrap(),
            "Could not load news: the news source is rate-limiting (HTTP 429). Trying again in 5 min."
        );
        let off = NewsFeed::new(all_impacts());
        assert!(off.snapshot().note(0).unwrap().contains("fetching is off"));
    }

    #[tokio::test]
    async fn a_restart_has_news_at_once_and_does_not_refetch_early() {
        let _g = ENV.lock().unwrap_or_else(|p| p.into_inner());
        unsafe { std::env::remove_var("RISK_EVENTS_FILE") };
        let dir = tempfile::tempdir().unwrap();
        let first = NewsFeed::new(all_impacts());
        first.attach_dir(dir.path());
        let fake = Fake::new(vec![Ok(rows())]);
        first.refresh(&*fake, NOW_MS, 0.0).await;

        let second = NewsFeed::new(all_impacts());
        second.attach_dir(dir.path());
        let snap = second.snapshot();
        assert_eq!(snap.source, "feed");
        assert_eq!(
            snap.calendar.unwrap().events.len(),
            96,
            "news before any fetch"
        );
        assert_eq!(snap.updated_ts, Some(NOW_MS as f64 / 1000.0));
        // Restarted two minutes later: neither the rate limit nor the
        // 30-minute schedule is reset by the restart.
        assert!(!second.due(NOW_MS + 2 * 60_000));
        assert!(!second.due(NOW_MS + 29 * 60_000));
        assert!(second.due(NOW_MS + REFRESH_MS));

        // A failed attempt with no good copy is remembered too.
        let dir2 = tempfile::tempdir().unwrap();
        let a = NewsFeed::new(all_impacts());
        a.attach_dir(dir2.path());
        a.refresh(&*Fake::new(vec![Err("x".into())]), NOW_MS, 0.0)
            .await;
        let b = NewsFeed::new(all_impacts());
        b.attach_dir(dir2.path());
        assert!(!b.due(NOW_MS + 60_000));
        assert!(b.due(NOW_MS + MIN_GAP_MS));
    }

    #[tokio::test]
    async fn the_risk_events_file_wins_and_stops_fetching() {
        let _g = ENV.lock().unwrap_or_else(|p| p.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("risk_events.json");
        let feed = NewsFeed::new(all_impacts());
        feed.refresh(&*Fake::new(vec![Ok(rows())]), NOW_MS, 0.0)
            .await;

        // Set but missing: the fetched copy still serves.
        unsafe { std::env::set_var("RISK_EVENTS_FILE", &path) };
        assert_eq!(feed.snapshot_at(NOW_MS).source, "feed");

        // Shape verbatim from the Python feed's state/risk_events.json.
        let file = |updated_ts: f64| {
            format!(
                r#"{{"events":[{{"actual":null,"currency":"GBP","forecast":"","importance":"high",
                "name":"BOE Gov Bailey Speaks","previous":"","time":"2026-09-25T09:15:00+00:00",
                "timestamp":1790327700.0}}],"schema_version":1,"updated_ts":{updated_ts}}}"#
            )
        };
        let written = (NOW_MS / 1000 - 600) as f64;
        std::fs::write(&path, file(written)).unwrap();
        let snap = feed.snapshot_at(NOW_MS);
        assert_eq!(snap.source, "file");
        assert!(!snap.fetching);
        let cal = snap.calendar.unwrap();
        assert_eq!(cal.events.len(), 1);
        assert_eq!(cal.events[0].name, "BOE Gov Bailey Speaks");
        assert_eq!(snap.updated_ts, Some(written));

        let fake = Fake::new(vec![Ok(rows())]);
        assert_eq!(
            feed.refresh(&*fake, NOW_MS + 10 * 60_000, 0.0).await,
            Refresh::FileOverride
        );
        assert_eq!(fake.calls(), 0, "no request while the file is in charge");

        // The file's writer stopped a day ago: the engine's own copy serves,
        // and the engine fetches again rather than trusting a dead file.
        std::fs::write(&path, file((NOW_MS / 1000 - 86_400) as f64)).unwrap();
        assert_eq!(feed.snapshot_at(NOW_MS).source, "feed");
        assert_eq!(feed.snapshot_at(NOW_MS).calendar.unwrap().events.len(), 96);
        assert!(matches!(
            feed.refresh(&*fake, NOW_MS + REFRESH_MS, 0.0).await,
            Refresh::Updated { .. }
        ));
        assert_eq!(fake.calls(), 1);

        // A broken file with nothing fetched says so, in words.
        std::fs::write(&path, "not json").unwrap();
        let empty = NewsFeed::new(all_impacts());
        let snap = empty.snapshot_at(NOW_MS);
        assert!(snap.calendar.is_none());
        assert!(
            snap.note(0)
                .unwrap()
                .starts_with("Could not load news: the calendar file")
        );
        unsafe { std::env::remove_var("RISK_EVENTS_FILE") };
    }

    /// Opt-in: `GD_LIVE_NEWS_FEED=1 cargo test -p gd-core live_feed -- --nocapture`.
    /// One real request to the feed; do not run it in a loop, it rate-limits.
    #[tokio::test]
    async fn live_feed() {
        if std::env::var("GD_LIVE_NEWS_FEED").as_deref() != Ok("1") {
            eprintln!("skipped: set GD_LIVE_NEWS_FEED=1 to fetch the real feed");
            return;
        }
        let rows = HttpFetch::new(DEFAULT_URL)
            .fetch()
            .await
            .expect("live fetch");
        let now = crate::engine::now_ms();
        validate_source_freshness(&rows, now as f64 / 1000.0).expect("the live week is current");
        let events = normalize_events(&rows, &Filter::new("USD,EUR,GBP", "high,medium,low"));
        let high: Vec<_> = events.iter().filter(|e| e.importance == "high").collect();
        eprintln!(
            "live feed: {} rows, {} kept, {} high",
            rows.len(),
            events.len(),
            high.len()
        );
        for e in &high {
            eprintln!("  {} {} {}", iso_utc(e.timestamp), e.currency, e.name);
        }
        assert!(!events.is_empty());
    }
}
