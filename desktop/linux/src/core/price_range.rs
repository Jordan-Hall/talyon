//! Where price is likely to end up, and the plain warnings beside a stop, as the account's own engine answers them
//! (gd-core price_range.rs and stop_warning.rs). On the way price goes further than the range.

use super::chart_view::View;
use super::json::{list, num, text};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct PriceRange {
    pub hours: i64,
    /// The last close, and when it was.
    pub at: i64,
    pub price: f64,
    pub half_50: f64,
    pub half_95: f64,
}

/// The ranges in the engine's answer; none when it is off or could not say.
pub fn read(answer: &Value) -> Vec<PriceRange> {
    if answer["on"] != true {
        return Vec::new();
    }
    let mut all: Vec<PriceRange> = list(answer, "ranges")
        .iter()
        .map(|r| PriceRange {
            hours: num(r, "hours") as i64,
            at: num(r, "at") as i64,
            price: num(r, "price"),
            half_50: num(r, "half_50"),
            half_95: num(r, "half_95"),
        })
        .filter(|r| r.hours > 0 && r.price > 0.0 && r.half_50 > 0.0 && r.half_95 >= r.half_50)
        .collect();
    all.sort_by_key(|r| r.hours);
    all
}

/// Each range in candles from its start, only where the shorter one has ended.
pub fn boxes(ranges: &[PriceRange], candle: i64) -> Vec<(f64, f64, &PriceRange)> {
    let mut from = 0.0;
    ranges
        .iter()
        .map(|r| {
            let to = r.hours as f64 * 3_600.0 / candle.max(1) as f64;
            let b = (from, to, r);
            from = to;
            b
        })
        .collect()
}

/// The reader's own clock, in minutes from UTC. Only the screens can read it, so they set it here before each question.
pub static UTC_OFFSET_MINS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

pub fn utc_offset_mins() -> i64 {
    UTC_OFFSET_MINS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn stop_path(symbol: &str, distance: f64, offset: i64) -> String {
    let stop = if distance > 0.0 { format!("&stop={distance}") } else { String::new() };
    format!("/stop-check?symbol={}{stop}&utc_offset_mins={offset}", super::json::seg(symbol))
}

/// A distance to two figures: 9.999 and 10.001 are the same question, or a moving price would ask for ever.
pub fn about(distance: f64) -> String {
    if distance > 0.0 { format!("{distance:.1e}") } else { String::new() }
}

/// The one line a ticket shows: the most serious the person has not turned off.
pub fn first_warning(answer: &Value, view: &View) -> String {
    list(answer, "warnings")
        .iter()
        .filter(|w| view.shows(&format!("warn_{}", text(w, "id"))))
        .map(|w| text(w, "text"))
        .find(|t| !t.is_empty())
        .unwrap_or_default()
}

pub fn size_path(symbol: &str, lots: f64) -> String {
    format!("/size-check?symbol={}&lots={lots}", super::json::seg(symbol))
}

/// What 1-click asks when the engine gave no answer. An order that was looked over goes all the same.
pub const SIZE_UNKNOWN: &str = "The size could not be checked against your usual one.";

/// What to ask before an order far larger than usual (gd-core size_question.rs), or "": nothing to ask, turned off, or
/// an engine that cannot say. It never changes a size or refuses one.
/// `at_once` is 1-click, which nobody has looked over; `answer` is none when nothing came back.
pub fn size_question(answer: Option<&Value>, at_once: bool, view: &View) -> String {
    match answer {
        _ if !view.shows("warn_size") => String::new(),
        Some(a) => text(a, "question"),
        None if at_once => SIZE_UNKNOWN.into(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_range_starts_where_the_shorter_one_ends_and_nothing_is_read_while_it_is_off() {
        let answer = |on: bool| json!({"on": on, "ranges": [
            {"hours": 24, "at": 1000, "price": 100, "half_50": 5, "half_95": 17}, {"hours": 1, "at": 1000, "price": 100, "half_50": 1, "half_95": 3}]});
        assert!(read(&answer(false)).is_empty() && read(&Value::Null).is_empty());
        let all = read(&answer(true));
        let at: Vec<_> = boxes(&all, 900).iter().map(|b| (b.0, b.1, b.2.hours)).collect();
        assert_eq!(at, [(0.0, 4.0, 1), (4.0, 96.0, 24)]);
    }

    #[test]
    fn an_unusually_large_order_is_asked_about_unless_that_is_turned_off() {
        assert_eq!(size_path("XAGUSD", 30.25), "/size-check?symbol=XAGUSD&lots=30.25");
        let odd = json!({"question": "30.25 lots is 3,025 times your usual size on this market, 0.01 lots."});
        let mut v = View::default();
        assert!(size_question(Some(&odd), false, &v).starts_with("30.25 lots is 3,025 times"));
        assert_eq!((size_question(Some(&json!({"question": null})), true, &v), size_question(Some(&Value::Null), true, &v)), (String::new(), String::new()));
        assert_eq!((size_question(None, true, &v).as_str(), size_question(None, false, &v).as_str()), (SIZE_UNKNOWN, ""));
        v.show("warn_size", false);
        assert_eq!((size_question(Some(&odd), true, &v), size_question(None, true, &v)), (String::new(), String::new()));
    }

    #[test]
    fn a_ticket_shows_the_most_serious_warning_that_is_not_turned_off() {
        let all = json!({"warnings": [{"id": "stuck", "text": "A"}, {"id": "shuts", "text": "B"}, {"id": "range", "text": "C"}]});
        let mut v = View::default();
        assert_eq!(first_warning(&all, &v), "A");
        v.show("warn_stuck", false);
        assert_eq!(first_warning(&all, &v), "B");
        v.show("warn_shuts", false);
        assert_eq!(first_warning(&all, &v), "");
        v.show("warn_range", true);
        assert_eq!(first_warning(&all, &v), "C");
        assert_eq!(first_warning(&Value::Null, &v), "");
        assert_eq!(stop_path("XAUUSD", 0.5, 60), "/stop-check?symbol=XAUUSD&stop=0.5&utc_offset_mins=60");
        assert_eq!(stop_path("XAUUSD", 0.0, -240), "/stop-check?symbol=XAUUSD&utc_offset_mins=-240");
        assert!(about(9.99999) == about(10.0) && about(10.0) == about(10.00001) && about(10.0) != about(12.0));
    }
}
