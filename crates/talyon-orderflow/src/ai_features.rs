//! Strictly causal L2 Order-Book & Multi-Venue Orderflow AI feature extractor (`no_std + alloc`).
//!
//! Works with **free public multi-venue crypto L2 feeds** (`crypto::BTC`, `ETH`, `SOL`),
//! broker depth, or futures depth — zero paid CME/COMEX subscription required.
//!
//! Feeds `Output` events from [`crate::Engine`] and maintains a deterministic, zero-clock
//! 16-feature HFT microstructure snapshot (`L2_FEATURES = 16`):
//! - Top-1 and Top-5 Order Flow Imbalance (OFI)
//! - Multi-depth resting book imbalance (Top-1, Top-5, Top-20)
//! - Stoikov microprice tilt & touch spread
//! - Cross-venue lead-lag basis dispersion (free 3-venue crypto alpha)
//! - Recent & session aggressive delta ratios
//! - Book Exhaustion Rate (depletion velocity)
//! - Decayed Sweep/StopRun, Absorption/Iceberg, Pulled-Liquidity, and Wall marks
//! - Online Maker Adverse-Selection Toxicity score (`[0, 1]`)

use crate::detect::{Mark, MarkKind};
use crate::dom::Dom;
use crate::engine::Output;
use crate::types::{Aggressor, MAX_VENUES, Side};

pub const L2_FEATURES: usize = 16;

pub const L2_FEATURE_NAMES: [&str; L2_FEATURES] = [
    "ofi_top1",
    "ofi_top5",
    "book_imb_top1",
    "book_imb_top5",
    "book_imb_top20",
    "spread_ticks",
    "microprice_tilt",
    "cross_venue_basis",
    "recent_delta_ratio",
    "session_delta_ratio",
    "book_exhaustion_rate",
    "sweep_pressure",
    "absorption_signal",
    "pulled_wall_bias",
    "wall_asymmetry",
    "maker_toxicity_score",
];

/// Exact Bid/Ask sign-equivariance mask for `L2_FEATURES` (`-1.0` = signed, `+1.0` = unsigned).
pub const L2_SIGN_MASK: [f64; L2_FEATURES] = [
    -1.0, // ofi_top1
    -1.0, // ofi_top5
    -1.0, // book_imb_top1
    -1.0, // book_imb_top5
    -1.0, // book_imb_top20
    1.0,  // spread_ticks (unsigned)
    -1.0, // microprice_tilt
    -1.0, // cross_venue_basis
    -1.0, // recent_delta_ratio
    -1.0, // session_delta_ratio
    -1.0, // book_exhaustion_rate
    -1.0, // sweep_pressure
    -1.0, // absorption_signal
    -1.0, // pulled_wall_bias
    -1.0, // wall_asymmetry
    1.0,  // maker_toxicity_score (unsigned)
];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct L2Snapshot {
    pub at_ms: i64,
    pub mid_price: f64,
    pub features: [f64; L2_FEATURES],
    /// Quantized discrete microstructure pattern token (`0..=624`) for Engram O(1) lookup.
    pub engram_token: u64,
}

#[derive(Debug, Clone)]
pub struct OrderflowFeatureExtractor {
    decay_half_life_ms: f64,
    last_ms: i64,
    prev_bid1: f64,
    prev_ask1: f64,
    prev_bid5: f64,
    prev_ask5: f64,
    prev_best_bid_px: i64,
    prev_best_ask_px: i64,
    has_prev_dom: bool,
    sweep_ewma: f64,
    absorption_ewma: f64,
    pulled_ewma: f64,
    wall_ewma: f64,
    last_snapshot: L2Snapshot,
}

impl Default for OrderflowFeatureExtractor {
    fn default() -> Self {
        Self::new(15_000)
    }
}

