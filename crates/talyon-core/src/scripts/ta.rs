//! The indicator maths behind the script built-ins. Pure functions over
//! slices, every one O(n) so a single call stays cheap whatever its length.
//!
//! NaN means "no value yet" (Pine's `na`). The rules, the same everywhere:
//! - a windowed study (sma, stdev, highest, lowest) is NaN while its window
//!   holds a NaN or is not yet full;
//! - a running study (ema, rma, rsi, atr) starts after any leading NaNs, and
//!   a NaN later on gives NaN at that bar without disturbing its state.

use std::collections::VecDeque;

use crate::model::Bar;

/// How many NaNs sit in each trailing window of `len`, as a running count.
fn nan_windows(src: &[f64], len: usize) -> impl Iterator<Item = (usize, bool)> + '_ {
    let mut nans = 0usize;
    src.iter().enumerate().map(move |(i, v)| {
        nans += v.is_nan() as usize;
        if i >= len {
            nans -= src[i - len].is_nan() as usize;
        }
        (i, i + 1 >= len && nans == 0)
    })
}

pub fn sma(src: &[f64], len: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; src.len()];
    let mut sum = 0.0;
    for (i, full) in nan_windows(src, len) {
        if !src[i].is_nan() {
            sum += src[i];
        }
        if i >= len && !src[i - len].is_nan() {
            sum -= src[i - len];
        }
        if full {
            out[i] = sum / len as f64;
        }
    }
    out
}

/// Population standard deviation over `len` bars (Pine's `ta.stdev`).
pub fn stdev(src: &[f64], len: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; src.len()];
    // Centre on a reference value so prices near 4000 do not cancel away.
    let reference = src.iter().copied().find(|v| !v.is_nan()).unwrap_or(0.0);
    let (mut s, mut sq) = (0.0, 0.0);
    for (i, full) in nan_windows(src, len) {
        if !src[i].is_nan() {
            let d = src[i] - reference;
            s += d;
            sq += d * d;
        }
        if i >= len && !src[i - len].is_nan() {
            let d = src[i - len] - reference;
            s -= d;
            sq -= d * d;
        }
        if full {
            let n = len as f64;
            let var = (sq / n - (s / n) * (s / n)).max(0.0);
            out[i] = var.sqrt();
        }
    }
    out
}

fn extreme(src: &[f64], len: usize, better: impl Fn(f64, f64) -> bool) -> Vec<f64> {
    let mut out = vec![f64::NAN; src.len()];
    let mut q: VecDeque<usize> = VecDeque::new();
    for (i, full) in nan_windows(src, len) {
        while q.front().is_some_and(|&j| j + len <= i) {
            q.pop_front();
        }
        if !src[i].is_nan() {
            while q.back().is_some_and(|&j| !better(src[j], src[i])) {
                q.pop_back();
            }
            q.push_back(i);
        }
        if full {
            out[i] = src[*q.front().expect("a full window has a value")];
        }
    }
    out
}

pub fn highest(src: &[f64], len: usize) -> Vec<f64> {
    extreme(src, len, |kept, new| kept > new)
}

pub fn lowest(src: &[f64], len: usize) -> Vec<f64> {
    extreme(src, len, |kept, new| kept < new)
}

/// An average that starts as the simple mean of the first `len` values and
/// then moves by `alpha` a bar.
fn running(src: &[f64], len: usize, alpha: f64) -> Vec<f64> {
    let mut out = vec![f64::NAN; src.len()];
    let Some(start) = src.iter().position(|v| !v.is_nan()) else {
        return out;
    };
    let mut state: Option<f64> = None;
    let (mut seed, mut seen) = (0.0, 0usize);
    for i in start..src.len() {
        let v = src[i];
        if v.is_nan() {
            continue;
        }
        match state {
            None => {
                seed += v;
                seen += 1;
                if seen == len {
                    let s = seed / len as f64;
                    state = Some(s);
                    out[i] = s;
                }
            }
            Some(prev) => {
                let s = alpha * v + (1.0 - alpha) * prev;
                state = Some(s);
                out[i] = s;
            }
        }
    }
    out
}

/// Exponential average, seeded with the simple mean (Pine's `ta.ema`).
pub fn ema(src: &[f64], len: usize) -> Vec<f64> {
    running(src, len, 2.0 / (len as f64 + 1.0))
}

