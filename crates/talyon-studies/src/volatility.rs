use crate::Bar;
use crate::trend::{ema, sma};

pub struct Bands {
    pub mid: Vec<f64>,
    pub upper: Vec<f64>,
    pub lower: Vec<f64>,
}

pub fn stddev_pop(values: &[f64], period: usize) -> Vec<f64> {
    let n = values.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n < period {
        return out;
    }
    let mean = sma(values, period);
    for i in (period - 1)..n {
        let m = mean[i];
        let var = values[(i + 1 - period)..=i]
            .iter()
            .map(|v| (v - m).powi(2))
            .sum::<f64>()
            / period as f64;
        out[i] = var.sqrt();
    }
    out
}

pub fn bollinger(closes: &[f64], period: usize, mult: f64) -> Bands {
    let mid = sma(closes, period);
    let sd = stddev_pop(closes, period);
    let upper = mid.iter().zip(&sd).map(|(m, s)| m + mult * s).collect();
    let lower = mid.iter().zip(&sd).map(|(m, s)| m - mult * s).collect();
    Bands { mid, upper, lower }
}

pub fn atr(bars: &[Bar], period: usize) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n < period {
        return out;
    }
    let mut tr = Vec::with_capacity(n);
    for i in 0..n {
        let hl = bars[i].high - bars[i].low;
        if i == 0 {
            tr.push(hl);
        } else {
            let pc = bars[i - 1].close;
            tr.push(
                hl.max((bars[i].high - pc).abs())
                    .max((bars[i].low - pc).abs()),
            );
        }
    }
    let mut rma = tr[..period].iter().sum::<f64>() / period as f64;
    out[period - 1] = rma;
    for i in period..n {
        rma = (rma * (period - 1) as f64 + tr[i]) / period as f64;
        out[i] = rma;
    }
    out
}

pub fn keltner(bars: &[Bar], period: usize, mult: f64) -> Bands {
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let mid = ema(&closes, period);
    let a = atr(bars, period);
    let upper = mid.iter().zip(&a).map(|(m, v)| m + mult * v).collect();
    let lower = mid.iter().zip(&a).map(|(m, v)| m - mult * v).collect();
    Bands { mid, upper, lower }
}

pub fn donchian(bars: &[Bar], period: usize) -> Bands {
    let n = bars.len();
    let mut upper = vec![f64::NAN; n];
    let mut lower = vec![f64::NAN; n];
    let mut mid = vec![f64::NAN; n];
    if period == 0 || n < period {
        return Bands { mid, upper, lower };
    }
    for i in (period - 1)..n {
        let mut hi = f64::NEG_INFINITY;
        let mut lo = f64::INFINITY;
        for b in &bars[(i + 1 - period)..=i] {
            if b.high > hi {
                hi = b.high;
            }
            if b.low < lo {
                lo = b.low;
            }
        }
        upper[i] = hi;
        lower[i] = lo;
        mid[i] = (hi + lo) * 0.5;
    }
    Bands { mid, upper, lower }
}

pub struct SqueezeOut {
    /// True when Bollinger Bands sit completely inside Keltner Channels (compression).
    pub on: Vec<bool>,
    /// Linearly detrended close-vs-midline momentum histogram.
    pub momentum: Vec<f64>,
}

pub fn squeeze(
    bars: &[Bar],
    bb_period: usize,
    bb_mult: f64,
    kc_period: usize,
    kc_mult: f64,
) -> SqueezeOut {
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let bb = bollinger(&closes, bb_period, bb_mult);
    let kc = keltner(bars, kc_period, kc_mult);
    let dc = donchian(bars, kc_period);
    let n = bars.len();
    let mut on = vec![false; n];
    let mut momentum = vec![f64::NAN; n];
    for i in 0..n {
        if bb.upper[i].is_finite() && kc.upper[i].is_finite() {
            on[i] = bb.lower[i] > kc.lower[i] && bb.upper[i] < kc.upper[i];
        }
        if dc.mid[i].is_finite() && bb.mid[i].is_finite() {
            momentum[i] = closes[i] - (dc.mid[i] + bb.mid[i]) * 0.5;
        }
    }
    SqueezeOut { on, momentum }
}
