//! A firm's trading day: when it starts over, what the account did at each one's end, and the
//! best day's share of the profit.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;

/// When a firm's day starts over. Clocks change on different dates in America and Europe, so
/// a fixed hour in UTC would be wrong for part of the year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DayReset {
    /// 5 pm in Chicago: US futures firms.
    Chicago,
    /// Midnight in Prague.
    Prague,
    /// Midnight on most MT5 servers, which is 5 pm in New York.
    Broker,
    /// Midnight UTC, and anything a newer app adds.
    #[default]
    #[serde(other)]
    Utc,
}

/// The days since 1970 of a date.
fn day_of(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn year_of(day: i64) -> i64 {
    let mut y = 1970 + day.div_euclid(366);
    while day_of(y + 1, 1, 1) <= day {
        y += 1;
    }
    y
}

/// The first Sunday on or after a day. 1 January 1970 was a Thursday.
fn sunday_from(day: i64) -> i64 {
    day + (3 - day).rem_euclid(7)
}

/// Whether American clocks are on summer time: 2 am on the second Sunday of March to 2 am on
/// the first of November, `behind` UTC in winter.
fn us_summer(utc: i64, behind: i64) -> bool {
    let year = year_of(utc.div_euclid(DAY));
    let from = (sunday_from(day_of(year, 3, 1)) + 7) * DAY + 2 * HOUR + behind;
    let to = sunday_from(day_of(year, 11, 1)) * DAY + HOUR + behind;
    (from..to).contains(&utc)
}

/// European clocks: 1 am UTC on the last Sundays of March and October.
fn eu_summer(utc: i64) -> bool {
    let year = year_of(utc.div_euclid(DAY));
    let last = |month| sunday_from(day_of(year, month, 25)) * DAY + HOUR;
    (last(3)..last(10)).contains(&utc)
}

impl DayReset {
    /// Which of the firm's days a moment (Unix seconds) is in. Only for telling days apart
    /// and in order.
    pub fn day(self, utc: i64) -> i64 {
        let summer = |on: bool| if on { HOUR } else { 0 };
        let ahead = match self {
            DayReset::Utc => 0,
            DayReset::Prague => HOUR + summer(eu_summer(utc)),
            // 5 pm becomes midnight.
            DayReset::Broker => -5 * HOUR + summer(us_summer(utc, 5 * HOUR)) + 7 * HOUR,
            DayReset::Chicago => -6 * HOUR + summer(us_summer(utc, 6 * HOUR)) + 7 * HOUR,
        };
        (utc + ahead).div_euclid(DAY)
    }
}

/// What the Guardian remembers of one account from day to day.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuardDays {
    pub day: i64,
    pub reset: DayReset,
    /// Equity when this day was first seen.
    pub start_equity: f64,
    /// The highest balance a day has ended on (0 = none seen).
    pub high: f64,
    /// The balance when last seen.
    pub balance: f64,
}

impl GuardDays {
    /// Take in the account as it is now. `first_start` is the day's start if this is the
    /// first look at the account. True when there is something new to keep.
    pub fn see(
        &mut self,
        reset: DayReset,
        utc: i64,
        balance: f64,
        equity: f64,
        first_start: f64,
    ) -> bool {
        if !(balance.is_finite() && equity.is_finite() && balance > 0.0 && equity > 0.0) {
            return false;
        }
        let before = *self;
        let day = reset.day(utc);
        if self.balance <= 0.0 {
            (self.day, self.start_equity) = (day, first_start);
        } else if self.reset != reset {
            // The same day on another clock.
            self.day = day;
        } else if day > self.day {
            // The day ended somewhere between the last look and this one. The higher of the
            // two is the safer guess when trades closed in between.
            self.high = self.high.max(self.balance).max(balance);
            (self.day, self.start_equity) = (day, equity);
        }
        (self.reset, self.balance) = (reset, balance);
        *self != before
    }
}

/// The best day against the whole profit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BestDay {
    pub best: f64,
    pub total: f64,
    /// None without a profit in all: there is nothing to take a share of.
    pub share_pct: Option<f64>,
    pub cap_pct: f64,
    /// The share is within the cap.
    pub within: bool,
    /// More profit, on other days, before the best day is within its share.
    pub needed: f64,
}

