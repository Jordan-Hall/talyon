//! VWAP, order flow read from candles, and order blocks: the entries and
//! confirmations built on them.
//!
//! Order flow here is estimated from the broker's tick volume. A CFD broker
//! does not report who bought and who sold, so each candle's volume is split
//! by where it closed in its range: a candle closing at its high counts all
//! its volume as buying, one closing mid-range counts none either way. It
//! reads pressure, not a true footprint.
//!
//! VWAP restarts each broker day (or week), the same way the broker's own
//! daily candle does, so it matches the chart the trader looks at.
use super::strategy::Signal;
use crate::market_structure::{self as ms, Candle, Direction, Kind};
use crate::model::{Bar, Side};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VwapAnchor {
    /// From the start of each broker day.
    #[default]
    Day,
    /// From the start of each broker week (Monday).
    Week,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VwapMode {
    /// With the trend: price on one side of VWAP dips to it (or to a band on
    /// its own side) and closes back away from it.
    #[default]
    Pullback,
    /// Against a stretch: price reaches a band away from VWAP and closes
    /// back inside it; it aims back at VWAP.
    Fade,
}

/// VWAP and its volume-weighted standard deviation at one candle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vwap {
    pub vwap: f64,
    pub sd: f64,
}

impl Vwap {
    /// The band `k` deviations from VWAP on `side` (+1 above, -1 below).
    pub fn band(&self, k: f64, side: f64) -> f64 {
        self.vwap + side * k * self.sd
    }
}

fn period_of(t: i64, anchor: VwapAnchor, offset: i64) -> i64 {
    let local = t + offset;
    match anchor {
        VwapAnchor::Day => local.div_euclid(86_400),
        // 1970-01-01 was a Thursday: shift so weeks start on Monday.
        VwapAnchor::Week => (local.div_euclid(86_400) + 3).div_euclid(7),
    }
}

/// VWAP of every candle from the start of its day or week. None where the
/// period has no volume yet. Typical price is (high + low + close) / 3.
pub fn vwap(bars: &[Bar], anchor: VwapAnchor, offset: i64) -> Vec<Option<Vwap>> {
    let mut out = Vec::with_capacity(bars.len());
    let (mut period, mut v, mut pv, mut pv2) = (i64::MIN, 0.0, 0.0, 0.0);
    for b in bars {
        let p = period_of(b.time, anchor, offset);
        if p != period {
            (period, v, pv, pv2) = (p, 0.0, 0.0, 0.0);
        }
        let typical = (b.high + b.low + b.close) / 3.0;
        let w = b.volume.max(0.0);
        v += w;
        pv += typical * w;
        pv2 += typical * typical * w;
        out.push((v > 0.0).then(|| {
            let mean = pv / v;
            Vwap {
                vwap: mean,
                sd: (pv2 / v - mean * mean).max(0.0).sqrt(),
            }
        }));
    }
    out
}

/// One candle's estimated delta: its volume, signed by where it closed in its
/// range (+volume at the high, -volume at the low, 0 in the middle).
pub fn delta(b: &Bar) -> f64 {
    let range = b.high - b.low;
    if !(range > 0.0) || !(b.volume > 0.0) {
        return 0.0;
    }
    b.volume * ((b.close - b.low) - (b.high - b.close)) / range
}

/// Estimated delta of the last `n` candles together.
pub fn delta_sum(bars: &[Bar], n: usize) -> f64 {
    bars[bars.len().saturating_sub(n)..].iter().map(delta).sum()
}

/// The last candle's volume against the average of the `lookback` before it.
pub fn relative_volume(bars: &[Bar], lookback: usize) -> Option<f64> {
    let (last, before) = bars.split_last()?;
    if before.len() < lookback || lookback == 0 {
        return None;
    }
    let avg = before[before.len() - lookback..]
        .iter()
        .map(|b| b.volume)
        .sum::<f64>()
        / lookback as f64;
    (avg > 0.0).then(|| last.volume / avg)
}

