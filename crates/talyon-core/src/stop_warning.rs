//! Plain warnings beside an order when its stop may not hold: TradeBench 2's STOP_WARNING.md. They never block, delay
//! or change an order, and never add or move a stop. In words only, because their percentages did not pass.
//! Everything comes from finished candles of the person's own broker. With candles missing or old, nothing is said.

use crate::chart_frame::us_summer_time;
use crate::model::Bar;
use serde::Serialize;

const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;

/// The market as the ticket sees it. Candles are oldest first; the one being drawn may be among them.
#[derive(Debug, Clone, Default)]
pub struct Look<'a> {
    pub symbol: &'a str,
    pub m15: &'a [Bar],
    pub h1: &'a [Bar],
    pub d1: &'a [Bar],
    pub now: i64,
    pub spread: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    /// "stuck", "shuts", "roll" or "tiny": what the person turns off. The apps add "range".
    pub id: &'static str,
    pub text: String,
}

fn new_york(utc: i64) -> i64 {
    utc - if us_summer_time(utc) { 4 } else { 5 } * HOUR
}

/// Brokers' day turns over at 17:00 New York, and spreads on currencies open up around it. TradeBench measured by how
/// much on another price source, so no figure of its is said.
const ROLL: i64 = 17 * HOUR;

fn currency(symbol: &str) -> bool {
    let s: String = symbol
        .to_ascii_uppercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    const MONEY: [&str; 22] = [
        "USD", "EUR", "GBP", "JPY", "AUD", "NZD", "CAD", "CHF", "SEK", "NOK", "DKK", "PLN", "HUF",
        "CZK", "TRY", "ZAR", "MXN", "SGD", "HKD", "CNH", "THB", "ILS",
    ];
    matches!((s.get(..3), s.get(3..6)), (Some(a), Some(b)) if a != b && MONEY.contains(&a) && MONEY.contains(&b))
        && s.len() <= 12
}

/// 17:00 New York of the day whose turn it is, when `now` is between 16:55 and 18:15 there and this is a currency pair.
/// The week shuts at 17:00 on Friday and opens at 17:00 on Sunday.
fn rolling(symbol: &str, now: i64) -> Option<i64> {
    let ny = new_york(now);
    let (second, weekday) = (ny.rem_euclid(DAY), (ny.div_euclid(DAY) + 3).rem_euclid(7));
    let open = match weekday {
        4 => second < ROLL,
        5 => false,
        6 => second >= ROLL,
        _ => true,
    };
    let near = (ROLL - 5 * 60..=ROLL + 75 * 60).contains(&second);
    (currency(symbol) && open && near).then_some(now - second + ROLL)
}

/// "Around 17:00 New York (22:00 for you)". `offset` is the reader's own clock in minutes from UTC, when it is known.
fn roll_time(at: i64, offset: Option<i64>) -> String {
    let own = offset
        .filter(|m| m.abs() <= 14 * 60)
        .map(|m| (at + m * 60).rem_euclid(DAY));
    match own {
        Some(s) if s != ROLL => format!(
            "Around 17:00 New York ({:02}:{:02} for you)",
            s / HOUR,
            s % HOUR / 60
        ),
        _ => "Around 17:00 New York".into(),
    }
}

/// Why a currency's spread may be wide now, for the questions people ask: and when it usually is, at other times.
pub fn roll_words(symbol: &str, now: i64, offset: Option<i64>) -> Option<(bool, String)> {
    if !currency(symbol) {
        return None;
    }
    let ny = new_york(now);
    let at = rolling(symbol, now);
    let time = roll_time(at.unwrap_or(now - ny.rem_euclid(DAY) + ROLL), offset);
    Some((
        at.is_some(),
        format!("{time}, spreads on currencies often jump for about an hour."),
    ))
}

/// The hour around the turn of the broker's day, only while prices are coming in. `quote_age` is in seconds; `spread`
/// is this broker's own now, and `pip` what it is said in.
pub fn roll(
    symbol: &str,
    now: i64,
    quote_age: Option<f64>,
    spread: f64,
    pip: f64,
    stop: Option<f64>,
    offset: Option<i64>,
) -> Option<Warning> {
    quote_age.filter(|a| (0.0..60.0).contains(a))?;
    let time = roll_time(rolling(symbol, now)?, offset);
    let mut text = format!("{time}, spreads on currencies often jump for about an hour.");
    if stop.is_some_and(|s| s > 0.0) {
        text += " A close stop can be hit by the spread alone.";
    }
    let pips = spread / pip;
    if pips.is_finite() && pips > 0.0 {
        text += &format!(" The spread is {pips:.1} pips now.");
    }
    Some(Warning { id: "roll", text })
}

