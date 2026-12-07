//! Chart timeframes beyond the seven the engine stores: MT5's full list
//! (M1 M2 M3 M4 M5 M6 M10 M12 M15 M20 M30, H1 H2 H3 H4 H6 H8 H12, D1 W1 MN1)
//! and any N minutes, hours, days, weeks or months a member adds ("90m",
//! "2D", "3M"). The stored timeframes ([`Timeframe`]) come from the broker as
//! they always did; every other frame is built here from the nearest smaller
//! stored one that divides it, aligned to the broker's server clock (its
//! midnight, its Sunday week start, its calendar months), never to UTC.
//!
//! Times stay unix seconds UTC. A broker's server clock is UTC plus an
//! offset that may change twice a year: brokers on the "New York close"
//! convention (GMT+2 in winter, GMT+3 while the US is on summer time) move
//! with US daylight saving, which [`ServerClock`] follows; any other offset
//! is taken as fixed.

use crate::model::Bar;
use crate::timeframe::Timeframe;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unit {
    Minute,
    Hour,
    Day,
    Week,
    Month,
}

/// A chart timeframe: `n` of a unit, in its canonical form (90 minutes is
/// "M90", 120 minutes is "H2", 24 hours is "D1").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChartFrame {
    pub unit: Unit,
    pub n: u32,
}

const MAX_MINUTES: u32 = 1439;
const MAX_HOURS: u32 = 23;
const MAX_DAYS: u32 = 365;
const MAX_WEEKS: u32 = 52;
const MAX_MONTHS: u32 = 12;

impl ChartFrame {
    /// MT5's own list, in its order.
    pub const MT5: [&'static str; 21] = [
        "M1", "M2", "M3", "M4", "M5", "M6", "M10", "M12", "M15", "M20", "M30", "H1", "H2", "H3",
        "H4", "H6", "H8", "H12", "D1", "W1", "MN1",
    ];

    /// Any of "M15", "h4", "MN", "MN1", "W1", "D2", or the short forms
    /// "90m", "2h", "2D", "1W", "3M" (TradingView: a capital M after the number
    /// is months, a small m minutes). Canonicalised; out-of-range is None.
    pub fn parse(s: &str) -> Option<ChartFrame> {
        let t = s.trim();
        if t.is_empty() || t.len() > 8 {
            return None;
        }
        let (unit, n) = if let Some(rest) = t
            .strip_prefix("MN")
            .or_else(|| t.strip_prefix("mn"))
            .or_else(|| t.strip_prefix("Mn"))
        {
            (
                Unit::Month,
                if rest.is_empty() {
                    1
                } else {
                    rest.parse::<u32>().ok()?
                },
            )
        } else if t.as_bytes()[0].is_ascii_alphabetic() {
            let n = t[1..].parse::<u32>().ok()?;
            let unit = match t.as_bytes()[0] {
                b'M' | b'm' => Unit::Minute,
                b'H' | b'h' => Unit::Hour,
                b'D' | b'd' => Unit::Day,
                b'W' | b'w' => Unit::Week,
                _ => return None,
            };
            (unit, n)
        } else {
            let split = t.find(|c: char| !c.is_ascii_digit())?;
            let n = t[..split].parse::<u32>().ok()?;
            let unit = match &t[split..] {
                "m" | "min" => Unit::Minute,
                "h" | "H" => Unit::Hour,
                "d" | "D" => Unit::Day,
                "w" | "W" => Unit::Week,
                "M" | "mo" | "MN" => Unit::Month,
                _ => return None,
            };
            (unit, n)
        };
        ChartFrame::new(unit, n)
    }

    /// The canonical frame for `n` of `unit`, or None when out of range.
    pub fn new(unit: Unit, n: u32) -> Option<ChartFrame> {
        if n == 0 {
            return None;
        }
        let (unit, n) = match unit {
            Unit::Minute if n % 1440 == 0 => (Unit::Day, n / 1440),
            Unit::Minute if n % 60 == 0 && n / 60 <= MAX_HOURS => (Unit::Hour, n / 60),
            Unit::Hour if n % 24 == 0 => (Unit::Day, n / 24),
            other => (other, n),
        };
        let max = match unit {
            Unit::Minute => MAX_MINUTES,
            Unit::Hour => MAX_HOURS,
            Unit::Day => MAX_DAYS,
            Unit::Week => MAX_WEEKS,
            Unit::Month => MAX_MONTHS,
        };
        (n <= max).then_some(ChartFrame { unit, n })
    }

