//! Wire frames, version 1: compact JSON, one object per frame.
//!
//! Every frame is `{"type":"orderflow","v":1,"sym":"BTCUSD","k":<kind>,...}`.
//! Prices are integers in the instrument's price unit (divide by
//! `10^pd` from the `meta` frame); sizes are integers in lots (one lot is
//! `lot / 10^qd` of a coin). A frame is for one choice of venues: the encoder
//! sums the venues in the mask, so a client never sees per-venue internals
//! unless it asks for a single venue.
//!
//! Kinds (fields beyond the common ones):
//! - `meta`: `source` (plain words for what the data is), `pd`, `qd`, `lot`, `venues` [{`id`,`label`}], `heat_ms`, `bar_ms`.
//! - `heat`: `t` bucket start ms, `d` length ms, `tick`, `p0` price of `q[0]`,
//!   `q` lots per cell upwards, `bb`/`ba` best bid/ask (0 = none),
//!   `bd`/`ad` lots near the mid, `lo`/`hi` colour scale in lots.
//! - `trades`: `t`, `d`, `tick`, `r` [[price, buy lots, sell lots], ...].
//! - `bar`: `t`, `d`, `tick`, `o` `h` `l` `c` (null when no trade), `b` `s`
//!   lots, `cvd` session delta in lots at the close, `n` trades, `f` 1 when
//!   final, `r` [[price, buy, sell], ...] ascending.
//! - `dom`: `t`, `tick`, `bb`, `ba`, `r` [[price, bid, ask, session buy,
//!   session sell, recent buy, recent sell], ...] descending price.
//! - `tape`: `p` [[start ms, venue, side 1 buy / -1 sell, vwap, lots, fills,
//!   levels, low, high], ...].
//! - `mark`: `what` (large_lot, sweep, stop_run, iceberg, absorption,
//!   pulled, wall), `t`, `x` venue or -1 for merged, `p`, `q` lots, `a` aggressor
//!   1 / -1 / 0, `r` resting side "bid" / "ask" / null, `lo`, `hi`, `n`.
//! - `status`: `venues` [{`id`, `state` live/empty/syncing/stale, `gaps`, `basis`, `age`}], and once trades have flowed `pace` slow/normal/fast with `tps_s`, `tps_l` (trades per second, short and long window).
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

use crate::book::BookState;
use crate::detect::Mark;
use crate::engine::{Config, Output};
use crate::tape::Pace;
use crate::types::{Aggressor, MAX_VENUES, Side, VenueMask};

pub const VERSION: u32 = 1;

/// Size units to lots: any non-zero size is at least one lot.
pub fn lots(qty: i64, lot: i64) -> i64 {
    if qty == 0 {
        return 0;
    }
    let l = lot.max(1);
    let a = qty.abs();
    let n = (a / l + i64::from(a % l * 2 >= l)).max(1);
    if qty < 0 { -n } else { n }
}

pub struct Encoder {
    pub symbol: String,
    pub lot: i64,
}

impl Encoder {
    pub fn new(cfg: &Config) -> Self {
        Encoder {
            symbol: cfg.symbol.clone(),
            lot: cfg.lot,
        }
    }

    fn head(&self, kind: &str) -> String {
        let mut s = String::with_capacity(256);
        let _ = write!(
            s,
            "{{\"type\":\"orderflow\",\"v\":{VERSION},\"sym\":{},\"k\":\"{kind}\"",
            json_str(&self.symbol)
        );
        s
    }

