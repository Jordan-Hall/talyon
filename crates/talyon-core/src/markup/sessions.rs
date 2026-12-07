//! The high and low of each trading session, and whether price has been back
//! for them.
//!
//! A session's extremes are where resting orders accumulate: the stops of
//! everyone who traded the range. That makes them worth drawing in their own
//! right, separately from the swing detector, which does not know or care what
//! time of day it is.
//!
//! What turns them from decoration into information is `high_taken` /
//! `low_taken`: an untouched session high is a level price may be drawn to,
//! and one that has already been traded through is a level that has done its
//! job. Both are useful; they are not the same, and they should not look
//! alike.
//!
//! Sessions are fixed UTC windows, which is the common simplification and is
//! wrong by an hour when London and New York shift for daylight saving at
//! different dates from each other. The alternative is a timezone database for
//! an hour's precision on a level that is itself a zone, so the windows are
//! stated here rather than pretended away.

use crate::model::Bar;
use serde::{Deserialize, Serialize};

/// Name, start hour and end hour in UTC. London and New York overlap, which is
/// real: the overlap is the busiest part of the day.
pub const SESSIONS: [(&str, i64, i64); 3] =
    [("Asia", 0, 8), ("London", 8, 16), ("New York", 13, 21)];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRange {
    pub name: String,
    /// The session's own window, not the first and last bar seen in it.
    pub start: i64,
    pub end: i64,
    pub high: f64,
    pub low: f64,
    pub high_time: i64,
    pub low_time: i64,
    /// The last bar loaded falls inside this session, so it may still extend.
    pub open: bool,
    /// Price has traded beyond this extreme since the session closed.
    pub high_taken: bool,
    pub low_taken: bool,
}

const DAY: i64 = 86_400;

/// The most recent `want` completed-or-running sessions in `bars`.
///
/// Returns them newest first. A session with no bars in it — a weekend, a
/// holiday, a gap in the feed — is simply absent rather than reported flat.
pub fn sessions(bars: &[Bar], want: usize) -> Vec<SessionRange> {
    if bars.is_empty() || want == 0 {
        return Vec::new();
    }
    let last = bars[bars.len() - 1].time;
    let first = bars[0].time;
    let mut out: Vec<SessionRange> = Vec::new();

    // Walk back a day at a time from the day the last bar falls in.
    let mut day = last - last.rem_euclid(DAY);
    while day + DAY > first && out.len() < want * SESSIONS.len() {
        for (name, from_h, to_h) in SESSIONS {
            let start = day + from_h * 3600;
            let end = day + to_h * 3600;
            if start > last {
                continue;
            }
            let mut high = f64::NEG_INFINITY;
            let mut low = f64::INFINITY;
            let (mut high_time, mut low_time) = (0i64, 0i64);
            for b in bars.iter().filter(|b| b.time >= start && b.time < end) {
                if b.high > high {
                    high = b.high;
                    high_time = b.time;
                }
                if b.low < low {
                    low = b.low;
                    low_time = b.time;
                }
            }
            if !high.is_finite() || !low.is_finite() {
                continue; // nothing traded in this window
            }
            let open = last < end;
            // Taken means price went beyond it AFTER the session ended. While
            // the session is still running, extending its own high is not a
            // sweep of it, it is the high moving.
            let after = || bars.iter().filter(|b| b.time >= end);
            let high_taken = !open && after().any(|b| b.high > high);
            let low_taken = !open && after().any(|b| b.low < low);
            out.push(SessionRange {
                name: name.to_string(),
                start,
                end,
                high,
                low,
                high_time,
                low_time,
                open,
                high_taken,
                low_taken,
            });
        }
        day -= DAY;
    }
    out.sort_by_key(|s| -s.start);
    out.truncate(want);
    out
}

