//! Colour scaling for the heatmap: where "faint" and "full" sit, from a
//! decaying histogram of recent resting sizes.
//!
//! Sizes fall into quarter-octave bins (bin `i` starts at about `2^(i/4)`
//! lots). Each column adds its non-empty cells and fades older counts by
//! `1/2^decay_shift`, so the scale follows the market over minutes without
//! jumping on one column. `lo` and `hi` are the bin values at two
//! percentiles. A client maps a size `s` to brightness with
//! [`intensity`]: 0 at or below `lo`, 1 at or above `hi`, logarithmic between.
use serde::{Deserialize, Serialize};

pub const BINS: usize = 160;
/// Counts carry 16 fractional bits so integer decay stays smooth.
const ONE: u64 = 1 << 16;
/// 2^(k/4) * 1000 for k = 0..4.
const QUARTER: [u64; 4] = [1000, 1189, 1414, 1682];

/// The smallest size in bin `i`, in lots.
pub fn bin_floor(i: usize) -> u64 {
    let o = (i / 4) as u32;
    if o >= 50 {
        return u64::MAX;
    }
    ((1u64 << o) * QUARTER[i % 4]) / 1000
}

/// The bin a size falls in.
pub fn bin_of(size: u64) -> usize {
    if size == 0 {
        return 0;
    }
    let o = 63 - size.leading_zeros() as usize;
    let base = o * 4;
    let mut i = base;
    for k in 1..4 {
        if base + k < BINS && size >= bin_floor(base + k) {
            i = base + k;
        }
    }
    i.min(BINS - 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScaleConfig {
    /// Percentiles in tenths of a percent (200 = 20 %).
    pub lo_permille: u32,
    pub hi_permille: u32,
    /// Each column keeps `1 - 1/2^shift` of the older counts (8: about four
    /// minutes of one-second columns carry half the weight).
    pub decay_shift: u32,
}

impl Default for ScaleConfig {
    fn default() -> Self {
        ScaleConfig {
            lo_permille: 200,
            hi_permille: 985,
            decay_shift: 8,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScaleTracker {
    cfg: ScaleConfig,
    counts: [u64; BINS],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Scale {
    pub lo: u64,
    pub hi: u64,
}

impl ScaleTracker {
    pub fn new(cfg: ScaleConfig) -> Self {
        ScaleTracker {
            cfg,
            counts: [0; BINS],
        }
    }

    /// Fade, then add one column's non-empty cell sizes.
    pub fn add_column(&mut self, sizes: impl Iterator<Item = u64>) {
        for c in self.counts.iter_mut() {
            *c -= *c >> self.cfg.decay_shift;
        }
        for s in sizes {
            if s > 0 {
                self.counts[bin_of(s)] += ONE;
            }
        }
    }

    pub fn scale(&self) -> Scale {
        let total: u64 = self.counts.iter().sum();
        if total == 0 {
            return Scale { lo: 1, hi: 2 };
        }
        let at = |permille: u32| -> u64 {
            let want = (total as u128 * permille as u128 / 1000) as u64;
            let mut run = 0u64;
            for (i, c) in self.counts.iter().enumerate() {
                run += c;
                if run > want {
                    return bin_floor(i).max(1);
                }
            }
            bin_floor(BINS - 1)
        };
        let lo = at(self.cfg.lo_permille);
        let hi = at(self.cfg.hi_permille).max(lo + 1);
        Scale { lo, hi }
    }
}

/// Brightness 0..=1 for `size` on `scale`, logarithmic between `lo` and `hi`.
#[cfg(feature = "std")]
pub fn intensity(size: f64, scale: Scale) -> f64 {
    if size <= scale.lo as f64 {
        return 0.0;
    }
    if size >= scale.hi as f64 {
        return 1.0;
    }
    let (l, h) = ((scale.lo as f64).ln(), (scale.hi as f64).ln());
    (size.ln() - l) / (h - l)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bins_are_monotone_and_round_trip() {
        for i in 1..BINS - 1 {
            assert!(bin_floor(i) <= bin_floor(i + 1), "{i}");
        }
        for s in [1u64, 2, 3, 5, 7, 100, 1234, 1 << 20, 99_999_999] {
            let b = bin_of(s);
            assert!(bin_floor(b) <= s, "{s} in bin {b}");
            if b + 1 < BINS {
                assert!(
                    bin_floor(b + 1) > s || bin_floor(b + 1) == bin_floor(b),
                    "{s}"
                );
            }
        }
    }
    #[test]
    fn percentiles_follow_the_sizes_and_fade() {
        let mut t = ScaleTracker::new(ScaleConfig {
            lo_permille: 500,
            hi_permille: 900,
            decay_shift: 1,
        });
        t.add_column([10u64, 10, 10, 10, 10, 10, 10, 10, 1000, 1000].into_iter());
        let s = t.scale();
        assert!(s.lo <= 10 && s.lo >= 8, "{s:?}");
        assert!(s.hi >= 800, "{s:?}");
        // With a fast fade, a run of big columns takes over.
        for _ in 0..20 {
            t.add_column([5000u64; 10].into_iter());
        }
        assert!(t.scale().lo >= 4000, "{:?}", t.scale());
    }
    #[test]
    fn empty_scale_is_safe() {
        let t = ScaleTracker::new(ScaleConfig::default());
        let s = t.scale();
        assert!(s.hi > s.lo);
        assert_eq!(intensity(0.0, s), 0.0);
        assert_eq!(intensity(1e9, s), 1.0);
    }
}
