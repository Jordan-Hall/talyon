//! JSON entry points shared by the browser (WASM) and Android (JNI) hosts.
//!
//! - [`evaluate_json`]: one-shot studies over bar frames the client already
//!   holds: cluster analysis (imbalances, stacks), volume profile (with value
//!   area and developing point of control) and bar merging.
//! - [`Session`]: a whole engine on the device, for data that must never pass
//!   through our servers (a member's own futures data). It takes normalised
//!   messages and returns the same frames the hub streams, so one renderer
//!   draws both.
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine::{Config, Engine, Output};
use crate::footprint::{self, BarView, FpCell, ImbalanceConfig};
use crate::frame::{Encoder, Kinds};
use crate::profile;
use crate::types::{Aggressor, BookMsg, Level, Normalized, Trade, VenueId, VenueMask};

const MAX_INPUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_BARS: usize = 10_000;

fn err(msg: impl ToString) -> String {
    json!({"ok": false, "error": msg.to_string()}).to_string()
}

/// A bar as a `bar` frame carries it (sizes in lots).
#[derive(Debug, Deserialize)]
struct BarIn {
    t: i64,
    d: i64,
    tick: i64,
    o: Option<i64>,
    h: Option<i64>,
    l: Option<i64>,
    c: Option<i64>,
    #[serde(default)]
    cvd: i64,
    #[serde(default)]
    n: u32,
    r: Vec<(i64, i64, i64)>,
}

impl BarIn {
    fn view(self) -> BarView {
        let (buy, sell) = self.r.iter().fold((0, 0), |(b, s), x| (b + x.1, s + x.2));
        BarView {
            start_ms: self.t,
            dur_ms: self.d,
            tick: self.tick.max(1),
            open: self.o,
            high: self.h,
            low: self.l,
            close: self.c,
            buy,
            sell,
            delta: buy - sell,
            cvd: self.cvd,
            trades: self.n,
            levels: self
                .r
                .into_iter()
                .map(|(price, buy, sell)| FpCell { price, buy, sell })
                .collect(),
        }
    }
}

fn bar_json(v: &BarView) -> Value {
    json!({"t": v.start_ms, "d": v.dur_ms, "tick": v.tick, "o": v.open, "h": v.high, "l": v.low, "c": v.close,
        "b": v.buy, "s": v.sell, "cvd": v.cvd, "n": v.trades, "r": v.levels.iter().map(|c| [c.price, c.buy, c.sell]).collect::<Vec<_>>()})
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    /// Cluster cells and imbalances per bar.
    Footprint {
        bars: Vec<BarIn>,
        #[serde(default = "ratio")]
        ratio_pct: u32,
        #[serde(default)]
        min_qty: i64,
        #[serde(default = "stack")]
        stack: usize,
    },
    /// One profile over all the bars.
    Profile {
        bars: Vec<BarIn>,
        tick: i64,
        #[serde(default = "va")]
        value_area_pct: u32,
    },
    /// Bars merged into longer ones of `dur_ms`, aligned to the epoch, on `tick`.
    Merge {
        bars: Vec<BarIn>,
        dur_ms: i64,
        tick: i64,
    },
    /// Price against delta / CVD divergences at swing highs and lows.
    Divergence {
        bars: Vec<BarIn>,
        #[serde(default = "pivot")]
        pivot: usize,
    },
    /// POC / VAH / VAL of each completed prior session, with naked flags.
    Levels {
        bars: Vec<BarIn>,
        #[serde(default = "session_ms")]
        session_ms: i64,
        #[serde(default)]
        offset_ms: i64,
    },
}
fn session_ms() -> i64 {
    86_400_000
}
fn pivot() -> usize {
    crate::divergence::DEFAULT_PIVOT
}
fn ratio() -> u32 {
    300
}
fn stack() -> usize {
    3
}
fn va() -> u32 {
    70
}

