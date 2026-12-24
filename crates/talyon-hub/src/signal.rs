//! A Telegram message read into the event the phones receive.
//!
//! The reading is gd-core's own `signals::parse::read`, with the channel's
//! dialect and default symbol from the hub's channel table, so a phone sees
//! exactly what the desk would make of the same post. The hub never trades;
//! it only says what was called.
//!
//! The event is the hub's own stable shape (below), not gd-core's internal
//! enum, so the desk's parser can change without breaking installed apps.

use std::collections::HashMap;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use talyon_core::model::Side;
use talyon_core::signals::inbox::Inbound;
use talyon_core::signals::parse::{self, Action, Dialect, Draft, Intent};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A new trade.
    Call,
    /// A change to a trade the channel already called.
    Management,
    /// Pull what has not filled: "cancel", "missed it", a target reported.
    Cancel,
    /// Talk, not a trade. Stored, never pushed or streamed.
    None,
    /// The desk's own health, for the platform's owners: not a trade.
    Status,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Call => "call",
            Kind::Management => "management",
            Kind::Cancel => "cancel",
            Kind::None => "none",
            Kind::Status => "status",
        }
    }
}

/// What a phone receives: over the stream, from `/v1/signals`, and (as an id
/// and summary) in a push.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SignalEvent {
    /// Always "signal", so a stream frame says what it is.
    #[serde(rename = "type")]
    pub frame: String,
    /// The hub's event id: increasing, the resume point for a reconnect.
    pub id: i64,
    pub kind: Kind,
    pub channel_id: i64,
    pub channel: String,
    pub message_id: i64,
    pub reply_to: Option<i64>,
    /// A correction of a message already sent: same `message_id`, new text.
    pub edited: bool,
    /// Transcribed from a voice note; numbers may be misheard.
    pub voice: bool,
    /// When Telegram says it was posted, and when the hub had it.
    pub at_ms: i64,
    pub received_ms: i64,
    /// The message as the channel wrote it.
    pub text: String,
    pub call: Option<Call>,
    #[serde(default)]
    pub actions: Vec<ManageAction>,
    /// The call is the channel's previous one again ("same level").
    #[serde(default)]
    pub repeat: bool,
    /// The price shorthand was read against ("89" near 4390), when known.
    pub reference_price: Option<f64>,
    /// The TradingView snapshot posted with the signal, as a hub path
    /// (`/v1/signals/<id>/image`, signed-in, same brand). Present only once the
    /// image is fetched and only for a brand with the switch on; absent keys
    /// keep older apps reading the event as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    /// Posted in a forum topic: the topic's id, the group's own id when
    /// `channel_id` is the topic's channel (gd-core `signals::topics`), and
    /// the topic's title when known. A phone hands the engine the group's id
    /// and the topic, and the engine finds the topic's channel itself. Absent
    /// outside forums, so older apps read the event as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_channel_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Call {
    pub symbol: String,
    /// "buy" | "sell"; absent when the message did not say.
    pub side: Option<String>,
    pub entries: Vec<f64>,
    pub entry_is_range: bool,
    pub market: bool,
    pub stop: Option<f64>,
    pub hard_stop: Option<f64>,
    pub targets: Vec<f64>,
    pub stop_distance_pips: Option<f64>,
    pub size_multiple: f64,
}

impl From<&Draft> for Call {
    fn from(d: &Draft) -> Self {
        Call {
            symbol: d.symbol.clone(),
            side: d.side.map(|s| match s {
                Side::Buy => "buy".to_string(),
                Side::Sell => "sell".to_string(),
            }),
            entries: d.entries.clone(),
            entry_is_range: d.entry_is_range,
            market: d.market,
            stop: d.stop,
            hard_stop: d.hard_stop,
            targets: d.targets.clone(),
            stop_distance_pips: d.stop_distance_pips,
            size_multiple: d.size_multiple,
        }
    }
}

/// gd-core's `Action`, in a shape an app can switch on.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ManageAction {
    SetStop { price: f64 },
    StopPips { pips: f64 },
    StopToTarget { target: usize },
    Breakeven,
    CloseAt { hour: u8, minute: u8 },
    Trail { pips: f64 },
    SetTargets { targets: Vec<f64> },
    PartialClose { fraction: f64 },
    CloseAll,
    Cancel,
    CancelAtCandleClose { minutes: u32 },
    EntryMissed,
    TargetHit { target: usize },
    StopOnClose { level: f64, minutes: u32 },
    CancelPending,
}

