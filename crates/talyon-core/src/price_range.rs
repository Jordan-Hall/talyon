//! Where price is likely to end up after the next hours the market is open: the frozen range calculator
//! ([`talyon_ai::risk_bands`]) behind the checks every app needs. It says nothing about direction. TradeBench 2 found
//! that its ranges hold as often as they say; it is hardly better than a fair simple method, and nothing may claim so.
//!
//! The bands are about where price ENDS. On the way it touches an edge about twice as often as it ends beyond it, so
//! the edge is no place for a stop. In a shock, near a holiday or over an unexpected close it can be badly wrong.
//!
//! `price_range_switch.json` turns it on for every app at once.

use crate::chart_frame::{civil_from_days, days_from_civil, us_summer_time};
use crate::model::Bar;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use talyon_ai::{
    AiBar,
    risk_bands::{BARS, RiskBandModel},
};

/// The hours it answers for, with the candles each is worked out from.
pub const HOURS: [(i64, &str); 3] = [(1, "M15"), (4, "M15"), (24, "H1")];
const DAY: i64 = 86_400;
/// A price older than this is not "now".
const FRESH: f64 = 300.0;
pub const NOT_HERE: &str = "There is no range for this market here.";
const OVERTAKEN: &str = "Price has just moved further than the range allowed for, so it is out of date. It is worked out again as the next candle ends.";
pub const ABOUT: &str = "This is where price is likely to end up after the next 1, 4 and 24 hours the market is open, worked out from its last candles. It says nothing about up or down. Price can go further on the way: it often reaches the edge of the range and comes back, so the edge is not a safe place for a stop. On the first day of a shock it can go much further. It cannot know that your broker will shut early or without notice, and then it can be badly wrong.";

/// Whether the range has passed its independent check and may be shown.
pub fn on() -> bool {
    #[derive(Deserialize)]
    struct Switch {
        on: bool,
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        serde_json::from_str::<Switch>(include_str!("price_range_switch.json")).is_ok_and(|s| s.on)
    })
}

fn model() -> Option<&'static RiskBandModel> {
    static MODEL: OnceLock<Option<RiskBandModel>> = OnceLock::new();
    MODEL
        .get_or_init(|| {
            RiskBandModel::from_json(include_str!("../../talyon-ai/src/risk_bands_v1.json")).ok()
        })
        .as_ref()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceRange {
    pub symbol: String,
    /// The candles it came from.
    pub timeframe: String,
    /// Hours the market is open, not hours on the clock.
    pub hours: i64,
    /// The last close, and when it was.
    pub price: f64,
    pub at: i64,
    /// Price is likely to end within this of the last close: half the time, 8 times in 10, 19 times in 20.
    pub half_50: f64,
    pub half_80: f64,
    pub half_95: f64,
    /// The market shuts during these hours.
    pub crosses_close: bool,
}

/// The kinds of market it was tested on. None for any other: oil, shares and coins it never saw.
pub fn kind(symbol: &str) -> Option<&'static str> {
    let s: String = symbol
        .to_ascii_uppercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    const MONEY: [&str; 8] = ["USD", "EUR", "GBP", "JPY", "AUD", "NZD", "CAD", "CHF"];
    let money = |a: usize| s.get(a..a + 3).is_some_and(|c| MONEY.contains(&c));
    let ending = |n: usize| s.len() <= n + 6;
    if money(0) && money(3) && s[..3] != s[3..6] && ending(6) {
        return Some("fx");
    }
    if (s.starts_with("XAU") || s.starts_with("XAG")) && money(3) && ending(6)
        || s == "GOLD"
        || s == "SILVER"
    {
        return Some("metal");
    }
    if (s.starts_with("BTC") || s.starts_with("ETH")) && s.get(3..6) == Some("USD") && ending(6) {
        return Some("crypto");
    }
    const INDEX: [&str; 18] = [
        "NAS100", "US100", "USTEC", "NDX100", "SPX500", "SP500", "US500", "GER40", "DE40", "DAX40",
        "GER30", "US30", "DJ30", "WS30", "UK100", "FTSE100", "FRA40", "EU50",
    ];
    INDEX
        .iter()
        .any(|i| s.starts_with(i) && ending(i.len()))
        .then_some("index")
}

