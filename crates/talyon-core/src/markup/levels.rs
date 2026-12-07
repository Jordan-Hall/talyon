//! Support/resistance zones: cluster swing prices that sit within `tolerance`
//! of each other; a zone spans the cluster's min..max and is scored by touch
//! count and recency. Whether it is currently support or resistance depends on
//! where price is now.

use super::swings::Swing;
use crate::model::{Bar, SymbolSpec};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub price: f64,
    pub lo: f64,
    pub hi: f64,
    pub touches: u32,
    pub last_index: usize,
    /// When the zone's earliest and latest pivots happened.
    ///
    /// Times, not bar indices: the chart pages older history in as you scroll
    /// back, which shifts every index but never a timestamp.
    pub first_time: i64,
    pub last_time: i64,
    /// "support" (below current price) or "resistance" (above)
    pub kind: String,
    pub score: f64,
}

pub fn levels(
    bars: &[Bar],
    swings: &[Swing],
    spec: &SymbolSpec,
    tolerance: f64,
    max: usize,
) -> Vec<Level> {
    if swings.is_empty() || bars.is_empty() {
        return vec![];
    }
    let tol = tolerance.max(spec.point);
    let mut pts: Vec<&Swing> = swings.iter().collect();
    pts.sort_by(|a, b| a.price.partial_cmp(&b.price).unwrap());
    let mut clusters: Vec<Vec<&Swing>> = Vec::new();
    for s in pts {
        match clusters.last_mut() {
            Some(c)
                if (s.price - c.last().unwrap().price).abs() <= tol
                    && (s.price - c[0].price).abs() <= 2.0 * tol =>
            {
                c.push(s)
            }
            _ => clusters.push(vec![s]),
        }
    }
    let n = bars.len() as f64;
    let mut out: Vec<Level> = clusters
        .into_iter()
        .map(|mut c| {
            let low = c.iter().map(|s| s.price).fold(f64::INFINITY, f64::min);
            let high = c.iter().map(|s| s.price).fold(f64::NEG_INFINITY, f64::max);
            // Equal-priced pivots still describe a visible zone, not a zero-height line.
            let pad = (tol * 0.25).max(spec.point);
            let lo = low - pad;
            let hi = high + pad;
            let last_index = c.iter().map(|s| s.index).max().unwrap_or(0);
            let first_time = c.iter().map(|s| s.time).min().unwrap_or(0);
            let last_time = c.iter().map(|s| s.time).max().unwrap_or(0);
            c.sort_by_key(|s| s.index);
            let mut previous = None;
            let touches = c
                .iter()
                .filter(|s| {
                    if previous.map_or(true, |index| s.index >= index + 3) {
                        previous = Some(s.index);
                        true
                    } else {
                        false
                    }
                })
                .count() as u32;
            let mid = spec.round_price((low + high) / 2.0);
            // A close inside the band tests the existing role. Only a close
            // outside the whole band changes it; crossing its midpoint does not.
            let support = bars
                .iter()
                .rev()
                .find_map(|bar| {
                    if bar.close > hi {
                        Some(true)
                    } else if bar.close < lo {
                        Some(false)
                    } else {
                        None
                    }
                })
                .unwrap_or(!c.last().unwrap().high);
            let recency = 1.0 - (bars.len() - 1 - last_index) as f64 / n;
            Level {
                price: mid,
                lo,
                hi,
                touches,
                last_index,
                first_time,
                last_time,
                kind: if support {
                    "support".into()
                } else {
                    "resistance".into()
                },
                score: touches as f64 + recency,
            }
        })
        .collect();
    out.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap());
    out.truncate(max);
    out.sort_by(|a, b| a.price.partial_cmp(&b.price).unwrap());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::swings::swings;
    use crate::markup::testbars::*;

    #[test]
    fn repeated_swing_prices_form_one_level_each() {
        // flat zigzag: highs all 105.5, lows all 99.5 (with wick)
        let bars = from_path(&zigzag(100.0, 1.0, 5, 5, 4));
        let sw = swings(&bars, 2, 2);
        let lv = levels(&bars, &sw, &SymbolSpec::xauusd(), 0.3, 8);
        assert_eq!(lv.len(), 2, "{lv:?}");
        assert_eq!(lv[0].kind, "support");
        assert_eq!(lv[1].kind, "resistance");
        assert!(lv[0].touches >= 3);
        assert!(lv[1].touches >= 3);
        assert!((lv[1].price - 105.3).abs() < 1e-9);
    }

    #[test]
    fn empty_inputs() {
        assert!(levels(&[], &[], &SymbolSpec::xauusd(), 1.0, 5).is_empty());
    }

    #[test]
    fn inside_zone_keeps_previous_role_and_pivots_have_width() {
        let mut bars = from_path(&[98., 100., 98., 99., 100., 100.1]);
        let sw: Vec<_> = [1, 4]
            .into_iter()
            .map(|index| Swing {
                index,
                time: bars[index].time,
                price: 100.,
                high: true,
                label: String::new(),
            })
            .collect();
        let lv = levels(&bars, &sw, &SymbolSpec::xauusd(), 1., 8);
        assert_eq!(lv[0].kind, "resistance"); // Above midpoint, still inside resistance.
        assert!(lv[0].lo < 100. && lv[0].hi > 100.);
        bars[5].close = 101.;
        assert_eq!(
            levels(&bars, &sw, &SymbolSpec::xauusd(), 1., 8)[0].kind,
            "support"
        );
        bars.push(Bar {
            time: bars[5].time + 60,
            close: 99.9,
            ..bars[5]
        });
        assert_eq!(
            levels(&bars, &sw, &SymbolSpec::xauusd(), 1., 8)[0].kind,
            "support"
        );
    }

    #[test]
    fn a_zone_spans_its_first_and_last_pivot() {
        // The chart draws the band from the zone's first pivot, so a zone that
        // formed an hour ago must not be painted across the whole session.
        let bars = from_path(&[100.; 12]);
        let sw: Vec<_> = [2, 5, 9]
            .into_iter()
            .map(|index| Swing {
                index,
                time: bars[index].time,
                price: 100.,
                high: true,
                label: String::new(),
            })
            .collect();
        let lv = &levels(&bars, &sw, &SymbolSpec::xauusd(), 1., 8)[0];
        assert_eq!(lv.first_time, bars[2].time);
        assert_eq!(lv.last_time, bars[9].time);
        assert!(lv.first_time < lv.last_time);
    }

    #[test]
    fn adjacent_pivots_are_one_visit() {
        let bars = from_path(&[100.; 12]);
        let sw: Vec<_> = [2, 3, 4, 8]
            .into_iter()
            .map(|index| Swing {
                index,
                time: bars[index].time,
                price: 100.,
                high: true,
                label: String::new(),
            })
            .collect();
        assert_eq!(
            levels(&bars, &sw, &SymbolSpec::xauusd(), 1., 8)[0].touches,
            2
        );
    }
}
