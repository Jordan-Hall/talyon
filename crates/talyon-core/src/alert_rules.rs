//! A member's price alerts: the one rule every place that watches them uses.
//!
//! The phone engine (with the broker's prices), the website (through WASM,
//! `wasm_policy::evaluate_price_alert`) and the hub's backstop (with its own
//! prices, while the phone sleeps) all call [`evaluate_price`] and
//! [`evaluate_mark`], so they cannot disagree about when an alert fires. The
//! hub keeps the rules per member and decides, with [`claim_allowed`], which
//! of two places that saw the same move gets to notify.
//!
//! Pure: no clock, no storage, no I/O. The caller owns the [`RuleState`].

use serde::{Deserialize, Serialize};

/// Two places that see one move (the phone a tick after the broker, the hub
/// on its five-second feed) claim it within this much of each other.
pub const DEDUPE_WINDOW_MS: i64 = 30_000;
/// The default pause between repeats of an "every time" alert.
pub const DEFAULT_COOLDOWN_MS: i64 = 60_000;
/// A % move is measured against at most this many remembered prices across
/// its window, so the state stays small enough to save on every quote.
pub const MAX_SAMPLES: usize = 120;
pub const SOUNDS: [&str; 4] = ["default", "chime", "bell", "silent"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
    #[default]
    Either,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowEvent {
    LargeTrade,
    Sweep,
    Iceberg,
    Absorption,
    StopRun,
    Pulled,
    Wall,
}

impl FlowEvent {
    /// The order-flow engine's mark code (`talyon_orderflow::detect::MarkKind::code`).
    pub fn from_mark(code: &str) -> Option<FlowEvent> {
        match code {
            "large_lot" => Some(FlowEvent::LargeTrade),
            "sweep" => Some(FlowEvent::Sweep),
            "iceberg" => Some(FlowEvent::Iceberg),
            "absorption" => Some(FlowEvent::Absorption),
            "stop_run" => Some(FlowEvent::StopRun),
            "pulled" => Some(FlowEvent::Pulled),
            "wall" => Some(FlowEvent::Wall),
            _ => None,
        }
    }
    fn words(self) -> &'static str {
        match self {
            FlowEvent::LargeTrade => "a large trade",
            FlowEvent::Sweep => "a sweep",
            FlowEvent::Iceberg => "an iceberg",
            FlowEvent::Absorption => "absorption",
            FlowEvent::StopRun => "a stop run",
            FlowEvent::Pulled => "size pulled",
            FlowEvent::Wall => "a wall",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    Above {
        level: f64,
    },
    Below {
        level: f64,
    },
    /// Crossing the level, from the side the price was on before.
    Cross {
        level: f64,
        #[serde(default)]
        direction: Direction,
    },
    /// `pct` percent from the oldest price inside the last `window_ms`.
    PctMove {
        pct: f64,
        window_ms: i64,
        #[serde(default)]
        direction: Direction,
    },
    /// A mark from the order-flow engine (BTC only, where the brand has it).
    Orderflow {
        event: FlowEvent,
        #[serde(default)]
        min_qty: Option<f64>,
    },
}

impl Trigger {
    pub fn level(&self) -> Option<f64> {
        match *self {
            Trigger::Above { level } | Trigger::Below { level } | Trigger::Cross { level, .. } => {
                Some(level)
            }
            _ => None,
        }
    }
    /// The same alert at another price (a dragged alert line).
    pub fn with_level(self, to: f64) -> Trigger {
        match self {
            Trigger::Above { .. } => Trigger::Above { level: to },
            Trigger::Below { .. } => Trigger::Below { level: to },
            Trigger::Cross { direction, .. } => Trigger::Cross {
                level: to,
                direction,
            },
            other => other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum QuoteSide {
    Bid,
    Ask,
    #[default]
    Mid,
}

impl QuoteSide {
    pub fn price(self, bid: f64, ask: f64) -> f64 {
        match self {
            QuoteSide::Bid => bid,
            QuoteSide::Ask => ask,
            QuoteSide::Mid => bid + (ask - bid) / 2.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    Once,
    Every,
}

fn default_cooldown() -> i64 {
    DEFAULT_COOLDOWN_MS
}
fn default_sound() -> String {
    "default".into()
}
fn one() -> i64 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlertRule {
    pub id: String,
    /// The broker's spelling where the alert was made (`XAUUSDm`).
    pub symbol: String,
    pub trigger: Trigger,
    #[serde(default)]
    pub side: QuoteSide,
    #[serde(default)]
    pub repeat: Repeat,
    #[serde(default = "default_cooldown")]
    pub cooldown_ms: i64,
    #[serde(default)]
    pub expires_ms: Option<i64>,
    #[serde(default)]
    pub note: String,
    #[serde(default = "default_sound")]
    pub sound: String,
    #[serde(default)]
    pub paused: bool,
    /// Where a firing is also posted as JSON (https only); empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub webhook_url: String,
    /// Bumped by every edit: an edited alert is a new alert for firing and dedupe.
    #[serde(default = "one")]
    pub version: i64,
    #[serde(default)]
    pub created_ms: i64,
    #[serde(default)]
    pub updated_ms: i64,
}

impl AlertRule {
    /// What the hub, the engine and the forms refuse, in one place.
    pub fn validate(&self) -> Result<(), String> {
        let hook = self.webhook_url.trim();
        if !hook.is_empty()
            && (!hook.starts_with("https://")
                || hook.len() > 500
                || hook.contains(char::is_whitespace))
        {
            return Err("The webhook must be an https:// address".into());
        }
        let bad = |m: &str| Err(m.to_string());
        if self.id.trim().is_empty() || self.id.len() > 128 {
            return bad("Give the alert an id of at most 128 characters");
        }
        if self.symbol.trim().is_empty() || self.symbol.len() > 64 {
            return bad("Choose a market for the alert");
        }
        if self.note.chars().count() > 1000 {
            return bad("Keep the note to 1000 characters");
        }
        if !SOUNDS.contains(&self.sound.as_str()) {
            return bad("Choose a sound: default, chime, bell or silent");
        }
        if self.cooldown_ms < 0 || self.cooldown_ms > 7 * 86_400_000 {
            return bad("The pause between repeats must be between 0 and 7 days");
        }
        if self.version < 1 {
            return bad("Invalid alert version");
        }
        if let Some(e) = self.expires_ms {
            if e <= 0 {
                return bad("Invalid expiry");
            }
        }
        match self.trigger {
            Trigger::Above { level } | Trigger::Below { level } | Trigger::Cross { level, .. } => {
                if !level.is_finite() || level <= 0.0 {
                    return bad("The price must be a positive number");
                }
            }
            Trigger::PctMove { pct, window_ms, .. } => {
                if !pct.is_finite() || pct <= 0.0 || pct > 100.0 {
                    return bad("The move must be between 0 and 100%");
                }
                if !(60_000..=7 * 86_400_000).contains(&window_ms) {
                    return bad("The window must be between 1 minute and 7 days");
                }
            }
            Trigger::Orderflow { min_qty, .. } => {
                if !is_bitcoin(&self.symbol) {
                    return bad(
                        "Order-flow alerts work on Bitcoin for now: gold's order flow is read on your phone, not by the engine.",
                    );
                }
                if let Some(q) = min_qty {
                    if !q.is_finite() || q < 0.0 {
                        return bad("The minimum size must be zero or more");
                    }
                }
            }
        }
        Ok(())
    }

    pub fn is_orderflow(&self) -> bool {
        matches!(self.trigger, Trigger::Orderflow { .. })
    }

    /// One line for a list: "Gold at or above 2400".
    pub fn describe(&self) -> String {
        let market = market_name(&self.symbol);
        let dir = |d: Direction| match d {
            Direction::Up => " up",
            Direction::Down => " down",
            Direction::Either => "",
        };
        match self.trigger {
            Trigger::Above { level } => format!("{market} at or above {}", num(level)),
            Trigger::Below { level } => format!("{market} at or below {}", num(level)),
            Trigger::Cross { level, direction } => {
                format!("{market} crosses{} {}", dir(direction), num(level))
            }
            Trigger::PctMove {
                pct,
                window_ms,
                direction,
            } => format!(
                "{market} moves{} {}% within {}",
                dir(direction),
                num(pct),
                window(window_ms)
            ),
            Trigger::Orderflow { event, .. } => {
                format!("{market}: {} in the order flow", event.words())
            }
        }
    }

    /// The notification for one firing: a title and one line.
    pub fn fire_text(&self, fire: &Fire) -> (String, String) {
        let title = format!("{} price alert", market_name(&self.symbol));
        let mut body = match self.trigger {
            Trigger::Above { level } => format!(
                "Price is at or above {}. Now {}.",
                num(level),
                num(fire.price)
            ),
            Trigger::Below { level } => format!(
                "Price is at or below {}. Now {}.",
                num(level),
                num(fire.price)
            ),
            Trigger::Cross { level, .. } => format!(
                "Price crossed {} {}. Now {}.",
                if fire.upward { "above" } else { "below" },
                num(level),
                num(fire.price)
            ),
            Trigger::PctMove { window_ms, .. } => format!(
                "Price moved {}{}% within {}. Now {}.",
                if fire.change_pct.unwrap_or(0.0) >= 0.0 {
                    "+"
                } else {
                    "\u{2212}"
                },
                num(fire.change_pct.unwrap_or(0.0).abs()),
                window(window_ms),
                num(fire.price)
            ),
            Trigger::Orderflow { event, .. } => {
                let e = event.words();
                format!(
                    "{}{} at {}.",
                    e[..1].to_uppercase(),
                    &e[1..],
                    num(fire.price)
                )
            }
        };
        if !self.note.trim().is_empty() {
            body.push(' ');
            body.push_str(self.note.trim());
        }
        (title, body)
    }
}

/// Why an alert stopped watching for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finished {
    Fired,
    Expired,
}

/// What a watcher remembers between quotes for one alert.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RuleState {
    /// The version these memories belong to; another version starts afresh.
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub last_price: Option<f64>,
    #[serde(default)]
    pub last_ms: Option<i64>,
    /// Whether an above/below condition held on the last quote.
    #[serde(default)]
    pub met: bool,
    #[serde(default)]
    pub fired_count: u64,
    #[serde(default)]
    pub last_fired_ms: Option<i64>,
    #[serde(default)]
    pub finished: Option<Finished>,
    /// (time, price) across a % move's window, oldest first.
    #[serde(default)]
    pub samples: Vec<(i64, f64)>,
}

impl RuleState {
    /// The state for `rule`: kept while the version is the same, else fresh.
    pub fn for_rule(self, rule: &AlertRule) -> RuleState {
        if self.version == rule.version {
            self
        } else {
            RuleState {
                version: rule.version,
                ..RuleState::default()
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fire {
    pub price: f64,
    pub at_ms: i64,
    pub upward: bool,
    /// For a % move: the price it was measured from and the change.
    pub reference: Option<f64>,
    pub change_pct: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    Quiet,
    Fired(Fire),
    Expired,
}

/// What a list shows for an alert now.
pub fn status(rule: &AlertRule, state: &RuleState, now_ms: i64) -> &'static str {
    match state.finished {
        Some(Finished::Fired) => return "fired",
        Some(Finished::Expired) => return "expired",
        None => {}
    }
    if rule.expires_ms.is_some_and(|e| now_ms >= e) {
        return "expired";
    }
    if rule.paused {
        return "paused";
    }
    "watching"
}

/// Checks that apply before any trigger: finished, expired, paused, stale.
fn gate(rule: &AlertRule, st: &mut RuleState, at_ms: i64) -> Option<Outcome> {
    if st.finished.is_some() {
        return Some(Outcome::Quiet);
    }
    if rule.expires_ms.is_some_and(|e| at_ms >= e) {
        st.finished = Some(Finished::Expired);
        return Some(Outcome::Expired);
    }
    if rule.paused {
        // Resuming starts again from the next quote: a level crossed while
        // paused must not fire the moment the alert comes back.
        st.last_price = None;
        st.last_ms = None;
        st.met = false;
        st.samples.clear();
        return Some(Outcome::Quiet);
    }
    None
}

fn cooling(rule: &AlertRule, st: &RuleState, at_ms: i64) -> bool {
    rule.repeat == Repeat::Every
        && st
            .last_fired_ms
            .is_some_and(|last| at_ms - last < rule.cooldown_ms)
}

fn record(rule: &AlertRule, st: &mut RuleState, fire: Fire) -> Outcome {
    st.fired_count += 1;
    st.last_fired_ms = Some(fire.at_ms);
    if rule.repeat == Repeat::Once {
        st.finished = Some(Finished::Fired);
    }
    Outcome::Fired(fire)
}

/// One quote (already on the alert's side: bid, ask or mid) for one alert.
/// Out-of-order and repeated quotes change nothing.
pub fn evaluate_price(rule: &AlertRule, st: &mut RuleState, price: f64, at_ms: i64) -> Outcome {
    if st.version != rule.version {
        *st = RuleState {
            version: rule.version,
            ..RuleState::default()
        };
    }
    if !price.is_finite() || price <= 0.0 || at_ms <= 0 {
        return Outcome::Quiet;
    }
    if let Some(o) = gate(rule, st, at_ms) {
        return o;
    }
    if let Some(last) = st.last_ms {
        if at_ms < last || (at_ms == last && st.last_price == Some(price)) {
            return Outcome::Quiet;
        }
    }
    let previous = st.last_price;
    st.last_price = Some(price);
    st.last_ms = Some(at_ms);
    let hit: Option<Fire> = match rule.trigger {
        Trigger::Above { level } | Trigger::Below { level } => {
            let now = if matches!(rule.trigger, Trigger::Above { .. }) {
                price >= level
            } else {
                price <= level
            };
            let rising = !st.met && now;
            st.met = now;
            rising.then_some(Fire {
                price,
                at_ms,
                upward: matches!(rule.trigger, Trigger::Above { .. }),
                reference: None,
                change_pct: None,
            })
        }
        Trigger::Cross { level, direction } => previous.and_then(|p| {
            let up = p < level && price >= level;
            let down = p > level && price <= level;
            let ok = match direction {
                Direction::Up => up,
                Direction::Down => down,
                Direction::Either => up || down,
            };
            ok.then_some(Fire {
                price,
                at_ms,
                upward: up,
                reference: None,
                change_pct: None,
            })
        }),
        Trigger::PctMove {
            pct,
            window_ms,
            direction,
        } => {
            st.samples.retain(|(t, _)| at_ms - *t <= window_ms);
            let reference = st.samples.first().map(|(_, p)| *p);
            let step = (window_ms / MAX_SAMPLES as i64).max(1_000);
            if st.samples.last().is_none_or(|(t, _)| at_ms - *t >= step) {
                st.samples.push((at_ms, price));
                if st.samples.len() > MAX_SAMPLES + 1 {
                    st.samples.remove(0);
                }
            }
            reference.and_then(|r| {
                let change = (price - r) / r * 100.0;
                let ok = match direction {
                    Direction::Up => change >= pct,
                    Direction::Down => change <= -pct,
                    Direction::Either => change.abs() >= pct,
                };
                ok.then_some(Fire {
                    price,
                    at_ms,
                    upward: change > 0.0,
                    reference: Some(r),
                    change_pct: Some(change),
                })
            })
        }
        Trigger::Orderflow { .. } => None,
    };
    let Some(fire) = hit else {
        return Outcome::Quiet;
    };
    if cooling(rule, st, at_ms) {
        return Outcome::Quiet;
    }
    if let Trigger::PctMove { .. } = rule.trigger {
        // The next alert needs a new move of its own, from here.
        st.samples = vec![(at_ms, price)];
    }
    record(rule, st, fire)
}

/// One order-flow mark (`large_lot`, `sweep`, `iceberg`, ...) for one alert.
pub fn evaluate_mark(
    rule: &AlertRule,
    st: &mut RuleState,
    mark: &str,
    price: f64,
    qty: f64,
    at_ms: i64,
) -> Outcome {
    if st.version != rule.version {
        *st = RuleState {
            version: rule.version,
            ..RuleState::default()
        };
    }
    let Trigger::Orderflow { event, min_qty } = rule.trigger else {
        return Outcome::Quiet;
    };
    if FlowEvent::from_mark(mark) != Some(event) || at_ms <= 0 {
        return Outcome::Quiet;
    }
    if let Some(o) = gate(rule, st, at_ms) {
        return o;
    }
    if min_qty.is_some_and(|m| qty < m) || cooling(rule, st, at_ms) {
        return Outcome::Quiet;
    }
    if st.last_fired_ms.is_some_and(|t| at_ms <= t) {
        return Outcome::Quiet;
    }
    record(
        rule,
        st,
        Fire {
            price,
            at_ms,
            upward: true,
            reference: None,
            change_pct: None,
        },
    )
}

/// Whether a firing at `at_ms` may notify, given the times this version of
/// the alert already notified. A "once" alert notifies once; an "every time"
/// alert not within its pause (at least [`DEDUPE_WINDOW_MS`]) of another.
pub fn claim_allowed(rule: &AlertRule, earlier_ms: &[i64], at_ms: i64) -> bool {
    match rule.repeat {
        Repeat::Once => earlier_ms.is_empty(),
        Repeat::Every => {
            let gap = rule.cooldown_ms.max(DEDUPE_WINDOW_MS);
            earlier_ms.iter().all(|t| (t - at_ms).abs() >= gap)
        }
    }
}

/// The id two places agree on for one firing, so a retried claim is the same claim.
pub fn trigger_id(rule: &AlertRule, at_ms: i64) -> String {
    format!("{}:{}:{at_ms}", rule.id, rule.version)
}

pub fn is_bitcoin(symbol: &str) -> bool {
    symbol.trim().to_ascii_uppercase().starts_with("BTC")
}

/// The market's name in a sentence: Gold, Bitcoin, else the symbol.
pub fn market_name(symbol: &str) -> String {
    let s = symbol.trim().to_ascii_uppercase();
    if s.starts_with("XAU") || s.starts_with("GOLD") {
        "Gold".into()
    } else if s.starts_with("BTC") {
        "Bitcoin".into()
    } else if s.starts_with("DXY") || s.starts_with("USDX") {
        "Dollar index".into()
    } else if let Some(index) = crate::model::index_symbol(&s) {
        match index {
            "SP500" => "S&P 500".into(),
            "NAS100" => "Nasdaq 100".into(),
            _ => "Germany 40".into(),
        }
    } else {
        symbol.trim().to_string()
    }
}

/// The broker-neutral market a symbol is on (`XAUUSDm` → `XAUUSD`), so the
/// hub can watch a phone's alert with its own feed's names.
pub fn canonical_symbol(symbol: &str) -> String {
    let s: String = symbol
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    // SP500 / NAS100 / GER40 and their other names (US500, GER30, ...).
    if let Some(index) = crate::model::index_symbol(&s) {
        return index.into();
    }
    for base in [
        "XAUUSD", "BTCUSD", "XAGUSD", "EURUSD", "GBPUSD", "USDJPY", "US30", "DXY",
    ] {
        if s.starts_with(base) {
            return base.into();
        }
    }
    s
}

fn num(v: f64) -> String {
    let s = format!("{v:.5}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() { "0".into() } else { s.into() }
}

fn window(ms: i64) -> String {
    let m = ms / 60_000;
    if m % 1440 == 0 {
        let d = m / 1440;
        format!("{d} day{}", if d == 1 { "" } else { "s" })
    } else if m % 60 == 0 {
        let h = m / 60;
        format!("{h} hour{}", if h == 1 { "" } else { "s" })
    } else {
        format!("{m} minute{}", if m == 1 { "" } else { "s" })
    }
}

/// The JSON surface for the website's WASM build and any host without Rust:
/// `{"rule":{..},"state":{..}|null,"price":2400.5,"time_ms":..}` or, for an
/// order-flow mark, `{"rule":..,"state":..,"mark":"sweep","price":..,"qty":..,"time_ms":..}`.
/// Answers `{"ok":true,"state":{..},"fired":{..}|null,"expired":bool,"text":[title,body]|null}`.
pub fn evaluate_json(input: &str) -> String {
    #[derive(Deserialize)]
    struct In {
        rule: AlertRule,
        #[serde(default)]
        state: Option<RuleState>,
        price: f64,
        time_ms: i64,
        #[serde(default)]
        mark: Option<String>,
        #[serde(default)]
        qty: f64,
    }
    let parsed: Result<In, _> = if input.len() > 256 * 1024 {
        Err(serde::de::Error::custom("input too large"))
    } else {
        serde_json::from_str(input)
    };
    let request = match parsed {
        Ok(r) => r,
        Err(e) => return serde_json::json!({"ok": false, "error": e.to_string()}).to_string(),
    };
    if let Err(e) = request.rule.validate() {
        return serde_json::json!({"ok": false, "error": e}).to_string();
    }
    let mut st = request.state.unwrap_or_default().for_rule(&request.rule);
    let outcome = match &request.mark {
        Some(mark) => evaluate_mark(
            &request.rule,
            &mut st,
            mark,
            request.price,
            request.qty,
            request.time_ms,
        ),
        None => evaluate_price(&request.rule, &mut st, request.price, request.time_ms),
    };
    let (fired, text) = match outcome {
        Outcome::Fired(f) => (Some(f), Some(request.rule.fire_text(&f))),
        _ => (None, None),
    };
    serde_json::json!({"ok": true, "state": st, "fired": fired, "expired": outcome == Outcome::Expired,
        "trigger_id": fired.map(|f| trigger_id(&request.rule, f.at_ms)), "text": text,
        "status": status(&request.rule, &st, request.time_ms)}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(trigger: Trigger) -> AlertRule {
        AlertRule {
            id: "a1".into(),
            symbol: "XAUUSD".into(),
            trigger,
            side: QuoteSide::Mid,
            repeat: Repeat::Once,
            cooldown_ms: DEFAULT_COOLDOWN_MS,
            expires_ms: None,
            note: String::new(),
            sound: "default".into(),
            paused: false,
            webhook_url: String::new(),
            version: 1,
            created_ms: 1,
            updated_ms: 1,
        }
    }
    fn fired(o: Outcome) -> bool {
        matches!(o, Outcome::Fired(_))
    }
    fn run(r: &AlertRule, st: &mut RuleState, ticks: &[(i64, f64)]) -> Vec<i64> {
        ticks
            .iter()
            .filter_map(|&(t, p)| fired(evaluate_price(r, st, p, t)).then_some(t))
            .collect()
    }

    #[test]
    fn cross_either_way_needs_a_previous_side_and_fires_both_directions() {
        let mut r = rule(Trigger::Cross {
            level: 100.0,
            direction: Direction::Either,
        });
        r.repeat = Repeat::Every;
        r.cooldown_ms = 0;
        let mut st = RuleState::default();
        // The first quote only learns the side, even on the far side of the line.
        assert_eq!(
            run(
                &r,
                &mut st,
                &[(1, 105.0), (2, 106.0), (3, 99.0), (4, 98.0), (5, 101.0)]
            ),
            vec![3, 5]
        );
        let Outcome::Fired(f) = evaluate_price(&r, &mut st, 99.5, 6) else {
            panic!()
        };
        assert!(!f.upward);
    }

    #[test]
    fn cross_up_ignores_a_fall_and_touching_the_level_counts() {
        let r = rule(Trigger::Cross {
            level: 100.0,
            direction: Direction::Up,
        });
        let mut st = RuleState::default();
        assert_eq!(
            run(
                &r,
                &mut st,
                &[(1, 101.0), (2, 99.0), (3, 100.0), (4, 98.0), (5, 102.0)]
            ),
            vec![3]
        );
        assert_eq!(st.finished, Some(Finished::Fired));
    }

    #[test]
    fn above_fires_at_once_when_already_there_and_again_only_on_returning() {
        let mut r = rule(Trigger::Above { level: 100.0 });
        r.repeat = Repeat::Every;
        r.cooldown_ms = 0;
        let mut st = RuleState::default();
        assert_eq!(
            run(
                &r,
                &mut st,
                &[(1, 101.0), (2, 102.0), (3, 99.0), (4, 100.0), (5, 103.0)]
            ),
            vec![1, 4]
        );
    }

    #[test]
    fn once_fires_once_and_every_time_waits_out_the_cooldown() {
        let r = rule(Trigger::Cross {
            level: 100.0,
            direction: Direction::Either,
        });
        let mut st = RuleState::default();
        assert_eq!(
            run(
                &r,
                &mut st,
                &[(1_000, 99.0), (2_000, 101.0), (3_000, 99.0), (4_000, 101.0)]
            ),
            vec![2_000]
        );
        assert_eq!(st.fired_count, 1);

        let mut every = r.clone();
        every.repeat = Repeat::Every;
        every.cooldown_ms = 10_000;
        let mut st = RuleState::default();
        let ticks = [
            (1_000, 99.0),
            (2_000, 101.0),
            (3_000, 99.0),
            (11_000, 101.0),
            (12_500, 99.0),
            (13_000, 101.0),
        ];
        assert_eq!(run(&every, &mut st, &ticks), vec![2_000, 12_500]);
        assert_eq!(st.finished, None);
    }

    #[test]
    fn pct_move_measures_from_the_oldest_price_inside_the_window() {
        let r = rule(Trigger::PctMove {
            pct: 1.0,
            window_ms: 60_000,
            direction: Direction::Either,
        });
        let mut st = RuleState::default();
        // +0.9% inside the window is not enough; the 100 from 70 s ago has left
        // the window by the time 101 prints, so that is not +1% either.
        assert_eq!(
            run(
                &r,
                &mut st,
                &[(1_000, 100.0), (30_000, 100.9), (71_000, 101.0)]
            ),
            Vec::<i64>::new()
        );
        // From 100.9 (30 s), a fall to 99.8 within the minute is −1.09%.
        let Outcome::Fired(f) = evaluate_price(&r, &mut st, 99.8, 80_000) else {
            panic!("should fire")
        };
        assert_eq!(f.reference, Some(100.9));
        assert!(f.change_pct.unwrap() < -1.0 && !f.upward);
    }

    #[test]
    fn pct_move_direction_and_rearm_need_a_new_move() {
        let mut r = rule(Trigger::PctMove {
            pct: 2.0,
            window_ms: 300_000,
            direction: Direction::Up,
        });
        r.repeat = Repeat::Every;
        r.cooldown_ms = 0;
        let mut st = RuleState::default();
        assert_eq!(
            run(
                &r,
                &mut st,
                &[
                    (1_000, 100.0),
                    (5_000, 97.0),
                    (9_000, 102.5),
                    (13_000, 103.0),
                    (17_000, 105.0)
                ]
            ),
            vec![9_000, 17_000]
        );
    }

    #[test]
    fn expiry_stops_the_alert_and_says_so_once() {
        let mut r = rule(Trigger::Above { level: 100.0 });
        r.expires_ms = Some(5_000);
        let mut st = RuleState::default();
        assert_eq!(evaluate_price(&r, &mut st, 99.0, 1_000), Outcome::Quiet);
        assert_eq!(evaluate_price(&r, &mut st, 101.0, 5_000), Outcome::Expired);
        assert_eq!(evaluate_price(&r, &mut st, 102.0, 6_000), Outcome::Quiet);
        assert_eq!(status(&r, &st, 6_000), "expired");
        assert_eq!(st.fired_count, 0);
    }

    #[test]
    fn pause_skips_quotes_and_resume_does_not_fire_on_a_cross_made_while_paused() {
        let mut r = rule(Trigger::Cross {
            level: 100.0,
            direction: Direction::Either,
        });
        let mut st = RuleState::default();
        evaluate_price(&r, &mut st, 99.0, 1);
        r.paused = true;
        assert_eq!(evaluate_price(&r, &mut st, 101.0, 2), Outcome::Quiet);
        assert_eq!(status(&r, &st, 2), "paused");
        r.paused = false;
        assert_eq!(evaluate_price(&r, &mut st, 102.0, 3), Outcome::Quiet);
        assert!(fired(evaluate_price(&r, &mut st, 99.0, 4)));
    }

    #[test]
    fn stale_repeated_and_invalid_quotes_change_nothing() {
        let r = rule(Trigger::Cross {
            level: 100.0,
            direction: Direction::Either,
        });
        let mut st = RuleState::default();
        evaluate_price(&r, &mut st, 99.0, 10);
        assert_eq!(evaluate_price(&r, &mut st, 101.0, 9), Outcome::Quiet);
        assert_eq!(evaluate_price(&r, &mut st, f64::NAN, 11), Outcome::Quiet);
        assert_eq!(evaluate_price(&r, &mut st, 99.0, 10), Outcome::Quiet);
        assert!(
            fired(evaluate_price(&r, &mut st, 101.0, 10)),
            "a different price in the same millisecond still counts"
        );
    }

    #[test]
    fn an_edit_starts_the_alert_afresh() {
        let mut r = rule(Trigger::Above { level: 100.0 });
        let mut st = RuleState::default();
        assert!(fired(evaluate_price(&r, &mut st, 101.0, 1)));
        assert_eq!(evaluate_price(&r, &mut st, 102.0, 2), Outcome::Quiet);
        r.trigger = r.trigger.with_level(110.0);
        r.version = 2;
        assert_eq!(evaluate_price(&r, &mut st, 105.0, 3), Outcome::Quiet);
        assert!(fired(evaluate_price(&r, &mut st, 111.0, 4)));
        assert_eq!(st.fired_count, 1, "the count belongs to the version");
    }

    #[test]
    fn orderflow_marks_match_their_kind_size_and_cooldown() {
        let mut r = rule(Trigger::Orderflow {
            event: FlowEvent::Sweep,
            min_qty: Some(5.0),
        });
        r.symbol = "BTCUSD".into();
        r.repeat = Repeat::Every;
        r.cooldown_ms = 10_000;
        assert!(r.validate().is_ok());
        let mut st = RuleState::default();
        assert_eq!(
            evaluate_mark(&r, &mut st, "iceberg", 60_000.0, 10.0, 1_000),
            Outcome::Quiet
        );
        assert_eq!(
            evaluate_mark(&r, &mut st, "sweep", 60_000.0, 2.0, 1_000),
            Outcome::Quiet
        );
        assert!(fired(evaluate_mark(
            &r, &mut st, "sweep", 60_000.0, 6.0, 1_000
        )));
        assert_eq!(
            evaluate_mark(&r, &mut st, "sweep", 60_000.0, 6.0, 5_000),
            Outcome::Quiet
        );
        assert!(fired(evaluate_mark(
            &r, &mut st, "sweep", 60_100.0, 6.0, 12_000
        )));
        assert_eq!(
            evaluate_price(&r, &mut st, 61_000.0, 13_000),
            Outcome::Quiet
        );
        let mut gold = r.clone();
        gold.symbol = "XAUUSD".into();
        assert!(gold.validate().is_err());
    }

    #[test]
    fn absorption_stop_run_pulled_and_wall_marks_fire_their_own_alerts() {
        for (mark, event) in [
            ("absorption", FlowEvent::Absorption),
            ("stop_run", FlowEvent::StopRun),
            ("pulled", FlowEvent::Pulled),
            ("wall", FlowEvent::Wall),
        ] {
            assert_eq!(FlowEvent::from_mark(mark), Some(event));
            let mut r = rule(Trigger::Orderflow {
                event,
                min_qty: None,
            });
            r.symbol = "BTCUSD".into();
            r.repeat = Repeat::Every;
            r.cooldown_ms = 10_000;
            assert!(r.validate().is_ok());
            let mut st = RuleState::default();
            assert_eq!(
                evaluate_mark(&r, &mut st, "sweep", 60_000.0, 9.0, 1_000),
                Outcome::Quiet
            );
            assert!(
                fired(evaluate_mark(&r, &mut st, mark, 60_000.0, 9.0, 1_000)),
                "{mark} fires"
            );
            assert_eq!(
                evaluate_mark(&r, &mut st, mark, 60_000.0, 9.0, 5_000),
                Outcome::Quiet,
                "{mark} cooldown"
            );
            assert!(
                fired(evaluate_mark(&r, &mut st, mark, 60_000.0, 9.0, 12_000)),
                "{mark} again after the pause"
            );
            let json = serde_json::to_string(&r.trigger).unwrap();
            assert!(json.contains(&format!("\"event\":\"{mark}\"")), "{json}");
            let mut gold = r.clone();
            gold.symbol = "XAUUSD".into();
            assert!(
                gold.validate()
                    .unwrap_err()
                    .contains("gold's order flow is read on your phone")
            );
        }
        assert_eq!(
            FlowEvent::from_mark("large_lot"),
            Some(FlowEvent::LargeTrade)
        );
        assert_eq!(FlowEvent::from_mark("nonsense"), None);
    }

    #[test]
    fn claims_dedupe_one_move_seen_twice_but_not_a_later_one() {
        let mut r = rule(Trigger::Above { level: 100.0 });
        assert!(claim_allowed(&r, &[], 1_000));
        assert!(!claim_allowed(&r, &[1_000], 900_000));
        r.repeat = Repeat::Every;
        r.cooldown_ms = 0;
        // The phone at 59.9 s and the hub at 60.1 s saw the same move.
        assert!(!claim_allowed(&r, &[59_900], 60_100));
        assert!(claim_allowed(&r, &[59_900], 59_900 + DEDUPE_WINDOW_MS));
        r.cooldown_ms = 120_000;
        assert!(!claim_allowed(&r, &[0], 100_000));
    }

    #[test]
    fn validation_refuses_what_no_watcher_can_check() {
        assert!(rule(Trigger::Above { level: 0.0 }).validate().is_err());
        assert!(
            rule(Trigger::PctMove {
                pct: 1.0,
                window_ms: 1_000,
                direction: Direction::Up
            })
            .validate()
            .is_err()
        );
        let mut r = rule(Trigger::Above { level: 1.0 });
        r.sound = "siren".into();
        assert!(r.validate().is_err());
        let legacy: AlertRule = serde_json::from_str(
            r#"{"id":"x","symbol":"XAUUSDm","trigger":{"type":"cross","level":2400}}"#,
        )
        .unwrap();
        assert_eq!(
            legacy.trigger,
            Trigger::Cross {
                level: 2400.0,
                direction: Direction::Either
            }
        );
        assert_eq!(
            (legacy.repeat, legacy.version, legacy.sound.as_str()),
            (Repeat::Once, 1, "default")
        );
        assert_eq!(canonical_symbol("xauusd.m"), "XAUUSD");
        assert_eq!(canonical_symbol("BTCUSDm"), "BTCUSD");
        assert_eq!(canonical_symbol("GER30"), "GER40");
        assert_eq!(canonical_symbol("US500.r"), "SP500");
        assert_eq!(canonical_symbol("NAS100"), "NAS100");
        assert_eq!(market_name("SP500"), "S&P 500");
    }

    #[test]
    fn words_name_the_market_and_sign_the_move() {
        let mut r = rule(Trigger::PctMove {
            pct: 1.5,
            window_ms: 3_600_000,
            direction: Direction::Down,
        });
        r.note = "Watch the London open".into();
        assert_eq!(r.describe(), "Gold moves down 1.5% within 1 hour");
        let (title, body) = r.fire_text(&Fire {
            price: 2350.0,
            at_ms: 1,
            upward: false,
            reference: Some(2390.0),
            change_pct: Some(-1.67),
        });
        assert_eq!(title, "Gold price alert");
        assert_eq!(
            body,
            "Price moved \u{2212}1.67% within 1 hour. Now 2350. Watch the London open"
        );
    }

    #[test]
    fn json_surface_round_trips_state() {
        let r = rule(Trigger::Cross {
            level: 100.0,
            direction: Direction::Either,
        });
        let first: serde_json::Value = serde_json::from_str(&evaluate_json(
            &serde_json::json!({"rule": r, "price": 99.0, "time_ms": 1}).to_string(),
        ))
        .unwrap();
        assert_eq!(first["ok"], true);
        assert!(first["fired"].is_null());
        let second: serde_json::Value = serde_json::from_str(&evaluate_json(
            &serde_json::json!({"rule": r, "state": first["state"], "price": 101.0, "time_ms": 2})
                .to_string(),
        ))
        .unwrap();
        assert_eq!(second["fired"]["price"], 101.0);
        assert_eq!(second["trigger_id"], "a1:1:2");
        assert_eq!(second["status"], "fired");
        let bad: serde_json::Value = serde_json::from_str(&evaluate_json("{}")).unwrap();
        assert_eq!(bad["ok"], false);
    }
}

/// The JSON a webhook receives when its alert fires.
pub fn webhook_payload(
    rule: &AlertRule,
    title: &str,
    body: &str,
    price: f64,
    at_ms: i64,
) -> serde_json::Value {
    serde_json::json!({
        "id": rule.id, "version": rule.version, "symbol": rule.symbol, "price": price,
        "at_ms": at_ms, "title": title, "body": body, "note": rule.note,
    })
}

#[cfg(not(target_arch = "wasm32"))]
/// Posts a firing to the alert's webhook, off the tick path; a failure is logged, never retried.
#[cfg(not(target_arch = "wasm32"))]
pub fn post_webhook(rule: &AlertRule, title: &str, body: &str, price: f64, at_ms: i64) {
    static WEBHOOK_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let url = rule.webhook_url.trim().to_string();
    if url.is_empty() {
        return;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let payload = webhook_payload(rule, title, body, price, at_ms);
    let client = WEBHOOK_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        })
        .clone();
    handle.spawn(async move {
        if let Err(e) = client
            .post(&url)
            .json(&payload)
            .send()
            .await
            .and_then(|r| r.error_for_status())
        {
            tracing::warn!("price alert webhook failed: {e}");
        }
    });
}

#[cfg(test)]
mod webhook_tests {
    use super::*;

    fn rule(hook: &str) -> AlertRule {
        serde_json::from_value(serde_json::json!({"id":"a","symbol":"XAUUSD","trigger":{"type":"above","level":2001},"webhook_url":hook})).unwrap()
    }

    #[test]
    fn a_webhook_must_be_https_and_is_posted_with_the_firing() {
        assert!(rule("http://example.com/hook").validate().is_err());
        assert!(rule("https://exa mple.com").validate().is_err());
        assert!(rule("https://example.com/hook").validate().is_ok());
        assert!(rule("").validate().is_ok());
        let p = webhook_payload(
            &rule("https://example.com/hook"),
            "XAUUSD above 2001",
            "2001.5",
            2001.5,
            7,
        );
        assert_eq!(p["symbol"], "XAUUSD");
        assert_eq!(p["price"], 2001.5);
        assert_eq!(p["at_ms"], 7);
        assert!(
            serde_json::to_value(rule(""))
                .unwrap()
                .get("webhook_url")
                .is_none()
        );
    }
}
