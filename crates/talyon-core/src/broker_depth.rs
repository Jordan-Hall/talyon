//! An MT5 broker's market depth (command 52 on the native session) as the
//! order-flow engine's `broker_depth` input (`talyon_orderflow::engine::broker_depth`).
//!
//! What the codec gives: per symbol, records of entries `{type, price, signed
//! volume}`. Type 0 resets the book, 1 is a sell (ask) level, 2 a buy (bid)
//! level, 3 and 4 are "sell-market" and "buy-market". Only an empty-book reset
//! has been checked against a live broker (mt5-native `STATUS.md`). Still
//! unverified live, and therefore the reason this is off unless the owner
//! turns it on (`Settings::broker_depth`):
//!
//! - non-empty books at all;
//! - that a level's volume is a change to add (a delta), not its new total;
//! - what types 3 and 4 carry (they are counted and dropped, never shown as trades);
//! - the volume unit (passed in as `volume_per_unit`; 1 shows the broker's raw number);
//! - the two record header fields.
//!
//! So the book is rebuilt only from what is certain: levels start empty, each
//! entry's volume is added to its level, a level at zero goes, and after every
//! record the whole book is sent as a snapshot (never a diff, which would rest
//! on merge rules nobody has seen). A level going below zero means the delta
//! reading is wrong for this broker: the book is reset and stays stale until
//! the broker's next type-0 reset.

use std::collections::BTreeMap;

use talyon_orderflow::types::{BookMsg, Level, Normalized};

/// One depth entry, as the codec decodes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DepthEntryIn {
    pub entry_type: u8,
    /// Price in the symbol's digits (2000.15 at 2 digits is 200015).
    pub price_integer: i64,
    pub volume_delta: i64,
}

/// What the book has seen that it could not use, for Diagnostics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct DepthCounts {
    pub records: u64,
    pub resets: u64,
    /// Types 3 and 4 (meaning unverified), and any type above 4.
    pub ignored_entries: u64,
    /// Levels that went below zero: the delta reading was wrong.
    pub negative_levels: u64,
}

#[derive(Debug, Clone)]
pub struct BrokerDepthBook {
    bids: BTreeMap<i64, i64>,
    asks: BTreeMap<i64, i64>,
    seq: u64,
    stale: bool,
    volume_per_unit: i64,
    pub counts: DepthCounts,
}

impl BrokerDepthBook {
    /// `volume_per_unit`: broker volume units per hundredth of a lot (the
    /// preset's size unit); 1 passes the broker's number through.
    pub fn new(volume_per_unit: i64) -> Self {
        Self {
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            seq: 0,
            stale: false,
            volume_per_unit: volume_per_unit.max(1),
            counts: DepthCounts::default(),
        }
    }

    pub fn stale(&self) -> bool {
        self.stale
    }

    /// Apply one record's entries; returns what the order-flow engine gets.
    pub fn apply(&mut self, entries: &[DepthEntryIn]) -> Vec<Normalized> {
        self.counts.records += 1;
        let mut out = Vec::new();
        for e in entries {
            match e.entry_type {
                0 => {
                    self.bids.clear();
                    self.asks.clear();
                    self.stale = false;
                    self.counts.resets += 1;
                }
                1 | 2 if !self.stale => {
                    let side = if e.entry_type == 2 {
                        &mut self.bids
                    } else {
                        &mut self.asks
                    };
                    let total = side.get(&e.price_integer).copied().unwrap_or(0) + e.volume_delta;
                    if total < 0 {
                        self.counts.negative_levels += 1;
                        self.bids.clear();
                        self.asks.clear();
                        self.stale = true;
                        out.push(Normalized::Book(BookMsg::Reset));
                        tracing::warn!(target: "talyon_core::depth", price = e.price_integer, "broker depth level went below zero; book stale until the broker resets it");
                    } else if total == 0 {
                        side.remove(&e.price_integer);
                    } else {
                        side.insert(e.price_integer, total);
                    }
                }
                1 | 2 => {}
                _ => self.counts.ignored_entries += 1,
            }
        }
        if !self.stale {
            self.seq += 1;
            let level = |(&price, &qty): (&i64, &i64)| {
                (qty / self.volume_per_unit > 0).then_some(Level {
                    price,
                    qty: qty / self.volume_per_unit,
                })
            };
            let bids: Vec<Level> = self.bids.iter().rev().filter_map(level).collect();
            let asks: Vec<Level> = self.asks.iter().filter_map(level).collect();
            out.push(Normalized::Book(BookMsg::Snapshot {
                seq: self.seq,
                bids,
                asks,
            }));
        }
        out
    }
}

