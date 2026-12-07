//! The high, low and middle of the previous day, week and month.
//!
//! Always the previous calendar period, never a rolling window: on a
//! Wednesday the previous week is last Monday to Friday, not the last seven
//! days; on the 3rd the previous month is the whole of last month; on a
//! Monday the previous day is the last trading day before it (Friday on a
//! broker with no weekend candles). The period still running is used only to
//! set the taken flags and is never returned, so nothing that reads these
//! levels -- the chart, a confirmation, a stop or a target -- can use it.
//!
//! These are the levels most traders have on their chart whatever their
//! method: the previous day's high and low are where yesterday's stops sit,
//! and the week's and month's extremes are where the bigger players' stops
//! sit. The middle of each range is where price is fair for that period, and
//! it acts as a level in its own right.
//!
//! They come from the broker's daily candles, never from a fixed UTC window.
//! A broker's day starts at its own midnight (17:00 New York for most gold
//! brokers), so the daily candle already has the right boundaries, including
//! across daylight saving. Weeks and months are built from those days: a day
//! belongs to the week and month of its trading date, which is the calendar
//! date half a day after the candle opens. That reads a candle opening Sunday
//! 22:00 UTC as Monday's, and a candle opening at 00:00 UTC as that same day,
//! so it holds for both kinds of broker clock.
//!
//! `high_taken` / `low_taken` say whether price has traded beyond a previous
//! period's extreme since that period closed, the same meaning as in
//! `sessions`: an untouched previous-day high is a level price may be drawn
//! to; a taken one has done its job.

use crate::model::Bar;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Day,
    Week,
    Month,
}

