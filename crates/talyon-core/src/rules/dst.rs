//! Per-timestamp Daylight Saving Time (DST) offset calculation (B7).
//!
//! MT5 brokers almost universally align server time to the New York market close
//! (UTC+2 in US winter, UTC+3 in US summer), while European sessions shift on
//! UK/EU DST dates. Applying a single fixed `server_offset` across a multi-month
//! backtest shifts session windows and daily opens by one hour for half the year.
//! This pure calendar module computes the exact UTC offset for any Unix timestamp
//! with zero external timezone database dependency.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrokerZone {
    /// Static UTC offset in seconds.
    Fixed(i64),
    /// Standard MT5 New York-close server: UTC+2 (winter) / UTC+3 (US DST).
    NewYorkServer,
    /// London local time: UTC+0 (GMT) / UTC+1 (BST, EU/UK DST).
    London,
    /// New York local time: UTC-5 (EST) / UTC-4 (EDT, US DST).
    NewYorkLocal,
    /// Central European time: UTC+1 (CET) / UTC+2 (CEST, EU DST).
    EuropeCentral,
}

/// Convert Unix seconds to `(year, month 1..=12, day 1..=31, weekday 0=Sun..6=Sat, hour 0..23)`.
pub fn civil_from_unix(ts: i64) -> (i32, u32, u32, u32, u32) {
    let days = ts.div_euclid(86_400);
    let secs_of_day = ts.rem_euclid(86_400);
    let hour = (secs_of_day / 3600) as u32;
    // 1970-01-01 was Thursday (weekday = 4).
    let weekday = (days + 4).rem_euclid(7) as u32;
    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
    (year, m, d, weekday, hour)
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Unix timestamp (UTC) of the Nth Sunday (1-indexed) of `month` in `year` at `utc_hour`.
fn nth_sunday_utc(year: i32, month: u32, nth: u32, utc_hour: i64) -> i64 {
    let first_day = days_from_civil(year, month, 1);
    let first_wd = (first_day + 4).rem_euclid(7) as u32; // 0 = Sun
    let delta_to_sun = (7 - first_wd) % 7;
    let day = 1 + delta_to_sun + 7 * (nth.saturating_sub(1));
    days_from_civil(year, month, day) * 86_400 + utc_hour * 3600
}

/// Unix timestamp (UTC) of the last Sunday of `month` in `year` at `utc_hour`.
fn last_sunday_utc(year: i32, month: u32, utc_hour: i64) -> i64 {
    let last_day_num = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    };
    let last_day = days_from_civil(year, month, last_day_num);
    let last_wd = (last_day + 4).rem_euclid(7) as u32; // 0 = Sun
    (last_day - last_wd as i64) * 86_400 + utc_hour * 3600
}

/// True when US Daylight Saving Time is active (2nd Sunday of March 07:00 UTC -> 1st Sunday of November 06:00 UTC).
pub fn is_us_dst(ts: i64) -> bool {
    let (year, _, _, _, _) = civil_from_unix(ts);
    let start = nth_sunday_utc(year, 3, 2, 7);
    let end = nth_sunday_utc(year, 11, 1, 6);
    ts >= start && ts < end
}

/// True when UK/EU Daylight Saving Time is active (last Sunday of March 01:00 UTC -> last Sunday of October 01:00 UTC).
pub fn is_eu_dst(ts: i64) -> bool {
    let (year, _, _, _, _) = civil_from_unix(ts);
    let start = last_sunday_utc(year, 3, 1);
    let end = last_sunday_utc(year, 10, 1);
    ts >= start && ts < end
}

/// Exact broker/session UTC offset in seconds at Unix timestamp `ts`.
pub fn server_offset_at(ts: i64, zone: BrokerZone) -> i64 {
    match zone {
        BrokerZone::Fixed(s) => s,
        BrokerZone::NewYorkServer => {
            if is_us_dst(ts) {
                3 * 3600
            } else {
                2 * 3600
            }
        }
        BrokerZone::London => {
            if is_eu_dst(ts) {
                3600
            } else {
                0
            }
        }
        BrokerZone::NewYorkLocal => {
            if is_us_dst(ts) {
                -4 * 3600
            } else {
                -5 * 3600
            }
        }
        BrokerZone::EuropeCentral => {
            if is_eu_dst(ts) {
                2 * 3600
            } else {
                3600
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(y: i32, m: u32, d: u32, h: i64) -> i64 {
        days_from_civil(y, m, d) * 86_400 + h * 3600
    }

    #[test]
    fn us_and_eu_dst_transitions_are_exact_including_gap_weeks() {
        // 2026: US DST starts Sun 8 Mar 07:00 UTC; EU DST starts Sun 29 Mar 01:00 UTC.
        assert_eq!(
            server_offset_at(ts(2026, 1, 15, 12), BrokerZone::NewYorkServer),
            7200
        );
        assert_eq!(
            server_offset_at(ts(2026, 3, 8, 6), BrokerZone::NewYorkServer),
            7200
        );
        assert_eq!(
            server_offset_at(ts(2026, 3, 8, 7), BrokerZone::NewYorkServer),
            10_800
        );
        // Gap week (15 Mar 2026): US is in DST (+3h MT5), London is still GMT (0).
        let gap = ts(2026, 3, 15, 12);
        assert_eq!(server_offset_at(gap, BrokerZone::NewYorkServer), 10_800);
        assert_eq!(server_offset_at(gap, BrokerZone::London), 0);
        // Summer (July): both in DST.
        let jul = ts(2026, 7, 10, 12);
        assert_eq!(server_offset_at(jul, BrokerZone::NewYorkServer), 10_800);
        assert_eq!(server_offset_at(jul, BrokerZone::London), 3600);
        assert_eq!(server_offset_at(jul, BrokerZone::NewYorkLocal), -4 * 3600);
        // Autumn transition: EU ends Sun 25 Oct 01:00 UTC, US ends Sun 1 Nov 06:00 UTC.
        let oct28 = ts(2026, 10, 28, 12);
        assert_eq!(server_offset_at(oct28, BrokerZone::London), 0);
        assert_eq!(server_offset_at(oct28, BrokerZone::NewYorkServer), 10_800);
        assert_eq!(
            server_offset_at(ts(2026, 11, 1, 6), BrokerZone::NewYorkServer),
            7200
        );
    }
}