/// One-shot studies; see the module docs. Always returns `{"ok":..}` JSON.
pub fn evaluate_json(input: &str) -> String {
    if input.len() > MAX_INPUT_BYTES {
        return err("input too large");
    }
    let req: Request = match serde_json::from_str(input) {
        Ok(r) => r,
        Err(e) => return err(e),
    };
    let too_many = |n: usize| n > MAX_BARS;
    match req {
        Request::Footprint {
            bars,
            ratio_pct,
            min_qty,
            stack,
        } => {
            if too_many(bars.len()) {
                return err("too many bars");
            }
            let cfg = ImbalanceConfig {
                ratio_pct: ratio_pct.clamp(100, 10_000),
                min_qty,
                stack: stack.clamp(1, 50),
            };
            let out: Vec<Value> = bars.into_iter().map(|b| {
                let a = footprint::analyse(&b.view(), &cfg);
                json!({"poc": a.poc, "max_volume": a.max_volume, "max_abs_delta": a.max_abs_delta,
                    "unfinished_high": a.unfinished_high, "unfinished_low": a.unfinished_low,
                    "exhaustion_high": a.exhaustion_high, "exhaustion_low": a.exhaustion_low,
                    "cells": a.cells.iter().map(|c| [c.price, c.buy, c.sell, c.imbalance as i64]).collect::<Vec<_>>(),
                    "stacks": a.stacks.iter().map(|s| json!({"side": if s.side == Aggressor::Buy {1} else {-1}, "low": s.low, "high": s.high, "levels": s.levels})).collect::<Vec<_>>()})
            }).collect();
            json!({"ok": true, "bars": out}).to_string()
        }
        Request::Profile {
            bars,
            tick,
            value_area_pct,
        } => {
            if too_many(bars.len()) {
                return err("too many bars");
            }
            if tick <= 0 {
                return err("tick must be positive");
            }
            let views: Vec<BarView> = bars.into_iter().map(BarIn::view).collect();
            let p = profile::build(&views, tick, value_area_pct);
            let dev = profile::developing_poc(&views, tick);
            json!({"ok": true, "tick": p.tick, "total": p.total, "poc": p.poc, "val": p.val, "vah": p.vah,
                "rows": p.rows.iter().map(|r| [r.price, r.buy, r.sell]).collect::<Vec<_>>(), "developing_poc": dev}).to_string()
        }
        Request::Merge { bars, dur_ms, tick } => {
            if too_many(bars.len()) {
                return err("too many bars");
            }
            if dur_ms <= 0 || tick <= 0 {
                return err("dur_ms and tick must be positive");
            }
            let views: Vec<BarView> = bars.into_iter().map(BarIn::view).collect();
            let mut out = Vec::new();
            let mut i = 0;
            while i < views.len() {
                let start = crate::fixed::floor_to(views[i].start_ms, dur_ms);
                let mut j = i;
                while j < views.len() && crate::fixed::floor_to(views[j].start_ms, dur_ms) == start
                {
                    j += 1;
                }
                if let Some(m) = footprint::merge(&views[i..j], start, dur_ms, tick) {
                    out.push(bar_json(&m));
                }
                i = j;
            }
            json!({"ok": true, "bars": out}).to_string()
        }
        Request::Divergence { bars, pivot } => {
            if too_many(bars.len()) {
                return err("too many bars");
            }
            if !(1..=50).contains(&pivot) {
                return err("pivot must be 1 to 50");
            }
            let views: Vec<BarView> = bars.into_iter().map(BarIn::view).collect();
            let found = crate::divergence::find(&views, pivot);
            match serde_json::to_value(&found) {
                Ok(v) => json!({"ok": true, "divergences": v}).to_string(),
                Err(e) => err(e),
            }
        }
        Request::Levels {
            bars,
            session_ms,
            offset_ms,
        } => {
            if too_many(bars.len()) {
                return err("too many bars");
            }
            if session_ms <= 0 {
                return err("session_ms must be positive");
            }
            let views: Vec<BarView> = bars.into_iter().map(BarIn::view).collect();
            let found = profile::session_levels(&views, session_ms, offset_ms);
            match serde_json::to_value(&found) {
                Ok(v) => json!({"ok": true, "levels": v}).to_string(),
                Err(e) => err(e),
            }
        }
    }
}

