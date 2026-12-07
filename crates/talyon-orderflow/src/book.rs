//! One venue's book, rebuilt from a snapshot and diffs, with gap detection.
//!
//! Venues prove continuity in three different ways, each a [`SyncRule`]:
//! - **Update ids** (diffs carry `first..=last`, the snapshot carries the last
//!   id it includes). A diff is applied when `first <= last_id + 1 <= last`;
//!   one wholly at or before `last_id` is old and skipped; one that starts
//!   after `last_id + 1` is a gap. Diffs that arrive before the snapshot are
//!   held (up to [`MAX_BUFFER`]) and replayed against it.
//! - **Feed sequence**: the feed reader checks the connection's sequence
//!   number and sends [`BookMsg::Reset`] on a jump; the book only sees it.
//! - **Checksum**: after each diff the book is cut to the subscribed depth
//!   and a CRC-32 of its top levels must match the venue's.
//!
//! After a gap the book is stale: the engine leaves it out of every merge
//! until a snapshot arrives, and the host is told to fetch or resubscribe.
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use serde::{Deserialize, Serialize};

use crate::crc32::Crc32;
use crate::fixed::pow10;
use crate::types::{BookMsg, Level, Side};

/// Diffs held while waiting for a snapshot.
pub const MAX_BUFFER: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "rule")]
pub enum SyncRule {
    UpdateIds,
    FeedSequence,
    /// `levels` per side in the checksum; the venue prints prices with
    /// `price_decimals` places and sizes with `qty_decimals`.
    Checksum {
        levels: usize,
        price_decimals: u32,
        qty_decimals: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookSpec {
    pub rule: SyncRule,
    /// Keep only this many levels per side after each diff (a venue that
    /// stops sending levels that fall out of its depth needs this).
    pub depth: Option<usize>,
    /// The instrument's units, to turn integers back into venue text.
    pub price_decimals: u32,
    pub qty_decimals: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookState {
    /// No snapshot yet.
    Empty,
    Live,
    /// A gap was seen: waiting for a snapshot.
    Stale,
    /// Update-id venues: the snapshot is newer than the diff stream; old
    /// diffs are skipped until one reaches past it.
    Syncing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Gap {
    /// An update-id diff began after the next expected id.
    Sequence {
        expected: u64,
        got: u64,
    },
    Checksum {
        expected: u32,
        got: u32,
    },
    /// The feed reported a gap in its own sequence.
    FeedReset,
    /// Too many diffs arrived before a snapshot.
    BufferOverflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    Applied,
    /// Held until the snapshot.
    Buffered,
    /// Old (already in the book) or arrived while stale.
    Skipped,
    /// The book is stale now; fetch a snapshot.
    Gap(Gap),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookStats {
    pub snapshots: u64,
    pub diffs: u64,
    pub gaps: u64,
    pub skipped: u64,
}

#[derive(Debug, Clone)]
pub struct VenueBook {
    pub spec: BookSpec,
    bids: BTreeMap<i64, i64>,
    asks: BTreeMap<i64, i64>,
    state: BookState,
    last_id: u64,
    buffer: VecDeque<BookMsg>,
    pub stats: BookStats,
}

impl VenueBook {
    pub fn new(spec: BookSpec) -> Self {
        VenueBook {
            spec,
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            state: BookState::Empty,
            last_id: 0,
            buffer: VecDeque::new(),
            stats: BookStats::default(),
        }
    }

    pub fn state(&self) -> BookState {
        self.state
    }
    pub fn is_live(&self) -> bool {
        self.state == BookState::Live
    }

    pub fn apply(&mut self, msg: BookMsg) -> Applied {
        match msg {
            BookMsg::Snapshot { seq, bids, asks } => self.snapshot(seq, bids, asks),
            BookMsg::Reset => {
                self.buffer.clear();
                // A reset before any book (a first connection) is not a gap.
                if self.state == BookState::Empty {
                    return Applied::Skipped;
                }
                self.gap(Gap::FeedReset)
            }
            diff @ BookMsg::Diff { .. } => match self.spec.rule {
                SyncRule::UpdateIds
                    if matches!(self.state, BookState::Empty | BookState::Stale) =>
                {
                    if self.buffer.len() >= MAX_BUFFER {
                        self.buffer.pop_front();
                        self.buffer.push_back(diff);
                        if self.state == BookState::Stale {
                            return Applied::Buffered;
                        }
                        return self.gap(Gap::BufferOverflow);
                    }
                    self.buffer.push_back(diff);
                    Applied::Buffered
                }
                _ if matches!(self.state, BookState::Empty | BookState::Stale) => {
                    self.stats.skipped += 1;
                    Applied::Skipped
                }
                _ => self.diff(diff),
            },
        }
    }

    fn gap(&mut self, g: Gap) -> Applied {
        self.state = BookState::Stale;
        self.stats.gaps += 1;
        Applied::Gap(g)
    }

    fn snapshot(&mut self, seq: u64, bids: Vec<Level>, asks: Vec<Level>) -> Applied {
        self.bids.clear();
        self.asks.clear();
        for l in bids {
            if l.qty > 0 {
                self.bids.insert(l.price, l.qty);
            }
        }
        for l in asks {
            if l.qty > 0 {
                self.asks.insert(l.price, l.qty);
            }
        }
        self.truncate();
        self.last_id = seq;
        self.state = BookState::Live;
        self.stats.snapshots += 1;
        if self.spec.rule == SyncRule::UpdateIds {
            self.state = BookState::Syncing;
        }
        let held: Vec<BookMsg> = self.buffer.drain(..).collect();
        for d in held {
            if let Applied::Gap(g) = self.diff(d) {
                return Applied::Gap(g);
            }
        }
        Applied::Applied
    }

    fn diff(&mut self, msg: BookMsg) -> Applied {
        let BookMsg::Diff {
            first,
            last,
            checksum,
            bids,
            asks,
        } = msg
        else {
            return Applied::Skipped;
        };
        if self.spec.rule == SyncRule::UpdateIds {
            if last <= self.last_id {
                self.stats.skipped += 1;
                return Applied::Skipped;
            }
            if first > self.last_id + 1 {
                return self.gap(Gap::Sequence {
                    expected: self.last_id + 1,
                    got: first,
                });
            }
            self.last_id = last;
            self.state = BookState::Live;
        }
        for l in bids {
            set(&mut self.bids, l);
        }
        for l in asks {
            set(&mut self.asks, l);
        }
        self.truncate();
        self.stats.diffs += 1;
        if let (SyncRule::Checksum { .. }, Some(expected)) = (self.spec.rule, checksum) {
            let got = self.checksum();
            if got != expected {
                return self.gap(Gap::Checksum { expected, got });
            }
        }
        Applied::Applied
    }

    fn truncate(&mut self) {
        let Some(depth) = self.spec.depth else { return };
        while self.bids.len() > depth {
            let k = *self.bids.keys().next().unwrap();
            self.bids.remove(&k);
        }
        while self.asks.len() > depth {
            let k = *self.asks.keys().next_back().unwrap();
            self.asks.remove(&k);
        }
    }

    /// The venue checksum of the current book (checksum venues only; 0 otherwise).
    /// Asks low to high then bids high to low, each level as its price and
    /// size in the venue's printed units with no point and no leading zeros.
    pub fn checksum(&self) -> u32 {
        let SyncRule::Checksum {
            levels,
            price_decimals,
            qty_decimals,
        } = self.spec.rule
        else {
            return 0;
        };
        let pdiv = pow10(self.spec.price_decimals.saturating_sub(price_decimals));
        let qdiv = pow10(self.spec.qty_decimals.saturating_sub(qty_decimals));
        let mut s = String::new();
        let mut crc = Crc32::default();
        let mut put = |p: i64, q: i64| {
            s.clear();
            let _ = write!(s, "{}{}", p / pdiv, q / qdiv);
            crc.update(s.as_bytes());
        };
        for (p, q) in self.asks.iter().take(levels) {
            put(*p, *q);
        }
        for (p, q) in self.bids.iter().rev().take(levels) {
            put(*p, *q);
        }
        crc.finish()
    }

    pub fn best_bid(&self) -> Option<(i64, i64)> {
        self.bids.iter().next_back().map(|(p, q)| (*p, *q))
    }
    pub fn best_ask(&self) -> Option<(i64, i64)> {
        self.asks.iter().next().map(|(p, q)| (*p, *q))
    }
    /// Mid price, rounded down; `None` unless both sides have a level.
    pub fn mid(&self) -> Option<i64> {
        let (b, _) = self.best_bid()?;
        let (a, _) = self.best_ask()?;
        Some((b + a).div_euclid(2))
    }
    pub fn qty(&self, side: Side, price: i64) -> i64 {
        match side {
            Side::Bid => &self.bids,
            Side::Ask => &self.asks,
        }
        .get(&price)
        .copied()
        .unwrap_or(0)
    }
    /// Levels of one side with price in `lo..=hi`, ascending.
    pub fn range(
        &self,
        side: Side,
        lo: i64,
        hi: i64,
    ) -> impl DoubleEndedIterator<Item = (i64, i64)> + '_ {
        match side {
            Side::Bid => &self.bids,
            Side::Ask => &self.asks,
        }
        .range(lo..=hi)
        .map(|(p, q)| (*p, *q))
    }
    pub fn len(&self, side: Side) -> usize {
        match side {
            Side::Bid => self.bids.len(),
            Side::Ask => self.asks.len(),
        }
    }
}

fn set(map: &mut BTreeMap<i64, i64>, l: Level) {
    if l.qty <= 0 {
        map.remove(&l.price);
    } else {
        map.insert(l.price, l.qty);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn lv(price: i64, qty: i64) -> Level {
        Level { price, qty }
    }
    fn ids() -> VenueBook {
        VenueBook::new(BookSpec {
            rule: SyncRule::UpdateIds,
            depth: None,
            price_decimals: 2,
            qty_decimals: 8,
        })
    }
    fn diff(first: u64, last: u64, bids: Vec<Level>, asks: Vec<Level>) -> BookMsg {
        BookMsg::Diff {
            first,
            last,
            checksum: None,
            bids,
            asks,
        }
    }

    #[test]
    fn update_ids_buffer_before_snapshot_then_replay() {
        let mut b = ids();
        assert_eq!(
            b.apply(diff(5, 8, vec![lv(100, 1)], vec![])),
            Applied::Buffered
        );
        assert_eq!(
            b.apply(diff(9, 12, vec![lv(101, 2)], vec![lv(103, 4)])),
            Applied::Buffered
        );
        // The snapshot covers up to 10: the first held diff is old, the second straddles it.
        assert_eq!(
            b.apply(BookMsg::Snapshot {
                seq: 10,
                bids: vec![lv(99, 5)],
                asks: vec![lv(104, 1)]
            }),
            Applied::Applied
        );
        assert!(b.is_live());
        assert_eq!(b.best_bid(), Some((101, 2)));
        assert_eq!(b.best_ask(), Some((103, 4)));
        assert_eq!(b.qty(Side::Bid, 100), 0, "the old diff was not applied");
        assert_eq!(
            b.apply(diff(13, 13, vec![lv(101, 0)], vec![])),
            Applied::Applied
        );
        assert_eq!(b.best_bid(), Some((99, 5)), "size 0 removes the level");
    }

    #[test]
    fn update_ids_gap_goes_stale_and_snapshot_recovers() {
        let mut b = ids();
        b.apply(BookMsg::Snapshot {
            seq: 10,
            bids: vec![lv(99, 5)],
            asks: vec![lv(104, 1)],
        });
        assert_eq!(b.apply(diff(11, 11, vec![], vec![])), Applied::Applied);
        assert_eq!(
            b.apply(diff(11, 11, vec![], vec![])),
            Applied::Skipped,
            "a repeat is skipped"
        );
        assert_eq!(
            b.apply(diff(14, 15, vec![lv(98, 1)], vec![])),
            Applied::Gap(Gap::Sequence {
                expected: 12,
                got: 14
            })
        );
        assert_eq!(b.state(), BookState::Stale);
        assert_eq!(
            b.qty(Side::Bid, 98),
            0,
            "the diff after a gap is not applied"
        );
        // While stale, diffs are held for the next snapshot.
        assert_eq!(
            b.apply(diff(16, 17, vec![lv(97, 3)], vec![])),
            Applied::Buffered
        );
        assert_eq!(
            b.apply(BookMsg::Snapshot {
                seq: 16,
                bids: vec![lv(96, 1)],
                asks: vec![lv(105, 1)]
            }),
            Applied::Applied
        );
        assert!(b.is_live());
        assert_eq!(b.qty(Side::Bid, 97), 3);
        assert_eq!(b.stats.gaps, 1);
    }

    #[test]
    fn a_snapshot_whose_held_diffs_leave_a_hole_is_a_gap() {
        let mut b = ids();
        b.apply(diff(20, 25, vec![], vec![]));
        assert_eq!(
            b.apply(BookMsg::Snapshot {
                seq: 10,
                bids: vec![],
                asks: vec![]
            }),
            Applied::Gap(Gap::Sequence {
                expected: 11,
                got: 20
            })
        );
    }

    #[test]
    fn feed_reset_marks_stale_and_diffs_are_skipped_until_snapshot() {
        let mut b = VenueBook::new(BookSpec {
            rule: SyncRule::FeedSequence,
            depth: None,
            price_decimals: 2,
            qty_decimals: 8,
        });
        assert_eq!(
            b.apply(diff(0, 0, vec![lv(1, 1)], vec![])),
            Applied::Skipped
        );
        b.apply(BookMsg::Snapshot {
            seq: 0,
            bids: vec![lv(1, 1)],
            asks: vec![lv(3, 1)],
        });
        assert_eq!(
            b.apply(diff(0, 0, vec![lv(2, 1)], vec![])),
            Applied::Applied
        );
        assert_eq!(b.apply(BookMsg::Reset), Applied::Gap(Gap::FeedReset));
        assert_eq!(
            b.apply(diff(0, 0, vec![lv(2, 5)], vec![])),
            Applied::Skipped
        );
        assert_eq!(b.qty(Side::Bid, 2), 1);
    }

    #[test]
    fn checksum_matches_the_venue_formula_and_catches_a_bad_book() {
        // Venue prints one decimal; the instrument keeps two. Strings are
        // "<price><qty>" with no point and no leading zeros.
        let spec = BookSpec {
            rule: SyncRule::Checksum {
                levels: 10,
                price_decimals: 1,
                qty_decimals: 8,
            },
            depth: Some(3),
            price_decimals: 2,
            qty_decimals: 8,
        };
        let mut b = VenueBook::new(spec);
        b.apply(BookMsg::Snapshot {
            seq: 0,
            bids: vec![lv(8_482_850, 6_556_531), lv(8_482_770, 49_474_082)],
            asks: vec![lv(8_482_860, 100)],
        });
        let want = crate::crc32::crc32(b"848286100848285655653184827749474082");
        assert_eq!(b.checksum(), want);
        let after = {
            let mut c = b.clone();
            c.apply(BookMsg::Diff {
                first: 0,
                last: 0,
                checksum: None,
                bids: vec![lv(8_482_000, 5)],
                asks: vec![],
            });
            c.checksum()
        };
        assert_eq!(
            b.apply(BookMsg::Diff {
                first: 0,
                last: 0,
                checksum: Some(after),
                bids: vec![lv(8_482_000, 5)],
                asks: vec![]
            }),
            Applied::Applied
        );
        assert_eq!(
            b.apply(BookMsg::Diff {
                first: 0,
                last: 0,
                checksum: Some(1),
                bids: vec![lv(8_481_000, 5)],
                asks: vec![]
            }),
            Applied::Gap(Gap::Checksum {
                expected: 1,
                got: b.checksum()
            })
        );
        assert_eq!(b.len(Side::Bid), 3, "cut to depth after each diff");
    }

    #[test]
    fn buffer_overflow_is_a_gap_once() {
        let mut b = ids();
        for i in 0..MAX_BUFFER as u64 {
            assert_eq!(b.apply(diff(i, i, vec![], vec![])), Applied::Buffered);
        }
        assert_eq!(
            b.apply(diff(9999, 9999, vec![], vec![])),
            Applied::Gap(Gap::BufferOverflow)
        );
        assert_eq!(
            b.apply(diff(10000, 10000, vec![], vec![])),
            Applied::Buffered
        );
    }
}
