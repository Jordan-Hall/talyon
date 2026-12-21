//! Readers for three public exchange feeds (BTC against USD or USDT).
//!
//! Each turns one text message into normalised book messages and trades.
//! Symbols and units differ per venue:
//!
//! | Reader | Symbol | Price text | Size text | Continuity | Trade side field |
//! |---|---|---|---|---|---|
//! | [`UpdateIdFeed`] | `BTCUSDT` (quoted in USDT) | "84823.06000000" (0.01 tick) | "0.00006000" | `U`/`u` update ids + REST snapshot `lastUpdateId` | `m`: buyer is the maker, so `true` = sell aggressor |
//! | [`SequencedFeed`] | `BTC-USD` | "84824.99" (0.01 tick) | "0.14845565" | one `sequence_num` per connection, across every channel | `side` is the **maker's** side: "BUY" = sell aggressor |
//! | [`ChecksumFeed`] | `BTC/USD` (older APIs: `XBT/USD`) | JSON number, 0.1 tick | JSON number, 8 places | CRC-32 of the top 10 levels per side | `side` is the taker's side |
//!
//! The maker/taker meaning of each side field was checked against the book in
//! the recorded fixture: trades reported as "BUY" on the sequenced feed print
//! at the bid.
//!
//! All three are pure: the host owns the sockets and feeds text in.
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde_json::Value;

use crate::fixed::parse_units;
use crate::types::{Aggressor, BookMsg, Level, Normalized, Trade, VenueId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    Json(String),
    Shape(&'static str),
}

pub type ReadResult = Result<(), ReadError>;

fn json(text: &str) -> Result<Value, ReadError> {
    serde_json::from_str(text).map_err(|e| ReadError::Json(e.to_string()))
}

/// Units the instrument keeps (BTC: 2 and 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Units {
    pub price_decimals: u32,
    pub qty_decimals: u32,
}

impl Units {
    fn price(&self, v: &Value) -> Option<i64> {
        num(v, self.price_decimals)
    }
    fn qty(&self, v: &Value) -> Option<i64> {
        num(v, self.qty_decimals)
    }
}

/// A JSON string or number as exact units. A number goes through its
/// shortest round-trip text, which for venue prices is the printed decimal.
fn num(v: &Value, decimals: u32) -> Option<i64> {
    match v {
        Value::String(s) => parse_units(s, decimals),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return i.checked_mul(crate::fixed::pow10(decimals));
            }
            let f = n.as_f64()?;
            if !f.is_finite() {
                return None;
            }
            parse_units(&alloc::format!("{f}"), decimals)
        }
        _ => None,
    }
}

fn pairs(v: Option<&Value>, u: &Units) -> Result<Vec<Level>, ReadError> {
    let Some(Value::Array(a)) = v else {
        return Err(ReadError::Shape("levels"));
    };
    a.iter()
        .map(|l| {
            let p = l
                .get(0)
                .and_then(|x| u.price(x))
                .ok_or(ReadError::Shape("level price"))?;
            let q = l
                .get(1)
                .and_then(|x| u.qty(x))
                .ok_or(ReadError::Shape("level size"))?;
            Ok(Level { price: p, qty: q })
        })
        .collect()
}

/// RFC 3339 UTC ("2026-10-03T16:39:18.121789Z") to Unix milliseconds.
pub fn rfc3339_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let n = |r: core::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (
        n(0..4)?,
        n(5..7)?,
        n(8..10)?,
        n(11..13)?,
        n(14..16)?,
        n(17..19)?,
    );
    let mut ms = 0;
    let rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let digits: String = frac.chars().take_while(|c| c.is_ascii_digit()).collect();
        let mut scaled = String::from(&digits[..digits.len().min(3)]);
        while scaled.len() < 3 {
            scaled.push('0');
        }
        ms = scaled.parse::<i64>().ok()?;
    }
    // Days from the civil date (H. Hinnant's algorithm).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 24 + h) * 60 + mi) * 60_000 + se * 1000 + ms)
}

/// Diffs with update ids, a REST snapshot, and a `m` (buyer is maker) flag.
#[derive(Debug, Clone)]
pub struct UpdateIdFeed {
    pub venue: VenueId,
    pub units: Units,
}