/// Wilder's average, seeded with the simple mean (Pine's `ta.rma`).
pub fn rma(src: &[f64], len: usize) -> Vec<f64> {
    running(src, len, 1.0 / len as f64)
}

/// Wilder's RSI (Pine's `ta.rsi`): 50 when nothing moved, 100 when nothing fell.
pub fn rsi(src: &[f64], len: usize) -> Vec<f64> {
    let mut up = vec![f64::NAN; src.len()];
    let mut down = vec![f64::NAN; src.len()];
    let mut prev: Option<f64> = None;
    for (i, &v) in src.iter().enumerate() {
        if v.is_nan() {
            continue;
        }
        if let Some(p) = prev {
            up[i] = (v - p).max(0.0);
            down[i] = (p - v).max(0.0);
        }
        prev = Some(v);
    }
    let (g, l) = (rma(&up, len), rma(&down, len));
    g.iter()
        .zip(&l)
        .map(|(&g, &l)| {
            if g.is_nan() || l.is_nan() {
                f64::NAN
            } else if g == 0.0 && l == 0.0 {
                50.0
            } else if l == 0.0 {
                100.0
            } else {
                100.0 - 100.0 / (1.0 + g / l)
            }
        })
        .collect()
}

/// True range: the bar's range stretched to the previous close.
pub fn true_range(bars: &[Bar]) -> Vec<f64> {
    bars.iter()
        .enumerate()
        .map(|(i, b)| match i {
            0 => b.high - b.low,
            _ => {
                let pc = bars[i - 1].close;
                (b.high - b.low)
                    .max((b.high - pc).abs())
                    .max((b.low - pc).abs())
            }
        })
        .collect()
}

/// Average true range (Pine's `ta.atr`): Wilder's average of the true range.
pub fn atr(bars: &[Bar], len: usize) -> Vec<f64> {
    rma(&true_range(bars), len)
}

/// The volume-weighted average of (high + low + close) / 3, starting afresh
/// each UTC day. None when the bars carry no volume at all.
pub fn vwap(bars: &[Bar]) -> Option<Vec<f64>> {
    if !bars.iter().any(|b| b.volume > 0.0) {
        return None;
    }
    let mut out = Vec::with_capacity(bars.len());
    let (mut day, mut pv, mut v) = (i64::MIN, 0.0, 0.0);
    for b in bars {
        let d = b.time.div_euclid(86_400);
        if d != day {
            (day, pv, v) = (d, 0.0, 0.0);
        }
        pv += (b.high + b.low + b.close) / 3.0 * b.volume;
        v += b.volume;
        out.push(if v > 0.0 { pv / v } else { f64::NAN });
    }
    Some(out)
}

/// `a` crossed above `b` on this bar: above now, at or below on the one before.
pub fn crossover(a: &[f64], b: &[f64]) -> Vec<bool> {
    (0..a.len())
        .map(|i| i > 0 && a[i] > b[i] && a[i - 1] <= b[i - 1])
        .collect()
}

/// `a` crossed below `b` on this bar.
pub fn crossunder(a: &[f64], b: &[f64]) -> Vec<bool> {
    (0..a.len())
        .map(|i| i > 0 && a[i] < b[i] && a[i - 1] >= b[i - 1])
        .collect()
}

