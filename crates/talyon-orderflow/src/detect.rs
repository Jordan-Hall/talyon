//! Detectors over prints, trades and book changes.
//!
//! All of them work from aggregated depth and public trades (no order ids),
//! so they infer rather than see. Each mark says what it saw in plain terms;
//! thresholds are settings, not truths.
//!
//! - **Large lot**: one joined print (see [`crate::tape`]) at or above a size.
//! - **Sweep**: one print that took several price levels in one burst.
//!   A sweep that runs through the high (or low) of the recent lookback is a
//!   **stop run**.
//! - **Iceberg**: at one venue's price, trades keep hitting the resting side
//!   and the level keeps refilling, until more has traded there than was ever
//!   shown.
//! - **Absorption**: in a short window, a lot of aggressive volume on one side
//!   while price barely moves: the resting side soaked it up.
//! - **Pulled**: a large resting size vanished with no trade at that price.
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::tape::Print;
use crate::types::{Aggressor, Side, Trade, VenueId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkKind {
    LargeLot,
    Sweep,
    StopRun,
    Iceberg,
    Absorption,
    Pulled,
    Wall,
}

impl MarkKind {
    pub fn code(self) -> &'static str {
        match self {
            MarkKind::LargeLot => "large_lot",
            MarkKind::Sweep => "sweep",
            MarkKind::StopRun => "stop_run",
            MarkKind::Iceberg => "iceberg",
            MarkKind::Absorption => "absorption",
            MarkKind::Pulled => "pulled",
            MarkKind::Wall => "wall",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub kind: MarkKind,
    /// The venue it happened on; `None` when it came from the merged flow.
    pub venue: Option<VenueId>,
    pub at_ms: i64,
    pub price: i64,
    pub qty: i64,
    /// Who crossed the spread (large lots, sweeps, stop runs, absorption).
    pub aggressor: Option<Aggressor>,
    /// The resting side involved (icebergs, absorption, pulled size).
    pub resting: Option<Side>,
    pub low: i64,
    pub high: i64,
    pub levels: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectConfig {
    pub large_lot_qty: i64,
    pub sweep_min_levels: u32,
    pub sweep_min_qty: i64,
    pub stop_run_lookback_ms: i64,
    pub iceberg_min_refills: u32,
    /// Traded at the level, in percent of the most it ever showed.
    pub iceberg_traded_pct: u32,
    pub iceberg_min_qty: i64,
    pub iceberg_refill_ms: i64,
    pub iceberg_idle_ms: i64,
    pub absorption_window_ms: i64,
    pub absorption_min_qty: i64,
    /// Price units.
    pub absorption_max_move: i64,
    pub pulled_min_qty: i64,
    /// A trade at the price within this long means the size was traded, not pulled.
    pub pulled_trade_ms: i64,
    /// A wall is a level at least this many times the average of its neighbours.
    pub wall_ratio: u32,
    /// Neighbours counted on each side of the level.
    pub wall_band: u32,
    /// It must stay a wall this long before it is marked.
    pub wall_hold_ms: i64,
}

impl DetectConfig {
    /// The same settings with every SIZE threshold multiplied by `pct`/100
    /// (clamped to 25..=400, so 50 halves them and 200 doubles them).
    ///
    /// Scaled: `large_lot_qty`, `sweep_min_qty`, `iceberg_min_qty`,
    /// `absorption_min_qty`, `pulled_min_qty`. Each is rounded and never below 1.
    ///
    /// Unchanged: level and refill counts (`sweep_min_levels`,
    /// `iceberg_min_refills`, `wall_band`), all times (`*_ms`), ratios and
    /// percentages (`iceberg_traded_pct`, `wall_ratio`) and price distances
    /// (`absorption_max_move`).
    pub fn scaled(&self, pct: u32) -> DetectConfig {
        let pct = pct.clamp(25, 400) as i128;
        let s =
            |q: i64| -> i64 { (((q as i128) * pct + 50) / 100).clamp(1, i64::MAX as i128) as i64 };
        DetectConfig {
            large_lot_qty: s(self.large_lot_qty),
            sweep_min_qty: s(self.sweep_min_qty),
            iceberg_min_qty: s(self.iceberg_min_qty),
            absorption_min_qty: s(self.absorption_min_qty),
            pulled_min_qty: s(self.pulled_min_qty),
            ..*self
        }
    }

    /// Defaults for an instrument whose size unit is 1e-8 of a coin and
    /// price unit a cent (BTC). `coin` is one whole unit in size units.
    pub fn for_btc() -> Self {
        let coin = 100_000_000;
        DetectConfig {
            large_lot_qty: 2 * coin,
            sweep_min_levels: 4,
            sweep_min_qty: coin / 2,
            stop_run_lookback_ms: 15 * 60_000,
            iceberg_min_refills: 3,
            iceberg_traded_pct: 200,
            iceberg_min_qty: coin,
            iceberg_refill_ms: 2_000,
            iceberg_idle_ms: 30_000,
            absorption_window_ms: 5_000,
            absorption_min_qty: 15 * coin,
            absorption_max_move: 500,
            pulled_min_qty: 10 * coin,
            pulled_trade_ms: 1_000,
            wall_ratio: 5,
            wall_band: 10,
            wall_hold_ms: 10_000,
        }
    }
}

/// Large lots, sweeps and stop runs from joined prints.
#[derive(Debug, Clone)]
pub struct PrintDetector {
    cfg: DetectConfig,
    /// Per-second high and low of trade prices, for the stop-run lookback.
    seconds: VecDeque<(i64, i64, i64)>,
}

impl PrintDetector {
    pub fn new(cfg: DetectConfig) -> Self {
        PrintDetector {
            cfg,
            seconds: VecDeque::new(),
        }
    }

    /// Note a trade's price for the lookback. Call for every trade.
    pub fn note_price(&mut self, at_ms: i64, price: i64) {
        let s = at_ms.div_euclid(1000);
        match self.seconds.back_mut() {
            Some((sec, hi, lo)) if *sec == s => {
                *hi = (*hi).max(price);
                *lo = (*lo).min(price);
            }
            _ => self.seconds.push_back((s, price, price)),
        }
        let keep = (self.cfg.stop_run_lookback_ms / 1000).max(1);
        while self
            .seconds
            .front()
            .is_some_and(|(sec, _, _)| *sec < s - keep)
        {
            self.seconds.pop_front();
        }
    }

    /// High and low of the lookback, before `before_ms` (whole seconds).
    fn prior(&self, before_ms: i64) -> Option<(i64, i64)> {
        let s = before_ms.div_euclid(1000);
        let mut it = self
            .seconds
            .iter()
            .filter(|(sec, _, _)| *sec < s)
            .peekable();
        it.peek()?;
        Some(it.fold((i64::MIN, i64::MAX), |(h, l), (_, hi, lo)| {
            (h.max(*hi), l.min(*lo))
        }))
    }

    pub fn on_print(&self, p: &Print, out: &mut Vec<Mark>) {
        let base = Mark {
            kind: MarkKind::LargeLot,
            venue: Some(p.venue),
            at_ms: p.start_ms,
            price: p.vwap,
            qty: p.qty,
            aggressor: Some(p.aggressor),
            resting: None,
            low: p.low,
            high: p.high,
            levels: p.levels,
        };
        if p.qty >= self.cfg.large_lot_qty {
            out.push(base);
        }
        if p.levels >= self.cfg.sweep_min_levels && p.qty >= self.cfg.sweep_min_qty {
            let through = self
                .prior(p.start_ms)
                .is_some_and(|(hi, lo)| match p.aggressor {
                    Aggressor::Buy => p.high > hi,
                    Aggressor::Sell => p.low < lo,
                });
            let kind = if through {
                MarkKind::StopRun
            } else {
                MarkKind::Sweep
            };
            out.push(Mark {
                kind,
                price: p.last,
                ..base
            });
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Watch {
    peak: i64,
    last_qty: i64,
    traded: i64,
    refills: u32,
    last_trade_ms: i64,
    last_seen_ms: i64,
    reported: bool,
}

/// Icebergs and pulled size, for one venue's book and trades.
#[derive(Debug, Clone)]
pub struct LevelDetector {
    cfg: DetectConfig,
    venue: VenueId,
    watches: BTreeMap<(Side, i64), Watch>,
    last_trade: BTreeMap<(Side, i64), i64>,
}

impl LevelDetector {
    pub fn new(cfg: DetectConfig, venue: VenueId) -> Self {
        LevelDetector {
            cfg,
            venue,
            watches: BTreeMap::new(),
            last_trade: BTreeMap::new(),
        }
    }

    /// A trade on this venue; `shown` is the resting size at its price now.
    pub fn on_trade(&mut self, t: &Trade, shown: i64) {
        let key = (t.aggressor.passive_side(), t.price);
        self.last_trade.insert(key, t.recv_ms);
        let w = self.watches.entry(key).or_insert(Watch {
            peak: shown,
            last_qty: shown,
            traded: 0,
            refills: 0,
            last_trade_ms: t.recv_ms,
            last_seen_ms: t.recv_ms,
            reported: false,
        });
        w.traded += t.qty;
        w.peak = w.peak.max(shown);
        w.last_qty = shown;
        w.last_trade_ms = t.recv_ms;
        w.last_seen_ms = t.recv_ms;
    }

    /// A level changed on this venue: `old` to `new` resting size.
    pub fn on_level(
        &mut self,
        side: Side,
        price: i64,
        old: i64,
        new: i64,
        now_ms: i64,
        out: &mut Vec<Mark>,
    ) {
        let key = (side, price);
        if let Some(w) = self.watches.get_mut(&key) {
            if new > w.last_qty
                && now_ms - w.last_trade_ms <= self.cfg.iceberg_refill_ms
                && w.traded > 0
            {
                w.refills += 1;
            }
            w.last_qty = new;
            w.peak = w.peak.max(new);
            w.last_seen_ms = now_ms;
            if !w.reported
                && w.refills >= self.cfg.iceberg_min_refills
                && w.traded >= self.cfg.iceberg_min_qty
                && (w.traded as i128) * 100
                    >= (w.peak as i128) * self.cfg.iceberg_traded_pct as i128
            {
                w.reported = true;
                out.push(Mark {
                    kind: MarkKind::Iceberg,
                    venue: Some(self.venue),
                    at_ms: now_ms,
                    price,
                    qty: w.traded,
                    aggressor: None,
                    resting: Some(side),
                    low: price,
                    high: price,
                    levels: w.refills,
                });
            }
        }
        let pulled = old - new;
        if pulled >= self.cfg.pulled_min_qty {
            let traded_recently = self
                .last_trade
                .get(&key)
                .is_some_and(|t| now_ms - t <= self.cfg.pulled_trade_ms);
            if !traded_recently {
                out.push(Mark {
                    kind: MarkKind::Pulled,
                    venue: Some(self.venue),
                    at_ms: now_ms,
                    price,
                    qty: pulled,
                    aggressor: None,
                    resting: Some(side),
                    low: price,
                    high: price,
                    levels: 1,
                });
            }
        }
    }

    /// Forget levels nobody has touched for a while.
    pub fn expire(&mut self, now_ms: i64) {
        let idle = self.cfg.iceberg_idle_ms;
        self.watches.retain(|_, w| now_ms - w.last_seen_ms <= idle);
        let keep = self.cfg.pulled_trade_ms.max(idle);
        self.last_trade.retain(|_, t| now_ms - *t <= keep);
    }

    pub fn watching(&self) -> usize {
        self.watches.len()
    }
}

/// Sum and count of the resting sizes of the `band` nearest levels on each
/// side of `price` on the same side of the book (the level itself left out).
pub fn neighbour_stats(
    book: &crate::book::VenueBook,
    side: Side,
    price: i64,
    band: u32,
) -> (i64, i64) {
    let below = book
        .range(side, i64::MIN, price - 1)
        .rev()
        .take(band as usize);
    let above = book.range(side, price + 1, i64::MAX).take(band as usize);
    below
        .chain(above)
        .fold((0i64, 0i64), |(s, n), (_, q)| (s.saturating_add(q), n + 1))
}

/// The prices of the `band`-th level below and above `price` on `side` (the
/// last there is when there are fewer): the levels that count `price` among
/// their nearest `band`.
pub fn neighbourhood(
    book: &crate::book::VenueBook,
    side: Side,
    price: i64,
    band: u32,
) -> (i64, i64) {
    let band = band as usize;
    let lo = book
        .range(side, i64::MIN, price - 1)
        .rev()
        .take(band)
        .last();
    let hi = book.range(side, price + 1, i64::MAX).take(band).last();
    (lo.map_or(price, |l| l.0), hi.map_or(price, |l| l.0))
}

#[derive(Debug, Clone, Copy)]
struct WallWatch {
    since_ms: i64,
    marked: bool,
    /// The level or a neighbour changed since the last look.
    stale: bool,
}

/// Resting walls for one venue's book: a level that stays well above its
/// neighbours for a while. One mark per episode; pulling the level ends it.
///
/// A deep book holds thousands of such levels, and the host asks on every
/// message, so only what can have changed is looked at again: a level whose
/// neighbourhood changed ([`WallDetector::touch`]), or one whose hold is up.
#[derive(Debug, Clone)]
pub struct WallDetector {
    cfg: DetectConfig,
    venue: VenueId,
    watches: BTreeMap<(Side, i64), WallWatch>,
    /// Some watch is stale.
    any_stale: bool,
    /// No unmarked watch has been held long enough before this time.
    next_due_ms: i64,
}

impl WallDetector {
    pub fn new(cfg: DetectConfig, venue: VenueId) -> Self {
        WallDetector {
            cfg,
            venue,
            watches: BTreeMap::new(),
            any_stale: false,
            next_due_ms: i64::MAX,
        }
    }

    pub fn band(&self) -> u32 {
        self.cfg.wall_band
    }

    /// Levels that currently qualify and are waiting to be held long enough or already marked.
    pub fn candidates(&self) -> Vec<(Side, i64)> {
        self.watches.keys().copied().collect()
    }

    /// The levels of `side` from `lo` to `hi` have a changed neighbourhood.
    pub fn touch(&mut self, side: Side, lo: i64, hi: i64) {
        for (_, w) in self.watches.range_mut((side, lo)..=(side, hi)) {
            w.stale = true;
            self.any_stale = true;
        }
    }

    /// The whole book changed.
    pub fn touch_all(&mut self) {
        self.any_stale = !self.watches.is_empty();
        self.watches.values_mut().for_each(|w| w.stale = true);
    }

    /// The candidates worth another look at `now_ms`, in order; the caller
    /// passes each to [`WallDetector::observe`]. Every other candidate would
    /// be judged exactly as it was last time.
    pub fn take_due(&mut self, now_ms: i64) -> Vec<(Side, i64)> {
        if !self.any_stale && now_ms < self.next_due_ms {
            return Vec::new();
        }
        self.any_stale = false;
        self.next_due_ms = i64::MAX;
        let hold = self.cfg.wall_hold_ms;
        let mut due = Vec::new();
        for (key, w) in self.watches.iter_mut() {
            let ripe = !w.marked && now_ms - w.since_ms >= hold;
            if w.stale || ripe {
                due.push(*key);
            }
            if !w.marked && !ripe {
                self.next_due_ms = self.next_due_ms.min(w.since_ms + hold);
            }
            w.stale = false;
        }
        due
    }

    /// Look at one level: its resting `qty` now, and the `nsum` over `ncount`
    /// neighbours. `shift` moves the book price to the reported price.
    pub fn observe(
        &mut self,
        side: Side,
        price: i64,
        shift: i64,
        qty: i64,
        nsum: i64,
        ncount: i64,
        now_ms: i64,
        out: &mut Vec<Mark>,
    ) {
        let key = (side, price);
        let wall = qty > 0
            && ncount > 0
            && (qty as i128) * (ncount as i128) >= (nsum as i128) * (self.cfg.wall_ratio as i128);
        if !wall {
            self.watches.remove(&key);
            return;
        }
        let w = self.watches.entry(key).or_insert(WallWatch {
            since_ms: now_ms,
            marked: false,
            stale: false,
        });
        if !w.marked {
            self.next_due_ms = self.next_due_ms.min(w.since_ms + self.cfg.wall_hold_ms);
        }
        if !w.marked && now_ms - w.since_ms >= self.cfg.wall_hold_ms {
            w.marked = true;
            out.push(Mark {
                kind: MarkKind::Wall,
                venue: Some(self.venue),
                at_ms: now_ms,
                price: price - shift,
                qty,
                aggressor: None,
                resting: Some(side),
                low: price - shift,
                high: price - shift,
                levels: 1,
            });
        }
    }
}

/// Absorption over the merged trades.
#[derive(Debug, Clone)]
pub struct AbsorptionDetector {
    cfg: DetectConfig,
    window: VecDeque<(i64, i64, i64, Aggressor)>,
    last_mark: [i64; 2],
}

impl AbsorptionDetector {
    pub fn new(cfg: DetectConfig) -> Self {
        AbsorptionDetector {
            cfg,
            window: VecDeque::new(),
            last_mark: [i64::MIN / 2; 2],
        }
    }

    pub fn on_trade(
        &mut self,
        at_ms: i64,
        price: i64,
        qty: i64,
        aggressor: Aggressor,
        out: &mut Vec<Mark>,
    ) {
        let w = self.cfg.absorption_window_ms;
        self.window.push_back((at_ms, price, qty, aggressor));
        while self.window.front().is_some_and(|(t, ..)| *t < at_ms - w) {
            self.window.pop_front();
        }
        let i = match aggressor {
            Aggressor::Buy => 0,
            Aggressor::Sell => 1,
        };
        if at_ms - self.last_mark[i] < w {
            return;
        }
        let mut qty_sum = 0i64;
        let (mut lo, mut hi) = (i64::MAX, i64::MIN);
        let mut by_price: BTreeMap<i64, i64> = BTreeMap::new();
        for (_, p, q, a) in &self.window {
            if *a != aggressor {
                continue;
            }
            qty_sum += q;
            lo = lo.min(*p);
            hi = hi.max(*p);
            *by_price.entry(*p).or_default() += q;
        }
        if qty_sum >= self.cfg.absorption_min_qty && hi - lo <= self.cfg.absorption_max_move {
            // The most-hit price; on a tie the one furthest in the aggressor's direction.
            let mut best = (0i64, 0i64);
            for (p, q) in &by_price {
                let better = *q > best.1
                    || (*q == best.1
                        && match aggressor {
                            Aggressor::Buy => *p > best.0,
                            Aggressor::Sell => *p < best.0,
                        });
                if better {
                    best = (*p, *q);
                }
            }
            self.last_mark[i] = at_ms;
            out.push(Mark {
                kind: MarkKind::Absorption,
                venue: None,
                at_ms,
                price: best.0,
                qty: qty_sum,
                aggressor: Some(aggressor),
                resting: Some(aggressor.passive_side()),
                low: lo,
                high: hi,
                levels: by_price.len() as u32,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn cfg() -> DetectConfig {
        DetectConfig {
            large_lot_qty: 10,
            sweep_min_levels: 3,
            sweep_min_qty: 5,
            stop_run_lookback_ms: 10_000,
            iceberg_min_refills: 2,
            iceberg_traded_pct: 200,
            iceberg_min_qty: 10,
            iceberg_refill_ms: 500,
            iceberg_idle_ms: 5_000,
            absorption_window_ms: 1_000,
            absorption_min_qty: 50,
            absorption_max_move: 2,
            pulled_min_qty: 20,
            pulled_trade_ms: 500,
            wall_ratio: 5,
            wall_band: 2,
            wall_hold_ms: 1_000,
        }
    }
    #[test]
    fn scaled_multiplies_sizes_only_and_clamps() {
        let c = cfg();
        assert_eq!(c.scaled(100), c);
        let d = c.scaled(200);
        assert_eq!(
            (
                d.large_lot_qty,
                d.sweep_min_qty,
                d.iceberg_min_qty,
                d.absorption_min_qty,
                d.pulled_min_qty
            ),
            (20, 10, 20, 100, 40)
        );
        assert_eq!(
            (d.sweep_min_levels, d.iceberg_min_refills, d.wall_band),
            (3, 2, 2)
        );
        assert_eq!(
            (
                d.stop_run_lookback_ms,
                d.iceberg_refill_ms,
                d.iceberg_idle_ms,
                d.absorption_window_ms,
                d.pulled_trade_ms,
                d.wall_hold_ms
            ),
            (10_000, 500, 5_000, 1_000, 500, 1_000)
        );
        assert_eq!(
            (d.iceberg_traded_pct, d.wall_ratio, d.absorption_max_move),
            (200, 5, 2)
        );
        assert_eq!(c.scaled(10), c.scaled(25));
        assert_eq!(c.scaled(1000), c.scaled(400));
        assert_eq!(c.scaled(25).sweep_min_qty, 1, "5 * 25% rounds to 1");
        let tiny = DetectConfig {
            large_lot_qty: 1,
            ..c
        };
        assert_eq!(tiny.scaled(25).large_lot_qty, 1, "never below 1");
    }

    fn print(at: i64, qty: i64, levels: u32, low: i64, high: i64, a: Aggressor) -> Print {
        Print {
            venue: VenueId(1),
            start_ms: at,
            end_ms: at,
            aggressor: a,
            qty,
            vwap: low,
            first: low,
            last: high,
            low,
            high,
            fills: levels,
            levels,
        }
    }

    #[test]
    fn large_lots_sweeps_and_stop_runs() {
        let mut d = PrintDetector::new(cfg());
        for (t, p) in [(0, 100), (1000, 105), (2000, 98)] {
            d.note_price(t, p);
        }
        let mut out = vec![];
        d.on_print(&print(3000, 12, 1, 100, 100, Aggressor::Buy), &mut out);
        assert_eq!(
            out.iter().map(|m| m.kind).collect::<Vec<_>>(),
            vec![MarkKind::LargeLot]
        );
        out.clear();
        d.on_print(&print(3000, 6, 3, 100, 104, Aggressor::Buy), &mut out);
        assert_eq!(out[0].kind, MarkKind::Sweep, "inside the recent range");
        out.clear();
        d.on_print(&print(3000, 6, 4, 103, 106, Aggressor::Buy), &mut out);
        assert_eq!(
            out[0].kind,
            MarkKind::StopRun,
            "through the recent high of 105"
        );
        assert_eq!(
            (out[0].price, out[0].aggressor, out[0].venue),
            (106, Some(Aggressor::Buy), Some(VenueId(1)))
        );
        out.clear();
        d.on_print(&print(3000, 6, 4, 97, 100, Aggressor::Sell), &mut out);
        assert_eq!(
            out[0].kind,
            MarkKind::StopRun,
            "through the recent low of 98"
        );
    }

    #[test]
    fn iceberg_needs_refills_after_trades() {
        let mut d = LevelDetector::new(cfg(), VenueId(0));
        let tr = |ms, qty| Trade {
            venue: VenueId(0),
            recv_ms: ms,
            venue_ms: ms,
            price: 500,
            qty,
            aggressor: Aggressor::Buy,
        };
        let mut out = vec![];
        // Shows 5 on the ask at 500; buyers take 5, it comes back, three times.
        for i in 0..3 {
            let t0 = i * 300;
            d.on_trade(&tr(t0, 5), 5);
            d.on_level(Side::Ask, 500, 5, 0, t0 + 1, &mut out);
            d.on_level(Side::Ask, 500, 0, 5, t0 + 100, &mut out);
        }
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(
            (out[0].kind, out[0].qty, out[0].resting, out[0].levels),
            (MarkKind::Iceberg, 10, Some(Side::Ask), 2)
        );
        // Reported once per episode.
        d.on_trade(&tr(1000, 5), 5);
        d.on_level(Side::Ask, 500, 0, 5, 1100, &mut out);
        assert_eq!(out.len(), 1);
        d.expire(10_000);
        assert_eq!(d.watching(), 0);
    }

    #[test]
    fn refills_long_after_the_trade_do_not_count() {
        let mut d = LevelDetector::new(cfg(), VenueId(0));
        let mut out = vec![];
        for i in 0..5 {
            let t0 = i * 2000;
            d.on_trade(
                &Trade {
                    venue: VenueId(0),
                    recv_ms: t0,
                    venue_ms: t0,
                    price: 500,
                    qty: 5,
                    aggressor: Aggressor::Sell,
                },
                5,
            );
            d.on_level(Side::Bid, 500, 0, 5, t0 + 900, &mut out);
        }
        assert!(out.is_empty());
    }

    #[test]
    fn pulled_size_without_a_trade() {
        let mut d = LevelDetector::new(cfg(), VenueId(2));
        let mut out = vec![];
        d.on_level(Side::Bid, 400, 30, 5, 100, &mut out);
        assert_eq!(
            (out[0].kind, out[0].qty, out[0].resting),
            (MarkKind::Pulled, 25, Some(Side::Bid))
        );
        out.clear();
        d.on_trade(
            &Trade {
                venue: VenueId(2),
                recv_ms: 200,
                venue_ms: 200,
                price: 400,
                qty: 25,
                aggressor: Aggressor::Sell,
            },
            30,
        );
        d.on_level(Side::Bid, 400, 30, 5, 300, &mut out);
        assert!(
            out.iter().all(|m| m.kind != MarkKind::Pulled),
            "it traded, it was not pulled"
        );
    }

    // Neighbours average 10 (sum 40 over 4): a wall needs 50 or more.
    fn look(d: &mut WallDetector, qty: i64, now: i64, out: &mut Vec<Mark>) {
        d.observe(Side::Bid, 700, 0, qty, 40, 4, now, out);
    }

    #[test]
    fn wall_that_persists_marks_once() {
        let mut d = WallDetector::new(cfg(), VenueId(3));
        let mut out = vec![];
        look(&mut d, 60, 0, &mut out);
        look(&mut d, 60, 999, &mut out);
        assert!(out.is_empty(), "not held long enough");
        look(&mut d, 60, 1_000, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(
            (
                out[0].kind,
                out[0].price,
                out[0].qty,
                out[0].resting,
                out[0].venue,
                out[0].at_ms
            ),
            (
                MarkKind::Wall,
                700,
                60,
                Some(Side::Bid),
                Some(VenueId(3)),
                1_000
            )
        );
        // Still there: no duplicate.
        look(&mut d, 70, 5_000, &mut out);
        look(&mut d, 55, 20_000, &mut out);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn wall_pulled_early_does_not_mark() {
        let mut d = WallDetector::new(cfg(), VenueId(0));
        let mut out = vec![];
        look(&mut d, 60, 0, &mut out);
        look(&mut d, 49, 500, &mut out);
        look(&mut d, 60, 600, &mut out);
        look(&mut d, 60, 1_500, &mut out);
        assert!(
            out.is_empty(),
            "the clock restarted when it dropped below the threshold"
        );
        look(&mut d, 60, 1_600, &mut out);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn wall_refilled_after_a_pull_marks_again() {
        let mut d = WallDetector::new(cfg(), VenueId(0));
        let mut out = vec![];
        look(&mut d, 60, 0, &mut out);
        look(&mut d, 60, 1_000, &mut out);
        assert_eq!(out.len(), 1);
        look(&mut d, 0, 2_000, &mut out);
        assert!(d.candidates().is_empty());
        look(&mut d, 80, 3_000, &mut out);
        look(&mut d, 80, 4_000, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].at_ms, 4_000);
    }

    #[test]
    fn big_level_not_ratio_times_neighbours_is_no_wall() {
        let mut d = WallDetector::new(cfg(), VenueId(0));
        let mut out = vec![];
        look(&mut d, 49, 0, &mut out);
        look(&mut d, 49, 10_000, &mut out);
        // No neighbours at all is no wall either.
        d.observe(Side::Ask, 800, 0, 500, 0, 0, 0, &mut out);
        d.observe(Side::Ask, 800, 0, 500, 0, 0, 10_000, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn wall_stats_come_from_the_nearest_levels() {
        use crate::book::{BookSpec, SyncRule, VenueBook};
        use crate::types::{BookMsg, Level};
        let mut b = VenueBook::new(BookSpec {
            rule: SyncRule::FeedSequence,
            depth: None,
            price_decimals: 0,
            qty_decimals: 0,
        });
        let lv = |p, q| Level { price: p, qty: q };
        b.apply(BookMsg::Snapshot {
            seq: 1,
            bids: vec![lv(100, 5), lv(99, 6), lv(98, 7), lv(97, 8), lv(96, 90)],
            asks: vec![lv(101, 1)],
        });
        assert_eq!(neighbour_stats(&b, Side::Bid, 98, 1), (6 + 8, 2));
        assert_eq!(neighbour_stats(&b, Side::Bid, 100, 2), (6 + 7, 2));
        assert_eq!(neighbour_stats(&b, Side::Ask, 101, 3), (0, 0));
    }

    #[test]
    fn absorption_when_volume_does_not_move_price() {
        let mut d = AbsorptionDetector::new(cfg());
        let mut out = vec![];
        for i in 0..6 {
            d.on_trade(i * 100, 1000 + (i % 2), 10, Aggressor::Sell, &mut out);
        }
        assert_eq!(out.len(), 1);
        let m = out[0];
        assert_eq!(
            (m.kind, m.qty, m.price, m.resting, m.low, m.high),
            (MarkKind::Absorption, 50, 1000, Some(Side::Bid), 1000, 1001)
        );
        // Cooldown: no second mark in the same window.
        d.on_trade(600, 1000, 10, Aggressor::Sell, &mut out);
        assert_eq!(out.len(), 1);
        // Volume that moves price is not absorption.
        let mut d = AbsorptionDetector::new(cfg());
        let mut out = vec![];
        for i in 0..6 {
            d.on_trade(i * 100, 1000 - i * 2, 10, Aggressor::Sell, &mut out);
        }
        assert!(out.is_empty());
    }
}