/// A message as `talyon_orderflow::json_api::Session::push_json` takes it (venue 0,
/// the broker), for a device's order-flow session.
pub fn session_json(msg: &Normalized, t_ms: i64) -> Option<serde_json::Value> {
    let levels = |l: &[Level]| l.iter().map(|l| [l.price, l.qty]).collect::<Vec<_>>();
    match msg {
        Normalized::Book(BookMsg::Snapshot { seq, bids, asks }) => Some(
            serde_json::json!({"venue": 0, "t": t_ms, "snapshot": {"seq": seq, "bids": levels(bids), "asks": levels(asks)}}),
        ),
        Normalized::Book(BookMsg::Reset) => {
            Some(serde_json::json!({"venue": 0, "t": t_ms, "reset": true}))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(entry_type: u8, price_integer: i64, volume_delta: i64) -> DepthEntryIn {
        DepthEntryIn {
            entry_type,
            price_integer,
            volume_delta,
        }
    }

    fn snapshot(out: &[Normalized]) -> (Vec<Level>, Vec<Level>) {
        match out.last() {
            Some(Normalized::Book(BookMsg::Snapshot { bids, asks, .. })) => {
                (bids.clone(), asks.clone())
            }
            other => panic!("no snapshot: {other:?}"),
        }
    }

    #[test]
    fn deltas_accumulate_and_a_level_at_zero_goes() {
        let mut b = BrokerDepthBook::new(1);
        let out = b.apply(&[
            e(0, 0, 0),
            e(2, 200_010, 50),
            e(2, 200_000, 30),
            e(1, 200_030, 20),
        ]);
        let (bids, asks) = snapshot(&out);
        assert_eq!(
            bids,
            vec![
                Level {
                    price: 200_010,
                    qty: 50
                },
                Level {
                    price: 200_000,
                    qty: 30
                }
            ],
            "best bid first"
        );
        assert_eq!(
            asks,
            vec![Level {
                price: 200_030,
                qty: 20
            }]
        );
        let (bids, asks) = snapshot(&b.apply(&[e(2, 200_010, -50), e(1, 200_030, 5)]));
        assert_eq!(
            bids,
            vec![Level {
                price: 200_000,
                qty: 30
            }]
        );
        assert_eq!(
            asks,
            vec![Level {
                price: 200_030,
                qty: 25
            }]
        );
    }

    #[test]
    fn a_level_below_zero_means_the_reading_is_wrong_and_the_book_waits_for_a_reset() {
        let mut b = BrokerDepthBook::new(1);
        b.apply(&[e(2, 100, 5)]);
        let out = b.apply(&[e(2, 100, -9)]);
        assert_eq!(out, vec![Normalized::Book(BookMsg::Reset)]);
        assert!(b.stale());
        assert!(
            b.apply(&[e(2, 100, 5)]).is_empty(),
            "nothing is shown while stale"
        );
        let (bids, _) = snapshot(&b.apply(&[e(0, 0, 0), e(2, 101, 7)]));
        assert_eq!(bids, vec![Level { price: 101, qty: 7 }]);
        assert_eq!(b.counts.negative_levels, 1);
    }

    #[test]
    fn market_entries_are_counted_never_shown() {
        let mut b = BrokerDepthBook::new(1);
        let (bids, asks) = snapshot(&b.apply(&[e(3, 100, 4), e(4, 101, 4), e(9, 1, 1)]));
        assert!(bids.is_empty() && asks.is_empty());
        assert_eq!(b.counts.ignored_entries, 3);
    }

    #[test]
    fn volumes_scale_to_the_preset_unit_and_a_fraction_is_left_out() {
        let mut b = BrokerDepthBook::new(100);
        let (bids, _) = snapshot(&b.apply(&[e(2, 100, 250), e(2, 99, 40)]));
        assert_eq!(bids, vec![Level { price: 100, qty: 2 }]);
    }

    #[test]
    fn the_session_json_is_what_a_device_session_takes() {
        let mut b = BrokerDepthBook::new(1);
        let out = b.apply(&[e(2, 200_000, 3), e(1, 200_020, 4)]);
        let v = session_json(out.last().unwrap(), 1_000).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"venue": 0, "t": 1000, "snapshot": {"seq": 1, "bids": [[200_000, 3]], "asks": [[200_020, 4]]}})
        );
        let mut s = talyon_orderflow::json_api::Session::new(
            r#"{"preset":"broker_depth","symbol":"XAUUSD","price_decimals":2}"#,
        )
        .unwrap();
        let answer: serde_json::Value = serde_json::from_str(&s.push_json(&v.to_string())).unwrap();
        assert_eq!(answer["ok"], true, "{answer}");
        assert_eq!(
            session_json(&Normalized::Book(BookMsg::Reset), 5).unwrap(),
            serde_json::json!({"venue": 0, "t": 5, "reset": true})
        );
    }

    /// From the wire: records the codec encodes and decodes, through this book,
    /// into the order-flow engine on the broker_depth preset, out as its ladder.
    #[cfg(feature = "mt5-native-transport")]
    #[test]
    fn wire_records_reach_the_broker_depth_ladder() {
        use broker_wire_session::protocol::depth::{
            DepthEntry, DepthRecord, decode_depth, encode_depth_record,
        };
        let entry = |t: u8, p: i64, v: i64| DepthEntry {
            mask: 0,
            entry_type: t,
            price_integer: p,
            volume_delta: v,
            auxiliary: 0,
        };
        // Each record as the broker sends it, through the codec's own decoder.
        let sent = [
            DepthRecord {
                symbol_id: 7,
                opaque_header_a: 0,
                opaque_header_b: 0,
                entries: vec![entry(0, 0, 0)],
            },
            DepthRecord {
                symbol_id: 7,
                opaque_header_a: 0,
                opaque_header_b: 0,
                entries: vec![
                    entry(2, 200_000, 120),
                    entry(2, 199_990, 80),
                    entry(1, 200_020, 60),
                ],
            },
        ];
        let records: Vec<DepthRecord> = sent
            .iter()
            .flat_map(|r| decode_depth(&encode_depth_record(r).unwrap()).unwrap())
            .collect();
        assert_eq!(records, sent);
        let mut book = BrokerDepthBook::new(1);
        let mut engine = talyon_orderflow::engine::Engine::new(
            talyon_orderflow::engine::broker_depth("XAUUSD", 2),
        );
        let mut out = Vec::new();
        let mut t = 1_000;
        for r in &records {
            let entries: Vec<DepthEntryIn> = r
                .entries
                .iter()
                .map(|e| DepthEntryIn {
                    entry_type: e.entry_type,
                    price_integer: e.price_integer,
                    volume_delta: e.volume_delta,
                })
                .collect();
            for msg in book.apply(&entries) {
                engine.push(talyon_orderflow::types::VenueId(0), msg, t, &mut out);
            }
            t += 300;
        }
        engine.advance(t + 1_000, &mut out);
        let dom = out
            .iter()
            .rev()
            .find_map(|o| match o {
                talyon_orderflow::engine::Output::Dom(d) => Some(d.clone()),
                _ => None,
            })
            .expect("a ladder");
        let rows: Vec<(i64, i64, i64)> = dom
            .rows
            .iter()
            .filter(|r| r.bid.iter().any(|q| *q > 0) || r.ask.iter().any(|q| *q > 0))
            .map(|r| (r.price, r.bid.iter().sum(), r.ask.iter().sum()))
            .collect();
        assert!(rows.contains(&(200_020, 0, 60)), "{rows:?}");
        assert!(rows.contains(&(200_000, 120, 0)), "{rows:?}");
        assert!(rows.contains(&(199_990, 80, 0)), "{rows:?}");
    }
}