/// A normalised message as a device connector sends it. Prices and sizes
/// are integers in the session's units.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MsgIn {
    venue: u8,
    /// Receive time, ms.
    t: i64,
    #[serde(default)]
    snapshot: Option<BookIn>,
    #[serde(default)]
    diff: Option<BookIn>,
    #[serde(default)]
    trade: Option<TradeIn>,
    #[serde(default)]
    reset: bool,
}

#[derive(Debug, Deserialize)]
struct BookIn {
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    first: u64,
    #[serde(default)]
    last: u64,
    #[serde(default)]
    checksum: Option<u32>,
    #[serde(default)]
    bids: Vec<(i64, i64)>,
    #[serde(default)]
    asks: Vec<(i64, i64)>,
}

#[derive(Debug, Deserialize)]
struct TradeIn {
    p: i64,
    q: i64,
    side: String,
    #[serde(default)]
    vt: Option<i64>,
}

fn lv(v: Vec<(i64, i64)>) -> Vec<Level> {
    v.into_iter()
        .map(|(price, qty)| Level { price, qty })
        .collect()
}

/// An engine on the device. Frames come back as a JSON array of strings'
/// contents (an array of frame objects).
pub struct Session {
    engine: Engine,
    enc: Encoder,
    mask: VenueMask,
    kinds: Kinds,
    out: Vec<Output>,
    dxlink: Option<crate::dxlink::DxLinkReader>,
}

impl Session {
    /// `config_json` is an engine [`Config`].
    pub fn new(config_json: &str) -> Result<Session, String> {
        if config_json.len() > 64 * 1024 {
            return Err("config too large".into());
        }
        let v: Value = serde_json::from_str(config_json).map_err(|e| e.to_string())?;
        // Optional detector sensitivity: size thresholds scaled by this percent.
        let sensitivity = match v.get("sensitivity_pct") {
            None => None,
            Some(p) => Some(
                p.as_u64()
                    .filter(|p| (25..=400).contains(p))
                    .ok_or("sensitivity_pct must be a whole number from 25 to 400")?
                    as u32,
            ),
        };
        let mut cfg: Config = match v.get("preset").and_then(Value::as_str) {
            // `{"preset":"comex_gold","symbol":"GC"}` and friends: the
            // engine's own settings for a known source.
            Some(p) => {
                let sym = v
                    .get("symbol")
                    .and_then(Value::as_str)
                    .ok_or("a preset needs a symbol")?;
                if sym.is_empty() || sym.len() > 32 {
                    return Err("symbol must be 1 to 32 characters".into());
                }
                match p {
                    "comex_gold" => crate::engine::comex_gold(sym),
                    "cme" => crate::engine::cme(sym).ok_or("no order flow for this contract")?,
                    "broker_depth" => {
                        let d = v
                            .get("price_decimals")
                            .and_then(Value::as_u64)
                            .filter(|d| *d <= 8)
                            .ok_or("broker_depth needs price_decimals 0 to 8")?;
                        crate::engine::broker_depth(sym, d as u32)
                    }
                    "btc_three_venues" => crate::engine::btc_three_venues(sym),
                    _ => return Err("unknown preset".into()),
                }
            }
            None => serde_json::from_value(v).map_err(|e| e.to_string())?,
        };
        if cfg.heat_tick <= 0
            || cfg.dom_tick <= 0
            || cfg.footprint_tick <= 0
            || cfg.heat_ms <= 0
            || cfg.bar_ms <= 0
            || cfg.dom_ms <= 0
            || cfg.session_ms <= 0
            || cfg.status_ms <= 0
        {
            return Err("ticks and periods must be positive".into());
        }
        if cfg.heat_half_levels > 2_000 || cfg.dom_levels > 500 {
            return Err("too many levels".into());
        }
        if let Some(pct) = sensitivity {
            cfg.detect = cfg.detect.scaled(pct);
        }
        let enc = Encoder::new(&cfg);
        Ok(Session {
            engine: Engine::new(cfg),
            enc,
            mask: VenueMask::ALL,
            kinds: Kinds::ALL,
            out: Vec::new(),
            dxlink: None,
        })
    }