/// The candles that can matter to the last one's VWAP: its period and the
/// one before (the period boundary itself is found by `vwap`).
pub fn recent(bars: &[Bar], anchor: VwapAnchor) -> &[Bar] {
    let Some(last) = bars.last() else { return bars };
    let days = match anchor {
        VwapAnchor::Day => 2,
        VwapAnchor::Week => 8,
    };
    let from = last.time - (days + 1) * 86_400;
    &bars[bars.partition_point(|b| b.time < from)..]
}

/// The VWAP entry on the last candle.
pub fn vwap_signal(
    bars: &[Bar],
    anchor: VwapAnchor,
    band: f64,
    mode: VwapMode,
    offset: i64,
) -> Option<Signal> {
    let bars = recent(bars, anchor);
    if bars.len() < 3 {
        return None;
    }
    let v = vwap(bars, anchor, offset);
    let n = bars.len();
    let (last, now) = (&bars[n - 1], v[n - 1]?);
    let (prev, before) = (&bars[n - 2], v[n - 2]?);
    match mode {
        VwapMode::Pullback => {
            // Above VWAP into the dip: the line (or band) below held on the close.
            let floor = now.band(band, -1.0);
            if prev.close > before.vwap
                && last.low <= floor
                && last.close > now.vwap.max(floor)
                && last.close > last.open
            {
                let what = if band > 0.0 {
                    format!("the -{band} band")
                } else {
                    "VWAP".into()
                };
                return Some(Signal {
                    side: Side::Buy,
                    reason: format!("pulled back to {what} and held"),
                    stop_anchor: last.low,
                    target: None,
                });
            }
            let ceiling = now.band(band, 1.0);
            if prev.close < before.vwap
                && last.high >= ceiling
                && last.close < now.vwap.min(ceiling)
                && last.close < last.open
            {
                let what = if band > 0.0 {
                    format!("the +{band} band")
                } else {
                    "VWAP".into()
                };
                return Some(Signal {
                    side: Side::Sell,
                    reason: format!("rallied to {what} and was rejected"),
                    stop_anchor: last.high,
                    target: None,
                });
            }
            None
        }
        VwapMode::Fade => {
            if !(now.sd > 0.0) {
                return None;
            }
            let upper = now.band(band, 1.0);
            if last.high >= upper
                && last.close < upper
                && last.close < last.open
                && last.close > now.vwap
            {
                return Some(Signal {
                    side: Side::Sell,
                    reason: format!("stretched to the +{band} band and turned"),
                    stop_anchor: last.high,
                    target: Some(now.vwap),
                });
            }
            let lower = now.band(band, -1.0);
            if last.low <= lower
                && last.close > lower
                && last.close > last.open
                && last.close < now.vwap
            {
                return Some(Signal {
                    side: Side::Buy,
                    reason: format!("stretched to the -{band} band and turned"),
                    stop_anchor: last.low,
                    target: Some(now.vwap),
                });
            }
            None
        }
    }
}

/// An order block: the last opposite candle before a break of structure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    /// A bullish block is support (price should hold above it).
    pub bullish: bool,
    pub top: f64,
    pub bottom: f64,
    /// The candle whose close made it known.
    pub known_at: usize,
}

/// Order blocks of `bars` that price has not closed through since they were
/// made, newest first. With `fresh`, only ones price has not come back to yet
/// (before the last candle).
pub fn blocks(bars: &[Bar], pivot: usize, fresh: bool, max_age: u32) -> Vec<Block> {
    // Only the recent window can hold a block young enough: reading it alone
    // keeps the work small however long the history (and under the market
    // structure's own limit).
    let bars = &bars[bars.len().saturating_sub(block_bars_needed(pivot, max_age))..];
    let candles: Vec<Candle> = bars
        .iter()
        .map(|b| Candle {
            time: b.time,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
        })
        .collect();
    let cfg = ms::Config {
        left: pivot,
        right: pivot,
        order_blocks: true,
    };
    let Ok(events) = ms::compute(&candles, &cfg) else {
        return Vec::new();
    };
    let n = bars.len();
    let mut out: Vec<Block> = events
        .iter()
        .filter(|e| e.kind == Kind::OrderBlock && e.known_at + 1 < n)
        .map(|e| Block {
            bullish: e.direction == Direction::Bullish,
            top: e.price,
            bottom: e.bottom,
            known_at: e.known_at,
        })
        .filter(|b| {
            let between = &bars[b.known_at + 1..n - 1];
            let broken = between.iter().any(|c| {
                if b.bullish {
                    c.close < b.bottom
                } else {
                    c.close > b.top
                }
            });
            let visited = between.iter().any(|c| {
                if b.bullish {
                    c.low <= b.top
                } else {
                    c.high >= b.bottom
                }
            });
            !broken && !(fresh && visited)
        })
        .collect();
    out.sort_by(|a, b| b.known_at.cmp(&a.known_at));
    out
}

