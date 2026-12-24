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
//!
//! The readers pick out the fields they use and borrow the text, rather than
//! building a tree of every message. A field of an unexpected type reads as
//! absent, so an addition on the venue's side does not cost the message.
use alloc::borrow::Cow;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use core::marker::PhantomData;

use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::value::RawValue;

use crate::fixed::parse_units;
use crate::types::{Aggressor, BookMsg, Level, Normalized, Trade, VenueId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    Json(String),
    Shape(&'static str),
}

pub type ReadResult = Result<(), ReadError>;

fn json<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T, ReadError> {
    serde_json::from_str(text).map_err(|e| ReadError::Json(e.to_string()))
}

/// A field that reads as `Default` when its JSON is of another type.
trait Lax<'de>: Default {
    fn text(_: Cow<'de, str>) -> Self {
        Self::default()
    }
    fn int(_: i128) -> Self {
        Self::default()
    }
    fn flag(_: bool) -> Self {
        Self::default()
    }
    fn list<A: SeqAccess<'de>>(mut a: A) -> Result<Self, A::Error> {
        while a.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Self::default())
    }
}

struct LaxVisitor<T>(PhantomData<T>);

impl<'de, T: Lax<'de>> Visitor<'de> for LaxVisitor<T> {
    type Value = T;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any value")
    }
    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<T, E> {
        Ok(T::text(Cow::Borrowed(v)))
    }
    fn visit_str<E>(self, v: &str) -> Result<T, E> {
        Ok(T::text(Cow::Owned(v.into())))
    }
    fn visit_u64<E>(self, v: u64) -> Result<T, E> {
        Ok(T::int(v.into()))
    }
    fn visit_i64<E>(self, v: i64) -> Result<T, E> {
        Ok(T::int(v.into()))
    }
    fn visit_f64<E>(self, _: f64) -> Result<T, E> {
        Ok(T::default())
    }
    fn visit_bool<E>(self, v: bool) -> Result<T, E> {
        Ok(T::flag(v))
    }
    fn visit_unit<E>(self) -> Result<T, E> {
        Ok(T::default())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, a: A) -> Result<T, A::Error> {
        T::list(a)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<T, A::Error> {
        while a.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(T::default())
    }
}

/// A string.
#[derive(Default)]
struct Text<'a>(Option<Cow<'a, str>>);
impl<'de: 'a, 'a> Lax<'de> for Text<'a> {
    fn text(v: Cow<'de, str>) -> Self {
        Text(Some(v))
    }
}
impl<'de: 'a, 'a> Deserialize<'de> for Text<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(LaxVisitor(PhantomData))
    }
}
impl Text<'_> {
    fn get(&self) -> Option<&str> {
        self.0.as_deref()
    }
    /// Present and something other than `want`.
    fn is_other_than(&self, want: &str) -> bool {
        self.get().is_some_and(|s| s != want)
    }
}

/// A whole number.
#[derive(Default)]
struct Int(Option<i128>);
impl<'de> Lax<'de> for Int {
    fn int(v: i128) -> Self {
        Int(Some(v))
    }
}
impl<'de> Deserialize<'de> for Int {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(LaxVisitor(PhantomData))
    }
}
impl Int {
    fn u64(&self) -> Option<u64> {
        self.0.and_then(|v| v.try_into().ok())
    }
    fn i64(&self) -> Option<i64> {
        self.0.and_then(|v| v.try_into().ok())
    }
}

/// `true` or `false`.
#[derive(Default)]
struct Flag(Option<bool>);
impl<'de> Lax<'de> for Flag {
    fn flag(v: bool) -> Self {
        Flag(Some(v))
    }
}
impl<'de> Deserialize<'de> for Flag {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(LaxVisitor(PhantomData))
    }
}

/// An array of `T`.
struct List<T>(Option<Vec<T>>);
impl<T> Default for List<T> {
    fn default() -> Self {
        List(None)
    }
}
impl<'de, T: Deserialize<'de>> Lax<'de> for List<T> {
    fn list<A: SeqAccess<'de>>(mut a: A) -> Result<Self, A::Error> {
        let mut v = Vec::new();
        while let Some(x) = a.next_element()? {
            v.push(x);
        }
        Ok(List(Some(v)))
    }
}
impl<'de, T: Deserialize<'de>> Deserialize<'de> for List<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(LaxVisitor(PhantomData))
    }
}

