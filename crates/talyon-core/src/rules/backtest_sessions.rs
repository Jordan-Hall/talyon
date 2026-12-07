//! A backtest's closed trades split by when they opened: the four market
//! sessions, the five blocks of the hours grid and the day of the week, all
//! in UK time with British Summer Time. From the blocks that made money it
//! suggests a `Session::uk_hours` mask ("Trade only these hours").

use super::strategy::{Session, UK_BLOCKS};
use serde::{Deserialize, Serialize};

/// The market sessions as [start, end) minutes of the UK day, BST included.
/// London and New York overlap: the overlap is its own row and a trade in
/// it counts in London, New York and the overlap, so these rows do not add
/// up to the total. Asia runs from Sydney's open to London's (22:00-07:00,
/// over midnight). London 07:00-16:30, New York 13:00-22:00, the overlap
/// 13:00-16:30. New York's own clock change is a few weeks off the UK's;
/// those weeks are read on UK hours.
pub const MARKET_SESSIONS: [(&str, &str, u32, u32); 4] = [
    ("asia", "Asia", 22 * 60, 7 * 60),
    ("london", "London", 7 * 60, 16 * 60 + 30),
    ("new_york", "New York", 13 * 60, 22 * 60),
    ("overlap", "London and New York", 13 * 60, 16 * 60 + 30),
];

/// Weekday names, Monday first (the order of `Session::days` and `uk_hours`).
pub const DAY_NAMES: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// A block or day needs this many closed trades before "Trade only these
/// hours" will judge it: fewer is too few to tell an edge from luck.
pub const MIN_TRADES_TO_JUDGE: usize = 5;

/// The UK weekday (0 Monday) and minute of the UK day of a UTC moment, British
/// Summer Time included (the rulebook's London clock).
pub fn uk_local(utc_seconds: i64) -> (usize, u32) {
    let day_utc = utc_seconds.div_euclid(86_400);
    let minute_utc = (utc_seconds.rem_euclid(86_400) / 60) as u32;
    let offset =
        crate::rulebook::zone_offset_min(crate::rulebook::Zone::London, 0, day_utc, minute_utc)
            as i64;
    let local = utc_seconds + offset * 60;
    (
        ((local.div_euclid(86_400) + 3).rem_euclid(7)) as usize,
        (local.rem_euclid(86_400) / 60) as u32,
    )
}

fn within(minute: u32, start: u32, end: u32) -> bool {
    if start <= end {
        minute >= start && minute < end
    } else {
        minute >= start || minute < end
    }
}

/// One row of the split: the closed trades that opened in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BucketStats {
    /// Stable id: "london", "block_1", "mon"...
    pub key: String,
    /// What the app shows: "London (07:00-16:30)".
    pub label: String,
    pub trades: usize,
    pub wins: usize,
    pub losses: usize,
    pub total_r: f64,
    /// Winning and losing R (losses positive): profit factor is win over loss.
    pub gross_win_r: f64,
    pub gross_loss_r: f64,
    pub average_r: f64,
}
impl BucketStats {
    fn new(key: String, label: String) -> Self {
        Self {
            key,
            label,
            ..Default::default()
        }
    }
    fn add(&mut self, r: f64, scratch: f64) {
        self.trades += 1;
        if r > scratch {
            self.wins += 1;
        } else if r < -scratch {
            self.losses += 1;
        }
        self.total_r += r;
        if r >= 0.0 {
            self.gross_win_r += r;
        } else {
            self.gross_loss_r -= r;
        }
        self.average_r = self.total_r / self.trades as f64;
    }
}

/// The split of a backtest's closed trades. Empty in older results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SessionBreakdown {
    /// Asia, London, New York, then the overlap (overlapping: see [`MARKET_SESSIONS`]).
    pub sessions: Vec<BucketStats>,
    /// The five hours-grid blocks ([`UK_BLOCKS`]); these add up to the total.
    pub blocks: Vec<BucketStats>,
    /// Monday to Sunday, UK days; these add up to the total.
    pub days: Vec<BucketStats>,
    /// "Trade only these hours": a `Session::uk_hours` mask keeping the blocks
    /// that made money on enough trades. `None` when nothing qualifies or it
    /// would change nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested_uk_hours: Option<[u8; 7]>,
}

fn hhmm(m: u32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Split closed trades, each `(opened UTC seconds, R)`, keyed on the time the
/// hours guard checks (the signal candle's open), so a mask built from the
/// split keeps exactly the trades it was built from. `scratch` is the
/// breakeven band: a trade within it is neither a win nor a loss.
pub fn split(trades: &[(i64, f64)], scratch: f64, session: &Session) -> SessionBreakdown {
    let mut out = SessionBreakdown {
        sessions: MARKET_SESSIONS
            .iter()
            .map(|(k, l, a, b)| {
                BucketStats::new((*k).into(), format!("{l} ({}-{})", hhmm(*a), hhmm(*b)))
            })
            .collect(),
        blocks: UK_BLOCKS
            .iter()
            .enumerate()
            .map(|(i, (a, b))| {
                BucketStats::new(format!("block_{i}"), format!("{}-{}", hhmm(*a), hhmm(*b)))
            })
            .collect(),
        days: DAY_NAMES
            .iter()
            .map(|d| BucketStats::new(d[..3].to_ascii_lowercase(), (*d).into()))
            .collect(),
        suggested_uk_hours: None,
    };
    for &(opened, r) in trades {
        let (day, minute) = uk_local(opened);
        for (i, (_, _, a, b)) in MARKET_SESSIONS.iter().enumerate() {
            if within(minute, *a, *b) {
                out.sessions[i].add(r, scratch);
            }
        }
        let block = UK_BLOCKS
            .iter()
            .position(|(a, b)| minute >= *a && minute < *b)
            .unwrap_or(UK_BLOCKS.len() - 1);
        out.blocks[block].add(r, scratch);
        out.days[day].add(r, scratch);
    }
    out.suggested_uk_hours = suggest(&out, session);
    out
}

/// The blocks with at least [`MIN_TRADES_TO_JUDGE`] trades and a profit, on
/// the days the strategy already trades, less any day that lost on at least
/// that many trades. With painted hours already, only hours already painted
/// are kept: a block never tested is never added.
fn suggest(b: &SessionBreakdown, session: &Session) -> Option<[u8; 7]> {
    let judged = |s: &BucketStats| s.trades >= MIN_TRADES_TO_JUDGE;
    let blocks: u8 = b
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, s)| judged(s) && s.total_r > 0.0)
        .fold(0, |m, (i, _)| m | (1 << i));
    if blocks == 0 {
        return None;
    }
    let all_days = !session.days.iter().any(|d| *d);
    let mut mask = [0u8; 7];
    for (d, m) in mask.iter_mut().enumerate() {
        let trades_day = match session.uk_hours {
            Some(h) => h[d] != 0,
            None => all_days || session.days[d],
        };
        let lost = judged(&b.days[d]) && b.days[d].total_r < 0.0;
        if trades_day && !lost {
            *m = blocks & session.uk_hours.map_or(0x1f, |h| h[d]);
        }
    }
    if mask.iter().all(|m| *m == 0) || session.uk_hours == Some(mask) {
        return None;
    }
    Some(mask)
}

#[cfg(test)]
#[path = "backtest_sessions_tests.rs"]
mod tests;
