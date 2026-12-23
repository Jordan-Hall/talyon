//! A member's trade journal: their trades (sent by the phone from its trade
//! ledger, one entry per account and ticket) and trades they log by hand,
//! each with what they write about it: setup, result, mindset before and
//! after, emotions, notes, tags and screenshots. Plus the balance each MT5
//! account started from, and a summary: net, win rate, by setup, tag and
//! day, and the equity curve from that starting balance.
//!
//! Private. Every read and write here is by the member's own user id; no
//! staff route reads a journal, whatever the capability, and the platform's
//! owner acting inside a brand does not either. The member may let one other
//! member of their brand read it (a share, revocable), and nobody else. The
//! audit log records a share being given or taken back, never content. None
//! of it is copied to SurrealDB (see surreal.rs).
//!
//! Syncing is idempotent: a trade is keyed by (member, account, ticket), a
//! repeat updates its numbers (close, P/L, lots) and never what the member
//! wrote.

use std::collections::BTreeMap;

use crate::storage::{Connection, OptionalExtension, Row, params, q};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::charts::{Change, Owner, Refused};
use crate::community::{self, nullable};
use crate::store::User;

pub const MAX_ENTRIES_PER_USER: i64 = 20_000;
pub const MAX_SYNC_BATCH: usize = 500;
pub const MAX_IMAGES_PER_ENTRY: i64 = 6;
/// One screenshot; the whole request body is also held to 2 MB.
pub const MAX_IMAGE: usize = 2 * 1024 * 1024;
pub const MAX_NOTES: usize = 8000;
/// Journal writes (a sync counts once), per member per minute.
pub const WRITES_PER_MINUTE: u32 = 120;
const MAX_PRICE: f64 = 1e9;
const MAX_MONEY: f64 = 1e12;
const MAX_LOTS: f64 = 10_000.0;
/// Deals kept per trade: its opening, partial closes, and close.
pub const MAX_DEALS: usize = 200;

// ---- the model -------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImageMeta {
    pub id: i64,
    pub content_type: String,
    pub size: i64,
    /// The path the app fetches it from, with its own sign-in.
    pub url: String,
    pub created_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub id: i64,
    /// `trade` (from the account) or `manual`.
    pub source: String,
    pub account: Option<i64>,
    pub ticket: Option<i64>,
    pub symbol: String,
    pub side: String,
    pub lots: f64,
    pub open_price: Option<f64>,
    pub close_price: Option<f64>,
    pub stop_loss: Option<f64>,
    pub take_profit: Option<f64>,
    pub opened_ms: i64,
    pub closed_ms: Option<i64>,
    pub profit: Option<f64>,
    pub comment: String,
    pub origin: String,
    pub setup: String,
    /// The member's word if they gave one, else read from the P/L
    /// (`win`, `loss`, `breakeven`), else `open` or blank.
    pub result: String,
    /// Whether `result` is the member's own word.
    pub result_set: bool,
    /// The move in units of the stop distance, when there is a stop and a close.
    pub r: Option<f64>,
    pub mindset_before: Option<i64>,
    pub mindset_after: Option<i64>,
    pub emotions: Vec<String>,
    pub notes: String,
    pub tags: Vec<String>,
    pub images: Vec<ImageMeta>,
    /// The comment on the order that opened the trade (a signal's tag, say).
    /// `comment` is the account's comment on the position as it is now.
    pub open_comment: String,
    /// The trade's deals, oldest first, for replaying it. Only on one entry
    /// read by id (`GET /v1/me/journal/:id`), never on a list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deals: Option<Vec<Deal>>,
    pub created_ms: i64,
    pub updated_ms: i64,
}

/// One deal of a synced trade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deal {
    pub time_ms: i64,
    pub volume: f64,
    pub price: f64,
    /// `in` (opened), `out` (closed the rest) or `partial` (closed part).
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub comment: String,
}

impl Deal {
    fn check(self) -> Result<Deal, String> {
        let time_ms = community::time_ms(self.time_ms, "a deal's time_ms")?;
        if !self.volume.is_finite() || self.volume < 0.0 || self.volume > MAX_LOTS {
            return Err("a deal's volume must be between 0 and 10000".into());
        }
        let price = price(Some(self.price), "a deal's price")?.expect("given");
        if !matches!(self.kind.as_str(), "in" | "out" | "partial") {
            return Err("a deal's type is in, out or partial".into());
        }
        Ok(Deal {
            time_ms,
            volume: self.volume,
            price,
            kind: self.kind,
            comment: community::line(&self.comment, 0, 200, "a deal's comment")?,
        })
    }
}

/// A trade's deals, checked and in time order, as stored.
fn deals_json(deals: Vec<Deal>) -> Result<String, String> {
    if deals.len() > MAX_DEALS {
        return Err(format!("at most {MAX_DEALS} deals a trade"));
    }
    let mut checked = deals
        .into_iter()
        .map(Deal::check)
        .collect::<Result<Vec<_>, _>>()?;
    checked.sort_by_key(|d| d.time_ms);
    Ok(serde_json::to_string(&checked).expect("deals serialise"))
}

impl Entry {
    fn closed(&self) -> bool {
        self.closed_ms.is_some()
    }
}

fn outcome(result_set: &str, profit: Option<f64>, closed: bool) -> String {
    if !result_set.is_empty() {
        return result_set.into();
    }
    match (closed, profit) {
        (false, _) => "open".into(),
        (true, Some(p)) if p > 0.0 => "win".into(),
        (true, Some(p)) if p < 0.0 => "loss".into(),
        (true, Some(_)) => "breakeven".into(),
        (true, None) => String::new(),
    }
}

fn r_multiple(side: &str, open: Option<f64>, close: Option<f64>, stop: Option<f64>) -> Option<f64> {
    let (o, c, s) = (open?, close?, stop?);
    let risk = (o - s).abs();
    if risk <= 0.0 {
        return None;
    }
    let dir = if side == "buy" { 1.0 } else { -1.0 };
    Some(((c - o) * dir / risk * 100.0).round() / 100.0)
}

const ENTRY_COLS: &str = "id, source, account, ticket, symbol, side, lots, open_price, close_price, stop_loss, take_profit,
    opened_ms, closed_ms, profit, comment, origin, setup, result, mindset_before, mindset_after, emotions, notes, tags,
    open_comment, created_ms, updated_ms";

fn entry_row(r: &Row) -> crate::storage::Result<Entry> {
    let side: String = r.get("side")?;
    let result_set: String = r.get("result")?;
    let (open, close, stop): (Option<f64>, Option<f64>, Option<f64>) = (
        r.get("open_price")?,
        r.get("close_price")?,
        r.get("stop_loss")?,
    );
    let closed_ms: Option<i64> = r.get("closed_ms")?;
    let profit: Option<f64> = r.get("profit")?;
    let list = |s: String| serde_json::from_str::<Vec<String>>(&s).unwrap_or_default();
    Ok(Entry {
        id: r.get("id")?,
        source: r.get("source")?,
        account: r.get("account")?,
        ticket: r.get("ticket")?,
        symbol: r.get("symbol")?,
        r: if closed_ms.is_some() {
            r_multiple(&side, open, close, stop)
        } else {
            None
        },
        side,
        lots: r.get("lots")?,
        open_price: open,
        close_price: close,
        stop_loss: stop,
        take_profit: r.get("take_profit")?,
        opened_ms: r.get("opened_ms")?,
        result: outcome(&result_set, profit, closed_ms.is_some()),
        result_set: !result_set.is_empty(),
        closed_ms,
        profit,
        comment: r.get("comment")?,
        origin: r.get("origin")?,
        setup: r.get("setup")?,
        mindset_before: r.get("mindset_before")?,
        mindset_after: r.get("mindset_after")?,
        emotions: list(r.get("emotions")?),
        notes: r.get("notes")?,
        tags: list(r.get("tags")?),
        images: Vec::new(),
        open_comment: r.get("open_comment")?,
        deals: None,
        created_ms: r.get("created_ms")?,
        updated_ms: r.get("updated_ms")?,
    })
}