impl From<&Action> for ManageAction {
    fn from(a: &Action) -> Self {
        match a {
            Action::SetStop(p) => ManageAction::SetStop { price: *p },
            Action::StopPips(p) => ManageAction::StopPips { pips: *p },
            Action::StopToTarget(t) => ManageAction::StopToTarget { target: *t },
            // The wire has one word for both; each engine reads the post itself.
            Action::Breakeven | Action::BreakevenAtLimit => ManageAction::Breakeven,
            Action::CloseAt { hour, minute } => ManageAction::CloseAt {
                hour: *hour,
                minute: *minute,
            },
            Action::Trail { pips } => ManageAction::Trail { pips: *pips },
            Action::SetTargets(t) => ManageAction::SetTargets { targets: t.clone() },
            Action::PartialClose { fraction } => ManageAction::PartialClose {
                fraction: *fraction,
            },
            Action::CloseAll => ManageAction::CloseAll,
            Action::Cancel => ManageAction::Cancel,
            Action::CancelAtCandleClose { minutes } => {
                ManageAction::CancelAtCandleClose { minutes: *minutes }
            }
            Action::EntryMissed => ManageAction::EntryMissed,
            Action::TargetHit(t) => ManageAction::TargetHit { target: *t },
            Action::StopOnClose { level, minutes } => ManageAction::StopOnClose {
                level: *level,
                minutes: *minutes,
            },
            Action::CancelPending => ManageAction::CancelPending,
        }
    }
}

fn is_cancel(a: &Action) -> bool {
    matches!(
        a,
        Action::Cancel
            | Action::CancelAtCandleClose { .. }
            | Action::EntryMissed
            | Action::CancelPending
    )
}

/// A live Bid/Ask quote cached on the hub (from `gd-desk` MT5 stream or public spot feed).
#[derive(Debug, Clone)]
pub struct LiveQuote {
    pub bid: f64,
    pub ask: f64,
    pub mid: f64,
    pub at_ms: i64,
    pub source: &'static str,
}

/// Real-time tick pushed over `GET /v1/public/market/ticks` (free, anonymous SSE stream).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickEvent {
    pub symbol: String,
    pub bid: f64,
    pub ask: f64,
    pub price: f64,
    pub spread: f64,
    pub source: String,
    /// What the price really is when it is a stand-in or has no spread.
    #[serde(default)]
    pub note: String,
    pub updated_ms: i64,
}

/// Prices to read shorthand against, per symbol: a live one when a quote
/// source is configured, the last full price a channel called otherwise, and
/// a fixed one from the config before either.
pub struct References {
    live: RwLock<HashMap<String, LiveQuote>>,
    learned: RwLock<HashMap<String, f64>>,
    fixed: HashMap<String, f64>,
    tick_tx: tokio::sync::broadcast::Sender<TickEvent>,
}

impl Default for References {
    fn default() -> Self {
        let (tick_tx, _) = tokio::sync::broadcast::channel(512);
        Self {
            live: RwLock::default(),
            learned: RwLock::default(),
            fixed: HashMap::new(),
            tick_tx,
        }
    }
}

/// A live quote older than this is not trusted over a called price.
const LIVE_FOR_MS: i64 = 5 * 60 * 1000;

impl References {
    pub fn new(fixed: HashMap<String, f64>) -> Self {
        Self {
            fixed,
            ..Default::default()
        }
    }

    pub fn subscribe_ticks(&self) -> tokio::sync::broadcast::Receiver<TickEvent> {
        self.tick_tx.subscribe()
    }

    pub fn set_live(&self, symbol: &str, price: f64, at_ms: i64) {
        self.set_live_quote(symbol, price, price, "live_broker_feed", at_ms);
    }