    /// The `meta` frame. Labels are neutral ("Exchange 1"), never a venue name.
    pub fn meta(&self, cfg: &Config) -> String {
        let mut s = self.head("meta");
        let _ = write!(s, ",\"source\":{}", json_str(&cfg.source));
        let _ = write!(
            s,
            ",\"pd\":{},\"qd\":{},\"lot\":{},\"heat_ms\":{},\"bar_ms\":{},\"venues\":[",
            cfg.price_decimals, cfg.qty_decimals, cfg.lot, cfg.heat_ms, cfg.bar_ms
        );
        for (i, v) in cfg.venues.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let label = v
                .label
                .clone()
                .unwrap_or_else(|| alloc::format!("Exchange {}", v.id.0 + 1));
            let _ = write!(s, "{{\"id\":{},\"label\":{}}}", v.id.0, json_str(&label));
        }
        s.push_str("]}");
        s
    }

    /// One output as a frame for the venues in `mask`; `None` when there is
    /// nothing for those venues (or the output is for the host only).
    pub fn encode(&self, o: &Output, mask: VenueMask, now_ms: i64) -> Option<String> {
        let l = self.lot;
        match o {
            Output::Heat(c) => {
                let n = c.cells.iter().map(|v| v.len()).max().unwrap_or(0);
                let sum = |i: usize| -> u64 {
                    (0..MAX_VENUES)
                        .filter(|&v| mask.has(v))
                        .map(|v| c.cells[v].get(i).copied().unwrap_or(0) as u64)
                        .sum()
                };
                // Trim empty cells at both ends; p0 moves with the start.
                let first = (0..n).find(|&i| sum(i) > 0);
                let mut s = self.head("heat");
                let bb = (0..MAX_VENUES)
                    .filter(|&v| mask.has(v) && c.best_bid[v] != 0)
                    .map(|v| c.best_bid[v])
                    .max()
                    .unwrap_or(0);
                let ba = (0..MAX_VENUES)
                    .filter(|&v| mask.has(v) && c.best_ask[v] != 0)
                    .map(|v| c.best_ask[v])
                    .min()
                    .unwrap_or(0);
                let sc = c.scales[mask.0 as usize & ((1 << MAX_VENUES) - 1)];
                let (start, end) = match first {
                    Some(f) => (f, (0..n).rev().find(|&i| sum(i) > 0).unwrap() + 1),
                    None => (0, 0),
                };
                let _ = write!(
                    s,
                    ",\"t\":{},\"d\":{},\"tick\":{},\"p0\":{},\"bb\":{bb},\"ba\":{ba},\"bd\":{},\"ad\":{},\"lo\":{},\"hi\":{},\"q\":[",
                    c.t_ms,
                    c.dur_ms,
                    c.tick,
                    c.p0 + start as i64 * c.tick,
                    mask.sum(&c.bid_depth),
                    mask.sum(&c.ask_depth),
                    sc.lo,
                    sc.hi
                );
                for i in start..end {
                    if i > start {
                        s.push(',');
                    }
                    let _ = write!(s, "{}", sum(i));
                }
                s.push_str("]}");
                Some(s)
            }
            Output::Trades(t) => {
                let mut s = self.head("trades");
                let _ = write!(
                    s,
                    ",\"t\":{},\"d\":{},\"tick\":{},\"r\":[",
                    t.t_ms, t.dur_ms, t.tick
                );
                let mut any = false;
                for (p, b, sl) in &t.rows {
                    let (b, sl) = (mask.sum(b), mask.sum(sl));
                    if b == 0 && sl == 0 {
                        continue;
                    }
                    if any {
                        s.push(',');
                    }
                    any = true;
                    let _ = write!(s, "[{p},{},{}]", lots(b, l), lots(sl, l));
                }
                s.push_str("]}");
                any.then_some(s)
            }
            Output::Bar(b, fin) => {
                let v = b.view(mask);
                let mut s = self.head("bar");
                let opt = |x: Option<i64>| -> String {
                    x.map(|x| alloc::format!("{x}"))
                        .unwrap_or_else(|| "null".into())
                };
                let _ = write!(
                    s,
                    ",\"t\":{},\"d\":{},\"tick\":{},\"o\":{},\"h\":{},\"l\":{},\"c\":{},\"b\":{},\"s\":{},\"cvd\":{},\"n\":{},\"f\":{},\"r\":[",
                    v.start_ms,
                    v.dur_ms,
                    v.tick,
                    opt(v.open),
                    opt(v.high),
                    opt(v.low),
                    opt(v.close),
                    lots(v.buy, l),
                    lots(v.sell, l),
                    lots(v.cvd, l),
                    v.trades,
                    u8::from(*fin)
                );
                for (i, c) in v.levels.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    let _ = write!(s, "[{},{},{}]", c.price, lots(c.buy, l), lots(c.sell, l));
                }
                s.push_str("]}");
                Some(s)
            }
            Output::Dom(d) => {
                let v = d.view(mask);
                let mut s = self.head("dom");
                let _ = write!(
                    s,
                    ",\"t\":{},\"tick\":{},\"bb\":{},\"ba\":{},\"r\":[",
                    v.at_ms,
                    v.tick,
                    v.best_bid.unwrap_or(0),
                    v.best_ask.unwrap_or(0)
                );
                for (i, r) in v.rows.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    let _ = write!(
                        s,
                        "[{},{},{},{},{},{},{}]",
                        r.price,
                        lots(r.bid, l),
                        lots(r.ask, l),
                        lots(r.session_buy, l),
                        lots(r.session_sell, l),
                        lots(r.recent_buy, l),
                        lots(r.recent_sell, l)
                    );
                }
                s.push_str("]}");
                Some(s)
            }
            Output::Prints(ps) => {
                let mut s = self.head("tape");
                s.push_str(",\"p\":[");
                let mut any = false;
                for p in ps.iter().filter(|p| mask.has(p.venue.index())) {
                    if any {
                        s.push(',');
                    }
                    any = true;
                    let _ = write!(
                        s,
                        "[{},{},{},{},{},{},{},{},{}]",
                        p.start_ms,
                        p.venue.0,
                        p.aggressor.sign(),
                        p.vwap,
                        lots(p.qty, l),
                        p.fills,
                        p.levels,
                        p.low,
                        p.high
                    );
                }
                s.push_str("]}");
                any.then_some(s)
            }
            Output::Mark(m) => {
                if m.venue.is_some_and(|v| !mask.has(v.index())) {
                    return None;
                }
                Some(self.mark(m))
            }
            Output::Status(vs, pace) => {
                let mut s = self.head("status");
                s.push_str(",\"venues\":[");
                let mut any = false;
                for v in vs.iter().filter(|v| mask.has(v.id.index())) {
                    if any {
                        s.push(',');
                    }
                    any = true;
                    let state = match v.state {
                        BookState::Live => "live",
                        BookState::Empty => "empty",
                        BookState::Stale => "stale",
                        BookState::Syncing => "syncing",
                    };
                    let age = if v.last_ms == 0 {
                        -1
                    } else {
                        now_ms - v.last_ms
                    };
                    let _ = write!(
                        s,
                        "{{\"id\":{},\"state\":\"{state}\",\"gaps\":{},\"basis\":{},\"age\":{age}}}",
                        v.id.0, v.gaps, v.basis
                    );
                }
                s.push(']');
                if let Some(p) = pace {
                    let w = match p.pace {
                        Pace::Slow => "slow",
                        Pace::Normal => "normal",
                        Pace::Fast => "fast",
                    };
                    let _ = write!(
                        s,
                        ",\"pace\":\"{w}\",\"tps_s\":{:.2},\"tps_l\":{:.2}",
                        p.short_mtps as f64 / 1000.0,
                        p.long_mtps as f64 / 1000.0
                    );
                }
                s.push('}');
                Some(s)
            }
            Output::Resync(..) => None,
        }
    }

    pub fn mark(&self, m: &Mark) -> String {
        let mut s = self.head("mark");
        let a = match m.aggressor {
            Some(Aggressor::Buy) => 1,
            Some(Aggressor::Sell) => -1,
            None => 0,
        };
        let r = match m.resting {
            Some(Side::Bid) => "\"bid\"",
            Some(Side::Ask) => "\"ask\"",
            None => "null",
        };
        let _ = write!(
            s,
            ",\"what\":\"{}\",\"t\":{},\"x\":{},\"p\":{},\"q\":{},\"a\":{a},\"r\":{r},\"lo\":{},\"hi\":{},\"n\":{}}}",
            m.kind.code(),
            m.at_ms,
            m.venue.map(|v| v.0 as i32).unwrap_or(-1),
            m.price,
            lots(m.qty, self.lot),
            m.low,
            m.high,
            m.levels
        );
        s
    }
}

