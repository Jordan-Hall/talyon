//! Shared chart markup: a member's charts (symbol, timeframe, visibility)
//! and the drawings on them, shared inside one brand and streamed live.
//!
//! Only markup is shared: levels, zones, trend lines, labels and alert
//! levels. Every request body is a closed struct (unknown fields refused) and
//! the stored geometry is built here from checked fields, so a position,
//! order or P&L has nowhere to ride along.
//!
//! Who sees a chart is decided on every read and for every live frame, from
//! the database as it is now ([`can_see`], [`viewers`]):
//! - its owner, always;
//! - nobody else unless the owner may share now ([`may_share`]);
//! - `brand`: every active member of the owner's brand;
//! - `followers`: the members of that brand who follow the owner;
//! - `private`: only the owner.
//!
//! Nothing crosses brands: a follow, a chart and its viewers are all in one.
//!
//! Every change bumps the chart's version by one and goes out on the stream
//! with it. The frames are live only (no backlog), so a phone that sees a
//! gap in a chart's versions, or reconnects, fetches the chart again.
//!
//! The tables are the SurrealDB `chart`, `markup`, `follows` and `copies`
//! (surreal/001_platform.surql, 002_markup.surql) in SQLite.

use std::collections::HashSet;
use std::sync::Arc;

use crate::storage::{Connection, OptionalExtension, Row, params, q};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::fanout::{Fanout, Frame};

pub trait ChartPublisher {
    fn publish(&self, users: &[i64], frame: Frame);
}

impl ChartPublisher for Fanout {
    fn publish(&self, users: &[i64], frame: Frame) {
        self.deliver(users, frame);
    }
}

#[derive(Default)]
pub struct ChartFrames(std::cell::RefCell<Vec<(Vec<i64>, Frame)>>);

impl ChartPublisher for ChartFrames {
    fn publish(&self, users: &[i64], frame: Frame) {
        self.0.borrow_mut().push((users.to_vec(), frame));
    }
}

impl ChartFrames {
    pub fn deliver(self, fanout: &Fanout) {
        for (users, frame) in self.0.into_inner() {
            fanout.deliver(&users, frame);
        }
    }
}
use crate::store::{self, Switches, User};

pub type Result<T> = crate::storage::Result<T>;

/// The app's timeframes.
pub const TIMEFRAMES: &[&str] = &["M1", "M5", "M15", "M30", "H1", "H4", "D1"];
pub const MAX_CHARTS_PER_USER: i64 = 50;
pub const MAX_DRAWINGS_PER_CHART: i64 = 200;
pub const MAX_TEXT_CHARS: usize = 200;
/// Chart writes, drawings, follows and copies together, per user.
pub const WRITES_PER_MINUTE: u32 = 120;
/// 2000-01-01 to 2100-01-01, in unix seconds.
const TIME_RANGE: std::ops::RangeInclusive<f64> = 946_684_800.0..=4_102_444_800.0;
const MAX_PRICE: f64 = 1e9;

// ---- the model -------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    Brand,
    Followers,
    Private,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Brand => "brand",
            Visibility::Followers => "followers",
            Visibility::Private => "private",
        }
    }
    fn parse(s: &str) -> Visibility {
        match s {
            "brand" => Visibility::Brand,
            "followers" => Visibility::Followers,
            _ => Visibility::Private,
        }
    }
}

/// The name a viewer sees for a chart's owner. Never their email.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Owner {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Chart {
    pub id: i64,
    #[serde(skip)]
    pub tenant_id: String,
    pub owner: Owner,
    pub symbol: String,
    pub timeframe: String,
    pub visibility: Visibility,
    /// Streams every change to its viewers, where the brand has live streaming.
    pub live: bool,
    pub version: i64,
    pub created_ms: i64,
    pub updated_ms: i64,
}

/// What a drawing is drawn as: the app's own drawing kinds that are markup.
/// (Fibs, channels, arrows, ellipses and vertical lines are not shared.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Hline,
    Hray,
    TrendLine,
    Ray,
    Rect,
    Text,
}

impl Shape {
    fn parse(s: &str) -> Option<Shape> {
        serde_json::from_value(Value::String(s.into())).ok()
    }
    fn points(self) -> usize {
        match self {
            Shape::Hline | Shape::Hray | Shape::Text => 1,
            Shape::TrendLine | Shape::Ray | Shape::Rect => 2,
        }
    }
    fn is_line(self) -> bool {
        matches!(
            self,
            Shape::Hline | Shape::Hray | Shape::TrendLine | Shape::Ray
        )
    }
    /// The SurrealDB `markup.kind`.
    fn kind(self, alert: bool) -> &'static str {
        match self {
            Shape::Hline | Shape::Hray if alert => "alert",
            Shape::Hline | Shape::Hray => "level",
            Shape::TrendLine | Shape::Ray => "trend",
            Shape::Rect => "zone",
            Shape::Text => "label",
        }
    }
}

/// The SurrealDB `markup.geometry`: everything about where it is drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Geometry {
    shape: Shape,
    /// (unix seconds, price)
    points: Vec<(i64, f64)>,
    width: f64,
    alert: bool,
    /// Shown only on this timeframe; blank shows on all.
    timeframe: String,
}

/// One drawing as the API returns it and the stream carries it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Drawing {
    pub id: String,
    /// level, zone, trend, label or alert.
    pub kind: String,
    pub shape: Shape,
    pub points: Vec<(i64, f64)>,
    pub text: String,
    pub colour: Option<String>,
    pub width: f64,
    pub alert: bool,
    pub timeframe: String,
    /// Read out of a snapshot image: labelled, never traded on.
    pub estimated: bool,
    pub created_ms: i64,
    pub updated_ms: i64,
}

