//! A reader for the dxLink WebSocket protocol (JSON), for futures order flow
//! from a vendor account: the member's own on their device, or a brand's
//! own licensed one on the hub.
//!
//! The host owns the socket and sends the handshake from [`handshake`];
//! every text message then goes through [`DxLinkReader::read`], which turns
//! `Order` events into book snapshots and diffs (orders summed per price),
//! `TimeAndSale` events into trades with their aggressor, and remembers the
//! last `Quote` (to side a print the venue left unsided).
//!
//! Protocol notes (dxLink AsyncAPI 1.0.2):
//! - Messages carry `type` and `channel`; channel 0 is the connection.
//! - `FEED_CONFIG` lists each event type's fields; `FEED_DATA` in COMPACT
//!   form alternates an event type name and a flat array of values in that
//!   order (the array is `data` in examples and `events` in the schema; both
//!   are read). FULL form is a list of objects; it is read too.
//! - Order `eventFlags`: TX_PENDING 0x01, REMOVE_EVENT 0x02, SNAPSHOT_BEGIN
//!   0x04, SNAPSHOT_END 0x08, SNAPSHOT_SNIP 0x10.
use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use crate::types::{Aggressor, BookMsg, Level, Normalized, Trade, VenueId};

pub const TX_PENDING: i64 = 0x01;
pub const REMOVE_EVENT: i64 = 0x02;
pub const SNAPSHOT_BEGIN: i64 = 0x04;
pub const SNAPSHOT_END: i64 = 0x08;
pub const SNAPSHOT_SNIP: i64 = 0x10;

pub const ORDER_FIELDS: [&str; 7] = [
    "eventType",
    "eventSymbol",
    "eventFlags",
    "index",
    "orderSide",
    "price",
    "size",
];
pub const TRADE_FIELDS: [&str; 9] = [
    "eventType",
    "eventSymbol",
    "eventFlags",
    "time",
    "price",
    "size",
    "aggressorSide",
    "type",
    "spreadLeg",
];
pub const QUOTE_FIELDS: [&str; 4] = ["eventType", "eventSymbol", "bidPrice", "askPrice"];

/// The messages a client sends after connecting, in order: SETUP, AUTH (when
/// a token is given), the feed channel, its setup and the subscription.
/// `order_source` is the depth source ("glbx": price levels; "GLBX": every
/// order).
pub fn handshake(token: Option<&str>, symbol: &str, order_source: &str) -> Vec<String> {
    let mut m = vec![json!({"type": "SETUP", "channel": 0, "keepaliveTimeout": 60, "acceptKeepaliveTimeout": 60, "version": "0.1-talyon/1.0"}).to_string()];
    if let Some(t) = token {
        m.push(json!({"type": "AUTH", "channel": 0, "token": t}).to_string());
    }
    m.push(json!({"type": "CHANNEL_REQUEST", "channel": 1, "service": "FEED", "parameters": {"contract": "AUTO"}}).to_string());
    m.push(json!({"type": "FEED_SETUP", "channel": 1, "acceptAggregationPeriod": 0, "acceptDataFormat": "COMPACT",
        "acceptEventFields": {"Order": ORDER_FIELDS, "TimeAndSale": TRADE_FIELDS, "Quote": QUOTE_FIELDS}}).to_string());
    m.push(subscription("add", symbol, order_source));
    m
}

/// Add or remove the subscription (`action` "add" or "remove"); removing
/// and adding the Order subscription makes the server send the book afresh.
pub fn subscription(action: &str, symbol: &str, order_source: &str) -> String {
    json!({"type": "FEED_SUBSCRIPTION", "channel": 1, action: [
        {"type": "Quote", "symbol": symbol},
        {"type": "TimeAndSale", "symbol": symbol},
        {"type": "Order", "symbol": symbol, "source": order_source},
    ]})
    .to_string()
}

pub fn keepalive() -> String {
    json!({"type": "KEEPALIVE", "channel": 0}).to_string()
}

/// What the reader saw that the host must act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    Authorized,
    Unauthorized,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct DxLinkReader {
    venue: VenueId,
    price_decimals: u32,
    fields: HashMap<String, Vec<String>>,
    /// index → (is bid, price units, contracts)
    orders: HashMap<i64, (bool, i64, i64)>,
    levels: [BTreeMap<i64, i64>; 2],
    in_snapshot: bool,
    sent_snapshot: bool,
    touched: Vec<(bool, i64)>,
    bid: Option<i64>,
    ask: Option<i64>,
}

fn f64_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse::<f64>().ok(),
        _ => None,
    }
    .filter(|x| x.is_finite())
}

