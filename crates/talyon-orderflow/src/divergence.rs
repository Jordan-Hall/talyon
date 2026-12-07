//! Price against delta: a new swing extreme that the order flow does not confirm.
//!
//! A swing high is a bar whose high is strictly above the highs of `pivot` bars
//! on each side (a swing low is the mirror). A bearish divergence is a swing
//! high above the previous swing high while the bar delta (buy - sell), or
//! failing that the session CVD, at the swing is lower than at the previous
//! one. Bullish is the mirror at swing lows.
//!
//! A swing needs `pivot` closed bars to its right, so the newest `pivot` bars
//! never produce a signal (no look-ahead). A bar with no high or low is never
//! a swing and never a neighbour of one.
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::footprint::BarView;

pub const DEFAULT_PIVOT: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Bull,
    Bear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Against {
    Delta,
    Cvd,
}

/// One divergence, reported at the swing bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Divergence {
    /// Index of the swing bar in the input slice.
    pub index: usize,
    pub kind: Kind,
    /// The swing's price: its high (bear) or low (bull).
    pub price: i64,
    /// The value that failed to confirm: the bar delta when `against` is
    /// `Delta`, the session CVD at the bar when it is `Cvd`.
    pub delta: i64,
    pub against: Against,
}

/// Divergences over `bars` (oldest first). `pivot` is clamped to at least 1.
pub fn find(bars: &[BarView], pivot: usize) -> Vec<Divergence> {
    let p = pivot.max(1);
    let mut out = Vec::new();
    if bars.len() < 2 * p + 1 {
        return out;
    }
    // Previous swing high / low: (price, bar delta, cvd).
    let mut prev_high: Option<(i64, i64, i64)> = None;
    let mut prev_low: Option<(i64, i64, i64)> = None;
    for i in p..bars.len() - p {
        let b = &bars[i];
        if let Some(h) = b.high {
            if (i - p..=i + p).all(|j| j == i || bars[j].high.is_some_and(|x| x < h)) {
                if let Some((ph, pd, pc)) = prev_high {
                    if h > ph {
                        // Bar delta is checked first; CVD only when delta confirms.
                        if b.delta < pd {
                            out.push(Divergence {
                                index: i,
                                kind: Kind::Bear,
                                price: h,
                                delta: b.delta,
                                against: Against::Delta,
                            });
                        } else if b.cvd < pc {
                            out.push(Divergence {
                                index: i,
                                kind: Kind::Bear,
                                price: h,
                                delta: b.cvd,
                                against: Against::Cvd,
                            });
                        }
                    }
                }
                prev_high = Some((h, b.delta, b.cvd));
            }
        }
        if let Some(l) = b.low {
            if (i - p..=i + p).all(|j| j == i || bars[j].low.is_some_and(|x| x > l)) {
                if let Some((pl, pd, pc)) = prev_low {
                    if l < pl {
                        if b.delta > pd {
                            out.push(Divergence {
                                index: i,
                                kind: Kind::Bull,
                                price: l,
                                delta: b.delta,
                                against: Against::Delta,
                            });
                        } else if b.cvd > pc {
                            out.push(Divergence {
                                index: i,
                                kind: Kind::Bull,
                                price: l,
                                delta: b.cvd,
                                against: Against::Cvd,
                            });
                        }
                    }
                }
                prev_low = Some((l, b.delta, b.cvd));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (high, low, delta, cvd) per bar.
    fn bars(x: &[(i64, i64, i64, i64)]) -> Vec<BarView> {
        x.iter()
            .map(|&(h, l, d, c)| BarView {
                start_ms: 0,
                dur_ms: 60_000,
                tick: 1,
                open: None,
                high: Some(h),
                low: Some(l),
                close: None,
                buy: 0,
                sell: 0,
                delta: d,
                cvd: c,
                trades: 0,
                levels: Vec::new(),
            })
            .collect()
    }

    /// Swing highs at 1 (12) and 4 (15); one swing low only, so no bull signal.
    fn bear(d1: i64, c1: i64, d4: i64, c4: i64) -> Vec<BarView> {
        bars(&[
            (10, 5, 0, 0),
            (12, 7, d1, c1),
            (10, 5, 0, 0),
            (11, 6, 0, 0),
            (15, 10, d4, c4),
            (11, 6, 0, 0),
            (10, 5, 0, 0),
        ])
    }

    #[test]
    fn bear_when_a_higher_high_has_lower_delta() {
        let d = find(&bear(50, 50, 20, 100), 1);
        assert_eq!(
            d,
            [Divergence {
                index: 4,
                kind: Kind::Bear,
                price: 15,
                delta: 20,
                against: Against::Delta
            }]
        );
    }

    #[test]
    fn bear_against_cvd_when_delta_confirms_but_cvd_does_not() {
        let d = find(&bear(20, 100, 50, 80), 1);
        assert_eq!(
            d,
            [Divergence {
                index: 4,
                kind: Kind::Bear,
                price: 15,
                delta: 80,
                against: Against::Cvd
            }]
        );
    }

    #[test]
    fn bull_when_a_lower_low_has_higher_delta() {
        // Swing lows at 1 (8) and 4 (5); one swing high only.
        let v = bars(&[
            (15, 10, 0, 0),
            (13, 8, -50, -50),
            (15, 10, 0, 0),
            (14, 9, 0, 0),
            (10, 5, -20, -100),
            (14, 9, 0, 0),
            (15, 10, 0, 0),
        ]);
        let d = find(&v, 1);
        assert_eq!(
            d,
            [Divergence {
                index: 4,
                kind: Kind::Bull,
                price: 5,
                delta: -20,
                against: Against::Delta
            }]
        );
    }

    #[test]
    fn new_high_with_higher_delta_and_cvd_is_no_signal() {
        assert!(find(&bear(20, 100, 50, 150), 1).is_empty());
    }

    #[test]
    fn equal_high_is_not_a_higher_high() {
        let v = bars(&[
            (10, 5, 0, 0),
            (12, 7, 50, 50),
            (10, 5, 0, 0),
            (11, 6, 0, 0),
            (12, 10, 20, 20),
            (11, 6, 0, 0),
            (10, 5, 0, 0),
        ]);
        assert!(find(&v, 1).is_empty());
    }

    #[test]
    fn too_few_bars_is_empty() {
        let v = bear(50, 50, 20, 100);
        assert!(find(&v[..2 * 3], 3).is_empty());
        assert!(find(&[], 3).is_empty());
        assert!(find(&v[..2], 1).is_empty());
    }

    #[test]
    fn the_newest_pivot_bars_never_signal() {
        let v = bear(50, 50, 20, 100);
        // The swing is bar 4: it needs one closed bar after it.
        assert!(find(&v[..5], 1).is_empty());
        assert_eq!(find(&v[..6], 1).len(), 1);
        for p in 1..=3 {
            for n in 0..=v.len() {
                for d in find(&v[..n], p) {
                    assert!(d.index + p < n, "pivot {p}, {n} bars, index {}", d.index);
                }
            }
        }
        // With pivot 2 the same swing (bar 4) has only bars 5 and 6 to its right, but
        // bar 1 does not have two bars to its left, so there is no pair of swings.
        assert!(find(&v, 2).is_empty());
    }
}
