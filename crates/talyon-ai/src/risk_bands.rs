//! How far price may move over the next hours the market is open: 50, 80 and 95% bands around the last close.
//!
//! Says nothing about direction and is never a reason to buy or sell. Needs only the last 300 closed bars of the
//! user's own market and the clock; no network. The weights come from `tools/risk/freeze.py`; the inputs are built
//! exactly as in `tools/risk/rdata.py`. It gives no answer for a timeframe, time ahead or kind of market it was not
//! fitted for, or for bars that do not make sense.

use crate::AiBar;
use serde::{Deserialize, Serialize};

/// Closed bars it reads: exactly the last 300.
pub const BARS: usize = 300;
const DAY: i64 = 86_400;
const FLOOR: f64 = 1e-12;

/// One fitted timeframe, time ahead and kind of market.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskCell {
    pub tf_seconds: i64,
    /// Hours the market is open, not hours on the wall clock.
    pub hours: i64,
    /// `fx`, `metal`, `index` or `crypto`.
    pub class: String,
    pub w: Vec<f64>,
    pub b: f64,
    /// Half-widths over the expected size at 50, 80 and 95%: `[no close ahead, a close ahead]`.
    pub q: [[f64; 3]; 2],
}

/// The model file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskBandModel {
    pub schema: String,
    pub crash_note: String,
    pub cells: Vec<RiskCell>,
}

/// Distances in price either side of the last close.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RiskBands {
    pub half_50: f64,
    pub half_80: f64,
    pub half_95: f64,
    /// The time ahead runs over a daily or weekly close.
    pub crosses_close: bool,
}

/// Days since 1970 of the `n`th Sunday of a month.
fn sunday(year: i64, month: i64, n: i64) -> i64 {
    let (y, m) = if month <= 2 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let first = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * m + 2) / 5 - 719_468;
    first + (6 - (first + 3).rem_euclid(7)) + 7 * (n - 1)
}

/// (year, day of month) of a day since 1970.
fn civil(day: i64) -> (i64, i64) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    (
        yoe + era * 400 + i64::from(mp >= 10),
        doy - (153 * mp + 2) / 5 + 1,
    )
}

/// The usual broker clock, New York plus seven hours, so that a trading day ends at midnight.
fn broker(utc: i64) -> i64 {
    let year = civil(utc.div_euclid(DAY)).0;
    let summer =
        utc >= sunday(year, 3, 2) * DAY + 7 * 3600 && utc < sunday(year, 11, 1) * DAY + 6 * 3600;
    utc + if summer { 3 } else { 2 } * 3600
}

fn ln(x: f64) -> f64 {
    x.max(FLOOR).ln()
}

fn mean(x: impl Iterator<Item = f64>) -> f64 {
    let (mut s, mut n) = (0.0, 0.0);
    for v in x {
        s += v;
        n += 1.0;
    }
    if n > 0.0 { s / n } else { 0.0 }
}

impl RiskBandModel {
    pub fn from_json(s: &str) -> Result<Self, String> {
        let m: Self = serde_json::from_str(s).map_err(|e| e.to_string())?;
        let fits = |c: &RiskCell| c.w.len() == if c.tf_seconds < DAY { 45 } else { 21 };
        if m.schema != "talyon_risk_bands_v1" || !m.cells.iter().all(fits) {
            return Err("not a risk band file this version can read".into());
        }
        Ok(m)
    }