    pub fn meta(&self) -> String {
        self.enc.meta(self.engine.config())
    }

    pub fn set_view(&mut self, mask: u8, kinds: Kinds) {
        self.mask = VenueMask(mask);
        self.kinds = kinds;
    }

    /// Feed one message (JSON, see [`MsgIn`]); returns `{"ok":..,"frames":[..],"resync":[venue..]}`.
    pub fn push_json(&mut self, msg: &str) -> String {
        if msg.len() > MAX_INPUT_BYTES {
            return err("message too large");
        }
        let m: MsgIn = match serde_json::from_str(msg) {
            Ok(m) => m,
            Err(e) => return err(e),
        };
        let venue = VenueId(m.venue);
        let n = if let Some(s) = m.snapshot {
            Normalized::Book(BookMsg::Snapshot {
                seq: s.seq,
                bids: lv(s.bids),
                asks: lv(s.asks),
            })
        } else if let Some(d) = m.diff {
            Normalized::Book(BookMsg::Diff {
                first: d.first,
                last: d.last,
                checksum: d.checksum,
                bids: lv(d.bids),
                asks: lv(d.asks),
            })
        } else if let Some(t) = m.trade {
            let aggressor = match t.side.as_str() {
                "buy" => Aggressor::Buy,
                "sell" => Aggressor::Sell,
                _ => return err("trade side must be buy or sell"),
            };
            Normalized::Trade(Trade {
                venue,
                recv_ms: m.t,
                venue_ms: t.vt.unwrap_or(m.t),
                price: t.p,
                qty: t.q,
                aggressor,
            })
        } else if m.reset {
            Normalized::Book(BookMsg::Reset)
        } else {
            return err("message has no snapshot, diff, trade or reset");
        };
        let mut out = core::mem::take(&mut self.out);
        out.clear();
        self.engine.push(venue, n, m.t, &mut out);
        let r = self.frames(&out, m.t);
        self.out = out;
        r
    }

    /// One dxLink text message received at `now_ms`, read on the device
    /// (venue 0). Returns the usual frames plus `"notice"`: "authorized",
    /// "unauthorized", an error text, or null. `reset` (a new connection)
    /// voids the book until the server sends it again.
    pub fn push_dxlink(&mut self, text: &str, now_ms: i64, reset: bool) -> String {
        if text.len() > MAX_INPUT_BYTES {
            return err("message too large");
        }
        let pd = self.engine.config().price_decimals;
        let reader = self
            .dxlink
            .get_or_insert_with(|| crate::dxlink::DxLinkReader::new(VenueId(0), pd));
        let mut msgs = Vec::new();
        let notice = if reset {
            msgs.push(reader.reset());
            None
        } else {
            match reader.read(text, now_ms, &mut msgs) {
                Ok(n) => n,
                Err(e) => return err(e),
            }
        };
        let mut out = core::mem::take(&mut self.out);
        out.clear();
        for m in msgs {
            self.engine.push(VenueId(0), m, now_ms, &mut out);
        }
        let mut r = self.frames(&out, now_ms);
        self.out = out;
        let n = match notice {
            Some(crate::dxlink::Notice::Authorized) => json!("authorized"),
            Some(crate::dxlink::Notice::Unauthorized) => json!("unauthorized"),
            Some(crate::dxlink::Notice::Error(e)) => json!(e),
            None => Value::Null,
        };
        r.pop();
        r.push_str(",\"notice\":");
        r.push_str(&n.to_string());
        r.push('}');
        r
    }