/// The usual broker clock, New York plus seven hours: its day ends as New York closes.
fn broker_time(utc: i64) -> i64 {
    utc + if us_summer_time(utc) { 10_800 } else { 7_200 }
}

/// Easter Sunday, in days since 1970.
fn easter(y: i64) -> i64 {
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let n = h + l - 7 * m + 114;
    days_from_civil(y, n / 31, n % 31 + 1)
}

/// A day this kind of market shuts, shuts early or hardly trades. No broker's own list is known here.
fn holiday(class: &str, day: i64) -> bool {
    let (y, m, d) = civil_from_days(day);
    let weekday = (day + 3).rem_euclid(7);
    let monday = |nth: i64| weekday == 0 && (d - 1) / 7 + 1 == nth;
    if class == "crypto" {
        return false;
    }
    if matches!((m, d), (12, 24..=26) | (12, 31) | (1, 1)) || day == easter(y) - 2 {
        return true;
    }
    // Gold and the indexes also keep New York's holidays, and Europe's indexes Easter Monday and May Day.
    class != "fx"
        && (matches!((m, d), (6, 19) | (7, 3..=4) | (5, 1))
            || day == easter(y) + 1
            || (m == 1 || m == 2) && monday(3)
            || m == 5 && weekday == 0 && d >= 25
            || m == 9 && monday(1)
            || m == 11
                && (22..=29).contains(&d)
                && (weekday == 3 && d <= 28 || weekday == 4 && d >= 23))
}

/// The range over the next `hours` open hours, from candles oldest first: M15 for 1 and 4 hours, H1 for 24. The one
/// still being drawn may be among them. `price_age` is how long ago the last price came, in seconds. An error is a
/// plain reason, fit to be shown. `price_now` is the live price, when it is known.
pub fn range(
    symbol: &str,
    timeframe: &str,
    hours: i64,
    bars: &[Bar],
    now: i64,
    price_age: Option<f64>,
    price_now: Option<f64>,
) -> Result<PriceRange, String> {
    let class = kind(symbol).ok_or("There is only a range for currencies, gold, silver, the main share indexes, Bitcoin and Ether.")?;
    if !HOURS.contains(&(hours, timeframe)) {
        return Err("The range is worked out from 15-minute candles for 1 and 4 hours, and hourly ones for 24.".into());
    }
    let secs = if timeframe == "H1" { 3_600 } else { 900 };
    let done = &bars[..bars
        .iter()
        .rposition(|b| b.time + secs <= now)
        .map_or(0, |i| i + 1)];
    if done.len() < BARS {
        return Err(format!(
            "The range needs {BARS} finished candles and there are {}.",
            done.len()
        ));
    }
    let done = &done[done.len() - BARS..];
    let end = done[BARS - 1].time + secs;
    if now - end >= secs + FRESH as i64 || price_age.is_some_and(|a| !(0.0..=FRESH).contains(&a)) {
        return Err(
            "The market is closed or its prices have stopped, so there is no range now.".into(),
        );
    }
    // Hourly candles that start on the half hour are not what it was made from.
    if done.iter().any(|b| b.time.rem_euclid(secs) != 0) {
        return Err(
            "These candles do not start on the hour, so there is no range from them.".into(),
        );
    }
    let weekend = |b: &&Bar| (broker_time(b.time).div_euclid(DAY) + 3).rem_euclid(7) >= 5;
    if class != "crypto" && done.iter().filter(weekend).count() > 2 {
        return Err("These candles go on through weekends, when this market is shut, so there is no range from them.".into());
    }
    if done[BARS - 48..]
        .windows(2)
        .any(|w| w[1].time - w[0].time > 4 * DAY)
    {
        return Err("There is a hole in the last candles, so there is no range now.".into());
    }
    let today = broker_time(now).div_euclid(DAY);
    if holiday(class, today) || holiday(class, today + 1) {
        return Err("A public holiday is near. Markets shut early or hardly trade then, and the range is often badly wrong, so there is none.".into());
    }
    let r = worked_out(symbol, class, timeframe, secs, hours, done)
        .ok_or("Some of these candles make no sense, so there is no range now.")?;
    // A sudden move leaves the last finished candle behind: a range around a price already left would mislead.
    if price_now.is_some_and(|p| p.is_finite() && p > 0.0 && (p - r.price).abs() > r.half_50) {
        return Err(OVERTAKEN.into());
    }
    if hours < 24 && r.crosses_close {
        return Err(format!(
            "This market shuts within {}, so there is no range for that time.",
            hours_words(hours)
        ));
    }
    Ok(r)
}