    pub fn name(&self) -> String {
        match self.unit {
            Unit::Minute => format!("M{}", self.n),
            Unit::Hour => format!("H{}", self.n),
            Unit::Day => format!("D{}", self.n),
            Unit::Week => format!("W{}", self.n),
            Unit::Month => format!("MN{}", self.n),
        }
    }

    /// The bar length; a month is taken as 30 days (for counts and display only).
    pub fn nominal_seconds(&self) -> i64 {
        let n = self.n as i64;
        match self.unit {
            Unit::Minute => n * 60,
            Unit::Hour => n * 3600,
            Unit::Day => n * 86_400,
            Unit::Week => n * 7 * 86_400,
            Unit::Month => n * 30 * 86_400,
        }
    }

    /// The stored timeframe this is, when it is one: then the broker's own bars are used as they are.
    pub fn stored(&self) -> Option<Timeframe> {
        Timeframe::parse(&self.name())
    }

    /// The stored timeframe the bars are built from: the broker's own when it
    /// is one, else the largest stored one that divides it evenly (days,
    /// weeks and months from D1).
    pub fn base(&self) -> Timeframe {
        if let Some(tf) = self.stored() {
            return tf;
        }
        match self.unit {
            Unit::Day | Unit::Week | Unit::Month => Timeframe::D1,
            Unit::Minute | Unit::Hour => {
                let secs = self.nominal_seconds();
                Timeframe::ALL
                    .iter()
                    .rev()
                    .copied()
                    .filter(|tf| *tf != Timeframe::D1)
                    .find(|tf| tf.seconds() <= secs && secs % tf.seconds() == 0)
                    .unwrap_or(Timeframe::M1)
            }
        }
    }

    /// About how many base bars make one of these (a month as 23 trading days).
    pub fn base_per_bar(&self) -> usize {
        match self.unit {
            Unit::Month => 23 * self.n as usize,
            Unit::Week => 5 * self.n as usize,
            _ => (self.nominal_seconds() / self.base().seconds()).max(1) as usize,
        }
    }
}

/// The broker's server clock: UTC plus `offset_at(t)`.
#[derive(Debug, Clone, Copy)]
pub struct ServerClock {
    offset_now: i64,
}

impl ServerClock {
    pub fn new(offset_now: i64) -> Self {
        Self { offset_now }
    }

    /// The server's offset at `t`. A broker at GMT+2 or GMT+3 is taken to keep
    /// New York close: +3 while the US is on summer time, +2 otherwise.
    pub fn offset_at(&self, t: i64) -> i64 {
        if self.offset_now == 7200 || self.offset_now == 10_800 {
            if us_summer_time(t) { 10_800 } else { 7200 }
        } else {
            self.offset_now
        }
    }
}

/// US daylight saving at `t`: from 02:00 local on the second Sunday of March
/// (07:00 UTC) to 02:00 local on the first Sunday of November (06:00 UTC).
pub fn us_summer_time(t: i64) -> bool {
    let (year, _, _) = civil_from_days(t.div_euclid(86_400));
    let start = days_from_civil(year, 3, 1);
    let second_sunday = start + (7 - weekday(start)) % 7 + 7;
    let nov = days_from_civil(year, 11, 1);
    let first_sunday = nov + (7 - weekday(nov)) % 7;
    t >= second_sunday * 86_400 + 7 * 3600 && t < first_sunday * 86_400 + 6 * 3600
}

