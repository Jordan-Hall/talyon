//! Footprint bars: traded volume per price, split by aggressor, per venue.
//!
//! A bar keeps every venue apart, so a view for any choice of venues is a sum.
//! [`analyse`] turns a view into the cluster modes a client draws: buy × sell,
//! delta, volume, and diagonal imbalances with stacked runs.
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::fixed::floor_to;
use crate::types::{Aggressor, MAX_VENUES, PerVenue, VenueMask};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ohlc {
    pub open: i64,
    pub high: i64,
    pub low: i64,
    pub close: i64,
    pub open_ms: i64,
    pub close_ms: i64,
}

/// One bar as the engine builds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bar {
    pub start_ms: i64,
    pub dur_ms: i64,
    pub tick: i64,
    pub ohlc: PerVenue<Option<Ohlc>>,
    /// price → (buy per venue, sell per venue), in size units.
    pub levels: BTreeMap<i64, (PerVenue<i64>, PerVenue<i64>)>,
    /// Session delta per venue when the bar opened.
    pub cvd_open: PerVenue<i64>,
    pub trades: PerVenue<u32>,
}

impl Bar {
    pub fn new(start_ms: i64, dur_ms: i64, tick: i64, cvd_open: PerVenue<i64>) -> Self {
        Bar {
            start_ms,
            dur_ms,
            tick,
            ohlc: [None; MAX_VENUES],
            levels: BTreeMap::new(),
            cvd_open,
            trades: [0; MAX_VENUES],
        }
    }

    pub fn add(&mut self, venue: usize, price: i64, qty: i64, side: Aggressor, at_ms: i64) {
        let o = &mut self.ohlc[venue];
        match o {
            None => {
                *o = Some(Ohlc {
                    open: price,
                    high: price,
                    low: price,
                    close: price,
                    open_ms: at_ms,
                    close_ms: at_ms,
                })
            }
            Some(o) => {
                o.high = o.high.max(price);
                o.low = o.low.min(price);
                o.close = price;
                o.close_ms = at_ms;
            }
        }
        let e = self
            .levels
            .entry(floor_to(price, self.tick))
            .or_insert(([0; MAX_VENUES], [0; MAX_VENUES]));
        match side {
            Aggressor::Buy => e.0[venue] += qty,
            Aggressor::Sell => e.1[venue] += qty,
        }
        self.trades[venue] += 1;
    }

