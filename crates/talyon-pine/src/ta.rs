//! Technical analysis library (`ta.*`) + 50+ built-in chart studies.
//!
//! Shared identically by the Pine Script VM, Android JNI, iOS FFI, Web WASM, and Server.
//! Every series output has the same length as the input; warmup bars are `f64::NAN`.

use crate::Bar;
use serde::{Deserialize, Serialize};

// ============================================================================
// Core Moving Averages & Smoothing
// ============================================================================

pub fn sma(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    let mut sum = 0.0;
    let mut invalid = 0usize;
    for i in 0..len {
        let v = src[i];
        if v.is_finite() {
            sum += v;
        } else {
            invalid += 1;
        }
    }
    let inv_len = len as f64;
    if invalid == 0 {
        out[len - 1] = sum / inv_len;
    }
    for i in len..n {
        let leaving = src[i - len];
        if leaving.is_finite() {
            sum -= leaving;
        } else {
            invalid -= 1;
        }
        let entering = src[i];
        if entering.is_finite() {
            sum += entering;
        } else {
            invalid += 1;
        }
        if invalid == 0 {
            if i % 1024 == 0 {
                sum = src[(i + 1 - len)..=i].iter().copied().sum();
            }
            out[i] = sum / inv_len;
        }
    }
    out
}

/// Pine `ta.ema`: seeds from the SMA of the first `len` finite values.
pub fn ema(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n == 0 {
        return out;
    }
    let alpha = 2.0 / (len as f64 + 1.0);
    let mut prev = f64::NAN;
    let mut run_sum = 0.0;
    let mut run_cnt = 0usize;
    for i in 0..n {
        let v = src[i];
        if !v.is_finite() {
            continue;
        }
        if prev.is_nan() {
            run_sum += v;
            run_cnt += 1;
            if run_cnt == len {
                prev = run_sum / len as f64;
                out[i] = prev;
            }
        } else {
            prev = alpha * v + (1.0 - alpha) * prev;
            out[i] = prev;
        }
    }
    out
}

/// Pine `ta.rma` (Wilder's moving average): `alpha = 1 / len`, seeded with SMA.
pub fn rma(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n == 0 {
        return out;
    }
    let alpha = 1.0 / len as f64;
    let mut prev = f64::NAN;
    let mut run_sum = 0.0;
    let mut run_cnt = 0usize;
    for i in 0..n {
        let v = src[i];
        if !v.is_finite() {
            continue;
        }
        if prev.is_nan() {
            run_sum += v;
            run_cnt += 1;
            if run_cnt == len {
                prev = run_sum / len as f64;
                out[i] = prev;
            }
        } else {
            prev = alpha * v + (1.0 - alpha) * prev;
            out[i] = prev;
        }
    }
    out
}

/// Weighted moving average (`ta.wma`).
pub fn wma(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    let norm = (len * (len + 1)) as f64 / 2.0;
    for i in (len - 1)..n {
        let mut sum = 0.0;
        let mut ok = true;
        for j in 0..len {
            let v = src[i + 1 - len + j];
            if !v.is_finite() {
                ok = false;
                break;
            }
            sum += v * (j + 1) as f64;
        }
        if ok {
            out[i] = sum / norm;
        }
    }
    out
}

/// Volume-weighted moving average (`ta.vwma`).
pub fn vwma(src: &[f64], vol: &[f64], len: usize) -> Vec<f64> {
    let n = src.len().min(vol.len());
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    for i in (len - 1)..n {
        let mut pv = 0.0;
        let mut vsum = 0.0;
        let mut ok = true;
        for j in (i + 1 - len)..=i {
            if !src[j].is_finite() || !vol[j].is_finite() {
                ok = false;
                break;
            }
            pv += src[j] * vol[j];
            vsum += vol[j];
        }
        if ok && vsum > 0.0 {
            out[i] = pv / vsum;
        }
    }
    out
}

/// Hull moving average (`ta.hma`).
pub fn hma(src: &[f64], len: usize) -> Vec<f64> {
    if len <= 1 {
        return src.to_vec();
    }
    let half = (len / 2).max(1);
    let sqrt_len = (len as f64).sqrt().round().max(1.0) as usize;
    let w1 = wma(src, half);
    let w2 = wma(src, len);
    let diff: Vec<f64> = w1.iter().zip(&w2).map(|(a, b)| 2.0 * a - b).collect();
    wma(&diff, sqrt_len)
}

/// Symmetrically weighted moving average (`ta.swma`, fixed 4-bar weights 1/6, 2/6, 2/6, 1/6).
pub fn swma(src: &[f64]) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    for i in 3..n {
        out[i] = (src[i - 3] + 2.0 * src[i - 2] + 2.0 * src[i - 1] + src[i]) / 6.0;
    }
    out
}

/// Arnaud Legoux Moving Average (`ta.alma`).
pub fn alma(src: &[f64], len: usize, offset: f64, sigma: f64) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len || sigma <= 0.0 {
        return out;
    }
    let m = (offset * (len as f64 - 1.0)).floor();
    let s = len as f64 / sigma;
    let mut weights = Vec::with_capacity(len);
    let mut wsum = 0.0;
    for j in 0..len {
        let w = (-(j as f64 - m).powi(2) / (2.0 * s * s)).exp();
        weights.push(w);
        wsum += w;
    }
    for i in (len - 1)..n {
        let mut acc = 0.0;
        for (j, &w) in weights.iter().enumerate() {
            acc += src[i + 1 - len + j] * w;
        }
        out[i] = acc / wsum;
    }
    out
}

/// Double EMA (DEMA).
pub fn dema(src: &[f64], len: usize) -> Vec<f64> {
    let e1 = ema(src, len);
    let e2 = ema(&e1, len);
    e1.iter().zip(&e2).map(|(a, b)| 2.0 * a - b).collect()
}

/// Triple EMA (TEMA).
pub fn tema(src: &[f64], len: usize) -> Vec<f64> {
    let e1 = ema(src, len);
    let e2 = ema(&e1, len);
    let e3 = ema(&e2, len);
    e1.iter()
        .zip(&e2)
        .zip(&e3)
        .map(|((a, b), c)| 3.0 * a - 3.0 * b + c)
        .collect()
}

