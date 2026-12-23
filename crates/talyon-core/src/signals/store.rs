//! What the engine remembers about signals between restarts.
//!
//! Three things, and they all matter across a restart: which messages have
//! been handled, which plans are waiting for an answer, and which baskets are
//! on. Lose the first and a restart re-trades yesterday's signals. Lose the
//! second and an approval taps into nothing. Lose the third and the layers of
//! a trade become unrelated positions that each manage themselves, which is
//! the one outcome this whole feature exists to prevent.
//!
//! It is kept as one JSON document in the ledger's key-value table, because it
//! is small, it is read and written whole, and a schema for it would be three
//! tables that always change together.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::Side;

use super::inbox::Pending;

/// A basket the engine is carrying: one signal, its legs, and the tickets the
/// broker gave them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Basket {
    pub id: String,
    pub channel_id: i64,
    pub channel: String,
    /// The message that opened it, so a reply to that message finds it again.
    pub message_id: i64,
    pub symbol: String,
    pub side: Side,
    pub opened_ms: i64,
    /// Broker tickets for the legs that were placed — filled or still pending.
    #[serde(default)]
    pub tickets: Vec<i64>,
    pub stop: f64,
    #[serde(default)]
    pub targets: Vec<f64>,
    /// Set once the basket has been taken to breakeven, so it is announced
    /// once rather than on every pass.
    #[serde(default)]
    pub risk_free: bool,
    /// Closed baskets are kept briefly so a late follow-up message has
    /// something to attach to rather than opening a new trade.
    #[serde(default)]
    pub closed_ms: i64,
    /// Set when the channel gave its stop as a candle closure rather than a
    /// level. The broker stop still exists, sat clear of the level so a wick
    /// cannot take it; this is what actually ends the trade.
    #[serde(default)]
    pub closure_stop: Option<ClosureStop>,
    /// The trail distance the channel asked for on this trade, in pips, in
    /// place of the channel's configured one.
    #[serde(default)]
    pub trail_pips: Option<f64>,
    /// Placed from a bare call ("🔴94 SELL") on the channel's default stop. A
    /// same-side call at nearly the same entry soon after completes it -- its
    /// stop, targets and layers -- rather than opening a second trade.
    #[serde(default)]
    pub bare: bool,
    /// When the channel said to close it ("cut it at <time>"), unix ms; 0
    /// when it did not.
    #[serde(default)]
    pub close_at_ms: i64,
    /// When what has not filled is to be pulled ("valid to the end of the
    /// candle"), unix ms; 0 when never.
    #[serde(default)]
    pub pending_until_ms: i64,
    /// The other side of a post that offered both ("whichever hits"), by
    /// basket id: whichever fills first, the other's unfilled orders go.
    #[serde(default)]
    pub pair: Option<String>,
    /// Legs not yet sent because an earlier one's broker result is still
    /// awaited. They go, in order, once it settles, unless the signal has
    /// stopped being worth placing by then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsent: Option<Unsent>,
    /// The forum topic its call was posted in (SIGNAL FORUM); None outside
    /// a forum. A post at the top of a topic manages that topic's trades only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic_id: Option<i64>,
    /// In a forum, the post its call answered: a trade idea may be posted as a
    /// reply to a short split call, and later management can answer either, so
    /// a reply to that post means this trade too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<i64>,
    /// The trader who made its call (a forum's "vip", "premium"...): their
    /// `source_rules` manage it. None for a channel with one voice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// What its open positions stood at, in account money, the last time the
    /// desk looked while any were open. When they have all gone it says
    /// whether the trade lost, for a trader's cool-off after losses, without
    /// waiting on the broker's slow history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_pnl: Option<f64>,
    /// Where its first entry filled, noted the first time a leg is seen open.
    /// The TP1 lock is measured from it, after that leg may have closed (a
    /// channel's part close, or the entries closed at TP1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_entry: Option<f64>,
    /// The lowest and highest price its call stated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<[f64; 2]>,
    /// When the channel put breakeven at the call's limit, unix ms; 0 when it
    /// has not.
    #[serde(default)]
    pub limit_breakeven_ms: i64,
}

/// "Risk free setup" posted this soon after breakeven at the limit says what
/// that made the trade, and is not an order to bring the stop in to the entry.
pub const LIMIT_BREAKEVEN_SAID_MS: i64 = 300_000;

/// Where "breakeven at the limit" puts the stop: the far price of the range.
pub fn far_limit(side: Side, zone: Option<[f64; 2]>) -> Option<f64> {
    zone.filter(|[lo, hi]| *lo > 0.0 && hi > lo)
        .map(|[lo, hi]| if side == Side::Buy { lo } else { hi })
}

