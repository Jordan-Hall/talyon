//! Studies drawn from swings. A swing counts only once `width` candles have
//! closed after it, and the last candle given is taken as still forming, so a
//! mark never appears on a candle and later goes.
use crate::{Bar, momentum, volatility};

pub struct Marks {
    pub up: Vec<f64>,
    pub down: Vec<f64>,
}

fn none(n: usize) -> Marks {
    Marks {
        up: vec![f64::NAN; n],
        down: vec![f64::NAN; n],
    }
}

/// The swing high and low that candle `i`'s close confirms, if any: both sit at `i - width`.
fn confirmed(bars: &[Bar], i: usize, width: usize) -> (Option<usize>, Option<usize>) {
    if i < 2 * width {
        return (None, None);
    }
    let at = i - width;
    let others = || (at - width..=i).filter(move |j| *j != at);
    (
        others().all(|j| bars[j].high < bars[at].high).then_some(at),
        others().all(|j| bars[j].low > bars[at].low).then_some(at),
    )
}

pub struct SwingRange {
    pub high: Vec<f64>,
    pub low: Vec<f64>,
    pub mid: Vec<f64>,
}

/// The last swing high and low with the price halfway between them: dear above it, cheap below.
pub fn range(bars: &[Bar], width: usize) -> SwingRange {
    let n = bars.len();
    let mut out = SwingRange {
        high: vec![f64::NAN; n],
        low: vec![f64::NAN; n],
        mid: vec![f64::NAN; n],
    };
    let (mut high, mut low) = (f64::NAN, f64::NAN);
    for i in 0..n {
        out.high[i] = high;
        out.low[i] = low;
        if high > low {
            out.mid[i] = (high + low) / 2.0;
        }
        let (h, l) = confirmed(bars, i, width);
        if let Some(j) = h {
            high = bars[j].high
        }
        if let Some(j) = l {
            low = bars[j].low
        }
    }
    out
}

/// A candle that trades beyond the last swing and closes back inside it. Each swing is swept once.
pub fn sweeps(bars: &[Bar], width: usize) -> Marks {
    let mut out = none(bars.len());
    let (mut high, mut low): (Option<f64>, Option<f64>) = (None, None);
    for i in 0..bars.len().saturating_sub(1) {
        let b = &bars[i];
        if let Some(h) = high.filter(|h| b.high > *h) {
            if b.close < h {
                out.down[i] = b.high;
            }
            high = None;
        }
        if let Some(l) = low.filter(|l| b.low < *l) {
            if b.close > l {
                out.up[i] = b.low;
            }
            low = None;
        }
        let (h, l) = confirmed(bars, i, width);
        if let Some(j) = h {
            high = Some(bars[j].high)
        }
        if let Some(j) = l {
            low = Some(bars[j].low)
        }
    }
    out
}

/// Two swings in a row at the same price, to within `tolerance` of ATR(14).
pub fn equal_levels(bars: &[Bar], width: usize, tolerance: f64) -> Marks {
    let mut out = none(bars.len());
    let atr = volatility::atr(bars, 14);
    let (mut high, mut low): (Option<f64>, Option<f64>) = (None, None);
    for i in 0..bars.len().saturating_sub(1) {
        let near =
            |was: Option<f64>, now: f64| was.is_some_and(|w| (w - now).abs() <= atr[i] * tolerance);
        let (h, l) = confirmed(bars, i, width);
        if let Some(j) = h {
            if near(high, bars[j].high) {
                out.down[i] = bars[j].high;
            }
            high = Some(bars[j].high);
        }
        if let Some(j) = l {
            if near(low, bars[j].low) {
                out.up[i] = bars[j].low;
            }
            low = Some(bars[j].low);
        }
    }
    out
}

/// Price makes a new swing extreme that RSI does not.
pub fn rsi_divergence(bars: &[Bar], period: usize, width: usize) -> Marks {
    let mut out = none(bars.len());
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let rsi = momentum::rsi(&closes, period);
    let (mut high, mut low): (Option<usize>, Option<usize>) = (None, None);
    for i in 0..bars.len().saturating_sub(1) {
        let (h, l) = confirmed(bars, i, width);
        if let Some(j) = h {
            if high.is_some_and(|k| bars[j].high > bars[k].high && rsi[j] < rsi[k]) {
                out.down[i] = bars[j].high;
            }
            high = Some(j);
        }
        if let Some(j) = l {
            if low.is_some_and(|k| bars[j].low < bars[k].low && rsi[j] > rsi[k]) {
                out.up[i] = bars[j].low;
            }
            low = Some(j);
        }
    }
    out
}