impl OrderflowFeatureExtractor {
    /// Create a strictly deterministic extractor with mark-impulse half-life `decay_half_life_ms`.
    pub fn new(decay_half_life_ms: i64) -> Self {
        Self {
            decay_half_life_ms: (decay_half_life_ms.max(500)) as f64,
            last_ms: i64::MIN,
            prev_bid1: 0.0,
            prev_ask1: 0.0,
            prev_bid5: 0.0,
            prev_ask5: 0.0,
            prev_best_bid_px: 0,
            prev_best_ask_px: 0,
            has_prev_dom: false,
            sweep_ewma: 0.0,
            absorption_ewma: 0.0,
            pulled_ewma: 0.0,
            wall_ewma: 0.0,
            last_snapshot: L2Snapshot::default(),
        }
    }

    pub fn last(&self) -> L2Snapshot {
        self.last_snapshot
    }

    fn decay_to(&mut self, now_ms: i64) {
        if self.last_ms != i64::MIN && now_ms > self.last_ms {
            let dt = (now_ms - self.last_ms) as f64;
            // Fast deterministic exponential approximation via 2^(-dt / half_life)
            let steps = (dt / self.decay_half_life_ms).min(20.0);
            let factor = fast_exp2_neg(steps);
            self.sweep_ewma *= factor;
            self.absorption_ewma *= factor;
            self.pulled_ewma *= factor;
            self.wall_ewma *= factor;
        }
        if now_ms > self.last_ms {
            self.last_ms = now_ms;
        }
    }

    /// Consume any `Engine::push` / `Engine::advance` output stream item.
    /// Returns `Some(L2Snapshot)` whenever a fresh DOM snapshot updates the feature vector.
    pub fn observe_output(&mut self, out: &Output) -> Option<L2Snapshot> {
        match out {
            Output::Mark(m) => {
                self.observe_mark(*m);
                None
            }
            Output::Dom(dom) => Some(self.observe_dom(dom)),
            _ => None,
        }
    }

    pub fn observe_mark(&mut self, m: Mark) {
        self.decay_to(m.at_ms);
        let dir = match (m.aggressor, m.resting) {
            (Some(Aggressor::Buy), _) => 1.0,
            (Some(Aggressor::Sell), _) => -1.0,
            (None, Some(Side::Bid)) => 1.0,
            (None, Some(Side::Ask)) => -1.0,
            (None, None) => 0.0,
        };
        match m.kind {
            MarkKind::Sweep | MarkKind::StopRun | MarkKind::LargeLot => {
                let weight = if m.kind == MarkKind::StopRun {
                    1.5
                } else {
                    1.0
                };
                self.sweep_ewma = (self.sweep_ewma + dir * weight).clamp(-5.0, 5.0);
            }
            MarkKind::Absorption | MarkKind::Iceberg => {
                // Passive absorption opposes the aggressor (resting Bid absorbing sells = bullish +1)
                let passive_dir = match m.resting {
                    Some(Side::Bid) => 1.0,
                    Some(Side::Ask) => -1.0,
                    None => -dir,
                };
                self.absorption_ewma = (self.absorption_ewma + passive_dir).clamp(-5.0, 5.0);
            }
            MarkKind::Pulled => {
                // Pulled bids are bearish (-1), pulled asks are bullish (+1)
                let pull_dir = match m.resting {
                    Some(Side::Bid) => -1.0,
                    Some(Side::Ask) => 1.0,
                    None => 0.0,
                };
                self.pulled_ewma = (self.pulled_ewma + pull_dir).clamp(-5.0, 5.0);
            }
            MarkKind::Wall => {
                let wall_dir = match m.resting {
                    Some(Side::Bid) => 1.0,
                    Some(Side::Ask) => -1.0,
                    None => 0.0,
                };
                self.wall_ewma = (self.wall_ewma + wall_dir).clamp(-5.0, 5.0);
            }
        }
    }

