//! Trend-line candidates: every pair of recent swing lows defines a support
//! line, every pair of swing highs a resistance line. Each is scored by how
//! often price touched it and how often it was closed through, then handed
//! to the ranker for the final ordering.

use super::swings::Swing;
use crate::model::Bar;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrendLine {
    pub t1: i64,
    pub p1: f64,
    pub t2: i64,
    pub p2: f64,
    pub i1: usize,
    pub i2: usize,
    pub touches: u32,
    pub violations: u32,
    /// First close through the line; retained for one bar for breakout strategies.
    #[serde(default)]
    pub broken_at: Option<i64>,
    /// "support" or "resistance"
    pub kind: String,
    pub score: f64,
    /// Ranker features: [touches, violations, span_frac, recency_frac, slope_atr, is_support]
    pub features: Vec<f64>,
}

impl TrendLine {
    pub fn value_at(&self, index: f64) -> f64 {
        let dx = (self.i2 as f64 - self.i1 as f64).max(1.0);
        self.p1 + (self.p2 - self.p1) * (index - self.i1 as f64) / dx
    }
}

const MAX_SWINGS: usize = 14;

pub fn trend_lines(
    bars: &[Bar],
    swings: &[Swing],
    atr: f64,
    max_candidates: usize,
) -> Vec<TrendLine> {
    if bars.len() < 3 || !atr.is_finite() || atr <= 0.0 || max_candidates == 0 {
        return vec![];
    }
    let tol = atr * 0.25;
    let mut out = Vec::new();
    for is_support in [true, false] {
        let pts: Vec<&Swing> = swings.iter().filter(|s| s.high != is_support).collect();
        let pts = if pts.len() > MAX_SWINGS {
            &pts[pts.len() - MAX_SWINGS..]
        } else {
            &pts[..]
        };
        for a in 0..pts.len() {
            for b in a + 1..pts.len() {
                let (s1, s2) = (pts[a], pts[b]);
                if s2.index <= s1.index {
                    continue;
                }
                let mut line = TrendLine {
                    t1: s1.time,
                    p1: s1.price,
                    t2: s2.time,
                    p2: s2.price,
                    i1: s1.index,
                    i2: s2.index,
                    touches: 0,
                    violations: 0,
                    broken_at: None,
                    kind: if is_support {
                        "support".into()
                    } else {
                        "resistance".into()
                    },
                    score: 0.0,
                    features: vec![],
                };
                let mut last_touch = s1.index;
                // Count independent confirmed pivots, not adjacent candles
                // sitting near the same line during one visit.
                let mut confirmations = 0u32;
                let mut previous_touch = None;
                for s in pts.iter().filter(|s| s.index >= s1.index) {
                    if (s.price - line.value_at(s.index as f64)).abs() <= tol
                        && previous_touch.map_or(true, |index| s.index >= index + 3)
                    {
                        line.touches += 1;
                        last_touch = s.index;
                        previous_touch = Some(s.index);
                        if s.index != s1.index && s.index != s2.index {
                            confirmations += 1;
                        }
                    }
                }
                for (i, bar) in bars.iter().enumerate().skip(s1.index) {
                    let v = line.value_at(i as f64);
                    let close = bar.close;
                    let broke = if is_support {
                        close < v - tol
                    } else {
                        close > v + tol
                    };
                    if broke {
                        line.violations += 1;
                        line.broken_at.get_or_insert(bar.time);
                    }
                }
                // A line drawn through two points passes through both of them, so
                // the anchors prove nothing on their own -- every pair of swings
                // would otherwise qualify. It is a line once price has respected
                // it somewhere it was not forced to.
                if confirmations == 0 || line.touches < 3 {
                    continue;
                }
                // ...and price must not have traded through it on the way.
                //
                // Violations above are counted on the close, which is right for
                // deciding a line has broken: a wick through and back has not
                // ended anything. But it is the wrong question for whether the
                // line existed at all. The chart draws these against the wicks,
                // so a support line with lows $7 underneath it is drawn through
                // solid candles and reads as a mistake, which is exactly what it
                // is. A line only describes a boundary if nothing crossed it
                // between the two points that define it.
                let pierced = bars[s1.index..=s2.index]
                    .iter()
                    .enumerate()
                    .any(|(offset, bar)| {
                        let v = line.value_at((s1.index + offset) as f64);
                        if is_support {
                            bar.low < v - tol
                        } else {
                            bar.high > v + tol
                        }
                    });
                if pierced {
                    continue;
                }
                // Expire old breaks. Keep only a break on the latest closed
                // candle so TrendLineBreak can still detect that fresh cross.
                if line
                    .broken_at
                    .is_some_and(|time| time != bars.last().unwrap().time)
                {
                    continue;
                }
                let n = bars.len() as f64;
                let span_frac = (s2.index - s1.index) as f64 / n;
                let recency_frac = 1.0 - (bars.len() - 1 - last_touch) as f64 / n;
                let slope_atr = (s2.price - s1.price) / (s2.index - s1.index) as f64 / atr;
                line.features = vec![
                    line.touches as f64,
                    line.violations as f64,
                    span_frac,
                    recency_frac,
                    slope_atr,
                    if is_support { 1.0 } else { 0.0 },
                ];
                line.score = line.touches as f64 - 2.0 * line.violations as f64 + recency_frac;
                out.push(line);
            }
        }
    }
    out.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    // Different anchor pairs along the same run of swings describe the same
    // line. Without this the shortlist fills up with one line found six ways,
    // and the chart shows a smear instead of the two or three lines that matter.
    let right = bars.len().saturating_sub(1) as f64;
    let span = bars.len().max(1) as f64;
    let slope = |l: &TrendLine| (l.p2 - l.p1) / (l.i2 as f64 - l.i1 as f64).max(1.0);
    let mut kept: Vec<TrendLine> = Vec::new();
    for l in out {
        let same = kept.iter().any(|k| {
            k.kind == l.kind
                && (k.value_at(right) - l.value_at(right)).abs() <= tol
                && (slope(k) - slope(&l)).abs() * span <= tol * 4.0
        });
        if !same {
            kept.push(l);
        }
        if kept.len() >= max_candidates {
            break;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::swings::swings;
    use crate::markup::testbars::*;

    #[test]
    fn ascending_channel_has_clean_support() {
        // rising zigzag: lows at 100, 103, 106, ... (each cycle +3 net)
        let path = zigzag(100.0, 1.0, 6, 3, 6);
        let bars = from_path(&path);
        let sw = swings(&bars, 2, 2);
        let atr = crate::markup::atr(&bars, 14);
        let lines = trend_lines(&bars, &sw, atr, 50);
        let best_support = lines
            .iter()
            .filter(|l| l.kind == "support")
            .max_by(|a, b| a.score.partial_cmp(&b.score).unwrap())
            .unwrap();
        assert!(best_support.touches >= 3, "{best_support:?}");
        assert_eq!(best_support.violations, 0, "{best_support:?}");
        assert!(best_support.p2 > best_support.p1);
        assert_eq!(best_support.features.len(), 6);
        let best_res = lines
            .iter()
            .filter(|l| l.kind == "resistance")
            .max_by(|a, b| a.score.partial_cmp(&b.score).unwrap())
            .unwrap();
        assert!(best_res.touches >= 3);
    }

    #[test]
    fn price_trading_through_a_line_disqualifies_it() {
        // Two clean lows to anchor a support line, and one bar between them
        // that trades well below it. Closes stay above, so the close-based
        // violation count sees nothing -- but the chart would draw the line
        // straight through that candle's wick.
        let mut bars = from_path(&zigzag(100.0, 1.0, 6, 3, 6));
        let sw = swings(&bars, 2, 2);
        let atr = crate::markup::atr(&bars, 14);
        let before = trend_lines(&bars, &sw, atr, 50);
        let support = before
            .iter()
            .find(|l| l.kind == "support")
            .expect("a support line to spoil");
        let (i1, i2) = (support.i1, support.i2);
        let mid = (i1 + i2) / 2;
        let under = support.value_at(mid as f64) - 5.0 * atr;
        bars[mid].low = under;

        let after = trend_lines(&bars, &sw, atr, 50);
        assert!(
            !after
                .iter()
                .any(|l| l.kind == "support" && l.i1 == i1 && l.i2 == i2),
            "kept a support line with a low {under:.2} beneath it",
        );
    }

    #[test]
    fn a_wick_within_tolerance_still_counts_as_a_touch() {
        // The point is not to demand perfection: a line nudged by less than the
        // tolerance is still the line, or nothing would ever qualify.
        let mut bars = from_path(&zigzag(100.0, 1.0, 6, 3, 6));
        let sw = swings(&bars, 2, 2);
        let atr = crate::markup::atr(&bars, 14);
        let support = trend_lines(&bars, &sw, atr, 50)
            .into_iter()
            .find(|l| l.kind == "support")
            .unwrap();
        let mid = (support.i1 + support.i2) / 2;
        bars[mid].low = support.value_at(mid as f64) - atr * 0.1;
        assert!(
            trend_lines(&bars, &sw, atr, 50)
                .iter()
                .any(|l| l.kind == "support" && l.i1 == support.i1 && l.i2 == support.i2),
            "a wick inside the tolerance should not disqualify the line",
        );
    }

    #[test]
    fn every_line_has_a_touch_beyond_its_own_two_anchors() {
        // A line through two points always passes through both, so a candidate
        // whose only "touches" are its anchors has been confirmed by nothing.
        let bars = from_path(&zigzag(100.0, 1.0, 6, 3, 6));
        let sw = swings(&bars, 2, 2);
        let a = crate::markup::atr(&bars, 14);
        for l in trend_lines(&bars, &sw, a, 50) {
            assert!(
                l.touches >= 3,
                "line confirmed only by its own anchors: {l:?}"
            );
        }
    }

    #[test]
    fn a_line_price_closed_through_between_its_anchors_is_not_drawn() {
        // Two lows with a deep sell-off between them: the second low is only
        // reachable by cutting straight through any line joining the two.
        let mut path = vec![120.0, 116.0, 112.0, 108.0];
        path.extend([104.0, 96.0, 88.0, 80.0, 74.0]); // slices well below the join
        path.extend([84.0, 92.0, 100.0, 106.0, 110.0, 114.0, 118.0]);
        let bars = from_path(&path);
        let sw = swings(&bars, 2, 2);
        let a = crate::markup::atr(&bars, 14);
        for l in trend_lines(&bars, &sw, a, 50) {
            let mut broke = false;
            for i in l.i1 + 1..l.i2 {
                let v = l.value_at(i as f64);
                let c = bars[i].close;
                if (l.kind == "support" && c < v - a * 0.25)
                    || (l.kind == "resistance" && c > v + a * 0.25)
                {
                    broke = true;
                }
            }
            assert!(
                !broke,
                "drew a line price had already closed through between its anchors: {l:?}"
            );
        }
    }

    #[test]
    fn the_same_line_found_from_different_pairs_is_returned_once() {
        // A clean rising channel gives many anchor pairs along one support run.
        let bars = from_path(&zigzag(100.0, 1.0, 6, 3, 8));
        let sw = swings(&bars, 2, 2);
        let a = crate::markup::atr(&bars, 14);
        let lines = trend_lines(&bars, &sw, a, 12);
        let right = (bars.len() - 1) as f64;
        for (i, l) in lines.iter().enumerate() {
            for k in lines.iter().skip(i + 1) {
                if k.kind != l.kind {
                    continue;
                }
                assert!(
                    (k.value_at(right) - l.value_at(right)).abs() > a * 0.25,
                    "two candidates land on the same price at the right edge: {l:?} vs {k:?}"
                );
            }
        }
    }

    #[test]
    fn needs_swings_and_atr() {
        let bars = from_path(&[1.0, 1.0, 1.0]);
        assert!(trend_lines(&bars, &[], 0.0, 5).is_empty());
    }

    #[test]
    fn adjacent_candles_cannot_confirm_a_two_pivot_line() {
        let bars = from_path(&[100.; 20]);
        let sw: Vec<_> = [2, 12]
            .into_iter()
            .map(|index| Swing {
                index,
                time: bars[index].time,
                price: bars[index].low,
                high: false,
                label: String::new(),
            })
            .collect();
        assert!(trend_lines(&bars, &sw, 2., 10).is_empty());
    }

    #[test]
    fn fresh_break_is_available_to_strategy_then_expires() {
        let mut bars = from_path(&[100.; 20]);
        let sw: Vec<_> = [2, 8, 14]
            .into_iter()
            .map(|index| Swing {
                index,
                time: bars[index].time,
                price: bars[index].low,
                high: false,
                label: String::new(),
            })
            .collect();
        assert_eq!(trend_lines(&bars, &sw, 2., 10).len(), 1);
        assert!(trend_lines(&bars, &sw, 2., 0).is_empty());
        bars[19].close = 95.;
        bars[19].low = 94.;
        let fresh = trend_lines(&bars, &sw, 2., 10);
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].broken_at, Some(bars[19].time));
        bars.push(Bar {
            time: bars[19].time + 60,
            ..bars[19]
        });
        assert!(trend_lines(&bars, &sw, 2., 10).is_empty());
    }
}