impl Period {
    /// The short names chart labels use: PDH, PWL, CMM and so on.
    pub fn letter(self) -> char {
        match self {
            Period::Day => 'D',
            Period::Week => 'W',
            Period::Month => 'M',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeriodLevel {
    pub period: Period,
    /// Always false in what [`periods`] returns: the period still running is
    /// never a level. Kept so older readers and older engines' JSON parse;
    /// every consumer still skips a level marked current.
    #[serde(default)]
    pub current: bool,
    /// Open time of the period's first daily candle and the close of its last,
    /// unix seconds UTC.
    pub start: i64,
    pub end: i64,
    pub high: f64,
    pub low: f64,
    /// (high + low) / 2.
    pub mid: f64,
    /// Price has traded beyond this extreme since the period closed.
    #[serde(default)]
    pub high_taken: bool,
    #[serde(default)]
    pub low_taken: bool,
}

impl PeriodLevel {
    /// "PDH", "PDL", "PDM" for the previous day; "CWH" and so on for the
    /// current week. `which` is 'H', 'L' or 'M'.
    pub fn label(&self, which: char) -> String {
        format!(
            "{}{}{}",
            if self.current { 'C' } else { 'P' },
            self.period.letter(),
            which
        )
    }

    /// The three prices with their labels, high first.
    pub fn prices(&self) -> [(String, f64); 3] {
        [
            (self.label('H'), self.high),
            (self.label('L'), self.low),
            (self.label('M'), self.mid),
        ]
    }
}

const DAY: i64 = 86_400;

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// The trading date of a daily candle, as days since the epoch.
fn trading_day(open_time: i64) -> i64 {
    (open_time + DAY / 2).div_euclid(DAY)
}

/// Monday-based week number since the epoch (1970-01-01 was a Thursday).
fn week_key(day: i64) -> i64 {
    (day + 3).div_euclid(7)
}

fn month_key(day: i64) -> i64 {
    let (y, m, _) = civil(day);
    y * 12 + m as i64
}

/// Monday-based weekday of a day number: 0 is Monday, 6 is Sunday.
fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// The trading date of each daily candle. A Sunday candle with no Saturday
/// candle before it is the first hours of Monday's session on a broker whose
/// day starts at UTC midnight, not a day of its own: it is read as Monday's, so
/// Monday's previous day is Friday and the stub's prices are not added to the
/// week that has just ended. A crypto broker (a Saturday candle, then
/// Sunday's) keeps Sunday as the day it is.
fn trading_days(daily: &[Bar]) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::with_capacity(daily.len());
    for b in daily {
        let mut day = trading_day(b.time);
        if weekday(day) == 6 && out.last().is_some_and(|prev| *prev != day - 1) {
            day += 1;
        }
        out.push(day);
    }
    out
}

fn period_key(day: i64, period: Period) -> i64 {
    match period {
        Period::Day => day,
        Period::Week => week_key(day),
        Period::Month => month_key(day),
    }
}

fn group(daily: &[Bar], days: &[i64], period: Period) -> Vec<(i64, Vec<Bar>)> {
    let mut out: Vec<(i64, Vec<Bar>)> = Vec::new();
    for (b, day) in daily.iter().zip(days) {
        let key = period_key(*day, period);
        match out.last_mut() {
            Some((k, v)) if *k == key => v.push(*b),
            _ => out.push((key, vec![*b])),
        }
    }
    out
}

fn level(period: Period, current: bool, bars: &[Bar]) -> Option<PeriodLevel> {
    let first = bars.first()?;
    let last = bars.last()?;
    let high = bars.iter().map(|b| b.high).fold(f64::MIN, f64::max);
    let low = bars.iter().map(|b| b.low).fold(f64::MAX, f64::min);
    if !(high.is_finite() && low.is_finite()) || low > high {
        return None;
    }
    Some(PeriodLevel {
        period,
        current,
        start: first.time,
        end: last.time + DAY,
        high,
        low,
        mid: (high + low) / 2.0,
        high_taken: false,
        low_taken: false,
    })
}

/// The previous day, week and month, from daily candles in time order.
///
/// `daily` should reach back at least to the start of the previous month
/// (about 45 candles); with fewer, the levels it cannot build are left out.
/// The newest candle is taken as the current, still-forming day. The running
/// periods are built only to set the taken flags; `last_price` extends them
/// with the price now, which the daily candle may not have caught up with
/// yet; pass `None` to use the candles alone. Nothing returned is current.
pub fn periods(daily: &[Bar], last_price: Option<f64>) -> Vec<PeriodLevel> {
    periods_at(daily, last_price, None)
}

/// [`periods`] with the time now, unix seconds UTC, for the live chart.
///
/// Without it the newest candle is taken as the running day however old it
/// is, so over a weekend (Friday's candle is the newest and it has closed) the
/// previous day came out as Thursday and the previous week as the one before
/// the week just ended. With it, a newest candle that has closed is a finished
/// period, and the running day is the next trading day: Monday after a Friday.
/// The period that day belongs to has no candle yet, so it adds nothing but
/// the live price to the taken flags.
pub fn periods_at(daily: &[Bar], last_price: Option<f64>, now: Option<i64>) -> Vec<PeriodLevel> {
    let mut out = Vec::new();
    let days = trading_days(daily);
    let (Some(last), Some(&last_day)) = (daily.last(), days.last()) else {
        return out;
    };
    // The day that is running now, when the newest candle is already closed.
    let running_day = now.filter(|n| *n >= last.time + DAY).map(|_| {
        let next = last_day + 1;
        match weekday(next) {
            5 => next + 2,
            6 => next + 1,
            _ => next,
        }
    });
    for period in [Period::Day, Period::Week, Period::Month] {
        let groups = group(daily, &days, period);
        let Some((last_key, last_bars)) = groups.last() else {
            continue;
        };
        let last_price = last_price.filter(|p| p.is_finite() && *p > 0.0);
        let finished = running_day.is_some_and(|d| period_key(d, period) != *last_key);
        // The bars of the previous period, and how far the running one has reached.
        let (prev_bars, running): (Option<&Vec<Bar>>, Option<(f64, f64)>) = if finished {
            // No price yet means nothing has been taken.
            (
                Some(last_bars),
                Some(last_price.map_or((f64::NEG_INFINITY, f64::INFINITY), |p| (p, p))),
            )
        } else {
            let range = level(period, true, last_bars).map(|c| match last_price {
                Some(p) => (c.high.max(p), c.low.min(p)),
                None => (c.high, c.low),
            });
            (groups.len().checked_sub(2).map(|i| &groups[i].1), range)
        };
        let (Some(prev_bars), Some((cur_high, cur_low))) = (prev_bars, running) else {
            continue;
        };
        if let Some(mut prev) = level(period, false, prev_bars) {
            prev.high_taken = cur_high > prev.high;
            prev.low_taken = cur_low < prev.low;
            out.push(prev);
        }
    }
    out
}

/// The levels a strategy or chart may use: previous periods only. Every
/// consumer goes through this, so a level marked current (from an older
/// engine's JSON, or built by hand) is never chosen.
pub fn previous_only(levels: &[PeriodLevel]) -> impl Iterator<Item = &PeriodLevel> {
    levels.iter().filter(|l| !l.current)
}

/// Daily candles built from intraday bars on the broker's day: a day starts
/// at the broker's midnight, `server_offset` seconds ahead of UTC. Each
/// candle's `time` is that midnight in UTC, which is what a broker's own D1
/// candle carries, so `periods` reads both the same way. Replays use this
/// where there is no D1 store; the result depends only on the bars given.
pub fn daily_from_bars(bars: &[Bar], server_offset: i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for b in bars {
        let day = (b.time + server_offset).div_euclid(DAY);
        let open = day * DAY - server_offset;
        match out.last_mut() {
            Some(d) if d.time == open => {
                d.high = d.high.max(b.high);
                d.low = d.low.min(b.low);
                d.close = b.close;
                d.volume += b.volume;
            }
            _ => out.push(Bar { time: open, ..*b }),
        }
    }
    out
}

/// Builds broker-day candles one bar at a time, for a replay that walks
/// forward through history. Same result as `daily_from_bars` on the bars
/// seen so far.
#[derive(Debug, Clone, Default)]
pub struct DailyBuilder {
    pub server_offset: i64,
    days: Vec<Bar>,
    /// How many days to keep (0 keeps all).
    pub keep: usize,
}

impl DailyBuilder {
    pub fn new(server_offset: i64, keep: usize) -> Self {
        Self {
            server_offset,
            days: Vec::new(),
            keep,
        }
    }

    pub fn push(&mut self, b: &Bar) {
        let day = (b.time + self.server_offset).div_euclid(DAY);
        let open = day * DAY - self.server_offset;
        match self.days.last_mut() {
            Some(d) if d.time == open => {
                d.high = d.high.max(b.high);
                d.low = d.low.min(b.low);
                d.close = b.close;
                d.volume += b.volume;
            }
            Some(d) if d.time > open => {}
            _ => {
                self.days.push(Bar { time: open, ..*b });
                if self.keep > 0 && self.days.len() > self.keep {
                    self.days.remove(0);
                }
            }
        }
    }

    pub fn days(&self) -> &[Bar] {
        &self.days
    }
}

/// Daily candles that a strategy deciding on the bar opening at `bar_time`
/// may see: the days up to and including the one the bar is in.
pub fn daily_until(daily: &[Bar], bar_time: i64) -> &[Bar] {
    let n = daily.partition_point(|d| d.time <= bar_time);
    &daily[..n]
}

/// The nearest previous-period level strictly between `from` and `to`, at
/// least `min_distance` from `from`, with its label. A level marked current
/// is skipped. A strategy uses it to stop a
/// target short of a level price is likely to react to.
pub fn first_between(
    levels: &[PeriodLevel],
    from: f64,
    to: f64,
    min_distance: f64,
) -> Option<(String, f64)> {
    let (lo, hi) = if from < to { (from, to) } else { (to, from) };
    previous_only(levels)
        .flat_map(|l| l.prices())
        .filter(|(_, p)| *p > lo && *p < hi && (p - from).abs() >= min_distance)
        .min_by(|a, b| (a.1 - from).abs().total_cmp(&(b.1 - from).abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A broker whose day opens 21:00 UTC (17:00 New York in summer).
    fn d(day_index: i64, low: f64, high: f64) -> Bar {
        // 2026-10-01 is day 20727 since the epoch; the candle for that date
        // opens the evening before.
        let open = (20_727 + day_index) * DAY - 3 * 3600;
        Bar {
            time: open,
            open: low,
            high,
            low,
            close: high,
            volume: 1.0,
        }
    }

    #[test]
    fn civil_dates_are_right() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_727), (2026, 10, 1));
        assert_eq!(civil(20_758), (2026, 11, 1));
    }

    #[test]
    fn a_candle_opening_the_evening_before_belongs_to_the_next_date() {
        assert_eq!(trading_day(d(0, 1.0, 2.0).time), 20_727);
        // and a broker on UTC midnight keeps its own date
        assert_eq!(trading_day(20_727 * DAY), 20_727);
    }

    #[test]
    fn previous_day_is_yesterdays_range_and_taken_flags_follow_today() {
        // Thursday 1 Oct, Friday 2 Oct
        let bars = vec![d(0, 4100.0, 4150.0), d(1, 4090.0, 4140.0)];
        let p = periods(&bars, None);
        let pd = p
            .iter()
            .find(|l| l.period == Period::Day && !l.current)
            .unwrap();
        assert_eq!((pd.high, pd.low, pd.mid), (4150.0, 4100.0, 4125.0));
        assert!(!pd.high_taken);
        assert!(pd.low_taken, "today went to 4090, under yesterday's 4100");
        assert!(
            p.iter().all(|l| !l.current),
            "the running day is never a level"
        );
        assert_eq!(pd.label('M'), "PDM");
    }

    #[test]
    fn weeks_start_on_monday_and_skip_the_weekend() {
        // Mon 28 Sep .. Fri 2 Oct, then Mon 5 Oct (indices -3..1, then 4)
        let bars = vec![
            d(-3, 4000.0, 4010.0),
            d(-2, 3990.0, 4020.0),
            d(-1, 4005.0, 4030.0),
            d(0, 4010.0, 4060.0),
            d(1, 4040.0, 4050.0),
            d(4, 4045.0, 4070.0),
        ];
        let p = periods(&bars, None);
        let pw = p
            .iter()
            .find(|l| l.period == Period::Week && !l.current)
            .unwrap();
        assert_eq!((pw.high, pw.low), (4060.0, 3990.0));
        assert!(pw.high_taken, "this week's 4070 is above last week's 4060");
    }

    #[test]
    fn months_split_on_the_trading_date_not_the_utc_open() {
        // 30 Sep (index -1) opens 29 Sep 21:00 UTC; 1 Oct opens 30 Sep 21:00 UTC.
        let bars = vec![
            d(-2, 3900.0, 3950.0),
            d(-1, 3920.0, 3960.0),
            d(0, 3940.0, 3980.0),
        ];
        let p = periods(&bars, None);
        let pm = p
            .iter()
            .find(|l| l.period == Period::Month && !l.current)
            .unwrap();
        assert_eq!(
            (pm.high, pm.low),
            (3960.0, 3900.0),
            "September is 29 and 30 Sep"
        );
        assert!(pm.high_taken, "October so far reached 3980");
    }

    #[test]
    fn the_live_price_extends_the_current_periods() {
        let bars = vec![d(0, 4100.0, 4150.0), d(1, 4120.0, 4140.0)];
        let p = periods(&bars, Some(4160.0));
        let pd = p
            .iter()
            .find(|l| l.period == Period::Day && !l.current)
            .unwrap();
        assert!(pd.high_taken, "4160 now is above yesterday's 4150");
        assert!(
            !periods(&bars, None)
                .iter()
                .find(|l| l.period == Period::Day)
                .unwrap()
                .high_taken
        );
    }

    #[test]
    fn too_little_history_leaves_levels_out_instead_of_inventing_them() {
        assert!(periods(&[], None).is_empty());
        let p = periods(&[d(0, 1.0, 2.0)], None);
        assert!(
            p.is_empty(),
            "one candle has no previous period, and the running one is never returned"
        );
    }

    #[test]
    fn daily_from_bars_cuts_at_the_broker_midnight() {
        // A UTC+3 broker: its day starts 21:00 UTC the evening before.
        let offset = 3 * 3600;
        let base = 20_727 * DAY; // 1 Oct 00:00 UTC
        let h = |hours: i64, low: f64, high: f64| Bar {
            time: base + hours * 3600,
            open: low,
            high,
            low,
            close: high,
            volume: 1.0,
        };
        let bars = vec![
            h(-4, 10.0, 11.0),
            h(-3, 20.0, 21.0),
            h(1, 19.0, 25.0),
            h(20, 18.0, 22.0),
            h(21, 30.0, 31.0),
        ];
        let days = daily_from_bars(&bars, offset);
        assert_eq!(days.len(), 3);
        assert_eq!(days[0].time, base - DAY - 3 * 3600);
        assert_eq!(days[1].time, base - 3 * 3600);
        assert_eq!(
            (days[1].low, days[1].high, days[1].close),
            (18.0, 25.0, 22.0)
        );
        assert_eq!(days[2].time, base + DAY - 3 * 3600);
        // the candle reads as 1 Oct, as a real broker D1 would
        assert_eq!(trading_day(days[1].time), 20_727);
        let mut b = DailyBuilder::new(offset, 0);
        bars.iter().for_each(|x| b.push(x));
        assert_eq!(b.days(), days.as_slice());
        assert_eq!(daily_until(&days, base + 2 * 3600).len(), 2);
    }

    #[test]
    fn first_between_finds_the_nearest_level_short_of_the_target() {
        let bars = vec![d(0, 4100.0, 4150.0), d(1, 4120.0, 4140.0)];
        let p = periods(&bars, None);
        // long from 4121 to a 4160 target: PDM 4125 is only 4 away; with a 5
        // minimum the next is PDH 4150. Today's middle (4130) is not a level.
        let (label, price) = first_between(&p, 4121.0, 4160.0, 5.0).unwrap();
        assert_eq!((label.as_str(), price), ("PDH", 4150.0));
        assert!(first_between(&p, 4151.0, 4160.0, 0.0).is_none());
    }

    #[test]
    fn first_between_never_picks_a_level_marked_current() {
        // An older engine's JSON may still carry the running day; it must be skipped.
        let prev = PeriodLevel {
            period: Period::Day,
            current: false,
            start: 0,
            end: 0,
            high: 4150.0,
            low: 4100.0,
            mid: 4125.0,
            high_taken: false,
            low_taken: false,
        };
        let cur = PeriodLevel {
            period: Period::Day,
            current: true,
            start: 0,
            end: 0,
            high: 4140.0,
            low: 4120.0,
            mid: 4130.0,
            high_taken: false,
            low_taken: false,
        };
        let (label, price) = first_between(&[cur.clone(), prev], 4121.0, 4160.0, 5.0).unwrap();
        assert_eq!((label.as_str(), price), ("PDH", 4150.0));
        assert!(first_between(&[cur.clone()], 4121.0, 4160.0, 0.0).is_none());
        assert_eq!(previous_only(&[cur]).count(), 0);
    }

    fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
        // the inverse of civil(), by search: plenty for a test
        let mut day = (y - 1970) * 365 + (y - 1969) / 4 - 2;
        while civil(day) < (y, m, d) {
            day += 1;
        }
        while civil(day) > (y, m, d) {
            day -= 1;
        }
        assert_eq!(civil(day), (y, m, d));
        day
    }