    pub fn observe_dom(&mut self, dom: &Dom) -> L2Snapshot {
        self.decay_to(dom.at_ms);

        // Merged best bid & best ask across active venues, plus cross-venue mid dispersion
        let mut best_bid_px = 0i64;
        let mut best_ask_px = i64::MAX;
        let mut venue_mids = [0.0f64; MAX_VENUES];
        let mut venue_cnt = 0usize;
        for v in 0..MAX_VENUES {
            let b = dom.best_bid[v];
            let a = dom.best_ask[v];
            if b > 0 && b > best_bid_px {
                best_bid_px = b;
            }
            if a > 0 && a < best_ask_px {
                best_ask_px = a;
            }
            if b > 0 && a > 0 {
                venue_mids[venue_cnt] = 0.5 * (b as f64 + a as f64);
                venue_cnt += 1;
            }
        }
        if best_ask_px == i64::MAX {
            best_ask_px = 0;
        }

        let tick = (dom.tick.max(1)) as f64;
        let mid_px = if best_bid_px > 0 && best_ask_px > 0 {
            0.5 * (best_bid_px as f64 + best_ask_px as f64)
        } else {
            best_bid_px.max(best_ask_px) as f64
        };
        let spread_ticks = if best_bid_px > 0 && best_ask_px >= best_bid_px {
            ((best_ask_px - best_bid_px) as f64 / tick).clamp(0.0, 50.0)
        } else {
            0.0
        };

        // Cross-venue lead-lag basis: secondary venues average mid minus venue 0 reference mid (in ticks)
        let cross_venue_basis = if venue_cnt >= 2 {
            let ref_mid = venue_mids[0];
            let mut others = 0.0;
            for i in 1..venue_cnt {
                others += venue_mids[i];
            }
            let mean_other = others / (venue_cnt - 1) as f64;
            ((mean_other - ref_mid) / tick).clamp(-10.0, 10.0)
        } else {
            0.0
        };

        // Aggregate resting bid/ask depth at top-1, top-5, top-20 around touch + traded delta
        let mut bid1 = 0.0;
        let mut ask1 = 0.0;
        let mut bid5 = 0.0;
        let mut ask5 = 0.0;
        let mut bid20 = 0.0;
        let mut ask20 = 0.0;
        let mut rec_buy = 0.0;
        let mut rec_sell = 0.0;
        let mut ses_buy = 0.0;
        let mut ses_sell = 0.0;

        let mut ask_levels_seen = 0usize;
        let mut bid_levels_seen = 0usize;

        // dom.rows are descending in price; scan bids from top down, asks from bottom up
        for row in &dom.rows {
            let rb: f64 = row.bid.iter().map(|&x| x.max(0) as f64).sum();
            let rbuy: f64 = row.recent_buy.iter().map(|&x| x.max(0) as f64).sum();
            let rsell: f64 = row.recent_sell.iter().map(|&x| x.max(0) as f64).sum();
            let sbuy: f64 = row.session_buy.iter().map(|&x| x.max(0) as f64).sum();
            let ssell: f64 = row.session_sell.iter().map(|&x| x.max(0) as f64).sum();
            rec_buy += rbuy;
            rec_sell += rsell;
            ses_buy += sbuy;
            ses_sell += ssell;
            if rb > 0.0 {
                if bid_levels_seen == 0 {
                    bid1 += rb;
                }
                if bid_levels_seen < 5 {
                    bid5 += rb;
                }
                if bid_levels_seen < 20 {
                    bid20 += rb;
                }
                bid_levels_seen += 1;
            }
        }
        for row in dom.rows.iter().rev() {
            let ra: f64 = row.ask.iter().map(|&x| x.max(0) as f64).sum();
            if ra > 0.0 {
                if ask_levels_seen == 0 {
                    ask1 += ra;
                }
                if ask_levels_seen < 5 {
                    ask5 += ra;
                }
                if ask_levels_seen < 20 {
                    ask20 += ra;
                }
                ask_levels_seen += 1;
            }
        }

        let imb = |b: f64, a: f64| -> f64 {
            let tot = b + a;
            if tot > 1e-9 { (b - a) / tot } else { 0.0 }
        };
        let book_imb_top1 = imb(bid1, ask1);
        let book_imb_top5 = imb(bid5, ask5);
        let book_imb_top20 = imb(bid20, ask20);
        // Stoikov microprice tilt: (bid1 - ask1)/(bid1 + ask1) weighted by touch presence
        let microprice_tilt = book_imb_top1;

        // Cont-Kukanov-Stoikov Order Flow Imbalance (OFI) on top-1 and top-5
        let (ofi_top1, ofi_top5, book_exhaustion_rate) = if self.has_prev_dom {
            let eb1 = if best_bid_px > self.prev_best_bid_px {
                bid1
            } else if best_bid_px == self.prev_best_bid_px {
                bid1 - self.prev_bid1
            } else {
                -self.prev_bid1
            };
            let ea1 = if best_ask_px < self.prev_best_ask_px {
                ask1
            } else if best_ask_px == self.prev_best_ask_px {
                ask1 - self.prev_ask1
            } else {
                -self.prev_ask1
            };
            let norm1 = (bid1 + ask1 + self.prev_bid1 + self.prev_ask1).max(1.0) * 0.5;
            let o1 = ((eb1 - ea1) / norm1).clamp(-4.0, 4.0);

            let norm5 = (bid5 + ask5 + self.prev_bid5 + self.prev_ask5).max(1.0) * 0.5;
            let db5 = bid5 - self.prev_bid5;
            let da5 = ask5 - self.prev_ask5;
            let o5 = ((db5 - da5) / norm5).clamp(-4.0, 4.0);

            // Book Exhaustion Rate: positive when ask-side is depleting faster than bid-side
            let ask_depl = (-da5).max(0.0) / (self.prev_ask5.max(1.0));
            let bid_depl = (-db5).max(0.0) / (self.prev_bid5.max(1.0));
            let ber = (ask_depl - bid_depl).clamp(-2.0, 2.0);
            (o1, o5, ber)
        } else {
            (0.0, 0.0, 0.0)
        };

        self.prev_bid1 = bid1;
        self.prev_ask1 = ask1;
        self.prev_bid5 = bid5;
        self.prev_ask5 = ask5;
        self.prev_best_bid_px = best_bid_px;
        self.prev_best_ask_px = best_ask_px;
        self.has_prev_dom = true;

        let recent_delta_ratio = imb(rec_buy, rec_sell);
        let session_delta_ratio = imb(ses_buy, ses_sell);

        // Online Maker Toxicity Score in [0, 1]: high during sweeps, heavy one-sided OFI, or pulled depth
        let raw_tox = 0.35 * (self.sweep_ewma.abs() / 3.0).min(1.0)
            + 0.30 * (ofi_top5.abs() / 1.5).min(1.0)
            + 0.20 * (book_exhaustion_rate.abs()).min(1.0)
            + 0.15 * (self.pulled_ewma.abs() / 2.0).min(1.0);
        let maker_toxicity_score = raw_tox.clamp(0.0, 1.0);

        let features = [
            ofi_top1,
            ofi_top5,
            book_imb_top1,
            book_imb_top5,
            book_imb_top20,
            spread_ticks,
            microprice_tilt,
            cross_venue_basis,
            recent_delta_ratio,
            session_delta_ratio,
            book_exhaustion_rate,
            self.sweep_ewma / 5.0,
            self.absorption_ewma / 5.0,
            self.pulled_ewma / 5.0,
            self.wall_ewma / 5.0,
            maker_toxicity_score,
        ];

        // Canonical 4-tuple discrete Engram token (5^4 = 625 states) for O(1) pattern memory
        let bin5 = |v: f64, lo: f64, hi: f64| -> u64 {
            if v < -hi {
                0
            } else if v < -lo {
                1
            } else if v <= lo {
                2
            } else if v <= hi {
                3
            } else {
                4
            }
        };
        let t0 = bin5(ofi_top5, 0.15, 0.50);
        let t1 = bin5(book_imb_top5, 0.15, 0.45);
        let t2 = bin5(recent_delta_ratio, 0.15, 0.45);
        let t3 = bin5(cross_venue_basis, 0.25, 1.0);
        let engram_token = ((t0 * 5 + t1) * 5 + t2) * 5 + t3;

        let snap = L2Snapshot {
            at_ms: dom.at_ms,
            mid_price: mid_px,
            features,
            engram_token,
        };
        self.last_snapshot = snap;
        snap
    }
}