/// A closed trade of a trader with a cool-off rule: when, and whether it
/// lost (see `source_rules::cooling_off`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceResult {
    pub channel_id: i64,
    pub source: String,
    pub closed_ms: i64,
    pub loss: bool,
}

/// What is left to place of a basket whose placement stopped on a leg the
/// broker had not yet confirmed. A slow dealer, or a phone on mobile data,
/// can take longer to answer than the send waits; the order usually went
/// on, and the rest of the signal is still wanted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unsent {
    /// The mutation id whose broker result is awaited.
    pub after: String,
    /// What is still to go, in order, each under its own mutation id, so a
    /// replay after a restart is the same request and never a second order.
    #[serde(default)]
    pub legs: Vec<UnsentLeg>,
    /// The words for the notification once it is all at the broker.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    /// When placement stopped, unix ms.
    pub since_ms: i64,
    /// How many legs the signal asked for in all.
    #[serde(default)]
    pub total: usize,
    /// Refusals met placing this basket so far, said once it has settled.
    #[serde(default)]
    pub refused: Vec<String>,
}

/// One leg waiting to be sent: its computed volume, entry, stop and target
/// are the command's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnsentLeg {
    pub id: String,
    pub command: crate::model::BrokerCommand,
}

/// A stop that only counts when a candle closes through it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClosureStop {
    pub level: f64,
    /// The candle it is judged on, in minutes.
    pub minutes: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub pending: Vec<Pending>,
    #[serde(default)]
    pub baskets: Vec<Basket>,
    /// Message ids already handled, per channel. Trimmed, because the only
    /// question it answers is "have we just seen this".
    #[serde(default)]
    pub seen: HashMap<i64, Vec<i64>>,
    /// How far each basket has got through its channel's take-profit plan,
    /// by basket id. Only baskets on a channel with a plan have one.
    #[serde(default)]
    pub take_profit: HashMap<String, super::take_profit::Progress>,
    /// What each channel has said that changes how its next messages read
    /// ("skip the next signals"), by channel id.
    #[serde(default)]
    pub contexts: HashMap<i64, super::parse::Context>,
    /// Each trader's closed trades, newest last, for the traders' cool-off
    /// rules. Two days are kept: no cool-off reaches further back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_results: Vec<SourceResult>,
    /// Live mid-price observed when a basket or waiting offer was posted/placed
    /// (only when the quote was fresh). Tells `been_there` whether a limit
    /// started near entry or already beyond TP1 waiting for a pullback, even
    /// before the first M1 bar closes.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub posted_prices: HashMap<String, f64>,
    /// When the newest message that set each basket's levels was posted, by
    /// basket id, so an older one heard late never undoes it.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub levels_said: HashMap<String, i64>,
}

/// How many message ids to remember per channel. These channels post a few
/// hundred messages a week; a thousand is several days of protection against
/// re-trading and still a small document.
const REMEMBER: usize = 1_000;

/// How long a closed basket stays attachable.
const KEEP_CLOSED_MS: i64 = 6 * 3600 * 1000;

impl Store {
    /// Record how a trader's trade ended. A trade that went risk-free is not
    /// a loss, whatever costs left it at.
    pub fn record_result(&mut self, b: &Basket, closed_ms: i64) {
        let (Some(source), Some(pnl)) = (b.source.clone(), b.last_pnl) else {
            return;
        };
        self.source_results.push(SourceResult {
            channel_id: b.channel_id,
            source,
            closed_ms,
            loss: pnl < 0.0 && !b.risk_free,
        });
        self.source_results
            .retain(|r| closed_ms - r.closed_ms <= 2 * 86_400_000);
    }

    /// A trader's closed results as `cooling_off` reads them: unix seconds and
    /// whether it lost, oldest first.
    pub fn results_for(&self, channel_id: i64, source: &str) -> Vec<(i64, bool)> {
        let mut out: Vec<(i64, bool)> = self
            .source_results
            .iter()
            .filter(|r| r.channel_id == channel_id && r.source.eq_ignore_ascii_case(source))
            .map(|r| (r.closed_ms / 1000, r.loss))
            .collect();
        out.sort_by_key(|r| r.0);
        out
    }

    pub fn mark_seen(&mut self, channel: i64, message: i64) {
        let ids = self.seen.entry(channel).or_default();
        if !ids.contains(&message) {
            ids.push(message);
        }
        if ids.len() > REMEMBER {
            let cut = ids.len() - REMEMBER;
            ids.drain(..cut);
        }
    }

    /// Note that a message posted at `at_ms` set this basket's levels.
    pub fn levels_set(&mut self, basket: &str, at_ms: i64) {
        let baskets = &self.baskets;
        self.levels_said
            .retain(|id, _| baskets.iter().any(|b| &b.id == id && b.closed_ms == 0));
        let said = self.levels_said.entry(basket.to_string()).or_default();
        *said = at_ms.max(*said);
    }