/// A price or size as the venue printed it, quoted or not, turned into units
/// only once we know the message is for us.
#[derive(Default, serde::Deserialize)]
#[serde(transparent)]
struct Num<'a>(#[serde(borrow)] Option<&'a RawValue>);
impl Num<'_> {
    fn units(&self, decimals: u32) -> Option<i64> {
        let raw = self.0?.get();
        match raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            None => parse_units(raw, decimals),
            Some(s) if !s.contains('\\') => parse_units(s, decimals),
            Some(_) => parse_units(&serde_json::from_str::<String>(raw).ok()?, decimals),
        }
    }
}

/// A level written as an array: price, size, and anything after them.
#[derive(Default)]
struct Pair<'a>(Num<'a>, Num<'a>);
impl<'de: 'a, 'a> Lax<'de> for Pair<'a> {
    fn list<A: SeqAccess<'de>>(mut a: A) -> Result<Self, A::Error> {
        let p = a.next_element()?.unwrap_or_default();
        let q = a.next_element()?.unwrap_or_default();
        while a.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Pair(p, q))
    }
}
impl<'de: 'a, 'a> Deserialize<'de> for Pair<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(LaxVisitor(PhantomData))
    }
}

/// Units the instrument keeps (BTC: 2 and 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Units {
    pub price_decimals: u32,
    pub qty_decimals: u32,
}

impl Units {
    fn price(&self, n: &Num) -> Option<i64> {
        n.units(self.price_decimals)
    }
    fn qty(&self, n: &Num) -> Option<i64> {
        n.units(self.qty_decimals)
    }
}