/// `results` is what each closed trade made and when (Unix seconds).
pub fn best_day(
    results: impl IntoIterator<Item = (i64, f64)>,
    reset: DayReset,
    cap_pct: f64,
) -> BestDay {
    let mut days: BTreeMap<i64, f64> = BTreeMap::new();
    for (at, made) in results {
        *days.entry(reset.day(at)).or_default() += made;
    }
    let best = days.values().copied().fold(0.0, f64::max);
    let total: f64 = days.values().sum();
    let needed = if cap_pct > 0.0 {
        (best / (cap_pct / 100.0) - total).max(0.0)
    } else {
        0.0
    };
    BestDay {
        best,
        total,
        share_pct: (total > 0.0).then(|| best / total * 100.0),
        cap_pct,
        within: cap_pct <= 0.0 || (total > 0.0 && best <= total * cap_pct / 100.0 + 1e-9),
        needed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i64, m: i64, d: i64, h: i64, min: i64) -> i64 {
        day_of(y, m, d) * DAY + h * HOUR + min * 60
    }

    /// The day turns over exactly at this UTC time.
    fn turns(reset: DayReset, t: i64) {
        assert_eq!(reset.day(t), reset.day(t - 1) + 1, "{reset:?} {t}");
    }

    #[test]
    fn dates_are_right() {
        assert_eq!(day_of(1970, 1, 1), 0);
        assert_eq!(day_of(2026, 12, 24), 20_811);
        assert_eq!(year_of(day_of(2026, 12, 31)), 2026);
        assert_eq!(year_of(day_of(2028, 1, 1)), 2028);
        assert_eq!(sunday_from(day_of(2026, 12, 24)), day_of(2026, 12, 27));
    }

    #[test]
    fn each_firms_day_turns_at_its_own_time_all_year() {
        turns(DayReset::Utc, at(2026, 7, 1, 0, 0));
        turns(DayReset::Chicago, at(2026, 1, 15, 23, 0));
        turns(DayReset::Chicago, at(2026, 7, 15, 22, 0));
        turns(DayReset::Broker, at(2026, 1, 15, 22, 0));
        turns(DayReset::Broker, at(2026, 7, 15, 21, 0));
        turns(DayReset::Prague, at(2026, 1, 15, 23, 0));
        turns(DayReset::Prague, at(2026, 7, 15, 22, 0));
        // America changes on 8 March and 1 November 2026, Europe on 29 March and 25 October.
        turns(DayReset::Chicago, at(2026, 3, 6, 23, 0));
        turns(DayReset::Chicago, at(2026, 3, 9, 22, 0));
        turns(DayReset::Broker, at(2026, 10, 30, 21, 0));
        turns(DayReset::Broker, at(2026, 11, 2, 22, 0));
        turns(DayReset::Prague, at(2026, 3, 27, 23, 0));
        turns(DayReset::Prague, at(2026, 3, 30, 22, 0));
        turns(DayReset::Prague, at(2026, 10, 26, 23, 0));
    }

    #[test]
    fn a_reset_from_a_newer_app_reads_as_utc() {
        let r: DayReset = serde_json::from_str("\"tokyo\"").unwrap();
        assert_eq!(r, DayReset::Utc);
        assert_eq!(
            serde_json::to_string(&DayReset::Chicago).unwrap(),
            "\"chicago\""
        );
    }

    #[test]
    fn the_high_is_a_days_end_and_never_todays() {
        let u = DayReset::Utc;
        let mut d = GuardDays::default();
        assert!(d.see(u, 100, 50_000.0, 50_100.0, 49_900.0));
        assert_eq!((d.start_equity, d.high), (49_900.0, 0.0));
        assert!(d.see(u, 200, 51_500.0, 51_500.0, 0.0));
        assert_eq!(d.high, 0.0);
        assert!(
            !d.see(u, 300, 51_500.0, 51_900.0, 0.0),
            "nothing new to keep"
        );
        assert!(d.see(u, DAY + 5, 51_500.0, 51_400.0, 0.0));
        assert_eq!((d.start_equity, d.high), (51_400.0, 51_500.0));
        // A losing day later does not bring it down.
        d.see(u, DAY + 60, 50_000.0, 50_000.0, 0.0);
        d.see(u, 2 * DAY, 50_000.0, 50_000.0, 0.0);
        assert_eq!(d.high, 51_500.0);
        // An answer with nothing in it is not an account.
        assert!(!d.see(u, 3 * DAY, 0.0, 0.0, 0.0));
        // Another clock is not a new day.
        d.see(DayReset::Chicago, 2 * DAY + 60, 50_000.0, 49_000.0, 0.0);
        assert_eq!((d.start_equity, d.high), (50_000.0, 51_500.0));
    }

    #[test]
    fn the_best_day_is_a_share_of_the_whole_profit() {
        // 1,000 on one day, 600 on another, 100 lost on a third.
        let made = [(10, 700.0), (20, 300.0), (DAY, 600.0), (2 * DAY, -100.0)];
        let b = best_day(made, DayReset::Utc, 50.0);
        assert_eq!(
            (b.best, b.total, b.within, b.needed),
            (1_000.0, 1_500.0, false, 500.0)
        );
        assert!((b.share_pct.unwrap() - 66.666).abs() < 0.01);
        assert!(best_day(made, DayReset::Utc, 70.0).within);
        let lost = best_day([(10, 200.0), (DAY, -500.0)], DayReset::Utc, 50.0);
        assert_eq!((lost.share_pct, lost.within), (None, false));
        let none = best_day([], DayReset::Utc, 50.0);
        assert_eq!((none.best, none.total, none.needed), (0.0, 0.0, 0.0));
    }
}