// ---- what comes in, and its checks ----------------------------------------------

/// One trade as the phone's ledger has it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradeIn {
    pub ticket: i64,
    pub symbol: String,
    /// buy or sell.
    pub side: String,
    #[serde(default)]
    pub lots: f64,
    #[serde(default)]
    pub open_price: Option<f64>,
    #[serde(default)]
    pub close_price: Option<f64>,
    #[serde(default)]
    pub stop_loss: Option<f64>,
    #[serde(default)]
    pub take_profit: Option<f64>,
    pub opened_ms: i64,
    #[serde(default)]
    pub closed_ms: Option<i64>,
    /// Net P/L in the account's currency.
    #[serde(default)]
    pub profit: Option<f64>,
    /// The order comment on the account.
    #[serde(default)]
    pub comment: String,
    /// Where it came from: a channel's name, "auto", "manual".
    #[serde(default)]
    pub origin: String,
    /// Its deals, for replaying it. Absent (an older app) leaves the stored
    /// deals as they are; a list replaces them.
    #[serde(default)]
    pub deals: Option<Vec<Deal>>,
    /// The opening order's comment. Absent leaves it as it is.
    #[serde(default)]
    pub open_comment: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncIn {
    /// The MT5 account number the trades are on.
    pub account: i64,
    pub trades: Vec<TradeIn>,
    /// The account's currency as the broker gives it (e.g. USD). It fills
    /// the currency of a starting balance already set for this account;
    /// it never sets a balance by itself. Blank leaves it.
    #[serde(default)]
    pub currency: String,
}

/// What the member writes about a trade. On create, absent is blank; on a
/// patch, absent leaves it and `null` clears a nullable one.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notes {
    #[serde(default)]
    pub setup: Option<String>,
    /// win, loss, breakeven, or blank to read it from the P/L.
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub mindset_before: Option<Option<i64>>,
    #[serde(default, deserialize_with = "nullable")]
    pub mindset_after: Option<Option<i64>>,
    #[serde(default)]
    pub emotions: Option<Vec<String>>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

/// A trade logged by hand, with its notes.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualIn {
    #[serde(default)]
    pub account: Option<i64>,
    pub symbol: String,
    pub side: String,
    #[serde(default)]
    pub lots: f64,
    #[serde(default)]
    pub open_price: Option<f64>,
    #[serde(default)]
    pub close_price: Option<f64>,
    #[serde(default)]
    pub stop_loss: Option<f64>,
    #[serde(default)]
    pub take_profit: Option<f64>,
    pub opened_ms: i64,
    #[serde(default)]
    pub closed_ms: Option<i64>,
    #[serde(default)]
    pub profit: Option<f64>,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(skip)]
    pub notes: Notes,
}

/// A change to an entry. The trade's own numbers change only on a manual
/// entry: a synced trade's come from the account.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryPatch {
    #[serde(default, deserialize_with = "nullable")]
    pub account: Option<Option<i64>>,
    #[serde(default)]
    pub symbol: Option<String>,
    #[serde(default)]
    pub side: Option<String>,
    #[serde(default)]
    pub lots: Option<f64>,
    #[serde(default, deserialize_with = "nullable")]
    pub open_price: Option<Option<f64>>,
    #[serde(default, deserialize_with = "nullable")]
    pub close_price: Option<Option<f64>>,
    #[serde(default, deserialize_with = "nullable")]
    pub stop_loss: Option<Option<f64>>,
    #[serde(default, deserialize_with = "nullable")]
    pub take_profit: Option<Option<f64>>,
    #[serde(default)]
    pub opened_ms: Option<i64>,
    #[serde(default, deserialize_with = "nullable")]
    pub closed_ms: Option<Option<i64>>,
    #[serde(default, deserialize_with = "nullable")]
    pub profit: Option<Option<f64>>,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(skip)]
    pub notes: Notes,
}

/// The fields of [`Notes`]; a body's other fields are the trade's.
const NOTE_KEYS: &[&str] = &[
    "setup",
    "result",
    "mindset_before",
    "mindset_after",
    "emotions",
    "notes",
    "tags",
];

/// Split a body into the trade's fields and the member's notes, each a
/// closed shape (serde cannot refuse unknown fields across a flatten).
fn split(v: Value) -> Result<(Value, Notes), String> {
    let Value::Object(mut o) = v else {
        return Err("expected a JSON object".into());
    };
    let mut n = serde_json::Map::new();
    for k in NOTE_KEYS {
        if let Some(x) = o.remove(*k) {
            n.insert((*k).to_string(), x);
        }
    }
    let notes: Notes = serde_json::from_value(Value::Object(n)).map_err(|e| e.to_string())?;
    Ok((Value::Object(o), notes))
}

pub fn parse_manual(v: Value) -> Result<ManualIn, String> {
    let (rest, notes) = split(v)?;
    let mut m: ManualIn = serde_json::from_value(rest).map_err(|e| e.to_string())?;
    m.notes = notes;
    Ok(m)
}

pub fn parse_patch(v: Value) -> Result<EntryPatch, String> {
    let (rest, notes) = split(v)?;
    let mut p: EntryPatch = serde_json::from_value(rest).map_err(|e| e.to_string())?;
    p.notes = notes;
    Ok(p)
}

impl EntryPatch {
    fn touches_trade(&self) -> bool {
        self.account.is_some()
            || self.symbol.is_some()
            || self.side.is_some()
            || self.lots.is_some()
            || self.open_price.is_some()
            || self.close_price.is_some()
            || self.stop_loss.is_some()
            || self.take_profit.is_some()
            || self.opened_ms.is_some()
            || self.closed_ms.is_some()
            || self.profit.is_some()
            || self.origin.is_some()
    }
}

/// The trade's numbers, checked.
#[derive(Debug, Clone, PartialEq)]
struct Trade {
    account: Option<i64>,
    symbol: String,
    side: String,
    lots: f64,
    open_price: Option<f64>,
    close_price: Option<f64>,
    stop_loss: Option<f64>,
    take_profit: Option<f64>,
    opened_ms: i64,
    closed_ms: Option<i64>,
    profit: Option<f64>,
    comment: String,
    origin: String,
}

fn symbol(s: &str) -> Result<String, String> {
    let s = s.trim().to_uppercase();
    let ok = (1..=20).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'#' | b'+'));
    if ok {
        Ok(s)
    } else {
        Err("a symbol is 1 to 20 letters, digits or . _ - # +".into())
    }
}

fn side(s: &str) -> Result<String, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "buy" => Ok("buy".into()),
        "sell" => Ok("sell".into()),
        _ => Err("side is buy or sell".into()),
    }
}

