//! Live exchange order flow for strategies.
//!
//! The "order flow agrees" check (`Confirmation::Flow`) is the one rule that
//! says whether buyers or sellers were in charge. On broker candles that can
//! only be estimated from where each candle closed; the hub's exchange feed
//! counts real buying and selling, but only for Bitcoin. A strategy with that
//! check therefore runs only on Bitcoin, only while the live feed is fresh,
//! and reads the real exchange delta. Without the feed it is switched off with
//! a notice and stays off until the owner switches it on again.
//!
//! VWAP, relative volume and order blocks are not gated: VWAP and volume use
//! broker tick volume as a weight (no buyer or seller side), order blocks read
//! prices only, and the exchange feed's prices are not the broker's.
//!
//! Backtests and replays keep the candle estimate and say so ([`ESTIMATED_NOTE`]).
use super::confirm::Confirmation;
use super::strategy::Strategy;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// A report older than this means the live feed has stopped. The hub sends
/// order-flow frames every second and the phone asks for them every ~20 s,
/// so a minute allows two missed polls before a strategy is switched off.
pub const STALE_MS: i64 = 60_000;
/// After the engine starts, how long it waits for the first report before
/// treating the feed as stopped (the phone's poller needs a moment).
pub const GRACE_MS: i64 = 120_000;
/// The longest window an order-flow check may cover, and the live minutes kept.
pub const MAX_WINDOW_S: i64 = 86_400;
/// A gap between live minutes longer than this breaks the continuous record.
const HOLE_S: i64 = 300;
/// The last minutes of a window may not have arrived yet when a candle closes.
const LAG_S: i64 = 180;

/// What every replay of a strategy with an order-flow check says.
pub const ESTIMATED_NOTE: &str =
    "Order flow in this test is estimated from volume: the live exchange feed is not replayed.";

/// Live exchange delta between two UTC seconds (from inclusive, to exclusive),
/// or `None` when the live record does not cover that window.
pub type LiveDelta<'a> = &'a dyn Fn(i64, i64) -> Option<f64>;

/// One push of live order flow from the host (the phone polls the hub).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub symbol: String,
    /// The hub says its feed is up and fresh.
    pub live: bool,
    /// Why not, when not live: "off" (the brand's order flow is off), "stale", ...
    #[serde(default)]
    pub reason: String,
    /// Finished one-minute bars: `[start_ms, buy, sell]`.
    #[serde(default)]
    pub minutes: Vec<(i64, f64, f64)>,
}

/// Whether a market's live order flow can be used now.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Live,
    /// The engine has only just started and no report has come yet.
    Starting,
    /// Stopped, with the reason in words that finish a sentence.
    Down(String),
}

#[derive(Debug, Default)]
struct Market {
    received_ms: i64,
    live: bool,
    reason: String,
    /// Minute start (UTC seconds) to buy minus sell.
    minutes: BTreeMap<i64, f64>,
    /// Start of the record's last continuous run, UTC seconds.
    covered_from: Option<i64>,
}