// ---- what comes in, and its checks -------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewChart {
    pub symbol: String,
    #[serde(default)]
    pub timeframe: Option<String>,
    #[serde(default)]
    pub visibility: Option<Visibility>,
    #[serde(default)]
    pub live: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChartPatch {
    #[serde(default)]
    pub timeframe: Option<String>,
    #[serde(default)]
    pub visibility: Option<Visibility>,
    #[serde(default)]
    pub live: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawingIn {
    pub shape: String,
    /// [[unix seconds, price], ...]
    pub points: Vec<[f64; 2]>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub alert: bool,
    #[serde(default)]
    pub timeframe: String,
}

/// A checked drawing, ready to store.
struct Checked {
    kind: &'static str,
    geometry: Geometry,
    text: String,
    colour: Option<String>,
}

pub fn check_symbol(s: &str) -> std::result::Result<String, String> {
    let s = s.trim().to_uppercase();
    let ok = (1..=20).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._#-".contains(&b));
    if ok {
        Ok(s)
    } else {
        Err("a symbol is 1 to 20 letters, digits or . _ # -".into())
    }
}

pub fn check_timeframe(tf: &str) -> std::result::Result<String, String> {
    let tf = tf.trim().to_uppercase();
    if TIMEFRAMES.contains(&tf.as_str()) {
        Ok(tf)
    } else {
        Err(format!(
            "timeframe must be one of {}",
            TIMEFRAMES.join(", ")
        ))
    }
}

pub fn check_drawing_id(id: &str) -> std::result::Result<(), String> {
    let ok = (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err("a drawing id is 1 to 64 letters, digits, - or _".into())
    }
}

/// Plain text: no control characters, and none of the characters that
/// reorder text around them (a label that reads one way and says another).
pub fn check_text(text: &str, max: usize) -> std::result::Result<(), String> {
    if text.chars().count() > max {
        return Err(format!("text is at most {max} characters"));
    }
    let reorders = |c: char| matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    if text.chars().any(|c| c.is_control() || reorders(c)) {
        return Err("text may not hold control characters".into());
    }
    Ok(())
}

impl DrawingIn {
    fn check(self) -> std::result::Result<Checked, String> {
        let shape = Shape::parse(&self.shape).ok_or_else(|| {
            format!(
                "{} cannot be shared: only hline, hray, trend_line, ray, rect and text",
                self.shape
            )
        })?;
        if self.points.len() != shape.points() {
            return Err(format!("{} takes {} point(s)", self.shape, shape.points()));
        }
        let mut points = Vec::with_capacity(self.points.len());
        for [t, p] in self.points {
            if !t.is_finite() || !TIME_RANGE.contains(&t) {
                return Err("a point's time is unix seconds between 2000 and 2100".into());
            }
            if !p.is_finite() || p <= 0.0 || p >= MAX_PRICE {
                return Err("a point's price must be above 0 and below 1e9".into());
            }
            points.push((t as i64, p));
        }
        let width = self.width.unwrap_or(2.0);
        if !width.is_finite() || !(0.5..=10.0).contains(&width) {
            return Err("width is between 0.5 and 10".into());
        }
        if self.alert && !shape.is_line() {
            return Err("only lines can alert".into());
        }
        check_text(&self.text, MAX_TEXT_CHARS)?;
        if let Some(c) = &self.colour {
            if !store::valid_accent(c) {
                return Err("colour must be #rrggbb".into());
            }
        }
        let timeframe = if self.timeframe.trim().is_empty() {
            String::new()
        } else {
            check_timeframe(&self.timeframe)?
        };
        Ok(Checked {
            kind: shape.kind(self.alert),
            geometry: Geometry {
                shape,
                points,
                width,
                alert: self.alert,
                timeframe,
            },
            text: self.text,
            colour: self.colour.map(|c| c.to_uppercase()),
        })
    }
}

// ---- who may do what ---------------------------------------------------------

/// A user may share charts now: an active member, and their brand's switch
/// allows it (members can share, or they are a provider and providers can).
pub fn may_share(switches: &Switches, user: &User) -> bool {
    let member = user.active() && user.member_status == "active";
    member && (switches.members_can_share || (user.provider && switches.providers_can_share))
}

pub fn in_good_standing(u: &User) -> bool {
    u.active() && u.member_status == "active"
}

pub fn follows(c: &Connection, follower: i64, provider: i64) -> Result<bool> {
    c.query_row(
        q(
            "SELECT 1 FROM follows WHERE follower_id = ?1 AND provider_id = ?2",
            "SELECT VALUE 1 FROM follows WHERE follower_id = $p1 AND provider_id = $p2",
        ),
        params![follower, provider],
        |_| Ok(()),
    )
    .optional()
    .map(|r| r.is_some())
}

/// Whether the owner's chart is shared at all now: not private, and the
/// owner may share. None when it is not.
fn shared(c: &Connection, chart: &Chart) -> Result<Option<Visibility>> {
    if chart.visibility == Visibility::Private {
        return Ok(None);
    }
    let Some(owner) = store::user_in(c, &chart.tenant_id, chart.owner.id)? else {
        return Ok(None);
    };
    let Some(tenant) = store::tenant(c, &chart.tenant_id)? else {
        return Ok(None);
    };
    Ok(may_share(&tenant.switches, &owner).then_some(chart.visibility))
}

/// Whether `viewer` may see `chart` now.
pub fn can_see(c: &Connection, viewer: &User, chart: &Chart) -> Result<bool> {
    if chart.tenant_id != viewer.tenant_id {
        return Ok(false);
    }
    if chart.owner.id == viewer.id {
        return Ok(true);
    }
    if !in_good_standing(viewer) {
        return Ok(false);
    }
    Ok(match shared(c, chart)? {
        Some(Visibility::Brand) => true,
        Some(Visibility::Followers) => follows(c, viewer.id, chart.owner.id)?,
        Some(Visibility::Private) | None => false,
    })
}

/// Everyone but the owner who may see `chart` now.
pub fn viewers(c: &Connection, chart: &Chart) -> Result<HashSet<i64>> {
    let sql = match shared(c, chart)? {
        Some(Visibility::Brand) => q(
            "SELECT id FROM users WHERE tenant_id = ?1 AND id <> ?2 AND status = 'active' AND member_status = 'active'",
            "SELECT VALUE id FROM users WHERE tenant_id = $p1 AND id != type::record('users', $p2) AND status = 'active' AND member_status = 'active'",
        ),
        Some(Visibility::Followers) => q(
            "SELECT u.id FROM follows f JOIN users u ON u.id = f.follower_id
             WHERE u.tenant_id = ?1 AND f.provider_id = ?2 AND u.status = 'active' AND u.member_status = 'active'",
            "SELECT VALUE follower_id FROM follows WHERE provider_id = $p2 AND type::record('users', follower_id).tenant_id = $p1
             AND type::record('users', follower_id).status = 'active' AND type::record('users', follower_id).member_status = 'active'",
        ),
        Some(Visibility::Private) | None => return Ok(HashSet::new()),
    };
    let mut st = c.prepare(sql)?;
    let ids = st.query_map(params![chart.tenant_id, chart.owner.id], |r| r.get(0))?;
    ids.collect()
}

/// Who a change to `chart` streams to now: the owner (their other devices),
/// and the viewers who watch it live (the brand streams and the chart is
/// live) or mirror it (the brand allows copying and they copy it).
pub fn audience(c: &Connection, chart: &Chart) -> Result<HashSet<i64>> {
    let switches = store::tenant(c, &chart.tenant_id)?
        .map(|t| t.switches)
        .unwrap_or_default();
    let live = switches.live_streaming && chart.live;
    let copiers = if switches.copy_markup {
        copiers(c, chart.id)?
    } else {
        HashSet::new()
    };
    let mut out: HashSet<i64> = viewers(c, chart)?
        .into_iter()
        .filter(|v| live || copiers.contains(v))
        .collect();
    out.insert(chart.owner.id);
    Ok(out)
}

fn copiers(c: &Connection, chart: i64) -> Result<HashSet<i64>> {
    let mut st = c.prepare(q(
        "SELECT user_id FROM chart_copies WHERE chart_id = ?1",
        "SELECT VALUE user_id FROM chart_copies WHERE chart_id = $p1",
    ))?;
    let ids = st.query_map([chart], |r| r.get(0))?;
    ids.collect()
}

// ---- the store ---------------------------------------------------------------

const CHART_SELECT: &str =
    "SELECT ch.id, ch.tenant_id, ch.owner_id, u.name AS owner_name, ch.symbol, ch.timeframe,
    ch.visibility, ch.live, ch.version, ch.created_ms, ch.updated_ms
    FROM charts ch JOIN users u ON u.id = ch.owner_id";

/// The same in SurrealQL: the owner's name read through `owner_id`.
const CHART_SELECT_S: &str = "SELECT id, tenant_id, owner_id, type::record('users', owner_id).name AS owner_name, symbol, timeframe,
    visibility, live, version, created_ms, updated_ms FROM charts";

fn chart_row(r: &Row) -> Result<Chart> {
    Ok(Chart {
        id: r.get("id")?,
        tenant_id: r.get("tenant_id")?,
        owner: Owner {
            id: r.get("owner_id")?,
            name: r.get("owner_name")?,
        },
        symbol: r.get("symbol")?,
        timeframe: r.get("timeframe")?,
        visibility: Visibility::parse(&r.get::<_, String>("visibility")?),
        live: r.get("live")?,
        version: r.get("version")?,
        created_ms: r.get("created_ms")?,
        updated_ms: r.get("updated_ms")?,
    })
}

/// A chart in one brand; another brand's reads as not there.
pub fn chart(c: &Connection, tenant: &str, id: i64) -> Result<Option<Chart>> {
    c.query_row(
        q(
            format!("{CHART_SELECT} WHERE ch.id = ?1 AND ch.tenant_id = ?2"),
            format!("{CHART_SELECT_S} WHERE id = type::record('charts', $p1) AND tenant_id = $p2"),
        ),
        params![id, tenant],
        chart_row,
    )
    .optional()
}

/// The charts `viewer` may see, newest change first.
pub fn visible_charts(c: &Connection, viewer: &User, symbol: Option<&str>) -> Result<Vec<Chart>> {
    let mut st = c.prepare(q(
        format!(
            "{CHART_SELECT} WHERE ch.tenant_id = ?1 AND (ch.owner_id = ?2 OR ch.visibility <> 'private')
         AND (?3 IS NULL OR ch.symbol = ?3) ORDER BY ch.updated_ms DESC LIMIT 1000"
        ),
        format!(
            "{CHART_SELECT_S} WHERE tenant_id = $p1 AND (owner_id = $p2 OR visibility != 'private')
         AND ($p3 = NONE OR symbol = $p3) ORDER BY updated_ms DESC LIMIT 1000"
        ),
    ))?;
    let all = st
        .query_map(params![viewer.tenant_id, viewer.id, symbol], chart_row)?
        .collect::<Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for ch in all {
        if can_see(c, viewer, &ch)? {
            out.push(ch);
        }
    }
    Ok(out)
}

pub fn count_charts(c: &Connection, owner: i64) -> Result<i64> {
    c.query_row(
        q(
            "SELECT COUNT(*) FROM charts WHERE owner_id = ?1",
            "RETURN count(SELECT VALUE id FROM charts WHERE owner_id = $p1)",
        ),
        [owner],
        |r| r.get(0),
    )
}

pub fn create_chart(
    c: &Connection,
    owner: &User,
    symbol: &str,
    timeframe: &str,
    visibility: Visibility,
    live: bool,
) -> Result<i64> {
    let now = crate::db::now_ms();
    c.execute(
        q("INSERT INTO charts (tenant_id, owner_id, symbol, timeframe, visibility, live, version, created_ms, updated_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?7)",
          "CREATE type::record('charts', $id) SET tenant_id = $p1, owner_id = $p2, symbol = $p3, timeframe = $p4, visibility = $p5,
         live = $p6, version = 1, created_ms = $p7, updated_ms = $p7")
        .new_id("charts"),
        params![owner.tenant_id, owner.id, symbol, timeframe, visibility.as_str(), live, now],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn update_chart(
    c: &Connection,
    id: i64,
    timeframe: &str,
    visibility: Visibility,
    live: bool,
) -> Result<()> {
    c.execute(
        q("UPDATE charts SET timeframe = ?1, visibility = ?2, live = ?3 WHERE id = ?4",
          "UPDATE charts SET timeframe = $p1, visibility = $p2, live = $p3 WHERE id = type::record('charts', $p4)"),
        params![timeframe, visibility.as_str(), live, id],
    )?;
    Ok(())
}

/// One more change to the chart: its new version.
pub fn bump(c: &Connection, id: i64) -> Result<i64> {
    c.query_row(
        q("UPDATE charts SET version = version + 1, updated_ms = ?2 WHERE id = ?1 RETURNING version",
          "UPDATE charts SET version = version + 1, updated_ms = $p2 WHERE id = type::record('charts', $p1) RETURN VALUE version"),
        params![id, crate::db::now_ms()],
        |r| r.get(0),
    )
}

pub fn delete_chart(c: &Connection, id: i64) -> Result<()> {
    c.execute(
        q(
            "DELETE FROM charts WHERE id = ?1",
            "DELETE charts WHERE id = type::record('charts', $p1)",
        ),
        [id],
    )?;
    Ok(())
}

fn drawing_row(r: &Row) -> Result<Drawing> {
    let g: String = r.get("geometry")?;
    let g: Geometry = serde_json::from_str(&g).map_err(|e| {
        crate::storage::Error::FromSqlConversionFailure(
            0,
            crate::storage::types::Type::Text,
            Box::new(e),
        )
    })?;
    Ok(Drawing {
        id: r.get("id")?,
        kind: r.get("kind")?,
        shape: g.shape,
        points: g.points,
        text: r.get("text")?,
        colour: r.get("colour")?,
        width: g.width,
        alert: g.alert,
        timeframe: g.timeframe,
        estimated: r.get("estimated")?,
        created_ms: r.get("created_ms")?,
        updated_ms: r.get("updated_ms")?,
    })
}

const DRAWING_COLS: &str = "id, kind, geometry, text, colour, estimated, created_ms, updated_ms";
/// The same in SurrealQL: the drawing's id is the field `ident`.
const DRAWING_COLS_S: &str =
    "ident AS id, kind, geometry, text, colour, estimated, created_ms, updated_ms";

pub fn drawings(c: &Connection, chart: i64) -> Result<Vec<Drawing>> {
    let mut st = c.prepare(q(
        format!("SELECT {DRAWING_COLS} FROM markup WHERE chart_id = ?1 ORDER BY created_ms, id"),
        format!("SELECT {DRAWING_COLS_S} FROM markup WHERE chart_id = $p1 ORDER BY created_ms, id"),
    ))?;
    let rows = st.query_map([chart], drawing_row)?;
    rows.collect()
}

pub fn drawing(c: &Connection, chart: i64, id: &str) -> Result<Option<Drawing>> {
    c.query_row(
        q(
            format!("SELECT {DRAWING_COLS} FROM markup WHERE chart_id = ?1 AND id = ?2"),
            format!("SELECT {DRAWING_COLS_S} FROM markup WHERE chart_id = $p1 AND ident = $p2"),
        ),
        params![chart, id],
        drawing_row,
    )
    .optional()
}

pub fn count_drawings(c: &Connection, chart: i64) -> Result<i64> {
    c.query_row(
        q(
            "SELECT COUNT(*) FROM markup WHERE chart_id = ?1",
            "RETURN count(SELECT VALUE id FROM markup WHERE chart_id = $p1)",
        ),
        [chart],
        |r| r.get(0),
    )
}

fn put_drawing(c: &Connection, chart: i64, id: &str, d: &Checked) -> Result<()> {
    let now = crate::db::now_ms();
    c.execute(
        q("INSERT INTO markup (chart_id, id, kind, geometry, text, colour, estimated, created_ms, updated_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?7)
         ON CONFLICT (chart_id, id) DO UPDATE SET kind = excluded.kind, geometry = excluded.geometry,
             text = excluded.text, colour = excluded.colour, updated_ms = excluded.updated_ms",
          "LET $r = (SELECT VALUE id FROM markup WHERE chart_id = $p1 AND ident = $p2)[0];
           IF $r = NONE {
               CREATE markup SET chart_id = $p1, ident = $p2, kind = $p3, geometry = $p4, text = $p5, colour = $p6, estimated = 0,
                   created_ms = $p7, updated_ms = $p7
           } ELSE {
               UPDATE $r SET kind = $p3, geometry = $p4, text = $p5, colour = $p6, updated_ms = $p7
           }"),
        params![chart, id, d.kind, serde_json::to_string(&d.geometry).expect("geometry json"), d.text, d.colour, now],
    )?;
    Ok(())
}

pub fn copying(c: &Connection, user: i64, chart: i64) -> Result<bool> {
    c.query_row(
        q(
            "SELECT 1 FROM chart_copies cc
        JOIN users u ON u.id = cc.user_id
        JOIN charts ch ON ch.id = cc.chart_id AND ch.tenant_id = u.tenant_id
        JOIN tenants t ON t.id = u.tenant_id
        WHERE cc.user_id = ?1 AND cc.chart_id = ?2 AND t.copy_markup = 1",
            "LET $t = (SELECT VALUE tenant_id FROM ONLY type::record('users', $p1));
           SELECT VALUE 1 FROM chart_copies WHERE user_id = $p1 AND chart_id = $p2 AND $t != NONE
             AND (SELECT VALUE tenant_id FROM ONLY type::record('charts', $p2)) = $t
             AND (SELECT VALUE copy_markup FROM ONLY type::record('tenants', $t)) = 1",
        ),
        params![user, chart],
        |_| Ok(()),
    )
    .optional()
    .map(|r| r.is_some())
}

pub fn set_copying(c: &Connection, user: i64, chart: i64, on: bool) -> Result<()> {
    if on {
        c.execute(
            q("INSERT OR IGNORE INTO chart_copies (user_id, chart_id, created_ms) VALUES (?1, ?2, ?3)",
              "IF count(SELECT VALUE id FROM chart_copies WHERE user_id = $p1 AND chart_id = $p2) = 0 {
                   CREATE chart_copies SET user_id = $p1, chart_id = $p2, created_ms = $p3
               } ELSE { [] }"),
            params![user, chart, crate::db::now_ms()],
        )?;
    } else {
        c.execute(
            q(
                "DELETE FROM chart_copies WHERE user_id = ?1 AND chart_id = ?2",
                "DELETE chart_copies WHERE user_id = $p1 AND chart_id = $p2 RETURN BEFORE",
            ),
            params![user, chart],
        )?;
    }
    Ok(())
}

pub fn follow(c: &Connection, follower: i64, provider: i64) -> Result<()> {
    c.execute(
        q("INSERT OR IGNORE INTO follows (follower_id, provider_id, created_ms) VALUES (?1, ?2, ?3)",
          "IF $p1 != $p2 AND count(SELECT VALUE id FROM follows WHERE follower_id = $p1 AND provider_id = $p2) = 0 {
               CREATE follows SET follower_id = $p1, provider_id = $p2, created_ms = $p3
           } ELSE { [] }"),
        params![follower, provider, crate::db::now_ms()],
    )?;
    Ok(())
}

pub fn unfollow(c: &Connection, follower: i64, provider: i64) -> Result<()> {
    c.execute(
        q(
            "DELETE FROM follows WHERE follower_id = ?1 AND provider_id = ?2",
            "DELETE follows WHERE follower_id = $p1 AND provider_id = $p2 RETURN BEFORE",
        ),
        params![follower, provider],
    )?;
    Ok(())
}

/// Whom `user` follows, by name.
pub fn following(c: &Connection, user: &User) -> Result<Vec<Owner>> {
    let mut st = c.prepare(
        q("SELECT u.id, u.name FROM follows f JOIN users u ON u.id = f.provider_id
         WHERE f.follower_id = ?1 AND u.tenant_id = ?2 ORDER BY u.name, u.id",
          "SELECT VALUE [id, name] FROM (SELECT id, name FROM users WHERE id IN (SELECT VALUE type::record('users', provider_id) FROM follows WHERE follower_id = $p1)
             AND tenant_id = $p2 ORDER BY name, id)"),
    )?;
    let rows = st.query_map(params![user.id, user.tenant_id], |r| {
        Ok(Owner {
            id: r.get(0)?,
            name: r.get(1)?,
        })
    })?;
    rows.collect()
}

pub fn follower_count(c: &Connection, user: i64) -> Result<i64> {
    c.query_row(
        q(
            "SELECT COUNT(*) FROM follows WHERE provider_id = ?1",
            "RETURN count(SELECT VALUE id FROM follows WHERE provider_id = $p1)",
        ),
        [user],
        |r| r.get(0),
    )
}

/// The members of `viewer`'s brand who share charts now, with how many
/// charts each shares beyond private and whether `viewer` follows them.
pub fn providers(c: &Connection, viewer: &User) -> Result<Vec<Value>> {
    let switches = store::tenant(c, &viewer.tenant_id)?
        .map(|t| t.switches)
        .unwrap_or_default();
    let mut st = c.prepare(
        q("SELECT owner_id, COUNT(*) FROM charts WHERE tenant_id = ?1 AND visibility <> 'private' AND owner_id <> ?2
         GROUP BY owner_id ORDER BY owner_id",
          "SELECT VALUE [owner_id, n] FROM (SELECT owner_id, count() AS n FROM charts WHERE tenant_id = $p1 AND visibility != 'private' AND owner_id != $p2
         GROUP BY owner_id) ORDER BY owner_id"),
    )?;
    let owners = st
        .query_map(params![viewer.tenant_id, viewer.id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for (id, charts) in owners {
        let Some(u) = store::user_in(c, &viewer.tenant_id, id)? else {
            continue;
        };
        if may_share(&switches, &u) {
            out.push(json!({"id": u.id, "name": u.name, "provider": u.provider, "charts": charts, "following": follows(c, viewer.id, u.id)?}));
        }
    }
    Ok(out)
}

// ---- changes, and the frames they stream -------------------------------------

/// The stream's frame kinds. Each carries `chart_id` and `version`.
pub mod frame {
    /// A chart's settings, new or changed: `chart`.
    pub const CHART: &str = "chart";
    /// A drawing added or changed: `drawing`.
    pub const MARKUP: &str = "markup";
    /// A drawing removed: `drawing_id`.
    pub const MARKUP_DELETED: &str = "markup_deleted";
    /// The chart was deleted or this user may no longer see it.
    pub const CHART_GONE: &str = "chart_gone";
}

fn send(fanout: &impl ChartPublisher, users: &HashSet<i64>, body: Value) {
    if users.is_empty() {
        return;
    }
    let users: Vec<i64> = users.iter().copied().collect();
    // Live only: nobody offline is pushed for a drawing.
    fanout.publish(&users, Frame::Live(Arc::from(body.to_string())));
}

fn gone(chart: &Chart) -> Value {
    json!({"type": frame::CHART_GONE, "chart_id": chart.id, "version": chart.version})
}

fn settings(chart: &Chart) -> Value {
    json!({"type": frame::CHART, "chart_id": chart.id, "version": chart.version, "chart": chart})
}

/// Why a change was refused.
#[derive(Debug, PartialEq)]
pub enum Refused {
    Bad(String),
    Conflict(String),
    Forbidden(String),
    NotFound,
    Db(String),
}

impl From<crate::storage::Error> for Refused {
    fn from(e: crate::storage::Error) -> Self {
        match e {
            crate::storage::Error::QueryReturnedNoRows => Refused::NotFound,
            e => Refused::Db(e.to_string()),
        }
    }
}

pub type Change<T> = std::result::Result<T, Refused>;

/// The caller's own chart, or why not: another's visible chart is refused,
/// one they cannot see is not there.
pub fn owned(c: &Connection, user: &User, id: i64) -> Change<Chart> {
    let ch = chart(c, &user.tenant_id, id)?.ok_or(Refused::NotFound)?;
    if ch.owner.id == user.id {
        Ok(ch)
    } else if can_see(c, user, &ch)? {
        Err(Refused::Forbidden(
            "only the chart's owner changes it".into(),
        ))
    } else {
        Err(Refused::NotFound)
    }
}

fn may_set(c: &Connection, user: &User, visibility: Visibility) -> Change<()> {
    if visibility == Visibility::Private {
        return Ok(());
    }
    let switches = store::tenant(c, &user.tenant_id)?
        .map(|t| t.switches)
        .unwrap_or_default();
    if may_share(&switches, user) {
        Ok(())
    } else {
        Err(Refused::Forbidden(
            "your brand does not let you share charts".into(),
        ))
    }
}

pub fn review_version(c: &Connection, user: &User, id: i64, expected: i64) -> Change<()> {
    let ch = owned(c, user, id)?;
    if expected <= 0 {
        return Err(Refused::Bad("Invalid chart review version".into()));
    }
    if ch.version != expected {
        return Err(Refused::Conflict(
            "The chart changed. Refresh and review your change again.".into(),
        ));
    }
    Ok(())
}

pub fn create(
    c: &Connection,
    fanout: &impl ChartPublisher,
    user: &User,
    new: NewChart,
) -> Change<Chart> {
    let symbol = check_symbol(&new.symbol).map_err(Refused::Bad)?;
    let timeframe =
        check_timeframe(new.timeframe.as_deref().unwrap_or("H1")).map_err(Refused::Bad)?;
    let visibility = new.visibility.unwrap_or(Visibility::Followers);
    may_set(c, user, visibility)?;
    if count_charts(c, user.id)? >= MAX_CHARTS_PER_USER {
        return Err(Refused::Bad(format!(
            "at most {MAX_CHARTS_PER_USER} charts each"
        )));
    }
    let id = create_chart(c, user, &symbol, &timeframe, visibility, new.live)?;
    let ch = chart(c, &user.tenant_id, id)?.ok_or(Refused::NotFound)?;
    send(fanout, &audience(c, &ch)?, settings(&ch));
    Ok(ch)
}

pub fn update(
    c: &Connection,
    fanout: &impl ChartPublisher,
    user: &User,
    id: i64,
    patch: ChartPatch,
) -> Change<Chart> {
    let before = owned(c, user, id)?;
    let timeframe = match &patch.timeframe {
        Some(tf) => check_timeframe(tf).map_err(Refused::Bad)?,
        None => before.timeframe.clone(),
    };
    let visibility = patch.visibility.unwrap_or(before.visibility);
    may_set(c, user, visibility)?;
    let (saw, heard) = (viewers(c, &before)?, audience(c, &before)?);
    update_chart(
        c,
        id,
        &timeframe,
        visibility,
        patch.live.unwrap_or(before.live),
    )?;
    bump(c, id)?;
    let after = chart(c, &user.tenant_id, id)?.ok_or(Refused::NotFound)?;
    let sees = viewers(c, &after)?;
    let lost: HashSet<i64> = saw.difference(&sees).copied().collect();
    // Those who heard of it and still may see it hear of the change too (a
    // chart that stops streaming says so once).
    let mut told = audience(c, &after)?;
    told.extend(heard.iter().filter(|u| sees.contains(u)));
    send(fanout, &told, settings(&after));
    send(fanout, &lost, gone(&after));
    Ok(after)
}

pub fn remove(c: &Connection, fanout: &impl ChartPublisher, user: &User, id: i64) -> Change<()> {
    let ch = owned(c, user, id)?;
    let mut told = viewers(c, &ch)?;
    told.insert(ch.owner.id);
    delete_chart(c, id)?;
    send(fanout, &told, gone(&ch));
    Ok(())
}

pub fn put(
    c: &Connection,
    fanout: &impl ChartPublisher,
    user: &User,
    id: i64,
    drawing_id: &str,
    d: DrawingIn,
) -> Change<(Drawing, i64)> {
    check_drawing_id(drawing_id).map_err(Refused::Bad)?;
    let ch = owned(c, user, id)?;
    let d = d.check().map_err(Refused::Bad)?;
    if drawing(c, id, drawing_id)?.is_none() && count_drawings(c, id)? >= MAX_DRAWINGS_PER_CHART {
        return Err(Refused::Bad(format!(
            "a chart holds at most {MAX_DRAWINGS_PER_CHART} drawings"
        )));
    }
    put_drawing(c, id, drawing_id, &d)?;
    let version = bump(c, id)?;
    let saved = drawing(c, id, drawing_id)?.ok_or(Refused::NotFound)?;
    send(
        fanout,
        &audience(c, &ch)?,
        json!({"type": frame::MARKUP, "chart_id": id, "version": version, "drawing": saved}),
    );
    Ok((saved, version))
}

pub fn erase(
    c: &Connection,
    fanout: &impl ChartPublisher,
    user: &User,
    id: i64,
    drawing_id: &str,
) -> Change<i64> {
    let ch = owned(c, user, id)?;
    if c.execute(
        q(
            "DELETE FROM markup WHERE chart_id = ?1 AND id = ?2",
            "DELETE markup WHERE chart_id = $p1 AND ident = $p2 RETURN BEFORE",
        ),
        params![id, drawing_id],
    )? == 0
    {
        return Err(Refused::NotFound);
    }
    let version = bump(c, id)?;
    send(
        fanout,
        &audience(c, &ch)?,
        json!({"type": frame::MARKUP_DELETED, "chart_id": id, "version": version, "drawing_id": drawing_id}),
    );
    Ok(version)
}

/// Mirror a chart onto the caller's own, or stop. Mirroring needs the brand
/// to allow copying and the chart to be one the caller can see.
pub fn copy(c: &Connection, user: &User, id: i64, on: bool) -> Change<Chart> {
    let ch = chart(c, &user.tenant_id, id)?.ok_or(Refused::NotFound)?;
    if !on {
        set_copying(c, user.id, id, false)?;
        return Ok(ch);
    }
    if !can_see(c, user, &ch)? {
        return Err(Refused::NotFound);
    }
    if ch.owner.id == user.id {
        return Err(Refused::Bad("that chart is already yours".into()));
    }
    let switches = store::tenant(c, &user.tenant_id)?
        .map(|t| t.switches)
        .unwrap_or_default();
    if !switches.copy_markup {
        return Err(Refused::Forbidden(
            "your brand does not allow copying markup".into(),
        ));
    }
    set_copying(c, user.id, id, true)?;
    Ok(ch)
}

/// Stop following; the charts that were visible only through the follow go.
pub fn stop_following(c: &Connection, fanout: &Fanout, user: &User, provider: i64) -> Change<()> {
    let theirs = |c: &Connection| -> Result<Vec<Chart>> {
        let mut st = c.prepare(q(
            format!("{CHART_SELECT} WHERE ch.tenant_id = ?1 AND ch.owner_id = ?2"),
            format!("{CHART_SELECT_S} WHERE tenant_id = $p1 AND owner_id = $p2"),
        ))?;
        let rows = st.query_map(params![user.tenant_id, provider], chart_row)?;
        rows.collect()
    };
    let mut before = Vec::new();
    for ch in theirs(c)? {
        if can_see(c, user, &ch)? {
            before.push(ch);
        }
    }
    unfollow(c, user.id, provider)?;
    let me: HashSet<i64> = [user.id].into();
    for ch in before {
        if !can_see(c, user, &ch)? {
            send(fanout, &me, gone(&ch));
        }
    }
    Ok(())
}

/// Stores one shared chart view snapshot under its slug, inside the owner's brand.
#[allow(clippy::too_many_arguments)]
pub fn save_shared_view(
    c: &Connection,
    slug: &str,
    tenant: &str,
    owner: i64,
    owner_name: &str,
    title: &str,
    view_json: &str,
    now_ms: i64,
) -> crate::storage::Result<()> {
    c.execute(
        q(
            "INSERT INTO shared_chart_views (slug, tenant_id, owner_user_id, owner_name, title, view_json, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            "CREATE shared_chart_views SET
                slug = $p1, tenant_id = $p2, owner_user_id = $p3, owner_name = $p4,
                title = $p5, view_json = $p6, created_ms = $p7",
        ),
        params![slug, tenant, owner, owner_name, title, view_json, now_ms],
    )?;
    Ok(())
}

/// One shared chart view, only inside the brand it was shared in.
pub fn shared_view(
    c: &Connection,
    slug: &str,
    tenant: &str,
) -> crate::storage::Result<Option<Value>> {
    c.query_row(
        q(
            "SELECT slug, owner_name, title, view_json, created_ms FROM shared_chart_views WHERE slug = ?1 AND tenant_id = ?2",
            "SELECT VALUE [slug, owner_name, title, view_json, created_ms] FROM shared_chart_views WHERE slug = $p1 AND tenant_id = $p2 LIMIT 1",
        ),
        params![slug, tenant],
        |r| {
            let raw: String = r.get(3)?;
            let view: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
            Ok(json!({
                "slug": r.get::<_, String>(0)?,
                "owner_name": r.get::<_, String>(1)?,
                "title": r.get::<_, String>(2)?,
                "view": view,
                "created_ms": r.get::<_, i64>(4)?,
            }))
        },
    )
    .optional()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabling_brand_copying_hides_existing_copy_subscriptions() {
        // On the hub's own schema, so it runs on every backend.
        let c = crate::db::open_in_memory().unwrap();
        let copy_on = Switches {
            copy_markup: true,
            ..Switches::default()
        };
        for t in ["tmt", "other"] {
            store::create_tenant(&c, t, t, "#112233").unwrap();
            store::set_switches(&c, t, &copy_on).unwrap();
        }
        let user = |t: &str| {
            store::user_by_id(
                &c,
                store::create_user(&c, t, &format!("m@{t}.test"), "M", "x", "customer").unwrap(),
            )
            .unwrap()
            .unwrap()
        };
        let (me, them) = (user("tmt"), user("other"));
        let mine = create_chart(&c, &me, "XAUUSD", "H1", Visibility::Brand, false).unwrap();
        let theirs = create_chart(&c, &them, "XAUUSD", "H1", Visibility::Brand, false).unwrap();
        set_copying(&c, me.id, mine, true).unwrap();
        set_copying(&c, me.id, theirs, true).unwrap();
        assert!(copying(&c, me.id, mine).unwrap());
        assert!(
            !copying(&c, me.id, theirs).unwrap(),
            "a copy of another brand's chart never counts"
        );
        store::set_switches(&c, "tmt", &Switches::default()).unwrap();
        assert!(!copying(&c, me.id, mine).unwrap());
        let saved: i64 = c
            .query_row(
                q(
                    "SELECT COUNT(*) FROM chart_copies WHERE chart_id = ?1",
                    "RETURN count(SELECT VALUE id FROM chart_copies WHERE chart_id = $p1)",
                ),
                [mine],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(saved, 1);
    }

    fn line(points: Vec<[f64; 2]>) -> DrawingIn {
        DrawingIn {
            shape: "hline".into(),
            points,
            text: String::new(),
            colour: None,
            width: None,
            alert: false,
            timeframe: String::new(),
        }
    }

    #[test]
    fn app_shapes_map_to_the_surreal_kinds() {
        assert_eq!(Shape::Hline.kind(false), "level");
        assert_eq!(Shape::Hray.kind(true), "alert");
        assert_eq!(Shape::TrendLine.kind(true), "trend");
        assert_eq!(Shape::Rect.kind(false), "zone");
        assert_eq!(Shape::Text.kind(false), "label");
        assert_eq!(Shape::parse("trend_line"), Some(Shape::TrendLine));
        for unshared in ["fib", "fib_ext", "channel", "arrow", "ellipse", "vline", ""] {
            assert_eq!(Shape::parse(unshared), None, "{unshared}");
        }
    }

    #[test]
    fn numbers_must_be_sane() {
        let t = 1_790_000_000.0;
        assert!(line(vec![[t, 4390.5]]).check().is_ok());
        for bad in [
            vec![[t, f64::NAN]],
            vec![[t, f64::INFINITY]],
            vec![[t, 0.0]],
            vec![[t, -1.0]],
            vec![[t, 2e9]],
            vec![[1.0, 4390.0]],
            vec![[t * 10.0, 4390.0]],
            vec![[t, 4390.0], [t, 4391.0]],
            vec![],
        ] {
            assert!(line(bad.clone()).check().is_err(), "{bad:?}");
        }
        let mut wide = line(vec![[t, 4390.0]]);
        wide.width = Some(50.0);
        assert!(wide.check().is_err());
        let mut alerting_box = line(vec![[t, 4390.0], [t + 60.0, 4380.0]]);
        alerting_box.shape = "rect".into();
        alerting_box.alert = true;
        assert!(alerting_box.check().is_err());
    }

    #[test]
    fn text_is_bounded_and_plain() {
        assert!(check_text("Supply zone — watch", 200).is_ok());
        assert!(check_text(&"x".repeat(201), 200).is_err());
        assert!(check_text("two\nlines", 200).is_err());
        assert!(check_text("bell\u{7}", 200).is_err());
        assert!(check_text("abc\u{202E}fed", 200).is_err());
        assert!(check_drawing_id("0b9f7c1e-2d3a-4c5b-9e8f-1a2b3c4d5e6f").is_ok());
        assert!(check_drawing_id("../x").is_err());
        assert!(check_drawing_id(&"a".repeat(65)).is_err());
        assert_eq!(check_symbol(" xauusd "), Ok("XAUUSD".into()));
        assert!(check_symbol("XAU USD").is_err());
        assert!(check_timeframe("W1").is_err());
    }
}