fn worked_out(
    symbol: &str,
    class: &str,
    timeframe: &str,
    secs: i64,
    hours: i64,
    done: &[Bar],
) -> Option<PriceRange> {
    // Tick volume hardly matters, but some of it missing would look like a change: then none of it is used.
    let whole = done.iter().all(|b| b.volume.is_finite() && b.volume > 0.0);
    let ai: Vec<AiBar> = done
        .iter()
        .map(|b| AiBar {
            time: b.time,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
            volume: if whole { b.volume } else { 1.0 },
        })
        .collect();
    let b = model()?.bands(class, secs, hours, &ai)?;
    let last = done.last()?;
    Some(PriceRange {
        symbol: symbol.to_uppercase(),
        timeframe: timeframe.into(),
        hours,
        price: last.close,
        at: last.time + secs,
        half_50: b.half_50,
        half_80: b.half_80,
        half_95: b.half_95,
        crosses_close: b.crosses_close,
    })
}

/// Takes out a longer range that is narrower than a shorter one: its hourly candles have not caught up with a sudden
/// move that the 15-minute ones have seen.
pub fn in_step(ranges: Vec<PriceRange>) -> (Vec<PriceRange>, Vec<(i64, String)>) {
    let (mut kept, mut out): (Vec<PriceRange>, Vec<(i64, String)>) = (Vec::new(), Vec::new());
    let mut ranges = ranges;
    ranges.sort_by_key(|r| r.hours);
    for r in ranges {
        if kept.last().is_some_and(|k| r.half_50 < k.half_50) {
            out.push((r.hours, OVERTAKEN.into()));
        } else {
            kept.push(r);
        }
    }
    (kept, out)
}

/// "1 hour", "4 hours", "24 hours".
pub fn hours_words(hours: i64) -> String {
    format!("{hours} hour{}", if hours == 1 { "" } else { "s" })
}