    /// A gold broker on the New York close: its daily candle opens 21:00 UTC
    /// while the US is on summer time and 22:00 UTC after it ends (Sunday
    /// 1 Nov 2026). No candles on Saturday or Sunday.
    fn gold_day(y: i64, m: u32, d: u32, low: f64, high: f64) -> Bar {
        let day = days_from_civil(y, m, d);
        let summer = (y, m, d) < (2026, 11, 2);
        let open = day * DAY - if summer { 3 * 3600 } else { 2 * 3600 };
        Bar {
            time: open,
            open: low,
            high,
            low,
            close: high,
            volume: 1.0,
        }
    }

    /// Weekday candles from `from` to `to` inclusive. Each has its own range,
    /// so a level shows which days built it: low = 1000 + the day of the
    /// month, high = low + 10, unless `special` gives that date's range.
    fn gold_weekdays(
        from: (i64, u32, u32),
        to: (i64, u32, u32),
        special: &[((i64, u32, u32), f64, f64)],
    ) -> Vec<Bar> {
        let (mut day, end) = (
            days_from_civil(from.0, from.1, from.2),
            days_from_civil(to.0, to.1, to.2),
        );
        let mut out = Vec::new();
        while day <= end {
            let weekday = (day + 3).rem_euclid(7); // 0 is Monday
            if weekday < 5 {
                let (y, m, d) = civil(day);
                let (low, high) = special
                    .iter()
                    .find(|(k, _, _)| *k == (y, m, d))
                    .map(|(_, l, h)| (*l, *h))
                    .unwrap_or((1000.0 + d as f64, 1010.0 + d as f64));
                out.push(gold_day(y, m, d, low, high));
            }
            day += 1;
        }
        out
    }