    /// Close whatever is due at `now_ms`.
    pub fn advance(&mut self, now_ms: i64) -> String {
        let mut out = core::mem::take(&mut self.out);
        out.clear();
        self.engine.advance(now_ms, &mut out);
        let r = self.frames(&out, now_ms);
        self.out = out;
        r
    }

    fn frames(&self, out: &[Output], now_ms: i64) -> String {
        let mut s = String::from("{\"ok\":true,\"frames\":[");
        let mut first = true;
        let mut resync = Vec::new();
        for o in out {
            if let Output::Resync(v, _) = o {
                resync.push(v.0);
                continue;
            }
            if !self.kinds.wants(o) {
                continue;
            }
            if let Some(f) = self.enc.encode(o, self.mask, now_ms) {
                if !first {
                    s.push(',');
                }
                first = false;
                s.push_str(&f);
            }
        }
        s.push_str("],\"resync\":");
        s.push_str(&serde_json::to_string(&resync).unwrap_or_else(|_| "[]".into()));
        s.push('}');
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footprint_op_reports_unfinished_and_exhaustion() {
        // Row volumes going up: 2, 6, 4, 1. Thins into the high; one-sided at both ends.
        let bars = r#"[{"t":0,"d":60000,"tick":100,"o":100,"h":400,"l":100,"c":400,"cvd":0,"n":4,"r":[[100,0,2],[200,3,3],[300,2,2],[400,1,0]]}]"#;
        let f: Value = serde_json::from_str(&evaluate_json(&format!(
            r#"{{"op":"footprint","bars":{bars}}}"#
        )))
        .unwrap();
        assert_eq!(f["ok"], true);
        let b = &f["bars"][0];
        assert_eq!(b["unfinished_high"], false, "only buyers at the high");
        assert_eq!(b["unfinished_low"], false, "only sellers at the low");
        assert_eq!(b["exhaustion_high"], true, "6 > 4 > 1 into the high");
        assert_eq!(b["exhaustion_low"], false);
    }

    #[test]
    fn footprint_profile_and_merge_from_bar_frames() {
        let bars = r#"[{"t":0,"d":60000,"tick":100,"o":100,"h":300,"l":100,"c":300,"cvd":5,"n":3,"r":[[100,1,10],[200,40,9],[300,50,0]]},
                       {"t":60000,"d":60000,"tick":100,"o":300,"h":300,"l":200,"c":200,"cvd":2,"n":2,"r":[[200,1,3],[300,0,1]]}]"#;
        let f: Value = serde_json::from_str(&evaluate_json(&format!(
            r#"{{"op":"footprint","bars":{bars},"stack":3}}"#
        )))
        .unwrap();
        assert_eq!(f["ok"], true);
        assert_eq!(f["bars"][0]["cells"][1], json!([200, 40, 9, 1]));
        assert_eq!(
            f["bars"][0]["stacks"][0],
            json!({"side": 1, "low": 100, "high": 300, "levels": 3})
        );
        let p: Value = serde_json::from_str(&evaluate_json(&format!(
            r#"{{"op":"profile","bars":{bars},"tick":100}}"#
        )))
        .unwrap();
        assert_eq!(p["poc"], 200);
        assert_eq!(p["total"], 115);
        assert_eq!(p["developing_poc"], json!([300, 200]));
        let m: Value = serde_json::from_str(&evaluate_json(&format!(
            r#"{{"op":"merge","bars":{bars},"dur_ms":120000,"tick":200}}"#
        )))
        .unwrap();
        assert_eq!(m["bars"].as_array().unwrap().len(), 1);
        assert_eq!(m["bars"][0]["r"], json!([[0, 1, 10], [200, 91, 13]]));
        assert_eq!(m["bars"][0]["cvd"], 2);
        assert_eq!(
            serde_json::from_str::<Value>(&evaluate_json("{}")).unwrap()["ok"],
            false
        );
    }