    pub fn seen_for(&self, channel: i64) -> &[i64] {
        self.seen.get(&channel).map(|v| v.as_slice()).unwrap_or(&[])
    }

    pub fn open_baskets(&self) -> impl Iterator<Item = &Basket> {
        self.baskets.iter().filter(|b| b.closed_ms == 0)
    }

    /// What the inbox needs to know to attach a follow-up message to a trade.
    pub fn open(&self) -> super::inbox::Open {
        let mut open = super::inbox::Open::default();
        for b in self.baskets.iter() {
            // A closed basket can still be named by a reply — "that trade" is
            // still that trade — but it does not count against the channel's
            // limit and is not the "latest" for a bare instruction.
            open.by_message
                .insert((b.channel_id, b.message_id), b.id.clone());
            if b.closed_ms == 0 {
                open.latest.insert(b.channel_id, b.id.clone());
                *open.counts.entry(b.channel_id).or_default() += 1;
            }
        }
        open
    }

    pub fn basket_mut(&mut self, id: &str) -> Option<&mut Basket> {
        self.baskets.iter_mut().find(|b| b.id == id)
    }

    /// Drop what is no longer worth carrying.
    pub fn prune(&mut self, now_ms: i64) {
        self.baskets
            .retain(|b| b.closed_ms == 0 || now_ms - b.closed_ms < KEEP_CLOSED_MS);
        let kept: std::collections::HashSet<&str> =
            self.baskets.iter().map(|b| b.id.as_str()).collect();
        self.take_profit.retain(|id, _| kept.contains(id.as_str()));
        // A decided signal is history the moment the day turns over.
        self.pending
            .retain(|p| p.decided.is_none() || now_ms - p.at_ms < KEEP_CLOSED_MS);
        let kept_all: std::collections::HashSet<&str> = self
            .baskets
            .iter()
            .map(|b| b.id.as_str())
            .chain(self.pending.iter().map(|p| p.id.as_str()))
            .collect();
        self.posted_prices
            .retain(|id, _| kept_all.contains(id.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basket(id: &str, channel: i64, message: i64, closed: i64) -> Basket {
        Basket {
            closure_stop: None,
            trail_pips: None,
            bare: false,
            close_at_ms: 0,
            pending_until_ms: 0,
            pair: None,
            unsent: None,
            topic_id: None,
            answers: None,
            source: None,
            last_pnl: None,
            first_entry: None,
            zone: None,
            limit_breakeven_ms: 0,
            id: id.into(),
            channel_id: channel,
            channel: "Test".into(),
            message_id: message,
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            opened_ms: 0,
            tickets: vec![1],
            stop: 4280.0,
            targets: vec![],
            risk_free: false,
            closed_ms: closed,
        }
    }

    #[test]
    fn a_message_is_only_handled_once() {
        let mut s = Store::default();
        s.mark_seen(-100, 7);
        s.mark_seen(-100, 7);
        assert_eq!(s.seen_for(-100), &[7]);
        assert!(s.seen_for(-200).is_empty());
    }

    #[test]
    fn remembering_is_bounded_and_keeps_the_recent_end() {
        let mut s = Store::default();
        for i in 0..(REMEMBER as i64 + 50) {
            s.mark_seen(-100, i);
        }
        let ids = s.seen_for(-100);
        assert_eq!(ids.len(), REMEMBER);
        // The newest survive: those are the ones a duplicate would be of.
        assert_eq!(*ids.last().unwrap(), REMEMBER as i64 + 49);
    }

    #[test]
    fn a_closed_basket_can_still_be_replied_to_but_does_not_block_new_ones() {
        let mut s = Store::default();
        s.baskets.push(basket("a", -100, 7, 1_000));
        s.baskets.push(basket("b", -100, 9, 0));
        let open = s.open();
        // A reply to the closed trade still finds it.
        assert_eq!(
            open.by_message.get(&(-100, 7)).map(String::as_str),
            Some("a")
        );
        // But "close it" with no reply means the one still on.
        assert_eq!(open.latest.get(&-100).map(String::as_str), Some("b"));
        assert_eq!(open.counts.get(&-100).copied(), Some(1));
    }

    #[test]
    fn closed_baskets_are_let_go_of_eventually() {
        let mut s = Store::default();
        s.baskets.push(basket("old", -100, 1, 1_000));
        s.baskets.push(basket("recent", -100, 2, 100_000_000));
        s.prune(100_000_000 + 1_000);
        assert_eq!(s.baskets.len(), 1);
        assert_eq!(s.baskets[0].id, "recent");
    }
}