/// A JSON string literal.
pub fn json_str(v: &str) -> String {
    let mut s = String::with_capacity(v.len() + 2);
    s.push('"');
    for c in v.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(s, "\\u{:04x}", c as u32);
            }
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

/// Which kinds a subscriber wants, as bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kinds(pub u8);

impl Kinds {
    pub const HEAT: u8 = 1;
    pub const TRADES: u8 = 2;
    pub const BAR: u8 = 4;
    pub const DOM: u8 = 8;
    pub const TAPE: u8 = 16;
    pub const MARK: u8 = 32;
    pub const STATUS: u8 = 64;
    pub const ALL: Kinds = Kinds(127);

    pub fn of(o: &Output) -> u8 {
        match o {
            Output::Heat(_) => Self::HEAT,
            Output::Trades(_) => Self::TRADES,
            Output::Bar(..) => Self::BAR,
            Output::Dom(_) => Self::DOM,
            Output::Prints(_) => Self::TAPE,
            Output::Mark(_) => Self::MARK,
            Output::Status(..) => Self::STATUS,
            Output::Resync(..) => 0,
        }
    }
    pub fn wants(self, o: &Output) -> bool {
        self.0 & Self::of(o) != 0
    }

    pub fn parse<'a>(names: impl IntoIterator<Item = &'a str>) -> Kinds {
        let mut k = 0;
        for n in names {
            k |= match n {
                "heat" => Self::HEAT,
                "trades" => Self::TRADES,
                "bar" => Self::BAR,
                "dom" => Self::DOM,
                "tape" => Self::TAPE,
                "mark" => Self::MARK,
                "status" => Self::STATUS,
                _ => 0,
            };
        }
        Kinds(k)
    }
}

/// Kind names, for tests and docs.
pub fn kind_names(k: Kinds) -> Vec<&'static str> {
    let all = [
        ("heat", Kinds::HEAT),
        ("trades", Kinds::TRADES),
        ("bar", Kinds::BAR),
        ("dom", Kinds::DOM),
        ("tape", Kinds::TAPE),
        ("mark", Kinds::MARK),
        ("status", Kinds::STATUS),
    ];
    all.iter()
        .filter(|(_, b)| k.0 & b != 0)
        .map(|(n, _)| *n)
        .collect()
}
