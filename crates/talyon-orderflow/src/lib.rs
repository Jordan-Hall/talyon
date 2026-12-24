//! Order flow from exchange data.
//!
//! Data flows one way:
//!
//! ```text
//! venue text ──venues::*──► BookMsg / Trade ──Engine──► Output ──frame──► JSON frames
//!                                  │                       │
//!                           book::VenueBook          heat columns, trade columns,
//!                     (snapshots, diffs, gaps)       footprint bars, DOM, tape, marks
//! ```
//!
//! Rules every module keeps:
//! - Prices are integers in the instrument's price unit (BTC: cents) and sizes
//!   are integers in its size unit (BTC: satoshi). No float is ever a key.
//! - Maps whose iteration order reaches an output are `BTreeMap`s.
//! - There is no clock. Every call carries `now_ms`, the time the host
//!   received the message (one time base for every venue; exchange clocks
//!   drift against each other). Two runs over the same input give the same
//!   output byte for byte.
//! - Nothing here names a data vendor to a user. Venues are numbered; the
//!   host maps a number to a feed for its own logs only.
//!
//! The logic is `no_std` + `alloc`. `std` and `venues` (the feed readers and
//! JSON entry points, which need serde_json) are default features.
#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;

pub mod ai_features;
pub mod book;
pub mod crc32;
pub mod crypto;
pub mod detect;
pub mod divergence;
pub mod dom;
pub mod engine;
pub mod fixed;
pub mod footprint;
pub mod frame;
pub mod hft_scorer;
pub mod markets;
pub mod packed;
pub mod profile;
pub mod roll;
pub mod scale;
pub mod tape;
pub mod types;

#[cfg(feature = "venues")]
pub mod dxlink;
#[cfg(feature = "venues")]
pub mod json_api;
#[cfg(feature = "venues")]
pub mod venues;

pub use engine::{Config, Engine, Output};
pub use types::*;