/// `all` with one more in its place: less serious than a market that shuts, more than a stop that is only close.
pub fn with(mut all: Vec<Warning>, one: Option<Warning>) -> Vec<Warning> {
    if let Some(w) = one {
        let at = all.iter().position(|x| x.id == "tiny").unwrap_or(all.len());
        all.insert(at, w);
    }
    all
}

fn finished<'a>(bars: &'a [Bar], secs: i64, now: i64) -> &'a [Bar] {
    &bars[..bars
        .iter()
        .rposition(|b| b.time + secs <= now)
        .map_or(0, |i| i + 1)]
}

fn middle(mut x: Vec<f64>) -> f64 {
    x.sort_by(f64::total_cmp);
    let n = x.len();
    if n == 0 {
        f64::NAN
    } else {
        (x[(n - 1) / 2] + x[n / 2]) / 2.0
    }
}

/// The warnings that apply, the most serious first. `stop` is how far away it is; None when there is none.
pub fn warnings(look: &Look, stop: Option<f64>) -> Vec<Warning> {
    let stop = stop.filter(|s| s.is_finite() && *s > 0.0);
    let (m15, h1, d1) = (
        finished(look.m15, 900, look.now),
        finished(look.h1, HOUR, look.now),
        finished(look.d1, DAY, look.now),
    );
    let mut out = Vec::new();
    let fresh = m15
        .last()
        .is_some_and(|b| look.now - (b.time + 900) < 1_800);
    if !fresh {
        return out;
    }
    let name: String = look
        .symbol
        .split(['.', '+', '_', '#'])
        .next()
        .unwrap_or_default()
        .to_uppercase();
    let all_week =
        crate::price_range::kind(look.symbol) == Some("crypto") || trades_weekends(look.symbol);
    // A normal day: the middle range of the last 20 finished days.
    let day = if d1.len() >= 20 {
        middle(d1[d1.len() - 20..].iter().map(|b| b.high - b.low).collect())
    } else {
        f64::NAN
    };
    let ny = new_york(look.now);
    let (hour, weekday) = (
        ny.rem_euclid(DAY) as f64 / 3_600.0,
        (ny.div_euclid(DAY) + 3).rem_euclid(7),
    );

    let pause = !all_week && (17.0..=18.5).contains(&hour);
    let end = m15[m15.len() - 1].time + 900;
    let last_hour = m15.iter().rev().take(4).filter(|b| b.time >= end - HOUR);
    let (hi, lo) = last_hour.fold((f64::MIN, f64::MAX), |(h, l), b| {
        (h.max(b.high), l.min(b.low))
    });
    let still = !pause && hi - lo < day / 50.0;
    let near_limit = us_index(&name) && !(9.5..17.0).contains(&hour) && {
        let settled = (ny - if hour >= 17.0 { 0 } else { DAY }).div_euclid(DAY) * DAY + 16 * HOUR;
        m15.iter()
            .rev()
            .find(|b| new_york(b.time + 900) <= settled)
            .is_some_and(|b| (m15[m15.len() - 1].close / b.close - 1.0).abs() >= 0.044)
    };
    if still || near_limit {
        let what = if near_limit {
            "is close to the exchange's night limit"
        } else {
            "has hardly moved for an hour"
        };
        let then = if stop.is_some() {
            "If it jumps, your stop fills at the new price."
        } else {
            "It can jump, and you have no stop."
        };
        out.push(Warning {
            id: "stuck",
            text: format!("{name} {what}. {then}"),
        });
    }

    if !all_week && shuts_soon(h1, d1, look.now, hour, weekday, stop) {
        let text = match stop {
            Some(_) => format!(
                "{name} shuts soon. It has opened again further away than your stop before."
            ),
            None => {
                format!("{name} shuts soon and you have no stop, so the loss has no set limit.")
            }
        };
        out.push(Warning { id: "shuts", text });
    }

    if stop.is_some_and(|s| s < day / 20.0 || (look.spread > 0.0 && s < 3.0 * look.spread)) {
        out.push(Warning {
            id: "tiny",
            text: "Your stop is very close. Normal movement or the spread will probably hit it."
                .into(),
        });
    }
    out
}

