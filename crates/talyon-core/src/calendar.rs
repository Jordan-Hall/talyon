//! The macro calendar: what is coming, and how far reality missed the forecast.
//!
//! Two jobs, and they are different. Before a release the number to look at is
//! the **forecast against the previous** -- that is what the market has already
//! priced. After it, the number that moves price is the **surprise**: actual
//! against forecast. A print exactly on forecast usually does nothing however
//! dramatic the headline.
//!
//! The third job is staying out. A high-impact release widens the spread and
//! gaps the book, so an entry placed into one is not the trade that was
//! modelled. [`Calendar::blackout`] answers "is now a bad moment", and it
//! deliberately covers a window *after* the release as well as before, because
//! the damage is done in the seconds where price is discovering a new level.
//!
//! The feed writes strings as a human would read them -- "1.2%", "250K",
//! "-0.3", "" -- so the parsing here is the substance of the module, and it
//! refuses rather than guesses when a value is not a number.

use serde::{Deserialize, Serialize};

/// One scheduled release, as the feed publishes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Event {
    pub name: String,
    pub currency: String,
    /// "high" | "medium" | "low", as the feed spells it.
    #[serde(default)]
    pub importance: String,
    /// Unix seconds. The feed also sends an ISO string, which is ignored here.
    #[serde(default)]
    pub timestamp: f64,
    #[serde(default)]
    pub forecast: Option<String>,
    #[serde(default)]
    pub previous: Option<String>,
    /// `None` (or empty) until the number is released.
    #[serde(default)]
    pub actual: Option<String>,
}

/// The file the calendar feed writes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CalendarFile {
    #[serde(default)]
    pub events: Vec<Event>,
    #[serde(default)]
    pub updated_ts: f64,
}

/// An event with the reading the desk actually wants.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reading {
    pub name: String,
    pub currency: String,
    pub importance: String,
    pub timestamp: f64,
    /// Seconds until the release; negative once it has passed.
    pub seconds_away: i64,
    pub forecast: Option<f64>,
    pub previous: Option<f64>,
    pub actual: Option<f64>,
    /// actual - forecast. The number that moves price, once it exists.
    pub surprise: Option<f64>,
    /// Surprise as a fraction of the forecast, when the forecast is non-zero.
    /// A 0.2 miss means nothing without knowing whether the forecast was 0.3
    /// or 300.
    pub surprise_pct: Option<f64>,
    /// What the market had already priced in: forecast - previous.
    pub expected_change: Option<f64>,
    pub released: bool,
}

/// Read a number the way the feed writes it.
///
/// Handles a trailing unit (`%`, `K`, `M`, `B`, `T`), thousands separators, a
/// leading sign, and the `<`/`>` the feed occasionally prefixes. Returns `None`
/// for an empty string or anything that is not a number, because a wrong number
/// here becomes a wrong surprise, which is worse than no surprise at all.
pub fn parse_value(raw: &str) -> Option<f64> {
    let s = raw
        .trim()
        .trim_start_matches(['<', '>', '~'])
        .replace(',', "");
    if s.is_empty() {
        return None;
    }
    let (digits, scale) = match s.chars().last() {
        Some('%') => (&s[..s.len() - 1], 1.0),
        Some('K') | Some('k') => (&s[..s.len() - 1], 1_000.0),
        Some('M') | Some('m') => (&s[..s.len() - 1], 1_000_000.0),
        Some('B') | Some('b') => (&s[..s.len() - 1], 1_000_000_000.0),
        Some('T') => (&s[..s.len() - 1], 1_000_000_000_000.0),
        _ => (s.as_str(), 1.0),
    };
    let value: f64 = digits.trim().parse().ok()?;
    value.is_finite().then_some(value * scale)
}

fn parse_opt(raw: &Option<String>) -> Option<f64> {
    raw.as_deref().and_then(parse_value)
}