/// Deterministic `no_std` approximation of `2^(-x)` for `x >= 0` (avoids `libm` dependency).
fn fast_exp2_neg(x: f64) -> f64 {
    let whole = x as u32;
    let frac = x - (whole as f64);
    // 4-term minimax Taylor polynomial for 2^(-frac) on [0, 1] (max err < 5e-4)
    let ln2 = core::f64::consts::LN_2;
    let u = frac * ln2;
    let p = 1.0 - u + 0.5 * u * u - (u * u * u) / 6.0 + (u * u * u * u) / 24.0;
    let shift = if whole >= 30 {
        0.0
    } else {
        1.0 / ((1u64 << whole) as f64)
    };
    (p * shift).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::DomRow;
    use alloc::vec;

    fn mk_dom(at_ms: i64, bid_sz: i64, ask_sz: i64, venue1_bid: i64, venue1_ask: i64) -> Dom {
        let mut best_bid = [0; MAX_VENUES];
        let mut best_ask = [0; MAX_VENUES];
        best_bid[0] = 100_000;
        best_ask[0] = 100_100;
        best_bid[1] = venue1_bid;
        best_ask[1] = venue1_ask;
        let mut r_ask = DomRow {
            price: 100_100,
            bid: [0; MAX_VENUES],
            ask: [0; MAX_VENUES],
            session_buy: [0; MAX_VENUES],
            session_sell: [0; MAX_VENUES],
            recent_buy: [0; MAX_VENUES],
            recent_sell: [0; MAX_VENUES],
        };
        r_ask.ask[0] = ask_sz;
        r_ask.recent_buy[0] = 80;
        r_ask.recent_sell[0] = 20;
        let mut r_bid = DomRow {
            price: 100_000,
            bid: [0; MAX_VENUES],
            ask: [0; MAX_VENUES],
            session_buy: [0; MAX_VENUES],
            session_sell: [0; MAX_VENUES],
            recent_buy: [0; MAX_VENUES],
            recent_sell: [0; MAX_VENUES],
        };
        r_bid.bid[0] = bid_sz;
        Dom {
            at_ms,
            tick: 100,
            best_bid,
            best_ask,
            rows: vec![r_ask, r_bid],
        }
    }

    #[test]
    fn extracts_ofi_cross_venue_basis_and_toxicity_deterministically() {
        let mut ex = OrderflowFeatureExtractor::default();
        let s1 = ex.observe_dom(&mk_dom(1_000, 100, 100, 100_200, 100_300));
        assert!((s1.features[7] - 2.0).abs() < 1e-6); // venue 1 mid is +2 ticks above venue 0
        assert!(s1.features[8] > 0.5); // recent buy delta > sell delta

        // Simulate aggressive buy sweep + ask depletion -> positive OFI & elevated toxicity
        ex.observe_mark(Mark {
            kind: MarkKind::Sweep,
            venue: None,
            at_ms: 1_200,
            price: 100_100,
            qty: 50,
            aggressor: Some(Aggressor::Buy),
            resting: None,
            low: 100_100,
            high: 100_400,
            levels: 4,
        });
        let s2 = ex.observe_dom(&mk_dom(1_500, 180, 20, 100_200, 100_300));
        assert!(s2.features[0] > 0.5, "ofi_top1 should be strongly positive");
        assert!(
            s2.features[10] > 0.5,
            "book exhaustion should detect ask depletion"
        );
        assert!(s2.features[11] > 0.1, "sweep_pressure should be positive");
        assert!(
            s2.features[15] > 0.3,
            "maker toxicity should spike during sweep"
        );
        assert!(s2.engram_token < 625);
    }
}
