//! Fractal swing points: a bar is a swing high when its high is the strict
//! maximum of the `left` bars before it and the `right` bars after it
//! (mirror for lows). The last `right` bars can never be swings yet.
//!
//! Each swing is labelled against the previous swing of the same type:
//! HH / LH for highs, HL / LL for lows (the first of each type is unlabelled).

use crate::model::Bar;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Swing {
    pub index: usize,
    pub time: i64,
    pub price: f64,
    pub high: bool,
    /// "HH", "HL", "LH", "LL" or "" for the first swing of its type.
    #[serde(default)]
    pub label: String,
}

pub fn swings(bars: &[Bar], left: usize, right: usize) -> Vec<Swing> {
    let left = left.max(1);
    let right = right.max(1);
    let mut out = Vec::new();
    if bars.len() < left + right + 1 {
        return out;
    }
    for i in left..bars.len() - right {
        let b = bars[i];
        let window = &bars[i - left..=i + right];
        // Ties resolve to the first bar of a plateau: strictly better than the
        // left window, at least as good as the right one.
        let is_high = window.iter().enumerate().all(|(j, w)| {
            j == left
                || if j < left {
                    w.high < b.high
                } else {
                    w.high <= b.high
                }
        });
        let is_low = window.iter().enumerate().all(|(j, w)| {
            j == left
                || if j < left {
                    w.low > b.low
                } else {
                    w.low >= b.low
                }
        });
        if is_high {
            out.push(Swing {
                index: i,
                time: b.time,
                price: b.high,
                high: true,
                label: String::new(),
            });
        }
        if is_low {
            out.push(Swing {
                index: i,
                time: b.time,
                price: b.low,
                high: false,
                label: String::new(),
            });
        }
    }
    label_swings(&mut out);
    out
}

/// HH/LH for highs, HL/LL for lows, relative to the previous swing of the same type.
pub fn label_swings(swings: &mut [Swing]) {
    let mut prev_high: Option<f64> = None;
    let mut prev_low: Option<f64> = None;
    for s in swings.iter_mut() {
        if s.high {
            s.label = match prev_high {
                Some(p) if s.price > p => "HH".into(),
                Some(_) => "LH".into(),
                None => String::new(),
            };
            prev_high = Some(s.price);
        } else {
            s.label = match prev_low {
                Some(p) if s.price > p => "HL".into(),
                Some(_) => "LL".into(),
                None => String::new(),
            };
            prev_low = Some(s.price);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::testbars::*;
    use crate::model::Bar;

    #[test]
    fn zigzag_yields_alternating_swings() {
        let bars = from_path(&zigzag(100.0, 1.0, 5, 5, 3));
        let sw = swings(&bars, 2, 2);
        assert!(sw.len() >= 5);
        for w in sw.windows(2) {
            assert_ne!(w[0].high, w[1].high, "swings should alternate");
        }
        let highs: Vec<f64> = sw.iter().filter(|s| s.high).map(|s| s.price).collect();
        assert!(highs.iter().all(|h| (h - 105.3).abs() < 1e-9), "{highs:?}");
    }

    #[test]
    fn swings_are_labelled_hh_hl_lh_ll() {
        // rising zigzag: every high is a HH, every low (after the first) a HL
        let bars = from_path(&zigzag(100.0, 1.0, 6, 3, 4));
        let sw = swings(&bars, 2, 2);
        let labels: Vec<&str> = sw.iter().map(|s| s.label.as_str()).collect();
        assert!(labels.contains(&"HH"), "{labels:?}");
        assert!(labels.contains(&"HL"), "{labels:?}");
        assert!(
            !labels.contains(&"LL") && !labels.contains(&"LH"),
            "{labels:?}"
        );
        // falling zigzag: LH / LL
        let bars = from_path(&zigzag(100.0, 1.0, 3, 6, 4));
        let sw = swings(&bars, 2, 2);
        let labels: Vec<&str> = sw.iter().map(|s| s.label.as_str()).collect();
        assert!(
            labels.contains(&"LH") && labels.contains(&"LL"),
            "{labels:?}"
        );
        assert_eq!(sw[0].label, "", "first swing of a type is unlabelled");
    }

    #[test]
    fn plateaus_still_produce_swings() {
        // flat-topped peaks: two equal highs in a row must not hide the swing
        let mut bars = from_path(&zigzag(100.0, 1.0, 4, 4, 3));
        for i in (5..bars.len()).step_by(8) {
            bars[i].high = bars[i - 1].high; // copy the peak high onto the next bar
        }
        let sw = swings(&bars, 2, 2);
        assert!(sw.iter().any(|s| s.high), "{sw:?}");
        // coarse synthetic BTCUSD history (many equal prices) also yields swings
        let coarse: Vec<Bar> = crate::transport::sim::SimTransport::synthetic_bars(
            "BTCUSD",
            crate::candles::Timeframe::D1,
            120,
            1_700_000_000,
        )
        .into_iter()
        .map(|mut b| {
            b.high = b.high.round();
            b.low = b.low.round();
            b
        })
        .collect();
        assert!(!swings(&coarse, 3, 3).is_empty());
    }

    #[test]
    fn too_few_bars_gives_nothing() {
        let bars = from_path(&[1.0, 2.0, 3.0]);
        assert!(swings(&bars, 3, 3).is_empty());
    }
}