/// Price came back into an order block on the last candle and the candle
/// closed the block's way, within `max_age` candles of the block being made.
/// The stop goes beyond the far side of the block.
pub fn order_block_signal(bars: &[Bar], pivot: usize, max_age: u32, fresh: bool) -> Option<Signal> {
    let n = bars.len().min(block_bars_needed(pivot, max_age));
    let last = bars.last()?;
    let block = blocks(bars, pivot, fresh, max_age)
        .into_iter()
        .filter(|b| n - 1 - b.known_at <= max_age as usize)
        .find(|b| {
            if b.bullish {
                last.low <= b.top && last.close > b.bottom && last.close > last.open
            } else {
                last.high >= b.bottom && last.close < b.top && last.close < last.open
            }
        })?;
    let (side, anchor, word) = if block.bullish {
        (
            Side::Buy,
            block.bottom.min(last.low),
            "held the bullish order block",
        )
    } else {
        (
            Side::Sell,
            block.top.max(last.high),
            "rejected the bearish order block",
        )
    };
    Some(Signal {
        side,
        reason: word.into(),
        stop_anchor: anchor,
        target: None,
    })
}

/// The last candle overlaps an unbroken order block on the trade's side.
pub fn in_order_block(bars: &[Bar], side: Side, pivot: usize, max_age: u32) -> bool {
    let (n, Some(last)) = (bars.len(), bars.last()) else {
        return false;
    };
    let window = n.min(block_bars_needed(pivot, max_age));
    blocks(bars, pivot, false, max_age)
        .iter()
        .filter(|b| window - 1 - b.known_at <= max_age as usize && b.bullish == (side == Side::Buy))
        .any(|b| last.low <= b.top && last.high >= b.bottom)
}

/// A Breaker Block: an order block whose polarity flipped after price closed
/// cleanly through it (a failed bearish OB becomes a bullish breaker; a failed
/// bullish OB becomes a bearish breaker).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakerBlock {
    pub bullish: bool,
    pub top: f64,
    pub bottom: f64,
    pub broken_at: usize,
    pub sweep_extreme: f64,
}

/// Active breaker blocks on `bars`, newest break first.
pub fn breaker_blocks(bars: &[Bar], pivot: usize, max_age: u32) -> Vec<BreakerBlock> {
    let bars = &bars[bars.len().saturating_sub(block_bars_needed(pivot, max_age))..];
    let candles: Vec<Candle> = bars
        .iter()
        .map(|b| Candle {
            time: b.time,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
        })
        .collect();
    let cfg = ms::Config {
        left: pivot,
        right: pivot,
        order_blocks: true,
    };
    let Ok(events) = ms::compute(&candles, &cfg) else {
        return Vec::new();
    };
    let n = bars.len();
    let mut out: Vec<BreakerBlock> = Vec::new();
    for e in events
        .iter()
        .filter(|e| e.kind == Kind::OrderBlock && e.known_at + 2 < n)
    {
        let orig_bull = e.direction == Direction::Bullish;
        let top = e.price;
        let bottom = e.bottom;
        let after = &bars[e.known_at + 1..n - 1];
        let Some(rel_break) = after.iter().position(|c| {
            if orig_bull {
                c.close < bottom
            } else {
                c.close > top
            }
        }) else {
            continue;
        };
        let broken_at = e.known_at + 1 + rel_break;
        if n - 1 - broken_at > max_age as usize {
            continue;
        }
        let flipped_bull = !orig_bull;
        let since_break = &bars[broken_at + 1..n - 1];
        // Drop if already closed back through in the opposite direction or already visited.
        let invalidated = since_break.iter().any(|c| {
            if flipped_bull {
                c.close < bottom
            } else {
                c.close > top
            }
        });
        let visited = since_break.iter().any(|c| c.low <= top && c.high >= bottom);
        if invalidated || visited {
            continue;
        }
        // Conservative invalidation swing extreme between block formation and break.
        let sweep_slice = &bars[e.known_at..=broken_at];
        let sweep_extreme = if flipped_bull {
            sweep_slice
                .iter()
                .map(|c| c.low)
                .fold(f64::INFINITY, f64::min)
        } else {
            sweep_slice
                .iter()
                .map(|c| c.high)
                .fold(f64::NEG_INFINITY, f64::max)
        };
        out.push(BreakerBlock {
            bullish: flipped_bull,
            top,
            bottom,
            broken_at,
            sweep_extreme,
        });
    }
    out.sort_by(|a, b| b.broken_at.cmp(&a.broken_at));
    out
}