/// The sessions of the day the last bar falls in that have started. Before
/// London opens there is no London: yesterday's is a different day's range.
pub fn today(bars: &[Bar]) -> Vec<SessionRange> {
    let Some(last) = bars.last().map(|b| b.time) else {
        return Vec::new();
    };
    let day = last - last.rem_euclid(DAY);
    sessions(bars, SESSIONS.len())
        .into_iter()
        .filter(|s| s.start >= day)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(time: i64, low: f64, high: f64) -> Bar {
        Bar {
            time,
            open: (low + high) / 2.0,
            high,
            low,
            close: (low + high) / 2.0,
            volume: 1.0,
        }
    }

    /// One bar an hour for `hours` from midnight of day zero, each a flat
    /// range around `base`, so a test can dent one hour and see it.
    fn day_of(base: f64, hours: i64) -> Vec<Bar> {
        (0..hours)
            .map(|h| bar(h * 3600, base - 1.0, base + 1.0))
            .collect()
    }

    #[test]
    fn each_session_reports_its_own_window() {
        let mut bars = day_of(100.0, 22);
        bars[3] = bar(3 * 3600, 90.0, 110.0); // Asia, 03:00
        bars[10] = bar(10 * 3600, 95.0, 120.0); // London, 10:00
        bars[18] = bar(18 * 3600, 80.0, 105.0); // New York, 18:00
        let s = sessions(&bars, 3);
        let by = |n: &str| s.iter().find(|x| x.name == n).unwrap().clone();
        assert_eq!((by("Asia").high, by("Asia").low), (110.0, 90.0));
        assert_eq!(by("London").high, 120.0);
        assert_eq!(by("New York").low, 80.0);
        assert_eq!(by("Asia").start, 0);
        assert_eq!(by("Asia").end, 8 * 3600);
    }

    #[test]
    fn a_high_is_taken_only_after_its_session_closed() {
        // Asia tops at 110 at 03:00; London trades to 115 at 10:00.
        let mut bars = day_of(100.0, 12);
        bars[3] = bar(3 * 3600, 90.0, 110.0);
        bars[10] = bar(10 * 3600, 99.0, 115.0);
        let asia = sessions(&bars, 3)
            .into_iter()
            .find(|s| s.name == "Asia")
            .unwrap();
        assert!(!asia.open);
        assert!(asia.high_taken, "London traded through Asia's high");
        assert!(!asia.low_taken);
    }

    #[test]
    fn a_running_session_cannot_have_taken_its_own_extremes() {
        // Bars stop at 05:00, inside Asia. Its high is its high, not a sweep.
        let bars = day_of(100.0, 6);
        let asia = sessions(&bars, 3)
            .into_iter()
            .find(|s| s.name == "Asia")
            .unwrap();
        assert!(asia.open);
        assert!(!asia.high_taken && !asia.low_taken);
    }

    #[test]
    fn a_session_nothing_traded_in_is_absent_not_flat() {
        // Only Asia hours exist in the data.
        let bars = day_of(100.0, 6);
        let names: Vec<String> = sessions(&bars, 9).into_iter().map(|s| s.name).collect();
        assert!(names.contains(&"Asia".to_string()));
        assert!(!names.contains(&"London".to_string()), "{names:?}");
    }

    #[test]
    fn it_walks_back_over_several_days_newest_first() {
        let mut bars = Vec::new();
        for d in 0..3 {
            for h in 0..22 {
                bars.push(bar(d * DAY + h * 3600, 100.0, 101.0));
            }
        }
        let s = sessions(&bars, 5);
        assert_eq!(s.len(), 5);
        assert!(
            s.windows(2).all(|w| w[0].start > w[1].start),
            "newest first"
        );
    }

    #[test]
    fn before_london_opens_only_todays_asia_is_shown() {
        let mut bars = day_of(100.0, 24);
        bars.extend((0..6).map(|h| bar(DAY + h * 3600, 99.0, 101.0)));
        let names: Vec<String> = today(&bars).into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["Asia".to_string()]);
        bars.extend((8..10).map(|h| bar(DAY + h * 3600, 99.0, 101.0)));
        let names: Vec<String> = today(&bars).into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["London".to_string(), "Asia".to_string()]);
    }

    #[test]
    fn empty_in_nothing_out() {
        assert!(sessions(&[], 3).is_empty());
        assert!(sessions(&day_of(100.0, 6), 0).is_empty());
    }
}