    #[test]
    fn divergence_op_finds_a_bear_divergence() {
        let bar = |h: i64, l: i64, buy: i64, sell: i64| {
            format!(
                r#"{{"t":0,"d":60000,"tick":1,"o":{l},"h":{h},"l":{l},"c":{h},"cvd":0,"n":1,"r":[[{l},{buy},{sell}]]}}"#
            )
        };
        let bars = [
            bar(10, 5, 0, 0),
            bar(12, 7, 60, 10),
            bar(10, 5, 0, 0),
            bar(11, 6, 0, 0),
            bar(15, 10, 30, 10),
            bar(11, 6, 0, 0),
            bar(10, 5, 0, 0),
        ]
        .join(",");
        let r: Value = serde_json::from_str(&evaluate_json(&format!(
            r#"{{"op":"divergence","pivot":1,"bars":[{bars}]}}"#
        )))
        .unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(
            r["divergences"],
            json!([{"index": 4, "kind": "bear", "price": 15, "delta": 20, "against": "delta"}])
        );
        let d: Value = serde_json::from_str(&evaluate_json(&format!(
            r#"{{"op":"divergence","bars":[{bars}]}}"#
        )))
        .unwrap();
        assert_eq!(
            d["divergences"],
            json!([]),
            "default pivot 3 needs more bars"
        );
        let bad: Value =
            serde_json::from_str(&evaluate_json(r#"{"op":"divergence","pivot":0,"bars":[]}"#))
                .unwrap();
        assert_eq!(bad["ok"], false);
    }

    #[test]
    fn levels_op_returns_prior_sessions_with_naked_flags() {
        let bar = |t: i64, l: i64, h: i64, p: i64, q: i64| {
            format!(
                r#"{{"t":{t},"d":60000,"tick":1,"o":{l},"h":{h},"l":{l},"c":{h},"cvd":0,"n":1,"r":[[{p},{q},0]]}}"#
            )
        };
        let bars = [
            bar(0, 5, 5, 5, 10),
            bar(86_400_000, 8, 8, 8, 3),
            bar(172_800_000, 1, 2, 2, 1),
        ]
        .join(",");
        let r: Value = serde_json::from_str(&evaluate_json(&format!(
            r#"{{"op":"levels","bars":[{bars}]}}"#
        )))
        .unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(
            r["levels"],
            json!([
            {"day_start": 0, "poc": 5, "vah": 5, "val": 5, "naked": true},
            {"day_start": 86_400_000i64, "poc": 8, "vah": 8, "val": 8, "naked": true}])
        );
        let bad: Value = serde_json::from_str(&evaluate_json(
            r#"{"op":"levels","session_ms":0,"bars":[]}"#,
        ))
        .unwrap();
        assert_eq!(bad["ok"], false);
        let e: Value =
            serde_json::from_str(&evaluate_json(r#"{"op":"levels","bars":[]}"#)).unwrap();
        assert_eq!(e["levels"], json!([]));
    }

    /// Synthetic gold futures (no recorded CME data is used): a hidden seller
    /// at 2650.0 keeps refilling 5 contracts while buyers take 60.
    #[test]
    fn comex_gold_preset_on_the_device_finds_an_iceberg() {
        let mut s = Session::new(r#"{"preset":"comex_gold","symbol":"GCZ6"}"#).unwrap();
        let meta: Value = serde_json::from_str(&s.meta()).unwrap();
        assert_eq!(meta["source"], "COMEX gold futures order flow");
        assert_eq!(meta["venues"][0]["label"], "COMEX");
        assert_eq!(
            (meta["pd"].as_i64(), meta["qd"].as_i64()),
            (Some(1), Some(0))
        );
        let t0 = 1_800_000_000_000i64;
        s.push_json(&format!(r#"{{"venue":0,"t":{t0},"snapshot":{{"bids":[[26499,40],[26498,30]],"asks":[[26500,5],[26501,30]]}}}}"#));
        let mut marks = Vec::new();
        for i in 0..12 {
            let t = t0 + 100 + i * 200;
            for msg in [
                format!(r#"{{"venue":0,"t":{t},"trade":{{"p":26500,"q":5,"side":"buy"}}}}"#),
                format!(
                    r#"{{"venue":0,"t":{},"diff":{{"asks":[[26500,0]]}}}}"#,
                    t + 1
                ),
                format!(
                    r#"{{"venue":0,"t":{},"diff":{{"asks":[[26500,5]]}}}}"#,
                    t + 50
                ),
            ] {
                let r: Value = serde_json::from_str(&s.push_json(&msg)).unwrap();
                assert_eq!(r["ok"], true, "{r}");
                for f in r["frames"].as_array().unwrap() {
                    if f["k"] == "mark" {
                        marks.push(f.clone());
                    }
                }
            }
        }
        let ice: Vec<&Value> = marks.iter().filter(|m| m["what"] == "iceberg").collect();
        assert_eq!(ice.len(), 1, "{marks:?}");
        assert_eq!(
            (ice[0]["p"].as_i64(), ice[0]["r"].as_str()),
            (Some(26500), Some("ask"))
        );
        assert!(
            Session::new(r#"{"preset":"broker_depth","symbol":"XAUUSD"}"#).is_err(),
            "needs price digits"
        );
        let b = Session::new(r#"{"preset":"broker_depth","symbol":"XAUUSD","price_decimals":2}"#)
            .unwrap();
        assert!(b.meta().contains("this broker's own liquidity"));
    }

    #[test]
    fn cme_preset_is_golds_on_the_markets_own_tick() {
        assert_eq!(
            crate::engine::cme("GCZ6").unwrap(),
            crate::engine::comex_gold("GCZ6")
        );
        assert_eq!(
            crate::engine::cme("MGCZ6").unwrap(),
            crate::engine::comex_gold("MGCZ6")
        );
        let es = crate::engine::cme("ESZ6").unwrap();
        assert_eq!(
            (
                es.price_decimals,
                es.dom_tick,
                es.imbalance_band,
                es.detect.absorption_max_move
            ),
            (2, 25, 1250, 125)
        );
        let meta = |c: &str| {
            serde_json::from_str::<Value>(
                &Session::new(&format!(r#"{{"preset":"cme","symbol":"{c}"}}"#))
                    .unwrap()
                    .meta(),
            )
            .unwrap()
        };
        assert_eq!(
            meta("CLF7")["source"],
            "NYMEX US crude oil futures order flow"
        );
        assert_eq!(
            (&meta("6EZ6")["pd"], &meta("YMZ6")["venues"][0]["label"]),
            (&json!(5), &json!("CBOT"))
        );
        assert!(Session::new(r#"{"preset":"cme","symbol":"6JZ6"}"#).is_err());
    }

    #[test]
    fn sensitivity_pct_scales_detector_sizes_and_is_validated() {
        let base = crate::engine::comex_gold("GCZ6").detect;
        let eng = |extra: &str| {
            Session::new(&format!(
                r#"{{"preset":"comex_gold","symbol":"GCZ6"{extra}}}"#
            ))
            .unwrap()
            .engine
            .config()
            .detect
        };
        assert_eq!(eng(""), base);
        assert_eq!(eng(r#","sensitivity_pct":100"#), base);
        let half = eng(r#","sensitivity_pct":50"#);
        assert_eq!(half, base.scaled(50));
        assert_eq!(half.large_lot_qty, ((base.large_lot_qty + 1) / 2).max(1));
        assert!(half.large_lot_qty < base.large_lot_qty);
        for bad in ["0", "500", "24", "401", "-5", "1.5", "\"50\""] {
            let r = Session::new(&format!(
                r#"{{"preset":"comex_gold","symbol":"GCZ6","sensitivity_pct":{bad}}}"#
            ));
            assert!(r.is_err(), "{bad} must be refused");
        }
    }

    #[test]
    fn dxlink_text_drives_the_device_engine() {
        let mut s = Session::new(r#"{"preset":"comex_gold","symbol":"GCZ6"}"#).unwrap();
        let t0 = 1_800_000_000_000i64;
        let r: Value = serde_json::from_str(&s.push_dxlink(
            r#"{"type":"AUTH_STATE","channel":0,"state":"AUTHORIZED"}"#,
            t0,
            false,
        ))
        .unwrap();
        assert_eq!(r["notice"], "authorized");
        let book = json!({"type": "FEED_DATA", "channel": 1, "data": [
            {"eventType": "Order", "index": 1, "price": 2650.0, "size": 7, "orderSide": "BUY", "eventFlags": crate::dxlink::SNAPSHOT_BEGIN},
            {"eventType": "Order", "index": 2, "price": 2650.1, "size": 4, "orderSide": "SELL", "eventFlags": crate::dxlink::SNAPSHOT_END},
            {"eventType": "TimeAndSale", "price": 2650.1, "size": 3, "aggressorSide": "BUY", "type": "NEW"}]});
        let r: Value =
            serde_json::from_str(&s.push_dxlink(&book.to_string(), t0 + 10, false)).unwrap();
        assert_eq!(
            (r["ok"].as_bool(), r["notice"].is_null()),
            (Some(true), true),
            "{r}"
        );
        let r: Value = serde_json::from_str(&s.advance(t0 + 1_000)).unwrap();
        let heat = r["frames"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["k"] == "heat")
            .unwrap()
            .clone();
        assert_eq!(
            (heat["bb"].as_i64(), heat["ba"].as_i64()),
            (Some(26500), Some(26501))
        );
        let trades = r["frames"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["k"] == "trades")
            .unwrap()
            .clone();
        assert_eq!(trades["r"], json!([[26501, 3, 0]]));
        let r: Value = serde_json::from_str(&s.push_dxlink("", t0 + 1_100, true)).unwrap();
        assert_eq!(r["ok"], true);
        let r: Value = serde_json::from_str(&s.advance(t0 + 2_000)).unwrap();
        let heat = r["frames"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["k"] == "heat")
            .unwrap()
            .clone();
        assert_eq!(heat["q"], json!([]), "a reset book is not drawn");
    }

    #[test]
    fn device_session_turns_messages_into_frames() {
        let cfg = Config::btc(
            "GC",
            alloc::vec![crate::engine::VenueConfig {
                id: VenueId(0),
                book: crate::book::BookSpec {
                    rule: crate::book::SyncRule::FeedSequence,
                    depth: None,
                    price_decimals: 2,
                    qty_decimals: 8
                },
                follow_basis: false,
                label: None
            }],
            None,
        );
        let mut s = Session::new(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert!(s.meta().contains("\"label\":\"Exchange 1\""));
        let r: Value = serde_json::from_str(&s.push_json(r#"{"venue":0,"t":1000,"snapshot":{"bids":[[10000,100000000]],"asks":[[10100,200000000]]}}"#)).unwrap();
        assert_eq!(r["ok"], true);
        let r: Value = serde_json::from_str(
            &s.push_json(r#"{"venue":0,"t":1500,"trade":{"p":10100,"q":50000000,"side":"buy"}}"#),
        )
        .unwrap();
        assert_eq!(r["ok"], true);
        let r: Value = serde_json::from_str(&s.advance(2000)).unwrap();
        let kinds: Vec<&str> = r["frames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["k"].as_str().unwrap())
            .collect();
        assert!(
            kinds.contains(&"heat") && kinds.contains(&"trades") && kinds.contains(&"bar"),
            "{kinds:?}"
        );
        let heat = r["frames"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["k"] == "heat")
            .unwrap();
        assert_eq!(heat["bb"], 10000);
        let bad: Value = serde_json::from_str(&s.push_json(r#"{"venue":0,"t":1}"#)).unwrap();
        assert_eq!(bad["ok"], false);
    }
}