/// Breaker Block retest signal; when `require_fvg_overlap` is true, implements
/// the Unicorn Model (requires an active same-direction FVG overlapping the
/// breaker block, entering on retest of the overlap).
pub fn breaker_block_signal(
    bars: &[Bar],
    pivot: usize,
    max_age: u32,
    require_fvg_overlap: bool,
) -> Option<Signal> {
    let last = bars.last()?;
    let step = if bars.len() >= 2 {
        last.time - bars[bars.len() - 2].time
    } else {
        0
    };
    let active_fvgs = if require_fvg_overlap && step > 0 {
        crate::markup::gaps::gaps(&bars[..bars.len() - 1], step, 0.0, 0)
    } else {
        Vec::new()
    };
    for brk in breaker_blocks(bars, pivot, max_age) {
        let (zone_lo, zone_hi) = if require_fvg_overlap {
            let Some(ov) = active_fvgs.iter().find_map(|g| {
                if g.bullish != brk.bullish || g.inverted {
                    return None;
                }
                let lo = brk.bottom.max(g.lo);
                let hi = brk.top.min(g.hi);
                (hi > lo).then_some((lo, hi))
            }) else {
                continue;
            };
            ov
        } else {
            (brk.bottom, brk.top)
        };
        if brk.bullish {
            if last.low <= zone_hi
                && last.high >= zone_lo
                && last.close > zone_lo
                && last.close > last.open
            {
                let reason = if require_fvg_overlap {
                    "held the bullish unicorn overlap"
                } else {
                    "held the bullish breaker block"
                };
                return Some(Signal {
                    side: Side::Buy,
                    reason: reason.into(),
                    stop_anchor: brk.sweep_extreme.min(last.low),
                    target: None,
                });
            }
        } else if last.high >= zone_lo
            && last.low <= zone_hi
            && last.close < zone_hi
            && last.close < last.open
        {
            let reason = if require_fvg_overlap {
                "rejected the bearish unicorn overlap"
            } else {
                "rejected the bearish breaker block"
            };
            return Some(Signal {
                side: Side::Sell,
                reason: reason.into(),
                stop_anchor: brk.sweep_extreme.max(last.high),
                target: None,
            });
        }
    }
    None
}