fn pairs(v: &List<Pair>, u: &Units) -> Result<Vec<Level>, ReadError> {
    let a = v.0.as_ref().ok_or(ReadError::Shape("levels"))?;
    a.iter()
        .map(|Pair(p, q)| {
            let price = u.price(p).ok_or(ReadError::Shape("level price"))?;
            let qty = u.qty(q).ok_or(ReadError::Shape("level size"))?;
            Ok(Level { price, qty })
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

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct UpdateIdMsg<'a> {
    #[serde(borrow)]
    data: Option<UpdateIdEvent<'a>>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct UpdateIdEvent<'a> {
    #[serde(borrow, rename = "e")]
    kind: Text<'a>,
    #[serde(rename = "U")]
    first: Int,
    #[serde(rename = "u")]
    last: Int,
    /// Levels in a book update; some trade messages use `b` and `a` for order ids.
    #[serde(borrow, rename = "b")]
    bids: List<Pair<'a>>,
    #[serde(borrow, rename = "a")]
    asks: List<Pair<'a>>,
    #[serde(borrow, rename = "p")]
    price: Num<'a>,
    #[serde(borrow, rename = "q")]
    qty: Num<'a>,
    #[serde(rename = "m")]
    buyer_is_maker: Flag,
    #[serde(rename = "T")]
    time: Int,
}

#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct UpdateIdSnapshot<'a> {
    last_update_id: Int,
    #[serde(borrow)]
    bids: List<Pair<'a>>,
    #[serde(borrow)]
    asks: List<Pair<'a>>,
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
        let d = match json::<UpdateIdMsg>(text)?.data {
            Some(d) => d,
            None => json(text)?,
        };
        match d.kind.get() {
            Some("depthUpdate") => {
                out.push(Normalized::Book(BookMsg::Diff {
                    first: d.first.u64().ok_or(ReadError::Shape("U"))?,
                    last: d.last.u64().ok_or(ReadError::Shape("u"))?,
                    checksum: None,
                    bids: pairs(&d.bids, &self.units)?,
                    asks: pairs(&d.asks, &self.units)?,
                }));
            }
            Some("trade") => {
                let price = self.units.price(&d.price).ok_or(ReadError::Shape("p"))?;
                let qty = self.units.qty(&d.qty).ok_or(ReadError::Shape("q"))?;
                let maker_buys = d.buyer_is_maker.0.ok_or(ReadError::Shape("m"))?;
                let venue_ms = d.time.i64().unwrap_or(recv_ms);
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
        let v: UpdateIdSnapshot = json(text)?;
        Ok(Normalized::Book(BookMsg::Snapshot {
            seq: v
                .last_update_id
                .u64()
                .ok_or(ReadError::Shape("lastUpdateId"))?,
            bids: pairs(&v.bids, &self.units)?,
            asks: pairs(&v.asks, &self.units)?,
        }))
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct SequencedMsg<'a> {
    #[serde(borrow)]
    channel: Text<'a>,
    sequence_num: Int,
    #[serde(borrow)]
    events: List<SequencedEvent<'a>>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct SequencedEvent<'a> {
    #[serde(borrow, rename = "type")]
    kind: Text<'a>,
    #[serde(borrow)]
    product_id: Text<'a>,
    #[serde(borrow)]
    updates: List<SequencedLevel<'a>>,
    #[serde(borrow)]
    trades: List<SequencedTrade<'a>>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct SequencedLevel<'a> {
    #[serde(borrow)]
    side: Text<'a>,
    #[serde(borrow)]
    price_level: Num<'a>,
    #[serde(borrow)]
    new_quantity: Num<'a>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct SequencedTrade<'a> {
    #[serde(borrow)]
    product_id: Text<'a>,
    #[serde(borrow)]
    price: Num<'a>,
    #[serde(borrow)]
    size: Num<'a>,
    #[serde(borrow)]
    side: Text<'a>,
    #[serde(borrow)]
    time: Text<'a>,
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
        let v: SequencedMsg = json(text)?;
        if let Some(seq) = v.sequence_num.u64() {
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
        let channel = v.channel.get().unwrap_or("");
        let Some(events) = &v.events.0 else {
            return Ok(());
        };
        for ev in events {
            let kind = ev.kind.get().unwrap_or("");
            match channel {
                "l2_data" => {
                    if ev.product_id.is_other_than(&self.product) {
                        continue;
                    }
                    let Some(ups) = &ev.updates.0 else {
                        return Err(ReadError::Shape("updates"));
                    };
                    let (mut bids, mut asks) = (Vec::new(), Vec::new());
                    for u in ups {
                        let price = self
                            .units
                            .price(&u.price_level)
                            .ok_or(ReadError::Shape("price_level"))?;
                        let qty = self
                            .units
                            .qty(&u.new_quantity)
                            .ok_or(ReadError::Shape("new_quantity"))?;
                        match u.side.get() {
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
                    let Some(trades) = &ev.trades.0 else {
                        return Err(ReadError::Shape("trades"));
                    };
                    // Newest first in each message; the engine wants arrival order.
                    for t in trades.iter().rev() {
                        if t.product_id.is_other_than(&self.product) {
                            continue;
                        }
                        let price = self
                            .units
                            .price(&t.price)
                            .ok_or(ReadError::Shape("price"))?;
                        let qty = self.units.qty(&t.size).ok_or(ReadError::Shape("size"))?;
                        let aggressor = match t.side.get() {
                            Some("BUY") => Aggressor::Sell,
                            Some("SELL") => Aggressor::Buy,
                            _ => return Err(ReadError::Shape("side")),
                        };
                        let venue_ms = t.time.get().and_then(rfc3339_ms).unwrap_or(recv_ms);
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

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct ChecksumMsg<'a> {
    #[serde(borrow)]
    channel: Text<'a>,
    #[serde(borrow, rename = "type")]
    kind: Text<'a>,
    #[serde(borrow)]
    data: List<ChecksumData<'a>>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct ChecksumData<'a> {
    #[serde(borrow)]
    symbol: Text<'a>,
    #[serde(borrow)]
    bids: List<ChecksumLevel<'a>>,
    #[serde(borrow)]
    asks: List<ChecksumLevel<'a>>,
    checksum: Int,
    #[serde(borrow)]
    price: Num<'a>,
    #[serde(borrow)]
    qty: Num<'a>,
    #[serde(borrow)]
    side: Text<'a>,
    #[serde(borrow)]
    timestamp: Text<'a>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct ChecksumLevel<'a> {
    #[serde(borrow)]
    price: Num<'a>,
    #[serde(borrow)]
    qty: Num<'a>,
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

    fn levels(&self, v: &List<ChecksumLevel>) -> Result<Vec<Level>, ReadError> {
        let Some(a) = &v.0 else {
            return Ok(Vec::new());
        };
        a.iter()
            .map(|l| {
                let price = self
                    .units
                    .price(&l.price)
                    .ok_or(ReadError::Shape("price"))?;
                let qty = self.units.qty(&l.qty).ok_or(ReadError::Shape("qty"))?;
                Ok(Level { price, qty })
            })
            .collect()
    }

    pub fn read(&mut self, text: &str, recv_ms: i64, out: &mut Vec<Normalized>) -> ReadResult {
        let v: ChecksumMsg = json(text)?;
        let channel = v.channel.get().unwrap_or("");
        let kind = v.kind.get().unwrap_or("");
        let Some(data) = &v.data.0 else {
            return Ok(());
        };
        for d in data {
            if d.symbol.is_other_than(&self.symbol) {
                continue;
            }
            match channel {
                "book" => {
                    let bids = self.levels(&d.bids)?;
                    let asks = self.levels(&d.asks)?;
                    out.push(Normalized::Book(match kind {
                        "snapshot" => BookMsg::Snapshot { seq: 0, bids, asks },
                        "update" => {
                            let checksum = d.checksum.u64().map(|c| c as u32);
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
                    let price = self
                        .units
                        .price(&d.price)
                        .ok_or(ReadError::Shape("price"))?;
                    let qty = self.units.qty(&d.qty).ok_or(ReadError::Shape("qty"))?;
                    let aggressor = match d.side.get() {
                        Some("buy") => Aggressor::Buy,
                        Some("sell") => Aggressor::Sell,
                        _ => return Err(ReadError::Shape("side")),
                    };
                    let venue_ms = d.timestamp.get().and_then(rfc3339_ms).unwrap_or(recv_ms);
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

    #[test]
    fn a_field_of_another_type_reads_as_absent() {
        let mut out = vec![];
        let mut f = UpdateIdFeed {
            venue: VenueId(2),
            units: U,
        };
        // `b` and `a` are order ids in some trade messages; levels may carry a third item.
        f.read(
            r#"{"e":"trade","b":88,"a":50,"p":"1.5","q":"2","T":null,"m":false}"#,
            6,
            &mut out,
        )
        .unwrap();
        f.read(
            r#"{"data":{"e":"depthUpdate","U":1,"u":2,"b":[["1.00","2",[]]],"a":[]}}"#,
            6,
            &mut out,
        )
        .unwrap();
        f.read(r#"{"result":null,"id":1}"#, 6, &mut out).unwrap();
        assert!(matches!(&out[0], Normalized::Trade(t) if (t.price, t.venue_ms) == (150, 6)));
        assert!(matches!(&out[1], Normalized::Book(BookMsg::Diff { bids, .. }) if bids.len() == 1));
        assert_eq!(out.len(), 2);
        assert_eq!(
            f.read(
                r#"{"e":"depthUpdate","U":1,"u":2,"b":7,"a":[]}"#,
                6,
                &mut out
            ),
            Err(ReadError::Shape("levels"))
        );

        out.clear();
        let mut f = ChecksumFeed::new(VenueId(1), U, "BTC/USD");
        f.read(
            r#"{"channel":7,"type":{},"data":[{"symbol":1}]}"#,
            1,
            &mut out,
        )
        .unwrap();
        f.read(
            r#"{"method":"subscribe","result":{"channel":"book"},"success":true}"#,
            1,
            &mut out,
        )
        .unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn escaped_text_and_quoted_numbers_read_the_same() {
        let mut out = vec![];
        let mut f = ChecksumFeed::new(VenueId(1), U, "BTC/USD");
        f.read(r#"{"channel":"bo\u006fk","type":"update","data":[{"symbol":"BTC\/USD","bids":[{"price":"8482\u0032.4","qty":" 1e-3 "}],"asks":[{"price":7,"qty":0}]}]}"#, 1, &mut out).unwrap();
        assert_eq!(
            out,
            vec![Normalized::Book(BookMsg::Diff {
                first: 0,
                last: 0,
                checksum: None,
                bids: vec![Level {
                    price: 8_482_240,
                    qty: 100_000
                }],
                asks: vec![Level { price: 700, qty: 0 }]
            })]
        );
        // A bad price is an error only in a message we use.
        let level = |sym: &str| {
            alloc::format!(
                r#"{{"channel":"book","type":"update","data":[{{"symbol":"{sym}","bids":[{{"price":true,"qty":1}}]}}]}}"#
            )
        };
        assert_eq!(f.read(&level("ETH/USD"), 1, &mut out), Ok(()));
        assert_eq!(
            f.read(&level("BTC/USD"), 1, &mut out),
            Err(ReadError::Shape("price"))
        );
    }
}
