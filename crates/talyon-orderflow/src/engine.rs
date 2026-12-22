//! The engine: venue books and trades in, aggregates out.
//!
//! Feed it with [`Engine::push`] (one normalised message, stamped with the
//! host's receive time) and [`Engine::advance`] (a timer, so columns close
//! when the market is quiet). Each call appends [`Output`]s in a fixed order;
//! the same calls always give the same outputs.
//!
//! Time buckets are aligned to multiples of their length from the Unix epoch.
//! A heat column is the book as it stood when its bucket closed (the first
//! call at or after the boundary, before that call's message is applied).
//!
//! A venue quoted in another currency (BTC against USDT, say) can follow a
//! reference venue: its prices are shifted by a slowly averaged gap between
//! its mid and the reference mid before they are merged, so the same price
//! means the same thing on every venue. The gap is reported in the status.
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::book::{Applied, BookSpec, BookState, Gap, VenueBook};
use crate::detect::{
    AbsorptionDetector, DetectConfig, LevelDetector, Mark, PrintDetector, WallDetector,
    neighbour_stats, neighbourhood,
};
use crate::dom::{Dom, DomRow, TradedAtPrice};
use crate::fixed::{ceil_to, floor_to};
use crate::footprint::Bar;
use crate::scale::{Scale, ScaleConfig, ScaleTracker};
use crate::tape::{Joiner, Pace, Print, SpeedGauge};
use crate::types::{
    BookMsg, Level, MAX_VENUES, Normalized, PerVenue, Side, Trade, VenueId, VenueMask,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VenueConfig {
    pub id: VenueId,
    pub book: BookSpec,
    /// Follow the reference venue's price (another quote currency).
    pub follow_basis: bool,
    /// What users call this venue ("COMEX", "Your broker"); "Exchange N" when unset.
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub symbol: String,
    /// What users are told the data is ("Exchange data", "COMEX gold
    /// futures order flow", "Broker depth: this broker's own liquidity, not
    /// the whole market"). Never a vendor's name.
    #[serde(default)]
    pub source: String,
    pub price_decimals: u32,
    pub qty_decimals: u32,
    /// Size units in one frame lot (frames carry sizes in lots).
    pub lot: i64,
    pub venues: Vec<VenueConfig>,
    /// The venue others follow when `follow_basis` is set.
    pub basis_ref: Option<VenueId>,
    pub heat_ms: i64,
    pub heat_tick: i64,
    /// Cells each side of the mid in a heat column.
    pub heat_half_levels: usize,
    pub bar_ms: i64,
    pub footprint_tick: i64,
    pub dom_ms: i64,
    pub dom_tick: i64,
    /// Ladder rows each side of the touch.
    pub dom_levels: usize,
    /// "Recent" volume on the ladder covers this long.
    pub recent_ms: i64,
    /// Bid and ask depth within this distance of the mid (price units).
    pub imbalance_band: i64,
    pub tape_gap_ms: i64,
    pub session_ms: i64,
    /// Session boundaries fall at this many ms past each `session_ms` period.
    #[serde(default)]
    pub session_offset_ms: i64,
    pub status_ms: i64,
    pub scale: ScaleConfig,
    pub detect: DetectConfig,
}

impl Config {
    /// BTC: cents and satoshi; venues 0..n with the given book specs.
    pub fn btc(symbol: &str, venues: Vec<VenueConfig>, basis_ref: Option<VenueId>) -> Self {
        Config {
            symbol: symbol.into(),
            source: "Exchange data".into(),
            price_decimals: 2,
            qty_decimals: 8,
            lot: 10_000,
            venues,
            basis_ref,
            heat_ms: 1_000,
            heat_tick: 100,
            heat_half_levels: 300,
            bar_ms: 60_000,
            footprint_tick: 100,
            dom_ms: 500,
            dom_tick: 100,
            dom_levels: 40,
            recent_ms: 60_000,
            imbalance_band: 5_000,
            tape_gap_ms: 20,
            session_ms: 86_400_000,
            session_offset_ms: 0,
            status_ms: 5_000,
            scale: ScaleConfig::default(),
            detect: DetectConfig::for_btc(),
        }
    }
}

/// The three public BTC feeds the hub merges: venue 0 is sequenced and quoted
/// in USD (the reference), venue 1 carries a checksum (100 levels, prices to
/// 0.1), venue 2 uses update ids and is quoted in USDT, so it follows venue 0.
pub fn btc_three_venues(symbol: &str) -> Config {
    use crate::book::SyncRule;
    let spec = |rule, depth| BookSpec {
        rule,
        depth,
        price_decimals: 2,
        qty_decimals: 8,
    };
    Config::btc(
        symbol,
        vec![
            VenueConfig {
                id: VenueId(0),
                book: spec(SyncRule::FeedSequence, None),
                follow_basis: false,
                label: None,
            },
            VenueConfig {
                id: VenueId(1),
                book: spec(
                    SyncRule::Checksum {
                        levels: 10,
                        price_decimals: 1,
                        qty_decimals: 8,
                    },
                    Some(100),
                ),
                follow_basis: false,
                label: None,
            },
            VenueConfig {
                id: VenueId(2),
                book: spec(SyncRule::UpdateIds, None),
                follow_basis: true,
                label: None,
            },
        ],
        Some(VenueId(0)),
    )
}

/// The COMEX (CME Globex) session opens at 18:00 New York: 23:00 UTC in
/// winter. This is a fixed UTC offset: daylight saving (22:00 UTC in summer)
/// and exchange holidays are not handled yet.
pub const COMEX_OPEN_OFFSET_MS: i64 = 23 * 3_600_000;

/// Which session `t_ms` falls in: sessions are `[offset + n * session_ms,
/// offset + (n + 1) * session_ms)`.
pub fn session_index(t_ms: i64, session_ms: i64, offset_ms: i64) -> i64 {
    (t_ms - offset_ms).div_euclid(session_ms)
}

/// COMEX gold futures (GC, 100 oz; MGC, 10 oz): one venue, prices to $0.10
/// (one decimal), sizes in whole contracts. The connector sends a snapshot,
/// then diffs, and a reset when its connection drops.
pub fn comex_gold(symbol: &str) -> Config {
    let book = BookSpec {
        rule: crate::book::SyncRule::FeedSequence,
        depth: None,
        price_decimals: 1,
        qty_decimals: 0,
    };
    let micro = symbol.starts_with("MGC");
    let n = |gc: i64, mgc: i64| if micro { mgc } else { gc };
    Config {
        symbol: symbol.into(),
        source: "COMEX gold futures order flow".into(),
        price_decimals: 1,
        qty_decimals: 0,
        lot: 1,
        venues: vec![VenueConfig {
            id: VenueId(0),
            book,
            follow_basis: false,
            label: Some("COMEX".into()),
        }],
        basis_ref: None,
        heat_ms: 1_000,
        heat_tick: 1,
        heat_half_levels: 300,
        bar_ms: 60_000,
        footprint_tick: 1,
        dom_ms: 250,
        dom_tick: 1,
        dom_levels: 40,
        recent_ms: 60_000,
        imbalance_band: 50,
        tape_gap_ms: 20,
        session_ms: 86_400_000,
        session_offset_ms: COMEX_OPEN_OFFSET_MS,
        status_ms: 5_000,
        scale: ScaleConfig::default(),
        detect: DetectConfig {
            large_lot_qty: n(25, 100),
            sweep_min_levels: 3,
            sweep_min_qty: n(10, 40),
            stop_run_lookback_ms: 15 * 60_000,
            iceberg_min_refills: 3,
            iceberg_traded_pct: 200,
            iceberg_min_qty: n(20, 80),
            iceberg_refill_ms: 2_000,
            iceberg_idle_ms: 30_000,
            absorption_window_ms: 5_000,
            absorption_min_qty: n(150, 600),
            absorption_max_move: 5,
            pulled_min_qty: n(50, 200),
            pulled_trade_ms: 1_000,
            wall_ratio: 5,
            wall_band: 10,
            wall_hold_ms: 10_000,
        },
    }
}

/// Any market in [`crate::markets`] from its contract ("ESZ6"): gold's
/// settings on that market's tick. The detector sizes are gold's starting
/// values, not measured for the market; `sensitivity_pct` scales them.
pub fn cme(contract: &str) -> Option<Config> {
    let m = crate::markets::by_contract(contract)?;
    let mut c = comex_gold(if !m.micro.is_empty() && contract.starts_with(m.micro) {
        "MGC"
    } else {
        "GC"
    });
    c.symbol = contract.into();
    c.source = m.source();
    c.price_decimals = m.price_decimals;
    for v in &mut c.venues {
        v.book.price_decimals = m.price_decimals;
        v.label = Some(m.exchange.into());
    }
    c.heat_tick = m.tick;
    c.footprint_tick = m.tick;
    c.dom_tick = m.tick;
    c.imbalance_band *= m.tick;
    c.detect.absorption_max_move *= m.tick;
    Some(c)
}

/// An MT5 broker's own book: one venue, the broker's price digits, sizes in
/// hundredths of a lot. Shows only that broker's liquidity.
pub fn broker_depth(symbol: &str, price_decimals: u32) -> Config {
    let book = BookSpec {
        rule: crate::book::SyncRule::FeedSequence,
        depth: None,
        price_decimals,
        qty_decimals: 2,
    };
    let tick = crate::fixed::pow10(price_decimals.saturating_sub(1));
    Config {
        symbol: symbol.into(),
        source: "Broker depth: this broker's own liquidity, not the whole market".into(),
        price_decimals,
        qty_decimals: 2,
        lot: 1,
        venues: vec![VenueConfig {
            id: VenueId(0),
            book,
            follow_basis: false,
            label: Some("Your broker".into()),
        }],
        basis_ref: None,
        heat_ms: 1_000,
        heat_tick: tick,
        heat_half_levels: 150,
        bar_ms: 60_000,
        footprint_tick: tick,
        dom_ms: 250,
        dom_tick: tick,
        dom_levels: 20,
        recent_ms: 60_000,
        imbalance_band: tick * 50,
        tape_gap_ms: 20,
        session_ms: 86_400_000,
        session_offset_ms: 0,
        status_ms: 5_000,
        scale: ScaleConfig::default(),
        detect: DetectConfig {
            large_lot_qty: 500,
            sweep_min_levels: 3,
            sweep_min_qty: 200,
            stop_run_lookback_ms: 15 * 60_000,
            iceberg_min_refills: 3,
            iceberg_traded_pct: 200,
            iceberg_min_qty: 500,
            iceberg_refill_ms: 2_000,
            iceberg_idle_ms: 30_000,
            absorption_window_ms: 5_000,
            absorption_min_qty: 2_000,
            absorption_max_move: tick * 5,
            pulled_min_qty: 1_000,
            pulled_trade_ms: 1_000,
            wall_ratio: 5,
            wall_band: 10,
            wall_hold_ms: 10_000,
        },
    }
}

/// One heat column, every venue kept apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeatColumn {
    /// Bucket start.
    pub t_ms: i64,
    pub dur_ms: i64,
    pub tick: i64,
    /// Price of the first cell; cell `i` is `p0 + i * tick`.
    pub p0: i64,
    /// Lots per cell per venue (empty for a venue whose book is not live).
    pub cells: PerVenue<Vec<u32>>,
    pub best_bid: PerVenue<i64>,
    pub best_ask: PerVenue<i64>,
    /// Lots within the imbalance band of the mid, per venue.
    pub bid_depth: PerVenue<i64>,
    pub ask_depth: PerVenue<i64>,
    /// Colour scale for each venue set (index = mask bits).
    pub scales: [Scale; 1 << MAX_VENUES],
}