fn price(p: Option<f64>, what: &str) -> Result<Option<f64>, String> {
    match p {
        Some(v) if !v.is_finite() || v <= 0.0 || v >= MAX_PRICE => {
            Err(format!("{what} must be above 0 and below 1e9"))
        }
        p => Ok(p),
    }
}

fn account(a: Option<i64>) -> Result<Option<i64>, String> {
    match a {
        Some(v) if v <= 0 => Err("an account is its MT5 account number".into()),
        a => Ok(a),
    }
}

impl Trade {
    fn check(self) -> Result<Trade, String> {
        if !self.lots.is_finite() || self.lots < 0.0 || self.lots > MAX_LOTS {
            return Err("lots must be between 0 and 10000".into());
        }
        if self
            .profit
            .is_some_and(|p| !p.is_finite() || p.abs() >= MAX_MONEY)
        {
            return Err("profit must be a number below 1e12".into());
        }
        let opened_ms = community::time_ms(self.opened_ms, "opened_ms")?;
        let closed_ms = match self.closed_ms {
            Some(c) if community::time_ms(c, "closed_ms")? < opened_ms => {
                return Err("a trade closes after it opens".into());
            }
            c => c,
        };
        Ok(Trade {
            account: account(self.account)?,
            symbol: symbol(&self.symbol)?,
            side: side(&self.side)?,
            lots: self.lots,
            open_price: price(self.open_price, "open_price")?,
            close_price: price(self.close_price, "close_price")?,
            stop_loss: price(self.stop_loss, "stop_loss")?,
            take_profit: price(self.take_profit, "take_profit")?,
            opened_ms,
            closed_ms,
            profit: self.profit,
            comment: community::line(&self.comment, 0, 200, "a comment")?,
            origin: community::line(&self.origin, 0, 60, "origin")?,
        })
    }
}

/// The member's notes, checked; absent fields stay absent.
#[derive(Debug, Default)]
struct CheckedNotes {
    setup: Option<String>,
    result: Option<String>,
    mindset_before: Option<Option<i64>>,
    mindset_after: Option<Option<i64>>,
    emotions: Option<String>,
    notes: Option<String>,
    tags: Option<String>,
}

fn mindset(m: Option<Option<i64>>, what: &str) -> Result<Option<Option<i64>>, String> {
    match m {
        Some(Some(v)) if !(1..=5).contains(&v) => Err(format!("{what} is 1 to 5")),
        m => Ok(m),
    }
}

impl Notes {
    fn check(self) -> Result<CheckedNotes, String> {
        let result = match self
            .result
            .as_deref()
            .map(|r| r.trim().to_ascii_lowercase())
        {
            Some(r) if !matches!(r.as_str(), "" | "win" | "loss" | "breakeven") => {
                return Err("result is win, loss, breakeven or blank".into());
            }
            r => r,
        };
        let json_list = |v: Vec<String>| serde_json::to_string(&v).expect("a list serialises");
        Ok(CheckedNotes {
            setup: self
                .setup
                .map(|s| community::line(&s, 0, 60, "setup"))
                .transpose()?,
            result,
            mindset_before: mindset(self.mindset_before, "mindset_before")?,
            mindset_after: mindset(self.mindset_after, "mindset_after")?,
            emotions: self
                .emotions
                .map(|e| community::labels(&e, 10, 30, "emotions").map(json_list))
                .transpose()?,
            notes: self
                .notes
                .map(|n| community::lines(&n, MAX_NOTES, "notes"))
                .transpose()?,
            tags: self
                .tags
                .map(|t| community::labels(&t, 20, 30, "tags").map(json_list))
                .transpose()?,
        })
    }
}

fn set_notes(c: &Connection, id: i64, n: &CheckedNotes, now: i64) -> crate::storage::Result<()> {
    c.execute(
        q(
            "UPDATE journal_entries SET
            setup = COALESCE(?2, setup),
            result = COALESCE(?3, result),
            mindset_before = CASE WHEN ?4 THEN ?5 ELSE mindset_before END,
            mindset_after = CASE WHEN ?6 THEN ?7 ELSE mindset_after END,
            emotions = COALESCE(?8, emotions),
            notes = COALESCE(?9, notes),
            tags = COALESCE(?10, tags),
            updated_ms = ?11
         WHERE id = ?1",
            "UPDATE journal_entries SET
            setup = $p2 ?? setup,
            result = $p3 ?? result,
            mindset_before = IF $p4 = 1 { $p5 } ELSE { mindset_before },
            mindset_after = IF $p6 = 1 { $p7 } ELSE { mindset_after },
            emotions = $p8 ?? emotions,
            notes = $p9 ?? notes,
            tags = $p10 ?? tags,
            updated_ms = $p11
         WHERE id = type::record('journal_entries', $p1)",
        ),
        params![
            id,
            n.setup,
            n.result,
            n.mindset_before.is_some(),
            n.mindset_before.flatten(),
            n.mindset_after.is_some(),
            n.mindset_after.flatten(),
            n.emotions,
            n.notes,
            n.tags,
            now
        ],
    )?;
    Ok(())
}

fn count(c: &Connection, user: i64) -> crate::storage::Result<i64> {
    c.query_row(
        q(
            "SELECT COUNT(*) FROM journal_entries WHERE user_id = ?1",
            "RETURN count(SELECT VALUE id FROM journal_entries WHERE user_id = $p1)",
        ),
        [user],
        |r| r.get(0),
    )
}

// ---- reads ---------------------------------------------------------------------

