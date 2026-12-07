//! Shared value types.
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// The most venues one engine merges. Per-venue values are fixed arrays of
/// this length, so a merge for any choice of venues is a sum, not a rebuild.
pub const MAX_VENUES: usize = 4;

/// A venue, by number. Users see "Exchange 1", "Exchange 2" and so on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct VenueId(pub u8);

impl VenueId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
    pub fn bit(self) -> u8 {
        1 << self.0
    }
}

/// A set of venues, one bit each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct VenueMask(pub u8);

impl VenueMask {
    pub const ALL: VenueMask = VenueMask((1 << MAX_VENUES) - 1);
    pub fn has(self, v: usize) -> bool {
        v < MAX_VENUES && self.0 & (1 << v) != 0
    }
    pub fn first(self) -> Option<usize> {
        (0..MAX_VENUES).find(|&v| self.has(v))
    }
    /// Sum per-venue values over the venues in this set.
    pub fn sum<T: Copy + core::ops::Add<Output = T> + Default>(
        self,
        values: &[T; MAX_VENUES],
    ) -> T {
        let mut s = T::default();
        for (v, x) in values.iter().enumerate() {
            if self.has(v) {
                s = s + *x;
            }
        }
        s
    }
}

pub type PerVenue<T> = [T; MAX_VENUES];

/// A side of the book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Bid,
    Ask,
}

/// Who crossed the spread: the buyer lifting an offer, or the seller hitting a bid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aggressor {
    Buy,
    Sell,
}

impl Aggressor {
    /// The resting side the aggressor traded against.
    pub fn passive_side(self) -> Side {
        match self {
            Aggressor::Buy => Side::Ask,
            Aggressor::Sell => Side::Bid,
        }
    }
    pub fn sign(self) -> i64 {
        match self {
            Aggressor::Buy => 1,
            Aggressor::Sell => -1,
        }
    }
}

/// One price level: price in price units, size in size units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    pub price: i64,
    pub qty: i64,
}

/// A trade, normalised: the aggressor is always the taker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trade {
    pub venue: VenueId,
    /// When the host received it (the engine's time base).
    pub recv_ms: i64,
    /// The venue's own trade time, for display only.
    pub venue_ms: i64,
    pub price: i64,
    pub qty: i64,
    pub aggressor: Aggressor,
}

/// A book message, normalised. How a diff is checked depends on the venue's
/// [`crate::book::SyncRule`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookMsg {
    /// A full book. `seq` is the venue's last update id when it has one
    /// (update-id venues), otherwise 0.
    Snapshot {
        seq: u64,
        bids: Vec<Level>,
        asks: Vec<Level>,
    },
    /// Changes: a size of 0 removes the level. `first..=last` is the update-id
    /// range for update-id venues; `checksum` is the venue's book checksum
    /// after this diff for checksum venues.
    Diff {
        first: u64,
        last: u64,
        checksum: Option<u32>,
        bids: Vec<Level>,
        asks: Vec<Level>,
    },
    /// The feed itself saw a gap (a connection sequence jumped): the book is
    /// no longer trustworthy until the next snapshot.
    Reset,
}

/// What a feed reader produces from one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Normalized {
    Book(BookMsg),
    Trade(Trade),
}
