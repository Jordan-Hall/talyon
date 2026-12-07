use crate::Bar;
use crate::volatility::atr;

pub fn sma(values: &[f64], period: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; values.len()];
    if period == 0 || values.len() < period {
        return out;
    }
    let mut sum = 0.0;
    for (i, &v) in values.iter().enumerate() {
        sum += v;
        if i >= period {
            sum -= values[i - period];
        }
        if i + 1 >= period {
            out[i] = sum / period as f64;
        }
    }
    out
}

pub fn ema(values: &[f64], period: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; values.len()];
    if period == 0 || values.len() < period {
        return out;
    }
    out[period - 1] = values[..period].iter().sum::<f64>() / period as f64;
    let alpha = 2.0 / (period + 1) as f64;
    for i in period..values.len() {
        out[i] = values[i] * alpha + out[i - 1] * (1.0 - alpha);
    }
    out
}

pub fn wma(values: &[f64], period: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; values.len()];
    if period == 0 || values.len() < period {
        return out;
    }
    let denom = (period * (period + 1) / 2) as f64;
    for i in (period - 1)..values.len() {
        let mut acc = 0.0;
        for j in 0..period {
            acc += values[i + 1 - period + j] * (j + 1) as f64;
        }
        out[i] = acc / denom;
    }
    out
}

/// Hull Moving Average: WMA(2*WMA(n/2) - WMA(n), sqrt(n)).
pub fn hma(values: &[f64], period: usize) -> Vec<f64> {
    let n = values.len();
    let mut out = vec![f64::NAN; n];
    if period < 2 || n < period {
        return out;
    }
    let half = (period / 2).max(1);
    let sqrt_p = (period as f64).sqrt().round().max(1.0) as usize;
    let w_half = wma(values, half);
    let w_full = wma(values, period);
    let mut raw = Vec::with_capacity(n);
    let mut start = None;
    for i in 0..n {
        if w_half[i].is_finite() && w_full[i].is_finite() {
            if start.is_none() {
                start = Some(i);
            }
            raw.push(2.0 * w_half[i] - w_full[i]);
        }
    }
    if let Some(s) = start {
        let smooth = wma(&raw, sqrt_p);
        for (j, &v) in smooth.iter().enumerate() {
            if s + j < n {
                out[s + j] = v;
            }
        }
    }
    out
}

pub struct SuperTrendOut {
    pub line: Vec<f64>,
    pub bullish: Vec<bool>,
}

pub fn supertrend(bars: &[Bar], period: usize, multiplier: f64) -> SuperTrendOut {
    let n = bars.len();
    let mut line = vec![f64::NAN; n];
    let mut bullish = vec![true; n];
    let atr_vals = atr(bars, period);
    let mut upper = vec![f64::NAN; n];
    let mut lower = vec![f64::NAN; n];

    for i in 0..n {
        if !atr_vals[i].is_finite() {
            continue;
        }
        let hl2 = (bars[i].high + bars[i].low) * 0.5;
        let basic_up = hl2 + multiplier * atr_vals[i];
        let basic_lo = hl2 - multiplier * atr_vals[i];
        if i == 0 || !upper[i - 1].is_finite() {
            upper[i] = basic_up;
            lower[i] = basic_lo;
            bullish[i] = bars[i].close >= hl2;
            line[i] = if bullish[i] { lower[i] } else { upper[i] };
        } else {
            upper[i] = if basic_up < upper[i - 1] || bars[i - 1].close > upper[i - 1] {
                basic_up
            } else {
                upper[i - 1]
            };
            lower[i] = if basic_lo > lower[i - 1] || bars[i - 1].close < lower[i - 1] {
                basic_lo
            } else {
                lower[i - 1]
            };
            let prev_bull = bullish[i - 1];
            bullish[i] = if prev_bull {
                bars[i].close >= lower[i]
            } else {
                bars[i].close > upper[i]
            };
            line[i] = if bullish[i] { lower[i] } else { upper[i] };
        }
    }
    SuperTrendOut { line, bullish }
}

pub struct IchimokuOut {
    pub tenkan: Vec<f64>,
    pub kijun: Vec<f64>,
    pub senkou_a: Vec<f64>,
    pub senkou_b: Vec<f64>,
    pub chikou: Vec<f64>,
}

fn midpoint(bars: &[Bar], period: usize) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n < period {
        return out;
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
        out[i] = (hi + lo) * 0.5;
    }
    out
}