impl DxLinkReader {
    pub fn new(venue: VenueId, price_decimals: u32) -> Self {
        let mut fields = HashMap::new();
        fields.insert(
            "Order".to_string(),
            ORDER_FIELDS.iter().map(|s| s.to_string()).collect(),
        );
        fields.insert(
            "TimeAndSale".to_string(),
            TRADE_FIELDS.iter().map(|s| s.to_string()).collect(),
        );
        fields.insert(
            "Quote".to_string(),
            QUOTE_FIELDS.iter().map(|s| s.to_string()).collect(),
        );
        DxLinkReader {
            venue,
            price_decimals,
            fields,
            orders: HashMap::new(),
            levels: [BTreeMap::new(), BTreeMap::new()],
            in_snapshot: false,
            sent_snapshot: false,
            touched: Vec::new(),
            bid: None,
            ask: None,
        }
    }

    fn units(&self, price: f64) -> i64 {
        (price * crate::fixed::pow10(self.price_decimals) as f64).round() as i64
    }

    /// A new connection: the book starts again.
    pub fn reset(&mut self) -> Normalized {
        self.orders.clear();
        self.levels = [BTreeMap::new(), BTreeMap::new()];
        self.in_snapshot = false;
        self.sent_snapshot = false;
        self.touched.clear();
        Normalized::Book(BookMsg::Reset)
    }

