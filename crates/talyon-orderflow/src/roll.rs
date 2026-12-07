//! Which COMEX gold contract to follow (GC and MGC alike).
//!
//! Gold trades most in the even months (February, April, June, August,
//! October, December: codes G, J, M, Q, V, Z). Follow the nearest one until
//! five business days before its first notice day (the last business day of
//! the month before), then the next. Business days here are Monday to
//! Friday; exchange holidays are not counted, so a roll can come a day early.
//! The same rule as the Android app (docs/ORDERFLOW_GOLD.md).

use alloc::{format, string::String};

const CODES: [(u32, char); 6] = [(2, 'G'), (4, 'J'), (6, 'M'), (8, 'Q'), (10, 'V'), (12, 'Z')];

pub(crate) fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Monday to Friday.
fn business(day: i64) -> bool {
    !matches!((day + 4).rem_euclid(7), 0 | 6)
}

/// The last business day of a month, as days since the epoch.
fn last_business_day(y: i64, m: u32) -> i64 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let mut d = days_from_civil(ny, nm, 1) - 1;
    while !business(d) {
        d -= 1;
    }
    d
}

/// The day to move to the next contract: five business days before the
/// first notice day of contract month `m` of year `y`.
pub fn roll_day(y: i64, m: u32) -> i64 {
    let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    let mut d = last_business_day(py, pm);
    let mut n = 0;
    while n < 5 {
        d -= 1;
        if business(d) {
            n += 1;
        }
    }
    d
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    pub year: i64,
    pub month: u32,
    pub code: char,
    /// When to move on (Unix ms, midnight UTC).
    pub roll_ms: i64,
}

impl Contract {
    /// "GCZ6": the root, month code and one year digit.
    pub fn short(&self, root: &str) -> String {
        format!("{root}{}{}", self.code, self.year.rem_euclid(10))
    }
    /// "/GCZ26:XCEC": the dxLink symbol.
    pub fn dxlink(&self, root: &str) -> String {
        format!("/{root}{}{:02}:XCEC", self.code, self.year.rem_euclid(100))
    }
}

/// The contract to follow at `now_ms`.
pub fn front(now_ms: i64) -> Contract {
    let today = now_ms.div_euclid(86_400_000);
    let (mut y, m0, _) = civil_from_days(today);
    let mut start = CODES.iter().position(|(m, _)| *m >= m0).unwrap_or_else(|| {
        y += 1;
        0
    });
    loop {
        for &(m, code) in &CODES[start..] {
            let r = roll_day(y, m);
            if today < r {
                return Contract {
                    year: y,
                    month: m,
                    code,
                    roll_ms: r * 86_400_000,
                };
            }
        }
        y += 1;
        start = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ms(y: i64, m: u32, d: u32) -> i64 {
        days_from_civil(y, m, d) * 86_400_000
    }

    #[test]
    fn october_2026_follows_december() {
        let c = front(ms(2026, 10, 3) + 3_600_000);
        assert_eq!(
            (c.short("GC"), c.dxlink("GC"), c.dxlink("MGC")),
            (
                "GCZ6".to_string(),
                "/GCZ26:XCEC".to_string(),
                "/MGCZ26:XCEC".to_string()
            )
        );
        assert_eq!(
            civil_from_days(c.roll_ms / 86_400_000),
            (2026, 11, 23),
            "five business days before Mon 30 Nov"
        );
        // On the roll day it moves to February.
        let next = front(ms(2026, 11, 23));
        assert_eq!(next.short("GC"), "GCG7");
    }

    #[test]
    fn year_wrap_and_calendar() {
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert!(
            business(days_from_civil(2026, 10, 2)) && !business(days_from_civil(2026, 10, 3)),
            "Fri yes, Sat no"
        );
        // Late December follows February of the next year.
        assert_eq!(front(ms(2026, 12, 28)).short("MGC"), "MGCG7");
        // The last business day of May 2027 (the June contract's first notice day).
        assert_eq!(
            civil_from_days(last_business_day(2027, 5)),
            (2027, 5, 31),
            "Mon 31 May 2027 (holidays not counted)"
        );
    }
}