    pub fn set_live_quote(
        &self,
        symbol: &str,
        bid: f64,
        ask: f64,
        source: &'static str,
        at_ms: i64,
    ) {
        if bid.is_finite() && ask.is_finite() && bid > 0.0 && ask > 0.0 {
            let key = symbol.trim().to_ascii_uppercase();
            let mid = (bid + ask) * 0.5;
            let changed = {
                let mut map = self.live.write().unwrap();
                let prev = map.get(&key);
                let is_diff = match prev {
                    Some(p) => {
                        (p.bid - bid).abs() > 1e-9
                            || (p.ask - ask).abs() > 1e-9
                            || p.source != source
                    }
                    None => true,
                };
                map.insert(
                    key.clone(),
                    LiveQuote {
                        bid,
                        ask,
                        mid,
                        at_ms,
                        source,
                    },
                );
                is_diff
            };
            if changed {
                let _ = self.tick_tx.send(TickEvent {
                    note: crate::paper::quote_note(&key, source),
                    symbol: key,
                    bid,
                    ask,
                    price: mid,
                    spread: (ask - bid).max(0.0),
                    source: source.to_string(),
                    updated_ms: at_ms,
                });
            }
        }
    }

    /// Snapshot of all fresh live Bid/Ask quotes keyed by canonical uppercase symbol.
    pub fn live_quotes(&self, now_ms: i64) -> HashMap<String, LiveQuote> {
        self.live
            .read()
            .unwrap()
            .iter()
            .filter(|(_, q)| now_ms - q.at_ms < LIVE_FOR_MS)
            .map(|(k, q)| (k.clone(), q.clone()))
            .collect()
    }

    fn learn(&self, symbol: &str, price: f64) {
        if price.is_finite() && price > 0.0 {
            self.learned
                .write()
                .unwrap()
                .insert(symbol.to_uppercase(), price);
        }
    }

    /// While the broker's feed is down, shorthand is read against the public
    /// price: a restart forgets the last call, and the config's fixed price can
    /// be hundreds out. The price is never "live" here, so nothing is scored
    /// or alerted on it.
    pub fn fall_back_to(&self, public: &References, now_ms: i64) {
        for (symbol, price, _) in public.live_all(now_ms) {
            if self.live_price(&symbol, now_ms).is_none() {
                self.learn(&symbol, price);
            }
        }
    }

    pub fn price(&self, symbol: &str, now_ms: i64) -> Option<f64> {
        self.live_price(symbol, now_ms)
            .or_else(|| self.fallback(symbol))
    }

    /// The live price, when one is fresh.
    /// Every fresh live price: (symbol, price, quoted at).
    pub fn live_all(&self, now_ms: i64) -> Vec<(String, f64, i64)> {
        self.live
            .read()
            .unwrap()
            .iter()
            .filter(|(_, q)| now_ms - q.at_ms < LIVE_FOR_MS)
            .map(|(s, q)| (s.clone(), q.mid, q.at_ms))
            .collect()
    }

    pub fn live(&self, symbol: &str, now_ms: i64) -> Option<f64> {
        self.live_price(symbol, now_ms)
    }

    fn live_price(&self, symbol: &str, now_ms: i64) -> Option<f64> {
        let key = symbol.to_uppercase();
        self.live
            .read()
            .unwrap()
            .get(&key)
            .filter(|q| now_ms - q.at_ms < LIVE_FOR_MS)
            .map(|q| q.mid)
    }

    fn fallback(&self, symbol: &str) -> Option<f64> {
        let key = symbol.to_uppercase();
        self.learned
            .read()
            .unwrap()
            .get(&key)
            .copied()
            .or_else(|| self.fixed.get(&key).copied())
    }

    /// The price to read a message against. Live when fresh; otherwise a full
    /// price the message itself writes, near the fallback, rather than the
    /// fallback: a stale fixed 4000 read "BUY 4390 / SL 4380" as a call a
    /// hundred out and moved it to 3990 (the reader repairs slipped
    /// hundreds against the market, so the market it is given must be real).
    pub fn for_message(&self, symbol: &str, text: &str, now_ms: i64) -> Option<f64> {
        if let Some(p) = self.live_price(symbol, now_ms) {
            return Some(p);
        }
        let fallback = self.fallback(symbol)?;
        let written = text
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter_map(|w| w.trim_matches('.').parse::<f64>().ok())
            .find(|p| *p >= 1_000.0 && (p / fallback - 1.0).abs() < 0.3);
        Some(written.unwrap_or(fallback))
    }
}

/// The channel settings the reader needs.
pub struct ReaderConfig<'a> {
    pub default_symbol: &'a str,
    pub dialect: &'a serde_json::Value,
}