    pub fn read(
        &mut self,
        text: &str,
        recv_ms: i64,
        out: &mut Vec<Normalized>,
    ) -> Result<Option<Notice>, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        match v.get("type").and_then(Value::as_str) {
            Some("AUTH_STATE") => Ok(Some(match v.get("state").and_then(Value::as_str) {
                Some("AUTHORIZED") => Notice::Authorized,
                _ => Notice::Unauthorized,
            })),
            Some("ERROR") => Ok(Some(Notice::Error(
                v.get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("error")
                    .to_string(),
            ))),
            Some("FEED_CONFIG") => {
                if let Some(Value::Object(m)) = v.get("eventFields") {
                    for (k, f) in m {
                        if let Value::Array(a) = f {
                            self.fields.insert(
                                k.clone(),
                                a.iter()
                                    .filter_map(|x| x.as_str().map(String::from))
                                    .collect(),
                            );
                        }
                    }
                }
                Ok(None)
            }
            Some("FEED_DATA") => {
                let data = v
                    .get("data")
                    .or_else(|| v.get("events"))
                    .cloned()
                    .unwrap_or(Value::Null);
                let Value::Array(items) = data else {
                    return Ok(None);
                };
                let mut events: Vec<HashMap<String, Value>> = Vec::new();
                if items.first().is_some_and(Value::is_string) {
                    // COMPACT: name, flat values, name, flat values...
                    let mut i = 0;
                    while i + 1 < items.len() {
                        let (Some(name), Value::Array(vals)) = (items[i].as_str(), &items[i + 1])
                        else {
                            break;
                        };
                        if let Some(fields) = self.fields.get(name).filter(|f| !f.is_empty()) {
                            for chunk in vals.chunks(fields.len()) {
                                if chunk.len() < fields.len() {
                                    break;
                                }
                                let mut e: HashMap<String, Value> =
                                    fields.iter().cloned().zip(chunk.iter().cloned()).collect();
                                e.insert("eventType".into(), Value::String(name.into()));
                                events.push(e);
                            }
                        }
                        i += 2;
                    }
                } else {
                    for it in items {
                        if let Value::Object(m) = it {
                            events.push(m.into_iter().collect());
                        }
                    }
                }
                for e in events {
                    self.event(&e, recv_ms, out);
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn event(&mut self, e: &HashMap<String, Value>, recv_ms: i64, out: &mut Vec<Normalized>) {
        let get = |k: &str| e.get(k);
        match get("eventType").and_then(Value::as_str) {
            Some("Quote") => {
                if let Some(b) = get("bidPrice").and_then(f64_of) {
                    self.bid = Some(self.units(b));
                }
                if let Some(a) = get("askPrice").and_then(f64_of) {
                    self.ask = Some(self.units(a));
                }
            }
            Some("TimeAndSale") => {
                let flags = get("eventFlags").and_then(Value::as_i64).unwrap_or(0);
                if flags & REMOVE_EVENT != 0 {
                    return;
                }
                if get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t != "NEW")
                {
                    return;
                }
                if get("spreadLeg").and_then(Value::as_bool) == Some(true) {
                    return;
                }
                let (Some(p), Some(q)) =
                    (get("price").and_then(f64_of), get("size").and_then(f64_of))
                else {
                    return;
                };
                let price = self.units(p);
                let qty = q.round() as i64;
                if qty <= 0 {
                    return;
                }
                let aggressor = match get("aggressorSide").and_then(Value::as_str) {
                    Some("BUY") => Aggressor::Buy,
                    Some("SELL") => Aggressor::Sell,
                    _ => match (self.bid, self.ask) {
                        (_, Some(a)) if price >= a => Aggressor::Buy,
                        (Some(b), _) if price <= b => Aggressor::Sell,
                        _ => return,
                    },
                };
                let venue_ms = get("time").and_then(Value::as_i64).unwrap_or(recv_ms);
                out.push(Normalized::Trade(Trade {
                    venue: self.venue,
                    recv_ms,
                    venue_ms,
                    price,
                    qty,
                    aggressor,
                }));
            }
            Some("Order") => self.order(e, out),
            _ => {}
        }
    }

    fn order(&mut self, e: &HashMap<String, Value>, out: &mut Vec<Normalized>) {
        let flags = e.get("eventFlags").and_then(Value::as_i64).unwrap_or(0);
        if flags & SNAPSHOT_BEGIN != 0 {
            self.orders.clear();
            self.levels = [BTreeMap::new(), BTreeMap::new()];
            self.touched.clear();
            self.in_snapshot = true;
        }
        if let Some(index) = e.get("index").and_then(Value::as_i64) {
            // Off its old price first.
            if let Some((bid, p, q)) = self.orders.remove(&index) {
                self.add(bid, p, -q);
            }
            let size = e
                .get("size")
                .and_then(f64_of)
                .map(|s| s.round() as i64)
                .unwrap_or(0);
            let price = e.get("price").and_then(f64_of).map(|p| self.units(p));
            let bid = match e.get("orderSide").and_then(Value::as_str) {
                Some("BUY") => Some(true),
                Some("SELL") => Some(false),
                _ => None,
            };
            if flags & REMOVE_EVENT == 0
                && size > 0
                && let (Some(price), Some(bid)) = (price, bid)
            {
                self.orders.insert(index, (bid, price, size));
                self.add(bid, price, size);
            }
        }
        let snapshot_done = flags & (SNAPSHOT_END | SNAPSHOT_SNIP) != 0;
        if self.in_snapshot {
            if snapshot_done {
                self.in_snapshot = false;
                self.emit_snapshot(out);
            }
            return;
        }
        if flags & TX_PENDING != 0 {
            return;
        }
        if !self.sent_snapshot {
            self.emit_snapshot(out);
            return;
        }
        let mut bids = Vec::new();
        let mut asks = Vec::new();
        self.touched.sort();
        self.touched.dedup();
        for (bid, p) in self.touched.drain(..) {
            let q = self.levels[usize::from(!bid)].get(&p).copied().unwrap_or(0);
            if bid {
                bids.push(Level { price: p, qty: q })
            } else {
                asks.push(Level { price: p, qty: q })
            }
        }
        if !bids.is_empty() || !asks.is_empty() {
            out.push(Normalized::Book(BookMsg::Diff {
                first: 0,
                last: 0,
                checksum: None,
                bids,
                asks,
            }));
        }
    }

    fn add(&mut self, bid: bool, price: i64, q: i64) {
        let side = &mut self.levels[usize::from(!bid)];
        let e = side.entry(price).or_insert(0);
        *e += q;
        if *e <= 0 {
            side.remove(&price);
        }
        self.touched.push((bid, price));
    }

    fn emit_snapshot(&mut self, out: &mut Vec<Normalized>) {
        self.touched.clear();
        self.sent_snapshot = true;
        let lv = |m: &BTreeMap<i64, i64>| {
            m.iter()
                .map(|(p, q)| Level { price: *p, qty: *q })
                .collect()
        };
        out.push(Normalized::Book(BookMsg::Snapshot {
            seq: 0,
            bids: lv(&self.levels[0]),
            asks: lv(&self.levels[1]),
        }));
    }

    pub fn quote(&self) -> (Option<i64>, Option<i64>) {
        (self.bid, self.ask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(r: &mut DxLinkReader, v: Value) -> Vec<Normalized> {
        let mut out = Vec::new();
        r.read(&v.to_string(), 1000, &mut out).unwrap();
        out
    }

    #[test]
    fn handshake_is_setup_auth_channel_feed_subscription() {
        let m = handshake(Some("tok"), "/GCZ26:XCEC", "glbx");
        let types: Vec<String> = m
            .iter()
            .map(|s| {
                serde_json::from_str::<Value>(s).unwrap()["type"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect();
        assert_eq!(
            types,
            [
                "SETUP",
                "AUTH",
                "CHANNEL_REQUEST",
                "FEED_SETUP",
                "FEED_SUBSCRIPTION"
            ]
        );
        assert!(m[4].contains("\"source\":\"glbx\""));
        assert_eq!(handshake(None, "/GCZ26:XCEC", "glbx").len(), 4);
    }

    #[test]
    fn orders_sum_into_levels_snapshot_then_diffs() {
        let mut r = DxLinkReader::new(VenueId(0), 1);
        assert_eq!(
            read(
                &mut r,
                json!({"type": "AUTH_STATE", "channel": 0, "state": "AUTHORIZED"})
            )
            .len(),
            0
        );
        let mut out = Vec::new();
        assert_eq!(
            r.read(
                &json!({"type": "AUTH_STATE", "state": "UNAUTHORIZED"}).to_string(),
                0,
                &mut out
            )
            .unwrap(),
            Some(Notice::Unauthorized)
        );
        // COMPACT, in the server's own field order.
        read(
            &mut r,
            json!({"type": "FEED_CONFIG", "channel": 1, "dataFormat": "COMPACT", "eventFields": {"Order": ["eventType", "eventSymbol", "index", "price", "size", "orderSide", "eventFlags"]}}),
        );
        let snap = read(
            &mut r,
            json!({"type": "FEED_DATA", "channel": 1, "data": ["Order", [
                "Order", "/GCZ26:XCEC", 1, 2650.1, 3, "BUY", SNAPSHOT_BEGIN,
                "Order", "/GCZ26:XCEC", 2, 2650.1, 2, "BUY", 0,
                "Order", "/GCZ26:XCEC", 3, 2650.3, 4, "SELL", SNAPSHOT_END,
            ]]}),
        );
        assert_eq!(
            snap,
            vec![Normalized::Book(BookMsg::Snapshot {
                seq: 0,
                bids: vec![Level {
                    price: 26501,
                    qty: 5
                }],
                asks: vec![Level {
                    price: 26503,
                    qty: 4
                }]
            })]
        );
        // Order 1 moves up a tick inside a transaction; one diff when it ends.
        let d = read(
            &mut r,
            json!({"type": "FEED_DATA", "channel": 1, "events": ["Order", [
                "Order", "/GCZ26:XCEC", 1, 2650.2, 3, "BUY", TX_PENDING,
                "Order", "/GCZ26:XCEC", 3, "NaN", 0, "SELL", REMOVE_EVENT,
            ]]}),
        );
        assert_eq!(
            d,
            vec![Normalized::Book(BookMsg::Diff {
                first: 0,
                last: 0,
                checksum: None,
                bids: vec![
                    Level {
                        price: 26501,
                        qty: 2
                    },
                    Level {
                        price: 26502,
                        qty: 3
                    }
                ],
                asks: vec![Level {
                    price: 26503,
                    qty: 0
                }]
            })]
        );
    }

    #[test]
    fn trades_take_the_aggressor_or_the_quote_and_skip_corrections() {
        let mut r = DxLinkReader::new(VenueId(0), 1);
        read(
            &mut r,
            json!({"type": "FEED_DATA", "channel": 1, "data": [
            {"eventType": "Quote", "eventSymbol": "/GCZ26:XCEC", "bidPrice": 2650.0, "askPrice": 2650.2}]}),
        );
        let t = read(
            &mut r,
            json!({"type": "FEED_DATA", "channel": 1, "data": [
            {"eventType": "TimeAndSale", "price": 2650.1, "size": 2, "aggressorSide": "BUY", "type": "NEW", "time": 5},
            {"eventType": "TimeAndSale", "price": 2650.0, "size": 1, "aggressorSide": "UNDEFINED", "type": "NEW"},
            {"eventType": "TimeAndSale", "price": 2650.1, "size": 1, "aggressorSide": "UNDEFINED", "type": "NEW"},
            {"eventType": "TimeAndSale", "price": 2650.1, "size": 9, "aggressorSide": "BUY", "type": "CORRECTION"},
            {"eventType": "TimeAndSale", "price": 2650.1, "size": 9, "aggressorSide": "BUY", "type": "NEW", "spreadLeg": true}]}),
        );
        let sides: Vec<(i64, i64, Aggressor)> = t
            .iter()
            .map(|n| match n {
                Normalized::Trade(t) => (t.price, t.qty, t.aggressor),
                _ => panic!(),
            })
            .collect();
        assert_eq!(
            sides,
            vec![(26501, 2, Aggressor::Buy), (26500, 1, Aggressor::Sell)]
        );
    }

    #[test]
    fn without_snapshot_marks_the_first_finished_change_sends_the_book() {
        let mut r = DxLinkReader::new(VenueId(0), 1);
        let out = read(
            &mut r,
            json!({"type": "FEED_DATA", "data": [
            {"eventType": "Order", "index": 7, "price": 2650.0, "size": 1, "orderSide": "SELL", "eventFlags": 0}]}),
        );
        assert!(matches!(out[0], Normalized::Book(BookMsg::Snapshot { .. })));
        assert_eq!(r.reset(), Normalized::Book(BookMsg::Reset));
    }
}
