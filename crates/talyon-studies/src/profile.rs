use crate::Bar;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VolumeBucket {
    pub price_low: f64,
    pub price_high: f64,
    pub buy_volume: f64,
    pub sell_volume: f64,
}

impl VolumeBucket {
    pub fn total(&self) -> f64 {
        self.buy_volume + self.sell_volume
    }
    pub fn mid(&self) -> f64 {
        (self.price_low + self.price_high) * 0.5
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VolumeProfile {
    pub from_time: i64,
    pub to_time: i64,
    pub poc: f64,
    pub vah: f64,
    pub val: f64,
    pub max_bucket_volume: f64,
    pub buckets: Vec<VolumeBucket>,
}

/// Fixed-Range or Visible-Range Volume Profile (FRVP / VPVR) with POC and 70% Value Area.
pub fn fixed_range_volume_profile(
    bars: &[Bar],
    from_time: i64,
    to_time: i64,
    bins: usize,
) -> Option<VolumeProfile> {
    let slice: Vec<&Bar> = bars
        .iter()
        .filter(|b| b.time >= from_time && b.time <= to_time)
        .collect();
    if slice.is_empty() {
        return None;
    }
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for b in &slice {
        lo = lo.min(b.low);
        hi = hi.max(b.high);
    }
    let span = hi - lo;
    if !span.is_finite() || span <= 1e-9 {
        return None;
    }
    let n_bins = bins.clamp(8, 128);
    let step = span / n_bins as f64;
    let mut buy = vec![0.0; n_bins];
    let mut sell = vec![0.0; n_bins];
    for b in &slice {
        let vol = if b.volume > 0.0 {
            b.volume
        } else {
            (b.high - b.low).max(1e-6)
        };
        let b_lo = (((b.low - lo) / step) as isize).clamp(0, n_bins as isize - 1) as usize;
        let b_hi =
            (((b.high - lo) / step) as isize).clamp(b_lo as isize, n_bins as isize - 1) as usize;
        let share = vol / (b_hi - b_lo + 1) as f64;
        let up = b.close >= b.open;
        for idx in b_lo..=b_hi {
            if up {
                buy[idx] += share;
            } else {
                sell[idx] += share;
            }
        }
    }
    let buckets: Vec<VolumeBucket> = (0..n_bins)
        .map(|i| VolumeBucket {
            price_low: lo + i as f64 * step,
            price_high: lo + (i + 1) as f64 * step,
            buy_volume: buy[i],
            sell_volume: sell[i],
        })
        .collect();
    let (mut poc_idx, mut max_v, mut total_v) = (0usize, 0.0, 0.0);
    for (i, bk) in buckets.iter().enumerate() {
        let t = bk.total();
        total_v += t;
        if t > max_v {
            max_v = t;
            poc_idx = i;
        }
    }
    if max_v <= 0.0 {
        return None;
    }
    let target = total_v * 0.70;
    let mut acc = buckets[poc_idx].total();
    let (mut va_lo, mut va_hi) = (poc_idx, poc_idx);
    while acc < target && (va_lo > 0 || va_hi + 1 < n_bins) {
        let dn = if va_lo > 0 {
            buckets[va_lo - 1].total()
        } else {
            -1.0
        };
        let up = if va_hi + 1 < n_bins {
            buckets[va_hi + 1].total()
        } else {
            -1.0
        };
        if up >= dn && va_hi + 1 < n_bins {
            va_hi += 1;
            acc += up;
        } else if va_lo > 0 {
            va_lo -= 1;
            acc += dn;
        } else {
            break;
        }
    }
    Some(VolumeProfile {
        from_time: slice.first().unwrap().time,
        to_time: slice.last().unwrap().time,
        poc: buckets[poc_idx].mid(),
        vah: buckets[va_hi].price_high,
        val: buckets[va_lo].price_low,
        max_bucket_volume: max_v,
        buckets,
    })
}

/// Cumulative Volume Delta approximated deterministically from OHLCV close-location.
pub fn cvd(bars: &[Bar]) -> Vec<f64> {
    if !bars.iter().any(|b| b.volume > 0.0) {
        return vec![f64::NAN; bars.len()];
    }
    let mut out = Vec::with_capacity(bars.len());
    let mut acc = 0.0;
    for b in bars {
        let vol = b.volume.max(0.0);
        let rng = b.high - b.low;
        let bias = if rng > 1e-12 {
            ((b.close - b.low) - (b.high - b.close)) / rng
        } else if b.close >= b.open {
            1.0
        } else {
            -1.0
        };
        acc += vol * bias;
        out.push(acc);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TpoRow {
    pub price_low: f64,
    pub price_high: f64,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TpoProfile {
    pub poc: f64,
    pub vah: f64,
    pub val: f64,
    pub ib_high: f64,
    pub ib_low: f64,
    pub poor_high: bool,
    pub poor_low: bool,
    pub single_prints: Vec<f64>,
    pub rows: Vec<TpoRow>,
}

/// Time-Price-Opportunity (Market Profile) over one session's bars.
pub fn tpo_profile(bars: &[Bar], rows_count: usize, ib_bars: usize) -> Option<TpoProfile> {
    if bars.is_empty() {
        return None;
    }
    let lo = bars.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
    let hi = bars
        .iter()
        .map(|b| b.high)
        .fold(f64::NEG_INFINITY, f64::max);
    let span = hi - lo;
    if !span.is_finite() || span <= 1e-9 {
        return None;
    }
    let n = rows_count.clamp(8, 96);
    let step = span / n as f64;
    let mut counts = vec![0u32; n];
    for b in bars {
        let r_lo = (((b.low - lo) / step) as isize).clamp(0, n as isize - 1) as usize;
        let r_hi = (((b.high - lo) / step) as isize).clamp(r_lo as isize, n as isize - 1) as usize;
        for c in &mut counts[r_lo..=r_hi] {
            *c += 1;
        }
    }
    let rows: Vec<TpoRow> = (0..n)
        .map(|i| TpoRow {
            price_low: lo + i as f64 * step,
            price_high: lo + (i + 1) as f64 * step,
            count: counts[i],
        })
        .collect();
    let (mut poc_idx, mut max_c, mut total_c) = (0usize, 0u32, 0u32);
    for (i, r) in rows.iter().enumerate() {
        total_c += r.count;
        if r.count > max_c {
            max_c = r.count;
            poc_idx = i;
        }
    }
    if max_c == 0 {
        return None;
    }
    let target = (total_c as f64 * 0.70).ceil() as u32;
    let mut acc = rows[poc_idx].count;
    let (mut va_lo, mut va_hi) = (poc_idx, poc_idx);
    while acc < target && (va_lo > 0 || va_hi + 1 < n) {
        let dn = if va_lo > 0 { rows[va_lo - 1].count } else { 0 };
        let up = if va_hi + 1 < n {
            rows[va_hi + 1].count
        } else {
            0
        };
        if up >= dn && va_hi + 1 < n {
            va_hi += 1;
            acc += up;
        } else if va_lo > 0 {
            va_lo -= 1;
            acc += dn;
        } else {
            break;
        }
    }
    let ib_slice = &bars[..ib_bars.max(1).min(bars.len())];
    let ib_high = ib_slice
        .iter()
        .map(|b| b.high)
        .fold(f64::NEG_INFINITY, f64::max);
    let ib_low = ib_slice.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
    let poor_high = rows.last().is_some_and(|r| r.count >= 2);
    let poor_low = rows.first().is_some_and(|r| r.count >= 2);
    let single_prints = rows
        .iter()
        .enumerate()
        .filter(|(i, r)| *i > 0 && *i + 1 < n && r.count == 1)
        .map(|(_, r)| (r.price_low + r.price_high) * 0.5)
        .collect();
    Some(TpoProfile {
        poc: (rows[poc_idx].price_low + rows[poc_idx].price_high) * 0.5,
        vah: rows[va_hi].price_high,
        val: rows[va_lo].price_low,
        ib_high,
        ib_low,
        poor_high,
        poor_low,
        single_prints,
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frvp_and_tpo_return_ordered_value_area() {
        let bars: Vec<Bar> = (0..30)
            .map(|i| Bar {
                time: 1000 + i * 60,
                open: 3600.0 + (i % 5) as f64,
                high: 3603.0 + (i % 5) as f64,
                low: 3599.0 + (i % 5) as f64,
                close: 3601.5 + (i % 5) as f64,
                volume: 50.0,
            })
            .collect();
        let vp = fixed_range_volume_profile(&bars, 1000, 2800, 24).unwrap();
        assert!(vp.val <= vp.poc && vp.poc <= vp.vah);
        let tpo = tpo_profile(&bars, 20, 4).unwrap();
        assert!(tpo.val <= tpo.poc && tpo.poc <= tpo.vah);
        assert!(tpo.ib_low <= tpo.ib_high);
    }
}