/// Several heat columns as one longer column (for zoomed-out history): each
/// cell keeps the largest size it showed; the touch, depth and scale come
/// from the last column. `cols` share a tick and are in time order.
pub fn downsample_heat(cols: &[HeatColumn], t_ms: i64, dur_ms: i64) -> Option<HeatColumn> {
    let last = cols.last()?;
    let tick = last.tick;
    let live: Vec<&HeatColumn> = cols
        .iter()
        .filter(|c| c.tick == tick && c.cells.iter().any(|v| !v.is_empty()))
        .collect();
    if live.is_empty() {
        return Some(HeatColumn {
            t_ms,
            dur_ms,
            ..last.clone()
        });
    }
    let p0 = live.iter().map(|c| c.p0).min().unwrap();
    let top = live
        .iter()
        .map(|c| c.p0 + (c.cells.iter().map(|v| v.len()).max().unwrap_or(0) as i64 - 1) * tick)
        .max()
        .unwrap();
    let n = ((top - p0) / tick + 1) as usize;
    let mut cells: PerVenue<Vec<u32>> = Default::default();
    for v in 0..MAX_VENUES {
        if live.iter().all(|c| c.cells[v].is_empty()) {
            continue;
        }
        let mut out = vec![0u32; n];
        for c in &live {
            let off = ((c.p0 - p0) / tick) as usize;
            for (i, q) in c.cells[v].iter().enumerate() {
                out[off + i] = out[off + i].max(*q);
            }
        }
        cells[v] = out;
    }
    Some(HeatColumn {
        t_ms,
        dur_ms,
        p0,
        cells,
        ..last.clone()
    })
}

