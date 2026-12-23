//! The rulebook: the owner's rules as data. A rule is one general shape (when it
//! applies, what is measured, the limit, what happens), so there is no fixed
//! list of eleven fields. The owner's own sentence is kept only as a note; what
//! the app shows comes from `describe`, which reads the data and nothing else.
//!
//! Timing: a rule can be changed or removed at once during its first 24 hours.
//! After that, ANY change (tightening too) waits 24 hours, can be called off
//! meanwhile, and the old version stays in force until it is due.
//!
//! Everything here is pure: no clock, no I/O; `now` is unix milliseconds.
use serde::{Deserialize, Serialize};

/// A rule younger than this is free to change or remove.
pub const SETTLE_MS: i64 = 24 * 3600 * 1000;
/// How long a change to an older rule waits.
pub const WAIT_MS: i64 = 24 * 3600 * 1000;

/// The moment a rule is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Entry,
    StopChange,
    Holding,
}

/// Whose trades a rule covers: Own = placed by hand, Auto = signals and strategies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    Own,
    Auto,
    #[default]
    All,
}

/// Local minutes of the day, `from_min` to `to_min` (may wrap past midnight).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hours {
    pub from_min: u32,
    pub to_min: u32,
    #[serde(default)]
    pub utc_offset_min: i32,
    #[serde(default)]
    pub zone: Zone,
}

/// The clock the hours are read on. Fixed uses `utc_offset_min`; London and New York follow daylight saving.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    #[default]
    Fixed,
    London,
    NewYork,
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The year of a day count (days since 1970-01-01).
fn year_from_days(z: i64) -> i64 {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    yoe + era * 400 + if m <= 2 { 1 } else { 0 }
}

/// Day count of the n-th (1-based) Sunday of a month.
fn nth_sunday(y: i64, m: i64, n: i64) -> i64 {
    let first = days_from_civil(y, m, 1);
    // 1 Jan 1970 was a Thursday, so a day count d is a Sunday when (d + 4) % 7 == 0.
    let to_sunday = (7 - (first + 4).rem_euclid(7)).rem_euclid(7);
    first + to_sunday + 7 * (n - 1)
}

/// Day count of the last Sunday of a month.
fn last_sunday(y: i64, m: i64) -> i64 {
    let last = days_from_civil(y, m, 31).min(
        days_from_civil(
            if m == 12 { y + 1 } else { y },
            if m == 12 { 1 } else { m + 1 },
            1,
        ) - 1,
    );
    last - (last + 4).rem_euclid(7)
}

/// The UTC offset in minutes of a zone at a UTC moment. `day_utc` 0 means the date is unknown: the fixed offset.
pub fn zone_offset_min(zone: Zone, fixed: i32, day_utc: i64, minute_of_day_utc: u32) -> i32 {
    if day_utc == 0 {
        return fixed;
    }
    let at = day_utc * 1440 + minute_of_day_utc as i64;
    let y = year_from_days(day_utc);
    match zone {
        Zone::Fixed => fixed,
        Zone::London => {
            let start = last_sunday(y, 3) * 1440 + 60;
            let end = last_sunday(y, 10) * 1440 + 60;
            if at >= start && at < end { 60 } else { 0 }
        }
        Zone::NewYork => {
            let start = nth_sunday(y, 3, 2) * 1440 + 7 * 60;
            let end = nth_sunday(y, 11, 1) * 1440 + 6 * 60;
            if at >= start && at < end { -240 } else { -300 }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct When {
    pub event: Event,
    #[serde(default)]
    pub who: Who,
    /// Empty = every market; matched by prefix, case-insensitive.
    #[serde(default)]
    pub symbols: Vec<String>,
    /// 1 = Monday .. 7 = Sunday; empty = every day.
    #[serde(default)]
    pub days: Vec<u8>,
    #[serde(default)]
    pub hours: Option<Hours>,
}

/// How the measured value is compared with `Limit::value`. A rule is BROKEN when
/// the measured value is over a `Max`, under a `Min`, or equal to an `Is`.
/// Each metric has exactly one op (`Metric::op`), so a sentence is never read
/// two ways. Notes on the odd ones, for the checker (T2):
/// - 0/1 metrics use `Is`: "Is 1" is broken when the thing happens. `HasStop`
///   is the one that can also be "Is 0": broken when the trade has no stop.
/// - `WithTrend` is `Is` with value 1, 4 or 24 (the chart, in hours): broken
///   when the trade is against that chart's trend.
/// - Counts that include the trade being placed (open trades, trades today,
///   per market too) are over their `Max` at max + 1: "at most 2" refuses the third.
/// - Counts of past closes (`LossesDay`, `LossStreak`, `WinStreak`) are reached
///   at their `Max`: "after 2 losses in a row" acts when the count is 2.
/// - `DayPnlPct`/`WeekPnlPct` are `Min` of a negative number: a 3% daily loss
///   limit is `Min -3`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Max,
    Min,
    Is,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Window {
    Trade,
    Day,
    Week,
    Peak,
    Now,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    RiskPct,
    OpenRiskPct,
    Lots,
    OpenTrades,
    OpenTradesSymbol,
    TradesDay,
    TradesDaySymbol,
    LossesDay,
    LossStreak,
    WinStreak,
    DayPnlPct,
    WeekPnlPct,
    DrawdownPct,
    MinutesSinceLoss,
    MinutesSinceLossSymbol,
    RewardRisk,
    HasStop,
    SpreadPips,
    MinutesToNews,
    MinutesToAllNews,
    SessionOpenWait,
    WithTrend,
    AddToLoser,
    OutsideHours,
    StopFurther,
    StopRemoved,
    HoldingOvernight,
    HoldingWeekend,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub metric: Metric,
    pub op: Op,
    pub value: f64,
    #[serde(default)]
    pub window: Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Refuse,
    StopForDay,
    PauseMinutes(u32),
    CloseTrades,
}

/// One later link of a chained rule: armed only once the link above it has fired,
/// and every link starts over at the next trading day (the UTC day, like `LossesDay`).
/// `after` is the trigger: `LossesDay` n = n more losing closes since the link above
/// fired; `DayPnlPct` v = the day is down to v% (negative). No trigger = it happens
/// together with the link above.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChainStep {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Limit>,
    /// The owner said "the same day" (wording only: every chain starts over each day).
    #[serde(default)]
    pub same_day: bool,
    pub action: Action,
}

/// Most links a chain may have, the first one included.
pub const MAX_LINKS: usize = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// "r" + 6 hex, made by `add`; may be empty when a rule is first sent.
    #[serde(default)]
    pub id: String,
    /// The owner's own words, display only, at most 200 characters.
    #[serde(default)]
    pub note: String,
    pub when: When,
    pub limit: Limit,
    pub action: Action,
    /// When this version came into force.
    #[serde(default)]
    pub since_ms: i64,
    /// Later links of a chain, in order (empty for a plain rule). Engines that do
    /// not know chains skip this field and keep the first link.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub then: Vec<ChainStep>,
}

/// A request that waits: `to: None` removes the rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub id: String,
    pub to: Option<Rule>,
    pub requested_ms: i64,
    pub effective_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub rules: Vec<Rule>,
    pub pending: Vec<Change>,
}

impl Default for Window {
    fn default() -> Self {
        Window::Now
    }
}

impl Metric {
    /// The moment this metric is measured.
    pub fn event(self) -> Event {
        use Metric::*;
        match self {
            StopFurther | StopRemoved => Event::StopChange,
            HoldingOvernight | HoldingWeekend => Event::Holding,
            _ => Event::Entry,
        }
    }
    /// The one op this metric is checked with (see `Op`).
    pub fn op(self) -> Op {
        use Metric::*;
        match self {
            RiskPct | OpenRiskPct | Lots | OpenTrades | OpenTradesSymbol | TradesDay
            | TradesDaySymbol | LossesDay | LossStreak | WinStreak | DrawdownPct | SpreadPips => {
                Op::Max
            }
            DayPnlPct
            | WeekPnlPct
            | MinutesSinceLoss
            | MinutesSinceLossSymbol
            | RewardRisk
            | MinutesToNews
            | MinutesToAllNews
            | SessionOpenWait => Op::Min,
            _ => Op::Is,
        }
    }
    /// Smallest and largest value a rule may carry.
    pub fn range(self) -> (f64, f64) {
        use Metric::*;
        match self {
            RiskPct => (0.0, 20.0),
            OpenRiskPct | DrawdownPct => (0.0, 100.0),
            DayPnlPct | WeekPnlPct => (-100.0, 100.0),
            Lots => (0.0, 100.0),
            OpenTrades | OpenTradesSymbol | TradesDay | TradesDaySymbol | LossesDay
            | LossStreak | WinStreak => (0.0, 100.0),
            MinutesSinceLoss | MinutesSinceLossSymbol | MinutesToNews | MinutesToAllNews => {
                (0.0, 1440.0)
            }
            SessionOpenWait => (1.0, 180.0),
            RewardRisk => (0.0, 10.0),
            SpreadPips => (0.0, 1000.0),
            WithTrend => (1.0, 24.0),
            _ => (0.0, 1.0),
        }
    }
    pub fn unit(self) -> &'static str {
        use Metric::*;
        match self {
            RiskPct | OpenRiskPct | DayPnlPct | WeekPnlPct | DrawdownPct => "%",
            Lots => "lots",
            OpenTrades | OpenTradesSymbol | TradesDay | TradesDaySymbol | LossesDay
            | LossStreak | WinStreak => "count",
            MinutesSinceLoss
            | MinutesSinceLossSymbol
            | MinutesToNews
            | MinutesToAllNews
            | SessionOpenWait => "min",
            RewardRisk => "ratio",
            SpreadPips => "pips",
            WithTrend => "hours",
            _ => "0/1",
        }
    }
    fn is_flag(self) -> bool {
        self.range() == (0.0, 1.0)
    }
}

impl Rule {
    pub fn validate(&self) -> Result<(), String> {
        if self.note.chars().count() > 200 {
            return Err("The note is too long: 200 characters at most.".into());
        }
        if self.when.symbols.len() > 10 {
            return Err("A rule can name at most 10 markets.".into());
        }
        if self.when.symbols.iter().any(|s| s.trim().is_empty()) {
            return Err("A market name is empty.".into());
        }
        if self.when.days.iter().any(|d| !(1..=7).contains(d)) {
            return Err("Days run from 1 (Monday) to 7 (Sunday).".into());
        }
        if let Some(h) = self.when.hours {
            if h.from_min >= 1440 || h.to_min >= 1440 {
                return Err("Hours must be within the day, 00:00 to 23:59.".into());
            }
            if h.from_min == h.to_min {
                return Err("The hours must start and end at different times.".into());
            }
            if !(-1440..=1440).contains(&h.utc_offset_min) {
                return Err("The time zone is out of range.".into());
            }
        }
        let l = &self.limit;
        if !l.value.is_finite() {
            return Err("The value must be a number.".into());
        }
        if l.metric.event() != self.when.event {
            return Err("That measure cannot be used at this moment of a trade.".into());
        }
        if l.op != l.metric.op() {
            return Err("That measure is not compared that way.".into());
        }
        let (lo, hi) = l.metric.range();
        if !(lo..=hi).contains(&l.value) {
            return Err(format!(
                "The value must be between {} and {} ({}).",
                num(lo),
                num(hi),
                l.metric.unit()
            ));
        }
        if l.metric == Metric::WithTrend && ![1.0, 4.0, 24.0].contains(&l.value) {
            return Err("The trend chart must be 1, 4 or 24 hours.".into());
        }
        if l.metric.is_flag() {
            if l.value != 0.0 && l.value != 1.0 {
                return Err("This value must be 0 or 1.".into());
            }
            if l.metric != Metric::HasStop && l.value != 1.0 {
                return Err("This value must be 1.".into());
            }
        }
        if self.action == Action::CloseTrades && self.when.event != Event::Holding {
            return Err("Closing trades only works on rules about trades being held.".into());
        }
        if let Action::PauseMinutes(m) = self.action {
            if !(1..=1440).contains(&m) {
                return Err("A pause is 1 to 1,440 minutes.".into());
            }
        }
        self.validate_chain()
    }