/// Linear regression (`ta.linreg`).
pub fn linreg(src: &[f64], len: usize, offset: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    let lf = len as f64;
    let sum_x = (0..len).map(|x| x as f64).sum::<f64>();
    let sum_x2 = (0..len).map(|x| (x as f64).powi(2)).sum::<f64>();
    let denom = lf * sum_x2 - sum_x * sum_x;
    for i in (len - 1)..n {
        let mut sum_y = 0.0;
        let mut sum_xy = 0.0;
        let mut ok = true;
        for j in 0..len {
            let y = src[i + 1 - len + j];
            if !y.is_finite() {
                ok = false;
                break;
            }
            sum_y += y;
            sum_xy += j as f64 * y;
        }
        if ok && denom.abs() > 1e-12 {
            let slope = (lf * sum_xy - sum_x * sum_y) / denom;
            let intercept = (sum_y - slope * sum_x) / lf;
            let x_eval = (len as f64 - 1.0) - offset as f64;
            out[i] = intercept + slope * x_eval;
        }
    }
    out
}

// ============================================================================
// Volatility, Ranges & Channels
// ============================================================================

/// True range (`ta.tr`).
pub fn true_range(bars: &[Bar], handle_na: bool) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    if n == 0 {
        return out;
    }
    out[0] = if handle_na {
        bars[0].high - bars[0].low
    } else {
        f64::NAN
    };
    for i in 1..n {
        let hl = bars[i].high - bars[i].low;
        let hc = (bars[i].high - bars[i - 1].close).abs();
        let lc = (bars[i].low - bars[i - 1].close).abs();
        out[i] = hl.max(hc).max(lc);
    }
    out
}

/// Average True Range (`ta.atr`: `ta.rma(ta.tr(true), len)`).
pub fn atr(bars: &[Bar], len: usize) -> Vec<f64> {
    rma(&true_range(bars, true), len)
}

/// Population standard deviation (`ta.stdev`).
pub fn stdev(src: &[f64], len: usize) -> Vec<f64> {
    let mean = sma(src, len);
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    for i in (len - 1)..n {
        if !mean[i].is_finite() {
            continue;
        }
        let m = mean[i];
        let var: f64 = src[(i + 1 - len)..=i]
            .iter()
            .map(|v| (v - m).powi(2))
            .sum::<f64>()
            / len as f64;
        out[i] = var.sqrt();
    }
    out
}

/// Population variance (`ta.variance`).
pub fn variance(src: &[f64], len: usize) -> Vec<f64> {
    stdev(src, len).into_iter().map(|s| s * s).collect()
}

/// Mean absolute deviation (`ta.dev`).
pub fn dev(src: &[f64], len: usize) -> Vec<f64> {
    let mean = sma(src, len);
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    for i in (len - 1)..n {
        if !mean[i].is_finite() {
            continue;
        }
        let m = mean[i];
        out[i] = src[(i + 1 - len)..=i]
            .iter()
            .map(|v| (v - m).abs())
            .sum::<f64>()
            / len as f64;
    }
    out
}

/// Bollinger Bands (`ta.bb`): `(middle, upper, lower)`.
pub fn bollinger(src: &[f64], len: usize, mult: f64) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let mid = sma(src, len);
    let sd = stdev(src, len);
    let upper = mid.iter().zip(&sd).map(|(m, s)| m + mult * s).collect();
    let lower = mid.iter().zip(&sd).map(|(m, s)| m - mult * s).collect();
    (mid, upper, lower)
}

/// Keltner Channels (`ta.kc`): `(middle, upper, lower)`.
pub fn keltner(
    bars: &[Bar],
    src: &[f64],
    len: usize,
    mult: f64,
    use_ema: bool,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let mid = if use_ema {
        ema(src, len)
    } else {
        sma(src, len)
    };
    let range = atr(bars, len);
    let upper = mid.iter().zip(&range).map(|(m, r)| m + mult * r).collect();
    let lower = mid.iter().zip(&range).map(|(m, r)| m - mult * r).collect();
    (mid, upper, lower)
}

/// Donchian Channels: `(upper, middle, lower)`.
pub fn donchian(bars: &[Bar], len: usize) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let highs: Vec<f64> = bars.iter().map(|b| b.high).collect();
    let lows: Vec<f64> = bars.iter().map(|b| b.low).collect();
    let hi = highest(&highs, len);
    let lo = lowest(&lows, len);
    let mid = hi.iter().zip(&lo).map(|(h, l)| (h + l) * 0.5).collect();
    (hi, mid, lo)
}

/// SuperTrend (`ta.supertrend(factor, atrPeriod)`): `(supertrend, direction)` where `-1` = uptrend, `+1` = downtrend (exact TradingView convention!).
pub fn supertrend(bars: &[Bar], factor: f64, atr_len: usize) -> (Vec<f64>, Vec<f64>) {
    let n = bars.len();
    let mut st = vec![f64::NAN; n];
    let mut dir = vec![f64::NAN; n];
    if n == 0 {
        return (st, dir);
    }
    let atr_v = atr(bars, atr_len);
    let mut upper = vec![f64::NAN; n];
    let mut lower = vec![f64::NAN; n];
    for i in 0..n {
        let hl2 = (bars[i].high + bars[i].low) * 0.5;
        let a = atr_v[i];
        if !a.is_finite() {
            continue;
        }
        let mut ub = hl2 + factor * a;
        let mut lb = hl2 - factor * a;
        if i > 0 && upper[i - 1].is_finite() {
            let prev_ub = upper[i - 1];
            let prev_lb = lower[i - 1];
            let prev_c = bars[i - 1].close;
            if !(ub < prev_ub || prev_c > prev_ub) {
                ub = prev_ub;
            }
            if !(lb > prev_lb || prev_c < prev_lb) {
                lb = prev_lb;
            }
        }
        upper[i] = ub;
        lower[i] = lb;
        let d = if i == 0 || !st[i - 1].is_finite() {
            1.0
        } else if (st[i - 1] - upper[i - 1]).abs() < 1e-12 {
            if bars[i].close > ub { -1.0 } else { 1.0 }
        } else if bars[i].close < lb {
            1.0
        } else {
            -1.0
        };
        dir[i] = d;
        st[i] = if d < 0.0 { lb } else { ub };
    }
    (st, dir)
}