/// Traded volume per price in one heat bucket (the bubbles).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeColumn {
    pub t_ms: i64,
    pub dur_ms: i64,
    pub tick: i64,
    /// price → (buy, sell) per venue, size units, ascending price.
    pub rows: Vec<(i64, PerVenue<i64>, PerVenue<i64>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VenueStatus {
    pub id: VenueId,
    pub state: BookState,
    pub gaps: u64,
    /// Price shift applied to this venue (price units).
    pub basis: i64,
    pub last_ms: i64,
}

/// Tape speed for the status frame: the pace and the short and long window
/// rates in thousandths of a trade per second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaceReading {
    pub pace: Pace,
    pub short_mtps: i64,
    pub long_mtps: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Heat(HeatColumn),
    Trades(TradeColumn),
    /// The bar so far (`false`) or finished (`true`).
    Bar(Bar, bool),
    Dom(Dom),
    Prints(Vec<Print>),
    Mark(Mark),
    /// Per-venue state, and the tape speed once there is flow to judge.
    Status(Vec<VenueStatus>, Option<PaceReading>),
    /// The host must fetch a fresh snapshot (or resubscribe) for this venue.
    Resync(VenueId, Gap),
}

#[derive(Debug, Clone)]
struct VenueRt {
    cfg: VenueConfig,
    book: VenueBook,
    joiner: Joiner,
    levels: LevelDetector,
    walls: WallDetector,
    basis: Option<i64>,
    last_ms: i64,
}

impl VenueRt {
    /// Re-judge one level against its neighbours in the book as it stands.
    fn wall_check(&mut self, side: Side, price: i64, now_ms: i64, marks: &mut Vec<Mark>) {
        let shift = if self.cfg.follow_basis {
            self.basis.unwrap_or(0)
        } else {
            0
        };
        let (nsum, ncount) = neighbour_stats(&self.book, side, price, self.walls.band());
        let qty = self.book.qty(side, price);
        self.walls
            .observe(side, price, shift, qty, nsum, ncount, now_ms, marks);
    }
}