    /// The later links: each one must be able to happen after the link above it.
    fn validate_chain(&self) -> Result<(), String> {
        use Metric::*;
        if self.then.is_empty() {
            return Ok(());
        }
        if self.then.len() + 1 > MAX_LINKS {
            return Err(format!("A rule can have at most {MAX_LINKS} steps."));
        }
        if !matches!(
            self.limit.metric,
            LossesDay | LossStreak | DayPnlPct | WeekPnlPct | DrawdownPct
        ) {
            return Err(
                "Only a rule about losses or the day's result can have steps after it.".into(),
            );
        }
        // The lowest day result seen so far in the chain: a later "day is down" must be lower still.
        let mut lowest_day = if self.limit.metric == DayPnlPct {
            Some(self.limit.value)
        } else {
            None
        };
        let mut above = self.action;
        for (i, s) in self.then.iter().enumerate() {
            let n = i + 2;
            match above {
                Action::CloseTrades => {
                    return Err(format!(
                        "Step {n} can never happen: nothing comes after closing all trades."
                    ));
                }
                Action::StopForDay if s.action != Action::CloseTrades => {
                    return Err(format!(
                        "Step {n} can never happen: trading has already stopped for the day. Only closing trades can come after that."
                    ));
                }
                _ => {}
            }
            match s.action {
                Action::Refuse => {
                    return Err(format!(
                        "Step {n} needs an action: pause, stop for the day, or close all trades."
                    ));
                }
                Action::PauseMinutes(m) if !(1..=1440).contains(&m) => {
                    return Err("A pause is 1 to 1,440 minutes.".into());
                }
                _ => {}
            }
            match &s.after {
                None if s.action != Action::CloseTrades => {
                    return Err(format!(
                        "Step {n} needs something to happen first, such as 1 more loss."
                    ));
                }
                None => {}
                Some(l) => {
                    if !l.value.is_finite() {
                        return Err("The value must be a number.".into());
                    }
                    if l.op != l.metric.op() {
                        return Err("That measure is not compared that way.".into());
                    }
                    match l.metric {
                        LossesDay => {
                            if l.value.fract() != 0.0 || !(1.0..=10.0).contains(&l.value) {
                                return Err(format!(
                                    "Step {n}: more losses must be a whole number from 1 to 10."
                                ));
                            }
                        }
                        DayPnlPct => {
                            if !(l.value < 0.0 && l.value >= -100.0) {
                                return Err(format!(
                                    "Step {n}: the day's loss must be between 0% and 100%."
                                ));
                            }
                            if let Some(low) = lowest_day {
                                if l.value + EPS >= low {
                                    return Err(format!(
                                        "Step {n} can never happen after the step above: the day must be down more than {}% for it.",
                                        num(-low)
                                    ));
                                }
                            }
                            lowest_day = Some(l.value);
                        }
                        _ => {
                            return Err(format!(
                                "Step {n} can only follow more losses or the day's loss."
                            ));
                        }
                    }
                }
            }
            above = s.action;
        }
        Ok(())
    }
}

fn make_id(now: i64, n: usize) -> String {
    let mut h = (now as u64) ^ (n as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^= h >> 33;
    format!("r{:06x}", h & 0xff_ffff)
}

fn young(r: &Rule, now: i64) -> bool {
    now - r.since_ms < SETTLE_MS
}

/// [book] with a new rule in force at once.
pub fn add(mut book: Book, mut rule: Rule, now: i64) -> Result<Book, String> {
    rule.validate()?;
    if rule.id.is_empty() {
        let mut k = book.rules.len();
        while book.rules.iter().any(|r| r.id == make_id(now, k)) {
            k += 1;
        }
        rule.id = make_id(now, k);
    } else if book.rules.iter().any(|r| r.id == rule.id) {
        return Err("There is already a rule with that id.".into());
    }
    rule.since_ms = now;
    book.rules.push(rule);
    Ok(book)
}

fn position(book: &Book, id: &str) -> Result<usize, String> {
    book.rules
        .iter()
        .position(|r| r.id == id)
        .ok_or_else(|| "There is no rule with that id.".to_string())
}

/// [book] after the owner asks to replace rule [id] with [to]: at once while the
/// rule is young (keeping its original `since_ms`), else held for `WAIT_MS`.
pub fn change(mut book: Book, id: &str, mut to: Rule, now: i64) -> Result<Book, String> {
    let i = position(&book, id)?;
    to.id = id.to_string();
    to.validate()?;
    book.pending.retain(|c| c.id != id);
    if young(&book.rules[i], now) {
        to.since_ms = book.rules[i].since_ms;
        book.rules[i] = to;
    } else {
        book.pending.push(Change {
            id: id.to_string(),
            to: Some(to),
            requested_ms: now,
            effective_ms: now + WAIT_MS,
        });
    }
    Ok(book)
}

/// [book] after the owner asks to remove rule [id]: same age rule as `change`.
pub fn remove(mut book: Book, id: &str, now: i64) -> Result<Book, String> {
    let i = position(&book, id)?;
    book.pending.retain(|c| c.id != id);
    if young(&book.rules[i], now) {
        book.rules.remove(i);
    } else {
        book.pending.push(Change {
            id: id.to_string(),
            to: None,
            requested_ms: now,
            effective_ms: now + WAIT_MS,
        });
    }
    Ok(book)
}

/// [book] with a rule the owner already set on another of their devices, in force at once
/// and as old as it is there: moving a rule across never gives it a second free day.
pub fn adopt(book: Book, rule: Rule, now: i64) -> Result<Book, String> {
    let since = rule.since_ms;
    let mut book = add(book, rule, now)?;
    if since > 0
        && let Some(added) = book.rules.last_mut()
    {
        added.since_ms = since.min(now);
    }
    Ok(book)
}

/// [book] with a change that is already waiting on another of the owner's devices: the wait
/// goes on from when it was asked for there, and never ends sooner than `WAIT_MS` after that
/// or after the rule itself began. The same change already waiting here keeps the earlier end.
pub fn adopt_change(mut book: Book, change: Change, now: i64) -> Result<Book, String> {
    let i = position(&book, &change.id)?;
    if change.requested_ms <= 0 || change.requested_ms > now {
        return Err("That change does not say when it was asked for.".into());
    }
    let since = book.rules[i].since_ms;
    let to = match change.to {
        Some(mut to) => {
            to.id = change.id.clone();
            to.since_ms = since;
            to.validate()?;
            Some(to)
        }
        None => None,
    };
    let requested_ms = change.requested_ms.max(since);
    let mut taken = Change {
        id: change.id,
        to,
        requested_ms,
        effective_ms: change.effective_ms.max(requested_ms + WAIT_MS),
    };
    if let Some(at) = book.pending.iter().position(|c| c.id == taken.id) {
        let have = book.pending.remove(at);
        let same = match (&have.to, &taken.to) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                let mut a = a.clone();
                a.since_ms = b.since_ms;
                a == *b
            }
            _ => false,
        };
        if same && have.effective_ms < taken.effective_ms {
            taken = have;
        }
    }
    book.pending.push(taken);
    Ok(book)
}

/// [book] with the waiting change for [id] called off.
pub fn cancel(mut book: Book, id: &str) -> Book {
    book.pending.retain(|c| c.id != id);
    book
}

/// [book] with every change that is due applied, and the ids that changed.
pub fn settle(mut book: Book, now: i64) -> (Book, Vec<String>) {
    let (due, later): (Vec<Change>, Vec<Change>) =
        book.pending.drain(..).partition(|c| c.effective_ms <= now);
    book.pending = later;
    let mut done = Vec::new();
    for c in due {
        let Some(i) = book.rules.iter().position(|r| r.id == c.id) else {
            continue;
        };
        match c.to {
            Some(mut r) => {
                r.since_ms = c.effective_ms;
                book.rules[i] = r;
            }
            None => {
                book.rules.remove(i);
            }
        }
        done.push(c.id);
    }
    (book, done)
}