/// Parabolic SAR (`ta.sar(start, inc, max)`).
pub fn sar(bars: &[Bar], start: f64, inc: f64, max_af: f64) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    if n < 2 {
        return out;
    }
    let mut is_long = bars[1].close >= bars[0].close;
    let mut af = start;
    let mut ep = if is_long {
        bars[0].high.max(bars[1].high)
    } else {
        bars[0].low.min(bars[1].low)
    };
    let mut cur = if is_long { bars[0].low } else { bars[0].high };
    out[1] = cur;
    for i in 2..n {
        let mut next = cur + af * (ep - cur);
        if is_long {
            next = next.min(bars[i - 1].low).min(bars[i - 2].low);
            if bars[i].low < next {
                is_long = false;
                next = ep;
                ep = bars[i].low;
                af = start;
            } else if bars[i].high > ep {
                ep = bars[i].high;
                af = (af + inc).min(max_af);
            }
        } else {
            next = next.max(bars[i - 1].high).max(bars[i - 2].high);
            if bars[i].high > next {
                is_long = true;
                next = ep;
                ep = bars[i].high;
                af = start;
            } else if bars[i].low < ep {
                ep = bars[i].low;
                af = (af + inc).min(max_af);
            }
        }
        cur = next;
        out[i] = cur;
    }
    out
}

// ============================================================================
// Momentum & Oscillators
// ============================================================================

/// Wilder RSI (`ta.rsi`).
pub fn rsi(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n <= len {
        return out;
    }
    let mut gains = vec![f64::NAN; n];
    let mut losses = vec![f64::NAN; n];
    for i in 1..n {
        if src[i].is_finite() && src[i - 1].is_finite() {
            let d = src[i] - src[i - 1];
            gains[i] = d.max(0.0);
            losses[i] = (-d).max(0.0);
        }
    }
    let avg_g = rma(&gains, len);
    let avg_l = rma(&losses, len);
    for i in 0..n {
        let (g, l) = (avg_g[i], avg_l[i]);
        if g.is_finite() && l.is_finite() {
            out[i] = if g == 0.0 && l == 0.0 {
                50.0
            } else if l == 0.0 {
                100.0
            } else {
                100.0 - 100.0 / (1.0 + g / l)
            };
        }
    }
    out
}

/// MACD (`ta.macd`): `(macd_line, signal_line, histogram)`.
pub fn macd(
    src: &[f64],
    fast: usize,
    slow: usize,
    signal: usize,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let f = ema(src, fast);
    let s = ema(src, slow);
    let line: Vec<f64> = f.iter().zip(&s).map(|(a, b)| a - b).collect();
    let sig = ema(&line, signal);
    let hist: Vec<f64> = line.iter().zip(&sig).map(|(a, b)| a - b).collect();
    (line, sig, hist)
}

/// Stochastic oscillator (`ta.stoch(source, high, low, length)`).
pub fn stoch(src: &[f64], high: &[f64], low: &[f64], len: usize) -> Vec<f64> {
    let n = src.len().min(high.len()).min(low.len());
    let hh = highest(high, len);
    let ll = lowest(low, len);
    let mut out = vec![f64::NAN; n];
    for i in 0..n {
        if src[i].is_finite() && hh[i].is_finite() && ll[i].is_finite() {
            let span = hh[i] - ll[i];
            out[i] = if span == 0.0 {
                50.0
            } else {
                100.0 * (src[i] - ll[i]) / span
            };
        }
    }
    out
}

/// Commodity Channel Index (`ta.cci`).
pub fn cci(src: &[f64], len: usize) -> Vec<f64> {
    let ma = sma(src, len);
    let md = dev(src, len);
    src.iter()
        .zip(&ma)
        .zip(&md)
        .map(|((&s, &m), &d)| {
            if !s.is_finite() || !m.is_finite() || !d.is_finite() || d == 0.0 {
                f64::NAN
            } else {
                (s - m) / (0.015 * d)
            }
        })
        .collect()
}

/// Money Flow Index (`ta.mfi`).
pub fn mfi(bars: &[Bar], len: usize) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n <= len {
        return out;
    }
    let tp: Vec<f64> = bars
        .iter()
        .map(|b| (b.high + b.low + b.close) / 3.0)
        .collect();
    let mut pos = vec![0.0; n];
    let mut neg = vec![0.0; n];
    for i in 1..n {
        let mf = tp[i] * bars[i].volume.max(0.0);
        if tp[i] > tp[i - 1] {
            pos[i] = mf;
        } else if tp[i] < tp[i - 1] {
            neg[i] = mf;
        }
    }
    for i in len..n {
        let p: f64 = pos[(i + 1 - len)..=i].iter().sum();
        let ng: f64 = neg[(i + 1 - len)..=i].iter().sum();
        out[i] = if ng == 0.0 {
            if p == 0.0 { 50.0 } else { 100.0 }
        } else {
            100.0 - 100.0 / (1.0 + p / ng)
        };
    }
    out
}

/// Momentum (`ta.mom`).
pub fn mom(src: &[f64], len: usize) -> Vec<f64> {
    change(src, len)
}

/// Rate of Change (`ta.roc`, percent).
pub fn roc(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 {
        return out;
    }
    for i in len..n {
        if src[i - len].is_finite() && src[i - len] != 0.0 {
            out[i] = 100.0 * (src[i] - src[i - len]) / src[i - len];
        }
    }
    out
}

/// Williams %R (`ta.wpr`).
pub fn wpr(bars: &[Bar], len: usize) -> Vec<f64> {
    let highs: Vec<f64> = bars.iter().map(|b| b.high).collect();
    let lows: Vec<f64> = bars.iter().map(|b| b.low).collect();
    let hh = highest(&highs, len);
    let ll = lowest(&lows, len);
    bars.iter()
        .enumerate()
        .map(|(i, b)| {
            let span = hh[i] - ll[i];
            if !span.is_finite() || span == 0.0 {
                f64::NAN
            } else {
                -100.0 * (hh[i] - b.close) / span
            }
        })
        .collect()
}

/// Chande Momentum Oscillator (`ta.cmo`).
pub fn cmo(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n <= len {
        return out;
    }
    for i in len..n {
        let mut up = 0.0;
        let mut dn = 0.0;
        for j in (i + 1 - len)..=i {
            let d = src[j] - src[j - 1];
            if d > 0.0 {
                up += d;
            } else {
                dn -= d;
            }
        }
        out[i] = if up + dn == 0.0 {
            0.0
        } else {
            100.0 * (up - dn) / (up + dn)
        };
    }
    out
}