#[derive(Debug, Clone)]
pub struct Engine {
    cfg: Config,
    venues: Vec<Option<VenueRt>>,
    scales: Vec<ScaleTracker>,
    heat_close: Option<i64>,
    trades_now: alloc::collections::BTreeMap<i64, (PerVenue<i64>, PerVenue<i64>)>,
    bar: Option<Bar>,
    bar_dirty: bool,
    cvd: PerVenue<i64>,
    session: Option<i64>,
    traded: TradedAtPrice,
    next_dom: Option<i64>,
    next_status: Option<i64>,
    prints: Vec<Print>,
    print_det: PrintDetector,
    absorb: AbsorptionDetector,
    marks: Vec<Mark>,
    speed: SpeedGauge,
    /// Look at every wall on every message: what the shortcut must equal.
    #[cfg(test)]
    check_every_wall: bool,
}

impl Engine {
    pub fn new(cfg: Config) -> Self {
        let mut venues: Vec<Option<VenueRt>> = (0..MAX_VENUES).map(|_| None).collect();
        for v in &cfg.venues {
            if v.id.index() < MAX_VENUES {
                venues[v.id.index()] = Some(VenueRt {
                    cfg: v.clone(),
                    book: VenueBook::new(v.book),
                    joiner: Joiner::new(cfg.tape_gap_ms),
                    levels: LevelDetector::new(cfg.detect, v.id),
                    walls: WallDetector::new(cfg.detect, v.id),
                    basis: None,
                    last_ms: 0,
                });
            }
        }
        Engine {
            scales: (0..1 << MAX_VENUES)
                .map(|_| ScaleTracker::new(cfg.scale))
                .collect(),
            traded: TradedAtPrice::new(cfg.dom_tick, cfg.recent_ms),
            print_det: PrintDetector::new(cfg.detect),
            absorb: AbsorptionDetector::new(cfg.detect),
            venues,
            heat_close: None,
            trades_now: Default::default(),
            bar: None,
            bar_dirty: false,
            cvd: [0; MAX_VENUES],
            session: None,
            next_dom: None,
            next_status: None,
            prints: Vec::new(),
            marks: Vec::new(),
            speed: SpeedGauge::default(),
            #[cfg(test)]
            check_every_wall: false,
            cfg,
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn book(&self, venue: VenueId) -> Option<&VenueBook> {
        self.venues.get(venue.index())?.as_ref().map(|v| &v.book)
    }

    /// The shift applied to a venue's prices (0 unless it follows the reference).
    pub fn basis(&self, venue: usize) -> i64 {
        match &self.venues[venue] {
            Some(v) if v.cfg.follow_basis => v.basis.unwrap_or(0),
            _ => 0,
        }
    }

    pub fn push(&mut self, venue: VenueId, msg: Normalized, now_ms: i64, out: &mut Vec<Output>) {
        self.advance(now_ms, out);
        let vi = venue.index();
        if vi >= MAX_VENUES || self.venues[vi].is_none() {
            return;
        }
        match msg {
            Normalized::Book(m) => self.on_book(vi, m, now_ms, out),
            Normalized::Trade(t) => self.on_trade(vi, t, now_ms),
        }
        if let Some(v) = self.venues[vi].as_mut() {
            v.last_ms = now_ms;
        }
        out.extend(self.marks.drain(..).map(Output::Mark));
    }

    fn on_book(&mut self, vi: usize, m: BookMsg, now_ms: i64, out: &mut Vec<Output>) {
        let shift = self.basis(vi);
        let v = self.venues[vi].as_mut().unwrap();
        // Remember the sizes a diff touches, to see what changed once applied.
        let touched: Vec<(Side, i64, i64)> = match &m {
            BookMsg::Diff { bids, asks, .. } => {
                let mut t: Vec<(Side, i64, i64)> = Vec::with_capacity(bids.len() + asks.len());
                for l in bids {
                    t.push((Side::Bid, l.price, v.book.qty(Side::Bid, l.price)));
                }
                for l in asks {
                    t.push((Side::Ask, l.price, v.book.qty(Side::Ask, l.price)));
                }
                t
            }
            _ => Vec::new(),
        };
        let was = v.book.state();
        // A diff moves only the levels it names; a snapshot, or a venue whose
        // book is cut to a depth, can move any.
        let named = matches!(m, BookMsg::Diff { .. }) && was == BookState::Live;
        let local = named && v.cfg.book.depth.is_none();
        let applied = v.book.apply(m);
        if !local || matches!(applied, Applied::Gap(_)) {
            if !matches!(applied, Applied::Skipped | Applied::Buffered) {
                v.walls.touch_all();
            }
        }
        match applied {
            Applied::Gap(g) => {
                out.push(Output::Resync(v.cfg.id, g));
                self.next_status = Some(now_ms);
            }
            Applied::Applied => {
                let mut seen: Vec<(Side, i64)> = Vec::new();
                for (side, price, old) in touched {
                    if seen.contains(&(side, price)) {
                        continue;
                    }
                    seen.push((side, price));
                    let new = v.book.qty(side, price);
                    if new != old {
                        v.levels
                            .on_level(side, price - shift, old, new, now_ms, &mut self.marks);
                        if local {
                            let (lo, hi) = neighbourhood(&v.book, side, price, v.walls.band());
                            v.walls.touch(side, lo, hi);
                        }
                        v.wall_check(side, price, now_ms, &mut self.marks);
                    }
                }
                if was != BookState::Live {
                    self.next_status = Some(now_ms);
                }
            }
            _ => {}
        }
    }

    fn on_trade(&mut self, vi: usize, mut t: Trade, now_ms: i64) {
        t.recv_ms = now_ms;
        self.speed.push(now_ms, t.qty);
        let shift = self.basis(vi);
        let raw_price = t.price;
        t.price -= shift;
        self.roll_bar(now_ms);
        self.roll_session(now_ms);
        let v = self.venues[vi].as_mut().unwrap();
        let shown = v.book.qty(t.aggressor.passive_side(), raw_price);
        v.levels.on_trade(
            &Trade {
                price: t.price,
                ..t
            },
            shown,
        );
        if let Some(p) = v.joiner.push(&t) {
            self.finish_print(p);
        }
        self.print_det.note_price(now_ms, t.price);
        self.absorb
            .on_trade(now_ms, t.price, t.qty, t.aggressor, &mut self.marks);
        let bin = floor_to(t.price, self.cfg.heat_tick);
        let e = self
            .trades_now
            .entry(bin)
            .or_insert(([0; MAX_VENUES], [0; MAX_VENUES]));
        match t.aggressor {
            crate::Aggressor::Buy => e.0[vi] += t.qty,
            crate::Aggressor::Sell => e.1[vi] += t.qty,
        }
        if let Some(bar) = self.bar.as_mut() {
            bar.add(vi, t.price, t.qty, t.aggressor, now_ms);
        }
        self.bar_dirty = true;
        self.cvd[vi] += t.aggressor.sign() * t.qty;
        self.traded.add(now_ms, vi, t.price, t.qty, t.aggressor);
    }

    fn finish_print(&mut self, p: Print) {
        self.print_det.on_print(&p, &mut self.marks);
        self.prints.push(p);
    }

    fn roll_session(&mut self, now_ms: i64) {
        let idx = session_index(now_ms, self.cfg.session_ms, self.cfg.session_offset_ms);
        let s = idx * self.cfg.session_ms + self.cfg.session_offset_ms;
        if self.session != Some(s) {
            self.session = Some(s);
            self.cvd = [0; MAX_VENUES];
            self.traded.new_session(s);
        }
    }

    fn roll_bar(&mut self, now_ms: i64) {
        self.roll_session(now_ms);
        let start = floor_to(now_ms, self.cfg.bar_ms);
        if self.bar.as_ref().is_none_or(|b| b.start_ms != start) {
            self.bar = Some(Bar::new(
                start,
                self.cfg.bar_ms,
                self.cfg.footprint_tick,
                self.cvd,
            ));
        }
    }

    /// Close whatever is due at `now_ms`.
    pub fn advance(&mut self, now_ms: i64, out: &mut Vec<Output>) {
        // Finished bar first: it belongs to time before any new column.
        if let Some(bar) = &self.bar
            && now_ms >= bar.start_ms + bar.dur_ms
        {
            let b = self.bar.take().unwrap();
            out.push(Output::Bar(b, true));
            self.bar_dirty = false;
        }
        let close = *self
            .heat_close
            .get_or_insert(floor_to(now_ms, self.cfg.heat_ms) + self.cfg.heat_ms);
        if now_ms >= close {
            // A long silence closes one column at the latest boundary, not one per missed bucket.
            let last = floor_to(now_ms, self.cfg.heat_ms);
            self.update_basis();
            out.push(Output::Heat(self.heat_column(last - self.cfg.heat_ms)));
            let rows: Vec<_> = core::mem::take(&mut self.trades_now)
                .into_iter()
                .map(|(p, (b, s))| (p, b, s))
                .collect();
            if !rows.is_empty() {
                out.push(Output::Trades(TradeColumn {
                    t_ms: last - self.cfg.heat_ms,
                    dur_ms: self.cfg.heat_ms,
                    tick: self.cfg.heat_tick,
                    rows,
                }));
            }
            if self.bar_dirty
                && let Some(b) = &self.bar
            {
                out.push(Output::Bar(b.clone(), false));
                self.bar_dirty = false;
            }
            for v in self.venues.iter_mut().flatten() {
                v.levels.expire(now_ms);
            }
            self.heat_close = Some(last + self.cfg.heat_ms);
        }
        for v in self.venues.iter_mut().flatten() {
            // A wall is marked once it has held long enough, which needs no new book update.
            #[cfg(test)]
            if self.check_every_wall {
                v.walls.touch_all();
            }
            for (side, price) in v.walls.take_due(now_ms) {
                v.wall_check(side, price, now_ms, &mut self.marks);
            }
            if let Some(p) = v.joiner.flush(now_ms) {
                self.prints.push(p);
                self.print_det.on_print(&p, &mut self.marks);
            }
        }
        let due = *self.next_dom.get_or_insert(now_ms);
        if now_ms >= due {
            self.traded.expire(now_ms);
            out.push(Output::Dom(self.dom(now_ms)));
            if !self.prints.is_empty() {
                let mut p = core::mem::take(&mut self.prints);
                p.sort_by_key(|p| (p.start_ms, p.venue));
                out.push(Output::Prints(p));
            }
            self.next_dom = Some(floor_to(now_ms, self.cfg.dom_ms) + self.cfg.dom_ms);
        }
        let due = *self.next_status.get_or_insert(now_ms);
        if now_ms >= due {
            out.push(Output::Status(self.status(), self.pace(now_ms)));
            self.next_status = Some(floor_to(now_ms, self.cfg.status_ms) + self.cfg.status_ms);
        }
        out.extend(self.marks.drain(..).map(Output::Mark));
    }

    /// The tape speed at `now_ms`; `None` while there is no flow in the long window.
    pub fn pace(&self, now_ms: i64) -> Option<PaceReading> {
        let (short, long) = self.speed.rates(now_ms);
        if long <= 0.0 {
            return None;
        }
        Some(PaceReading {
            pace: self.speed.pace(now_ms),
            short_mtps: (short * 1000.0 + 0.5) as i64,
            long_mtps: (long * 1000.0 + 0.5) as i64,
        })
    }

    pub fn status(&self) -> Vec<VenueStatus> {
        self.venues
            .iter()
            .flatten()
            .map(|v| VenueStatus {
                id: v.cfg.id,
                state: v.book.state(),
                gaps: v.book.stats.gaps,
                basis: if v.cfg.follow_basis {
                    v.basis.unwrap_or(0)
                } else {
                    0
                },
                last_ms: v.last_ms,
            })
            .collect()
    }

    fn update_basis(&mut self) {
        let Some(r) = self.cfg.basis_ref else { return };
        let Some(ref_mid) = self
            .venues
            .get(r.index())
            .and_then(|v| v.as_ref())
            .filter(|v| v.book.is_live())
            .and_then(|v| v.book.mid())
        else {
            return;
        };
        for v in self.venues.iter_mut().flatten() {
            if !v.cfg.follow_basis || !v.book.is_live() {
                continue;
            }
            let Some(mid) = v.book.mid() else { continue };
            let gap = mid - ref_mid;
            v.basis = Some(match v.basis {
                None => gap,
                Some(b) => b + (gap - b) / 16,
            });
        }
    }

    /// The merged mid: the reference venue's if live, else the first live venue's.
    fn mid(&self) -> Option<i64> {
        let order = self
            .cfg
            .basis_ref
            .into_iter()
            .map(|v| v.index())
            .chain(0..MAX_VENUES);
        for i in order {
            if let Some(v) = self.venues.get(i).and_then(|v| v.as_ref())
                && v.book.is_live()
                && let Some(m) = v.book.mid()
            {
                return Some(m - self.basis(i));
            }
        }
        None
    }

    fn lots(&self, qty: i64) -> u32 {
        if qty <= 0 {
            return 0;
        }
        let l = self.cfg.lot.max(1);
        // Any resting size shows: a non-zero size is at least one lot.
        (qty.div_euclid(l) + i64::from(qty % l * 2 >= l)).clamp(1, u32::MAX as i64) as u32
    }

    fn heat_column(&mut self, t_ms: i64) -> HeatColumn {
        let tick = self.cfg.heat_tick;
        let n = self.cfg.heat_half_levels * 2 + 1;
        let mut col = HeatColumn {
            t_ms,
            dur_ms: self.cfg.heat_ms,
            tick,
            p0: 0,
            cells: Default::default(),
            best_bid: [0; MAX_VENUES],
            best_ask: [0; MAX_VENUES],
            bid_depth: [0; MAX_VENUES],
            ask_depth: [0; MAX_VENUES],
            scales: [Scale::default(); 1 << MAX_VENUES],
        };
        let Some(mid) = self.mid() else { return col };
        let center = floor_to(mid, tick);
        col.p0 = center - self.cfg.heat_half_levels as i64 * tick;
        let top = col.p0 + (n as i64 - 1) * tick;
        for vi in 0..MAX_VENUES {
            let shift = self.basis(vi);
            let Some(v) = self.venues[vi].as_ref() else {
                continue;
            };
            if !v.book.is_live() {
                continue;
            }
            let mut cells = vec![0i64; n];
            for (side, round) in [
                (Side::Bid, floor_to as fn(i64, i64) -> i64),
                (Side::Ask, ceil_to as fn(i64, i64) -> i64),
            ] {
                for (p, q) in v
                    .book
                    .range(side, col.p0 + shift - tick, top + shift + tick)
                {
                    let at = round(p - shift, tick);
                    if at < col.p0 || at > top {
                        continue;
                    }
                    cells[((at - col.p0) / tick) as usize] += q;
                }
            }
            let band = self.cfg.imbalance_band;
            let vmid = v.book.mid().unwrap_or(mid + shift);
            col.bid_depth[vi] = self.lots(
                v.book
                    .range(Side::Bid, vmid - band, vmid)
                    .map(|(_, q)| q)
                    .sum(),
            ) as i64;
            col.ask_depth[vi] = self.lots(
                v.book
                    .range(Side::Ask, vmid, vmid + band)
                    .map(|(_, q)| q)
                    .sum(),
            ) as i64;
            col.best_bid[vi] = v.book.best_bid().map(|(p, _)| p - shift).unwrap_or(0);
            col.best_ask[vi] = v.book.best_ask().map(|(p, _)| p - shift).unwrap_or(0);
            col.cells[vi] = cells.into_iter().map(|q| self.lots(q)).collect();
        }
        // Every set of venues gets a scale, including sets naming venues this
        // engine does not have (they add nothing): "all" is mask 0b1111.
        for mask in 1..(1usize << MAX_VENUES) {
            let m = VenueMask(mask as u8);
            let sizes = (0..n).map(|i| {
                (0..MAX_VENUES)
                    .filter(|&v| m.has(v))
                    .map(|v| col.cells[v].get(i).copied().unwrap_or(0) as u64)
                    .sum::<u64>()
            });
            self.scales[mask].add_column(sizes);
            col.scales[mask] = self.scales[mask].scale();
        }
        col
    }

    /// The ladder now.
    pub fn dom(&self, now_ms: i64) -> Dom {
        let tick = self.cfg.dom_tick;
        let mut dom = Dom {
            at_ms: now_ms,
            tick,
            best_bid: [0; MAX_VENUES],
            best_ask: [0; MAX_VENUES],
            rows: Vec::new(),
        };
        let mut bb = i64::MIN;
        let mut ba = i64::MAX;
        for vi in 0..MAX_VENUES {
            let shift = self.basis(vi);
            let Some(v) = self.venues[vi].as_ref().filter(|v| v.book.is_live()) else {
                continue;
            };
            if let Some((p, _)) = v.book.best_bid() {
                dom.best_bid[vi] = p - shift;
                bb = bb.max(p - shift);
            }
            if let Some((p, _)) = v.book.best_ask() {
                dom.best_ask[vi] = p - shift;
                ba = ba.min(p - shift);
            }
        }
        if bb == i64::MIN || ba == i64::MAX {
            return dom;
        }
        let lv = self.cfg.dom_levels as i64;
        // Centred on the merged mid, so a briefly crossed merge (one venue
        // ahead of another) still gives the same number of rows.
        let centre = floor_to((bb + ba).div_euclid(2), tick);
        let hi = centre + lv * tick;
        let lo = centre - (lv - 1) * tick;
        let rows_n = ((hi - lo) / tick + 1) as usize;
        let mut rows: Vec<DomRow> = (0..rows_n)
            .map(|i| {
                let price = hi - i as i64 * tick;
                let (sb, ss) = self.traded.session_at(price);
                let (rb, rs) = self.traded.recent_at(price);
                DomRow {
                    price,
                    bid: [0; MAX_VENUES],
                    ask: [0; MAX_VENUES],
                    session_buy: sb,
                    session_sell: ss,
                    recent_buy: rb,
                    recent_sell: rs,
                }
            })
            .collect();
        for vi in 0..MAX_VENUES {
            let shift = self.basis(vi);
            let Some(v) = self.venues[vi].as_ref().filter(|v| v.book.is_live()) else {
                continue;
            };
            for (p, q) in v.book.range(Side::Bid, lo + shift, hi + shift + tick) {
                let at = floor_to(p - shift, tick);
                if at >= lo && at <= hi {
                    rows[((hi - at) / tick) as usize].bid[vi] += q;
                }
            }
            for (p, q) in v.book.range(Side::Ask, lo + shift - tick, hi + shift) {
                let at = ceil_to(p - shift, tick);
                if at >= lo && at <= hi {
                    rows[((hi - at) / tick) as usize].ask[vi] += q;
                }
            }
        }
        dom.rows = rows;
        dom
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;

    const DAY: i64 = 86_400_000;
    const HOUR: i64 = 3_600_000;

    #[test]
    fn session_index_at_boundaries() {
        assert_eq!(session_index(0, DAY, 0), 0);
        assert_eq!(session_index(DAY - 1, DAY, 0), 0);
        assert_eq!(session_index(DAY, DAY, 0), 1);
        let off = COMEX_OPEN_OFFSET_MS;
        assert_eq!(
            session_index(off - 1, DAY, off),
            -1,
            "one ms before the first boundary"
        );
        assert_eq!(session_index(off, DAY, off), 0, "exactly at the boundary");
        assert_eq!(session_index(off + DAY - 1, DAY, off), 0);
        assert_eq!(session_index(off + DAY, DAY, off), 1);
        assert_eq!(
            session_index(DAY, DAY, off),
            0,
            "midnight is mid-session with an offset"
        );
    }

    fn trade(e: &mut Engine, t: i64) {
        let mut out = Vec::new();
        e.push(
            VenueId(0),
            Normalized::Trade(Trade {
                venue: VenueId(0),
                recv_ms: t,
                venue_ms: t,
                price: 26_500,
                qty: 3,
                aggressor: crate::Aggressor::Buy,
            }),
            t,
            &mut out,
        );
    }

    #[test]
    fn gold_cvd_resets_at_the_comex_open_not_midnight() {
        let midnight = 20_833 * DAY;
        let mut e = Engine::new(comex_gold("GCZ6"));
        trade(&mut e, midnight - HOUR); // 23:00 UTC the day before: a new session starts here
        trade(&mut e, midnight - 1);
        assert_eq!(e.cvd[0], 6);
        trade(&mut e, midnight + 1); // past UTC midnight: same session
        assert_eq!(e.cvd[0], 9);
        trade(&mut e, midnight + 23 * HOUR - 1); // one ms before the next open
        assert_eq!(e.cvd[0], 12);
        trade(&mut e, midnight + 23 * HOUR); // the open: CVD starts again
        assert_eq!(e.cvd[0], 3);
    }

    fn status_frame(e: &mut Engine, now: i64) -> (Option<PaceReading>, String) {
        let enc = crate::frame::Encoder::new(e.config());
        // Pushing trades already advanced the clock, so the periodic status may not be due: build it directly.
        let p = e.pace(now);
        let o = Output::Status(e.status(), p);
        (p, enc.encode(&o, VenueMask::ALL, now).unwrap())
    }

    #[test]
    fn status_has_no_pace_before_any_trade() {
        let mut e = Engine::new(btc_three_venues("BTCUSD"));
        let (p, frame) = status_frame(&mut e, 1_000);
        assert!(p.is_none());
        assert!(!frame.contains("pace"), "{frame}");
    }

    #[test]
    fn pace_is_fast_after_a_burst_and_normal_when_steady() {
        let base = 10 * DAY;
        let mut steady = Engine::new(btc_three_venues("BTCUSD"));
        for k in 0..1800 {
            trade(&mut steady, base + k * 1000);
        }
        let (p, frame) = status_frame(&mut steady, base + 1_799_000);
        assert_eq!(p.unwrap().pace, Pace::Normal);
        assert!(frame.contains("\"pace\":\"normal\""), "{frame}");

        let mut burst = Engine::new(btc_three_venues("BTCUSD"));
        for k in 0..1790 {
            trade(&mut burst, base + k * 1000);
        }
        for k in 0..50 {
            trade(&mut burst, base + 1_790_000 + k * 200);
        }
        let (p, frame) = status_frame(&mut burst, base + 1_799_800);
        assert_eq!(p.unwrap().pace, Pace::Fast);
        assert!(frame.contains("\"pace\":\"fast\",\"tps_s\":"), "{frame}");
        assert!(frame.contains("\"tps_l\":"), "{frame}");
    }

    #[test]
    fn btc_cvd_still_resets_at_midnight() {
        let midnight = 20_833 * DAY;
        let mut e = Engine::new(btc_three_venues("BTCUSD"));
        trade(&mut e, midnight - 1);
        trade(&mut e, midnight - 1);
        assert_eq!(e.cvd[0], 6);
        trade(&mut e, midnight);
        assert_eq!(e.cvd[0], 3);
    }
}

/// Book levels from text pairs, for tests and readers.
pub fn levels(pairs: &[(i64, i64)]) -> Vec<Level> {
    pairs
        .iter()
        .map(|&(price, qty)| Level { price, qty })
        .collect()
}

#[cfg(test)]
mod wall_tests {
    use super::*;
    use crate::types::Level;

    /// A small repeatable generator (xorshift).
    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: i64) -> i64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as i64
        }
    }