/// 0 = Sunday … 6 = Saturday, for days since 1970-01-01 (a Thursday).
fn weekday(days: i64) -> i64 {
    (days + 4).rem_euclid(7)
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date (year, month 1–12, day 1–31) of days since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// When the bar holding `t` opens, in unix seconds UTC, on the server's clock.
pub fn frame_start(t: i64, frame: &ChartFrame, clock: &ServerClock) -> i64 {
    let offset = clock.offset_at(t);
    let local = t + offset;
    let day = local.div_euclid(86_400);
    let midnight = day * 86_400;
    let n = frame.n as i64;
    let start_local = match frame.unit {
        // Intraday bars restart at the server's midnight, as MT5 draws them.
        Unit::Minute | Unit::Hour => {
            let p = frame.nominal_seconds();
            midnight + (local - midnight).div_euclid(p) * p
        }
        Unit::Day => day.div_euclid(n) * n * 86_400,
        // Weeks start on the server's Sunday, as MT5's W1.
        Unit::Week => {
            let sunday = day - weekday(day);
            let week = (sunday - 3).div_euclid(7); // 1970-01-04 (day 3) was the first Sunday: week 0
            (week.div_euclid(n) * n * 7 + 3) * 86_400
        }
        Unit::Month => {
            let (y, m, _) = civil_from_days(day);
            let index = y * 12 + (m - 1);
            let first = index.div_euclid(n) * n;
            days_from_civil(first.div_euclid(12), first.rem_euclid(12) + 1, 1) * 86_400
        }
    };
    start_local - offset
}

/// `base` (oldest first) as bars of `frame`. A gap in the base bars (a
/// weekend, a holiday) leaves no bar, never an invented flat one.
pub fn aggregate(base: &[Bar], frame: &ChartFrame, clock: &ServerClock) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for b in base {
        let start = frame_start(b.time, frame, clock);
        match out.last_mut() {
            Some(last) if last.time == start => {
                last.high = last.high.max(b.high);
                last.low = last.low.min(b.low);
                last.close = b.close;
                last.volume += b.volume;
            }
            Some(last) if last.time > start => {} // out of order: never rewrite a closed bar
            _ => out.push(Bar { time: start, ..*b }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(time: i64, price: f64) -> Bar {
        Bar {
            time,
            open: price,
            high: price + 1.0,
            low: price - 1.0,
            close: price + 0.5,
            volume: 1.0,
        }
    }
    fn utc(y: i64, m: i64, d: i64, h: i64, min: i64) -> i64 {
        days_from_civil(y, m, d) * 86_400 + h * 3600 + min * 60
    }

    #[test]
    fn parses_mt5_names_and_short_forms_canonically() {
        for name in ChartFrame::MT5 {
            assert_eq!(ChartFrame::parse(name).unwrap().name(), name);
        }
        assert_eq!(ChartFrame::parse("90m").unwrap().name(), "M90");
        assert_eq!(ChartFrame::parse("120m").unwrap().name(), "H2");
        assert_eq!(ChartFrame::parse("2D").unwrap().name(), "D2");
        assert_eq!(ChartFrame::parse("3M").unwrap().name(), "MN3");
        assert_eq!(ChartFrame::parse("mn").unwrap().name(), "MN1");
        assert_eq!(ChartFrame::parse("h24").unwrap().name(), "D1");
        assert_eq!(ChartFrame::parse("1w").unwrap().name(), "W1");
        assert_eq!(ChartFrame::parse("M0"), None);
        assert_eq!(ChartFrame::parse("13M"), None);
        assert_eq!(ChartFrame::parse("x5"), None);
    }

    #[test]
    fn builds_from_the_broker_frame_when_it_has_one_else_the_nearest_divisor() {
        assert_eq!(ChartFrame::parse("M15").unwrap().base(), Timeframe::M15);
        assert_eq!(ChartFrame::parse("M10").unwrap().base(), Timeframe::M5);
        assert_eq!(ChartFrame::parse("M3").unwrap().base(), Timeframe::M1);
        assert_eq!(ChartFrame::parse("M90").unwrap().base(), Timeframe::M30);
        assert_eq!(ChartFrame::parse("H6").unwrap().base(), Timeframe::H1);
        assert_eq!(ChartFrame::parse("H8").unwrap().base(), Timeframe::H4);
        assert_eq!(ChartFrame::parse("H12").unwrap().base(), Timeframe::H4);
        assert_eq!(ChartFrame::parse("W1").unwrap().base(), Timeframe::D1);
        assert_eq!(ChartFrame::parse("MN1").unwrap().base(), Timeframe::D1);
        assert_eq!(ChartFrame::parse("H2").unwrap().base_per_bar(), 2);
    }

    #[test]
    fn follows_us_daylight_saving_for_a_new_york_close_broker() {
        // 2025: US summer time from 9 March 07:00 UTC to 2 November 06:00 UTC.
        assert!(!us_summer_time(utc(2025, 3, 9, 6, 59)));
        assert!(us_summer_time(utc(2025, 3, 9, 7, 0)));
        assert!(us_summer_time(utc(2025, 11, 2, 5, 59)));
        assert!(!us_summer_time(utc(2025, 11, 2, 6, 0)));
        let clock = ServerClock::new(10_800);
        assert_eq!(clock.offset_at(utc(2025, 1, 15, 12, 0)), 7200);
        assert_eq!(clock.offset_at(utc(2025, 7, 15, 12, 0)), 10_800);
        assert_eq!(ServerClock::new(0).offset_at(utc(2025, 7, 15, 12, 0)), 0);
    }

    #[test]
    fn hour_bars_start_on_the_server_clock_across_a_dst_change() {
        // H2 on a GMT+2/+3 broker: winter server midnight is 22:00 UTC, summer 21:00 UTC.
        let clock = ServerClock::new(10_800);
        let h2 = ChartFrame::parse("H2").unwrap();
        assert_eq!(
            frame_start(utc(2025, 1, 15, 23, 30), &h2, &clock),
            utc(2025, 1, 15, 22, 0)
        );
        assert_eq!(
            frame_start(utc(2025, 7, 15, 22, 30), &h2, &clock),
            utc(2025, 7, 15, 21, 0)
        );
        let h4 = ChartFrame::parse("H3").unwrap();
        assert_eq!(
            frame_start(utc(2025, 7, 15, 23, 59), &h4, &clock),
            utc(2025, 7, 15, 21, 0)
        );
        // UTC broker: plain UTC boundaries.
        assert_eq!(
            frame_start(utc(2025, 7, 15, 23, 30), &h2, &ServerClock::new(0)),
            utc(2025, 7, 15, 22, 0)
        );
    }

    #[test]
    fn weeks_start_on_the_server_sunday_and_months_on_the_first() {
        let clock = ServerClock::new(10_800);
        let w1 = ChartFrame::parse("W1").unwrap();
        // Wednesday 16 July 2025, 12:00 UTC: the week opened Sunday 13 July 00:00 server = Saturday 21:00 UTC.
        assert_eq!(
            frame_start(utc(2025, 7, 16, 12, 0), &w1, &clock),
            utc(2025, 7, 12, 21, 0)
        );
        // A Monday early on the server clock, still Sunday in UTC: the same week.
        assert_eq!(
            frame_start(utc(2025, 7, 13, 22, 0), &w1, &clock),
            utc(2025, 7, 12, 21, 0)
        );
        let mn = ChartFrame::parse("MN1").unwrap();
        // 31 July 22:00 UTC is already 1 August on a GMT+3 server.
        assert_eq!(
            frame_start(utc(2025, 7, 31, 22, 0), &mn, &clock),
            utc(2025, 7, 31, 21, 0)
        );
        assert_eq!(
            frame_start(utc(2025, 7, 31, 20, 0), &mn, &clock),
            utc(2025, 6, 30, 21, 0)
        );
        let mn3 = ChartFrame::parse("3M").unwrap();
        assert_eq!(
            frame_start(utc(2025, 5, 10, 12, 0), &mn3, &ServerClock::new(0)),
            utc(2025, 4, 1, 0, 0)
        );
    }

    #[test]
    fn aggregation_merges_bars_and_leaves_weekend_gaps_empty() {
        let clock = ServerClock::new(0);
        let h4 = ChartFrame::parse("H4").unwrap();
        // Friday 20:00–23:00 then Monday 00:00 on a UTC clock (Sunday absent).
        let fri = utc(2025, 7, 18, 20, 0);
        let mon = utc(2025, 7, 21, 0, 0);
        let base = [
            bar(fri, 10.0),
            bar(fri + 3600, 12.0),
            bar(fri + 7200, 9.0),
            bar(fri + 10_800, 11.0),
            bar(mon, 20.0),
            bar(mon + 3600, 21.0),
        ];
        let out = aggregate(&base, &h4, &clock);
        assert_eq!(out.len(), 2, "no bar for the weekend");
        assert_eq!(out[0].time, fri);
        assert_eq!(out[0].open, 10.0);
        assert_eq!(out[0].high, 13.0);
        assert_eq!(out[0].low, 8.0);
        assert_eq!(out[0].close, 11.5);
        assert_eq!(out[0].volume, 4.0);
        assert_eq!(out[1].time, mon);
        assert_eq!(out[1].close, 21.5);
    }

    #[test]
    fn a_daylight_saving_change_keeps_daily_bars_on_server_midnight() {
        // D1 bars stamped at server midnight on each side of the March change (GMT+2 → GMT+3).
        let clock = ServerClock::new(10_800);
        let before = utc(2025, 3, 6, 22, 0); // Friday 7 March server, winter
        let after = utc(2025, 3, 9, 21, 0); // Monday 10 March server, summer
        let w1 = ChartFrame::parse("W1").unwrap();
        let out = aggregate(&[bar(before, 1.0), bar(after, 2.0)], &w1, &clock);
        assert_eq!(
            out.len(),
            2,
            "the change falls on the weekend between the two weeks"
        );
        assert_eq!(
            out[1].time,
            utc(2025, 3, 8, 21, 0),
            "Sunday 9 March 00:00 server, already summer time"
        );
        let d2 = ChartFrame::parse("D2").unwrap();
        assert_eq!(
            aggregate(&[bar(before, 1.0)], &d2, &clock)[0].time % 3600,
            0
        );
    }
}