/// This bar's value less the one `len` bars back.
pub fn change(src: &[f64], len: usize) -> Vec<f64> {
    (0..src.len())
        .map(|i| {
            if i >= len {
                src[i] - src[i - len]
            } else {
                f64::NAN
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a.is_nan() && b.is_nan()) || (a - b).abs() < 1e-9
    }

    fn same(got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len(), "{got:?}");
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            assert!(close(*g, *w), "at {i}: got {g}, want {w} ({got:?})");
        }
    }

    const N: f64 = f64::NAN;

    #[test]
    fn sma_and_windows_wait_for_a_full_clean_window() {
        same(&sma(&[1., 2., 3., 4., 5.], 3), &[N, N, 2., 3., 4.]);
        same(
            &sma(&[N, 2., 4., 6., N, 1., 2., 3.], 2),
            &[N, N, 3., 5., N, N, 1.5, 2.5],
        );
        same(
            &highest(&[1., 3., 2., 5., 4., 1., 0.], 3),
            &[N, N, 3., 5., 5., 5., 4.],
        );
        same(
            &lowest(&[5., 3., 4., 1., 2., 6., 7.], 3),
            &[N, N, 3., 1., 1., 1., 2.],
        );
        same(&highest(&[1., N, 3., 2., 1.], 2), &[N, N, N, 3., 2.]);
    }

    #[test]
    fn stdev_is_the_population_deviation() {
        let sd = stdev(&[2., 4., 4., 4., 5., 5., 7., 9.], 8);
        assert!(close(sd[7], 2.0), "{sd:?}");
        let sd = stdev(&[4390.1, 4390.4, 4389.9, 4391.0], 2);
        same(&sd, &[N, 0.15, 0.25, 0.55]);
    }

    #[test]
    fn ema_rma_and_rsi_match_the_known_values() {
        // EMA(3): seed mean(1,2,3)=2, then alpha 0.5.
        same(&ema(&[1., 2., 3., 4., 5.], 3), &[N, N, 2., 3., 4.]);
        same(&ema(&[2., 4., 6., 8.], 2), &[N, 3., 5., 7.]);
        // RMA(2): seed mean(2,4)=3, then alpha 0.5: 0.5*6+0.5*3=4.5, 0.5*8+0.5*4.5=6.25.
        same(&rma(&[2., 4., 6., 8.], 2), &[N, 3., 4.5, 6.25]);
        // Leading NaN shifts the seed; an interior NaN leaves the state alone.
        same(&ema(&[N, 2., 4., N, 8.], 2), &[N, N, 3., N, 19. / 3.]);
        // RSI(2) on 1,2,1,2: gains [1,0,1] losses [0,1,0].
        // seed g=0.5 l=0.5 -> 50; next g=0.75 l=0.25 -> 75.
        same(&rsi(&[1., 2., 1., 2.], 2), &[N, N, 50., 75.]);
        same(&rsi(&[5.; 20], 14)[14..], &[50.; 6]);
    }

    #[test]
    fn ema_and_rsi_agree_with_the_chart_studies_on_clean_prices() {
        let prices: Vec<f64> = (0..300)
            .map(|i| 4000.0 + (i as f64 * 0.37).sin() * 12.0 + i as f64 * 0.1)
            .collect();
        same(&rsi(&prices, 14), &crate::chart_studies::rsi(&prices, 14));
        same(
            &ema(&prices, 21),
            &crate::chart_studies::compute(&prices, 0, 21).unwrap(),
        );
        same(
            &sma(&prices, 21),
            &crate::chart_studies::compute(&prices, 1, 21).unwrap(),
        );
        let sd = crate::chart_studies::compute(&prices, 2, 21).unwrap();
        for (a, b) in stdev(&prices, 21).iter().zip(&sd) {
            assert!(close(*a, *b) || (a - b).abs() < 1e-7, "{a} {b}");
        }
    }

    fn bar(time: i64, o: f64, h: f64, l: f64, c: f64, v: f64) -> Bar {
        Bar {
            time,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: v,
        }
    }

    #[test]
    fn atr_true_range_and_vwap() {
        let bars = [
            bar(0, 10., 12., 9., 11., 1.),
            bar(60, 11., 13., 10., 12., 1.),
            bar(120, 12., 12.5, 8., 9., 2.),
        ];
        same(&true_range(&bars), &[3., 3., 4.5]);
        // ATR(2): seed mean(3,3)=3, then (3*1 + 4.5)/2 = 3.75.
        same(&atr(&bars, 2), &[N, 3., 3.75]);
        // Typical prices 32/3, 35/3, 29.5/3; weights 1,1,2.
        let v = vwap(&bars).unwrap();
        same(&v, &[32. / 3., (32. + 35.) / 6., (32. + 35. + 59.) / 12.]);
        // A new UTC day starts afresh.
        let next = [bars[0], bar(86_400, 1., 3., 1., 2., 5.)];
        same(&vwap(&next).unwrap(), &[32. / 3., 2.]);
        let flat: Vec<Bar> = bars.iter().map(|b| Bar { volume: 0.0, ..*b }).collect();
        assert!(vwap(&flat).is_none());
    }

    #[test]
    fn crosses_and_change() {
        let a = [1., 2., 3., 2., 1.];
        let b = [2., 2., 2., 2., 2.];
        assert_eq!(crossover(&a, &b), [false, false, true, false, false]);
        assert_eq!(crossunder(&a, &b), [false, false, false, false, true]);
        same(&change(&a, 1), &[N, 1., 1., -1., -1.]);
    }
}