    /// Only walls whose surroundings changed are looked at again. Over random
    /// books, diffs, resets and pauses on every kind of venue, the output must
    /// be the same as looking at every wall on every message.
    #[test]
    fn skipping_unchanged_walls_changes_nothing() {
        let mut walls = 0;
        for seed in 1..=5 {
            let mut r = Rng(0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed));
            let mut quick = Engine::new(btc_three_venues("BTCUSD"));
            let mut full = quick.clone();
            full.check_every_wall = true;
            let (mut a, mut b) = (Vec::new(), Vec::new());
            let (mut now, mut id) = (1_800_000_000_000, 0u64);
            for step in 0..1_500 {
                now += match r.below(100) {
                    0 => 12_000,
                    1..=4 => 900,
                    5..=30 => 40,
                    n => n % 4,
                };
                let venue = VenueId(r.below(3) as u8);
                // Prices close together, so diffs keep landing near walls.
                let mut side = |base: i64, sign: i64, n: i64| -> Vec<Level> {
                    (0..n)
                        .map(|_| Level {
                            price: base + sign * r.below(160) * 10,
                            qty: match r.below(12) {
                                0..=3 => 0,
                                4 => 50_000_000 + r.below(9) * 100_000_000,
                                _ => 1_000_000 + r.below(9_000_000),
                            },
                        })
                        .collect()
                };
                let first = step < 3 || step % 500 < 3;
                let n = if first { 300 } else { 4 };
                let (bids, asks) = (side(8_000_000, -1, n), side(8_000_010, 1, n));
                let msg = if first {
                    BookMsg::Snapshot {
                        seq: id,
                        bids,
                        asks,
                    }
                } else if r.below(400) == 0 {
                    BookMsg::Reset
                } else {
                    id += 1;
                    BookMsg::Diff {
                        first: id,
                        last: id,
                        checksum: None,
                        bids,
                        asks,
                    }
                };
                let venue = if first {
                    VenueId((step % 500) as u8)
                } else {
                    venue
                };
                quick.push(venue, Normalized::Book(msg.clone()), now, &mut a);
                full.push(venue, Normalized::Book(msg), now, &mut b);
                assert_eq!(a, b, "seed {seed} step {step}");
                walls += a
                    .iter()
                    .filter(
                        |o| matches!(o, Output::Mark(m) if m.kind == crate::detect::MarkKind::Wall),
                    )
                    .count();
                a.clear();
                b.clear();
            }
        }
        assert!(walls > 20, "the scenario must make walls: {walls}");
    }
}