pub fn ichimoku(bars: &[Bar], tenkan_p: usize, kijun_p: usize, senkou_b_p: usize) -> IchimokuOut {
    let n = bars.len();
    let tenkan = midpoint(bars, tenkan_p);
    let kijun = midpoint(bars, kijun_p);
    let raw_b = midpoint(bars, senkou_b_p);
    let mut senkou_a = vec![f64::NAN; n];
    let mut senkou_b = vec![f64::NAN; n];
    let mut chikou = vec![f64::NAN; n];
    for i in 0..n {
        if i >= kijun_p {
            let src = i - kijun_p;
            if tenkan[src].is_finite() && kijun[src].is_finite() {
                senkou_a[i] = (tenkan[src] + kijun[src]) * 0.5;
            }
            senkou_b[i] = raw_b[src];
        }
        if i + kijun_p < n {
            chikou[i] = bars[i + kijun_p].close;
        }
    }
    IchimokuOut {
        tenkan,
        kijun,
        senkou_a,
        senkou_b,
        chikou,
    }
}

pub struct SarOut {
    pub values: Vec<f64>,
    pub bullish: Vec<bool>,
}

pub fn parabolic_sar(bars: &[Bar], step: f64, max_step: f64) -> SarOut {
    let n = bars.len();
    let mut values = vec![f64::NAN; n];
    let mut bullish = vec![true; n];
    if n < 2 {
        return SarOut { values, bullish };
    }
    let step = step.clamp(0.001, 0.5);
    let max_step = max_step.clamp(step, 1.0);
    let mut bull = bars[1].close >= bars[0].close;
    let mut af = step;
    let mut ep = if bull {
        bars[0].high.max(bars[1].high)
    } else {
        bars[0].low.min(bars[1].low)
    };
    let mut sar = if bull {
        bars[0].low.min(bars[1].low)
    } else {
        bars[0].high.max(bars[1].high)
    };
    values[1] = sar;
    bullish[1] = bull;

    for i in 2..n {
        let mut next = sar + af * (ep - sar);
        if bull {
            next = next.min(bars[i - 1].low).min(bars[i - 2].low);
            if bars[i].low < next {
                bull = false;
                next = ep;
                ep = bars[i].low;
                af = step;
            } else if bars[i].high > ep {
                ep = bars[i].high;
                af = (af + step).min(max_step);
            }
        } else {
            next = next.max(bars[i - 1].high).max(bars[i - 2].high);
            if bars[i].high > next {
                bull = true;
                next = ep;
                ep = bars[i].high;
                af = step;
            } else if bars[i].low < ep {
                ep = bars[i].low;
                af = (af + step).min(max_step);
            }
        }
        sar = next;
        values[i] = sar;
        bullish[i] = bull;
    }
    SarOut { values, bullish }
}

/// The least-squares line through the last `period` closes, read at its end, with bands `mult` deviations away.
pub fn regression(closes: &[f64], period: usize, mult: f64) -> crate::volatility::Bands {
    let n = closes.len();
    let mut out = crate::volatility::Bands {
        mid: vec![f64::NAN; n],
        upper: vec![f64::NAN; n],
        lower: vec![f64::NAN; n],
    };
    if period < 2 {
        return out;
    }
    let p = period as f64;
    let xm = (p - 1.0) / 2.0;
    let sxx = p * (p * p - 1.0) / 12.0;
    for i in period - 1..n {
        let w = &closes[i + 1 - period..=i];
        let ym = w.iter().sum::<f64>() / p;
        let slope = w
            .iter()
            .enumerate()
            .map(|(x, y)| (x as f64 - xm) * (y - ym))
            .sum::<f64>()
            / sxx;
        let var = w
            .iter()
            .enumerate()
            .map(|(x, y)| (y - ym - slope * (x as f64 - xm)).powi(2))
            .sum::<f64>()
            / p;
        let end = ym + slope * (p - 1.0 - xm);
        out.mid[i] = end;
        out.upper[i] = end + mult * var.sqrt();
        out.lower[i] = end - mult * var.sqrt();
    }
    out
}

/// A stop `mult` ATRs from the best price of `period` candles, that only tightens until it is crossed.
pub fn chandelier(bars: &[Bar], period: usize, mult: f64) -> SuperTrendOut {
    let n = bars.len();
    let mut out = SuperTrendOut {
        line: vec![f64::NAN; n],
        bullish: vec![true; n],
    };
    let atr = crate::volatility::atr(bars, period);
    let (mut long, mut short, mut up) = (f64::NAN, f64::NAN, true);
    for i in 0..n {
        out.bullish[i] = up;
        if !atr[i].is_finite() || period == 0 || i + 1 < period {
            continue;
        }
        let w = &bars[i + 1 - period..=i];
        let hi = w.iter().map(|b| b.high).fold(f64::NEG_INFINITY, f64::max) - mult * atr[i];
        let lo = w.iter().map(|b| b.low).fold(f64::INFINITY, f64::min) + mult * atr[i];
        let (was_long, was_short) = (long, short);
        let before = bars[i.saturating_sub(1)].close;
        long = if before > was_long {
            hi.max(was_long)
        } else {
            hi
        };
        short = if before < was_short {
            lo.min(was_short)
        } else {
            lo
        };
        if bars[i].close > was_short {
            up = true
        } else if bars[i].close < was_long {
            up = false
        }
        out.bullish[i] = up;
        out.line[i] = if up { long } else { short };
    }
    out
}