impl UpdateIdFeed {
    /// A message from the combined stream (`{"stream":..,"data":..}`) or a bare event.
    pub fn read(&mut self, text: &str, recv_ms: i64, out: &mut Vec<Normalized>) -> ReadResult {
        let v = json(text)?;
        let d = v.get("data").unwrap_or(&v);
        match d.get("e").and_then(Value::as_str) {
            Some("depthUpdate") => {
                let first = d
                    .get("U")
                    .and_then(Value::as_u64)
                    .ok_or(ReadError::Shape("U"))?;
                let last = d
                    .get("u")
                    .and_then(Value::as_u64)
                    .ok_or(ReadError::Shape("u"))?;
                out.push(Normalized::Book(BookMsg::Diff {
                    first,
                    last,
                    checksum: None,
                    bids: pairs(d.get("b"), &self.units)?,
                    asks: pairs(d.get("a"), &self.units)?,
                }));
            }
            Some("trade") => {
                let price = d
                    .get("p")
                    .and_then(|x| self.units.price(x))
                    .ok_or(ReadError::Shape("p"))?;
                let qty = d
                    .get("q")
                    .and_then(|x| self.units.qty(x))
                    .ok_or(ReadError::Shape("q"))?;
                let maker_buys = d
                    .get("m")
                    .and_then(Value::as_bool)
                    .ok_or(ReadError::Shape("m"))?;
                let venue_ms = d.get("T").and_then(Value::as_i64).unwrap_or(recv_ms);
                let aggressor = if maker_buys {
                    Aggressor::Sell
                } else {
                    Aggressor::Buy
                };
                out.push(Normalized::Trade(Trade {
                    venue: self.venue,
                    recv_ms,
                    venue_ms,
                    price,
                    qty,
                    aggressor,
                }));
            }
            _ => {}
        }
        Ok(())
    }

    /// The REST depth snapshot (`{"lastUpdateId":..,"bids":..,"asks":..}`).
    pub fn snapshot(&self, text: &str) -> Result<Normalized, ReadError> {
        let v = json(text)?;
        let seq = v
            .get("lastUpdateId")
            .and_then(Value::as_u64)
            .ok_or(ReadError::Shape("lastUpdateId"))?;
        Ok(Normalized::Book(BookMsg::Snapshot {
            seq,
            bids: pairs(v.get("bids"), &self.units)?,
            asks: pairs(v.get("asks"), &self.units)?,
        }))
    }
}

/// Channels on one connection sharing one sequence; trade `side` is the maker's.
#[derive(Debug, Clone)]
pub struct SequencedFeed {
    pub venue: VenueId,
    pub units: Units,
    pub product: String,
    last_seq: Option<u64>,
}

impl SequencedFeed {
    pub fn new(venue: VenueId, units: Units, product: &str) -> Self {
        SequencedFeed {
            venue,
            units,
            product: product.into(),
            last_seq: None,
        }
    }

    /// A new connection starts a new sequence.
    pub fn reset_connection(&mut self) {
        self.last_seq = None;
    }