    fn only(p: &[PeriodLevel], period: Period) -> PeriodLevel {
        let mut of = p.iter().filter(|l| l.period == period);
        let l = of.next().unwrap().clone();
        assert!(
            of.next().is_none(),
            "one level per period: the previous one"
        );
        l
    }

    #[test]
    fn on_a_wednesday_the_previous_week_is_last_monday_to_friday_not_the_last_seven_days() {
        // Wed 11 Nov 2026. Last week is Mon 2 .. Fri 6 Nov (after the DST
        // change). A rolling 7 days would also take Mon 9 and Tue 10, which
        // are huge here, and Fri 30 Oct, which is huger still.
        let bars = gold_weekdays(
            (2026, 10, 1),
            (2026, 11, 11),
            &[
                ((2026, 11, 9), 500.0, 5000.0),
                ((2026, 11, 10), 600.0, 4000.0),
                ((2026, 10, 30), 1.0, 9000.0),
            ],
        );
        let p = periods(&bars, None);
        let pw = only(&p, Period::Week);
        assert_eq!((pw.low, pw.high), (1002.0, 1016.0), "2..6 Nov only");
        assert_eq!(civil(trading_day(pw.start)), (2026, 11, 2));
        assert_eq!(civil(trading_day(pw.end - DAY)), (2026, 11, 6));
        assert!(pw.high_taken && pw.low_taken, "Mon and Tue went beyond it");
        let pd = only(&p, Period::Day);
        assert_eq!(
            (pd.low, pd.high),
            (600.0, 4000.0),
            "Wednesday's previous day is Tuesday"
        );
        assert!(p.iter().all(|l| !l.current));
    }