/// The currencies whose releases move `symbol`: USD for SP500, NAS100 and
/// the other US indices, EUR and USD for GER40, both legs of an FX pair
/// (USDJPY: USD and JPY), USD for metals and crypto quoted in dollars.
/// `None` for anything else (every release counts). A broker suffix
/// (`USDJPY.m`, `XAUUSDc`) is ignored.
pub fn news_currencies(symbol: &str) -> Option<Vec<&'static str>> {
    if let Some(index) = crate::model::index_symbol(symbol) {
        return Some(if index == "GER40" {
            vec!["EUR", "USD"]
        } else {
            vec!["USD"]
        });
    }
    const CCY: [&str; 9] = [
        "USD", "EUR", "GBP", "JPY", "AUD", "NZD", "CAD", "CHF", "CNY",
    ];
    const USD_PRICED: [&str; 6] = ["XAU", "XAG", "BTC", "ETH", "XPT", "XPD"];
    let up: String = symbol
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_uppercase();
    if up.len() < 6 {
        return None;
    }
    let (base, quote) = (&up[..3], &up[3..6]);
    let find = |c: &str| CCY.iter().copied().find(|x| *x == c);
    match (find(base), find(quote)) {
        (Some(b), Some(q)) => Some(vec![b, q]),
        (None, Some(q)) if USD_PRICED.contains(&base) => Some(vec![q]),
        _ => None,
    }
}

/// How close to a release counts as "do not enter".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlackoutPolicy {
    #[serde(default)]
    pub enabled: bool,
    /// Minutes before a high-impact release to stop entering.
    #[serde(default = "d_before")]
    pub minutes_before: i64,
    /// Minutes after, while price is still discovering a level.
    #[serde(default = "d_after")]
    pub minutes_after: i64,
    /// Which importances count. Empty means high only.
    #[serde(default)]
    pub importances: Vec<String>,
}

fn d_before() -> i64 {
    15
}
fn d_after() -> i64 {
    10
}

impl Default for BlackoutPolicy {
    fn default() -> Self {
        BlackoutPolicy {
            enabled: false,
            minutes_before: d_before(),
            minutes_after: d_after(),
            importances: Vec::new(),
        }
    }
}