    pub fn read(&mut self, text: &str, recv_ms: i64, out: &mut Vec<Normalized>) -> ReadResult {
        let v = json(text)?;
        if let Some(seq) = v.get("sequence_num").and_then(Value::as_u64) {
            if let Some(prev) = self.last_seq
                && seq != prev + 1
                && seq > prev
            {
                out.push(Normalized::Book(BookMsg::Reset));
            }
            if self.last_seq.is_none_or(|p| seq > p) {
                self.last_seq = Some(seq);
            } else {
                return Ok(());
            }
        }
        let channel = v.get("channel").and_then(Value::as_str).unwrap_or("");
        let Some(Value::Array(events)) = v.get("events") else {
            return Ok(());
        };
        for ev in events {
            let kind = ev.get("type").and_then(Value::as_str).unwrap_or("");
            match channel {
                "l2_data" => {
                    if ev
                        .get("product_id")
                        .and_then(Value::as_str)
                        .is_some_and(|p| p != self.product)
                    {
                        continue;
                    }
                    let Some(Value::Array(ups)) = ev.get("updates") else {
                        return Err(ReadError::Shape("updates"));
                    };
                    let (mut bids, mut asks) = (Vec::new(), Vec::new());
                    for u in ups {
                        let price = u
                            .get("price_level")
                            .and_then(|x| self.units.price(x))
                            .ok_or(ReadError::Shape("price_level"))?;
                        let qty = u
                            .get("new_quantity")
                            .and_then(|x| self.units.qty(x))
                            .ok_or(ReadError::Shape("new_quantity"))?;
                        match u.get("side").and_then(Value::as_str) {
                            Some("bid") => bids.push(Level { price, qty }),
                            Some("offer") | Some("ask") => asks.push(Level { price, qty }),
                            _ => return Err(ReadError::Shape("side")),
                        }
                    }
                    out.push(Normalized::Book(match kind {
                        "snapshot" => BookMsg::Snapshot { seq: 0, bids, asks },
                        _ => BookMsg::Diff {
                            first: 0,
                            last: 0,
                            checksum: None,
                            bids,
                            asks,
                        },
                    }));
                }
                // The snapshot is history from before we connected: skip it, or a
                // reconnect would count those trades twice.
                "market_trades" if kind == "update" => {
                    let Some(Value::Array(trades)) = ev.get("trades") else {
                        return Err(ReadError::Shape("trades"));
                    };
                    // Newest first in each message; the engine wants arrival order.
                    for t in trades.iter().rev() {
                        if t.get("product_id")
                            .and_then(Value::as_str)
                            .is_some_and(|p| p != self.product)
                        {
                            continue;
                        }
                        let price = t
                            .get("price")
                            .and_then(|x| self.units.price(x))
                            .ok_or(ReadError::Shape("price"))?;
                        let qty = t
                            .get("size")
                            .and_then(|x| self.units.qty(x))
                            .ok_or(ReadError::Shape("size"))?;
                        let aggressor = match t.get("side").and_then(Value::as_str) {
                            Some("BUY") => Aggressor::Sell,
                            Some("SELL") => Aggressor::Buy,
                            _ => return Err(ReadError::Shape("side")),
                        };
                        let venue_ms = t
                            .get("time")
                            .and_then(Value::as_str)
                            .and_then(rfc3339_ms)
                            .unwrap_or(recv_ms);
                        out.push(Normalized::Trade(Trade {
                            venue: self.venue,
                            recv_ms,
                            venue_ms,
                            price,
                            qty,
                            aggressor,
                        }));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Book with a CRC-32 checksum per update; trade `side` is the taker's.
#[derive(Debug, Clone)]
pub struct ChecksumFeed {
    pub venue: VenueId,
    pub units: Units,
    pub symbol: String,
}

impl ChecksumFeed {
    pub fn new(venue: VenueId, units: Units, symbol: &str) -> Self {
        ChecksumFeed {
            venue,
            units,
            symbol: symbol.into(),
        }
    }

    fn levels(&self, v: Option<&Value>) -> Result<Vec<Level>, ReadError> {
        let Some(Value::Array(a)) = v else {
            return Ok(Vec::new());
        };
        a.iter()
            .map(|l| {
                let price = l
                    .get("price")
                    .and_then(|x| self.units.price(x))
                    .ok_or(ReadError::Shape("price"))?;
                let qty = l
                    .get("qty")
                    .and_then(|x| self.units.qty(x))
                    .ok_or(ReadError::Shape("qty"))?;
                Ok(Level { price, qty })
            })
            .collect()
    }

    pub fn read(&mut self, text: &str, recv_ms: i64, out: &mut Vec<Normalized>) -> ReadResult {
        let v = json(text)?;
        let channel = v.get("channel").and_then(Value::as_str).unwrap_or("");
        let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
        let Some(Value::Array(data)) = v.get("data") else {
            return Ok(());
        };
        for d in data {
            if d.get("symbol")
                .and_then(Value::as_str)
                .is_some_and(|s| s != self.symbol)
            {
                continue;
            }
            match channel {
                "book" => {
                    let bids = self.levels(d.get("bids"))?;
                    let asks = self.levels(d.get("asks"))?;
                    out.push(Normalized::Book(match kind {
                        "snapshot" => BookMsg::Snapshot { seq: 0, bids, asks },
                        "update" => {
                            let checksum =
                                d.get("checksum").and_then(Value::as_u64).map(|c| c as u32);
                            BookMsg::Diff {
                                first: 0,
                                last: 0,
                                checksum,
                                bids,
                                asks,
                            }
                        }
                        _ => continue,
                    }));
                }
                "trade" if kind == "update" => {
                    let price = d
                        .get("price")
                        .and_then(|x| self.units.price(x))
                        .ok_or(ReadError::Shape("price"))?;
                    let qty = d
                        .get("qty")
                        .and_then(|x| self.units.qty(x))
                        .ok_or(ReadError::Shape("qty"))?;
                    let aggressor = match d.get("side").and_then(Value::as_str) {
                        Some("buy") => Aggressor::Buy,
                        Some("sell") => Aggressor::Sell,
                        _ => return Err(ReadError::Shape("side")),
                    };
                    let venue_ms = d
                        .get("timestamp")
                        .and_then(Value::as_str)
                        .and_then(rfc3339_ms)
                        .unwrap_or(recv_ms);
                    out.push(Normalized::Trade(Trade {
                        venue: self.venue,
                        recv_ms,
                        venue_ms,
                        price,
                        qty,
                        aggressor,
                    }));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// The three BTC readers behind one call, numbered as
/// [`crate::engine::btc_three_venues`] numbers them. `source` names the feed
/// the text came from: "coinbase", "kraken", "binance", or "binance_rest" for
/// the depth snapshot. Internal names only; users see "Exchange N".
#[derive(Debug, Clone)]
pub struct BtcFeeds {
    pub sequenced: SequencedFeed,
    pub checksum: ChecksumFeed,
    pub update_ids: UpdateIdFeed,
}

impl Default for BtcFeeds {
    fn default() -> Self {
        let u = Units {
            price_decimals: 2,
            qty_decimals: 8,
        };
        BtcFeeds {
            sequenced: SequencedFeed::new(VenueId(0), u, "BTC-USD"),
            checksum: ChecksumFeed::new(VenueId(1), u, "BTC/USD"),
            update_ids: UpdateIdFeed {
                venue: VenueId(2),
                units: u,
            },
        }
    }
}

impl BtcFeeds {
    /// The three readers for `coin` (Bitcoin's are [`BtcFeeds::default`]).
    pub fn for_coin(coin: &crate::crypto::Coin) -> Self {
        let u = Units {
            price_decimals: coin.price_decimals,
            qty_decimals: 8,
        };
        BtcFeeds {
            sequenced: SequencedFeed::new(VenueId(0), u, coin.coinbase),
            checksum: ChecksumFeed::new(VenueId(1), u, coin.kraken),
            update_ids: UpdateIdFeed {
                venue: VenueId(2),
                units: u,
            },
        }
    }

    /// Read one message; returns the venue it belongs to.
    pub fn read(
        &mut self,
        source: &str,
        text: &str,
        recv_ms: i64,
        out: &mut Vec<Normalized>,
    ) -> Result<Option<VenueId>, ReadError> {
        match source {
            "coinbase" => {
                self.sequenced.read(text, recv_ms, out)?;
                Ok(Some(VenueId(0)))
            }
            "kraken" => {
                self.checksum.read(text, recv_ms, out)?;
                Ok(Some(VenueId(1)))
            }
            "binance" => {
                self.update_ids.read(text, recv_ms, out)?;
                Ok(Some(VenueId(2)))
            }
            "binance_rest" => {
                out.push(self.update_ids.snapshot(text)?);
                Ok(Some(VenueId(2)))
            }
            _ => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    const U: Units = Units {
        price_decimals: 2,
        qty_decimals: 8,
    };

    #[test]
    fn times() {
        assert_eq!(rfc3339_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            rfc3339_ms("2026-10-03T16:39:18.121789Z"),
            Some(1_791_045_558_121)
        );
        assert_eq!(rfc3339_ms("2000-03-01T00:00:00.5Z"), Some(951_868_800_500));
        assert_eq!(rfc3339_ms("nope"), None);
    }

    #[test]
    fn update_id_feed_reads_depth_trade_and_snapshot() {
        let mut f = UpdateIdFeed {
            venue: VenueId(2),
            units: U,
        };
        let mut out = vec![];
        f.read(r#"{"stream":"btcusdt@depth@100ms","data":{"e":"depthUpdate","E":1,"s":"BTCUSDT","U":7,"u":9,"b":[["84823.06000000","0.00006000"]],"a":[["84863.51000000","0.00000000"]]}}"#, 5, &mut out).unwrap();
        f.read(r#"{"stream":"btcusdt@trade","data":{"e":"trade","p":"84838.44000000","q":"0.00042000","T":1791045561834,"m":true}}"#, 6, &mut out).unwrap();
        assert_eq!(
            out[0],
            Normalized::Book(BookMsg::Diff {
                first: 7,
                last: 9,
                checksum: None,
                bids: vec![Level {
                    price: 8_482_306,
                    qty: 6_000
                }],
                asks: vec![Level {
                    price: 8_486_351,
                    qty: 0
                }]
            })
        );
        assert_eq!(
            out[1],
            Normalized::Trade(Trade {
                venue: VenueId(2),
                recv_ms: 6,
                venue_ms: 1_791_045_561_834,
                price: 8_483_844,
                qty: 42_000,
                aggressor: Aggressor::Sell
            })
        );
        let s = f
            .snapshot(r#"{"lastUpdateId":101,"bids":[["1.00","2.0"]],"asks":[]}"#)
            .unwrap();
        assert_eq!(
            s,
            Normalized::Book(BookMsg::Snapshot {
                seq: 101,
                bids: vec![Level {
                    price: 100,
                    qty: 200_000_000
                }],
                asks: vec![]
            })
        );
        assert!(f.read("{not json", 0, &mut out).is_err());
    }

    #[test]
    fn sequenced_feed_flags_a_jump_and_reads_maker_side() {
        let mut f = SequencedFeed::new(VenueId(0), U, "BTC-USD");
        let mut out = vec![];
        f.read(r#"{"channel":"l2_data","sequence_num":0,"events":[{"type":"snapshot","product_id":"BTC-USD","updates":[{"side":"bid","price_level":"84824.99","new_quantity":"0.14845565"},{"side":"offer","price_level":"84825","new_quantity":"1"}]}]}"#, 1, &mut out).unwrap();
        f.read(r#"{"channel":"market_trades","sequence_num":1,"events":[{"type":"update","trades":[{"product_id":"BTC-USD","price":"84825","size":"0.00028641","time":"2026-10-03T16:39:18.121789Z","side":"SELL"},{"product_id":"BTC-USD","price":"84824.99","size":"0.1","time":"2026-10-03T16:39:18.1Z","side":"BUY"}]}]}"#, 2, &mut out).unwrap();
        assert!(matches!(out[0], Normalized::Book(BookMsg::Snapshot { .. })));
        // Oldest first; maker SELL means a buyer lifted the offer.
        assert_eq!(
            out[1],
            Normalized::Trade(Trade {
                venue: VenueId(0),
                recv_ms: 2,
                venue_ms: 1_791_045_558_100,
                price: 8_482_499,
                qty: 10_000_000,
                aggressor: Aggressor::Sell
            })
        );
        assert_eq!(
            out[2],
            Normalized::Trade(Trade {
                venue: VenueId(0),
                recv_ms: 2,
                venue_ms: 1_791_045_558_121,
                price: 8_482_500,
                qty: 28_641,
                aggressor: Aggressor::Buy
            })
        );
        out.clear();
        f.read(
            r#"{"channel":"heartbeats","sequence_num":3,"events":[]}"#,
            3,
            &mut out,
        )
        .unwrap();
        assert_eq!(out, vec![Normalized::Book(BookMsg::Reset)], "2 was missed");
        out.clear();
        f.read(
            r#"{"channel":"heartbeats","sequence_num":3,"events":[]}"#,
            3,
            &mut out,
        )
        .unwrap();
        assert!(out.is_empty(), "a repeat is ignored");
        f.reset_connection();
        f.read(
            r#"{"channel":"heartbeats","sequence_num":0,"events":[]}"#,
            3,
            &mut out,
        )
        .unwrap();
        assert!(out.is_empty(), "a new connection starts again at 0");
    }

    #[test]
    fn checksum_feed_reads_numbers_exactly() {
        let mut f = ChecksumFeed::new(VenueId(1), U, "BTC/USD");
        let mut out = vec![];
        f.read(r#"{"channel":"book","type":"update","data":[{"symbol":"BTC/USD","bids":[{"price":84822.4,"qty":5.273e-05}],"asks":[],"checksum":835559498}]}"#, 1, &mut out).unwrap();
        f.read(r#"{"channel":"trade","type":"update","data":[{"symbol":"BTC/USD","side":"buy","price":84822.9,"qty":0.00294743,"timestamp":"2026-10-03T16:39:20.962100Z"}]}"#, 2, &mut out).unwrap();
        f.read(r#"{"channel":"book","type":"update","data":[{"symbol":"ETH/USD","bids":[],"asks":[],"checksum":1}]}"#, 1, &mut out).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            Normalized::Book(BookMsg::Diff {
                first: 0,
                last: 0,
                checksum: Some(835_559_498),
                bids: vec![Level {
                    price: 8_482_240,
                    qty: 5_273
                }],
                asks: vec![]
            })
        );
        assert_eq!(
            out[1],
            Normalized::Trade(Trade {
                venue: VenueId(1),
                recv_ms: 2,
                venue_ms: 1_791_045_560_962,
                price: 8_482_290,
                qty: 294_743,
                aggressor: Aggressor::Buy
            })
        );
    }
}
