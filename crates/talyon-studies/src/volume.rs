//! Studies that need volume. On a broker's CFD feed that is the number of price
//! changes, not contracts. With no volume at all they draw nothing.
use crate::Bar;

pub fn obv(bars: &[Bar]) -> Vec<f64> {
    if !bars.iter().any(|b| b.volume > 0.0) {
        return vec![f64::NAN; bars.len()];
    }
    let mut sum = 0.0;
    bars.iter()
        .enumerate()
        .map(|(i, b)| {
            if i > 0 {
                let was = bars[i - 1].close;
                if b.close > was {
                    sum += b.volume
                } else if b.close < was {
                    sum -= b.volume
                }
            }
            sum
        })
        .collect()
}

/// Money Flow Index: RSI's shape over typical price times volume.
pub fn mfi(bars: &[Bar], period: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; bars.len()];
    let typical = |b: &Bar| (b.high + b.low + b.close) / 3.0;
    for i in period..bars.len() {
        let (mut up, mut down) = (0.0, 0.0);
        for j in i + 1 - period..=i {
            let (now, was) = (typical(&bars[j]), typical(&bars[j - 1]));
            if now > was {
                up += now * bars[j].volume
            } else if now < was {
                down += now * bars[j].volume
            }
        }
        if up + down > 0.0 {
            out[i] = 100.0 * up / (up + down);
        }
    }
    out
}

/// Chaikin Money Flow.
pub fn cmf(bars: &[Bar], period: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; bars.len()];
    if period == 0 {
        return out;
    }
    for i in period - 1..bars.len() {
        let (mut flow, mut volume) = (0.0, 0.0);
        for b in &bars[i + 1 - period..=i] {
            let range = b.high - b.low;
            if range > 0.0 {
                flow += ((b.close - b.low) - (b.high - b.close)) / range * b.volume;
            }
            volume += b.volume;
        }
        if volume > 0.0 {
            out[i] = flow / volume;
        }
    }
    out
}