    /// This bar seen through a choice of venues.
    pub fn view(&self, mask: VenueMask) -> BarView {
        let mut open: Option<(i64, i64)> = None;
        let mut close: Option<(i64, i64)> = None;
        let (mut high, mut low) = (i64::MIN, i64::MAX);
        for v in 0..MAX_VENUES {
            if !mask.has(v) {
                continue;
            }
            if let Some(o) = self.ohlc[v] {
                // Earliest open, latest close; ties go to the lower venue number.
                if open.is_none_or(|(t, _)| o.open_ms < t) {
                    open = Some((o.open_ms, o.open));
                }
                if close.is_none_or(|(t, _)| o.close_ms > t) {
                    close = Some((o.close_ms, o.close));
                }
                high = high.max(o.high);
                low = low.min(o.low);
            }
        }
        let mut levels = Vec::new();
        let (mut buy, mut sell) = (0, 0);
        for (p, (b, s)) in &self.levels {
            let (b, s) = (mask.sum(b), mask.sum(s));
            if b == 0 && s == 0 {
                continue;
            }
            buy += b;
            sell += s;
            levels.push(FpCell {
                price: *p,
                buy: b,
                sell: s,
            });
        }
        let cvd_open = mask.sum(&self.cvd_open);
        BarView {
            start_ms: self.start_ms,
            dur_ms: self.dur_ms,
            tick: self.tick,
            open: open.map(|x| x.1),
            high: (high != i64::MIN).then_some(high),
            low: (low != i64::MAX).then_some(low),
            close: close.map(|x| x.1),
            buy,
            sell,
            delta: buy - sell,
            cvd: cvd_open + buy - sell,
            trades: mask.sum(&self.trades),
            levels,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FpCell {
    pub price: i64,
    pub buy: i64,
    pub sell: i64,
}

/// A bar for one choice of venues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarView {
    pub start_ms: i64,
    pub dur_ms: i64,
    pub tick: i64,
    pub open: Option<i64>,
    pub high: Option<i64>,
    pub low: Option<i64>,
    pub close: Option<i64>,
    pub buy: i64,
    pub sell: i64,
    pub delta: i64,
    /// Session cumulative delta at the bar's close.
    pub cvd: i64,
    pub trades: u32,
    /// Ascending price.
    pub levels: Vec<FpCell>,
}

/// Merge consecutive views into one longer bar (1-minute bars into 5, say).
/// `views` must be in time order; `tick` must be a multiple of theirs.
pub fn merge(views: &[BarView], start_ms: i64, dur_ms: i64, tick: i64) -> Option<BarView> {
    let first = views.iter().find(|v| v.open.is_some())?;
    let last = views.iter().rev().find(|v| v.close.is_some())?;
    let mut levels: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
    let (mut high, mut low, mut trades) = (i64::MIN, i64::MAX, 0u32);
    let (mut buy, mut sell) = (0, 0);
    for v in views {
        if let Some(h) = v.high {
            high = high.max(h);
        }
        if let Some(l) = v.low {
            low = low.min(l);
        }
        trades += v.trades;
        buy += v.buy;
        sell += v.sell;
        for c in &v.levels {
            let e = levels.entry(floor_to(c.price, tick)).or_default();
            e.0 += c.buy;
            e.1 += c.sell;
        }
    }
    Some(BarView {
        start_ms,
        dur_ms,
        tick,
        open: first.open,
        high: Some(high),
        low: Some(low),
        close: last.close,
        buy,
        sell,
        delta: buy - sell,
        cvd: views.last().map(|v| v.cvd).unwrap_or(0),
        trades,
        levels: levels
            .into_iter()
            .map(|(price, (buy, sell))| FpCell { price, buy, sell })
            .collect(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImbalanceConfig {
    /// Buy at a price against sell one tick below (and the mirror), as a
    /// ratio in percent: 300 means three to one.
    pub ratio_pct: u32,
    /// Ignore cells smaller than this (size units).
    pub min_qty: i64,
    /// Consecutive imbalances on one side that make a stack.
    pub stack: usize,
}

impl Default for ImbalanceConfig {
    fn default() -> Self {
        ImbalanceConfig {
            ratio_pct: 300,
            min_qty: 0,
            stack: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub price: i64,
    pub buy: i64,
    pub sell: i64,
    pub delta: i64,
    pub volume: i64,
    /// 1: buyers outweigh sellers diagonally; -1 the reverse; 0 neither.
    pub imbalance: i8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stack {
    pub side: Aggressor,
    pub low: i64,
    pub high: i64,
    pub levels: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Analysis {
    pub cells: Vec<Cell>,
    pub stacks: Vec<Stack>,
    /// The price with the most volume (the lowest one on a tie).
    pub poc: Option<i64>,
    pub max_volume: i64,
    pub max_abs_delta: i64,
    /// The bar's highest price row saw both buying and selling, so the
    /// auction there did not finish. A description of the bar, not a trade signal.
    pub unfinished_high: bool,
    /// The same at the lowest price row.
    pub unfinished_low: bool,
    /// Traded volume thins out row by row into the high: each of the top three
    /// rows has strictly less volume than the one below it (needs at least
    /// three rows). A description of the bar, not a trade signal.
    pub exhaustion_high: bool,
    /// The mirror at the low: volume thins out row by row into the lowest row.
    pub exhaustion_low: bool,
}

fn dominates(a: i64, b: i64, cfg: &ImbalanceConfig) -> bool {
    a > 0 && a >= cfg.min_qty && (a as i128) * 100 >= (b as i128) * cfg.ratio_pct as i128 && a > b
}

/// Cluster cells with diagonal imbalances: a buy imbalance at `p` when buys
/// at `p` are at least `ratio` times the sells at `p - tick`; a sell
/// imbalance at `p` when sells at `p` are at least `ratio` times the buys at
/// `p + tick`. Missing neighbours count as zero.
pub fn analyse(view: &BarView, cfg: &ImbalanceConfig) -> Analysis {
    let tick = view.tick.max(1);
    let get = |p: i64| -> (i64, i64) {
        view.levels
            .binary_search_by_key(&p, |c| c.price)
            .map(|i| (view.levels[i].buy, view.levels[i].sell))
            .unwrap_or((0, 0))
    };
    let mut cells = Vec::with_capacity(view.levels.len());
    let (mut poc, mut max_volume, mut max_abs_delta) = (None, 0, 0);
    for c in &view.levels {
        let buy_imb = dominates(c.buy, get(c.price - tick).1, cfg);
        let sell_imb = dominates(c.sell, get(c.price + tick).0, cfg);
        let imbalance = match (buy_imb, sell_imb) {
            (true, false) => 1,
            (false, true) => -1,
            _ => 0,
        };
        let volume = c.buy + c.sell;
        if volume > max_volume {
            max_volume = volume;
            poc = Some(c.price);
        }
        max_abs_delta = max_abs_delta.max((c.buy - c.sell).abs());
        cells.push(Cell {
            price: c.price,
            buy: c.buy,
            sell: c.sell,
            delta: c.buy - c.sell,
            volume,
            imbalance,
        });
    }
    let mut stacks = Vec::new();
    let mut i = 0;
    while i < cells.len() {
        let s = cells[i].imbalance;
        if s == 0 {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < cells.len()
            && cells[j + 1].imbalance == s
            && cells[j + 1].price == cells[j].price + tick
        {
            j += 1;
        }
        if j - i + 1 >= cfg.stack.max(1) {
            stacks.push(Stack {
                side: if s > 0 {
                    Aggressor::Buy
                } else {
                    Aggressor::Sell
                },
                low: cells[i].price,
                high: cells[j].price,
                levels: j - i + 1,
            });
        }
        i = j + 1;
    }
    let unfinished = |c: Option<&Cell>| c.map_or(false, |c| c.buy > 0 && c.sell > 0);
    let n = cells.len();
    let unfinished_high = unfinished(cells.last());
    let unfinished_low = unfinished(cells.first());
    let exhaustion_high = n >= 3
        && cells[n - 3].volume > cells[n - 2].volume
        && cells[n - 2].volume > cells[n - 1].volume;
    let exhaustion_low =
        n >= 3 && cells[2].volume > cells[1].volume && cells[1].volume > cells[0].volume;
    Analysis {
        cells,
        stacks,
        poc,
        max_volume,
        max_abs_delta,
        unfinished_high,
        unfinished_low,
        exhaustion_high,
        exhaustion_low,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn view(levels: Vec<(i64, i64, i64)>) -> BarView {
        BarView {
            start_ms: 0,
            dur_ms: 60_000,
            tick: 100,
            open: None,
            high: None,
            low: None,
            close: None,
            buy: 0,
            sell: 0,
            delta: 0,
            cvd: 0,
            trades: 0,
            levels: levels
                .into_iter()
                .map(|(price, buy, sell)| FpCell { price, buy, sell })
                .collect(),
        }
    }

    #[test]
    fn bar_keeps_venues_apart_and_views_sum_them() {
        let mut b = Bar::new(60_000, 60_000, 100, [10, -4, 0, 0]);
        b.add(0, 8_482_499, 5, Aggressor::Buy, 60_001);
        b.add(1, 8_482_550, 3, Aggressor::Sell, 60_002);
        b.add(0, 8_482_301, 2, Aggressor::Sell, 60_050);
        let all = b.view(VenueMask::ALL);
        assert_eq!(
            all.levels,
            vec![
                FpCell {
                    price: 8_482_300,
                    buy: 0,
                    sell: 2
                },
                FpCell {
                    price: 8_482_400,
                    buy: 5,
                    sell: 0
                },
                FpCell {
                    price: 8_482_500,
                    buy: 0,
                    sell: 3
                }
            ]
        );
        assert_eq!((all.buy, all.sell, all.delta, all.cvd), (5, 5, 0, 6));
        assert_eq!(
            (all.open, all.high, all.low, all.close),
            (
                Some(8_482_499),
                Some(8_482_550),
                Some(8_482_301),
                Some(8_482_301)
            )
        );
        let one = b.view(VenueMask(0b10));
        assert_eq!((one.buy, one.sell, one.cvd, one.trades), (0, 3, -7, 1));
        assert_eq!(one.open, Some(8_482_550));
    }

    #[test]
    fn diagonal_imbalances_and_stacks() {
        // price: buy, sell
        let v = view(vec![
            (100, 1, 10),
            (200, 40, 9),
            (300, 50, 2),
            (400, 30, 0),
            (500, 0, 0),
            (600, 0, 50),
        ]);
        let a = analyse(
            &v,
            &ImbalanceConfig {
                ratio_pct: 300,
                min_qty: 0,
                stack: 3,
            },
        );
        let imb: Vec<i8> = a.cells.iter().map(|c| c.imbalance).collect();
        // 200: buy 40 vs sell@100 = 10 → 4:1 buy. 300: 50 vs 9 → buy. 400: 30 vs 2 → buy.
        // 100: sell 10 vs buy@200 = 40 → no; buy 1 vs nothing below but 1 > 0 → buy imbalance.
        // 600: sell 50 vs buy@700 = 0 → sell imbalance.
        assert_eq!(imb, vec![1, 1, 1, 1, 0, -1]);
        assert_eq!(
            a.stacks,
            vec![Stack {
                side: Aggressor::Buy,
                low: 100,
                high: 400,
                levels: 4
            }]
        );
        assert_eq!(a.poc, Some(300));
        assert_eq!(a.max_abs_delta, 50);
        let strict = analyse(
            &v,
            &ImbalanceConfig {
                ratio_pct: 300,
                min_qty: 5,
                stack: 5,
            },
        );
        assert_eq!(strict.cells[0].imbalance, 0, "below min_qty");
        assert!(strict.stacks.is_empty());
    }

    #[test]
    fn unfinished_auction_needs_both_sides_at_the_extreme_row() {
        let cfg = ImbalanceConfig::default();
        let a = analyse(&view(vec![(100, 0, 5), (200, 3, 3), (300, 4, 2)]), &cfg);
        assert!(a.unfinished_high, "both sides traded at the high");
        assert!(!a.unfinished_low, "only sellers at the low");
        let b = analyse(&view(vec![(100, 2, 2), (200, 3, 3), (300, 0, 4)]), &cfg);
        assert!(!b.unfinished_high, "only sellers at the high");
        assert!(b.unfinished_low, "both sides traded at the low");
        let e = analyse(&view(vec![]), &cfg);
        assert!(!e.unfinished_high && !e.unfinished_low && !e.exhaustion_high && !e.exhaustion_low);
    }

    #[test]
    fn exhaustion_is_volume_falling_into_the_extreme() {
        let cfg = ImbalanceConfig::default();
        // volumes 30, 20, 10 going up: thins into the high.
        let a = analyse(
            &view(vec![(100, 5, 5), (200, 15, 15), (300, 10, 10), (400, 5, 5)]),
            &cfg,
        );
        assert!(a.exhaustion_high);
        assert!(!a.exhaustion_low, "volume rises away from the low");
        // volumes 10, 20, 30 going up: thins into the low.
        let b = analyse(&view(vec![(100, 5, 5), (200, 10, 10), (300, 15, 15)]), &cfg);
        assert!(b.exhaustion_low);
        assert!(!b.exhaustion_high);
        // one row rises: 30, 10, 20.
        let c = analyse(&view(vec![(100, 15, 15), (200, 5, 5), (300, 10, 10)]), &cfg);
        assert!(!c.exhaustion_high);
        // equal volume is not strictly falling.
        let d = analyse(&view(vec![(100, 10, 10), (200, 5, 5), (300, 5, 5)]), &cfg);
        assert!(!d.exhaustion_high);
        // fewer than three rows is never exhaustion.
        let one = analyse(&view(vec![(100, 5, 5)]), &cfg);
        let two = analyse(&view(vec![(100, 9, 9), (200, 1, 1)]), &cfg);
        assert!(!one.exhaustion_high && !one.exhaustion_low);
        assert!(!two.exhaustion_high && !two.exhaustion_low);
    }

    #[test]
    fn merging_bars_sums_levels_on_a_coarser_tick() {
        let a = BarView {
            open: Some(1),
            high: Some(5),
            low: Some(1),
            close: Some(4),
            buy: 3,
            sell: 1,
            delta: 2,
            cvd: 2,
            trades: 2,
            ..view(vec![(100, 3, 0), (200, 0, 1)])
        };
        let b = BarView {
            start_ms: 60_000,
            open: Some(4),
            high: Some(9),
            low: Some(0),
            close: Some(7),
            buy: 1,
            sell: 2,
            delta: -1,
            cvd: 1,
            trades: 1,
            ..view(vec![(300, 1, 2)])
        };
        let m = merge(&[a, b], 0, 120_000, 200).unwrap();
        assert_eq!(
            (m.open, m.high, m.low, m.close, m.cvd, m.trades),
            (Some(1), Some(9), Some(0), Some(7), 1, 3)
        );
        assert_eq!(
            m.levels,
            vec![
                FpCell {
                    price: 0,
                    buy: 3,
                    sell: 0
                },
                FpCell {
                    price: 200,
                    buy: 1,
                    sell: 3
                }
            ]
        );
    }
}