/// One of the member's own entries, with its screenshots.
pub fn entry(c: &Connection, user: i64, id: i64) -> crate::storage::Result<Option<Entry>> {
    let e = c
        .query_row(
            q(format!("SELECT {ENTRY_COLS} FROM journal_entries WHERE id = ?1 AND user_id = ?2"),
              format!("SELECT {ENTRY_COLS} FROM journal_entries WHERE id = type::record('journal_entries', $p1) AND user_id = $p2")),
            params![id, user],
            entry_row,
        )
        .optional()?;
    match e {
        Some(mut e) => {
            e.images = images(c, user, e.id)?;
            let deals: String = c.query_row(
                q("SELECT deals FROM journal_entries WHERE id = ?1", "SELECT VALUE deals FROM journal_entries WHERE id = type::record('journal_entries', $p1)"),
                [e.id],
                |r| r.get(0),
            )?;
            e.deals = Some(serde_json::from_str(&deals).unwrap_or_default());
            Ok(Some(e))
        }
        None => Ok(None),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct Filter {
    pub account: Option<i64>,
    /// `closed`: dates, order and paging go by when a trade closed (opened,
    /// while it has not). Apps before this ask by when it opened.
    #[serde(default)]
    pub by: Option<String>,
    /// Only entries at or after / before these times (unix ms).
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub tag: Option<String>,
    pub setup: Option<String>,
    /// trade or manual.
    pub source: Option<String>,
    /// Paging, newest first: entries before (before_ms, before_id).
    pub before_ms: Option<i64>,
    pub before_id: Option<i64>,
    pub limit: Option<usize>,
}

impl Filter {
    /// The time `f` goes by, in SQLite and SurrealQL.
    fn time(&self) -> (&'static str, &'static str) {
        if self.by.as_deref() == Some("closed") {
            CLOSED
        } else {
            ("opened_ms", "opened_ms")
        }
    }
}

const CLOSED: (&str, &str) = ("COALESCE(closed_ms, opened_ms)", "(closed_ms ?? opened_ms)");

/// When `e` sorts and pages, going by `f`.
pub fn sort_ms(f: &Filter, e: &Entry) -> i64 {
    if f.by.as_deref() == Some("closed") {
        e.closed_ms.unwrap_or(e.opened_ms)
    } else {
        e.opened_ms
    }
}

/// `{time}` is the time the list goes by ([Filter::time]).
const FILTER: &str = "user_id = ?1
    AND (?2 IS NULL OR account = ?2)
    AND (?3 IS NULL OR {time} >= ?3)
    AND (?4 IS NULL OR {time} < ?4)
    AND (?5 IS NULL OR EXISTS (SELECT 1 FROM json_each(tags) WHERE lower(value) = lower(?5)))
    AND (?6 IS NULL OR lower(setup) = lower(?6))
    AND (?7 IS NULL OR source = ?7)";

/// The same in SurrealQL: `tags` is a JSON list of text.
const FILTER_S: &str = "user_id = $p1
    AND ($p2 = NONE OR account = $p2)
    AND ($p3 = NONE OR {time} >= $p3)
    AND ($p4 = NONE OR {time} < $p4)
    AND ($p5 = NONE OR string::lowercase($p5 ?? '') IN array::map(encoding::json::decode(tags), |$t| string::lowercase($t)))
    AND ($p6 = NONE OR string::lowercase(setup) = string::lowercase($p6 ?? ''))
    AND ($p7 = NONE OR source = $p7)";

/// The member's entries, newest first, with screenshots.
pub fn list(c: &Connection, user: i64, f: &Filter) -> crate::storage::Result<Vec<Entry>> {
    let limit = f.limit.unwrap_or(100).clamp(1, 500) as i64;
    let (t, s) = f.time();
    let (filter, filter_s) = (FILTER.replace("{time}", t), FILTER_S.replace("{time}", s));
    let mut st = c.prepare(q(
        format!(
            "SELECT {ENTRY_COLS} FROM journal_entries WHERE {filter}
           AND (?8 IS NULL OR {t} < ?8 OR ({t} = ?8 AND id < COALESCE(?9, 9223372036854775807)))
         ORDER BY {t} DESC, id DESC LIMIT ?10"
        ),
        format!(
            "SELECT {ENTRY_COLS}, {s} AS sort_ms FROM journal_entries WHERE {filter_s}
           AND ($p8 = NONE OR {s} < $p8 OR ({s} = $p8 AND record::id(id) < ($p9 ?? 9223372036854775807)))
         ORDER BY sort_ms DESC, id DESC LIMIT $p10"
        ),
    ))?;
    let rows = st.query_map(
        params![
            user,
            f.account,
            f.from,
            f.to,
            f.tag,
            f.setup,
            f.source,
            f.before_ms,
            f.before_id,
            limit
        ],
        entry_row,
    )?;
    let mut out = rows.collect::<crate::storage::Result<Vec<_>>>()?;
    for e in &mut out {
        e.images = images(c, user, e.id)?;
    }
    Ok(out)
}

fn all(c: &Connection, user: i64, f: &Filter) -> crate::storage::Result<Vec<Entry>> {
    // A result belongs to the day it closed.
    let (filter, filter_s) = (
        FILTER.replace("{time}", CLOSED.0),
        FILTER_S.replace("{time}", CLOSED.1),
    );
    let mut st = c.prepare(q(
        format!("SELECT {ENTRY_COLS} FROM journal_entries WHERE {filter} ORDER BY COALESCE(closed_ms, opened_ms), id"),
        format!("SELECT {ENTRY_COLS}, (closed_ms ?? opened_ms) AS sort_ms FROM journal_entries WHERE {filter_s} ORDER BY sort_ms, id"),
    ))?;
    let rows = st.query_map(
        params![user, f.account, f.from, f.to, f.tag, f.setup, f.source],
        entry_row,
    )?;
    rows.collect()
}

// ---- writes --------------------------------------------------------------------

#[derive(Debug, Serialize, PartialEq)]
pub struct Synced {
    pub created: usize,
    pub updated: usize,
    pub unchanged: usize,
    /// Each trade's entry: `{ticket, id}`, in the order sent.
    pub entries: Vec<Value>,
}

/// Take a device's trades for one account. Idempotent: a ticket seen
/// before updates its numbers only when they changed, and never the notes.
pub fn sync(c: &Connection, user: &User, input: SyncIn) -> Change<Synced> {
    let acct = account(Some(input.account))
        .map_err(Refused::Bad)?
        .expect("given");
    if input.trades.len() > MAX_SYNC_BATCH {
        return Err(Refused::Bad(format!(
            "at most {MAX_SYNC_BATCH} trades a request"
        )));
    }
    let mut checked = Vec::with_capacity(input.trades.len());
    for t in input.trades {
        if t.ticket <= 0 {
            return Err(Refused::Bad("a ticket is a positive number".into()));
        }
        let ticket = t.ticket;
        let deals = t
            .deals
            .map(deals_json)
            .transpose()
            .map_err(|e| Refused::Bad(format!("ticket {ticket}: {e}")))?;
        let open_comment = t
            .open_comment
            .map(|c| community::line(&c, 0, 200, "open_comment"))
            .transpose()
            .map_err(|e| Refused::Bad(format!("ticket {ticket}: {e}")))?;
        let trade = Trade {
            account: Some(acct),
            symbol: t.symbol,
            side: t.side,
            lots: t.lots,
            open_price: t.open_price,
            close_price: t.close_price,
            stop_loss: t.stop_loss,
            take_profit: t.take_profit,
            opened_ms: t.opened_ms,
            closed_ms: t.closed_ms,
            profit: t.profit,
            comment: t.comment,
            origin: t.origin,
        }
        .check()
        .map_err(|e| Refused::Bad(format!("ticket {ticket}: {e}")))?;
        checked.push((ticket, trade, deals, open_comment));
    }
    let now = crate::db::now_ms();
    let currency = input.currency.trim().to_ascii_uppercase();
    if currency.len() == 3 && currency.bytes().all(|x| x.is_ascii_uppercase()) {
        c.execute(
            q("UPDATE journal_accounts SET currency = ?3, updated_ms = ?4 WHERE user_id = ?1 AND account = ?2 AND currency != ?3",
              "UPDATE journal_accounts SET currency = $p3, updated_ms = $p4 WHERE user_id = $p1 AND account = $p2 AND currency != $p3"),
            params![user.id, acct, currency, now],
        )?;
    }
    let mut out = Synced {
        created: 0,
        updated: 0,
        unchanged: 0,
        entries: Vec::new(),
    };
    let mut total = count(c, user.id)?;
    for (ticket, mut t, deals, open_comment) in checked {
        let existing: Option<(i64, Trade, String, String)> = c
            .query_row(
                q("SELECT id, symbol, side, lots, open_price, close_price, stop_loss, take_profit, opened_ms, closed_ms, profit, comment, origin,
                        deals, open_comment
                 FROM journal_entries WHERE user_id = ?1 AND account = ?2 AND ticket = ?3",
                  "SELECT VALUE [id, symbol, side, lots, open_price, close_price, stop_loss, take_profit, opened_ms, closed_ms, profit, comment, origin,
                        deals, open_comment]
                 FROM journal_entries WHERE user_id = $p1 AND account = $p2 AND ticket = $p3"),
                params![user.id, acct, ticket],
                |r| {
                    Ok((
                        r.get(0)?,
                        Trade {
                            account: Some(acct),
                            symbol: r.get(1)?,
                            side: r.get(2)?,
                            lots: r.get(3)?,
                            open_price: r.get(4)?,
                            close_price: r.get(5)?,
                            stop_loss: r.get(6)?,
                            take_profit: r.get(7)?,
                            opened_ms: r.get(8)?,
                            closed_ms: r.get(9)?,
                            profit: r.get(10)?,
                            comment: r.get(11)?,
                            origin: r.get(12)?,
                        },
                        r.get(13)?,
                        r.get(14)?,
                    ))
                },
            )
            .optional()?;
        // A sync that does not know the stop or target (an older app, or a
        // trade the phone saw only after it closed) leaves the stored ones.
        if let Some((_, before, ..)) = &existing {
            t.stop_loss = t.stop_loss.or(before.stop_loss);
            t.take_profit = t.take_profit.or(before.take_profit);
            // Nor does a device that cannot tell who opened it take that away.
            if t.origin.is_empty() {
                t.origin = before.origin.clone();
            }
            if t.comment.is_empty() {
                t.comment = before.comment.clone();
            }
        }
        let id = match existing {
            Some((id, before, before_deals, before_open))
                if before == t
                    && deals.as_ref().is_none_or(|d| *d == before_deals)
                    && open_comment.as_ref().is_none_or(|o| *o == before_open) =>
            {
                out.unchanged += 1;
                id
            }
            Some((id, ..)) => {
                c.execute(
                    q("UPDATE journal_entries SET symbol = ?2, side = ?3, lots = ?4, open_price = ?5, close_price = ?6, stop_loss = ?7,
                        take_profit = ?8, opened_ms = ?9, closed_ms = ?10, profit = ?11, comment = ?12, origin = ?13, updated_ms = ?14,
                        deals = COALESCE(?15, deals), open_comment = COALESCE(?16, open_comment)
                     WHERE id = ?1",
                      "UPDATE journal_entries SET symbol = $p2, side = $p3, lots = $p4, open_price = $p5, close_price = $p6, stop_loss = $p7,
                        take_profit = $p8, opened_ms = $p9, closed_ms = $p10, profit = $p11, comment = $p12, origin = $p13, updated_ms = $p14,
                        deals = $p15 ?? deals, open_comment = $p16 ?? open_comment
                     WHERE id = type::record('journal_entries', $p1)"),
                    params![id, t.symbol, t.side, t.lots, t.open_price, t.close_price, t.stop_loss, t.take_profit, t.opened_ms, t.closed_ms,
                            t.profit, t.comment, t.origin, now, deals, open_comment],
                )?;
                out.updated += 1;
                id
            }
            None => {
                if total >= MAX_ENTRIES_PER_USER {
                    return Err(Refused::Bad(format!(
                        "a journal holds at most {MAX_ENTRIES_PER_USER} entries"
                    )));
                }
                c.execute(
                    q("INSERT INTO journal_entries (tenant_id, user_id, source, account, ticket, symbol, side, lots, open_price, close_price,
                        stop_loss, take_profit, opened_ms, closed_ms, profit, comment, origin, created_ms, updated_ms, deals, open_comment)
                     VALUES (?1, ?2, 'trade', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?17,
                        COALESCE(?18, '[]'), COALESCE(?19, ''))",
                      "CREATE type::record('journal_entries', $id) SET tenant_id = $p1, user_id = $p2, source = 'trade', account = $p3, ticket = $p4,
                        symbol = $p5, side = $p6, lots = $p7, open_price = $p8, close_price = $p9, stop_loss = $p10, take_profit = $p11,
                        opened_ms = $p12, closed_ms = $p13, profit = $p14, comment = $p15, origin = $p16, created_ms = $p17, updated_ms = $p17,
                        deals = $p18 ?? '[]', open_comment = $p19 ?? ''")
                    .new_id("journal_entries"),
                    params![user.tenant_id, user.id, acct, ticket, t.symbol, t.side, t.lots, t.open_price, t.close_price, t.stop_loss,
                            t.take_profit, t.opened_ms, t.closed_ms, t.profit, t.comment, t.origin, now, deals, open_comment],
                )?;
                total += 1;
                out.created += 1;
                c.last_insert_rowid()
            }
        };
        out.entries.push(json!({"ticket": ticket, "id": id}));
    }
    Ok(out)
}

/// A trade logged by hand.
pub fn create(c: &Connection, user: &User, input: ManualIn) -> Change<Entry> {
    let t = Trade {
        account: input.account,
        symbol: input.symbol,
        side: input.side,
        lots: input.lots,
        open_price: input.open_price,
        close_price: input.close_price,
        stop_loss: input.stop_loss,
        take_profit: input.take_profit,
        opened_ms: input.opened_ms,
        closed_ms: input.closed_ms,
        profit: input.profit,
        comment: String::new(),
        origin: input.origin.unwrap_or_else(|| "manual".into()),
    }
    .check()
    .map_err(Refused::Bad)?;
    let notes = input.notes.check().map_err(Refused::Bad)?;
    if count(c, user.id)? >= MAX_ENTRIES_PER_USER {
        return Err(Refused::Bad(format!(
            "a journal holds at most {MAX_ENTRIES_PER_USER} entries"
        )));
    }
    let now = crate::db::now_ms();
    c.execute(
        q("INSERT INTO journal_entries (tenant_id, user_id, source, account, symbol, side, lots, open_price, close_price, stop_loss,
            take_profit, opened_ms, closed_ms, profit, origin, created_ms, updated_ms)
         VALUES (?1, ?2, 'manual', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15)",
          "CREATE type::record('journal_entries', $id) SET tenant_id = $p1, user_id = $p2, source = 'manual', account = $p3, symbol = $p4,
            side = $p5, lots = $p6, open_price = $p7, close_price = $p8, stop_loss = $p9, take_profit = $p10, opened_ms = $p11,
            closed_ms = $p12, profit = $p13, origin = $p14, created_ms = $p15, updated_ms = $p15")
        .new_id("journal_entries"),
        params![user.tenant_id, user.id, t.account, t.symbol, t.side, t.lots, t.open_price, t.close_price, t.stop_loss, t.take_profit,
                t.opened_ms, t.closed_ms, t.profit, t.origin, now],
    )?;
    let id = c.last_insert_rowid();
    set_notes(c, id, &notes, now)?;
    entry(c, user.id, id)?.ok_or(Refused::NotFound)
}

/// Change an entry: its notes, and on a manual entry its numbers too.
pub fn update(c: &Connection, user: &User, id: i64, p: EntryPatch) -> Change<Entry> {
    let e = entry(c, user.id, id)?.ok_or(Refused::NotFound)?;
    let now = crate::db::now_ms();
    if p.touches_trade() {
        if e.source != "manual" {
            return Err(Refused::Bad(
                "a synced trade's numbers come from the account; only its notes change".into(),
            ));
        }
        let t = Trade {
            account: p.account.unwrap_or(e.account),
            symbol: p.symbol.unwrap_or(e.symbol),
            side: p.side.unwrap_or(e.side),
            lots: p.lots.unwrap_or(e.lots),
            open_price: p.open_price.unwrap_or(e.open_price),
            close_price: p.close_price.unwrap_or(e.close_price),
            stop_loss: p.stop_loss.unwrap_or(e.stop_loss),
            take_profit: p.take_profit.unwrap_or(e.take_profit),
            opened_ms: p.opened_ms.unwrap_or(e.opened_ms),
            closed_ms: p.closed_ms.unwrap_or(e.closed_ms),
            profit: p.profit.unwrap_or(e.profit),
            comment: e.comment,
            origin: p.origin.unwrap_or(e.origin),
        }
        .check()
        .map_err(Refused::Bad)?;
        c.execute(
            q("UPDATE journal_entries SET account = ?2, symbol = ?3, side = ?4, lots = ?5, open_price = ?6, close_price = ?7, stop_loss = ?8,
                take_profit = ?9, opened_ms = ?10, closed_ms = ?11, profit = ?12, origin = ?13, updated_ms = ?14
             WHERE id = ?1",
              "UPDATE journal_entries SET account = $p2, symbol = $p3, side = $p4, lots = $p5, open_price = $p6, close_price = $p7, stop_loss = $p8,
                take_profit = $p9, opened_ms = $p10, closed_ms = $p11, profit = $p12, origin = $p13, updated_ms = $p14
             WHERE id = type::record('journal_entries', $p1)"),
            params![id, t.account, t.symbol, t.side, t.lots, t.open_price, t.close_price, t.stop_loss, t.take_profit, t.opened_ms,
                    t.closed_ms, t.profit, t.origin, now],
        )?;
    }
    let notes = p.notes.check().map_err(Refused::Bad)?;
    set_notes(c, id, &notes, now)?;
    entry(c, user.id, id)?.ok_or(Refused::NotFound)
}

/// Delete a manual entry. A synced trade stays (the next sync would bring it
/// back); clear its notes instead.
pub fn remove(c: &Connection, user: &User, id: i64) -> Change<()> {
    let e = entry(c, user.id, id)?.ok_or(Refused::NotFound)?;
    if e.source != "manual" {
        return Err(Refused::Bad(
            "a trade from your account stays in the journal; clear its notes instead".into(),
        ));
    }
    c.execute(
        q("DELETE FROM journal_entries WHERE id = ?1 AND user_id = ?2", "DELETE journal_entries WHERE id = type::record('journal_entries', $p1) AND user_id = $p2"),
        params![id, user.id],
    )?;
    Ok(())
}

// ---- screenshots -----------------------------------------------------------------

fn image_url(id: i64) -> String {
    format!("/v1/me/journal/images/{id}")
}

pub fn images(c: &Connection, user: i64, entry: i64) -> crate::storage::Result<Vec<ImageMeta>> {
    let mut st = c.prepare(q(
        "SELECT id, content_type, size, created_ms FROM journal_images WHERE entry_id = ?1 AND user_id = ?2 ORDER BY id",
        "SELECT VALUE [id, content_type, size, created_ms] FROM journal_images WHERE entry_id = $p1 AND user_id = $p2 ORDER BY id",
    ))?;
    let rows = st.query_map(params![entry, user], |r| {
        let id: i64 = r.get(0)?;
        Ok(ImageMeta {
            id,
            content_type: r.get(1)?,
            size: r.get(2)?,
            url: image_url(id),
            created_ms: r.get(3)?,
        })
    })?;
    rows.collect()
}

pub fn add_image(
    c: &Connection,
    user: &User,
    entry_id: i64,
    bytes: &[u8],
    declared: &str,
) -> Change<ImageMeta> {
    entry(c, user.id, entry_id)?.ok_or(Refused::NotFound)?;
    let kind = community::image(bytes, declared, MAX_IMAGE).map_err(Refused::Bad)?;
    let n: i64 = c.query_row(
        q(
            "SELECT COUNT(*) FROM journal_images WHERE entry_id = ?1",
            "RETURN count(SELECT VALUE id FROM journal_images WHERE entry_id = $p1)",
        ),
        [entry_id],
        |r| r.get(0),
    )?;
    if n >= MAX_IMAGES_PER_ENTRY {
        return Err(Refused::Bad(format!(
            "at most {MAX_IMAGES_PER_ENTRY} screenshots an entry"
        )));
    }
    let now = crate::db::now_ms();
    c.execute(
        q("INSERT INTO journal_images (entry_id, user_id, content_type, bytes, size, created_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
          "CREATE type::record('journal_images', $id) SET entry_id = $p1, user_id = $p2, content_type = $p3, bytes = $p4, size = $p5, created_ms = $p6")
        .new_id("journal_images"),
        params![entry_id, user.id, kind, bytes, bytes.len() as i64, now],
    )?;
    let id = c.last_insert_rowid();
    c.execute(
        q("UPDATE journal_entries SET updated_ms = ?2 WHERE id = ?1", "UPDATE journal_entries SET updated_ms = $p2 WHERE id = type::record('journal_entries', $p1)"),
        params![entry_id, now],
    )?;
    Ok(ImageMeta {
        id,
        content_type: kind.into(),
        size: bytes.len() as i64,
        url: image_url(id),
        created_ms: now,
    })
}

/// A screenshot of `owner`'s: (type, bytes).
pub fn image(
    c: &Connection,
    owner: i64,
    id: i64,
) -> crate::storage::Result<Option<(String, Vec<u8>)>> {
    c.query_row(
        q("SELECT content_type, bytes FROM journal_images WHERE id = ?1 AND user_id = ?2",
          "SELECT VALUE [content_type, bytes] FROM journal_images WHERE id = type::record('journal_images', $p1) AND user_id = $p2"),
        params![id, owner],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
        .optional()
}

pub fn remove_image(c: &Connection, user: &User, id: i64) -> Change<()> {
    let n = c.execute(
        q("DELETE FROM journal_images WHERE id = ?1 AND user_id = ?2", "DELETE journal_images WHERE id = type::record('journal_images', $p1) AND user_id = $p2 RETURN BEFORE"),
        params![id, user.id],
    )?;
    if n == 0 {
        Err(Refused::NotFound)
    } else {
        Ok(())
    }
}

// ---- starting balances -------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StartingBalance {
    pub account: i64,
    pub starting_balance: f64,
    pub currency: String,
    pub updated_ms: i64,
}

pub fn balances(c: &Connection, user: i64) -> crate::storage::Result<Vec<StartingBalance>> {
    let mut st = c.prepare(q(
        "SELECT account, starting_balance, currency, updated_ms FROM journal_accounts WHERE user_id = ?1 ORDER BY account",
        "SELECT VALUE [account, starting_balance, currency, updated_ms] FROM journal_accounts WHERE user_id = $p1 ORDER BY account",
    ))?;
    let rows = st.query_map([user], |r| {
        Ok(StartingBalance {
            account: r.get(0)?,
            starting_balance: r.get(1)?,
            currency: r.get(2)?,
            updated_ms: r.get(3)?,
        })
    })?;
    rows.collect()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BalanceIn {
    pub starting_balance: f64,
    #[serde(default)]
    pub currency: String,
}

pub fn set_balance(
    c: &Connection,
    user: &User,
    acct: i64,
    b: BalanceIn,
) -> Change<StartingBalance> {
    let acct = account(Some(acct)).map_err(Refused::Bad)?.expect("given");
    if !b.starting_balance.is_finite()
        || b.starting_balance < 0.0
        || b.starting_balance >= MAX_MONEY
    {
        return Err(Refused::Bad(
            "starting_balance must be 0 or more and below 1e12".into(),
        ));
    }
    let currency = b.currency.trim().to_ascii_uppercase();
    if !(currency.is_empty()
        || (currency.len() == 3 && currency.bytes().all(|x| x.is_ascii_uppercase())))
    {
        return Err(Refused::Bad(
            "currency is a three-letter code such as GBP, or blank".into(),
        ));
    }
    let now = crate::db::now_ms();
    c.execute(
        q("INSERT INTO journal_accounts (user_id, account, starting_balance, currency, updated_ms) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (user_id, account) DO UPDATE SET starting_balance = ?3, currency = ?4, updated_ms = ?5",
          "LET $r = (SELECT VALUE id FROM journal_accounts WHERE user_id = $p1 AND account = $p2)[0];
         IF $r = NONE {
             CREATE journal_accounts SET user_id = $p1, account = $p2, starting_balance = $p3, currency = $p4, updated_ms = $p5
         } ELSE {
             UPDATE $r SET starting_balance = $p3, currency = $p4, updated_ms = $p5
         }"),
        params![user.id, acct, b.starting_balance, currency, now],
    )?;
    Ok(StartingBalance {
        account: acct,
        starting_balance: b.starting_balance,
        currency,
        updated_ms: now,
    })
}

pub fn remove_balance(c: &Connection, user: &User, acct: i64) -> Change<()> {
    let n = c.execute(
        q(
            "DELETE FROM journal_accounts WHERE user_id = ?1 AND account = ?2",
            "DELETE journal_accounts WHERE user_id = $p1 AND account = $p2 RETURN BEFORE",
        ),
        params![user.id, acct],
    )?;
    if n == 0 {
        Err(Refused::NotFound)
    } else {
        Ok(())
    }
}

// ---- the summary ---------------------------------------------------------------------

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Bucket {
    pub trades: i64,
    pub wins: i64,
    pub losses: i64,
    pub net: f64,
    pub win_rate: Option<f64>,
}

impl Bucket {
    fn add(&mut self, result: &str, profit: f64) {
        self.trades += 1;
        self.net += profit;
        match result {
            "win" => self.wins += 1,
            "loss" => self.losses += 1,
            _ => {}
        }
        let decided = self.wins + self.losses;
        self.win_rate = (decided > 0).then(|| round(self.wins as f64 / decided as f64, 4));
    }
}

fn round(v: f64, places: i32) -> f64 {
    let f = 10f64.powi(places);
    (v * f).round() / f
}

/// The calendar day (YYYY-MM-DD) of `ms` shifted by `tz_min` minutes.
pub fn day(ms: i64, tz_min: i64) -> String {
    crate::surreal::when(ms + tz_min * 60_000)[11..21].to_string()
}

/// Net, win rate, by setup, tag and day, and the equity curve, over the
/// member's closed trades matching `f` (paging fields ignored).
///
/// - A trade counts once it has closed. Its result is the member's word if
///   given, else read from its P/L; `breakeven` is neither a win nor a loss,
///   and the win rate is wins over wins and losses.
/// - The equity curve starts from the account's starting balance (the sum of
///   all the member's when no account is named) and adds each closed
///   trade's P/L in closing order.
/// - Days are calendar days at `tz_min` minutes from UTC.
pub fn summary(
    c: &Connection,
    user: i64,
    f: &Filter,
    tz_min: i64,
) -> crate::storage::Result<Value> {
    let entries = all(c, user, f)?;
    let starts = balances(c, user)?;
    let mut currencies: Vec<String> = starts
        .iter()
        .filter(|s| f.account.is_none_or(|a| a == s.account) && !s.currency.is_empty())
        .map(|s| s.currency.clone())
        .collect();
    currencies.sort();
    currencies.dedup();
    let mixed_currencies = currencies.len() > 1;
    let currency_by_account: BTreeMap<i64, String> = starts
        .iter()
        .filter(|s| !s.currency.is_empty())
        .map(|s| (s.account, s.currency.clone()))
        .collect();
    // Never sum starting balances across different account currencies (UX audit #13).
    let start: Option<f64> = if mixed_currencies {
        None
    } else {
        match f.account {
            Some(a) => starts
                .iter()
                .find(|s| s.account == a)
                .map(|s| s.starting_balance),
            None if starts.is_empty() => None,
            None => Some(starts.iter().map(|s| s.starting_balance).sum()),
        }
    };

    let mut total = Bucket::default();
    let (mut breakeven, mut open) = (0, 0);
    let (mut gross_win, mut gross_loss) = (0.0, 0.0);
    let (mut best, mut worst): (Option<f64>, Option<f64>) = (None, None);
    let (mut r_sum, mut r_n) = (0.0, 0);
    let (mut before_sum, mut before_n, mut after_sum, mut after_n) = (0, 0, 0, 0);
    let mut by_setup: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut by_tag: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut by_day: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut net_by_currency: BTreeMap<String, f64> = BTreeMap::new();
    let mut equity = Vec::new();
    let mut balance = start.unwrap_or(0.0);
    for e in &entries {
        if let Some(m) = e.mindset_before {
            before_sum += m;
            before_n += 1;
        }
        if let Some(m) = e.mindset_after {
            after_sum += m;
            after_n += 1;
        }
        if !e.closed() {
            open += 1;
            continue;
        }
        let p = e.profit.unwrap_or(0.0);
        if let Some(ccy) = e.account.and_then(|a| currency_by_account.get(&a)) {
            *net_by_currency.entry(ccy.clone()).or_default() += p;
        }
        total.add(&e.result, p);
        if e.result == "breakeven" {
            breakeven += 1;
        }
        if p > 0.0 {
            gross_win += p;
        } else {
            gross_loss += -p;
        }
        if e.profit.is_some() {
            best = Some(best.map_or(p, |b: f64| b.max(p)));
            worst = Some(worst.map_or(p, |w: f64| w.min(p)));
        }
        if let Some(r) = e.r {
            r_sum += r;
            r_n += 1;
        }
        by_setup
            .entry(e.setup.clone())
            .or_default()
            .add(&e.result, p);
        for t in &e.tags {
            by_tag.entry(t.clone()).or_default().add(&e.result, p);
        }
        by_day
            .entry(day(e.closed_ms.expect("closed"), tz_min))
            .or_default()
            .add(&e.result, p);
        balance += p;
        equity.push(json!({"t": e.closed_ms, "balance": round(balance, 2), "entry_id": e.id}));
    }
    let avg = |sum: f64, n: i64| (n > 0).then(|| round(sum / n as f64, 2));
    let named = |m: BTreeMap<String, Bucket>, key: &str| -> Vec<Value> {
        let mut v: Vec<Value> = m
            .into_iter()
            .map(|(k, b)| {
                let mut o = json!(b);
                o[key] = json!(k);
                o["net"] = json!(round(b.net, 2));
                o
            })
            .collect();
        if key != "day" {
            v.sort_by(|a, b| b["trades"].as_i64().cmp(&a["trades"].as_i64()));
        }
        v
    };
    let net_by_currency_rounded: BTreeMap<String, f64> = net_by_currency
        .into_iter()
        .map(|(k, v)| (k, round(v, 2)))
        .collect();
    Ok(json!({
        "account": f.account,
        "currencies": currencies,
        "mixed_currencies": mixed_currencies,
        "net_by_currency": net_by_currency_rounded,
        "starting_balance": start,
        "balance": start.map(|_| round(balance, 2)),
        "trades": total.trades,
        "open": open,
        "wins": total.wins,
        "losses": total.losses,
        "breakeven": breakeven,
        "win_rate": total.win_rate,
        "net": if mixed_currencies { Value::Null } else { json!(round(total.net, 2)) },
        "gross_win": if mixed_currencies { Value::Null } else { json!(round(gross_win, 2)) },
        "gross_loss": if mixed_currencies { Value::Null } else { json!(round(gross_loss, 2)) },
        "profit_factor": if mixed_currencies { None } else { (gross_loss > 0.0).then(|| round(gross_win / gross_loss, 2)) },
        "average_win": if mixed_currencies { None } else { avg(gross_win, total.wins) },
        "average_loss": if mixed_currencies { None } else { avg(-gross_loss, total.losses) },
        "best": if mixed_currencies { None } else { best },
        "worst": if mixed_currencies { None } else { worst },
        "average_r": avg(r_sum, r_n),
        "r_trades": r_n,
        "mindset": {
            "before": (before_n > 0).then(|| round(before_sum as f64 / before_n as f64, 2)),
            "after": (after_n > 0).then(|| round(after_sum as f64 / after_n as f64, 2)),
        },
        "by_setup": named(by_setup, "setup"),
        "by_tag": named(by_tag, "tag"),
        "by_day": named(by_day, "day"),
        "equity": if mixed_currencies { Vec::new() } else { equity },
    }))
}

// ---- sharing ---------------------------------------------------------------------------

pub fn share(c: &Connection, owner: &User, viewer: i64) -> Change<Owner> {
    let v = crate::store::user_in(c, &owner.tenant_id, viewer)?
        .filter(crate::charts::in_good_standing)
        .ok_or(Refused::NotFound)?;
    if v.id == owner.id {
        return Err(Refused::Bad("your journal is already yours".into()));
    }
    c.execute(
        q("INSERT OR IGNORE INTO journal_shares (owner_id, viewer_id, created_ms) VALUES (?1, ?2, ?3)",
          "IF $p1 != $p2 AND count(SELECT VALUE id FROM journal_shares WHERE owner_id = $p1 AND viewer_id = $p2) = 0 {
               CREATE journal_shares SET owner_id = $p1, viewer_id = $p2, created_ms = $p3
           } ELSE { [] }"),
        params![owner.id, v.id, crate::db::now_ms()],
    )?;
    Ok(Owner {
        id: v.id,
        name: v.name,
    })
}

pub fn unshare(c: &Connection, owner: &User, viewer: i64) -> crate::storage::Result<bool> {
    Ok(c.execute(
        q(
            "DELETE FROM journal_shares WHERE owner_id = ?1 AND viewer_id = ?2",
            "DELETE journal_shares WHERE owner_id = $p1 AND viewer_id = $p2 RETURN BEFORE",
        ),
        params![owner.id, viewer],
    )? > 0)
}

/// Whom `owner` lets read their journal.
pub fn shared_with(c: &Connection, owner: &User) -> crate::storage::Result<Vec<Owner>> {
    let mut st = c.prepare(
        q("SELECT u.id, u.name FROM journal_shares s JOIN users u ON u.id = s.viewer_id
         WHERE s.owner_id = ?1 AND u.tenant_id = ?2 ORDER BY u.name, u.id",
          "SELECT VALUE [id, name] FROM (SELECT VALUE type::record('users', viewer_id) FROM journal_shares WHERE owner_id = $p1)
         WHERE tenant_id = $p2 ORDER BY name, id"),
    )?;
    let rows = st.query_map(params![owner.id, owner.tenant_id], |r| {
        Ok(Owner {
            id: r.get(0)?,
            name: r.get(1)?,
        })
    })?;
    rows.collect()
}

/// Whose journals `viewer` may read now: shared with them, same brand,
/// the owner still in good standing.
pub fn shared_to(c: &Connection, viewer: &User) -> crate::storage::Result<Vec<Owner>> {
    let mut st = c.prepare(
        q("SELECT u.id, u.name FROM journal_shares s JOIN users u ON u.id = s.owner_id
         WHERE s.viewer_id = ?1 AND u.tenant_id = ?2 AND u.status = 'active' AND u.member_status = 'active'
         ORDER BY u.name, u.id",
          "SELECT VALUE [id, name] FROM (SELECT VALUE type::record('users', owner_id) FROM journal_shares WHERE viewer_id = $p1)
         WHERE tenant_id = $p2 AND status = 'active' AND member_status = 'active'
         ORDER BY name, id"),
    )?;
    let rows = st.query_map(params![viewer.id, viewer.tenant_id], |r| {
        Ok(Owner {
            id: r.get(0)?,
            name: r.get(1)?,
        })
    })?;
    rows.collect()
}

/// The owner of a journal `viewer` may read, or not found.
pub fn readable(c: &Connection, viewer: &User, owner: i64) -> Change<User> {
    if !crate::charts::in_good_standing(viewer) {
        return Err(Refused::NotFound);
    }
    let o = crate::store::user_in(c, &viewer.tenant_id, owner)?
        .filter(crate::charts::in_good_standing)
        .ok_or(Refused::NotFound)?;
    let shared = c
        .query_row(
            q(
                "SELECT 1 FROM journal_shares WHERE owner_id = ?1 AND viewer_id = ?2",
                "SELECT VALUE 1 FROM journal_shares WHERE owner_id = $p1 AND viewer_id = $p2",
            ),
            params![o.id, viewer.id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if shared {
        Ok(o)
    } else {
        Err(Refused::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_is_the_members_word_else_the_pl() {
        assert_eq!(outcome("", Some(12.0), true), "win");
        assert_eq!(outcome("", Some(-1.0), true), "loss");
        assert_eq!(outcome("", Some(0.0), true), "breakeven");
        assert_eq!(outcome("", Some(5.0), false), "open");
        assert_eq!(outcome("loss", Some(5.0), true), "loss");
        assert_eq!(outcome("", None, true), "");
    }

    #[test]
    fn r_is_the_move_over_the_stop_distance() {
        assert_eq!(
            r_multiple("buy", Some(100.0), Some(104.0), Some(98.0)),
            Some(2.0)
        );
        assert_eq!(
            r_multiple("sell", Some(100.0), Some(101.0), Some(102.0)),
            Some(-0.5)
        );
        assert_eq!(r_multiple("buy", Some(100.0), Some(104.0), None), None);
        assert_eq!(
            r_multiple("buy", Some(100.0), Some(104.0), Some(100.0)),
            None
        );
    }

    #[test]
    fn days_follow_the_offset() {
        // 2026-09-21T23:30Z is the 22nd an hour east.
        let ms = 1_790_033_400_000;
        assert_eq!(day(ms, 0), "2026-09-21");
        assert_eq!(day(ms, 60), "2026-09-22");
    }
}