/// True Strength Index (`ta.tsi`).
pub fn tsi(src: &[f64], short_len: usize, long_len: usize) -> Vec<f64> {
    let pc = change(src, 1);
    let apc: Vec<f64> = pc.iter().map(|v| v.abs()).collect();
    let ds = ema(&ema(&pc, long_len), short_len);
    let ads = ema(&ema(&apc, long_len), short_len);
    ds.iter()
        .zip(&ads)
        .map(|(&a, &b)| {
            if b.is_finite() && b != 0.0 {
                a / b
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// DMI / ADX (`ta.dmi(diLength, adxSmoothing)`): `(+DI, -DI, ADX)`.
pub fn dmi(bars: &[Bar], di_len: usize, adx_len: usize) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = bars.len();
    let mut plus_dm = vec![f64::NAN; n];
    let mut minus_dm = vec![f64::NAN; n];
    for i in 1..n {
        let up = bars[i].high - bars[i - 1].high;
        let down = bars[i - 1].low - bars[i].low;
        plus_dm[i] = if up > down && up > 0.0 { up } else { 0.0 };
        minus_dm[i] = if down > up && down > 0.0 { down } else { 0.0 };
    }
    let tr_s = rma(&true_range(bars, true), di_len);
    let p_s = rma(&plus_dm, di_len);
    let m_s = rma(&minus_dm, di_len);
    let mut plus_di = vec![f64::NAN; n];
    let mut minus_di = vec![f64::NAN; n];
    let mut dx = vec![f64::NAN; n];
    for i in 0..n {
        if tr_s[i].is_finite() && tr_s[i] > 0.0 && p_s[i].is_finite() && m_s[i].is_finite() {
            let p = 100.0 * p_s[i] / tr_s[i];
            let m = 100.0 * m_s[i] / tr_s[i];
            plus_di[i] = p;
            minus_di[i] = m;
            dx[i] = if p + m > 0.0 {
                100.0 * (p - m).abs() / (p + m)
            } else {
                0.0
            };
        }
    }
    let adx = rma(&dx, adx_len);
    (plus_di, minus_di, adx)
}

/// Ichimoku Cloud: `(tenkan, kijun, senkou_a, senkou_b, chikou)`.
pub fn ichimoku(
    bars: &[Bar],
    conv: usize,
    base: usize,
    span_b: usize,
    displacement: usize,
) -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
    let (_, tenkan, _) = donchian(bars, conv);
    let (_, kijun, _) = donchian(bars, base);
    let (_, sb_raw, _) = donchian(bars, span_b);
    let n = bars.len();
    let mut sa = vec![f64::NAN; n];
    let mut sb = vec![f64::NAN; n];
    let mut chikou = vec![f64::NAN; n];
    for i in 0..n {
        if i >= displacement {
            let src_i = i - displacement;
            sa[i] = (tenkan[src_i] + kijun[src_i]) * 0.5;
            sb[i] = sb_raw[src_i];
        }
        if i + displacement < n {
            chikou[i] = bars[i + displacement].close;
        }
    }
    (tenkan, kijun, sa, sb, chikou)
}

// ============================================================================
// Volume & VWAP
// ============================================================================

/// Session VWAP (resets each UTC day).
pub fn vwap(bars: &[Bar]) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    let mut cur_day = i64::MIN;
    let mut pv = 0.0;
    let mut v = 0.0;
    for (i, b) in bars.iter().enumerate() {
        let day = b.time.div_euclid(86_400);
        if day != cur_day {
            cur_day = day;
            pv = 0.0;
            v = 0.0;
        }
        let tp = (b.high + b.low + b.close) / 3.0;
        let vol = b.volume.max(0.0);
        pv += tp * vol;
        v += vol;
        if v > 0.0 {
            out[i] = pv / v;
        }
    }
    out
}

/// On-Balance Volume (OBV).
pub fn obv(bars: &[Bar]) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![0.0; n];
    for i in 1..n {
        let v = bars[i].volume.max(0.0);
        out[i] = if bars[i].close > bars[i - 1].close {
            out[i - 1] + v
        } else if bars[i].close < bars[i - 1].close {
            out[i - 1] - v
        } else {
            out[i - 1]
        };
    }
    out
}

/// Chaikin Money Flow (CMF).
pub fn cmf(bars: &[Bar], len: usize) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    let mfv: Vec<f64> = bars
        .iter()
        .map(|b| {
            let span = b.high - b.low;
            if span == 0.0 {
                0.0
            } else {
                ((b.close - b.low) - (b.high - b.close)) / span * b.volume.max(0.0)
            }
        })
        .collect();
    for i in (len - 1)..n {
        let num: f64 = mfv[(i + 1 - len)..=i].iter().sum();
        let den: f64 = bars[(i + 1 - len)..=i]
            .iter()
            .map(|b| b.volume.max(0.0))
            .sum();
        if den > 0.0 {
            out[i] = num / den;
        }
    }
    out
}

// ============================================================================
// Extremes, Pivots, Crosses & Series Helpers
// ============================================================================

pub fn highest(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    for i in (len - 1)..n {
        let mut best = f64::NEG_INFINITY;
        let mut ok = true;
        for &v in &src[(i + 1 - len)..=i] {
            if !v.is_finite() {
                ok = false;
                break;
            }
            if v > best {
                best = v;
            }
        }
        if ok && best.is_finite() {
            out[i] = best;
        }
    }
    out
}

pub fn lowest(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    for i in (len - 1)..n {
        let mut best = f64::INFINITY;
        let mut ok = true;
        for &v in &src[(i + 1 - len)..=i] {
            if !v.is_finite() {
                ok = false;
                break;
            }
            if v < best {
                best = v;
            }
        }
        if ok && best.is_finite() {
            out[i] = best;
        }
    }
    out
}

pub fn highestbars(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    for i in (len - 1)..n {
        let mut best = f64::NEG_INFINITY;
        let mut best_off = 0i64;
        for off in 0..len {
            let v = src[i - off];
            if v.is_finite() && v > best {
                best = v;
                best_off = -(off as i64);
            }
        }
        if best.is_finite() {
            out[i] = best_off as f64;
        }
    }
    out
}

pub fn lowestbars(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    for i in (len - 1)..n {
        let mut best = f64::INFINITY;
        let mut best_off = 0i64;
        for off in 0..len {
            let v = src[i - off];
            if v.is_finite() && v < best {
                best = v;
                best_off = -(off as i64);
            }
        }
        if best.is_finite() {
            out[i] = best_off as f64;
        }
    }
    out
}