/// Read one message. `last_calls` is each channel's most recent call, for
/// "same level" and "re-enter at 77".
pub fn read(
    msg: &Inbound,
    cfg: &ReaderConfig,
    refs: &References,
    last_calls: &mut HashMap<i64, Draft>,
    received_ms: i64,
) -> SignalEvent {
    let dialect: Dialect = serde_json::from_value(cfg.dialect.clone()).unwrap_or_default();
    let symbol = if cfg.default_symbol.is_empty() {
        "XAUUSD"
    } else {
        cfg.default_symbol
    };
    let reference = refs.for_message(symbol, &msg.text, received_ms);
    // A forum post is read by its topic's reader, and "same level" means that
    // topic's last call: each topic of a group is its own trader.
    let reader_id = talyon_core::signals::topics::channel_key(msg.channel_id, msg.topic_id);
    let intent = parse::read(
        reader_id,
        &msg.text,
        &dialect,
        symbol,
        reference.unwrap_or(0.0),
    );
    let (intent, repeat) = match intent {
        Intent::Again => match last_calls.get(&reader_id) {
            Some(call) => (Intent::Open(call.clone()), true),
            None => (Intent::None, false),
        },
        Intent::AgainAt(price) => match last_calls.get(&reader_id) {
            Some(call) => (Intent::Open(parse::at_price(call, price)), true),
            None => (Intent::None, false),
        },
        other => (other, false),
    };
    let (kind, call, actions) = match &intent {
        Intent::Open(d) => {
            last_calls.insert(reader_id, d.clone());
            if let Some(first) = d.entries.first() {
                refs.learn(
                    if d.symbol.is_empty() {
                        symbol
                    } else {
                        &d.symbol
                    },
                    *first,
                );
            }
            (Kind::Call, Some(Call::from(d)), Vec::new())
        }
        Intent::Manage(actions) if !actions.is_empty() => {
            let kind = if actions.iter().all(is_cancel) {
                Kind::Cancel
            } else {
                Kind::Management
            };
            (kind, None, actions.iter().map(ManageAction::from).collect())
        }
        _ => (Kind::None, None, Vec::new()),
    };
    SignalEvent {
        frame: "signal".into(),
        id: 0,
        kind,
        channel_id: msg.channel_id,
        channel: msg.channel.clone(),
        message_id: msg.message_id,
        reply_to: msg.reply_to,
        edited: msg.edited,
        voice: msg.voice,
        at_ms: msg.at_ms,
        received_ms,
        text: msg.text.clone(),
        call,
        actions,
        repeat,
        reference_price: reference,
        image_url: None,
        topic_id: msg.topic_id,
        parent_channel_id: None,
        topic: msg.topic.clone(),
    }
}