/// It shuts for two hours or more within four hours, and one of its last 52 such breaks opened again further away
/// than the stop. No app holds a broker's hours, so they are learned from the candles.
fn shuts_soon(
    h1: &[Bar],
    d1: &[Bar],
    now: i64,
    hour: f64,
    weekday: i64,
    stop: Option<f64>,
) -> bool {
    struct Break {
        began: i64,
        jump: f64,
    }
    let found = |bars: &[Bar], secs: i64, least: i64| -> Vec<Break> {
        bars.windows(2)
            .filter(|w| w[1].time - w[0].time - secs >= least)
            .map(|w| Break {
                began: w[0].time + secs,
                jump: (w[1].open - w[0].close).abs(),
            })
            .collect()
    };
    let breaks = found(h1, HOUR, 2 * HOUR);
    let Some(last) = breaks.last() else {
        return false;
    };
    let apart: Vec<f64> = breaks
        .windows(2)
        .map(|w| (w[1].began - w[0].began) as f64)
        .collect();
    // Currencies shut only for the weekend; many indexes shut every night.
    let weekend_only = apart.is_empty() || middle(apart) > 4.0 * DAY as f64;
    let today = if weekend_only {
        weekday == 4
    } else {
        weekday < 5 && now - last.began < 4 * DAY
    };
    let shuts = new_york(last.began).rem_euclid(DAY) as f64 / 3_600.0;
    // Midnight is the end of this day, not its start.
    let away = if shuts == 0.0 { 24.0 } else { shuts } - hour;
    if !today || !(0.0..=4.0).contains(&away) {
        return false;
    }
    let Some(stop) = stop else { return true };
    let mut jumps: Vec<f64> = Vec::new();
    if weekend_only {
        // A year of weekends is more hourly candles than an app keeps; the daily ones show the same gaps.
        jumps.extend(
            found(d1, DAY, DAY / 2)
                .iter()
                .filter(|b| b.began <= h1[0].time)
                .map(|b| b.jump),
        );
    }
    jumps.extend(breaks.iter().map(|b| b.jump));
    jumps.iter().rev().take(52).any(|j| *j > stop)
}

fn trades_weekends(symbol: &str) -> bool {
    let s = symbol.to_ascii_uppercase();
    ["BTC", "ETH", "LTC", "XRP", "SOL"]
        .iter()
        .any(|c| s.starts_with(c))
}