    #[test]
    fn on_the_third_the_previous_month_is_the_whole_prior_calendar_month() {
        // Tue 3 Nov 2026: October is 1..30 Oct (31 Oct is a Saturday). The
        // last 30 days would wrongly take 2 Nov and miss 1 Oct.
        let bars = gold_weekdays(
            (2026, 9, 1),
            (2026, 11, 3),
            &[
                ((2026, 10, 1), 900.0, 1011.0),
                ((2026, 11, 2), 100.0, 9000.0),
                ((2026, 9, 30), 1.0, 9999.0),
            ],
        );
        let p = periods(&bars, None);
        let pm = only(&p, Period::Month);
        assert_eq!(
            (pm.low, pm.high),
            (900.0, 1040.0),
            "1 Oct low 900, 30 Oct high 1040; not 30 Sep nor 2 Nov"
        );
        assert_eq!(civil(trading_day(pm.start)), (2026, 10, 1));
        assert!(pm.high_taken && pm.low_taken);
        // The candle for Mon 2 Nov opened Sun 1 Nov 22:00 UTC, after the DST
        // change, and still reads as 2 Nov; the 1 Oct candle opened 30 Sep
        // 21:00 UTC and is October's.
        assert_eq!(
            civil(trading_day(gold_day(2026, 11, 2, 0.0, 1.0).time)),
            (2026, 11, 2)
        );
        assert_eq!(
            civil(trading_day(gold_day(2026, 10, 1, 0.0, 1.0).time)),
            (2026, 10, 1)
        );
    }