    /// Bands for the next `hours` open hours, from closed bars oldest first (`time` is the bar's open, UTC).
    pub fn bands(
        &self,
        class: &str,
        tf_seconds: i64,
        hours: i64,
        bars: &[AiBar],
    ) -> Option<RiskBands> {
        let cell = self
            .cells
            .iter()
            .find(|c| c.tf_seconds == tf_seconds && c.hours == hours && c.class == class)?;
        let bars = &bars[bars.len().checked_sub(BARS)?..];
        let good = |b: &AiBar| {
            b.low > 0.0
                && b.high >= b.low
                && b.close > 0.0
                && b.close.is_finite()
                && b.high.is_finite()
                && b.volume >= 0.0
        };
        if !bars.iter().all(good) || bars.windows(2).any(|w| w[1].time <= w[0].time) {
            return None;
        }
        let last = BARS - 1;
        let per_day = (DAY / tf_seconds) as usize;
        let start: Vec<i64> = bars
            .iter()
            .map(|b| broker(b.time).div_euclid(tf_seconds) * tf_seconds)
            .collect();
        // Variance of one bar from its return and its range; 300 bars hold 299 of them.
        let var = |i: usize| {
            let (r, g) = (
                (bars[i].close / bars[i - 1].close).ln(),
                (bars[i].high / bars[i].low).ln(),
            );
            0.5 * r * r + 0.5 * g * g / (4.0 * std::f64::consts::LN_2)
        };
        let recent = |n: usize| ln(mean((BARS - n..BARS).map(var)));
        let all = ln(mean((1..BARS).map(var)));
        let true_range = |i: usize| {
            let p = bars[i - 1].close;
            (bars[i].high - bars[i].low)
                .max((bars[i].high - p).abs())
                .max((bars[i].low - p).abs())
        };
        let atr = mean((BARS - 14..BARS).map(true_range)).max(FLOOR);
        let close = bars[last].close;
        // The same coming hours on earlier days.
        let slot = |i: usize| start[i].rem_euclid(DAY) / tf_seconds;
        let ahead = (hours * 3600 / tf_seconds).max(1).min(DAY / tf_seconds);
        let same = ln(mean(
            (1..BARS)
                .filter(|&i| (slot(i) - slot(last) - 1).rem_euclid(DAY / tf_seconds) < ahead)
                .map(var),
        ));
        let ticks = |i: usize| bars[i].volume.ln_1p();
        let day_volume = mean((BARS - per_day..BARS).map(|i| bars[i].volume)).max(1.0);
        let all_volume = mean((0..BARS).map(|i| bars[i].volume)).max(1.0);

        // The clock, at the moment the last bar closed.
        let now = start[last] + tf_seconds;
        let day = now.div_euclid(DAY);
        let weekday = (day + 3).rem_euclid(7);
        let hour = now.rem_euclid(DAY) as f64 / 3600.0;
        let h = hours as f64;
        let to_weekend = match (class == "crypto", weekday < 5) {
            (true, _) => None,
            (_, true) => Some((4 - weekday) as f64 * 24.0 + 24.0 - hour),
            _ => Some(0.0),
        };
        // The last close on a weekday, if the candles of the last three days show one.
        let mut to_close = None;
        if tf_seconds < 14_400 {
            let shut = |i: usize| {
                let gap = bars[i].time - bars[i - 1].time - tf_seconds;
                gap >= 7200
                    && ((start[i - 1].div_euclid(DAY) + 3).rem_euclid(7) < 4
                        || start[i] - start[i - 1] < 30 * 3600)
            };
            if let Some(i) = (1..BARS)
                .rev()
                .find(|&i| shut(i))
                .filter(|&i| last - i < 3 * per_day)
            {
                let closed = (start[i - 1] + tf_seconds).rem_euclid(DAY) as f64 / 3600.0;
                to_close = Some((closed - hour).rem_euclid(24.0));
            }
        }
        let within = |t: Option<f64>| t.is_some_and(|t| t < h);
        let crosses = within(to_weekend) || within(to_close);
        let share = |t: Option<f64>| t.map_or(0.0, |t| t.min(h) / h);
        // US payrolls: 08:30 New York on the first Friday, 15:30 on this clock.
        let payrolls = weekday == 4 && civil(day).1 <= 7 && hour <= 15.5 && hour + h > 15.5;

        let mut x = vec![
            recent(1) - all,
            recent(4) - all,
            recent(16) - all,
            recent(48) - all,
            recent(per_day) - all,
            same - all,
            ((bars[last].high - bars[last].low) / atr).clamp(0.0, 8.0),
            (ticks(last) - mean((0..BARS).map(ticks))).clamp(-3.0, 3.0),
            (day_volume / all_volume).ln().clamp(-3.0, 3.0),
            all - ln((atr / close).powi(2)),
            f64::from(u8::from(crosses)),
            share(to_weekend),
            share(to_close),
            f64::from(u8::from(payrolls)),
        ];
        if tf_seconds < DAY {
            x.extend((0..24).map(|k| f64::from(u8::from(hour as i64 % 24 == k))));
        }
        x.extend((0..7).map(|k| f64::from(u8::from(weekday == k))));
        let log_size = cell.b + x.iter().zip(&cell.w).map(|(a, b)| a * b).sum::<f64>() + 0.5 * all;
        let size = (close * log_size.exp()).max(0.02 * atr);
        let q = cell.q[usize::from(crosses)];
        size.is_finite().then(|| RiskBands {
            half_50: q[0] * size,
            half_80: q[1] * size,
            half_95: q[2] * size,
            crosses_close: crosses,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broker_clock_follows_new_york() {
        assert_eq!(broker(1_583_650_799) - 1_583_650_799, 2 * 3600); // 8 March 2020, 06:59:59 UTC
        assert_eq!(broker(1_583_650_800) - 1_583_650_800, 3 * 3600);
        assert_eq!(broker(1_604_210_399) - 1_604_210_399, 3 * 3600); // 1 November 2020
        assert_eq!(broker(1_604_210_400) - 1_604_210_400, 2 * 3600);
        assert_eq!(civil(18_322), (2020, 1)); // 1 March 2020
    }

    #[test]
    fn says_nothing_rather_than_guess() {
        let cell = RiskCell {
            tf_seconds: 3600,
            hours: 4,
            class: "fx".into(),
            w: vec![0.0; 45],
            b: 0.0,
            q: [[1.0, 2.0, 3.0]; 2],
        };
        let m = RiskBandModel {
            schema: "talyon_risk_bands_v1".into(),
            crash_note: String::new(),
            cells: vec![cell],
        };
        let bar = |i: i64| AiBar {
            time: 1_600_000_000 / 3600 * 3600 + i * 3600,
            open: 1.0,
            high: 1.01,
            low: 0.99,
            close: 1.0,
            volume: 5.0,
        };
        let mut bars: Vec<AiBar> = (0..300).map(bar).collect();
        let b = m.bands("fx", 3600, 4, &bars).unwrap();
        assert!(b.half_50 < b.half_80 && b.half_80 < b.half_95 && b.half_50 > 0.0);
        assert!(
            m.bands("crypto", 3600, 4, &bars).is_none()
                && m.bands("fx", 86_400, 4, &bars).is_none()
                && m.bands("fx", 3600, 4, &bars[1..]).is_none()
        );
        bars[7].low = 0.0;
        assert!(m.bands("fx", 3600, 4, &bars).is_none());
    }
}