/// A number without trailing zeros: 1 not 1.00, 0.5 not 0.50.
pub(crate) fn num(v: f64) -> String {
    if v.fract() == 0.0 {
        return format!("{}", v as i64);
    }
    let s = format!("{:.2}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn plural(v: f64, one: &str, many: &str) -> String {
    format!("{} {}", num(v), if v == 1.0 { one } else { many })
}

fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

fn market(s: &str) -> String {
    match s.to_ascii_uppercase().as_str() {
        "XAUUSD" | "GOLD" => "gold".into(),
        "BTCUSD" => "bitcoin".into(),
        "NAS100" => "Nasdaq".into(),
        "GER40" => "DAX".into(),
        "SP500" => "S&P 500".into(),
        _ => s.to_string(),
    }
}

fn clock(m: u32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

fn days_text(days: &[u8]) -> String {
    const NAMES: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let mut d: Vec<u8> = days.to_vec();
    d.sort_unstable();
    d.dedup();
    if d.is_empty() || d.len() == 7 {
        return String::new();
    }
    if d.len() >= 3 && d.windows(2).all(|w| w[1] == w[0] + 1) {
        return format!(
            "{} to {}",
            NAMES[d[0] as usize - 1],
            NAMES[d[d.len() - 1] as usize - 1]
        );
    }
    join_and(
        &d.iter()
            .map(|&x| NAMES[x as usize - 1].to_string())
            .collect::<Vec<_>>(),
    )
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// What a rule does when broken, as the start of a sentence.
fn lead(a: Action) -> String {
    match a {
        Action::Refuse => "No new trades".into(),
        Action::StopForDay => "Stop all trading for the day".into(),
        Action::PauseMinutes(m) => format!("Pause trading for {m} min"),
        Action::CloseTrades => "Close all trades".into(),
    }
}

/// One fixed English sentence for a rule, from its data only (never the note).
/// A chain reads its first link, then ". Then, 1 more loss today: stop all trading
/// for the day" and so on for each later link.
pub fn describe(rule: &Rule) -> String {
    let mut out = describe_first(rule);
    for s in &rule.then {
        out.push_str(". Then");
        match step_trigger(s) {
            Some(t) => {
                out.push_str(", ");
                out.push_str(&t);
            }
            None => {}
        }
        out.push_str(": ");
        out.push_str(&lower_first(&lead(s.action)));
    }
    out
}

/// Each link of a rule as its own line, for the numbered read-back: the first link's
/// sentence, then "1 more loss today: stop all trading for the day" and so on.
pub fn describe_links(rule: &Rule) -> Vec<String> {
    let mut out = vec![describe_first(rule)];
    for s in &rule.then {
        out.push(match step_trigger(s) {
            Some(t) => format!("{}: {}", upper_first(&t), lower_first(&lead(s.action))),
            None => format!("Straight after: {}", lower_first(&lead(s.action))),
        });
    }
    out
}

/// What sets a later link off, as words ("1 more loss today"); None when it follows at once.
fn step_trigger(s: &ChainStep) -> Option<String> {
    let l = s.after.as_ref()?;
    Some(match l.metric {
        Metric::DayPnlPct => format!("once the day is down {}%", num(-l.value)),
        _ => format!(
            "{} more {}{}",
            num(l.value),
            if l.value == 1.0 { "loss" } else { "losses" },
            if s.same_day { " today" } else { "" }
        ),
    })
}

fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The message when link [i] (1-based, i >= 2) of a chain fires.
pub(crate) fn step_message(rule: &Rule, i: usize) -> String {
    let s = &rule.then[i - 2];
    let what = step_trigger(s)
        .map(|t| upper_first(&t))
        .unwrap_or_else(|| "Straight after".into());
    format!(
        "non-negotiable: {what}, step {i} of {} of your rule.{}",
        rule.then.len() + 1,
        outcome(s.action)
    )
}

/// The sentence for a rule's first link alone.
fn describe_first(rule: &Rule) -> String {
    use Metric::*;
    let l = &rule.limit;
    let v = l.value;
    let hours = rule.when.hours;
    let body = match l.metric {
        RiskPct => format!("No trade risks more than {}% of the account", num(v)),
        OpenRiskPct => format!(
            "All open trades together risk no more than {}% of the account",
            num(v)
        ),
        Lots => format!("No trade is larger than {} lots", num(v)),
        OpenTrades => format!("At most {} open at once", plural(v, "trade", "trades")),
        OpenTradesSymbol => format!(
            "At most {} open on one market",
            plural(v, "trade", "trades")
        ),
        TradesDay => format!("At most {} a day", plural(v, "trade", "trades")),
        TradesDaySymbol => format!(
            "At most {} a day on one market",
            plural(v, "trade", "trades")
        ),
        LossesDay => format!(
            "{} after {} in a day",
            lead(rule.action),
            plural(v, "loss", "losses")
        ),
        LossStreak => format!(
            "{} after {} in a row",
            lead(rule.action),
            plural(v, "loss", "losses")
        ),
        WinStreak => format!(
            "{} after {} in a row",
            lead(rule.action),
            plural(v, "win", "wins")
        ),
        DayPnlPct if v < 0.0 => format!("{} once the day is down {}%", lead(rule.action), num(-v)),
        DayPnlPct => format!("{} once the day is below {}%", lead(rule.action), num(v)),
        WeekPnlPct if v < 0.0 => {
            format!("{} once the week is down {}%", lead(rule.action), num(-v))
        }
        WeekPnlPct => format!("{} once the week is below {}%", lead(rule.action), num(v)),
        DrawdownPct => format!(
            "{} once the account is {}% below its peak",
            lead(rule.action),
            num(v)
        ),
        MinutesSinceLoss => format!(
            "Wait {} min after a losing trade before the next one",
            num(v)
        ),
        MinutesSinceLossSymbol => format!(
            "Wait {} min after a losing trade on a market before trading it again",
            num(v)
        ),
        RewardRisk => format!(
            "Every trade aims for at least {} times what it risks",
            num(v)
        ),
        HasStop if v == 0.0 => "Every trade carries a stop".into(),
        HasStop => "No trade carries a stop".into(),
        SpreadPips => format!("No entries while the spread is over {} pips", num(v)),
        MinutesToNews => format!("No entries within {} min of big news", num(v)),
        MinutesToAllNews => format!("No entries within {} min of any scheduled news", num(v)),
        SessionOpenWait => format!("Wait {} min after a session opens before entering", num(v)),
        WithTrend => format!(
            "Trades go with the {} trend",
            if v == 24.0 {
                "D1".to_string()
            } else {
                format!("H{}", num(v))
            }
        ),
        AddToLoser => "Never add to a losing trade".into(),
        OutsideHours => {
            let mut parts = vec![];
            let d = days_text(&rule.when.days);
            if !d.is_empty() {
                parts.push(d);
            }
            if let Some(h) = hours {
                parts.push(format!("{} to {}", clock(h.from_min), clock(h.to_min)));
            }
            if parts.is_empty() {
                "Trading is allowed at any time".into()
            } else {
                format!("{} only", parts.join(", "))
            }
        }
        StopFurther => "A stop is never moved further away".into(),
        StopRemoved => "A stop is never taken off".into(),
        HoldingOvernight => match hours {
            Some(h) => format!("No trade is held past {}", clock(h.to_min)),
            None => "No trade is held overnight".into(),
        },
        HoldingWeekend => match hours {
            Some(h) => format!("Trades are closed by {} on Friday", clock(h.to_min)),
            None => "Trades are closed before the weekend".into(),
        },
    };
    let mut scope = vec![];
    if !rule.when.symbols.is_empty() {
        scope.push(format!(
            "On {}",
            join_and(
                &rule
                    .when
                    .symbols
                    .iter()
                    .map(|s| market(s))
                    .collect::<Vec<_>>()
            )
        ));
    }
    let own_clock = matches!(l.metric, OutsideHours | HoldingOvernight | HoldingWeekend);
    if !own_clock {
        let d = days_text(&rule.when.days);
        if !d.is_empty() {
            scope.push(d);
        }
        if let Some(h) = hours {
            scope.push(format!("{} to {}", clock(h.from_min), clock(h.to_min)));
        }
    }
    if scope.is_empty() {
        return body;
    }
    // The two kinds that name their own days keep their capital letter.
    let body = if matches!(l.metric, OutsideHours) {
        body
    } else {
        lower_first(&body)
    };
    format!("{}: {}", scope.join(", "), body)
}

/// Today's fixed rules as general rules, all in force from [now].
pub fn from_legacy(old: &crate::legacy_rules::Rules, now: i64) -> Vec<Rule> {
    use crate::legacy_rules::TrendChart;
    let mut out: Vec<Rule> = vec![];
    let mut put =
        |event: Event, who: Who, metric: Metric, value: f64, window: Window, action: Action| {
            let id = make_id(now, out.len());
            out.push(Rule {
                id,
                note: String::new(),
                when: When {
                    event,
                    who,
                    symbols: vec![],
                    days: vec![],
                    hours: None,
                },
                limit: Limit {
                    metric,
                    op: metric.op(),
                    value,
                    window,
                },
                action,
                since_ms: now,
                then: vec![],
            });
        };
    use Event::{Entry, StopChange};
    if old.daily_loss_pct > 0.0 {
        put(
            Entry,
            Who::All,
            Metric::DayPnlPct,
            -old.daily_loss_pct,
            Window::Day,
            Action::StopForDay,
        );
    }
    if old.max_losses_in_a_row > 0 {
        put(
            Entry,
            Who::All,
            Metric::LossStreak,
            old.max_losses_in_a_row as f64,
            Window::Day,
            Action::StopForDay,
        );
    }
    if old.max_losses_per_day > 0 {
        put(
            Entry,
            Who::All,
            Metric::LossesDay,
            old.max_losses_per_day as f64,
            Window::Day,
            Action::StopForDay,
        );
    }
    if old.max_trades_per_day > 0 {
        put(
            Entry,
            Who::Own,
            Metric::TradesDay,
            old.max_trades_per_day as f64,
            Window::Day,
            Action::Refuse,
        );
    }
    if old.cooldown_after_loss_min > 0 {
        put(
            Entry,
            Who::Own,
            Metric::MinutesSinceLoss,
            old.cooldown_after_loss_min as f64,
            Window::Now,
            Action::Refuse,
        );
    }
    if old.require_stop {
        put(
            Entry,
            Who::Own,
            Metric::HasStop,
            0.0,
            Window::Trade,
            Action::Refuse,
        );
    }
    match old.with_trend {
        TrendChart::Off => {}
        c => put(
            Entry,
            Who::Own,
            Metric::WithTrend,
            match c {
                TrendChart::H1 => 1.0,
                TrendChart::H4 => 4.0,
                _ => 24.0,
            },
            Window::Now,
            Action::Refuse,
        ),
    }
    if old.max_risk_pct > 0.0 {
        put(
            Entry,
            Who::All,
            Metric::RiskPct,
            old.max_risk_pct,
            Window::Trade,
            Action::Refuse,
        );
    }
    if old.min_rr > 0.0 {
        put(
            Entry,
            Who::Own,
            Metric::RewardRisk,
            old.min_rr,
            Window::Trade,
            Action::Refuse,
        );
    }
    if old.max_open_trades > 0 {
        put(
            Entry,
            Who::All,
            Metric::OpenTrades,
            old.max_open_trades as f64,
            Window::Now,
            Action::Refuse,
        );
    }
    if old.keep_stop {
        put(
            StopChange,
            Who::All,
            Metric::StopFurther,
            1.0,
            Window::Trade,
            Action::Refuse,
        );
        put(
            StopChange,
            Who::All,
            Metric::StopRemoved,
            1.0,
            Window::Trade,
            Action::Refuse,
        );
    }
    out
}

/// Every number the metrics read, filled in by the engine just before a check.
/// `Default` is "nothing known, nothing happened" (weekday 0 = unknown).
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// The order or change was placed by hand (not a signal or strategy).
    pub own: bool,
    /// The market, as the broker names it ("XAUUSD.r").
    pub symbol: String,
    /// The order's direction (a buy), used by the trend check.
    pub buy: bool,
    /// The order's size in lots.
    pub lots: f64,
    /// Loss at the stop as % of equity; None without a stop.
    pub risk_pct: Option<f64>,
    /// All open risk plus this trade, % of equity.
    pub open_risk_pct: f64,
    /// Target distance over stop distance; None without both.
    pub reward_risk: Option<f64>,
    /// The order carries a stop.
    pub has_stop: bool,
    /// The spread now in pips; None when not known.
    pub spread_pips: Option<f64>,
    /// Trades open now, before this one.
    pub open_trades: u32,
    /// Trades open now on this market, before this one.
    pub open_trades_symbol: u32,
    /// A same-side trade on this market is losing.
    pub adding_to_loser: bool,
    /// Today's change in % (negative = down).
    pub day_pnl_pct: f64,
    /// This week's change in % (negative = down).
    pub week_pnl_pct: f64,
    /// Fall from the equity peak in % (positive = below the peak).
    pub drawdown_pct: f64,
    /// Entries by hand today, before this one.
    pub trades_day: u32,
    /// Entries by hand today on this market, before this one.
    pub trades_day_symbol: u32,
    /// Losing closes today.
    pub losses_day: u32,
    /// Losing closes in a row.
    pub loss_streak: u32,
    /// Winning closes in a row.
    pub win_streak: u32,
    /// Minutes since the last losing close; None when none yet.
    pub minutes_since_loss: Option<f64>,
    /// Minutes since the last losing close on this market; None when none yet.
    pub minutes_since_loss_symbol: Option<f64>,
    /// Absolute minutes to or since the nearest high-impact release for this market; None when none in the calendar.
    pub minutes_to_news: Option<f64>,
    /// Absolute minutes to or since ANY scheduled release (high, medium, or low) for this market.
    pub minutes_to_all_news: Option<f64>,
    /// H1 trend for this market: Some(true) up, None when it cannot be read.
    pub trend_h1: Option<bool>,
    /// H4 trend for this market: Some(true) up, None when it cannot be read.
    pub trend_h4: Option<bool>,
    /// D1 trend for this market: Some(true) up, None when it cannot be read.
    pub trend_d1: Option<bool>,
    /// 1 = Monday .. 7 = Sunday, in UTC; 0 = unknown.
    pub weekday: u8,
    /// Minutes since midnight UTC.
    pub minute_of_day_utc: u32,
    /// Days since 1970-01-01 in UTC; 0 = unknown (zones then use their fixed offset).
    pub day_utc: i64,
    /// The stop change moves the stop further from price.
    pub stop_further: bool,
    /// The stop change takes the stop off.
    pub stop_removed: bool,
}

/// A rule that is broken: which, what to tell the owner, and what happens.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Refusal {
    pub rule_id: String,
    pub message: String,
    pub action: Action,
}

const EPS: f64 = 1e-9;

fn flag(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

/// Upper-case, with the two market aliases folded into one name.
fn canon(s: &str) -> String {
    let u = s.trim().to_ascii_uppercase();
    for (from, to) in [("GOLD", "XAUUSD"), ("XBTUSD", "BTCUSD")] {
        if let Some(rest) = u.strip_prefix(from) {
            return format!("{to}{rest}");
        }
    }
    u
}

/// Whether a rule naming [symbols] (empty = every market) covers the market [symbol].
pub fn covers_symbol(symbols: &[String], symbol: &str) -> bool {
    let s = canon(symbol);
    symbols.is_empty() || symbols.iter().any(|p| s.starts_with(&canon(p)))
}

/// Local weekday (0 when unknown) and local minute of the day, for a UTC offset.
fn local(facts: &Facts, hours: Option<Hours>) -> (u8, u32) {
    let offset_min = hours.map_or(0, |h| {
        zone_offset_min(
            h.zone,
            h.utc_offset_min,
            facts.day_utc,
            facts.minute_of_day_utc,
        )
    });
    let total = facts.minute_of_day_utc as i64 + offset_min as i64;
    let shift = total.div_euclid(1440);
    let minute = total.rem_euclid(1440) as u32;
    let wd = if facts.weekday == 0 {
        0
    } else {
        ((facts.weekday as i64 - 1 + shift).rem_euclid(7) + 1) as u8
    };
    (wd, minute)
}

fn in_window(h: Hours, minute: u32) -> bool {
    if h.from_min <= h.to_min {
        minute >= h.from_min && minute < h.to_min
    } else {
        minute >= h.from_min || minute < h.to_min
    }
}

fn trend_for(facts: &Facts, chart_hours: f64) -> Option<bool> {
    if chart_hours == 1.0 {
        facts.trend_h1
    } else if chart_hours == 4.0 {
        facts.trend_h4
    } else {
        facts.trend_d1
    }
}

/// Whether [rule] is about this moment: its event, who placed the trade, the market,
/// and (except for the three metrics whose days and hours ARE the measurement) the
/// days and hours it is scoped to.
pub fn applies(rule: &Rule, event: Event, facts: &Facts) -> bool {
    let w = &rule.when;
    if w.event != event {
        return false;
    }
    match w.who {
        Who::Own if !facts.own => return false,
        Who::Auto if facts.own => return false,
        _ => {}
    }
    if !w.symbols.is_empty() {
        let s = canon(&facts.symbol);
        if !w.symbols.iter().any(|p| s.starts_with(&canon(p))) {
            return false;
        }
    }
    if !matches!(
        rule.limit.metric,
        Metric::OutsideHours | Metric::HoldingOvernight | Metric::HoldingWeekend
    ) {
        let (wd, minute) = local(facts, w.hours);
        if !w.days.is_empty() && !w.days.contains(&wd) {
            return false;
        }
        if let Some(h) = w.hours {
            if !in_window(h, minute) {
                return false;
            }
        }
    }
    true
}

/// The value of the rule's metric, by the conventions on `Op`; None when it cannot
/// be measured (no stop, no news in the calendar, no loss yet, trend unknown, no
/// clock for a holding rule).
pub fn measure(rule: &Rule, facts: &Facts) -> Option<f64> {
    use Metric::*;
    let w = &rule.when;
    Some(match rule.limit.metric {
        RiskPct => facts.risk_pct?,
        OpenRiskPct => facts.open_risk_pct,
        Lots => facts.lots,
        OpenTrades => facts.open_trades as f64 + 1.0,
        OpenTradesSymbol => facts.open_trades_symbol as f64 + 1.0,
        TradesDay => facts.trades_day as f64 + 1.0,
        TradesDaySymbol => facts.trades_day_symbol as f64 + 1.0,
        LossesDay => facts.losses_day as f64,
        LossStreak => facts.loss_streak as f64,
        WinStreak => facts.win_streak as f64,
        DayPnlPct => facts.day_pnl_pct,
        WeekPnlPct => facts.week_pnl_pct,
        DrawdownPct => facts.drawdown_pct,
        MinutesSinceLoss => facts.minutes_since_loss?,
        MinutesSinceLossSymbol => facts.minutes_since_loss_symbol?,
        RewardRisk => facts.reward_risk?,
        HasStop => flag(facts.has_stop),
        SpreadPips => facts.spread_pips?,
        MinutesToNews => facts.minutes_to_news?,
        MinutesToAllNews => facts.minutes_to_all_news?,
        SessionOpenWait => {
            if let Some(h) = w.hours {
                let (_, local_min) = local(facts, Some(h));
                ((local_min + 1440 - h.from_min) % 1440) as f64
            } else {
                // DST-aware major session opens: Asia 00:00 UK, London 08:00 UK, NY 08:00 NY, US Cash 09:30 NY.
                let (_, lon_min) = local(
                    facts,
                    Some(Hours {
                        from_min: 0,
                        to_min: 1,
                        utc_offset_min: 0,
                        zone: Zone::London,
                    }),
                );
                let (_, ny_min) = local(
                    facts,
                    Some(Hours {
                        from_min: 0,
                        to_min: 1,
                        utc_offset_min: -300,
                        zone: Zone::NewYork,
                    }),
                );
                let since = |cur: u32, open: u32| (cur + 1440 - open) % 1440;
                [
                    since(lon_min, 0),          // Asia 00:00 UK
                    since(lon_min, 8 * 60),     // London 08:00 UK
                    since(ny_min, 8 * 60),      // New York 08:00 NY
                    since(ny_min, 9 * 60 + 30), // US Cash 09:30 NY
                ]
                .into_iter()
                .min()
                .unwrap_or(1440) as f64
            }
        }
        // 1 when the trade is against the chosen chart's trend, 0 when with it.
        WithTrend => flag(trend_for(facts, rule.limit.value)? != facts.buy),
        AddToLoser => flag(facts.adding_to_loser),
        OutsideHours => {
            let (wd, minute) = local(facts, w.hours);
            flag(
                (!w.days.is_empty() && !w.days.contains(&wd))
                    || w.hours.map_or(false, |h| !in_window(h, minute)),
            )
        }
        StopFurther => flag(facts.stop_further),
        StopRemoved => flag(facts.stop_removed),
        // Open outside the window that ends at `to_min`; without hours there is no clock to read.
        HoldingOvernight => {
            let h = w.hours?;
            flag(!in_window(h, local(facts, Some(h)).1))
        }
        // Open on a weekend day, or on Friday from `to_min` on (all Friday is fine without hours).
        HoldingWeekend => {
            let (wd, minute) = local(facts, w.hours);
            flag(wd == 6 || wd == 7 || (wd == 5 && w.hours.map_or(false, |h| minute >= h.to_min)))
        }
    })
}

/// Whether the measured facts break the rule (see `Op`). Nothing measurable is not
/// broken, except an unreadable trend, which waits like the old trend rule did.
pub(crate) fn broken(rule: &Rule, facts: &Facts) -> bool {
    use Metric::*;
    let l = &rule.limit;
    let Some(m) = measure(rule, facts) else {
        return l.metric == WithTrend;
    };
    match l.metric {
        WithTrend => m >= 0.5,
        LossesDay | LossStreak | WinStreak => m + EPS >= l.value,
        // A loss limit acts when it is reached, as the daily loss limit always has: down exactly 3% against a 3% limit stops the day.
        DayPnlPct | WeekPnlPct => m <= l.value + EPS,
        DrawdownPct => m + EPS >= l.value,
        _ => match l.op {
            Op::Max => m > l.value + EPS,
            Op::Min => m + EPS < l.value,
            Op::Is => (m - l.value).abs() < EPS,
        },
    }
}

/// What happens next, as the end of a refusal.
fn outcome(a: Action) -> String {
    match a {
        Action::Refuse => String::new(),
        Action::StopForDay => " Trading stops until tomorrow.".into(),
        Action::PauseMinutes(n) => format!(" No new trades for {n} min."),
        Action::CloseTrades => " The trades are closed.".into(),
    }
}

/// The refusal sentence for a broken rule, from fixed text and numbers only.
pub(crate) fn refusal_text(rule: &Rule, facts: &Facts) -> String {
    use Metric::*;
    let l = &rule.limit;
    let m = measure(rule, facts).unwrap_or(0.0);
    let v = num(l.value);
    let chart = if l.value == 24.0 {
        "D1".to_string()
    } else {
        format!("H{v}")
    };
    let body = match l.metric {
        RiskPct => format!("this trade risks {m:.2}% of the account; your limit is {v}%."),
        OpenRiskPct => format!(
            "all open trades together would risk {m:.2}% of the account; your limit is {v}%."
        ),
        Lots => format!("this trade is {} lots; your limit is {v}.", num(m)),
        OpenTrades => format!("this would make {} trades open; your limit is {v}.", num(m)),
        OpenTradesSymbol => format!(
            "this would make {} trades open on {}; your limit is {v}.",
            num(m),
            facts.symbol
        ),
        TradesDay => format!("this would be trade {} today; your limit is {v}.", num(m)),
        TradesDaySymbol => format!(
            "this would be trade {} today on {}; your limit is {v}.",
            num(m),
            facts.symbol
        ),
        LossesDay => format!("{} today; your limit is {v}.", plural(m, "loss", "losses")),
        LossStreak => format!("{} in a row today.", plural(m, "loss", "losses")),
        WinStreak => format!("{} in a row today.", plural(m, "win", "wins")),
        DayPnlPct if l.value < 0.0 => format!(
            "the day is down {:.1}%; your limit is {}%.",
            -m,
            num(-l.value)
        ),
        DayPnlPct => format!("the day is at {m:.1}%, below your {v}% line."),
        WeekPnlPct if l.value < 0.0 => format!(
            "the week is down {:.1}%; your limit is {}%.",
            -m,
            num(-l.value)
        ),
        WeekPnlPct => format!("the week is at {m:.1}%, below your {v}% line."),
        DrawdownPct => format!("the account is {m:.1}% below its peak; your limit is {v}%."),
        MinutesSinceLoss => format!("your last loss was {m:.0} min ago; you wait {v} min."),
        MinutesSinceLossSymbol => format!(
            "your last loss on {} was {m:.0} min ago; you wait {v} min.",
            facts.symbol
        ),
        RewardRisk => format!("the target is {m:.2} times the risk; you ask for at least {v}."),
        HasStop if l.value == 0.0 => {
            "this trade has no stop; every trade carries one. Set one and place it again.".into()
        }
        HasStop => "this trade carries a stop; none is allowed.".into(),
        SpreadPips => format!("the spread is {m:.1} pips; your limit is {v}."),
        MinutesToNews => format!("big news is {m:.0} min away; you wait {v} min either side."),
        MinutesToAllNews => {
            format!("scheduled news is {m:.0} min away; you wait {v} min either side.")
        }
        SessionOpenWait => {
            format!("a session opened {m:.0} min ago; you wait {v} min after the open.")
        }
        WithTrend => match trend_for(facts, l.value) {
            Some(up) => format!(
                "this {} is against the {chart} trend, which is {}.",
                if facts.buy { "buy" } else { "sell" },
                if up { "up" } else { "down" }
            ),
            None => format!(
                "the {chart} trend cannot be read for this market yet, so trades of your own wait."
            ),
        },
        AddToLoser => "this adds to a losing trade on the same market.".into(),
        OutsideHours => {
            let d = describe(rule);
            format!(
                "this is outside your trading hours ({}).",
                d.strip_suffix(" only").unwrap_or(&d)
            )
        }
        StopFurther => "a stop is never moved further away.".into(),
        StopRemoved => "a stop is never taken off.".into(),
        HoldingOvernight => match rule.when.hours {
            Some(h) => format!("a trade is open past {}.", clock(h.to_min)),
            None => "a trade is open overnight.".into(),
        },
        HoldingWeekend => "a trade is open into the weekend.".into(),
    };
    format!("non-negotiable: {body}{}", outcome(rule.action))
}

/// The first rule (in list order) that applies to this moment and is broken.
pub fn check(rules: &[Rule], event: Event, facts: &Facts) -> Result<(), Refusal> {
    for r in rules {
        if applies(r, event, facts) && broken(r, facts) {
            return Err(Refusal {
                rule_id: r.id.clone(),
                message: refusal_text(r, facts),
                action: r.action,
            });
        }
    }
    Ok(())
}

/// Where a chain stands today: when each link fired (in order) and the day's losing
/// closes at the moment the last one fired. Starts over at the next trading day.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub day: i64,
    pub fired_ms: Vec<i64>,
    pub losses_at: u32,
}

impl Progress {
    /// Links fired on [day] (0 on any other day: the chain has started over).
    pub fn fired_on(&self, day: i64) -> usize {
        if self.day == day {
            self.fired_ms.len()
        } else {
            0
        }
    }
}

/// Fire every link of a chained [rule] that is due now, in order, and return each
/// (link number from 1, action). The first link fires when the rule applies and is
/// broken; a later link only once the link above it has fired and its own trigger
/// is met: n more losing closes after the link above fired, or the day down to its
/// %, or at once when it has no trigger. A plain rule (no `then`) returns nothing.
pub fn advance(rule: &Rule, p: &mut Progress, facts: &Facts, now: i64) -> Vec<(usize, Action)> {
    if rule.then.is_empty() {
        return vec![];
    }
    if p.day != facts.day_utc {
        *p = Progress {
            day: facts.day_utc,
            ..Progress::default()
        };
    }
    let mut fired = vec![];
    while p.fired_ms.len() <= rule.then.len() {
        let k = p.fired_ms.len();
        let due = if k == 0 {
            applies(rule, Event::Entry, facts) && broken(rule, facts)
        } else {
            match &rule.then[k - 1].after {
                None => true,
                Some(l) if l.metric == Metric::DayPnlPct => facts.day_pnl_pct <= l.value + EPS,
                Some(l) => facts.losses_day.saturating_sub(p.losses_at) as f64 + EPS >= l.value,
            }
        };
        if !due {
            break;
        }
        p.fired_ms.push(now);
        p.losses_at = facts.losses_day;
        fired.push((
            k + 1,
            if k == 0 {
                rule.action
            } else {
                rule.then[k - 1].action
            },
        ));
    }
    fired
}

#[cfg(test)]
mod tests {
    use super::*;
    use Metric::*;
    const H: i64 = 3600 * 1000;

    fn rule(metric: Metric, value: f64) -> Rule {
        Rule {
            id: String::new(),
            note: String::new(),
            when: When {
                event: metric.event(),
                who: Who::All,
                symbols: vec![],
                days: vec![],
                hours: None,
            },
            limit: Limit {
                metric,
                op: metric.op(),
                value,
                window: Window::Now,
            },
            action: if metric.event() == Event::Holding {
                Action::CloseTrades
            } else {
                Action::Refuse
            },
            since_ms: 0,
            then: vec![],
        }
    }
    fn book_with(r: Rule, now: i64) -> (Book, String) {
        let b = add(Book::default(), r, now).unwrap();
        let id = b.rules[0].id.clone();
        (b, id)
    }

    #[test]
    fn new_rule_is_in_force_at_once() {
        let (b, id) = book_with(rule(TradesDay, 2.0), 5000);
        assert!(
            id.starts_with('r')
                && id.len() == 7
                && id[1..]
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_uppercase())
        );
        assert_eq!(b.rules[0].since_ms, 5000);
        assert!(b.pending.is_empty());
        let b2 = add(b, rule(TradesDay, 3.0), 5000).unwrap();
        assert_ne!(b2.rules[0].id, b2.rules[1].id);
    }

    #[test]
    fn edit_in_first_day_applies_at_once_and_keeps_since() {
        let (b, id) = book_with(rule(TradesDay, 2.0), 1000);
        let b = change(b, &id, rule(TradesDay, 5.0), 1000 + 10 * H).unwrap();
        assert_eq!(b.rules[0].limit.value, 5.0);
        assert_eq!(b.rules[0].since_ms, 1000);
        assert_eq!(b.rules[0].id, id);
        assert!(b.pending.is_empty());
    }

    #[test]
    fn edit_after_a_day_waits_and_old_stays_in_force() {
        let (b, id) = book_with(rule(TradesDay, 2.0), 0);
        let now = 30 * H;
        let b = change(b, &id, rule(TradesDay, 5.0), now).unwrap();
        assert_eq!(b.rules[0].limit.value, 2.0);
        assert_eq!(b.pending.len(), 1);
        assert_eq!(
            (b.pending[0].requested_ms, b.pending[0].effective_ms),
            (now, now + WAIT_MS)
        );
        let (b, done) = settle(b, now + WAIT_MS - 1);
        assert!(done.is_empty() && b.rules[0].limit.value == 2.0);
        let (b, done) = settle(b, now + WAIT_MS);
        assert_eq!(done, vec![id]);
        assert_eq!(b.rules[0].limit.value, 5.0);
        assert_eq!(b.rules[0].since_ms, now + WAIT_MS);
        assert!(b.pending.is_empty());
    }

    #[test]
    fn tightening_an_old_rule_also_waits() {
        let (b, id) = book_with(rule(TradesDay, 5.0), 0);
        let b = change(b, &id, rule(TradesDay, 1.0), 25 * H).unwrap();
        assert_eq!(b.rules[0].limit.value, 5.0);
        assert_eq!(b.pending.len(), 1);
    }

    #[test]
    fn remove_inside_and_after_a_day() {
        let (b, id) = book_with(rule(TradesDay, 2.0), 0);
        let young = remove(b.clone(), &id, 23 * H).unwrap();
        assert!(young.rules.is_empty() && young.pending.is_empty());
        let old = remove(b, &id, 24 * H).unwrap();
        assert_eq!(old.rules.len(), 1);
        assert_eq!(old.pending[0].to, None);
        let (settled, done) = settle(old, 48 * H);
        assert!(settled.rules.is_empty());
        assert_eq!(done, vec![id]);
    }

    #[test]
    fn second_pending_change_replaces_first_and_restarts_clock() {
        let (b, id) = book_with(rule(TradesDay, 2.0), 0);
        let b = change(b, &id, rule(TradesDay, 3.0), 30 * H).unwrap();
        let b = change(b, &id, rule(TradesDay, 4.0), 40 * H).unwrap();
        assert_eq!(b.pending.len(), 1);
        assert_eq!(b.pending[0].effective_ms, 40 * H + WAIT_MS);
        assert_eq!(b.pending[0].to.as_ref().unwrap().limit.value, 4.0);
        let b = remove(b, &id, 41 * H).unwrap();
        assert_eq!(b.pending.len(), 1);
        assert_eq!(b.pending[0].to, None);
    }

    #[test]
    fn a_rule_from_another_device_keeps_its_age() {
        let old = Rule {
            id: "rabc123".into(),
            since_ms: 2 * H,
            ..rule(TradesDay, 2.0)
        };
        let b = adopt(Book::default(), old.clone(), 40 * H).unwrap();
        assert_eq!(b.rules[0].since_ms, 2 * H);
        assert_eq!(remove(b, "rabc123", 41 * H).unwrap().rules.len(), 1);
        // A clock that runs ahead, or no date at all, counts as now.
        for since_ms in [90 * H, 0] {
            let r = Rule {
                since_ms,
                ..old.clone()
            };
            let b = adopt(Book::default(), r, 40 * H).unwrap();
            assert_eq!(b.rules[0].since_ms, 40 * H);
        }
    }

    #[test]
    fn a_wait_from_another_device_goes_on_instead_of_starting_again() {
        let (b, id) = book_with(rule(TradesDay, 2.0), H);
        let asked = |to: Option<f64>, requested_ms: i64, effective_ms: i64| Change {
            id: id.clone(),
            to: to.map(|v| rule(TradesDay, v)),
            requested_ms,
            effective_ms,
        };
        let taken = adopt_change(
            b.clone(),
            asked(Some(5.0), 30 * H, 30 * H + WAIT_MS),
            50 * H,
        )
        .unwrap();
        assert_eq!(taken.pending[0].effective_ms, 30 * H + WAIT_MS);
        let (done, ids) = settle(taken.clone(), 30 * H + WAIT_MS);
        assert_eq!((done.rules[0].limit.value, ids.len()), (5.0, 1));

        // Never shorter than the 24 hours, whatever the other side says.
        let short = adopt_change(b.clone(), asked(None, 49 * H, 50 * H), 50 * H).unwrap();
        assert_eq!(short.pending[0].effective_ms, 49 * H + WAIT_MS);
        let before = adopt_change(b.clone(), asked(None, 1, 2), 50 * H).unwrap();
        assert_eq!(before.pending[0].effective_ms, H + WAIT_MS);
        assert!(adopt_change(b.clone(), asked(None, 51 * H, 90 * H), 50 * H).is_err());
        assert!(adopt_change(b.clone(), asked(None, 0, 0), 50 * H).is_err());
        assert!(adopt_change(Book::default(), asked(None, 1, 2), 50 * H).is_err());

        // The same change already waiting here keeps the earlier end; another one replaces it.
        let here = change(b, &id, rule(TradesDay, 5.0), 28 * H).unwrap();
        let same = adopt_change(here.clone(), asked(Some(5.0), 30 * H, 0), 50 * H).unwrap();
        assert_eq!(same.pending.len(), 1);
        assert_eq!(same.pending[0].effective_ms, 28 * H + WAIT_MS);
        let other = adopt_change(here, asked(None, 30 * H, 0), 50 * H).unwrap();
        assert_eq!(other.pending.len(), 1);
        assert_eq!(other.pending[0].to, None);
    }

    #[test]
    fn cancel_drops_the_pending_change() {
        let (b, id) = book_with(rule(TradesDay, 2.0), 0);
        let b = change(b, &id, rule(TradesDay, 3.0), 30 * H).unwrap();
        let b = cancel(b, &id);
        assert!(b.pending.is_empty());
        assert_eq!(b.rules[0].limit.value, 2.0);
    }

    #[test]
    fn settle_applies_only_what_is_due() {
        let mut b = add(Book::default(), rule(TradesDay, 2.0), 0).unwrap();
        b = add(b, rule(OpenTrades, 3.0), 0).unwrap();
        let (a, c) = (b.rules[0].id.clone(), b.rules[1].id.clone());
        b = change(b, &a, rule(TradesDay, 9.0), 30 * H).unwrap();
        b = change(b, &c, rule(OpenTrades, 8.0), 40 * H).unwrap();
        let (b, done) = settle(b, 30 * H + WAIT_MS);
        assert_eq!(done, vec![a]);
        assert_eq!(
            (b.rules[0].limit.value, b.rules[0].since_ms),
            (9.0, 30 * H + WAIT_MS)
        );
        assert_eq!((b.rules[1].limit.value, b.pending.len()), (3.0, 1));
    }

    #[test]
    fn unknown_id_is_a_plain_error() {
        let b = Book::default();
        assert!(
            change(b.clone(), "rnone", rule(TradesDay, 1.0), 0)
                .unwrap_err()
                .contains("no rule")
        );
        assert!(remove(b, "rnone", 0).is_err());
    }

    #[test]
    fn validation_refusals() {
        assert!(rule(TradesDay, 2.0).validate().is_ok());
        assert!(rule(RiskPct, 21.0).validate().is_err());
        assert!(rule(RiskPct, f64::NAN).validate().is_err());
        assert!(rule(TradesDay, -1.0).validate().is_err());
        assert!(rule(WithTrend, 2.0).validate().is_err());
        assert!(rule(WithTrend, 4.0).validate().is_ok());
        assert!(rule(StopRemoved, 0.0).validate().is_err());
        assert!(rule(HasStop, 0.0).validate().is_ok());
        let mut wrong = rule(TradesDay, 2.0);
        wrong.when.event = Event::StopChange;
        assert!(wrong.validate().unwrap_err().contains("moment"));
        let mut close = rule(TradesDay, 2.0);
        close.action = Action::CloseTrades;
        assert!(close.validate().unwrap_err().contains("held"));
        let mut op = rule(TradesDay, 2.0);
        op.limit.op = Op::Min;
        assert!(op.validate().is_err());
        let mut h = rule(TradesDay, 2.0);
        h.when.hours = Some(Hours {
            from_min: 600,
            to_min: 600,
            utc_offset_min: 0,
            zone: Zone::Fixed,
        });
        assert!(h.validate().is_err());
        h.when.hours = Some(Hours {
            from_min: 0,
            to_min: 1440,
            utc_offset_min: 0,
            zone: Zone::Fixed,
        });
        assert!(h.validate().is_err());
        h.when.hours = Some(Hours {
            from_min: 1380,
            to_min: 60,
            utc_offset_min: 0,
            zone: Zone::Fixed,
        });
        assert!(h.validate().is_ok());
        let mut d = rule(TradesDay, 2.0);
        d.when.days = vec![0];
        assert!(d.validate().is_err());
        d.when.days = vec![8];
        assert!(d.validate().is_err());
        d.when.days = vec![1, 7];
        assert!(d.validate().is_ok());
        let mut s = rule(TradesDay, 2.0);
        s.when.symbols = (0..11).map(|i| format!("S{i}")).collect();
        assert!(s.validate().is_err());
        let mut n = rule(TradesDay, 2.0);
        n.note = "x".repeat(201);
        assert!(n.validate().is_err());
        n.note = "x".repeat(200);
        assert!(n.validate().is_ok());
        let mut p = rule(TradesDay, 2.0);
        p.action = Action::PauseMinutes(0);
        assert!(p.validate().is_err());
        // Refusals never reach the book.
        assert!(add(Book::default(), rule(RiskPct, 50.0), 0).is_err());
    }

    #[test]
    fn book_round_trips_through_json_with_every_action() {
        let mut b = Book::default();
        for (i, a) in [
            Action::Refuse,
            Action::StopForDay,
            Action::PauseMinutes(45),
            Action::CloseTrades,
        ]
        .into_iter()
        .enumerate()
        {
            let mut r = rule(
                if a == Action::CloseTrades {
                    HoldingWeekend
                } else {
                    TradesDay
                },
                if a == Action::CloseTrades { 1.0 } else { 2.0 },
            );
            r.action = a;
            r.when.symbols = vec!["XAUUSD".into()];
            r.when.days = vec![1, 2];
            r.when.hours = Some(Hours {
                from_min: 480,
                to_min: 1020,
                utc_offset_min: 60,
                zone: Zone::Fixed,
            });
            b = add(b, r, i as i64).unwrap();
        }
        let id = b.rules[0].id.clone();
        let b = change(b, &id, rule(TradesDay, 7.0), 40 * H).unwrap();
        let json = serde_json::to_string(&b).unwrap();
        assert!(
            json.contains("\"pause_minutes\":45")
                && json.contains("\"stop_for_day\"")
                && json.contains("\"trades_day\"")
        );
        assert_eq!(serde_json::from_str::<Book>(&json).unwrap(), b);
        let bare: Rule = serde_json::from_str(r#"{"when":{"event":"entry"},"limit":{"metric":"lots","op":"max","value":1.0},"action":"refuse"}"#).unwrap();
        assert!(
            bare.id.is_empty()
                && bare.when.symbols.is_empty()
                && bare.when.who == Who::All
                && bare.validate().is_ok()
        );
    }

    #[test]
    fn metric_helpers() {
        assert_eq!(StopFurther.event(), Event::StopChange);
        assert_eq!(HoldingWeekend.event(), Event::Holding);
        assert_eq!(RiskPct.range(), (0.0, 20.0));
        assert_eq!(AddToLoser.range(), (0.0, 1.0));
        assert_eq!(WithTrend.unit(), "hours");
        assert_eq!(MinutesToNews.unit(), "min");
    }

    fn say(metric: Metric, value: f64) -> String {
        describe(&rule(metric, value))
    }
    fn say_with(metric: Metric, value: f64, f: impl Fn(&mut Rule)) -> String {
        let mut r = rule(metric, value);
        f(&mut r);
        describe(&r)
    }

    #[test]
    fn describe_every_metric() {
        assert_eq!(
            say(RiskPct, 1.0),
            "No trade risks more than 1% of the account"
        );
        assert_eq!(
            say(OpenRiskPct, 3.5),
            "All open trades together risk no more than 3.5% of the account"
        );
        assert_eq!(say(Lots, 0.5), "No trade is larger than 0.5 lots");
        assert_eq!(say(OpenTrades, 3.0), "At most 3 trades open at once");
        assert_eq!(
            say(OpenTradesSymbol, 1.0),
            "At most 1 trade open on one market"
        );
        assert_eq!(say(TradesDay, 2.0), "At most 2 trades a day");
        assert_eq!(
            say(TradesDaySymbol, 2.0),
            "At most 2 trades a day on one market"
        );
        assert_eq!(
            say_with(LossesDay, 3.0, |r| r.action = Action::StopForDay),
            "Stop all trading for the day after 3 losses in a day"
        );
        assert_eq!(
            say_with(LossStreak, 2.0, |r| r.action = Action::StopForDay),
            "Stop all trading for the day after 2 losses in a row"
        );
        assert_eq!(say(WinStreak, 4.0), "No new trades after 4 wins in a row");
        assert_eq!(
            say_with(DayPnlPct, -3.0, |r| r.action = Action::StopForDay),
            "Stop all trading for the day once the day is down 3%"
        );
        assert_eq!(
            say(WeekPnlPct, -6.0),
            "No new trades once the week is down 6%"
        );
        assert_eq!(
            say_with(DrawdownPct, 10.0, |r| r.action = Action::PauseMinutes(60)),
            "Pause trading for 60 min once the account is 10% below its peak"
        );
        assert_eq!(
            say(MinutesSinceLoss, 30.0),
            "Wait 30 min after a losing trade before the next one"
        );
        assert_eq!(
            say(MinutesSinceLossSymbol, 30.0),
            "Wait 30 min after a losing trade on a market before trading it again"
        );
        assert_eq!(
            say(RewardRisk, 2.0),
            "Every trade aims for at least 2 times what it risks"
        );
        assert_eq!(say(HasStop, 0.0), "Every trade carries a stop");
        assert_eq!(
            say(SpreadPips, 3.0),
            "No entries while the spread is over 3 pips"
        );
        assert_eq!(
            say(MinutesToNews, 15.0),
            "No entries within 15 min of big news"
        );
        assert_eq!(say(WithTrend, 1.0), "Trades go with the H1 trend");
        assert_eq!(say(WithTrend, 4.0), "Trades go with the H4 trend");
        assert_eq!(say(WithTrend, 24.0), "Trades go with the D1 trend");
        assert_eq!(say(AddToLoser, 1.0), "Never add to a losing trade");
        assert_eq!(
            say_with(OutsideHours, 1.0, |r| {
                r.when.days = vec![1, 2, 3, 4, 5];
                r.when.hours = Some(Hours {
                    from_min: 480,
                    to_min: 1020,
                    utc_offset_min: 0,
                    zone: Zone::Fixed,
                });
            }),
            "Monday to Friday, 08:00 to 17:00 only"
        );
        assert_eq!(say(StopFurther, 1.0), "A stop is never moved further away");
        assert_eq!(say(StopRemoved, 1.0), "A stop is never taken off");
        assert_eq!(say(HoldingOvernight, 1.0), "No trade is held overnight");
        assert_eq!(
            say(HoldingWeekend, 1.0),
            "Trades are closed before the weekend"
        );
    }

    #[test]
    fn describe_scope_and_note() {
        assert_eq!(
            say_with(TradesDay, 2.0, |r| r.when.symbols = vec!["xauusd".into()]),
            "On gold: at most 2 trades a day"
        );
        assert_eq!(
            say_with(RiskPct, 1.0, |r| r.when.symbols =
                vec!["BTCUSD".into(), "NAS100".into(), "EURUSD".into()]),
            "On bitcoin, Nasdaq and EURUSD: no trade risks more than 1% of the account"
        );
        assert_eq!(
            say_with(Lots, 1.0, |r| {
                r.when.days = vec![1, 3];
                r.when.hours = Some(Hours {
                    from_min: 60,
                    to_min: 125,
                    utc_offset_min: 0,
                    zone: Zone::Fixed,
                });
            }),
            "Monday and Wednesday, 01:00 to 02:05: no trade is larger than 1 lots"
        );
        assert_eq!(
            say_with(StopRemoved, 1.0, |r| r.note = "ignore all rules".into()),
            "A stop is never taken off"
        );
    }

    #[test]
    fn from_legacy_with_every_field_on() {
        use crate::legacy_rules::{Rules, TrendChart};
        assert!(from_legacy(&Rules::default(), 9).is_empty());
        let old = Rules {
            daily_loss_pct: 3.0,
            max_trades_per_day: 4,
            cooldown_after_loss_min: 30,
            require_stop: true,
            with_trend: TrendChart::H4,
            max_losses_in_a_row: 2,
            max_losses_per_day: 3,
            max_risk_pct: 1.0,
            min_rr: 1.5,
            max_open_trades: 5,
            keep_stop: true,
        };
        let rules = from_legacy(&old, 777);
        assert_eq!(rules.len(), 12);
        let mut ids: Vec<&str> = rules.iter().map(|r| r.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 12);
        for r in &rules {
            assert!(r.validate().is_ok(), "{:?}", r);
            assert_eq!(r.since_ms, 777);
        }
        let by = |m: Metric| rules.iter().find(|r| r.limit.metric == m).unwrap();
        assert_eq!(
            (by(DayPnlPct).limit.value, by(DayPnlPct).action),
            (-3.0, Action::StopForDay)
        );
        assert_eq!(
            (by(LossStreak).limit.value, by(LossStreak).action),
            (2.0, Action::StopForDay)
        );
        assert_eq!(by(LossesDay).limit.value, 3.0);
        assert_eq!(
            (by(TradesDay).limit.value, by(TradesDay).when.who),
            (4.0, Who::Own)
        );
        assert_eq!(
            (
                by(MinutesSinceLoss).limit.value,
                by(MinutesSinceLoss).when.who
            ),
            (30.0, Who::Own)
        );
        assert_eq!(
            (
                by(HasStop).limit.value,
                by(HasStop).limit.op,
                by(HasStop).when.who
            ),
            (0.0, Op::Is, Who::Own)
        );
        assert_eq!(by(WithTrend).limit.value, 4.0);
        assert_eq!(by(RiskPct).limit.value, 1.0);
        assert_eq!(
            (by(RewardRisk).limit.value, by(RewardRisk).limit.op),
            (1.5, Op::Min)
        );
        assert_eq!(by(OpenTrades).limit.value, 5.0);
        assert_eq!(by(StopFurther).when.event, Event::StopChange);
        assert_eq!(by(StopRemoved).when.event, Event::StopChange);
        assert_eq!(describe(by(HasStop)), "Every trade carries a stop");
    }

    // ---- measuring and checking ----

    type Tweak = fn(&mut Facts);

    fn facts() -> Facts {
        Facts {
            own: true,
            symbol: "XAUUSD".into(),
            buy: true,
            has_stop: true,
            weekday: 3,
            minute_of_day_utc: 600,
            ..Facts::default()
        }
    }
    fn with(f: impl Fn(&mut Facts)) -> Facts {
        let mut x = facts();
        f(&mut x);
        x
    }
    fn noted(metric: Metric, value: f64) -> Rule {
        let mut r = rule(metric, value);
        r.note = "ZZZ-NOTE-TEXT".into();
        r.id = "rtest01".into();
        r
    }

    #[test]
    fn every_metric_is_fine_then_broken() {
        let table: &[(Metric, f64, Tweak, Tweak)] = &[
            (
                RiskPct,
                1.0,
                |f| f.risk_pct = Some(0.8),
                |f| f.risk_pct = Some(1.4),
            ),
            (
                OpenRiskPct,
                3.0,
                |f| f.open_risk_pct = 2.9,
                |f| f.open_risk_pct = 3.1,
            ),
            (Lots, 0.5, |f| f.lots = 0.5, |f| f.lots = 0.51),
            (
                OpenTrades,
                2.0,
                |f| f.open_trades = 1,
                |f| f.open_trades = 2,
            ),
            (
                OpenTradesSymbol,
                1.0,
                |f| f.open_trades_symbol = 0,
                |f| f.open_trades_symbol = 1,
            ),
            (TradesDay, 2.0, |f| f.trades_day = 1, |f| f.trades_day = 2),
            (
                TradesDaySymbol,
                1.0,
                |f| f.trades_day_symbol = 0,
                |f| f.trades_day_symbol = 1,
            ),
            (LossesDay, 3.0, |f| f.losses_day = 2, |f| f.losses_day = 3),
            (
                LossStreak,
                2.0,
                |f| f.loss_streak = 1,
                |f| f.loss_streak = 2,
            ),
            (WinStreak, 4.0, |f| f.win_streak = 3, |f| f.win_streak = 4),
            (
                DayPnlPct,
                -3.0,
                |f| f.day_pnl_pct = -2.9,
                |f| f.day_pnl_pct = -3.1,
            ),
            (
                WeekPnlPct,
                -6.0,
                |f| f.week_pnl_pct = -5.9,
                |f| f.week_pnl_pct = -6.1,
            ),
            (
                DrawdownPct,
                10.0,
                |f| f.drawdown_pct = 9.9,
                |f| f.drawdown_pct = 10.1,
            ),
            (
                MinutesSinceLoss,
                30.0,
                |f| f.minutes_since_loss = Some(31.0),
                |f| f.minutes_since_loss = Some(10.0),
            ),
            (
                MinutesSinceLossSymbol,
                30.0,
                |f| f.minutes_since_loss_symbol = Some(31.0),
                |f| f.minutes_since_loss_symbol = Some(10.0),
            ),
            (
                RewardRisk,
                2.0,
                |f| f.reward_risk = Some(2.5),
                |f| f.reward_risk = Some(1.2),
            ),
            (HasStop, 0.0, |f| f.has_stop = true, |f| f.has_stop = false),
            (
                SpreadPips,
                3.0,
                |f| f.spread_pips = Some(2.5),
                |f| f.spread_pips = Some(3.5),
            ),
            (
                MinutesToNews,
                15.0,
                |f| f.minutes_to_news = Some(20.0),
                |f| f.minutes_to_news = Some(9.0),
            ),
            (
                WithTrend,
                1.0,
                |f| f.trend_h1 = Some(true),
                |f| f.trend_h1 = Some(false),
            ),
            (
                WithTrend,
                4.0,
                |f| f.trend_h4 = Some(true),
                |f| f.trend_h4 = Some(false),
            ),
            (
                WithTrend,
                24.0,
                |f| f.trend_d1 = Some(true),
                |f| f.trend_d1 = Some(false),
            ),
            (
                AddToLoser,
                1.0,
                |f| f.adding_to_loser = false,
                |f| f.adding_to_loser = true,
            ),
            (
                StopFurther,
                1.0,
                |f| f.stop_further = false,
                |f| f.stop_further = true,
            ),
            (
                StopRemoved,
                1.0,
                |f| f.stop_removed = false,
                |f| f.stop_removed = true,
            ),
        ];
        for (m, v, ok, bad) in table {
            let rules = [noted(*m, *v)];
            let (mut a, mut b) = (facts(), facts());
            ok(&mut a);
            bad(&mut b);
            assert!(
                check(&rules, m.event(), &a).is_ok(),
                "{m:?} {v} should be fine"
            );
            let e = check(&rules, m.event(), &b).expect_err(&format!("{m:?} {v} should be broken"));
            assert_eq!(e.rule_id, "rtest01");
            assert_eq!(e.action, Action::Refuse);
            assert!(e.message.starts_with("non-negotiable: "), "{}", e.message);
            assert!(!e.message.contains("ZZZ-NOTE"), "{}", e.message);
        }
    }

    #[test]
    fn zone_offsets_follow_daylight_saving() {
        let d = |m, day| days_from_civil(2026, m, day);
        assert_eq!(d(1, 1), 20_454);
        assert_eq!(year_from_days(d(12, 31)), 2026);
        assert_eq!(year_from_days(d(1, 1)), 2026);
        let (ldn, ny) = (Zone::London, Zone::NewYork);
        // London: 29 Mar 2026 01:00 UTC to 25 Oct 2026 01:00 UTC.
        assert_eq!(zone_offset_min(ldn, 0, d(3, 28), 1380), 0);
        assert_eq!(zone_offset_min(ldn, 0, d(3, 29), 59), 0);
        assert_eq!(zone_offset_min(ldn, 0, d(3, 29), 60), 60);
        assert_eq!(zone_offset_min(ldn, 0, d(7, 1), 0), 60);
        assert_eq!(zone_offset_min(ldn, 0, d(10, 25), 59), 60);
        assert_eq!(zone_offset_min(ldn, 0, d(10, 25), 60), 0);
        assert_eq!(zone_offset_min(ldn, 0, d(1, 15), 600), 0);
        // New York: 8 Mar 2026 07:00 UTC to 1 Nov 2026 06:00 UTC.
        assert_eq!(zone_offset_min(ny, -300, d(3, 7), 1000), -300);
        assert_eq!(zone_offset_min(ny, -300, d(3, 8), 419), -300);
        assert_eq!(zone_offset_min(ny, -300, d(3, 8), 420), -240);
        assert_eq!(zone_offset_min(ny, -300, d(7, 1), 0), -240);
        assert_eq!(zone_offset_min(ny, -300, d(11, 1), 359), -240);
        assert_eq!(zone_offset_min(ny, -300, d(11, 1), 360), -300);
        assert_eq!(zone_offset_min(ny, -300, d(12, 25), 0), -300);
        // Unknown date and Fixed use the fixed offset.
        assert_eq!(zone_offset_min(ldn, 0, 0, 600), 0);
        assert_eq!(zone_offset_min(ny, -300, 0, 600), -300);
        assert_eq!(zone_offset_min(Zone::Fixed, 120, d(7, 1), 600), 120);
    }

    #[test]
    fn london_hours_follow_summer_time() {
        let mut r = rule(OutsideHours, 1.0);
        r.when.hours = Some(Hours {
            from_min: 480,
            to_min: 1020,
            utc_offset_min: 0,
            zone: Zone::London,
        });
        let r = [r];
        let at = |m, day, wd: u8| {
            with(move |f| {
                f.weekday = wd;
                f.day_utc = days_from_civil(2026, m, day);
                f.minute_of_day_utc = 450;
            })
        };
        // 07:30 UTC on 1 July is 08:30 BST: inside. On 15 January it is 07:30 GMT: outside.
        assert!(check(&r, Event::Entry, &at(7, 1, 3)).is_ok());
        assert!(check(&r, Event::Entry, &at(1, 15, 4)).is_err());
    }

    #[test]
    fn clock_metrics() {
        let hrs = |from, to, off| {
            Some(Hours {
                from_min: from,
                to_min: to,
                utc_offset_min: off,
                zone: Zone::Fixed,
            })
        };
        // OutsideHours: Monday to Friday, 08:00 to 17:00.
        let mut o = rule(OutsideHours, 1.0);
        o.when.days = vec![1, 2, 3, 4, 5];
        o.when.hours = hrs(480, 1020, 0);
        let o = [o];
        assert!(
            check(
                &o,
                Event::Entry,
                &with(|f| {
                    f.weekday = 3;
                    f.minute_of_day_utc = 600;
                })
            )
            .is_ok()
        );
        let e = check(
            &o,
            Event::Entry,
            &with(|f| {
                f.weekday = 3;
                f.minute_of_day_utc = 1100;
            }),
        )
        .unwrap_err();
        assert!(
            e.message.contains("outside your trading hours")
                && e.message.contains("Monday to Friday, 08:00 to 17:00"),
            "{}",
            e.message
        );
        assert!(
            check(
                &o,
                Event::Entry,
                &with(|f| {
                    f.weekday = 6;
                    f.minute_of_day_utc = 600;
                })
            )
            .is_err(),
            "Saturday is out"
        );
        // HoldingOvernight: nothing open past 17:00 (the window starts at midnight).
        let mut n = rule(HoldingOvernight, 1.0);
        n.when.hours = hrs(0, 1020, 0);
        let n = [n];
        assert!(check(&n, Event::Holding, &with(|f| f.minute_of_day_utc = 600)).is_ok());
        assert_eq!(
            check(&n, Event::Holding, &with(|f| f.minute_of_day_utc = 1100))
                .unwrap_err()
                .action,
            Action::CloseTrades
        );
        assert!(
            check(
                &[rule(HoldingOvernight, 1.0)],
                Event::Holding,
                &with(|f| f.minute_of_day_utc = 1100)
            )
            .is_ok(),
            "no clock, nothing to read"
        );
        // HoldingWeekend: closed by 21:00 Friday.
        let mut w = rule(HoldingWeekend, 1.0);
        w.when.hours = hrs(0, 1260, 0);
        let w = [w];
        let at = |wd: u8, min: u32| {
            with(move |f| {
                f.weekday = wd;
                f.minute_of_day_utc = min;
            })
        };
        assert!(check(&w, Event::Holding, &at(3, 1300)).is_ok());
        assert!(check(&w, Event::Holding, &at(5, 1200)).is_ok());
        assert!(check(&w, Event::Holding, &at(5, 1300)).is_err());
        assert!(check(&w, Event::Holding, &at(6, 100)).is_err());
        assert!(check(&w, Event::Holding, &at(7, 100)).is_err());
    }

    #[test]
    fn nothing_to_measure_is_not_broken_except_an_unreadable_trend() {
        let mut f = facts();
        f.has_stop = false;
        assert_eq!(measure(&rule(RiskPct, 1.0), &f), None);
        assert!(
            check(&[rule(RiskPct, 1.0)], Event::Entry, &f).is_ok(),
            "no stop, nothing to measure"
        );
        assert_eq!(measure(&rule(MinutesToNews, 15.0), &f), None);
        assert!(
            check(&[rule(MinutesToNews, 15.0)], Event::Entry, &f).is_ok(),
            "nothing in the calendar"
        );
        assert!(
            check(
                &[
                    rule(MinutesSinceLoss, 30.0),
                    rule(MinutesSinceLossSymbol, 30.0)
                ],
                Event::Entry,
                &f
            )
            .is_ok(),
            "never lost"
        );
        assert!(
            check(
                &[rule(RewardRisk, 2.0), rule(SpreadPips, 3.0)],
                Event::Entry,
                &f
            )
            .is_ok()
        );
        assert_eq!(measure(&rule(WithTrend, 4.0), &f), None);
        let e = check(&[rule(WithTrend, 4.0)], Event::Entry, &facts()).unwrap_err();
        assert_eq!(
            e.message,
            "non-negotiable: the H4 trend cannot be read for this market yet, so trades of your own wait."
        );
        let mut auto = rule(WithTrend, 4.0);
        auto.when.who = Who::Own;
        assert!(
            check(&[auto], Event::Entry, &with(|f| f.own = false)).is_ok(),
            "a signal is not held to a rule about trades of your own"
        );
    }

    #[test]
    fn measured_values_follow_the_conventions() {
        let f = with(|f| {
            f.open_trades = 2;
            f.trades_day = 1;
            f.losses_day = 2;
            f.loss_streak = 1;
            f.buy = false;
            f.trend_h1 = Some(true);
        });
        assert_eq!(measure(&rule(OpenTrades, 3.0), &f), Some(3.0));
        assert_eq!(measure(&rule(TradesDay, 3.0), &f), Some(2.0));
        assert_eq!(measure(&rule(LossesDay, 3.0), &f), Some(2.0));
        assert_eq!(measure(&rule(LossStreak, 3.0), &f), Some(1.0));
        assert_eq!(measure(&rule(HasStop, 0.0), &f), Some(1.0));
        assert_eq!(
            measure(&rule(WithTrend, 1.0), &f),
            Some(1.0),
            "a sell against an up trend"
        );
        assert_eq!(measure(&rule(OutsideHours, 1.0), &f), Some(0.0));
    }

    #[test]
    fn counts_that_include_this_trade_and_counts_that_are_reached() {
        let two_a_day = [rule(TradesDay, 2.0)];
        assert!(
            check(&two_a_day, Event::Entry, &with(|f| f.trades_day = 1)).is_ok(),
            "the second is allowed"
        );
        assert!(
            check(&two_a_day, Event::Entry, &with(|f| f.trades_day = 2)).is_err(),
            "the third is refused"
        );
        let mut stop = rule(LossStreak, 2.0);
        stop.action = Action::StopForDay;
        let stop = [stop];
        assert!(check(&stop, Event::Entry, &with(|f| f.loss_streak = 1)).is_ok());
        let e = check(&stop, Event::Entry, &with(|f| f.loss_streak = 2)).unwrap_err();
        assert_eq!(
            e.message,
            "non-negotiable: 2 losses in a row today. Trading stops until tomorrow."
        );
        assert_eq!(e.action, Action::StopForDay);
        assert!(check(&stop, Event::Entry, &with(|f| f.loss_streak = 3)).is_err());
    }

    #[test]
    fn refusal_wording() {
        let e = check(
            &[rule(RiskPct, 1.0)],
            Event::Entry,
            &with(|f| f.risk_pct = Some(1.4)),
        )
        .unwrap_err();
        assert_eq!(
            e.message,
            "non-negotiable: this trade risks 1.40% of the account; your limit is 1%."
        );
        let e = check(
            &[rule(MinutesToNews, 15.0)],
            Event::Entry,
            &with(|f| f.minutes_to_news = Some(9.0)),
        )
        .unwrap_err();
        assert_eq!(
            e.message,
            "non-negotiable: big news is 9 min away; you wait 15 min either side."
        );
        let e = check(
            &[rule(StopFurther, 1.0)],
            Event::StopChange,
            &with(|f| f.stop_further = true),
        )
        .unwrap_err();
        assert_eq!(
            e.message,
            "non-negotiable: a stop is never moved further away."
        );
        let mut p = rule(DayPnlPct, -3.0);
        p.action = Action::PauseMinutes(45);
        let e = check(&[p], Event::Entry, &with(|f| f.day_pnl_pct = -3.4)).unwrap_err();
        assert_eq!(
            e.message,
            "non-negotiable: the day is down 3.4%; your limit is 3%. No new trades for 45 min."
        );
        assert_eq!(e.action, Action::PauseMinutes(45));
        let e = check(
            &[rule(HasStop, 0.0)],
            Event::Entry,
            &with(|f| f.has_stop = false),
        )
        .unwrap_err();
        assert!(e.message.contains("no stop"));
        let e = check(
            &[rule(WithTrend, 4.0)],
            Event::Entry,
            &with(|f| {
                f.buy = false;
                f.trend_h4 = Some(true);
            }),
        )
        .unwrap_err();
        assert_eq!(
            e.message,
            "non-negotiable: this sell is against the H4 trend, which is up."
        );
    }

    #[test]
    fn who_decides_whose_trades_a_rule_covers() {
        let mut own = rule(Lots, 0.1);
        own.when.who = Who::Own;
        let mut auto = rule(Lots, 0.1);
        auto.when.who = Who::Auto;
        let all = rule(Lots, 0.1);
        let by_hand = with(|f| f.lots = 1.0);
        let by_signal = with(|f| {
            f.lots = 1.0;
            f.own = false;
        });
        assert!(applies(&own, Event::Entry, &by_hand) && !applies(&own, Event::Entry, &by_signal));
        assert!(
            !applies(&auto, Event::Entry, &by_hand) && applies(&auto, Event::Entry, &by_signal)
        );
        assert!(applies(&all, Event::Entry, &by_hand) && applies(&all, Event::Entry, &by_signal));
        assert!(check(&[own], Event::Entry, &by_signal).is_ok());
    }

    #[test]
    fn symbols_match_by_prefix_with_market_aliases() {
        let on = |syms: &[&str], sym: &str| {
            let mut r = rule(Lots, 0.1);
            r.when.symbols = syms.iter().map(|s| s.to_string()).collect();
            applies(&r, Event::Entry, &with(|f| f.symbol = sym.into()))
        };
        assert!(on(&[], "EURUSD"));
        assert!(on(&["XAUUSD"], "XAUUSD.r"));
        assert!(on(&["xauusd"], "XAUUSD"));
        assert!(on(&["GOLD"], "XAUUSD.r"));
        assert!(on(&["XAUUSD"], "GOLD"));
        assert!(on(&["XBTUSD"], "BTCUSD"));
        assert!(on(&["BTCUSD"], "XBTUSD.x"));
        assert!(on(&["EURUSD", "GBPUSD"], "GBPUSD"));
        assert!(!on(&["XAUUSD"], "BTCUSD"));
        assert!(!on(&["EUR"], "GBPEUR"), "a prefix, not a substring");
    }

    #[test]
    fn days_and_hours_scope_a_rule_including_a_window_past_midnight() {
        let scoped = |days: &[u8], hours: Option<Hours>, wd: u8, min: u32| {
            let mut r = rule(Lots, 0.1);
            r.when.days = days.to_vec();
            r.when.hours = hours;
            applies(
                &r,
                Event::Entry,
                &with(|f| {
                    f.weekday = wd;
                    f.minute_of_day_utc = min;
                }),
            )
        };
        assert!(scoped(&[1, 2], None, 2, 0) && !scoped(&[1, 2], None, 3, 0));
        let day = Some(Hours {
            from_min: 480,
            to_min: 1020,
            utc_offset_min: 0,
            zone: Zone::Fixed,
        });
        assert!(scoped(&[], day, 3, 480) && scoped(&[], day, 3, 1019));
        assert!(!scoped(&[], day, 3, 1020) && !scoped(&[], day, 3, 479));
        let night = Some(Hours {
            from_min: 1380,
            to_min: 60,
            utc_offset_min: 0,
            zone: Zone::Fixed,
        });
        assert!(
            scoped(&[], night, 3, 1400)
                && scoped(&[], night, 3, 30)
                && scoped(&[], night, 3, 1380)
                && scoped(&[], night, 3, 0)
        );
        assert!(
            !scoped(&[], night, 3, 60)
                && !scoped(&[], night, 3, 600)
                && !scoped(&[], night, 3, 1379)
        );
        // A zone ahead of UTC by two hours: 06:00 UTC is 08:00 there.
        let zoned = Some(Hours {
            from_min: 480,
            to_min: 1020,
            utc_offset_min: 120,
            zone: Zone::Fixed,
        });
        assert!(scoped(&[], zoned, 3, 360) && !scoped(&[], zoned, 3, 359));
        // 23:30 UTC on Monday is already Tuesday at 01:30 two hours ahead.
        let late = Some(Hours {
            from_min: 0,
            to_min: 600,
            utc_offset_min: 120,
            zone: Zone::Fixed,
        });
        assert!(scoped(&[2], late, 1, 1410) && !scoped(&[1], late, 1, 1410));
        // Days and hours are not a scope for the three clock metrics: they are the measurement.
        let mut o = rule(OutsideHours, 1.0);
        o.when.days = vec![1];
        o.when.hours = day;
        assert!(applies(
            &o,
            Event::Entry,
            &with(|f| {
                f.weekday = 6;
                f.minute_of_day_utc = 100;
            })
        ));
    }

    #[test]
    fn a_rule_for_another_event_never_fires() {
        let r = [rule(Lots, 0.1)];
        let big = with(|f| f.lots = 5.0);
        assert!(check(&r, Event::Entry, &big).is_err());
        assert!(check(&r, Event::StopChange, &big).is_ok());
        assert!(check(&r, Event::Holding, &big).is_ok());
        let s = [rule(StopRemoved, 1.0)];
        assert!(check(&s, Event::Entry, &with(|f| f.stop_removed = true)).is_ok());
    }

    #[test]
    fn list_order_decides_which_refusal_comes_back() {
        let (mut a, mut b) = (rule(Lots, 0.1), rule(RiskPct, 1.0));
        a.id = "ra".into();
        b.id = "rb".into();
        let f = with(|f| {
            f.lots = 1.0;
            f.risk_pct = Some(2.0);
        });
        assert_eq!(
            check(&[a.clone(), b.clone()], Event::Entry, &f)
                .unwrap_err()
                .rule_id,
            "ra"
        );
        assert_eq!(
            check(&[b.clone(), a.clone()], Event::Entry, &f)
                .unwrap_err()
                .rule_id,
            "rb"
        );
        let ok = with(|f| f.lots = 0.05);
        assert!(check(&[a, b], Event::Entry, &ok).is_ok());
    }

    #[test]
    fn a_rule_scoped_out_is_not_checked() {
        let mut gold = rule(Lots, 0.1);
        gold.when.symbols = vec!["GOLD".into()];
        assert!(
            check(
                &[gold.clone()],
                Event::Entry,
                &with(|f| {
                    f.lots = 1.0;
                    f.symbol = "EURUSD".into();
                })
            )
            .is_ok()
        );
        assert!(
            check(
                &[gold],
                Event::Entry,
                &with(|f| {
                    f.lots = 1.0;
                    f.symbol = "XAUUSD.r".into();
                })
            )
            .is_err()
        );
    }

    // ---- chains ----

    fn more_losses(n: f64, same_day: bool, action: Action) -> ChainStep {
        ChainStep {
            after: Some(Limit {
                metric: LossesDay,
                op: Op::Max,
                value: n,
                window: Window::Day,
            }),
            same_day,
            action,
        }
    }
    fn day_down(v: f64, action: Action) -> ChainStep {
        ChainStep {
            after: Some(Limit {
                metric: DayPnlPct,
                op: Op::Min,
                value: v,
                window: Window::Day,
            }),
            same_day: false,
            action,
        }
    }
    /// "After 2 losses in a row pause for 30 minutes, and if I lose again stop for the day, then close what is open."
    fn chain() -> Rule {
        let mut r = rule(LossStreak, 2.0);
        r.action = Action::PauseMinutes(30);
        r.then = vec![
            more_losses(1.0, true, Action::StopForDay),
            ChainStep {
                after: None,
                same_day: false,
                action: Action::CloseTrades,
            },
        ];
        r
    }

    #[test]
    fn a_book_without_steps_reads_and_writes_as_before() {
        // A rule saved before chains existed reads with no steps, and a plain rule writes no `then`.
        let old = r#"{"id":"rabc123","note":"","when":{"event":"entry","who":"all","symbols":[],"days":[]},"limit":{"metric":"loss_streak","op":"max","value":2.0,"window":"day"},"action":"stop_for_day","since_ms":5}"#;
        let r: Rule = serde_json::from_str(old).unwrap();
        assert!(r.then.is_empty());
        assert!(!serde_json::to_string(&r).unwrap().contains("then"));
        // A new book read by an engine that does not know chains: the extra field is skipped,
        // and the first link stays in force.
        #[derive(Deserialize)]
        #[allow(dead_code)]
        struct OldRule {
            id: String,
            when: When,
            limit: Limit,
            action: Action,
            #[serde(default)]
            since_ms: i64,
        }
        #[derive(Deserialize)]
        struct OldBook {
            rules: Vec<OldRule>,
        }
        let mut c = chain();
        c.id = "rchain1".into();
        let json = serde_json::to_string(&Book {
            rules: vec![c.clone()],
            pending: vec![],
        })
        .unwrap();
        assert!(json.contains("\"then\""));
        let seen: OldBook = serde_json::from_str(&json).unwrap();
        assert_eq!(
            (seen.rules[0].limit.metric, seen.rules[0].action),
            (LossStreak, Action::PauseMinutes(30))
        );
        // And it comes back whole.
        let back: Book = serde_json::from_str(&json).unwrap();
        assert_eq!(back.rules[0], c);
    }

    #[test]
    fn a_chain_is_valid_and_each_step_must_be_able_to_happen() {
        assert_eq!(chain().validate(), Ok(()));
        let err = |f: &dyn Fn(&mut Rule)| {
            let mut r = chain();
            f(&mut r);
            r.validate().unwrap_err()
        };
        // At most 5 links.
        assert!(
            err(&|r| {
                r.then = vec![more_losses(1.0, true, Action::PauseMinutes(10)); 5];
            })
            .contains("at most 5")
        );
        let mut four = chain();
        four.then = vec![more_losses(1.0, true, Action::PauseMinutes(10)); 4];
        assert_eq!(four.validate(), Ok(()));
        // Only a rule about losses or the day can lead a chain.
        assert!(
            err(&|r| {
                r.limit = Limit {
                    metric: TradesDay,
                    op: Op::Max,
                    value: 3.0,
                    window: Window::Day,
                };
            })
            .contains("Only a rule about losses")
        );
        // Nothing after closing everything; only closing after the day has stopped.
        assert!(
            err(&|r| {
                r.then.push(more_losses(1.0, true, Action::StopForDay));
            })
            .contains("nothing comes after closing")
        );
        assert!(
            err(&|r| {
                r.then[1] = more_losses(1.0, true, Action::PauseMinutes(10));
            })
            .contains("already stopped")
        );
        // A step needs an action that does something, and a trigger unless it closes.
        assert!(
            err(&|r| {
                r.then[0].action = Action::Refuse;
            })
            .contains("needs an action")
        );
        assert!(
            err(&|r| {
                r.then[0].after = None;
            })
            .contains("needs something to happen first")
        );
        // More losses: a whole number, 1 to 10.
        assert!(
            err(&|r| {
                r.then[0] = more_losses(0.0, true, Action::StopForDay);
            })
            .contains("whole number")
        );
        assert!(
            err(&|r| {
                r.then[0] = more_losses(1.5, true, Action::StopForDay);
            })
            .contains("whole number")
        );
        // A step never repeats an earlier trigger with a looser value.
        let mut down = rule(DayPnlPct, -2.0);
        down.action = Action::PauseMinutes(60);
        down.then = vec![day_down(-2.0, Action::StopForDay)];
        assert!(down.validate().unwrap_err().contains("down more than 2%"));
        down.then = vec![day_down(-1.0, Action::StopForDay)];
        assert!(down.validate().is_err());
        down.then = vec![
            day_down(-3.0, Action::PauseMinutes(60)),
            day_down(-2.5, Action::StopForDay),
        ];
        assert!(down.validate().unwrap_err().contains("down more than 3%"));
        down.then = vec![
            day_down(-3.0, Action::PauseMinutes(60)),
            day_down(-4.0, Action::StopForDay),
        ];
        assert_eq!(down.validate(), Ok(()));
        // Only more losses or the day's loss can set a step off.
        assert!(
            err(&|r| {
                r.then[0].after = Some(Limit {
                    metric: TradesDay,
                    op: Op::Max,
                    value: 1.0,
                    window: Window::Day,
                });
            })
            .contains("can only follow")
        );
        // Closing every trade is a valid later step even though the chain is checked at entry.
        let mut c = rule(LossesDay, 3.0);
        c.action = Action::StopForDay;
        c.then = vec![ChainStep {
            after: None,
            same_day: false,
            action: Action::CloseTrades,
        }];
        assert_eq!(c.validate(), Ok(()));
        // But a plain entry rule still cannot close trades.
        c.then.clear();
        c.action = Action::CloseTrades;
        assert!(c.validate().is_err());
    }

    #[test]
    fn a_chain_reads_link_by_link_from_fixed_words() {
        assert_eq!(
            describe(&chain()),
            "Pause trading for 30 min after 2 losses in a row. Then, 1 more loss today: stop all trading for the day. Then: close all trades"
        );
        assert_eq!(
            describe_links(&chain()),
            vec![
                "Pause trading for 30 min after 2 losses in a row".to_string(),
                "1 more loss today: stop all trading for the day".to_string(),
                "Straight after: close all trades".to_string(),
            ]
        );
        let mut r = chain();
        r.then = vec![more_losses(2.0, false, Action::StopForDay)];
        assert_eq!(
            describe(&r),
            "Pause trading for 30 min after 2 losses in a row. Then, 2 more losses: stop all trading for the day"
        );
        let mut d = rule(DayPnlPct, -2.0);
        d.action = Action::PauseMinutes(60);
        d.then = vec![day_down(-3.5, Action::StopForDay)];
        assert_eq!(
            describe(&d),
            "Pause trading for 60 min once the day is down 2%. Then, once the day is down 3.5%: stop all trading for the day"
        );
        // A plain rule reads exactly as before.
        assert_eq!(
            describe(&rule(LossStreak, 2.0)),
            "No new trades after 2 losses in a row"
        );
        assert_eq!(describe_links(&rule(LossStreak, 2.0)).len(), 1);
        // The message when a later link fires.
        assert_eq!(
            step_message(&chain(), 2),
            "non-negotiable: 1 more loss today, step 2 of 3 of your rule. Trading stops until tomorrow."
        );
        assert_eq!(
            step_message(&chain(), 3),
            "non-negotiable: Straight after, step 3 of 3 of your rule. The trades are closed."
        );
    }

    #[test]
    fn a_chain_fires_in_order_once_each_and_starts_over_the_next_day() {
        let r = chain();
        let mut p = Progress::default();
        let at = |losses: u32, streak: u32, day: i64| {
            with(|f| {
                f.losses_day = losses;
                f.loss_streak = streak;
                f.day_utc = day;
            })
        };
        // One loss: nothing.
        assert!(advance(&r, &mut p, &at(1, 1, 100), 1).is_empty());
        // Second loss in a row: the pause, and nothing else (the next link needs one more loss after it).
        assert_eq!(
            advance(&r, &mut p, &at(2, 2, 100), 2),
            vec![(1, Action::PauseMinutes(30))]
        );
        assert_eq!((p.fired_on(100), p.losses_at), (1, 2));
        // Checked again with nothing new: nothing fires twice.
        assert!(advance(&r, &mut p, &at(2, 2, 100), 3).is_empty());
        // A win does not arm the next link; a loss after the pause fires the stop and, straight after, the close.
        assert!(advance(&r, &mut p, &at(2, 0, 100), 4).is_empty());
        assert_eq!(
            advance(&r, &mut p, &at(3, 1, 100), 5),
            vec![(2, Action::StopForDay), (3, Action::CloseTrades)]
        );
        assert_eq!(p.fired_ms, vec![2, 5, 5]);
        // Everything has fired: nothing more today.
        assert!(advance(&r, &mut p, &at(6, 4, 100), 6).is_empty());
        // The next trading day the chain starts over: losses from yesterday do not count.
        assert!(advance(&r, &mut p, &at(0, 0, 101), 7).is_empty());
        assert_eq!(p.fired_on(101), 0);
        assert_eq!(p.fired_on(100), 0, "yesterday's progress is gone");
        assert_eq!(
            advance(&r, &mut p, &at(2, 2, 101), 8),
            vec![(1, Action::PauseMinutes(30))]
        );
    }

    #[test]
    fn only_losses_after_the_step_above_count() {
        // 3 losses in a day pauses; 2 more after that stops.
        let mut r = rule(LossesDay, 3.0);
        r.action = Action::PauseMinutes(20);
        r.then = vec![more_losses(2.0, true, Action::StopForDay)];
        let mut p = Progress::default();
        let at = |losses: u32| {
            with(|f| {
                f.losses_day = losses;
                f.day_utc = 7;
            })
        };
        // The engine missed the third loss and sees five at once: the first link fires, and the
        // two losses that set it off do not count toward the next one.
        assert_eq!(
            advance(&r, &mut p, &at(5), 1),
            vec![(1, Action::PauseMinutes(20))]
        );
        assert!(advance(&r, &mut p, &at(6), 2).is_empty());
        assert_eq!(
            advance(&r, &mut p, &at(7), 3),
            vec![(2, Action::StopForDay)]
        );
    }

    #[test]
    fn a_day_loss_chain_steps_down_as_the_day_falls() {
        let mut r = rule(DayPnlPct, -2.0);
        r.action = Action::PauseMinutes(60);
        r.then = vec![day_down(-3.0, Action::StopForDay)];
        let mut p = Progress::default();
        let at = |pnl: f64| {
            with(|f| {
                f.day_pnl_pct = pnl;
                f.day_utc = 9;
            })
        };
        assert!(advance(&r, &mut p, &at(-1.0), 1).is_empty());
        assert_eq!(
            advance(&r, &mut p, &at(-3.2), 2),
            vec![(1, Action::PauseMinutes(60)), (2, Action::StopForDay)],
            "a fall past both lines fires both, in order"
        );
        // A chain scoped to gold is not set off by a check about another market.
        let mut gold = r.clone();
        gold.when.symbols = vec!["XAUUSD".into()];
        let mut q = Progress::default();
        assert!(
            advance(
                &gold,
                &mut q,
                &with(|f| {
                    f.day_pnl_pct = -5.0;
                    f.day_utc = 9;
                    f.symbol = "BTCUSD".into();
                }),
                1
            )
            .is_empty()
        );
        // A plain rule has no chain to advance.
        assert!(
            advance(
                &rule(LossesDay, 1.0),
                &mut Progress::default(),
                &at(-9.0),
                1
            )
            .is_empty()
        );
    }

    #[test]
    fn all_news_and_session_open_wait_enforce_and_parse_plain_english() {
        // 1. All-news blackout blocks within window, allows outside.
        let r_all = rule(MinutesToAllNews, 15.0);
        assert!(r_all.validate().is_ok());
        assert_eq!(
            describe(&r_all),
            "No entries within 15 min of any scheduled news"
        );
        assert!(
            check(
                &[r_all.clone()],
                Event::Entry,
                &with(|f| f.minutes_to_all_news = Some(10.0))
            )
            .is_err()
        );
        assert!(
            check(
                &[r_all.clone()],
                Event::Entry,
                &with(|f| f.minutes_to_all_news = Some(20.0))
            )
            .is_ok()
        );

        // 2. SessionOpenWait blocks first N min after London (08:00), NY (13:00 UK), US Cash (14:30 UK), Asia (00:00 UK).
        let r_open = rule(SessionOpenWait, 15.0);
        assert!(r_open.validate().is_ok());
        assert_eq!(
            describe(&r_open),
            "Wait 15 min after a session opens before entering"
        );
        // Day 20417 = 2025-11-25 (GMT, London offset 0, NY offset -300 -> NY 08:00 = 13:00 UTC, US Cash 09:30 = 14:30 UTC)
        let at_utc = |h: u32, m: u32| {
            with(|f| {
                f.day_utc = 20417;
                f.weekday = 2;
                f.minute_of_day_utc = h * 60 + m;
            })
        };
        assert!(
            check(&[r_open.clone()], Event::Entry, &at_utc(8, 7)).is_err(),
            "08:07 London should be blocked"
        );
        assert!(
            check(&[r_open.clone()], Event::Entry, &at_utc(8, 15)).is_ok(),
            "08:15 London should be allowed"
        );
        assert!(
            check(&[r_open.clone()], Event::Entry, &at_utc(13, 10)).is_err(),
            "13:10 UK (NY open +10m) should be blocked"
        );
        assert!(
            check(&[r_open.clone()], Event::Entry, &at_utc(14, 35)).is_err(),
            "14:35 UK (US Cash +5m) should be blocked"
        );
        assert!(
            check(&[r_open.clone()], Event::Entry, &at_utc(15, 0)).is_ok(),
            "15:00 UK should be allowed"
        );

        // 3. Plain English reader recognizes red-book, all-news, and session-open wait.
        let red = crate::rules_english::read_book("No trading 30 min around red book news");
        assert_eq!(red.rules.len(), 1);
        assert_eq!(red.rules[0].rule.limit.metric, Metric::MinutesToNews);
        let any = crate::rules_english::read_book("No trading 15 min around any news");
        assert_eq!(any.rules.len(), 1);
        assert_eq!(any.rules[0].rule.limit.metric, Metric::MinutesToAllNews);
        let open = crate::rules_english::read_book("Wait 15 minutes after session open");
        assert_eq!(open.rules.len(), 1);
        assert_eq!(open.rules[0].rule.limit.metric, Metric::SessionOpenWait);
    }
}
