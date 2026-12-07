//! Closed-bar three-candle FVGs, and close-confirmed inversions. Pure replayable state.
use crate::model::Bar;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FairValueGap {
    pub formed_at: i64,
    pub active_from: i64,
    pub lo: f64,
    pub hi: f64,
    pub bullish: bool,
    pub inverted: bool,
    pub fill_fraction: f64,
}

/// A Balanced Price Range (BPR): an existing FVG closed through (disrespected)
/// overlapped by a fresh opposing FVG formed during that displacement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BalancedPriceRange {
    pub formed_at: i64,
    pub lo: f64,
    pub hi: f64,
    pub bullish: bool,
}

/// Only active zones are returned; filled originals may invert within 200 bars.
///
/// `stale_bars` discards a gap price never came back for. Many intraday
/// traders treat an imbalance as dead if it is not retested within five to
/// seven candles, on the grounds that fresh structure has taken over. It
/// applies only to gaps with no fill at all: one price has already traded
/// into is being worked, however slowly, and its age is not the same claim.
/// Zero leaves every gap to the 200-bar expiry, and is the default.
pub fn gaps(
    bars: &[Bar],
    timeframe_seconds: i64,
    point: f64,
    stale_bars: usize,
) -> Vec<FairValueGap> {
    let mut zones: Vec<(usize, FairValueGap)> = Vec::new();
    for (i, bar) in bars.iter().enumerate() {
        zones.retain_mut(|(born, zone)| {
            if i - *born > 200 {
                return false;
            }
            // Never touched, and price has moved on. An inverted zone is
            // exempt: its clock restarted when it inverted, and that is
            // recorded in active_from rather than in `born`.
            if stale_bars > 0
                && !zone.inverted
                && zone.fill_fraction <= 0.0
                && i - *born > stale_bars
            {
                return false;
            }
            let broken = if zone.bullish {
                bar.close < zone.lo
            } else {
                bar.close > zone.hi
            };
            if broken {
                if zone.inverted {
                    return false;
                }
                zone.inverted = true;
                zone.bullish = !zone.bullish;
                zone.active_from = bar.time;
                zone.fill_fraction = 0.0;
                return true; // the inversion candle cannot also retest its new zone
            }
            let filled = if zone.bullish {
                (zone.hi - bar.low) / (zone.hi - zone.lo)
            } else {
                (bar.high - zone.lo) / (zone.hi - zone.lo)
            };
            zone.fill_fraction = zone.fill_fraction.max(filled.clamp(0.0, 1.0));
            true
        });
        if i < 2 || timeframe_seconds <= 0 {
            continue;
        }
        let first = &bars[i - 2];
        let middle = &bars[i - 1];
        // A weekend/session/data gap is not a three-consecutive-candle imbalance.
        if bar.time - middle.time != timeframe_seconds
            || middle.time - first.time != timeframe_seconds
        {
            continue;
        }
        let min_width = point.max(super::atr(&bars[..=i], 14) * 0.1);
        let candidate = if bar.low > first.high {
            Some((first.high, bar.low, true))
        } else if bar.high < first.low {
            Some((bar.high, first.low, false))
        } else {
            None
        };
        if let Some((lo, hi, bullish)) = candidate {
            if hi - lo >= min_width && hi > lo {
                zones.push((
                    i,
                    FairValueGap {
                        formed_at: bar.time,
                        active_from: bar.time,
                        lo,
                        hi,
                        bullish,
                        inverted: false,
                        fill_fraction: 0.0,
                    },
                ));
            }
        }
    }
    // Inversions remain valid until a close invalidates them, even after a wick retest.
    let mut out: Vec<_> = zones
        .into_iter()
        .rev()
        .map(|(_, z)| z)
        .filter(|z| z.inverted || z.fill_fraction < 1.0)
        .collect();
    let (mut fvgs, mut inverses) = (0, 0);
    out.retain(|z| {
        let count = if z.inverted { &mut inverses } else { &mut fvgs };
        *count += 1;
        *count <= 12
    });
    out
}

