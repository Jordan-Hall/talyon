//! The depth ladder: resting size per price from each venue's book, with the
//! volume traded at each price this session and in the last few minutes.
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::fixed::floor_to;
use crate::types::{Aggressor, MAX_VENUES, PerVenue, VenueMask};

type BuySell = (PerVenue<i64>, PerVenue<i64>);

/// Traded volume by price: for the session, and over a sliding window.
#[derive(Debug, Clone)]
pub struct TradedAtPrice {
    tick: i64,
    window_ms: i64,
    pub session_start_ms: i64,
    session: BTreeMap<i64, BuySell>,
    recent: BTreeMap<i64, BuySell>,
    recent_log: VecDeque<(i64, i64, usize, i64, Aggressor)>,
}

impl TradedAtPrice {
    pub fn new(tick: i64, window_ms: i64) -> Self {
        TradedAtPrice {
            tick: tick.max(1),
            window_ms,
            session_start_ms: i64::MIN,
            session: BTreeMap::new(),
            recent: BTreeMap::new(),
            recent_log: VecDeque::new(),
        }
    }

    pub fn tick(&self) -> i64 {
        self.tick
    }

    pub fn new_session(&mut self, start_ms: i64) {
        self.session_start_ms = start_ms;
        self.session.clear();
    }

    pub fn add(&mut self, at_ms: i64, venue: usize, price: i64, qty: i64, side: Aggressor) {
        let p = floor_to(price, self.tick);
        for map in [&mut self.session, &mut self.recent] {
            let e = map.entry(p).or_insert(([0; MAX_VENUES], [0; MAX_VENUES]));
            match side {
                Aggressor::Buy => e.0[venue] += qty,
                Aggressor::Sell => e.1[venue] += qty,
            }
        }
        self.recent_log.push_back((at_ms, p, venue, qty, side));
        self.expire(at_ms);
    }

    pub fn expire(&mut self, now_ms: i64) {
        while let Some(&(t, p, v, q, side)) = self.recent_log.front() {
            if t >= now_ms - self.window_ms {
                break;
            }
            self.recent_log.pop_front();
            if let Some(e) = self.recent.get_mut(&p) {
                match side {
                    Aggressor::Buy => e.0[v] -= q,
                    Aggressor::Sell => e.1[v] -= q,
                }
                if e.0.iter().chain(e.1.iter()).all(|x| *x == 0) {
                    self.recent.remove(&p);
                }
            }
        }
    }

    pub fn session_at(&self, price: i64) -> BuySell {
        self.session
            .get(&price)
            .copied()
            .unwrap_or(([0; MAX_VENUES], [0; MAX_VENUES]))
    }
    pub fn recent_at(&self, price: i64) -> BuySell {
        self.recent
            .get(&price)
            .copied()
            .unwrap_or(([0; MAX_VENUES], [0; MAX_VENUES]))
    }
}

/// One row of the ladder, per venue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DomRow {
    pub price: i64,
    pub bid: PerVenue<i64>,
    pub ask: PerVenue<i64>,
    pub session_buy: PerVenue<i64>,
    pub session_sell: PerVenue<i64>,
    pub recent_buy: PerVenue<i64>,
    pub recent_sell: PerVenue<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dom {
    pub at_ms: i64,
    pub tick: i64,
    /// Best bid and ask per venue (merged price units), 0 when none.
    pub best_bid: PerVenue<i64>,
    pub best_ask: PerVenue<i64>,
    /// Descending price.
    pub rows: Vec<DomRow>,
}

/// One row for a choice of venues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomViewRow {
    pub price: i64,
    pub bid: i64,
    pub ask: i64,
    pub session_buy: i64,
    pub session_sell: i64,
    pub recent_buy: i64,
    pub recent_sell: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomView {
    pub at_ms: i64,
    pub tick: i64,
    pub best_bid: Option<i64>,
    pub best_ask: Option<i64>,
    pub rows: Vec<DomViewRow>,
}

impl Dom {
    pub fn view(&self, mask: VenueMask) -> DomView {
        let best_bid = (0..MAX_VENUES)
            .filter(|&v| mask.has(v) && self.best_bid[v] != 0)
            .map(|v| self.best_bid[v])
            .max();
        let best_ask = (0..MAX_VENUES)
            .filter(|&v| mask.has(v) && self.best_ask[v] != 0)
            .map(|v| self.best_ask[v])
            .min();
        let rows = self
            .rows
            .iter()
            .map(|r| DomViewRow {
                price: r.price,
                bid: mask.sum(&r.bid),
                ask: mask.sum(&r.ask),
                session_buy: mask.sum(&r.session_buy),
                session_sell: mask.sum(&r.session_sell),
                recent_buy: mask.sum(&r.recent_buy),
                recent_sell: mask.sum(&r.recent_sell),
            })
            .collect();
        DomView {
            at_ms: self.at_ms,
            tick: self.tick,
            best_bid,
            best_ask,
            rows,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_and_window_volume() {
        let mut t = TradedAtPrice::new(100, 1_000);
        t.new_session(0);
        t.add(0, 0, 1_050, 3, Aggressor::Buy);
        t.add(500, 1, 1_099, 2, Aggressor::Sell);
        assert_eq!(t.recent_at(1_000), ([3, 0, 0, 0], [0, 2, 0, 0]));
        t.add(1_200, 0, 1_000, 1, Aggressor::Buy);
        assert_eq!(
            t.recent_at(1_000),
            ([1, 0, 0, 0], [0, 2, 0, 0]),
            "the first trade left the window"
        );
        assert_eq!(t.session_at(1_000), ([4, 0, 0, 0], [0, 2, 0, 0]));
        t.expire(10_000);
        assert_eq!(t.recent_at(1_000), ([0; 4], [0; 4]));
        t.new_session(86_400_000);
        assert_eq!(t.session_at(1_000), ([0; 4], [0; 4]));
    }
}