impl BlackoutPolicy {
    fn covers(&self, importance: &str) -> bool {
        if self.importances.is_empty() {
            importance.eq_ignore_ascii_case("high")
        } else {
            self.importances
                .iter()
                .any(|i| i.eq_ignore_ascii_case(importance))
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Calendar {
    pub events: Vec<Event>,
    pub updated_ts: f64,
}

impl Calendar {
    pub fn from_json(raw: &str) -> Result<Calendar, String> {
        let file: CalendarFile = serde_json::from_str(raw).map_err(|e| format!("calendar: {e}"))?;
        Ok(Calendar {
            events: file.events,
            updated_ts: file.updated_ts,
        })
    }

    /// Every event, nearest first, with its forecast, surprise and timing.
    pub fn readings(&self, now_secs: i64) -> Vec<Reading> {
        let mut out: Vec<Reading> = self
            .events
            .iter()
            .map(|e| {
                let forecast = parse_opt(&e.forecast);
                let previous = parse_opt(&e.previous);
                let actual = parse_opt(&e.actual);
                let surprise = match (actual, forecast) {
                    (Some(a), Some(f)) => Some(a - f),
                    _ => None,
                };
                Reading {
                    name: e.name.clone(),
                    currency: e.currency.clone(),
                    importance: e.importance.clone(),
                    timestamp: e.timestamp,
                    seconds_away: e.timestamp as i64 - now_secs,
                    forecast,
                    previous,
                    actual,
                    surprise,
                    surprise_pct: match (surprise, forecast) {
                        (Some(s), Some(f)) if f != 0.0 => Some(s / f.abs()),
                        _ => None,
                    },
                    expected_change: match (forecast, previous) {
                        (Some(f), Some(p)) => Some(f - p),
                        _ => None,
                    },
                    released: actual.is_some(),
                }
            })
            .collect();
        // Nearest first, and when a release ahead is exactly as far off as one
        // just gone, the one ahead comes first: you can still act on it.
        out.sort_by_key(|r| (r.seconds_away.abs(), r.seconds_away < 0));
        out
    }

    /// `blackout`, counting only the releases in the currencies that move
    /// `symbol` (see [`news_currencies`]); a symbol without a mapping, gold
    /// and bitcoin included, counts every release as before.
    pub fn blackout_for(
        &self,
        policy: &BlackoutPolicy,
        now_secs: i64,
        symbol: &str,
    ) -> Option<String> {
        match news_currencies(symbol) {
            None => self.blackout(policy, now_secs),
            Some(list) => Calendar {
                events: self
                    .events
                    .iter()
                    .filter(|e| list.iter().any(|c| e.currency.eq_ignore_ascii_case(c)))
                    .cloned()
                    .collect(),
                updated_ts: self.updated_ts,
            }
            .blackout(policy, now_secs),
        }
    }

    /// Minutes to or since the nearest release that moves `symbol`, or `None`
    /// with nothing in the calendar. `high_only` counts red-folder ones alone.
    pub fn minutes_to(&self, symbol: &str, high_only: bool, now_secs: f64) -> Option<f64> {
        let moves = news_currencies(symbol);
        self.events
            .iter()
            .filter(|e| !high_only || e.importance.eq_ignore_ascii_case("high"))
            .filter(|e| {
                moves
                    .as_ref()
                    .is_none_or(|list| list.iter().any(|c| e.currency.eq_ignore_ascii_case(c)))
            })
            .map(|e| (e.timestamp - now_secs).abs() / 60.0)
            .min_by(f64::total_cmp)
    }

    /// The event making now a bad moment to enter, if there is one.
    ///
    /// Returns the offending event's name so a refusal can say which release it
    /// is waiting on rather than just "blocked".
    pub fn blackout(&self, policy: &BlackoutPolicy, now_secs: i64) -> Option<String> {
        if !policy.enabled {
            return None;
        }
        self.events.iter().find_map(|e| {
            if !policy.covers(&e.importance) {
                return None;
            }
            let away = e.timestamp as i64 - now_secs;
            let inside = away <= policy.minutes_before * 60 && away >= -policy.minutes_after * 60;
            inside.then(|| {
                if away >= 0 {
                    format!("{} in {} min", e.name, away / 60)
                } else {
                    format!("{} released {} min ago", e.name, -away / 60)
                }
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(
        name: &str,
        ts: f64,
        importance: &str,
        forecast: &str,
        previous: &str,
        actual: Option<&str>,
    ) -> Event {
        Event {
            name: name.into(),
            currency: "USD".into(),
            importance: importance.into(),
            timestamp: ts,
            forecast: Some(forecast.into()),
            previous: Some(previous.into()),
            actual: actual.map(|a| a.into()),
        }
    }

    #[test]
    fn it_reads_the_units_the_feed_actually_writes() {
        assert_eq!(parse_value("1.2%"), Some(1.2));
        assert_eq!(parse_value("-0.3"), Some(-0.3));
        assert_eq!(parse_value("250K"), Some(250_000.0));
        assert_eq!(parse_value("1.4M"), Some(1_400_000.0));
        assert_eq!(parse_value("2.1B"), Some(2_100_000_000.0));
        assert_eq!(parse_value("1,250"), Some(1250.0));
        assert_eq!(parse_value("<0.1"), Some(0.1));
    }

    #[test]
    fn a_value_that_is_not_a_number_is_refused_not_guessed() {
        // A speech has no number. Inventing one would invent a surprise.
        assert_eq!(parse_value(""), None);
        assert_eq!(parse_value("   "), None);
        assert_eq!(parse_value("Bank Holiday"), None);
        assert_eq!(parse_value("%"), None);
    }

    #[test]
    fn before_release_it_shows_what_was_already_priced() {
        let c = Calendar {
            events: vec![ev("CPI", 1_000_000.0, "high", "3.2%", "3.0%", None)],
            updated_ts: 0.0,
        };
        let rs = c.readings(999_400);
        let r = &rs[0];
        assert_eq!(r.released, false);
        assert_eq!(r.seconds_away, 600);
        assert_eq!(r.forecast, Some(3.2));
        assert_eq!(r.previous, Some(3.0));
        // The market expects a rise of 0.2; that is the part already in price.
        assert!((r.expected_change.unwrap() - 0.2).abs() < 1e-9);
        assert_eq!(
            r.surprise, None,
            "no surprise exists before the number does"
        );
    }

    #[test]
    fn after_release_the_surprise_is_actual_against_forecast() {
        let c = Calendar {
            events: vec![ev("CPI", 1_000_000.0, "high", "3.2%", "3.0%", Some("3.6%"))],
            updated_ts: 0.0,
        };
        let rs = c.readings(1_000_600);
        let r = &rs[0];
        assert!(r.released);
        assert_eq!(r.seconds_away, -600, "it is in the past");
        assert!(
            (r.surprise.unwrap() - 0.4).abs() < 1e-9,
            "hotter than expected by 0.4"
        );
        // 0.4 on a forecast of 3.2 is a 12.5% miss -- scale is what makes it readable.
        assert!((r.surprise_pct.unwrap() - 0.125).abs() < 1e-9);
    }

    #[test]
    fn a_print_exactly_on_forecast_is_a_zero_surprise_not_a_missing_one() {
        let c = Calendar {
            events: vec![ev("NFP", 500.0, "high", "250K", "200K", Some("250K"))],
            updated_ts: 0.0,
        };
        let rs = c.readings(1_000);
        let r = &rs[0];
        assert_eq!(r.surprise, Some(0.0));
        assert_eq!(r.surprise_pct, Some(0.0));
    }

    #[test]
    fn events_come_back_nearest_first() {
        let c = Calendar {
            events: vec![
                ev("far", 9_000.0, "high", "", "", None),
                ev("near", 1_100.0, "high", "", "", None),
                ev("just gone", 900.0, "high", "", "", None),
            ],
            updated_ts: 0.0,
        };
        let rs = c.readings(1_000);
        let names: Vec<&str> = rs.iter().map(|r| r.name.as_str()).collect();
        // "near" is +100s and "just gone" is -100s: equally distant, so the
        // upcoming one wins the tie because it can still be acted on.
        assert_eq!(names, vec!["near", "just gone", "far"]);
    }

    #[test]
    fn the_blackout_covers_both_sides_of_a_release() {
        let policy = BlackoutPolicy {
            enabled: true,
            ..Default::default()
        }; // 15 before, 10 after
        let c = Calendar {
            events: vec![ev("CPI", 10_000.0, "high", "", "", None)],
            updated_ts: 0.0,
        };

        assert!(
            c.blackout(&policy, 10_000 - 20 * 60).is_none(),
            "20 min before is fine"
        );
        assert!(
            c.blackout(&policy, 10_000 - 10 * 60).is_some(),
            "10 min before is not"
        );
        assert!(c.blackout(&policy, 10_000).is_some(), "the moment itself");
        assert!(
            c.blackout(&policy, 10_000 + 5 * 60).is_some(),
            "5 min after, still discovering"
        );
        assert!(
            c.blackout(&policy, 10_000 + 20 * 60).is_none(),
            "20 min after is fine"
        );
    }

    #[test]
    fn the_refusal_names_the_release_it_is_waiting_on() {
        let policy = BlackoutPolicy {
            enabled: true,
            ..Default::default()
        };
        let c = Calendar {
            events: vec![ev("US CPI", 10_000.0, "high", "", "", None)],
            updated_ts: 0.0,
        };
        let why = c.blackout(&policy, 10_000 - 5 * 60).unwrap();
        assert!(why.contains("US CPI"), "{why}");
        assert!(why.contains("5 min"), "{why}");
    }

    #[test]
    fn low_impact_events_do_not_stop_trading_by_default() {
        let policy = BlackoutPolicy {
            enabled: true,
            ..Default::default()
        };
        let c = Calendar {
            events: vec![ev("Minor survey", 10_000.0, "low", "", "", None)],
            updated_ts: 0.0,
        };
        assert!(c.blackout(&policy, 10_000).is_none());

        // Unless the owner asks for them.
        let wide = BlackoutPolicy {
            enabled: true,
            importances: vec!["low".into()],
            ..Default::default()
        };
        assert!(c.blackout(&wide, 10_000).is_some());
    }

    #[test]
    fn index_blackouts_count_only_their_own_currencies() {
        let policy = BlackoutPolicy {
            enabled: true,
            ..Default::default()
        };
        let mut ecb = ev("ECB rate", 10_000.0, "high", "", "", None);
        ecb.currency = "EUR".into();
        let c = Calendar {
            events: vec![ecb],
            updated_ts: 0.0,
        };
        assert!(
            c.blackout_for(&policy, 10_000, "GER40").is_some(),
            "EUR moves the German index"
        );
        assert!(
            c.blackout_for(&policy, 10_000, "GER30").is_some(),
            "old name, same index"
        );
        assert!(
            c.blackout_for(&policy, 10_000, "SP500").is_none(),
            "SP500 and NAS100 follow USD releases only"
        );
        assert!(c.blackout_for(&policy, 10_000, "NAS100").is_none());
        assert!(
            c.blackout_for(&policy, 10_000, "WHEAT").is_some(),
            "unmapped symbols count every release, as before"
        );
        let usd = Calendar {
            events: vec![ev("CPI", 10_000.0, "high", "", "", None)],
            updated_ts: 0.0,
        };
        for s in ["SP500", "NAS100", "GER40"] {
            assert!(usd.blackout_for(&policy, 10_000, s).is_some(), "{s}");
        }
        assert_eq!(news_currencies("GER40"), Some(vec!["EUR", "USD"]));
        assert_eq!(news_currencies("BTCUSD"), Some(vec!["USD"]));
        assert_eq!(news_currencies("USDJPY.m"), Some(vec!["USD", "JPY"]));
        assert_eq!(news_currencies("GBPJPY"), Some(vec!["GBP", "JPY"]));
        assert_eq!(news_currencies("XAUUSDc"), Some(vec!["USD"]));
        assert_eq!(news_currencies("WHEAT"), None);
        let jpy = Calendar {
            events: vec![ev("BoJ rate", 10_000.0, "high", "", "", None)],
            updated_ts: 0.0,
        };
        let jpy = Calendar {
            events: jpy
                .events
                .into_iter()
                .map(|mut e| {
                    e.currency = "JPY".into();
                    e
                })
                .collect(),
            updated_ts: 0.0,
        };
        assert!(
            jpy.blackout_for(&policy, 10_000, "USDJPY").is_some(),
            "a yen release pauses yen pairs"
        );
        assert!(
            jpy.blackout_for(&policy, 10_000, "XAUUSD").is_none(),
            "but not gold"
        );
    }

    #[test]
    fn a_disabled_policy_never_blocks() {
        let c = Calendar {
            events: vec![ev("CPI", 10_000.0, "high", "", "", None)],
            updated_ts: 0.0,
        };
        assert!(c.blackout(&BlackoutPolicy::default(), 10_000).is_none());
    }

    #[test]
    fn it_parses_the_file_the_feed_actually_writes() {
        // Shape taken verbatim from state/risk_events.json.
        let raw = r#"{"events":[{"actual":null,"currency":"GBP","forecast":"","importance":"high",
            "name":"BOE Gov Bailey Speaks","previous":"","time":"2026-09-25T09:15:00+00:00",
            "timestamp":1790327700.0}],"schema_version":1,"updated_ts":1789886463.5}"#;
        let c = Calendar::from_json(raw).unwrap();
        assert_eq!(c.events.len(), 1);
        let rs = c.readings(1_789_886_463);
        let r = &rs[0];
        assert_eq!(r.name, "BOE Gov Bailey Speaks");
        assert_eq!(r.forecast, None, "a speech has no forecast to miss");
        assert!(!r.released);
    }
}