    #[test]
    fn on_a_monday_the_previous_day_is_friday_across_the_dst_change() {
        // Mon 2 Nov 2026: Friday 30 Oct opened 29 Oct 21:00 UTC (summer
        // time), Monday opened Sun 1 Nov 22:00 UTC (winter time).
        let bars = gold_weekdays(
            (2026, 10, 1),
            (2026, 11, 2),
            &[((2026, 10, 30), 1100.0, 1200.0)],
        );
        let p = periods(&bars, None);
        let pd = only(&p, Period::Day);
        assert_eq!(
            (pd.low, pd.high),
            (1100.0, 1200.0),
            "Friday's session, the weekend skipped"
        );
        let pw = only(&p, Period::Week);
        assert_eq!(
            civil(trading_day(pw.start)),
            (2026, 10, 26),
            "last week began Mon 26 Oct"
        );
        assert_eq!((pw.low, pw.high), (1026.0, 1200.0));
    }

    #[test]
    fn a_crypto_broker_with_weekend_candles_reads_sunday_as_mondays_previous_day() {
        // Bitcoin trades at weekends, so Monday's previous day is Sunday.
        let day = |d: u32, low: f64, high: f64| Bar {
            time: days_from_civil(2026, 11, d) * DAY,
            open: low,
            high,
            low,
            close: high,
            volume: 1.0,
        };
        let bars = vec![
            day(6, 1.0, 2.0),
            day(7, 3.0, 4.0),
            day(8, 5.0, 6.0),
            day(9, 7.0, 8.0),
        ];
        let p = periods(&bars, None);
        let pd = only(&p, Period::Day);
        assert_eq!((pd.low, pd.high), (5.0, 6.0));
        assert_eq!(only(&p, Period::Week).high, 6.0, "Mon 2 .. Sun 8 Nov");
    }

