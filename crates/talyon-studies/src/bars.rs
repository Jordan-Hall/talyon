use crate::Bar;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PriceTick {
    pub time_ms: i64,
    pub price: f64,
    #[serde(default)]
    pub volume: f64,
}

/// Deterministic sub-minute (`5s`, `15s`, `30s`) tick-to-OHLCV bar aggregator.
pub fn aggregate_seconds(ticks: &[PriceTick], bucket_seconds: i64) -> Vec<Bar> {
    if ticks.is_empty() || bucket_seconds <= 0 {
        return Vec::new();
    }
    let mut out: Vec<Bar> = Vec::new();
    for t in ticks {
        if !t.price.is_finite() {
            continue;
        }
        let sec = t.time_ms.div_euclid(1000);
        let bucket = sec.div_euclid(bucket_seconds) * bucket_seconds;
        let vol = if t.volume.is_finite() && t.volume > 0.0 {
            t.volume
        } else {
            1.0
        };
        if let Some(last) = out.last_mut() {
            if last.time == bucket {
                last.high = last.high.max(t.price);
                last.low = last.low.min(t.price);
                last.close = t.price;
                last.volume += vol;
                continue;
            }
        }
        out.push(Bar {
            time: bucket,
            open: t.price,
            high: t.price,
            low: t.price,
            close: t.price,
            volume: vol,
        });
    }
    out
}

pub fn heikin_ashi(bars: &[Bar]) -> Vec<Bar> {
    if bars.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(bars.len());
    let mut prev_o = (bars[0].open + bars[0].close) * 0.5;
    let mut prev_c = (bars[0].open + bars[0].high + bars[0].low + bars[0].close) * 0.25;
    for (i, b) in bars.iter().enumerate() {
        let c = (b.open + b.high + b.low + b.close) * 0.25;
        let o = if i == 0 {
            prev_o
        } else {
            (prev_o + prev_c) * 0.5
        };
        let h = b.high.max(o).max(c);
        let l = b.low.min(o).min(c);
        out.push(Bar {
            time: b.time,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: b.volume,
        });
        prev_o = o;
        prev_c = c;
    }
    out
}

pub fn renko(bars: &[Bar], brick_size: f64) -> Vec<Bar> {
    if bars.is_empty() || !brick_size.is_finite() || brick_size <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut ref_px = (bars[0].close / brick_size).floor() * brick_size;
    for b in bars {
        let mut guard = 0;
        while b.close >= ref_px + brick_size && guard < 200 {
            let next = ref_px + brick_size;
            out.push(Bar {
                time: b.time,
                open: ref_px,
                high: next,
                low: ref_px,
                close: next,
                volume: b.volume,
            });
            ref_px = next;
            guard += 1;
        }
        while b.close <= ref_px - brick_size && guard < 200 {
            let next = ref_px - brick_size;
            out.push(Bar {
                time: b.time,
                open: ref_px,
                high: ref_px,
                low: next,
                close: next,
                volume: b.volume,
            });
            ref_px = next;
            guard += 1;
        }
    }
    out
}

pub fn range_bars(bars: &[Bar], range_size: f64) -> Vec<Bar> {
    if bars.is_empty() || !range_size.is_finite() || range_size <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let (mut o, mut h, mut l, mut t, mut v) =
        (bars[0].open, bars[0].high, bars[0].low, bars[0].time, 0.0);
    for b in bars {
        h = h.max(b.high);
        l = l.min(b.low);
        v += b.volume;
        if h - l >= range_size {
            out.push(Bar {
                time: t,
                open: o,
                high: h,
                low: l,
                close: b.close,
                volume: v,
            });
            o = b.close;
            h = o;
            l = o;
            t = b.time;
            v = 0.0;
        }
    }
    if out.is_empty() || h > l {
        out.push(Bar {
            time: t,
            open: o,
            high: h,
            low: l,
            close: bars.last().unwrap().close,
            volume: v,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_aggregator_buckets_5s_and_15s_cleanly() {
        let ticks = vec![
            PriceTick {
                time_ms: 10_100,
                price: 3600.0,
                volume: 1.0,
            },
            PriceTick {
                time_ms: 14_900,
                price: 3602.5,
                volume: 2.0,
            },
            PriceTick {
                time_ms: 15_100,
                price: 3601.0,
                volume: 1.0,
            },
        ];
        let s5 = aggregate_seconds(&ticks, 5);
        assert_eq!(s5.len(), 2);
        assert_eq!(s5[0].time, 10);
        assert_eq!(s5[0].high, 3602.5);
        assert_eq!(s5[1].time, 15);
    }
}