/// The only thing that may be said about a stop: the band is about where price ends, not what it touches.
pub fn stop_note(r: &PriceRange, stop_distance: f64) -> Option<String> {
    (stop_distance > 0.0 && stop_distance < r.half_50).then(|| {
        format!("Your stop is closer than where price usually ends up after {}. It can swing further on the way.", hours_words(r.hours))
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Case {
        symbol: String,
        timeframe: String,
        class: String,
        now: i64,
        want: Vec<(i64, f64, f64, f64, bool)>,
        bars: Vec<(i64, f64, f64, f64, f64, f64)>,
    }
    #[derive(Deserialize)]
    struct Cases {
        cases: Vec<Case>,
    }

    fn cases() -> Vec<Case> {
        serde_json::from_str::<Cases>(include_str!("../../../fixtures/price_range_cases.json"))
            .unwrap()
            .cases
    }
    fn bars(c: &Case) -> Vec<Bar> {
        c.bars
            .iter()
            .map(|&(time, open, high, low, close, volume)| Bar {
                time,
                open,
                high,
                low,
                close,
                volume,
            })
            .collect()
    }

    /// A gold range made up for the tests of what is said about one.
    pub(crate) fn sample(hours: i64) -> PriceRange {
        let half = 10.0 * (hours as f64).sqrt();
        PriceRange {
            symbol: "XAUUSD".into(),
            timeframe: "M15".into(),
            hours,
            price: 4_079.0,
            at: 0,
            half_50: half,
            half_80: half * 2.0,
            half_95: half * 3.4,
            crosses_close: false,
        }
    }

    #[test]
    fn it_gives_the_trainers_numbers() {
        let mut n = 0;
        for c in cases() {
            assert_eq!(kind(&c.symbol), Some(c.class.as_str()));
            for &(hours, a, b, d, crosses) in &c.want {
                let secs = match c.timeframe.as_str() {
                    "M15" => 900,
                    "H1" => 3_600,
                    "H4" => 14_400,
                    _ => DAY,
                };
                let r =
                    worked_out(&c.symbol, &c.class, &c.timeframe, secs, hours, &bars(&c)).unwrap();
                // The same through the door the apps use, for the candles and hours they use.
                match range(
                    &c.symbol,
                    &c.timeframe,
                    hours,
                    &bars(&c),
                    c.now,
                    Some(1.0),
                    None,
                ) {
                    Ok(same) => assert_eq!(same, r),
                    Err(why) => assert!(
                        !HOURS.contains(&(hours, c.timeframe.as_str())) || (hours < 24 && crosses),
                        "{} {why}",
                        c.symbol
                    ),
                }
                for (got, want) in [(r.half_50, a), (r.half_80, b), (r.half_95, d)] {
                    assert!(
                        (got / want - 1.0).abs() < 1e-6,
                        "{} {} {hours}h: {got} for {want}",
                        c.symbol,
                        c.timeframe
                    );
                }
                assert_eq!(r.crosses_close, crosses);
                n += 1;
            }
        }
        assert_eq!(n, 56);
    }

    #[test]
    fn it_refuses_plainly_what_it_was_not_tested_on() {
        let all = cases();
        let c = all
            .iter()
            .find(|c| c.symbol == "XAUUSD" && c.timeframe == "H1")
            .unwrap();
        let b = bars(c);
        let why = |symbol: &str, tf: &str, hours, bars: &[Bar], now, age| {
            range(symbol, tf, hours, bars, now, age, None).unwrap_err()
        };
        assert!(why("USOIL", "H1", 24, &b, c.now, None).contains("only a range for"));
        for (tf, h) in [
            ("M5", 1),
            ("H4", 4),
            ("D1", 24),
            ("H1", 4),
            ("M15", 24),
            ("H1", 2),
        ] {
            assert!(
                why("XAUUSD", tf, h, &b, c.now, None)
                    .contains("15-minute candles for 1 and 4 hours"),
                "{tf} {h}"
            );
        }
        assert!(
            why("XAUUSD", "H1", 24, &b[1..], c.now, None)
                .contains("needs 300 finished candles and there are 299")
        );
        // The candle still being drawn is not one of the 300.
        assert!(why("XAUUSD", "H1", 24, &b, c.now - 1, None).contains("there are 299"));
        let mut forming = b.clone();
        forming.push(Bar {
            time: c.now,
            ..b[299]
        });
        assert_eq!(
            range("XAUUSD", "H1", 24, &forming, c.now + 60, None, None),
            range("XAUUSD", "H1", 24, &b, c.now, None, None)
        );
        assert!(why("XAUUSD", "H1", 24, &b, c.now + 3_900, None).contains("prices have stopped"));
        assert!(why("XAUUSD", "H1", 24, &b, c.now, Some(301.0)).contains("prices have stopped"));
        let half: Vec<Bar> = b
            .iter()
            .map(|x| Bar {
                time: x.time + 1_800,
                ..*x
            })
            .collect();
        assert!(
            why("XAUUSD", "H1", 24, &half, c.now + 1_800, None)
                .contains("do not start on the hour")
        );
        // Gold from a token that trades all week.
        let all_week: Vec<Bar> = b
            .iter()
            .enumerate()
            .map(|(i, x)| Bar {
                time: c.now - 3_600 * (300 - i as i64),
                ..*x
            })
            .collect();
        assert!(why("XAUUSD", "H1", 24, &all_week, c.now, None).contains("through weekends"));
        let mut broken = b.clone();
        broken[7].low = 0.0;
        assert!(why("XAUUSD", "H1", 24, &broken, c.now, None).contains("make no sense"));
    }

    #[test]
    fn missing_volume_is_missing_for_every_candle() {
        let c = cases()
            .into_iter()
            .find(|c| c.symbol == "EURUSD" && c.timeframe == "H1")
            .unwrap();
        let at = |v: &dyn Fn(usize) -> f64| {
            let b: Vec<Bar> = bars(&c)
                .iter()
                .enumerate()
                .map(|(i, x)| Bar { volume: v(i), ..*x })
                .collect();
            range("EURUSD", "H1", 24, &b, c.now, None, None).unwrap()
        };
        let none = at(&|_| 0.0);
        assert_eq!(at(&|i| if i == 5 { 0.0 } else { 900.0 }), none);
        assert_eq!(at(&|_| f64::NAN), none);
        assert_eq!(at(&|_| 7.0), none);
    }

    #[test]
    fn near_a_close_or_a_holiday_there_is_none_and_it_says_why() {
        let day = |y, m, d| days_from_civil(y, m, d);
        for (class, y, m, d) in [
            ("fx", 2026, 12, 25),
            ("fx", 2027, 1, 1),
            ("fx", 2026, 4, 3),
            ("index", 2026, 11, 26),
            ("index", 2026, 11, 27),
            ("metal", 2026, 7, 3),
            ("index", 2026, 5, 25),
            ("index", 2026, 9, 7),
            ("index", 2026, 1, 19),
            ("index", 2026, 4, 6),
        ] {
            assert!(holiday(class, day(y, m, d)), "{class} {y}-{m}-{d}");
        }
        for (class, y, m, d) in [
            ("fx", 2026, 11, 26),
            ("crypto", 2026, 12, 25),
            ("index", 2026, 11, 20),
            ("index", 2026, 3, 16),
            ("fx", 2026, 12, 28),
            ("index", 2026, 9, 14),
        ] {
            assert!(!holiday(class, day(y, m, d)), "{class} {y}-{m}-{d}");
        }
        // The same candles, a week later each time for a year.
        let c = cases()
            .into_iter()
            .find(|c| c.symbol == "EURUSD" && c.timeframe == "H1")
            .unwrap();
        let seen: Vec<bool> = (0..53)
            .map(|week| {
                let on = week * 7 * DAY;
                let moved: Vec<Bar> = bars(&c)
                    .iter()
                    .map(|b| Bar {
                        time: b.time + on,
                        ..*b
                    })
                    .collect();
                let day = broker_time(c.now + on).div_euclid(DAY);
                let near = holiday("fx", day) || holiday("fx", day + 1);
                let said = range("EURUSD", "H1", 24, &moved, c.now + on, None, None);
                assert_eq!(
                    said.is_err_and(|e| e.contains("public holiday is near")),
                    near,
                    "week {week}"
                );
                near
            })
            .collect();
        assert!(seen.iter().any(|n| *n) && seen.iter().filter(|n| **n).count() < 5);
    }

    #[test]
    fn a_market_about_to_shut_has_no_one_or_four_hour_range() {
        // Fifteen-minute euro candles to 22:00 on a Friday, broker's clock: two hours before the weekend.
        let friday = days_from_civil(2026, 6, 12) * DAY + 19 * 3_600;
        let mut t = friday;
        let mut b = Vec::new();
        while b.len() < 300 {
            t -= 900;
            if (broker_time(t).div_euclid(DAY) + 3).rem_euclid(7) < 5 {
                let up = if b.len() % 3 == 0 { 0.0004 } else { -0.0002 };
                b.push(Bar {
                    time: t,
                    open: 1.1,
                    high: 1.1012,
                    low: 1.0989,
                    close: 1.1 + up,
                    volume: 5.0,
                });
            }
        }
        b.reverse();
        assert_eq!(
            range("EURUSD", "M15", 4, &b, friday, None, None).unwrap_err(),
            "This market shuts within 4 hours, so there is no range for that time."
        );
        assert!(range("EURUSD", "M15", 1, &b, friday, None, None).is_ok());
    }

    #[test]
    fn a_range_that_a_sudden_move_has_overtaken_is_not_given() {
        let c = cases()
            .into_iter()
            .find(|c| c.symbol == "XAUUSD" && c.timeframe == "H1")
            .unwrap();
        let b = bars(&c);
        let r = range("XAUUSD", "H1", 24, &b, c.now, None, None).unwrap();
        let at = |away: f64| {
            range(
                "XAUUSD",
                "H1",
                24,
                &b,
                c.now,
                None,
                Some(r.price + away * r.half_50),
            )
        };
        assert!(at(0.9).is_ok() && at(-0.9).is_ok());
        assert_eq!(at(1.1).unwrap_err(), OVERTAKEN);
        assert_eq!(at(-1.1).unwrap_err(), OVERTAKEN);
        // The 15-minute candles have seen a jump the hourly ones have not.
        let (mut one, four, mut day) = (sample(1), sample(4), sample(24));
        assert_eq!(
            in_step(vec![day.clone(), one.clone(), four.clone()])
                .0
                .len(),
            3
        );
        day.half_50 = 15.0;
        let (kept, out) = in_step(vec![one.clone(), four.clone(), day]);
        assert_eq!((kept.len(), out.len(), out[0].0), (2, 1, 24));
        one.half_50 = 25.0;
        assert_eq!(in_step(vec![one, four]).0.len(), 1);
    }

    #[test]
    fn no_text_claims_too_much() {
        for word in ["proven", "verified", "better", "safe for", "guarantee"] {
            assert!(!ABOUT.to_lowercase().contains(word), "{word}");
        }
        assert!(
            ABOUT.contains("not a safe place for a stop")
                && ABOUT.contains("On the first day of a shock it can go much further.")
        );
    }

    #[test]
    fn brokers_own_names_are_known_and_other_markets_are_not() {
        for (s, k) in [
            ("EURUSD.r", "fx"),
            ("usdjpym", "fx"),
            ("XAUUSD+", "metal"),
            ("GOLD", "metal"),
            ("US500.cash", "index"),
            ("USTEC", "index"),
            ("GER40", "index"),
            ("BTCUSD", "crypto"),
            ("ETHUSDT", "crypto"),
        ] {
            assert_eq!(kind(s), Some(k), "{s}");
        }
        for s in [
            "USOIL", "AAPL", "XPTUSD", "DOGEUSD", "SOLUSD", "USDTRY", "GOLDMAN", "", "EUREUR",
            "NATGAS", "ETHE", "US2000",
        ] {
            assert_eq!(kind(s), None, "{s}");
        }
    }

    #[test]
    fn a_stop_is_only_set_beside_where_price_usually_ends() {
        let r = sample(1);
        assert_eq!(
            stop_note(&r, 9.0).unwrap(),
            "Your stop is closer than where price usually ends up after 1 hour. It can swing further on the way."
        );
        assert!(stop_note(&r, 10.5).is_none() && stop_note(&r, 0.0).is_none());
        assert!(!stop_note(&sample(24), 1.0).unwrap().contains('%'));
    }

    #[test]
    fn it_stays_off_until_the_switch_file_says_so() {
        assert_eq!(
            on(),
            include_str!("price_range_switch.json").contains("true")
        );
    }
}