/// Active Balanced Price Ranges (BPRs): overlaps between a disrespected FVG and
/// a fresh opposite-side FVG created during the displacement through it.
pub fn balanced_price_ranges(
    bars: &[Bar],
    timeframe_seconds: i64,
    point: f64,
    stale_bars: usize,
) -> Vec<BalancedPriceRange> {
    let mut zones: Vec<(usize, FairValueGap)> = Vec::new();
    let mut inverted_recent: Vec<(usize, FairValueGap)> = Vec::new();
    let mut bprs: Vec<(usize, BalancedPriceRange)> = Vec::new();
    for (i, bar) in bars.iter().enumerate() {
        bprs.retain(|(born, b)| {
            if i - *born > 200 {
                return false;
            }
            if b.bullish {
                bar.close >= b.lo
            } else {
                bar.close <= b.hi
            }
        });
        inverted_recent.retain(|(inv_at, _)| i.saturating_sub(*inv_at) <= 4);
        zones.retain_mut(|(born, zone)| {
            if i - *born > 200 {
                return false;
            }
            if stale_bars > 0 && zone.fill_fraction <= 0.0 && i - *born > stale_bars {
                return false;
            }
            let broken = if zone.bullish {
                bar.close < zone.lo
            } else {
                bar.close > zone.hi
            };
            if broken {
                let mut inv = zone.clone();
                inv.inverted = true;
                inv.bullish = !inv.bullish;
                inv.active_from = bar.time;
                inverted_recent.push((i, inv));
                return false;
            }
            let filled = if zone.bullish {
                (zone.hi - bar.low) / (zone.hi - zone.lo)
            } else {
                (bar.high - zone.lo) / (zone.hi - zone.lo)
            };
            zone.fill_fraction = zone.fill_fraction.max(filled.clamp(0.0, 1.0));
            true
        });
        if i < 2 || timeframe_seconds <= 0 {
            continue;
        }
        let first = &bars[i - 2];
        let middle = &bars[i - 1];
        if bar.time - middle.time != timeframe_seconds
            || middle.time - first.time != timeframe_seconds
        {
            continue;
        }
        let min_width = point.max(super::atr(&bars[..=i], 14) * 0.1);
        let candidate = if bar.low > first.high {
            Some((first.high, bar.low, true))
        } else if bar.high < first.low {
            Some((bar.high, first.low, false))
        } else {
            None
        };
        if let Some((lo, hi, bullish)) = candidate {
            if hi - lo >= min_width && hi > lo {
                for (_, inv) in &inverted_recent {
                    if inv.bullish == bullish {
                        let olo = lo.max(inv.lo);
                        let ohi = hi.min(inv.hi);
                        if ohi > olo {
                            bprs.push((
                                i,
                                BalancedPriceRange {
                                    formed_at: bar.time,
                                    lo: olo,
                                    hi: ohi,
                                    bullish,
                                },
                            ));
                        }
                    }
                }
                zones.push((
                    i,
                    FairValueGap {
                        formed_at: bar.time,
                        active_from: bar.time,
                        lo,
                        hi,
                        bullish,
                        inverted: false,
                        fill_fraction: 0.0,
                    },
                ));
            }
        }
    }
    bprs.into_iter().rev().map(|(_, b)| b).take(12).collect()
}