/// "Add with the trade at the next zone": the order block on the trade's
/// side (a bullish one for a buy), wholly beyond `beyond` (above it for a
/// buy, below for a sell), that the last candle came back into for the first
/// time and reacted from: it closed back out of the block the trade's way,
/// or it is a candle of the trade's colour that closed in its far half
/// (a rejection wick into the block). `bars` must be closed candles only.
pub fn block_reaction(
    bars: &[Bar],
    side: Side,
    beyond: f64,
    pivot: usize,
    max_age: u32,
) -> Option<Block> {
    let last = *bars.last()?;
    let n = bars.len().min(block_bars_needed(pivot, max_age));
    let buy = side == Side::Buy;
    blocks(bars, pivot, true, max_age)
        .into_iter()
        .filter(|b| n - 1 - b.known_at <= max_age as usize && b.bullish == buy)
        .filter(|b| {
            if buy {
                b.bottom > beyond
            } else {
                b.top < beyond
            }
        })
        .find(|b| {
            let range = last.high - last.low;
            if buy {
                last.low <= b.top
                    && last.close > b.bottom
                    && (last.close > b.top
                        || (last.close > last.open && last.close - last.low >= 0.5 * range))
            } else {
                last.high >= b.bottom
                    && last.close < b.top
                    && (last.close < b.bottom
                        || (last.close < last.open && last.high - last.close >= 0.5 * range))
            }
        })
}

/// Candles of `tf_seconds` a VWAP entry or check needs: its whole period
/// plus the one before.
pub fn vwap_bars_needed(anchor: VwapAnchor, tf_seconds: i64) -> usize {
    let days = match anchor {
        VwapAnchor::Day => 2,
        VwapAnchor::Week => 8,
    };
    ((days * 86_400 / tf_seconds.max(60)) as usize + 5).min(5_000)
}

/// Candles an order-block entry or check needs.
pub fn block_bars_needed(pivot: usize, max_age: u32) -> usize {
    (max_age as usize + 20 * pivot.max(1) + 60).min(5_000)
}

pub fn validate_vwap(band: f64, mode: VwapMode) -> Result<(), String> {
    if !band.is_finite() || !(0.0..=4.0).contains(&band) {
        return Err("vwap: band 0 to 4 deviations".into());
    }
    if mode == VwapMode::Fade && band < 1.0 {
        return Err("vwap fade: the band must be at least 1 deviation from VWAP".into());
    }
    Ok(())
}

pub fn validate_block(pivot: usize, max_age: u32) -> Result<(), String> {
    if !(1..=ms::MAX_PIVOT).contains(&pivot) {
        return Err(format!("order block: swing size 1 to {}", ms::MAX_PIVOT));
    }
    if !(5..=2_000).contains(&max_age) {
        return Err("order block: age 5 to 2000 candles".into());
    }
    Ok(())
}

