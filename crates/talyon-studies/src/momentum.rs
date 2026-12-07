use crate::Bar;
use crate::trend::{ema, sma};

pub fn rsi(values: &[f64], period: usize) -> Vec<f64> {
    let n = values.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n <= period {
        return out;
    }
    let (mut gain, mut loss) = (0.0, 0.0);
    for i in 1..=period {
        let d = values[i] - values[i - 1];
        if d > 0.0 {
            gain += d;
        } else {
            loss -= d;
        }
    }
    gain /= period as f64;
    loss /= period as f64;
    let calc = |g: f64, l: f64| {
        if g == 0.0 && l == 0.0 {
            50.0
        } else if l == 0.0 {
            100.0
        } else {
            100.0 - 100.0 / (1.0 + g / l)
        }
    };
    out[period] = calc(gain, loss);
    for i in (period + 1)..n {
        let d = values[i] - values[i - 1];
        gain = (gain * (period - 1) as f64 + d.max(0.0)) / period as f64;
        loss = (loss * (period - 1) as f64 + (-d).max(0.0)) / period as f64;
        out[i] = calc(gain, loss);
    }
    out
}

pub struct MacdOut {
    pub line: Vec<f64>,
    pub signal: Vec<f64>,
    pub hist: Vec<f64>,
}

pub fn macd(closes: &[f64], fast: usize, slow: usize, signal_p: usize) -> MacdOut {
    let n = closes.len();
    let f = ema(closes, fast);
    let s = ema(closes, slow);
    let line: Vec<f64> = f.iter().zip(s).map(|(a, b)| a - b).collect();
    let mut signal = vec![f64::NAN; n];
    if let Some(first) = line.iter().position(|v| v.is_finite()) {
        let tail = ema(&line[first..], signal_p);
        signal[first..].copy_from_slice(&tail);
    }
    let hist = line.iter().zip(&signal).map(|(l, sg)| l - sg).collect();
    MacdOut { line, signal, hist }
}

pub struct StochOut {
    pub k: Vec<f64>,
    pub d: Vec<f64>,
}

fn sma_finite(values: &[f64], period: usize) -> Vec<f64> {
    let n = values.len();
    let mut out = vec![f64::NAN; n];
    let Some(first) = values.iter().position(|v| v.is_finite()) else {
        return out;
    };
    let tail = sma(&values[first..], period);
    out[first..].copy_from_slice(&tail);
    out
}

pub fn stochastic(bars: &[Bar], k_period: usize, d_period: usize, smooth: usize) -> StochOut {
    let n = bars.len();
    let mut raw_k = vec![f64::NAN; n];
    if k_period > 0 && n >= k_period {
        for i in (k_period - 1)..n {
            let mut hi = f64::NEG_INFINITY;
            let mut lo = f64::INFINITY;
            for b in &bars[(i + 1 - k_period)..=i] {
                if b.high > hi {
                    hi = b.high;
                }
                if b.low < lo {
                    lo = b.low;
                }
            }
            let span = hi - lo;
            raw_k[i] = if span <= 1e-12 {
                50.0
            } else {
                ((bars[i].close - lo) / span * 100.0).clamp(0.0, 100.0)
            };
        }
    }
    let k = if smooth > 1 {
        sma_finite(&raw_k, smooth)
    } else {
        raw_k
    };
    let d = sma_finite(&k, d_period);
    StochOut { k, d }
}

pub fn stoch_rsi(
    closes: &[f64],
    rsi_period: usize,
    stoch_period: usize,
    k_smooth: usize,
    d_smooth: usize,
) -> StochOut {
    let r = rsi(closes, rsi_period);
    let n = closes.len();
    let mut raw = vec![f64::NAN; n];
    if stoch_period > 0 && n >= stoch_period {
        for i in (stoch_period - 1)..n {
            let slice = &r[(i + 1 - stoch_period)..=i];
            if slice.iter().any(|v| !v.is_finite()) {
                continue;
            }
            let hi = slice.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let lo = slice.iter().copied().fold(f64::INFINITY, f64::min);
            raw[i] = if hi - lo <= 1e-12 {
                50.0
            } else {
                ((r[i] - lo) / (hi - lo) * 100.0).clamp(0.0, 100.0)
            };
        }
    }
    let k = if k_smooth > 1 {
        sma_finite(&raw, k_smooth)
    } else {
        raw
    };
    let d = sma_finite(&k, d_smooth);
    StochOut { k, d }
}

