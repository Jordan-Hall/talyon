//! Dates and times in words, from unix seconds already moved to local time.

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// (year, month 1-12, day)
pub fn date(seconds: i64) -> (i64, usize, i64) {
    // Howard Hinnant's days-to-civil.
    let z = seconds.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        yoe + era * 400 + i64::from(month <= 2),
        month as usize,
        doy - (153 * mp + 2) / 5 + 1,
    )
}

pub fn hm(seconds: i64) -> String {
    let s = seconds.rem_euclid(86_400);
    format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// "22 Dec"
pub fn day(seconds: i64) -> String {
    let (_, m, d) = date(seconds);
    format!("{d} {}", MONTHS[m - 1])
}

/// "Tue 22 Dec 14:05"
pub fn full(seconds: i64) -> String {
    let weekday = DAYS[(seconds.div_euclid(86_400) + 3).rem_euclid(7) as usize];
    format!("{weekday} {} {}", day(seconds), hm(seconds))
}

/// "22 Dec 2026 14:05"
pub fn stamp(seconds: i64) -> String {
    format!("{} {} {}", day(seconds), date(seconds).0, hm(seconds))
}

/// Time left, as "12:04" or "3:12:04".
pub fn left(seconds: i64) -> String {
    let s = seconds.max(0);
    let (h, m, s) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// "3 days 4 hours", "12 minutes": how long a trade was held.
pub fn lasted(seconds: i64) -> String {
    let n = |n: i64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    let s = seconds.max(0);
    match (s / 86_400, s % 86_400 / 3600, s % 3600 / 60) {
        (0, 0, 0) => "under a minute".into(),
        (0, 0, m) => n(m, "minute"),
        (0, h, 0) => n(h, "hour"),
        (0, h, m) => format!("{} {}", n(h, "hour"), n(m, "minute")),
        (d, 0, _) => n(d, "day"),
        (d, h, _) => format!("{} {}", n(d, "day"), n(h, "hour")),
    }
}

/// "2026-12-22T14:05:09Z", for the connection log.
pub fn iso(seconds: i64) -> String {
    let (y, m, d) = date(seconds);
    let s = seconds.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_times_are_right() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(full(1_798_034_700), "Wed 23 Dec 14:05");
        assert_eq!(stamp(1_798_034_700), "23 Dec 2026 14:05");
        assert_eq!(iso(-1), "1969-12-31T23:59:59Z");
        assert_eq!(
            (left(724).as_str(), left(11_524).as_str(), left(-5).as_str()),
            ("12:04", "3:12:04", "0:00")
        );
        assert_eq!(
            (
                lasted(60).as_str(),
                lasted(3_660).as_str(),
                lasted(277_200).as_str(),
                lasted(5).as_str()
            ),
            (
                "1 minute",
                "1 hour 1 minute",
                "3 days 5 hours",
                "under a minute"
            )
        );
    }
}