/// Only these have the exchange's 5% limit outside New York's day.
fn us_index(name: &str) -> bool {
    [
        "NAS100", "US100", "USTEC", "NDX100", "SPX500", "SP500", "US500",
    ]
    .iter()
    .any(|i| name.starts_with(i))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wednesday 10 June 2026, 14:00 UTC: 10:00 in New York.
    const WED: i64 = 1_781_100_000;

    fn bar(time: i64, open: f64, close: f64, half: f64) -> Bar {
        Bar {
            time,
            open,
            high: open.max(close) + half,
            low: open.min(close) - half,
            close,
            volume: 10.0,
        }
    }
    /// Candles back from `now`, only while the market is open in New York, with a jump of `gap` over each break.
    fn series(
        now: i64,
        secs: i64,
        n: usize,
        half: f64,
        gap: f64,
        open: impl Fn(i64, i64) -> bool,
    ) -> Vec<Bar> {
        let mut t = now.div_euclid(secs) * secs - secs;
        let mut out = Vec::new();
        let mut at = 100.0;
        while out.len() < n {
            let ny = new_york(t);
            if open((ny.div_euclid(DAY) + 3).rem_euclid(7), ny.rem_euclid(DAY)) {
                if out.last().is_some_and(|b: &Bar| b.time - t > secs) {
                    at -= gap;
                }
                out.push(bar(t, at, at, half));
            }
            t -= secs;
        }
        out.reverse();
        out
    }
    fn currency(day: i64, s: i64) -> bool {
        day < 4 || (day == 4 && s < 17 * HOUR) || (day == 6 && s >= 17 * HOUR)
    }
    /// 03:00 to 16:00 New York, as GER40 at many brokers.
    fn daytime(day: i64, s: i64) -> bool {
        day < 5 && (3 * HOUR..16 * HOUR).contains(&s)
    }
    fn days(now: i64) -> Vec<Bar> {
        (1..=25)
            .rev()
            .map(|i| bar(now.div_euclid(DAY) * DAY - i * DAY, 100.0, 100.0, 5.0))
            .collect()
    }
    fn ids(l: &Look, stop: Option<f64>) -> Vec<&'static str> {
        warnings(l, stop).iter().map(|w| w.id).collect()
    }

    #[test]
    fn a_market_that_shuts_every_night_warns_in_its_last_hours_when_it_has_jumped_past_such_a_stop()
    {
        let at = |h: i64| WED + (h - 10) * HOUR;
        for (h, stop, want) in [(13, 1.0, true), (13, 3.0, false), (10, 1.0, false)] {
            let (m, one) = (
                series(at(h), 900, 200, 0.5, 2.0, daytime),
                series(at(h), HOUR, 400, 1.0, 2.0, daytime),
            );
            let d = days(at(h));
            let l = Look {
                symbol: "GER40.r",
                m15: &m,
                h1: &one,
                d1: &d,
                now: at(h),
                spread: 0.1,
            };
            assert_eq!(
                ids(&l, Some(stop)).contains(&"shuts"),
                want,
                "{h}:00, stop {stop}"
            );
            assert_eq!(ids(&l, None).contains(&"shuts"), h == 13);
        }
    }

    #[test]
    fn a_currency_only_shuts_on_friday_and_bitcoin_never_does() {
        for (now, want) in [(WED + 4 * HOUR, false), (WED + 2 * DAY + 4 * HOUR, true)] {
            let (m, one, d) = (
                series(now, 900, 200, 0.5, 2.0, currency),
                series(now, HOUR, 400, 1.0, 2.0, currency),
                days(now),
            );
            let l = Look {
                symbol: "EURUSD",
                m15: &m,
                h1: &one,
                d1: &d,
                now,
                spread: 0.1,
            };
            assert_eq!(ids(&l, Some(1.0)).contains(&"shuts"), want);
            assert_eq!(warnings(&l, Some(1.0)).iter().any(|w| w.text == "EURUSD shuts soon. It has opened again further away than your stop before."), want);
            assert!(
                !ids(
                    &Look {
                        symbol: "BTCUSD",
                        ..l
                    },
                    Some(1.0)
                )
                .contains(&"shuts")
            );
        }
    }

    #[test]
    fn a_market_that_stopped_moving_or_is_at_its_limit_comes_first() {
        let (mut m, one, d) = (
            series(WED, 900, 200, 0.5, 0.0, currency),
            series(WED, HOUR, 400, 1.0, 0.0, currency),
            days(WED),
        );
        let look = |m: &[Bar], symbol: &'static str, now| {
            warnings(
                &Look {
                    symbol,
                    m15: m,
                    h1: &one,
                    d1: &d,
                    now,
                    spread: 0.1,
                },
                Some(0.2),
            )
        };
        assert_eq!(
            look(&m, "NAS100", WED)
                .iter()
                .map(|w| w.id)
                .collect::<Vec<_>>(),
            ["tiny"]
        );
        for b in m.iter_mut().rev().take(4) {
            (b.high, b.low) = (100.0, 100.0);
        }
        let said = look(&m, "NAS100", WED);
        assert_eq!(
            said.iter().map(|w| w.id).collect::<Vec<_>>(),
            ["stuck", "tiny"]
        );
        assert_eq!(
            said[0].text,
            "NAS100 has hardly moved for an hour. If it jumps, your stop fills at the new price."
        );
        // 04:00 in New York, 5% under yesterday's 16:00 price: only a US index has that limit.
        let early = WED - 6 * HOUR;
        let mut m = series(early, 900, 200, 0.5, 0.0, currency);
        for b in m.iter_mut().rev().take(6) {
            *b = bar(b.time, 95.0, 95.0, 0.5);
        }
        assert!(
            look(&m, "US500.cash", early)[0]
                .text
                .starts_with("US500 is close to the exchange's night limit.")
        );
        assert!(look(&m, "XAUUSD", early).iter().all(|w| w.id != "stuck"));
    }

    #[test]
    fn old_or_missing_candles_say_nothing_and_no_text_has_a_count() {
        let (m, one, d) = (
            series(WED, 900, 200, 0.5, 2.0, currency),
            series(WED, HOUR, 400, 1.0, 2.0, currency),
            days(WED),
        );
        assert!(
            warnings(
                &Look {
                    symbol: "EURUSD",
                    m15: &m,
                    h1: &one,
                    d1: &d,
                    now: WED + 2 * HOUR,
                    spread: 0.1
                },
                Some(0.1)
            )
            .is_empty()
        );
        assert!(
            warnings(
                &Look {
                    symbol: "EURUSD",
                    now: WED,
                    ..Look::default()
                },
                Some(0.1)
            )
            .is_empty()
        );
        let friday = WED + 2 * DAY + 4 * HOUR;
        let (m, one, d) = (
            series(friday, 900, 200, 0.0, 2.0, currency),
            series(friday, HOUR, 400, 1.0, 2.0, currency),
            days(friday),
        );
        for stop in [Some(0.1), None] {
            let all = warnings(
                &Look {
                    symbol: "EURUSD",
                    m15: &m,
                    h1: &one,
                    d1: &d,
                    now: friday,
                    spread: 0.1,
                },
                stop,
            );
            assert_eq!(
                all.iter().map(|w| w.id).collect::<Vec<_>>(),
                if stop.is_some() {
                    vec!["stuck", "shuts", "tiny"]
                } else {
                    vec!["stuck", "shuts"]
                }
            );
            assert!(
                all.iter().all(|w| w.text.len() <= 100
                    && !w.text.contains(|c: char| c.is_ascii_digit() || c == '%')),
                "{all:?}"
            );
        }
    }

    /// Seconds in UTC of a date and time, by days since 1970.
    fn utc(day: i64, hour: i64, minute: i64) -> i64 {
        day * DAY + hour * HOUR + minute * 60
    }
    const TUE_10_MAR: i64 = 20_522; // 2026: New York is on summer time, London is not yet.
    const TUE_31_MAR: i64 = 20_543; // Both are.
    const TUE_27_OCT: i64 = 20_753; // London has gone back, New York has not.
    const TUE_3_NOV: i64 = 20_760; // Neither is.
    fn said(symbol: &str, now: i64, offset: Option<i64>) -> Option<String> {
        roll(symbol, now, Some(1.0), 0.00032, 0.0001, Some(0.001), offset).map(|w| w.text)
    }

    #[test]
    fn the_roll_follows_new_yorks_clock_through_both_changes() {
        // Five o'clock in New York is 21:00 UTC on its summer time and 22:00 after. London is four hours ahead for a while.
        for (day, hour, london, for_you) in [
            (TUE_10_MAR, 21, 0, "21:00"),
            (TUE_31_MAR, 21, 60, "22:00"),
            (TUE_27_OCT, 21, 0, "21:00"),
            (TUE_3_NOV, 22, 0, "22:00"),
        ] {
            assert_eq!(
                said("EURUSD.r", utc(day, hour, 4), Some(london)).unwrap(),
                format!(
                    "Around 17:00 New York ({for_you} for you), spreads on currencies often jump for about an hour. A close stop can be hit by the spread alone. The spread is 3.2 pips now."
                )
            );
            for (h, m, on) in [
                (hour - 1, 54, false),
                (hour - 1, 55, true),
                (hour + 1, 15, true),
                (hour + 1, 16, false),
                (hour - 12, 0, false),
            ] {
                assert_eq!(
                    said("GBPJPY", utc(day, h, m), None).is_some(),
                    on,
                    "{day} {h}:{m:02}"
                );
            }
        }
        // The other hour is not it: 22:04 in March, 21:04 in November.
        assert!(
            said("EURUSD", utc(TUE_31_MAR, 22, 16), None).is_none()
                && said("EURUSD", utc(TUE_3_NOV, 21, 4), None).is_none()
        );
    }

    #[test]
    fn only_currencies_while_open_and_with_prices_coming_in() {
        let at = utc(TUE_31_MAR, 21, 4);
        for other in [
            "XAUUSD", "XAGUSD", "NAS100", "US30", "SPX500", "BTCUSD", "USOIL", "GER40", "",
        ] {
            assert!(said(other, at, None).is_none(), "{other}");
        }
        assert!(
            ["EURUSD+", "usdjpy.pro", "USDMXN", "EURSEK"]
                .iter()
                .all(|s| said(s, at, None).is_some())
        );
        // Friday's last five minutes and Sunday's open are in; Friday night and Saturday are not.
        for (day, h, m, on) in [
            (3, 20, 56, true),
            (3, 21, 4, false),
            (4, 21, 4, false),
            (5, 20, 56, false),
            (5, 21, 4, true),
        ] {
            assert_eq!(
                said("EURUSD", utc(TUE_31_MAR + day, h, m), None).is_some(),
                on,
                "{day} {h}:{m:02}"
            );
        }
        for age in [None, Some(60.0), Some(3_600.0), Some(f64::NAN)] {
            assert!(roll("EURUSD", at, age, 0.0001, 0.0001, None, None).is_none());
        }
        // No stop, no spread to say, and a reader in New York.
        assert_eq!(
            roll("EURUSD", at, Some(1.0), 0.0, 0.0001, None, Some(-240))
                .unwrap()
                .text,
            "Around 17:00 New York, spreads on currencies often jump for about an hour."
        );
    }

    #[test]
    fn it_takes_its_place_among_the_others() {
        let w = |id: &'static str| Warning {
            id,
            text: String::new(),
        };
        let order = |all: Vec<Warning>| {
            with(all, Some(w("roll")))
                .iter()
                .map(|w| w.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            order(vec![w("stuck"), w("shuts"), w("tiny")]),
            ["stuck", "shuts", "roll", "tiny"]
        );
        assert_eq!(order(vec![]), ["roll"]);
    }
}