pub fn d_pivot() -> usize {
    2
}
pub fn d_max_age() -> u32 {
    120
}
pub fn d_fresh() -> bool {
    true
}
pub fn d_flow_bars() -> usize {
    3
}
pub fn d_volume_lookback() -> usize {
    20
}
pub fn d_volume_min() -> f64 {
    1.5
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(t: i64, o: f64, h: f64, l: f64, c: f64, v: f64) -> Bar {
        Bar {
            time: t,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: v,
        }
    }

    #[test]
    fn vwap_restarts_each_broker_day_and_weighs_by_volume() {
        // Two hours, then a new day.
        let bars = [
            bar(0, 10.0, 12.0, 9.0, 12.0, 1.0),
            bar(3600, 12.0, 15.0, 12.0, 15.0, 3.0),
            bar(86_400, 20.0, 20.0, 20.0, 20.0, 5.0),
        ];
        let v = vwap(&bars, VwapAnchor::Day, 0);
        assert!((v[0].unwrap().vwap - 11.0).abs() < 1e-9);
        // (11*1 + 14*3) / 4 = 13.25
        assert!((v[1].unwrap().vwap - 13.25).abs() < 1e-9);
        assert!(v[1].unwrap().sd > 0.0);
        assert!(
            (v[2].unwrap().vwap - 20.0).abs() < 1e-9,
            "a new day starts again"
        );
        // On a broker clock 3 hours ahead, 22:00 UTC is already the next day.
        let late = [
            bar(75_600, 1.0, 1.0, 1.0, 1.0, 1.0),
            bar(79_200, 5.0, 5.0, 5.0, 5.0, 1.0),
        ];
        assert!(
            (vwap(&late, VwapAnchor::Day, 3 * 3600)[1].unwrap().vwap - 3.0).abs() < 1e-9,
            "same broker day"
        );
        assert!(
            (vwap(&late, VwapAnchor::Day, 3 * 3600 - 7200)[1]
                .unwrap()
                .vwap
                - 3.0)
                .abs()
                < 1e-9
        );
        assert!(
            vwap(&[bar(0, 1.0, 1.0, 1.0, 1.0, 0.0)], VwapAnchor::Day, 0)[0].is_none(),
            "no volume, no VWAP"
        );
    }

    #[test]
    fn weeks_start_on_monday() {
        // 1970-01-05 was a Monday.
        assert_ne!(
            period_of(4 * 86_400 - 1, VwapAnchor::Week, 0),
            period_of(4 * 86_400, VwapAnchor::Week, 0)
        );
        assert_eq!(
            period_of(4 * 86_400, VwapAnchor::Week, 0),
            period_of(10 * 86_400, VwapAnchor::Week, 0)
        );
    }

    #[test]
    fn delta_reads_where_the_candle_closed() {
        assert_eq!(delta(&bar(0, 10.0, 12.0, 10.0, 12.0, 100.0)), 100.0);
        assert_eq!(delta(&bar(0, 12.0, 12.0, 10.0, 10.0, 100.0)), -100.0);
        assert_eq!(delta(&bar(0, 10.0, 12.0, 10.0, 11.0, 100.0)), 0.0);
        assert_eq!(
            delta(&bar(0, 10.0, 10.0, 10.0, 10.0, 100.0)),
            0.0,
            "no range"
        );
        let bars = [
            bar(0, 10.0, 12.0, 10.0, 12.0, 10.0),
            bar(60, 12.0, 12.0, 10.0, 10.0, 4.0),
        ];
        assert_eq!(delta_sum(&bars, 2), 6.0);
        assert_eq!(delta_sum(&bars, 1), -4.0);
        let mut v: Vec<Bar> = (0..20)
            .map(|i| bar(i * 60, 1.0, 2.0, 0.5, 1.5, 10.0))
            .collect();
        v.push(bar(1200, 1.0, 2.0, 0.5, 1.5, 30.0));
        assert!((relative_volume(&v, 20).unwrap() - 3.0).abs() < 1e-9);
        assert!(relative_volume(&v, 50).is_none());
    }

    #[test]
    fn a_pullback_to_vwap_that_holds_buys_and_one_that_fails_does_not() {
        // A day rising on volume, then a dip through VWAP that closes back above it.
        let mut bars: Vec<Bar> = (0..6)
            .map(|i| {
                let p = 100.0 + i as f64;
                bar(i * 3600, p, p + 1.0, p - 0.5, p + 0.8, 100.0)
            })
            .collect();
        let v = vwap(&bars, VwapAnchor::Day, 0)[5].unwrap().vwap;
        bars.push(bar(6 * 3600, v + 0.3, v + 1.5, v - 1.0, v + 1.2, 100.0));
        let s = vwap_signal(&bars, VwapAnchor::Day, 0.0, VwapMode::Pullback, 0).expect("held VWAP");
        assert_eq!(s.side, Side::Buy);
        assert_eq!(s.stop_anchor, v - 1.0);
        assert!(s.reason.contains("VWAP"));
        // The same dip closing below VWAP is no trade.
        let n = bars.len();
        bars[n - 1] = bar(6 * 3600, v + 0.3, v + 0.5, v - 2.0, v - 1.5, 100.0);
        assert!(vwap_signal(&bars, VwapAnchor::Day, 0.0, VwapMode::Pullback, 0).is_none());
    }

    #[test]
    fn a_fade_at_the_band_aims_back_at_vwap() {
        // A quiet day, then a candle that spikes far above and closes back under the +2 band.
        let mut bars: Vec<Bar> = (0..10)
            .map(|i| {
                let p = 100.0 + (i % 2) as f64 * 0.4;
                bar(i * 3600, p, p + 0.5, p - 0.5, p + 0.1, 100.0)
            })
            .collect();
        let now = vwap(&bars, VwapAnchor::Day, 0)[9].unwrap();
        let upper = now.band(2.0, 1.0);
        bars.push(bar(
            10 * 3600,
            upper - 0.1,
            upper + 3.0,
            upper - 0.3,
            upper - 0.2,
            20.0,
        ));
        let s =
            vwap_signal(&bars, VwapAnchor::Day, 2.0, VwapMode::Fade, 0).expect("faded the band");
        assert_eq!(s.side, Side::Sell);
        let t = s.target.unwrap();
        assert!(t < upper && t > 99.0, "aims at VWAP {t}");
        assert!(validate_vwap(0.5, VwapMode::Fade).is_err());
        assert!(validate_vwap(2.0, VwapMode::Fade).is_ok());
    }

    /// Down, a bullish break of structure, then back into the block.
    fn block_story() -> Vec<Bar> {
        let p = [
            (105.0, 106.0, 104.0, 104.5),
            (104.5, 105.0, 102.0, 102.5),
            (102.5, 103.0, 100.0, 101.0), // swing low forms at 100
            (101.0, 103.5, 100.5, 103.0),
            (103.0, 104.0, 102.5, 103.8),
            (103.8, 104.2, 101.5, 102.0), // swing high 104.2
            (102.0, 102.5, 100.8, 101.0),
            (101.0, 102.0, 100.6, 101.5), // down candle (block) then up
            (101.5, 104.0, 101.4, 103.9),
            (103.9, 106.0, 103.8, 105.8), // closes above 104.2: break
            (105.8, 106.5, 105.0, 106.2),
            (106.2, 106.4, 104.8, 105.0),
        ];
        p.iter()
            .enumerate()
            .map(|(i, &(o, h, l, c))| bar(i as i64 * 3600, o, h, l, c, 100.0))
            .collect()
    }

    #[test]
    fn price_back_in_a_fresh_bullish_block_buys_with_the_stop_below_it() {
        let mut bars = block_story();
        let found = blocks(&bars, 2, true, 120);
        let b = found.iter().find(|b| b.bullish).expect("a bullish block");
        // Back into it, closing up.
        bars.push(bar(
            12 * 3600,
            105.0,
            105.2,
            b.top - 0.1,
            104.9 + 0.2,
            100.0,
        ));
        let n = bars.len();
        bars[n - 1].open = b.top + 0.05;
        bars[n - 1].close = b.top + 0.6;
        bars[n - 1].high = bars[n - 1].close + 0.1;
        let s = order_block_signal(&bars, 2, 120, true).expect("held the block");
        assert_eq!(s.side, Side::Buy);
        assert!(s.stop_anchor <= b.bottom);
        assert!(in_order_block(&bars, Side::Buy, 2, 120));
        assert!(!in_order_block(&bars, Side::Sell, 2, 120));
        // Too old for a 1-candle age limit.
        assert!(order_block_signal(&bars, 2, 1, true).is_none());
        // A close through the bottom breaks it for good.
        bars.insert(
            n - 1,
            bar(
                11 * 3600 + 1800,
                105.0,
                105.0,
                b.bottom - 2.0,
                b.bottom - 1.0,
                100.0,
            ),
        );
        for (i, x) in bars.iter_mut().enumerate() {
            x.time = i as i64 * 3600;
        }
        assert!(
            blocks(&bars, 2, false, 120)
                .iter()
                .all(|x| !(x.bullish && x.top == b.top)),
            "broken"
        );
        assert!(
            validate_block(0, 120).is_err()
                && validate_block(2, 3).is_err()
                && validate_block(2, 120).is_ok()
        );
    }

    #[test]
    fn a_long_history_still_finds_recent_blocks() {
        // 6,000 quiet candles before the story: more than market structure takes at once.
        let story = block_story();
        let mut bars: Vec<Bar> = (0..6_000)
            .map(|i| bar(i * 3600, 105.0, 105.5, 104.5, 105.0, 100.0))
            .collect();
        let start = bars.len() as i64;
        bars.extend(story.iter().enumerate().map(|(i, b)| Bar {
            time: (start + i as i64) * 3600,
            ..*b
        }));
        assert!(blocks(&bars, 2, true, 120).iter().any(|b| b.bullish));
    }
}