pub fn pivothigh(src: &[f64], left: usize, right: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if n <= left + right {
        return out;
    }
    for i in (left + right)..n {
        let p = i - right;
        let v = src[p];
        if !v.is_finite() {
            continue;
        }
        let mut ok = true;
        for j in (p - left)..p {
            if !src[j].is_finite() || src[j] > v {
                ok = false;
                break;
            }
        }
        if ok {
            for j in (p + 1)..=(p + right) {
                if !src[j].is_finite() || src[j] >= v {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            out[i] = v;
        }
    }
    out
}

pub fn pivotlow(src: &[f64], left: usize, right: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if n <= left + right {
        return out;
    }
    for i in (left + right)..n {
        let p = i - right;
        let v = src[p];
        if !v.is_finite() {
            continue;
        }
        let mut ok = true;
        for j in (p - left)..p {
            if !src[j].is_finite() || src[j] < v {
                ok = false;
                break;
            }
        }
        if ok {
            for j in (p + 1)..=(p + right) {
                if !src[j].is_finite() || src[j] <= v {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            out[i] = v;
        }
    }
    out
}

pub fn change(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    for i in len..n {
        out[i] = src[i] - src[i - len];
    }
    out
}

pub fn cum(src: &[f64]) -> Vec<f64> {
    let mut sum = 0.0;
    src.iter()
        .map(|&v| {
            if v.is_finite() {
                sum += v;
            }
            sum
        })
        .collect()
}

pub fn correlation(a: &[f64], b: &[f64], len: usize) -> Vec<f64> {
    let n = a.len().min(b.len());
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    for i in (len - 1)..n {
        let sa = &a[(i + 1 - len)..=i];
        let sb = &b[(i + 1 - len)..=i];
        if sa.iter().any(|x| !x.is_finite()) || sb.iter().any(|x| !x.is_finite()) {
            continue;
        }
        let ma = sa.iter().sum::<f64>() / len as f64;
        let mb = sb.iter().sum::<f64>() / len as f64;
        let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
        for (&x, &y) in sa.iter().zip(sb) {
            let da = x - ma;
            let db = y - mb;
            cov += da * db;
            va += da * da;
            vb += db * db;
        }
        if va > 0.0 && vb > 0.0 {
            out[i] = cov / (va * vb).sqrt();
        }
    }
    out
}

pub fn median(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n < len {
        return out;
    }
    let mut buf = Vec::with_capacity(len);
    for i in (len - 1)..n {
        buf.clear();
        for &v in &src[(i + 1 - len)..=i] {
            if v.is_finite() {
                buf.push(v);
            }
        }
        if buf.len() == len {
            buf.sort_by(|a, b| a.partial_cmp(b).unwrap());
            out[i] = if len % 2 == 1 {
                buf[len / 2]
            } else {
                0.5 * (buf[len / 2 - 1] + buf[len / 2])
            };
        }
    }
    out
}

pub fn percentrank(src: &[f64], len: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if len == 0 || n <= len {
        return out;
    }
    for i in len..n {
        let cur = src[i];
        if !cur.is_finite() {
            continue;
        }
        let count = src[(i - len)..i]
            .iter()
            .filter(|&&v| v.is_finite() && v <= cur)
            .count();
        out[i] = 100.0 * count as f64 / len as f64;
    }
    out
}

pub fn choppiness(bars: &[Bar], len: usize) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    if len <= 1 || n < len {
        return out;
    }
    let tr = true_range(bars, true);
    let highs: Vec<f64> = bars.iter().map(|b| b.high).collect();
    let lows: Vec<f64> = bars.iter().map(|b| b.low).collect();
    let hh = highest(&highs, len);
    let ll = lowest(&lows, len);
    let log_len = (len as f64).log10();
    for i in (len - 1)..n {
        let tr_sum: f64 = tr[(i + 1 - len)..=i].iter().filter(|v| v.is_finite()).sum();
        let range = hh[i] - ll[i];
        if range > 0.0 && tr_sum > 0.0 {
            out[i] = 100.0 * (tr_sum / range).log10() / log_len;
        }
    }
    out
}

// ============================================================================
// Built-in Study Catalog & Unified Compute API (for Android, iOS, Web Charts!)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudyCatalogItem {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub overlay: bool,
    pub default_period: usize,
    pub description: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudySeries {
    pub name: String,
    pub color: String,
    pub style: String, // "line" | "histogram" | "dots" | "band"
    pub values: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudyResult {
    pub id: String,
    pub name: String,
    pub overlay: bool,
    pub series: Vec<StudySeries>,
}

pub fn study_catalog() -> Vec<StudyCatalogItem> {
    vec![
        // Moving Averages
        StudyCatalogItem {
            id: "ema",
            name: "EMA",
            category: "Moving averages",
            overlay: true,
            default_period: 21,
            description: "Exponential moving average",
        },
        StudyCatalogItem {
            id: "sma",
            name: "SMA",
            category: "Moving averages",
            overlay: true,
            default_period: 50,
            description: "Simple moving average",
        },
        StudyCatalogItem {
            id: "wma",
            name: "WMA",
            category: "Moving averages",
            overlay: true,
            default_period: 20,
            description: "Weighted moving average",
        },
        StudyCatalogItem {
            id: "rma",
            name: "RMA (SMMA)",
            category: "Moving averages",
            overlay: true,
            default_period: 20,
            description: "Wilder smoothed moving average",
        },
        StudyCatalogItem {
            id: "hma",
            name: "Hull MA (HMA)",
            category: "Moving averages",
            overlay: true,
            default_period: 21,
            description: "Fast low-lag Hull moving average",
        },
        StudyCatalogItem {
            id: "vwma",
            name: "VWMA",
            category: "Moving averages",
            overlay: true,
            default_period: 20,
            description: "Volume-weighted moving average",
        },
        StudyCatalogItem {
            id: "dema",
            name: "DEMA",
            category: "Moving averages",
            overlay: true,
            default_period: 21,
            description: "Double exponential moving average",
        },
        StudyCatalogItem {
            id: "tema",
            name: "TEMA",
            category: "Moving averages",
            overlay: true,
            default_period: 21,
            description: "Triple exponential moving average",
        },
        StudyCatalogItem {
            id: "alma",
            name: "ALMA",
            category: "Moving averages",
            overlay: true,
            default_period: 20,
            description: "Arnaud Legoux Gaussian moving average",
        },
        StudyCatalogItem {
            id: "linreg",
            name: "Linear Regression",
            category: "Moving averages",
            overlay: true,
            default_period: 20,
            description: "Least-squares moving regression line",
        },
        StudyCatalogItem {
            id: "vwap",
            name: "VWAP",
            category: "Volume",
            overlay: true,
            default_period: 1,
            description: "Session volume-weighted average price",
        },
        // Trend & Volatility Overlays
        StudyCatalogItem {
            id: "supertrend",
            name: "SuperTrend",
            category: "Trend",
            overlay: true,
            default_period: 10,
            description: "ATR-based trend trailing band",
        },
        StudyCatalogItem {
            id: "bb",
            name: "Bollinger Bands",
            category: "Volatility",
            overlay: true,
            default_period: 20,
            description: "SMA +/- 2 standard deviations",
        },
        StudyCatalogItem {
            id: "kc",
            name: "Keltner Channels",
            category: "Volatility",
            overlay: true,
            default_period: 20,
            description: "EMA +/- 2 ATR channel",
        },
        StudyCatalogItem {
            id: "donchian",
            name: "Donchian Channels",
            category: "Volatility",
            overlay: true,
            default_period: 20,
            description: "N-bar highest high and lowest low",
        },
        StudyCatalogItem {
            id: "ichimoku",
            name: "Ichimoku Cloud",
            category: "Trend",
            overlay: true,
            default_period: 9,
            description: "Tenkan, Kijun, Senkou A/B and Chikou",
        },
        StudyCatalogItem {
            id: "sar",
            name: "Parabolic SAR",
            category: "Trend",
            overlay: true,
            default_period: 2,
            description: "Stop-and-reverse trend dots",
        },
        // Momentum & Oscillators (Sub-panes)
        StudyCatalogItem {
            id: "rsi",
            name: "RSI",
            category: "Momentum",
            overlay: false,
            default_period: 14,
            description: "Wilder Relative Strength Index (0-100)",
        },
        StudyCatalogItem {
            id: "macd",
            name: "MACD",
            category: "Momentum",
            overlay: false,
            default_period: 12,
            description: "12/26/9 Moving Average Convergence Divergence",
        },
        StudyCatalogItem {
            id: "stoch",
            name: "Stochastic",
            category: "Momentum",
            overlay: false,
            default_period: 14,
            description: "%K and %D stochastic oscillator",
        },
        StudyCatalogItem {
            id: "stoch_rsi",
            name: "Stochastic RSI",
            category: "Momentum",
            overlay: false,
            default_period: 14,
            description: "Stochastic applied to RSI",
        },
        StudyCatalogItem {
            id: "adx",
            name: "ADX / DMI",
            category: "Trend",
            overlay: false,
            default_period: 14,
            description: "Average Directional Index with +DI and -DI",
        },
        StudyCatalogItem {
            id: "atr",
            name: "ATR",
            category: "Volatility",
            overlay: false,
            default_period: 14,
            description: "Average True Range volatility",
        },
        StudyCatalogItem {
            id: "cci",
            name: "CCI",
            category: "Momentum",
            overlay: false,
            default_period: 20,
            description: "Commodity Channel Index",
        },
        StudyCatalogItem {
            id: "mfi",
            name: "Money Flow Index",
            category: "Volume",
            overlay: false,
            default_period: 14,
            description: "Volume-weighted RSI",
        },
        StudyCatalogItem {
            id: "wpr",
            name: "Williams %R",
            category: "Momentum",
            overlay: false,
            default_period: 14,
            description: "Overbought/oversold momentum (-100 to 0)",
        },
        StudyCatalogItem {
            id: "roc",
            name: "Rate of Change",
            category: "Momentum",
            overlay: false,
            default_period: 12,
            description: "Percentage price change over N bars",
        },
        StudyCatalogItem {
            id: "mom",
            name: "Momentum",
            category: "Momentum",
            overlay: false,
            default_period: 10,
            description: "Close minus close N bars ago",
        },
        StudyCatalogItem {
            id: "cmo",
            name: "Chande Momentum",
            category: "Momentum",
            overlay: false,
            default_period: 14,
            description: "Chande Momentum Oscillator (-100 to +100)",
        },
        StudyCatalogItem {
            id: "tsi",
            name: "True Strength Index",
            category: "Momentum",
            overlay: false,
            default_period: 25,
            description: "Double-smoothed momentum oscillator",
        },
        StudyCatalogItem {
            id: "obv",
            name: "On-Balance Volume",
            category: "Volume",
            overlay: false,
            default_period: 1,
            description: "Cumulative signed volume flow",
        },
        StudyCatalogItem {
            id: "cmf",
            name: "Chaikin Money Flow",
            category: "Volume",
            overlay: false,
            default_period: 20,
            description: "Accumulation/distribution volume pressure",
        },
        StudyCatalogItem {
            id: "chop",
            name: "Choppiness Index",
            category: "Volatility",
            overlay: false,
            default_period: 14,
            description: "Measures trending vs ranging regime (0-100)",
        },
        StudyCatalogItem {
            id: "stdev",
            name: "Std Deviation",
            category: "Volatility",
            overlay: false,
            default_period: 20,
            description: "Rolling population standard deviation",
        },
    ]
}

fn opt(v: Vec<f64>) -> Vec<Option<f64>> {
    v.into_iter()
        .map(|x| if x.is_finite() { Some(x) } else { None })
        .collect()
}

pub fn compute_study(
    bars: &[Bar],
    id: &str,
    period: usize,
    param2: Option<f64>,
) -> Result<StudyResult, String> {
    let p = period.clamp(1, 5000);
    let close: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let high: Vec<f64> = bars.iter().map(|b| b.high).collect();
    let low: Vec<f64> = bars.iter().map(|b| b.low).collect();
    let vol: Vec<f64> = bars.iter().map(|b| b.volume).collect();
    let series_one = |name: String, color: &str, style: &str, vals: Vec<f64>| {
        vec![StudySeries {
            name,
            color: color.into(),
            style: style.into(),
            values: opt(vals),
        }]
    };

    match id.to_ascii_lowercase().as_str() {
        "ema" => Ok(StudyResult {
            id: "ema".into(),
            name: format!("EMA {p}"),
            overlay: true,
            series: series_one(format!("EMA {p}"), "#D9A441", "line", ema(&close, p)),
        }),
        "sma" => Ok(StudyResult {
            id: "sma".into(),
            name: format!("SMA {p}"),
            overlay: true,
            series: series_one(format!("SMA {p}"), "#4DA3FF", "line", sma(&close, p)),
        }),
        "wma" => Ok(StudyResult {
            id: "wma".into(),
            name: format!("WMA {p}"),
            overlay: true,
            series: series_one(format!("WMA {p}"), "#52C9C0", "line", wma(&close, p)),
        }),
        "rma" => Ok(StudyResult {
            id: "rma".into(),
            name: format!("RMA {p}"),
            overlay: true,
            series: series_one(format!("RMA {p}"), "#B07CE8", "line", rma(&close, p)),
        }),
        "hma" => Ok(StudyResult {
            id: "hma".into(),
            name: format!("HMA {p}"),
            overlay: true,
            series: series_one(format!("HMA {p}"), "#3FBF7F", "line", hma(&close, p)),
        }),
        "vwma" => Ok(StudyResult {
            id: "vwma".into(),
            name: format!("VWMA {p}"),
            overlay: true,
            series: series_one(
                format!("VWMA {p}"),
                "#E07A5F",
                "line",
                vwma(&close, &vol, p),
            ),
        }),
        "dema" => Ok(StudyResult {
            id: "dema".into(),
            name: format!("DEMA {p}"),
            overlay: true,
            series: series_one(format!("DEMA {p}"), "#4DA3FF", "line", dema(&close, p)),
        }),
        "tema" => Ok(StudyResult {
            id: "tema".into(),
            name: format!("TEMA {p}"),
            overlay: true,
            series: series_one(format!("TEMA {p}"), "#52C9C0", "line", tema(&close, p)),
        }),
        "alma" => Ok(StudyResult {
            id: "alma".into(),
            name: format!("ALMA {p}"),
            overlay: true,
            series: series_one(
                format!("ALMA {p}"),
                "#D9A441",
                "line",
                alma(&close, p, 0.85, 6.0),
            ),
        }),
        "linreg" => Ok(StudyResult {
            id: "linreg".into(),
            name: format!("LinReg {p}"),
            overlay: true,
            series: series_one(
                format!("LinReg {p}"),
                "#B07CE8",
                "line",
                linreg(&close, p, 0),
            ),
        }),
        "vwap" => Ok(StudyResult {
            id: "vwap".into(),
            name: "VWAP".into(),
            overlay: true,
            series: series_one("VWAP".into(), "#52C9C0", "line", vwap(bars)),
        }),
        "supertrend" => {
            let mult = param2.unwrap_or(3.0);
            let (st, dir) = supertrend(bars, mult, p);
            let up: Vec<f64> = st
                .iter()
                .zip(&dir)
                .map(|(&s, &d)| if d < 0.0 { s } else { f64::NAN })
                .collect();
            let dn: Vec<f64> = st
                .iter()
                .zip(&dir)
                .map(|(&s, &d)| if d > 0.0 { s } else { f64::NAN })
                .collect();
            Ok(StudyResult {
                id: "supertrend".into(),
                name: format!("SuperTrend ({p}, {mult})"),
                overlay: true,
                series: vec![
                    StudySeries {
                        name: "Up".into(),
                        color: "#3FBF7F".into(),
                        style: "line".into(),
                        values: opt(up),
                    },
                    StudySeries {
                        name: "Down".into(),
                        color: "#E0524F".into(),
                        style: "line".into(),
                        values: opt(dn),
                    },
                ],
            })
        }
        "bb" => {
            let mult = param2.unwrap_or(2.0);
            let (mid, up, lo) = bollinger(&close, p, mult);
            Ok(StudyResult {
                id: "bb".into(),
                name: format!("Bollinger ({p}, {mult})"),
                overlay: true,
                series: vec![
                    StudySeries {
                        name: "Upper".into(),
                        color: "#7FA8D9".into(),
                        style: "band".into(),
                        values: opt(up),
                    },
                    StudySeries {
                        name: "Basis".into(),
                        color: "#D9A441".into(),
                        style: "line".into(),
                        values: opt(mid),
                    },
                    StudySeries {
                        name: "Lower".into(),
                        color: "#7FA8D9".into(),
                        style: "band".into(),
                        values: opt(lo),
                    },
                ],
            })
        }
        "kc" => {
            let mult = param2.unwrap_or(2.0);
            let (mid, up, lo) = keltner(bars, &close, p, mult, true);
            Ok(StudyResult {
                id: "kc".into(),
                name: format!("Keltner ({p}, {mult})"),
                overlay: true,
                series: vec![
                    StudySeries {
                        name: "Upper".into(),
                        color: "#52C9C0".into(),
                        style: "band".into(),
                        values: opt(up),
                    },
                    StudySeries {
                        name: "Basis".into(),
                        color: "#52C9C0".into(),
                        style: "line".into(),
                        values: opt(mid),
                    },
                    StudySeries {
                        name: "Lower".into(),
                        color: "#52C9C0".into(),
                        style: "band".into(),
                        values: opt(lo),
                    },
                ],
            })
        }
        "donchian" => {
            let (hi, mid, lo) = donchian(bars, p);
            Ok(StudyResult {
                id: "donchian".into(),
                name: format!("Donchian {p}"),
                overlay: true,
                series: vec![
                    StudySeries {
                        name: "Upper".into(),
                        color: "#4DA3FF".into(),
                        style: "band".into(),
                        values: opt(hi),
                    },
                    StudySeries {
                        name: "Middle".into(),
                        color: "#8A97A8".into(),
                        style: "line".into(),
                        values: opt(mid),
                    },
                    StudySeries {
                        name: "Lower".into(),
                        color: "#4DA3FF".into(),
                        style: "band".into(),
                        values: opt(lo),
                    },
                ],
            })
        }
        "ichimoku" => {
            let (tenkan, kijun, sa, sb, chikou) = ichimoku(bars, p, 26, 52, 26);
            Ok(StudyResult {
                id: "ichimoku".into(),
                name: "Ichimoku Cloud".into(),
                overlay: true,
                series: vec![
                    StudySeries {
                        name: "Tenkan".into(),
                        color: "#4DA3FF".into(),
                        style: "line".into(),
                        values: opt(tenkan),
                    },
                    StudySeries {
                        name: "Kijun".into(),
                        color: "#E0524F".into(),
                        style: "line".into(),
                        values: opt(kijun),
                    },
                    StudySeries {
                        name: "Senkou A".into(),
                        color: "#3FBF7F".into(),
                        style: "band".into(),
                        values: opt(sa),
                    },
                    StudySeries {
                        name: "Senkou B".into(),
                        color: "#E0524F".into(),
                        style: "band".into(),
                        values: opt(sb),
                    },
                    StudySeries {
                        name: "Chikou".into(),
                        color: "#B07CE8".into(),
                        style: "line".into(),
                        values: opt(chikou),
                    },
                ],
            })
        }
        "sar" => Ok(StudyResult {
            id: "sar".into(),
            name: "Parabolic SAR".into(),
            overlay: true,
            series: series_one("SAR".into(), "#D9A441", "dots", sar(bars, 0.02, 0.02, 0.2)),
        }),
        "rsi" => Ok(StudyResult {
            id: "rsi".into(),
            name: format!("RSI {p}"),
            overlay: false,
            series: series_one(format!("RSI {p}"), "#B07CE8", "line", rsi(&close, p)),
        }),
        "macd" => {
            let (line, sig, hist) = macd(&close, 12, 26, 9);
            Ok(StudyResult {
                id: "macd".into(),
                name: "MACD (12, 26, 9)".into(),
                overlay: false,
                series: vec![
                    StudySeries {
                        name: "Histogram".into(),
                        color: "#3FBF7F".into(),
                        style: "histogram".into(),
                        values: opt(hist),
                    },
                    StudySeries {
                        name: "MACD".into(),
                        color: "#4DA3FF".into(),
                        style: "line".into(),
                        values: opt(line),
                    },
                    StudySeries {
                        name: "Signal".into(),
                        color: "#E0A106".into(),
                        style: "line".into(),
                        values: opt(sig),
                    },
                ],
            })
        }
        "stoch" => {
            let k = sma(&stoch(&close, &high, &low, p), 3);
            let d = sma(&k, 3);
            Ok(StudyResult {
                id: "stoch".into(),
                name: format!("Stoch ({p}, 3, 3)"),
                overlay: false,
                series: vec![
                    StudySeries {
                        name: "%K".into(),
                        color: "#4DA3FF".into(),
                        style: "line".into(),
                        values: opt(k),
                    },
                    StudySeries {
                        name: "%D".into(),
                        color: "#E0A106".into(),
                        style: "line".into(),
                        values: opt(d),
                    },
                ],
            })
        }
        "stoch_rsi" => {
            let r = rsi(&close, p);
            let k = sma(&stoch(&r, &r, &r, p), 3);
            let d = sma(&k, 3);
            Ok(StudyResult {
                id: "stoch_rsi".into(),
                name: format!("Stoch RSI {p}"),
                overlay: false,
                series: vec![
                    StudySeries {
                        name: "%K".into(),
                        color: "#4DA3FF".into(),
                        style: "line".into(),
                        values: opt(k),
                    },
                    StudySeries {
                        name: "%D".into(),
                        color: "#E0A106".into(),
                        style: "line".into(),
                        values: opt(d),
                    },
                ],
            })
        }
        "adx" => {
            let (pdi, mdi, adx_v) = dmi(bars, p, p);
            Ok(StudyResult {
                id: "adx".into(),
                name: format!("ADX / DMI {p}"),
                overlay: false,
                series: vec![
                    StudySeries {
                        name: "ADX".into(),
                        color: "#D9A441".into(),
                        style: "line".into(),
                        values: opt(adx_v),
                    },
                    StudySeries {
                        name: "+DI".into(),
                        color: "#3FBF7F".into(),
                        style: "line".into(),
                        values: opt(pdi),
                    },
                    StudySeries {
                        name: "-DI".into(),
                        color: "#E0524F".into(),
                        style: "line".into(),
                        values: opt(mdi),
                    },
                ],
            })
        }
        "atr" => Ok(StudyResult {
            id: "atr".into(),
            name: format!("ATR {p}"),
            overlay: false,
            series: series_one(format!("ATR {p}"), "#E07A5F", "line", atr(bars, p)),
        }),
        "cci" => Ok(StudyResult {
            id: "cci".into(),
            name: format!("CCI {p}"),
            overlay: false,
            series: series_one(format!("CCI {p}"), "#52C9C0", "line", cci(&close, p)),
        }),
        "mfi" => Ok(StudyResult {
            id: "mfi".into(),
            name: format!("MFI {p}"),
            overlay: false,
            series: series_one(format!("MFI {p}"), "#B07CE8", "line", mfi(bars, p)),
        }),
        "wpr" => Ok(StudyResult {
            id: "wpr".into(),
            name: format!("Williams %R {p}"),
            overlay: false,
            series: series_one(format!("%R {p}"), "#4DA3FF", "line", wpr(bars, p)),
        }),
        "roc" => Ok(StudyResult {
            id: "roc".into(),
            name: format!("ROC {p}"),
            overlay: false,
            series: series_one(format!("ROC {p}"), "#52C9C0", "line", roc(&close, p)),
        }),
        "mom" => Ok(StudyResult {
            id: "mom".into(),
            name: format!("Momentum {p}"),
            overlay: false,
            series: series_one(format!("Mom {p}"), "#4DA3FF", "line", mom(&close, p)),
        }),
        "cmo" => Ok(StudyResult {
            id: "cmo".into(),
            name: format!("CMO {p}"),
            overlay: false,
            series: series_one(format!("CMO {p}"), "#B07CE8", "line", cmo(&close, p)),
        }),
        "tsi" => Ok(StudyResult {
            id: "tsi".into(),
            name: "TSI (25, 13)".into(),
            overlay: false,
            series: series_one("TSI".into(), "#4DA3FF", "line", tsi(&close, 13, p)),
        }),
        "obv" => Ok(StudyResult {
            id: "obv".into(),
            name: "OBV".into(),
            overlay: false,
            series: series_one("OBV".into(), "#3FBF7F", "line", obv(bars)),
        }),
        "cmf" => Ok(StudyResult {
            id: "cmf".into(),
            name: format!("CMF {p}"),
            overlay: false,
            series: series_one(format!("CMF {p}"), "#3FBF7F", "line", cmf(bars, p)),
        }),
        "chop" => Ok(StudyResult {
            id: "chop".into(),
            name: format!("Choppiness {p}"),
            overlay: false,
            series: series_one(format!("CHOP {p}"), "#E0A106", "line", choppiness(bars, p)),
        }),
        "stdev" => Ok(StudyResult {
            id: "stdev".into(),
            name: format!("StdDev {p}"),
            overlay: false,
            series: series_one(format!("StdDev {p}"), "#7FA8D9", "line", stdev(&close, p)),
        }),
        other => Err(format!("unknown study `{other}`")),
    }
}