pub struct AdxOut {
    pub adx: Vec<f64>,
    pub plus_di: Vec<f64>,
    pub minus_di: Vec<f64>,
}

pub fn adx(bars: &[Bar], period: usize) -> AdxOut {
    let n = bars.len();
    let mut adx = vec![f64::NAN; n];
    let mut plus_di = vec![f64::NAN; n];
    let mut minus_di = vec![f64::NAN; n];
    if period == 0 || n <= period {
        return AdxOut {
            adx,
            plus_di,
            minus_di,
        };
    }

    let mut tr = vec![0.0; n];
    let mut pdm = vec![0.0; n];
    let mut mdm = vec![0.0; n];
    for i in 1..n {
        let up = bars[i].high - bars[i - 1].high;
        let dn = bars[i - 1].low - bars[i].low;
        pdm[i] = if up > dn && up > 0.0 { up } else { 0.0 };
        mdm[i] = if dn > up && dn > 0.0 { dn } else { 0.0 };
        let pc = bars[i - 1].close;
        tr[i] = (bars[i].high - bars[i].low)
            .max((bars[i].high - pc).abs())
            .max((bars[i].low - pc).abs());
    }
    let mut atr_s: f64 = tr[1..=period].iter().sum();
    let mut p_s: f64 = pdm[1..=period].iter().sum();
    let mut m_s: f64 = mdm[1..=period].iter().sum();
    let mut dx = vec![f64::NAN; n];
    for i in period..n {
        if i > period {
            atr_s = atr_s - atr_s / period as f64 + tr[i];
            p_s = p_s - p_s / period as f64 + pdm[i];
            m_s = m_s - m_s / period as f64 + mdm[i];
        }
        if atr_s > 1e-12 {
            let pdi = 100.0 * p_s / atr_s;
            let mdi = 100.0 * m_s / atr_s;
            plus_di[i] = pdi;
            minus_di[i] = mdi;
            let sum = pdi + mdi;
            dx[i] = if sum > 1e-12 {
                100.0 * (pdi - mdi).abs() / sum
            } else {
                0.0
            };
        }
    }
    let start = period * 2 - 1;
    if start < n {
        let valid: Vec<f64> = dx[period..=start]
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .collect();
        if valid.len() == period {
            let mut cur = valid.iter().sum::<f64>() / period as f64;
            adx[start] = cur;
            for i in (start + 1)..n {
                if dx[i].is_finite() {
                    cur = (cur * (period - 1) as f64 + dx[i]) / period as f64;
                    adx[i] = cur;
                }
            }
        }
    }
    AdxOut {
        adx,
        plus_di,
        minus_di,
    }
}

pub fn cci(bars: &[Bar], period: usize) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n < period {
        return out;
    }
    let tp: Vec<f64> = bars
        .iter()
        .map(|b| (b.high + b.low + b.close) / 3.0)
        .collect();
    let mean = sma(&tp, period);
    for i in (period - 1)..n {
        let m = mean[i];
        let md = tp[(i + 1 - period)..=i]
            .iter()
            .map(|v| (v - m).abs())
            .sum::<f64>()
            / period as f64;
        out[i] = if md <= 1e-12 {
            0.0
        } else {
            (tp[i] - m) / (0.015 * md)
        };
    }
    out
}

pub fn williams_r(bars: &[Bar], period: usize) -> Vec<f64> {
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
        let span = hi - lo;
        out[i] = if span <= 1e-12 {
            -50.0
        } else {
            ((hi - bars[i].close) / span * -100.0).clamp(-100.0, 0.0)
        };
    }
    out
}

/// SMA(5) less SMA(34) of mid prices.
pub fn awesome(bars: &[Bar]) -> Vec<f64> {
    let mid: Vec<f64> = bars.iter().map(|b| (b.high + b.low) / 2.0).collect();
    crate::trend::sma(&mid, 5)
        .iter()
        .zip(crate::trend::sma(&mid, 34))
        .map(|(a, b)| a - b)
        .collect()
}

/// The awesome oscillator less its own five-candle average.
pub fn accelerator(bars: &[Bar]) -> Vec<f64> {
    let ao = awesome(bars);
    sma_finite(&ao, 5)
        .iter()
        .zip(&ao)
        .map(|(s, a)| a - s)
        .collect()
}