impl SignalEvent {
    /// One line for a notification.
    pub fn summary(&self) -> String {
        match (&self.kind, &self.call) {
            (Kind::Call, Some(c)) => {
                let side = c.side.as_deref().unwrap_or("?").to_uppercase();
                let at = match c.entries.as_slice() {
                    [] => "market".to_string(),
                    [one] => format!("{one}"),
                    [first, .., last] => format!("{first}-{last}"),
                };
                let mut s = format!("{side} {} @ {at}", c.symbol);
                if let Some(sl) = c.stop {
                    s.push_str(&format!(" SL {sl}"));
                }
                if let Some(tp) = c.targets.first() {
                    s.push_str(&format!(" TP {tp}"));
                }
                s
            }
            (Kind::Cancel, _) => "Cancel unfilled orders".into(),
            _ => {
                let mut t: String = self.text.chars().take(120).collect();
                if self.text.chars().count() > 120 {
                    t.push('…');
                }
                t
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(text: &str) -> Inbound {
        Inbound {
            channel_id: -42,
            channel: "Test".into(),
            message_id: 7,
            text: text.into(),
            at_ms: 1,
            ..Default::default()
        }
    }

    #[test]
    fn a_call_is_read_by_the_desk_reader() {
        let refs = References::new([("XAUUSD".to_string(), 4390.0)].into());
        let cfg = ReaderConfig {
            default_symbol: "XAUUSD",
            dialect: &serde_json::json!({}),
        };
        let mut last = HashMap::new();
        let e = read(
            &msg("XAUUSD BUY 4390\nSL 4380\nTP 4400"),
            &cfg,
            &refs,
            &mut last,
            10,
        );
        assert_eq!(e.kind, Kind::Call, "{e:?}");
        let c = e.call.clone().unwrap();
        assert_eq!(
            (c.side.as_deref(), c.stop, c.targets.first().copied()),
            (Some("buy"), Some(4380.0), Some(4400.0))
        );
        assert_eq!(e.reference_price, Some(4390.0));
        assert!(
            e.summary().starts_with("BUY XAUUSD @ 4390"),
            "{}",
            e.summary()
        );
        assert!(last.contains_key(&-42));
    }

    /// A stale fixed reference of 4000 moved "BUY 4390" to 3990.
    #[test]
    fn a_full_price_is_not_moved_by_a_stale_reference() {
        let refs = References::new([("XAUUSD".to_string(), 4000.0)].into());
        let cfg = ReaderConfig {
            default_symbol: "XAUUSD",
            dialect: &serde_json::json!({}),
        };
        let e = read(
            &msg("XAUUSD BUY 4390
SL 4380
TP 4400"),
            &cfg,
            &refs,
            &mut HashMap::new(),
            10,
        );
        let c = e.call.clone().unwrap();
        assert_eq!(
            (c.entries.first().copied(), c.stop),
            (Some(4390.0), Some(4380.0)),
            "{e:?}"
        );
        // A live price wins when it is fresh.
        refs.set_live("XAUUSD", 4391.0, 5);
        assert_eq!(refs.for_message("XAUUSD", "BUY 90", 10), Some(4391.0));
    }

    /// Gold was near 3580 with the broker's feed down and 4290 in the config.
    #[test]
    fn shorthand_is_read_against_the_public_price_while_the_feed_is_down() {
        let refs = References::new([("XAUUSD".to_string(), 4290.0)].into());
        let public = References::new(Default::default());
        let now = 10_000_000;
        public.set_live("XAUUSD", 3579.6, now - LIVE_FOR_MS);
        refs.fall_back_to(&public, now);
        assert_eq!(refs.for_message("XAUUSD", "sell 78", now), Some(4290.0));
        public.set_live("XAUUSD", 3579.6, now);
        refs.fall_back_to(&public, now);
        assert_eq!(refs.for_message("XAUUSD", "sell 78", now), Some(3579.6));
        assert_eq!(refs.live("XAUUSD", now), None, "it is not a broker price");
        refs.set_live("XAUUSD", 3581.0, now);
        refs.fall_back_to(&public, now);
        assert_eq!(refs.for_message("XAUUSD", "sell 78", now), Some(3581.0));
    }

    /// A forum post comes in under the group with its topic: it is read by
    /// that topic's reader, and kept as that topic's last call. The group's
    /// own id (General) reads no call.
    #[test]
    fn a_forum_post_is_read_by_its_topics_reader() {
        const GROUP: i64 = -1001000000001;
        let refs = References::new([("XAUUSD".to_string(), 2896.0)].into());
        let cfg = ReaderConfig {
            default_symbol: "XAUUSD",
            dialect: &serde_json::json!({}),
        };
        let text = "Direction: BUY\u{a0}XAU/USD\nEntry: 2896_2891\nSL: 2886\nTP1: 2899\nTP2: 2903";
        let mut last = HashMap::new();
        let post = Inbound {
            channel_id: GROUP,
            topic_id: Some(17),
            ..msg(text)
        };
        let e = read(&post, &cfg, &refs, &mut last, 10);
        assert_eq!(e.kind, Kind::Call, "{e:?}");
        assert_eq!(e.call.as_ref().and_then(|c| c.stop), Some(2886.0));
        let maple = talyon_core::signals::topics::channel_key(GROUP, Some(17));
        assert!(last.contains_key(&maple) && !last.contains_key(&GROUP));
    }

    #[test]
    fn management_and_cancel_are_told_apart() {
        let refs = References::default();
        let cfg = ReaderConfig {
            default_symbol: "XAUUSD",
            dialect: &serde_json::json!({}),
        };
        let mut last = HashMap::new();
        let e = read(&msg("Close all now"), &cfg, &refs, &mut last, 10);
        assert_eq!(e.kind, Kind::Management, "{e:?}");
        assert!(e.actions.contains(&ManageAction::CloseAll));
        let e = read(
            &msg("Good morning traders, have a great day"),
            &cfg,
            &refs,
            &mut last,
            10,
        );
        assert_eq!(e.kind, Kind::None);
        let json = serde_json::to_value(ManageAction::SetStop { price: 1.5 }).unwrap();
        assert_eq!(json, serde_json::json!({"type": "set_stop", "price": 1.5}));
    }
}