#[derive(Debug)]
pub struct LiveFlow {
    started_ms: i64,
    markets: Mutex<HashMap<String, Market>>,
    /// Strategy id to the notice its owner sees (switched off, back again).
    notices: Mutex<HashMap<String, Notice>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Notice {
    pub name: String,
    pub symbol: String,
    /// Plain sentence.
    pub text: String,
    /// "off": switched off because the feed stopped; "back": the feed is back;
    /// "unsupported": it was on a market without live order flow.
    pub kind: String,
}

/// The broker-neutral key a market's live flow is filed under.
pub fn key(symbol: &str) -> String {
    crate::alert_rules::canonical_symbol(symbol)
}

/// Only Bitcoin has live exchange order flow.
pub fn has_live_feed(symbol: &str) -> bool {
    crate::alert_rules::is_bitcoin(symbol)
}

/// The order-flow checks a strategy holds (`bars` of each).
pub fn flow_checks(st: &Strategy) -> Vec<usize> {
    st.confirmations
        .iter()
        .filter_map(|c| match c {
            Confirmation::Flow { bars } => Some(*bars),
            _ => None,
        })
        .collect()
}

pub fn uses_flow(st: &Strategy) -> bool {
    !flow_checks(st).is_empty()
}

fn name(st: &Strategy) -> String {
    if st.name.trim().is_empty() {
        st.id.clone()
    } else {
        st.name.trim().to_string()
    }
}

/// Why a strategy with an order-flow check may not run, whatever the feed is
/// doing: it must trade Bitcoin only, and its window must fit in a day.
pub fn static_problem(st: &Strategy) -> Option<String> {
    let checks = flow_checks(st);
    if checks.is_empty() {
        return None;
    }
    let n = name(st);
    if st.symbols.is_empty() || !st.symbols.iter().all(|s| has_live_feed(s)) {
        return Some(format!(
            "{n} has an order-flow check, which needs live exchange order flow. Only Bitcoin has it: pick Bitcoin as its only market, or remove the order-flow check."
        ));
    }
    let tf = crate::candles::Timeframe::parse(&st.timeframe)
        .map(|t| t.seconds())
        .unwrap_or(0);
    if checks.iter().any(|b| *b as i64 * tf > MAX_WINDOW_S) {
        return Some(format!(
            "{n}'s order-flow check covers more than 24 hours of candles. Use fewer candles or a shorter timeframe."
        ));
    }
    None
}

/// Switches off saved strategies that could never read live order flow, so
/// old settings still load. Returns the notices to keep.
pub fn switch_off_unsupported(settings: &mut crate::settings::Settings) -> Vec<(String, Notice)> {
    let mut out = Vec::new();
    for st in settings.strategies.iter_mut().filter(|s| s.enabled) {
        if static_problem(st).is_none() {
            continue;
        }
        st.set_mode(super::strategy::RunMode::Off);
        let n = name(st);
        let text = format!(
            "{n} was switched off: its order-flow check needs live exchange order flow, which only Bitcoin has. Pick Bitcoin for it, or remove the order-flow check."
        );
        out.push((
            st.id.clone(),
            Notice {
                name: n,
                symbol: st.symbols.first().cloned().unwrap_or_default(),
                text,
                kind: "unsupported".into(),
            },
        ));
    }
    out
}

/// The ledger key the notices are kept under.
pub const NOTICES_KEY: &str = "flow_notices";

/// Adds notices to those kept in the ledger (the engine reads them at start).
#[cfg(not(target_arch = "wasm32"))]
pub fn save_notices(ledger: &crate::ledger::Ledger, add: Vec<(String, Notice)>) {
    let mut all: HashMap<String, Notice> = ledger
        .kv_get(NOTICES_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    all.extend(add);
    if let Ok(raw) = serde_json::to_string(&all) {
        let _ = ledger.kv_set(NOTICES_KEY, &raw);
    }
}

pub fn switched_off_text(name: &str, reason: &str) -> String {
    format!(
        "{name} was switched off: it reads live order flow, and {reason}. You can switch it on again when it is back."
    )
}
pub fn back_text(name: &str) -> String {
    format!("Live order flow for Bitcoin is back. You can switch {name} on again now.")
}
pub fn refusal_text(name: &str, reason: &str) -> String {
    format!("{name} reads live order flow, and {reason}. You can switch it on when it is back.")
}
pub const WAITING_TEXT: &str = "Waiting for enough live order flow to cover its check.";

fn down_reason(reason: &str) -> String {
    match reason {
        "off" => "live order flow is not available to your account".into(),
        "no_report" => "the live Bitcoin order flow has not started on this phone".into(),
        _ => "the live Bitcoin order flow has stopped".into(),
    }
}

/// Why this save may not switch a strategy with an order-flow check on:
/// going from off to on needs the market's live order flow running now.
pub fn refusal(
    before: &crate::settings::Settings,
    after: &crate::settings::Settings,
    status: impl Fn(&str) -> Status,
) -> Option<String> {
    for st in after
        .strategies
        .iter()
        .filter(|s| s.enabled && uses_flow(s))
    {
        if before.strategies.iter().any(|b| b.id == st.id && b.enabled) {
            continue;
        }
        let sym = st.symbols.first().map(String::as_str).unwrap_or("");
        match status(sym) {
            Status::Live => {}
            Status::Starting => {
                return Some(refusal_text(
                    &name(st),
                    "the live Bitcoin order flow is not running right now",
                ));
            }
            Status::Down(reason) => return Some(refusal_text(&name(st), &reason)),
        }
    }
    None
}

impl LiveFlow {
    /// After a save: a strategy switched on again, removed, or without its
    /// order-flow check no longer needs its notice. Returns whether any went.
    pub fn settle(&self, s: &crate::settings::Settings) -> bool {
        let mut notices = self.notices.lock().unwrap();
        let before = notices.len();
        notices.retain(|id, _| {
            s.strategies
                .iter()
                .any(|st| &st.id == id && !st.enabled && uses_flow(st))
        });
        notices.len() != before
    }

    pub fn new(started_ms: i64) -> Self {
        Self {
            started_ms,
            markets: Mutex::new(HashMap::new()),
            notices: Mutex::new(HashMap::new()),
        }
    }

    /// Takes a report received at `now_ms`.
    pub fn accept(&self, r: &Report, now_ms: i64) {
        let mut markets = self.markets.lock().unwrap();
        let m = markets.entry(key(&r.symbol)).or_default();
        let was_fresh = m.live && now_ms - m.received_ms <= STALE_MS;
        m.received_ms = now_ms;
        m.live = r.live && has_live_feed(&r.symbol);
        m.reason = if m.live {
            String::new()
        } else if r.reason.is_empty() {
            "stale".into()
        } else {
            r.reason.clone()
        };
        if !m.live {
            m.covered_from = None;
            return;
        }
        let mut incoming: Vec<(i64, f64)> = r
            .minutes
            .iter()
            .filter(|(t, b, s)| *t > 0 && b.is_finite() && s.is_finite())
            .map(|(t, b, s)| (t.div_euclid(1000) / 60 * 60, b - s))
            .collect();
        incoming.sort_by_key(|(t, _)| *t);
        if !was_fresh {
            // A new run starts with this report's first minute: nothing before
            // it is known to be continuous.
            m.covered_from = incoming.first().map(|(t, _)| *t);
        }
        let mut prev = m.minutes.keys().next_back().copied().filter(|_| was_fresh);
        for (t, d) in incoming {
            if let Some(p) = prev {
                if t - p > HOLE_S {
                    m.covered_from = Some(t);
                }
            }
            if m.covered_from.is_none() {
                m.covered_from = Some(t);
            }
            m.minutes.insert(t, d);
            prev = Some(prev.map_or(t, |p| p.max(t)));
        }
        let newest = m.minutes.keys().next_back().copied().unwrap_or(0);
        m.minutes = m.minutes.split_off(&(newest - MAX_WINDOW_S));
        if let (Some(c), Some(first)) = (m.covered_from, m.minutes.keys().next().copied()) {
            if c < first {
                m.covered_from = Some(first);
            }
        }
    }

    pub fn status(&self, symbol: &str, now_ms: i64) -> Status {
        if !has_live_feed(symbol) {
            return Status::Down("only Bitcoin has live exchange order flow".into());
        }
        let markets = self.markets.lock().unwrap();
        match markets.get(&key(symbol)) {
            None if now_ms - self.started_ms < GRACE_MS => Status::Starting,
            None => Status::Down(down_reason("no_report")),
            Some(m) if !m.live => Status::Down(down_reason(&m.reason)),
            Some(m) if now_ms - m.received_ms > STALE_MS => Status::Down(down_reason("stale")),
            Some(_) => Status::Live,
        }
    }

    /// The last time a report came for this market, unix ms.
    pub fn last_report_ms(&self, symbol: &str) -> Option<i64> {
        self.markets
            .lock()
            .unwrap()
            .get(&key(symbol))
            .map(|m| m.received_ms)
    }

    /// Live delta over `[from_s, to_s)`, when the market is live and its
    /// record covers the window (the last few minutes may still be on their way).
    pub fn delta(&self, symbol: &str, from_s: i64, to_s: i64, now_ms: i64) -> Option<f64> {
        if self.status(symbol, now_ms) != Status::Live {
            return None;
        }
        let markets = self.markets.lock().unwrap();
        let m = markets.get(&key(symbol))?;
        let covered_from = m.covered_from?;
        let newest = *m.minutes.keys().next_back()?;
        if covered_from > from_s || newest + 60 < to_s - LAG_S {
            return None;
        }
        Some(m.minutes.range(from_s..to_s).map(|(_, d)| d).sum())
    }

    pub fn notices(&self) -> HashMap<String, Notice> {
        self.notices.lock().unwrap().clone()
    }
    pub fn notice(&self, id: &str) -> Option<Notice> {
        self.notices.lock().unwrap().get(id).cloned()
    }
    pub fn set_notice(&self, id: &str, n: Notice) {
        self.notices.lock().unwrap().insert(id.to_string(), n);
    }
    pub fn clear_notice(&self, id: &str) -> bool {
        self.notices.lock().unwrap().remove(id).is_some()
    }
    pub fn load_notices(&self, raw: &str) {
        if let Ok(n) = serde_json::from_str::<HashMap<String, Notice>>(raw) {
            *self.notices.lock().unwrap() = n;
        }
    }
    pub fn notices_json(&self) -> String {
        serde_json::to_string(&*self.notices.lock().unwrap()).unwrap_or_default()
    }

    /// Notices of strategies switched off for a stopped feed become "you can
    /// switch it on again" once the feed is back. Returns whether any changed.
    pub fn refresh_back(&self, now_ms: i64) -> Vec<Notice> {
        let mut changed = Vec::new();
        let mut notices = self.notices.lock().unwrap();
        for n in notices.values_mut().filter(|n| n.kind == "off") {
            if self.status(&n.symbol, now_ms) == Status::Live {
                n.kind = "back".into();
                n.text = back_text(&n.name);
                changed.push(n.clone());
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(live: bool, from_s: i64, to_s: i64, per_min: f64) -> Report {
        let minutes = (from_s / 60..to_s / 60)
            .map(|m| (m * 60_000, per_min.max(0.0), (-per_min).max(0.0)))
            .collect();
        Report {
            symbol: "BTCUSD".into(),
            live,
            reason: String::new(),
            minutes,
        }
    }

    #[test]
    fn a_fresh_report_is_live_and_a_stale_one_is_not() {
        let f = LiveFlow::new(0);
        let now = 10_000_000;
        f.accept(&report(true, 3600, 7200, 1.0), now);
        assert_eq!(f.status("BTCUSDm", now + 1_000), Status::Live);
        assert!(
            matches!(f.status("BTCUSD", now + STALE_MS + 1), Status::Down(r) if r.contains("stopped"))
        );
        assert!(
            matches!(f.status("XAUUSD", now), Status::Down(_)),
            "gold never has live order flow"
        );
    }

    #[test]
    fn delta_needs_the_window_covered_and_sums_live_minutes() {
        let f = LiveFlow::new(0);
        let now = 10_000_000;
        f.accept(&report(true, 3600, 7200, -2.0), now);
        assert_eq!(f.delta("BTCUSD", 3600, 7200, now), Some(-120.0));
        assert_eq!(
            f.delta("BTCUSD", 0, 7200, now),
            None,
            "before the record began"
        );
        assert_eq!(
            f.delta("BTCUSD", 3600, 7200, now + STALE_MS + 1),
            None,
            "stale"
        );
    }

    #[test]
    fn a_stale_gap_starts_the_record_again() {
        let f = LiveFlow::new(0);
        f.accept(&report(true, 3600, 7200, 1.0), 1_000_000);
        f.accept(&report(true, 7200, 9000, 1.0), 1_000_000 + 5 * STALE_MS);
        assert_eq!(
            f.delta("BTCUSD", 3600, 9000, 1_000_000 + 5 * STALE_MS),
            None
        );
        assert!(
            f.delta("BTCUSD", 7200, 9000, 1_000_000 + 5 * STALE_MS)
                .is_some()
        );
    }

    #[test]
    fn the_brand_switch_off_reads_as_off_for_your_brand() {
        let f = LiveFlow::new(0);
        f.accept(
            &Report {
                symbol: "BTCUSD".into(),
                live: false,
                reason: "off".into(),
                minutes: vec![],
            },
            1_000,
        );
        assert_eq!(
            f.status("BTCUSD", 2_000),
            Status::Down("live order flow is not available to your account".into())
        );
    }

    #[test]
    fn no_report_is_starting_then_down() {
        let f = LiveFlow::new(1_000);
        assert_eq!(f.status("BTCUSD", 2_000), Status::Starting);
        assert!(matches!(
            f.status("BTCUSD", 1_000 + GRACE_MS + 1),
            Status::Down(_)
        ));
    }
}