    #[test]
    fn over_the_weekend_the_previous_day_is_friday_not_thursday() {
        // Mon 2 .. Fri 6 Nov on the New York close; asked on Sunday 8 Nov.
        let bars = gold_weekdays((2026, 11, 2), (2026, 11, 6), &[]);
        let sunday_noon = days_from_civil(2026, 11, 8) * DAY + 12 * 3600;
        let p = periods_at(&bars, None, Some(sunday_noon));
        let pd = only(&p, Period::Day);
        assert_eq!(
            (pd.low, pd.high),
            (1006.0, 1016.0),
            "Friday 6th has closed, it is the previous day"
        );
        let pw = only(&p, Period::Week);
        assert_eq!(
            (pw.low, pw.high),
            (1002.0, 1016.0),
            "the week just ended, Mon 2 to Fri 6"
        );
        // Without the clock the newest candle is read as the running day (older engines).
        assert_eq!(only(&periods(&bars, None), Period::Day).low, 1005.0);
        // On Friday itself, mid-session, nothing changes.
        let friday_noon = days_from_civil(2026, 11, 6) * DAY + 12 * 3600;
        assert_eq!(
            only(&periods_at(&bars, None, Some(friday_noon)), Period::Day).low,
            1005.0
        );
    }

    #[test]
    fn on_a_weekend_first_of_the_month_the_previous_month_is_the_month_just_ended() {
        // 1 Nov 2026 is a Sunday: October ended on Friday 30th.
        let bars = gold_weekdays((2026, 9, 28), (2026, 10, 30), &[]);
        let sunday = days_from_civil(2026, 11, 1) * DAY + 12 * 3600;
        let pm = only(&periods_at(&bars, None, Some(sunday)), Period::Month);
        assert_eq!(civil(trading_day(pm.start)).1, 10, "October");
        assert_eq!(pm.low, 1001.0);
        assert_eq!(pm.high, 1040.0, "Fri 30 Oct is the top of the month");
        assert_eq!(
            only(&periods(&bars, None), Period::Month).low,
            1028.0,
            "the old reading: September's last days"
        );
    }

    #[test]
    fn a_sunday_stub_candle_belongs_to_monday_not_to_a_day_or_last_week() {
        // A broker on UTC midnight: Fri 6 Nov, a two-hour Sunday 8 Nov stub with
        // prices far outside the week, then Monday 9th (running).
        let at = |d: u32, low: f64, high: f64| Bar {
            time: days_from_civil(2026, 11, d) * DAY,
            open: low,
            high,
            low,
            close: high,
            volume: 1.0,
        };
        let bars = vec![
            at(2, 100.0, 110.0),
            at(3, 101.0, 111.0),
            at(4, 102.0, 112.0),
            at(5, 103.0, 113.0),
            at(6, 104.0, 114.0),
            at(8, 50.0, 200.0),
            at(9, 105.0, 115.0),
        ];
        let p = periods(&bars, None);
        let pd = only(&p, Period::Day);
        assert_eq!(
            (pd.low, pd.high),
            (104.0, 114.0),
            "Monday's previous day is Friday, not the stub"
        );
        let pw = only(&p, Period::Week);
        assert_eq!(
            (pw.low, pw.high),
            (100.0, 114.0),
            "the stub is not part of the week that ended Friday"
        );
    }

    #[test]
    fn a_crypto_sunday_after_a_saturday_is_still_a_day_of_its_own() {
        let at = |d: u32, low: f64, high: f64| Bar {
            time: days_from_civil(2026, 11, d) * DAY,
            open: low,
            high,
            low,
            close: high,
            volume: 1.0,
        };
        let bars = vec![
            at(6, 1.0, 2.0),
            at(7, 3.0, 4.0),
            at(8, 5.0, 6.0),
            at(9, 7.0, 8.0),
        ];
        assert_eq!(only(&periods(&bars, None), Period::Day).high, 6.0);
    }
}
