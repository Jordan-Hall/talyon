//! Economic releases, as the hub lists them.

use serde_json::Value;

use super::json::{flag_or, int, list, text};

pub const DAY: i64 = 86_400;

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub name: String,
    pub currency: String,
    pub importance: String,
    pub time: i64,
    pub figures: String,
}

impl Release {
    /// A shape and a word, never a colour alone.
    pub fn mark(&self) -> &'static str {
        match self.importance.as_str() {
            "high" => "◆ High",
            "medium" => "▲ Medium",
            _ => "● Low",
        }
    }
}

/// The releases in order, or why there are none to trust.
pub fn read(v: &Value) -> Result<Vec<Release>, String> {
    if !flag_or(v, "ok", true) {
        return Err(format!(
            "The calendar did not load, so check for news before you trade. {}",
            text(v, "note")
        )
        .trim_end()
        .into());
    }
    let mut all: Vec<Release> = list(v, "events")
        .into_iter()
        .map(|e| Release {
            name: text(e, "name"),
            currency: text(e, "currency"),
            importance: text(e, "importance"),
            time: int(e, "timestamp"),
            figures: ["actual", "forecast", "previous"]
                .iter()
                .map(|k| (k, text(e, k)))
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(", "),
        })
        .filter(|r| r.time > 0)
        .collect();
    all.sort_by_key(|r| r.time);
    Ok(all)
}

pub fn day_of(t: i64) -> i64 {
    t.div_euclid(DAY) * DAY
}

/// Monday to Sunday of the week `t` is in.
pub fn week(t: i64) -> Vec<i64> {
    // 1 January 1970 was a Thursday.
    let monday = day_of(t) - (t.div_euclid(DAY) + 3).rem_euclid(7) * DAY;
    (0..7).map(|i| monday + i * DAY).collect()
}

/// The days on screen: one, a week or a month.
pub fn days(span: &str, t: i64) -> Vec<i64> {
    match span {
        "day" => vec![day_of(t)],
        "month" => {
            let (first, next) = (month(t, 0), month(t, 1));
            (0..(next - first) / DAY).map(|i| first + i * DAY).collect()
        }
        _ => week(t),
    }
}

/// The first day of the month `by` months from the one `t` is in.
fn month(t: i64, by: i64) -> i64 {
    let mut first = day_of(t) - (super::clock::date(t).2 - 1) * DAY;
    for _ in 0..by.abs() {
        // Any day of the month before or after, then back to its first.
        let inside = if by > 0 {
            first + 31 * DAY
        } else {
            first - DAY
        };
        first = inside - (super::clock::date(inside).2 - 1) * DAY;
    }
    first
}

pub fn step(span: &str, t: i64, by: i64) -> i64 {
    match span {
        "day" => t + by * DAY,
        "month" => month(t, by),
        _ => t + by * 7 * DAY,
    }
}

/// How many days of the week come before this one, from Monday.
pub fn weekday(t: i64) -> i64 {
    (t.div_euclid(DAY) + 3).rem_euclid(7)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_calendar_that_failed_never_reads_as_no_news() {
        assert!(read(&json!({"ok": false, "note": "Feed down."}))
            .unwrap_err()
            .ends_with("Feed down."));
        let r = read(&json!({"events": [{"name": "CPI", "currency": "USD", "importance": "high", "timestamp": 200, "forecast": "2%"}, {"name": "PMI", "timestamp": 100}, {"name": "x"}]})).unwrap();
        assert_eq!(
            (
                r.len(),
                r[0].name.as_str(),
                r[1].mark(),
                r[1].figures.as_str()
            ),
            (2, "PMI", "◆ High", "forecast 2%")
        );
    }

    #[test]
    fn months_have_their_own_length() {
        let feb = 1_772_323_200 - 5 * DAY; // 24 February 2026
        let d = days("month", feb);
        assert_eq!(
            (
                d.len(),
                super::super::clock::day(d[0]),
                super::super::clock::day(d[27])
            ),
            (28, "1 Feb".into(), "28 Feb".into())
        );
        assert_eq!(super::super::clock::day(step("month", feb, 1)), "1 Mar");
        assert_eq!(super::super::clock::day(step("month", feb, -2)), "1 Dec");
        assert_eq!(
            (
                weekday(d[0]),
                days("day", feb).len(),
                days("week", feb).len()
            ),
            (6, 1, 7)
        );
    }

    #[test]
    fn a_week_starts_on_monday() {
        // Wednesday 23 December 2026.
        let w = week(1_798_000_000);
        assert_eq!(
            super::super::clock::day(w[0]),
            super::super::clock::day(1_797_811_200)
        );
        assert!(w[0] <= 1_798_000_000 && 1_798_000_000 < w[6] + DAY && (w[0] / DAY + 3) % 7 == 0);
    }
}