/// Pure candle-based FVG order flow score over the last `lookback` bars:
/// +1 per respected bullish FVG or disrespected bearish FVG;
/// -1 per respected bearish FVG or disrespected bullish FVG.
pub fn fvg_order_flow(bars: &[Bar], timeframe_seconds: i64, point: f64, lookback: usize) -> i32 {
    if bars.len() < 4 || timeframe_seconds <= 0 || lookback == 0 {
        return 0;
    }
    let start_score = bars.len().saturating_sub(lookback);
    let mut zones: Vec<(usize, FairValueGap)> = Vec::new();
    let mut score: i32 = 0;
    for (i, bar) in bars.iter().enumerate() {
        zones.retain_mut(|(born, zone)| {
            if i - *born > 200 {
                return false;
            }
            let broken = if zone.bullish {
                bar.close < zone.lo
            } else {
                bar.close > zone.hi
            };
            if broken {
                if i >= start_score {
                    score += if zone.bullish { -1 } else { 1 };
                }
                return false;
            }
            let touched = bar.low <= zone.hi && bar.high >= zone.lo;
            if touched && zone.fill_fraction <= 0.0 && i >= start_score {
                let held = if zone.bullish {
                    bar.close > zone.lo && bar.close >= bar.open
                } else {
                    bar.close < zone.hi && bar.close <= bar.open
                };
                if held {
                    score += if zone.bullish { 1 } else { -1 };
                }
            }
            let filled = if zone.bullish {
                (zone.hi - bar.low) / (zone.hi - zone.lo)
            } else {
                (bar.high - zone.lo) / (zone.hi - zone.lo)
            };
            zone.fill_fraction = zone.fill_fraction.max(filled.clamp(0.0, 1.0));
            true
        });
        if i < 2 {
            continue;
        }
        let first = &bars[i - 2];
        let middle = &bars[i - 1];
        if bar.time - middle.time != timeframe_seconds
            || middle.time - first.time != timeframe_seconds
        {
            continue;
        }
        let min_width = point.max(super::atr(&bars[..=i], 14) * 0.1);
        let candidate = if bar.low > first.high {
            Some((first.high, bar.low, true))
        } else if bar.high < first.low {
            Some((bar.high, first.low, false))
        } else {
            None
        };
        if let Some((lo, hi, bullish)) = candidate {
            if hi - lo >= min_width && hi > lo {
                zones.push((
                    i,
                    FairValueGap {
                        formed_at: bar.time,
                        active_from: bar.time,
                        lo,
                        hi,
                        bullish,
                        inverted: false,
                        fill_fraction: 0.0,
                    },
                ));
            }
        }
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;
    fn b(i: i64, lo: f64, hi: f64, close: f64) -> Bar {
        Bar {
            time: i * 60,
            open: close,
            high: hi,
            low: lo,
            close,
            volume: 1.0,
        }
    }
    fn seed() -> Vec<Bar> {
        vec![
            b(0, 99., 100., 99.5),
            b(1, 100., 104., 103.),
            b(2, 102., 105., 104.),
        ]
    }
    #[test]
    fn gap_only_exists_after_third_bar_and_has_exact_wick_bounds() {
        let bars = seed();
        assert!(gaps(&bars[..2], 60, 0.01, 0).is_empty());
        let z = &gaps(&bars, 60, 0.01, 0)[0];
        assert_eq!(
            (z.lo, z.hi, z.formed_at, z.active_from),
            (100., 102., 120, 120)
        );
        assert!(z.bullish && !z.inverted);
    }
    #[test]
    fn wick_fill_is_not_an_inversion_but_a_close_through_is() {
        let mut bars = seed();
        bars.push(b(3, 99., 104., 101.));
        assert!(!gaps(&bars, 60, 0.01, 0).iter().any(|z| z.formed_at == 120));
        bars.push(b(4, 98., 102., 99.));
        let inverse = gaps(&bars, 60, 0.01, 0)
            .into_iter()
            .find(|z| z.formed_at == 120)
            .unwrap();
        assert!(inverse.inverted && !inverse.bullish);
        assert_eq!(inverse.active_from, 240);
        bars.push(b(5, 101., 104., 103.));
        assert!(!gaps(&bars, 60, 0.01, 0).iter().any(|z| z.formed_at == 120));
    }
    #[test]
    fn bearish_is_the_mirror_and_partial_fill_is_recorded() {
        let bars: Vec<_> = seed()
            .into_iter()
            .map(|b| Bar {
                high: 210. - b.low,
                low: 210. - b.high,
                open: 210. - b.open,
                close: 210. - b.close,
                ..b
            })
            .collect();
        let z = &gaps(&bars, 60, 0.01, 0)[0];
        assert!(!z.bullish);
        assert_eq!((z.lo, z.hi), (108., 110.));
        let mut bars = seed();
        bars.push(b(3, 101., 104., 103.));
        assert_eq!(
            gaps(&bars, 60, 0.01, 0)
                .iter()
                .find(|z| z.formed_at == 120)
                .unwrap()
                .fill_fraction,
            0.5
        );
    }
    #[test]
    fn missing_candles_do_not_form_gaps() {
        let mut bars = seed();
        bars[2].time += 60;
        assert!(gaps(&bars, 60, 0.01, 0).is_empty());
    }

    #[test]
    fn tiny_gaps_are_filtered_and_untouched_zones_expire() {
        let mut tiny = seed();
        tiny[2].low = 100.01;
        assert!(gaps(&tiny, 60, 0.01, 0).is_empty());
        let mut bars = seed();
        bars.extend((3..203).map(|i| b(i, 103., 105., 104.)));
        assert!(gaps(&bars, 60, 0.01, 0).iter().any(|z| z.formed_at == 120));
        bars.push(b(203, 103., 105., 104.));
        assert!(!gaps(&bars, 60, 0.01, 0).iter().any(|z| z.formed_at == 120));
    }

    #[test]
    fn an_untouched_gap_goes_stale_but_a_part_filled_one_does_not() {
        let mut bars = seed();
        // Price runs away upward and never comes back for the 100-102 gap.
        bars.extend((3..12).map(|i| b(i, 106., 108., 107.)));
        assert!(
            gaps(&bars, 60, 0.01, 0).iter().any(|z| z.formed_at == 120),
            "off by default"
        );
        assert!(
            !gaps(&bars, 60, 0.01, 5).iter().any(|z| z.formed_at == 120),
            "five candles and no retest"
        );
        assert!(
            gaps(&bars, 60, 0.01, 20).iter().any(|z| z.formed_at == 120),
            "still fresh at twenty"
        );

        // Same run, but price dipped into the gap once on the way.
        let mut touched = seed();
        touched.push(b(3, 101., 104., 103.));
        touched.extend((4..12).map(|i| b(i, 106., 108., 107.)));
        let z = gaps(&touched, 60, 0.01, 5)
            .into_iter()
            .find(|z| z.formed_at == 120);
        assert!(
            z.is_some(),
            "a gap price has traded into is being worked, not forgotten"
        );
        assert!(z.unwrap().fill_fraction > 0.0);
    }

    #[test]
    fn inverse_wick_retest_does_not_invalidate_it() {
        let mut bars = seed();
        bars.push(b(3, 98., 103., 99.));
        bars.push(b(4, 98., 103., 99.));
        let z = gaps(&bars, 60, 0.01, 0)
            .into_iter()
            .find(|z| z.formed_at == 120)
            .unwrap();
        assert!(z.inverted && !z.bullish);
        assert_eq!(z.fill_fraction, 1.);
        assert_eq!(z.active_from, 180);
    }

    #[test]
    fn bpr_requires_disrespected_fvg_and_overlapping_opposite_fvg() {
        // Bullish FVG 100..102 at bar 2, then impulsive drop closing below 100
        // and creating a bearish FVG that overlaps 100..102.
        let bars = vec![
            b(0, 99., 100., 99.5),
            b(1, 100., 104., 103.),
            b(2, 102., 105., 104.),   // bull FVG: 100..102
            b(3, 102.5, 104.5, 103.), // first bar of bearish FVG (low=102.5)
            b(4, 98., 103., 99.),     // closes below 100 -> disrespects bull FVG!
            b(5, 96., 101., 97.),     // bear FVG: 101..102.5 -> overlaps 100..102 at 101..102!
        ];
        let bprs = balanced_price_ranges(&bars, 60, 0.01, 0);
        assert_eq!(bprs.len(), 1);
        assert!(!bprs[0].bullish);
        assert!((bprs[0].lo - 101.0).abs() < 1e-9);
        assert!((bprs[0].hi - 102.0).abs() < 1e-9);
    }

    #[test]
    fn fvg_order_flow_scores_respect_and_disrespect() {
        let mut bars = seed(); // bull FVG 100..102
        // Retest and hold bullish FVG -> +1
        bars.push(Bar {
            time: 180,
            open: 102.5,
            high: 104.0,
            low: 101.0,
            close: 103.5,
            volume: 1.0,
        });
        assert!(fvg_order_flow(&bars, 60, 0.01, 10) > 0);
        // Now close below 100 -> disrespects bullish FVG -> drops back to 0
        bars.push(Bar {
            time: 240,
            open: 101.0,
            high: 101.5,
            low: 98.0,
            close: 99.0,
            volume: 1.0,
        });
        assert_eq!(fvg_order_flow(&bars, 60, 0.01, 10), 0);
    }
}
