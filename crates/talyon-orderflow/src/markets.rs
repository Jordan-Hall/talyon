//! The CME markets a customer's own data can show order flow for: one table
//! of contracts, ticks and roll rules, keyed by the root ("ES", "CL").
//!
//! Only futures quoted the same way round as the spot market are here. 6J,
//! 6C and 6S are quoted inverted (dollars per yen and so on), so they are
//! left out, as are markets CME does not list (DAX, FTSE, Brent).
//!
//! Every rule leaves a contract before its last trading or first notice day.
//! Business days skip weekends and the US exchange holidays, except for gold,
//! which keeps the rule in [`crate::roll`].

use crate::roll::{Contract, civil_from_days, days_from_civil, front};
use alloc::{format, string::String};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// The gold rule in [`crate::roll`].
    Gold,
    /// Five business days before the last business day of the month before.
    Notice,
    /// The Monday before the third Friday.
    Index,
    /// Five business days before the second business day before the third Wednesday.
    Currency,
    /// Five business days before crude's last day (three business days before
    /// the 25th of the month before; four when the 25th is not one).
    Crude,
}

#[derive(Debug, Clone, Copy)]
pub struct Market {
    /// The chart's market: "XAUUSD".
    pub sym: &'static str,
    pub root: &'static str,
    /// The smaller contract on the same price, or "".
    pub micro: &'static str,
    /// Its depth feed's exchange suffix: "XCME".
    pub venue: &'static str,
    /// What the exchange is called when it is billed: "CBOT".
    pub exchange: &'static str,
    pub name: &'static str,
    pub price_decimals: u32,
    /// The smallest price step, in units of `10^-price_decimals`.
    pub tick: i64,
    /// Delivery months, as month codes in order.
    pub months: &'static str,
    pub rule: Rule,
    /// Names brokers use for this market, upper case, without a suffix.
    pub aliases: &'static [&'static str],
}

const CODES: &str = "FGHJKMNQUVXZ";
const QUARTERS: &str = "HMUZ";

pub const MARKETS: [Market; 9] = [
    Market {
        sym: "XAUUSD",
        root: "GC",
        micro: "MGC",
        venue: "XCEC",
        exchange: "COMEX",
        name: "gold",
        price_decimals: 1,
        tick: 1,
        months: "GJMQVZ",
        rule: Rule::Gold,
        aliases: &["XAUUSD", "GOLD"],
    },
    Market {
        sym: "XAGUSD",
        root: "SI",
        micro: "",
        venue: "XCEC",
        exchange: "COMEX",
        name: "silver",
        price_decimals: 3,
        tick: 5,
        months: "HKNUZ",
        rule: Rule::Notice,
        aliases: &["XAGUSD", "SILVER"],
    },
    Market {
        sym: "US500",
        root: "ES",
        micro: "MES",
        venue: "XCME",
        exchange: "CME",
        name: "S&P 500",
        price_decimals: 2,
        tick: 25,
        months: QUARTERS,
        rule: Rule::Index,
        aliases: &["US500", "SP500", "SPX500", "USA500"],
    },
    Market {
        sym: "NAS100",
        root: "NQ",
        micro: "MNQ",
        venue: "XCME",
        exchange: "CME",
        name: "Nasdaq 100",
        price_decimals: 2,
        tick: 25,
        months: QUARTERS,
        rule: Rule::Index,
        aliases: &["NAS100", "US100", "USTEC", "NDX100", "USTECH"],
    },
    Market {
        sym: "US30",
        root: "YM",
        micro: "MYM",
        venue: "XCBT",
        exchange: "CBOT",
        name: "Dow Jones",
        price_decimals: 0,
        tick: 1,
        months: QUARTERS,
        rule: Rule::Index,
        aliases: &["US30", "DJ30", "WS30", "USA30"],
    },
    Market {
        sym: "USOIL",
        root: "CL",
        micro: "MCL",
        venue: "XNYM",
        exchange: "NYMEX",
        name: "US crude oil",
        price_decimals: 2,
        tick: 1,
        months: CODES,
        rule: Rule::Crude,
        aliases: &["USOIL", "XTIUSD", "WTI", "USOUSD", "CL-OIL", "WTICASH"],
    },
    Market {
        sym: "EURUSD",
        root: "6E",
        micro: "",
        venue: "XCME",
        exchange: "CME",
        name: "euro",
        price_decimals: 5,
        tick: 5,
        months: QUARTERS,
        rule: Rule::Currency,
        aliases: &["EURUSD"],
    },
    Market {
        sym: "GBPUSD",
        root: "6B",
        micro: "",
        venue: "XCME",
        exchange: "CME",
        name: "pound",
        price_decimals: 4,
        tick: 1,
        months: QUARTERS,
        rule: Rule::Currency,
        aliases: &["GBPUSD"],
    },
    Market {
        sym: "AUDUSD",
        root: "6A",
        micro: "",
        venue: "XCME",
        exchange: "CME",
        name: "Australian dollar",
        price_decimals: 5,
        tick: 5,
        months: QUARTERS,
        rule: Rule::Currency,
        aliases: &["AUDUSD"],
    },
];

/// The market of a root ("ES" or "MES").
pub fn by_root(root: &str) -> Option<&'static Market> {
    MARKETS
        .iter()
        .find(|m| m.root == root || (!root.is_empty() && m.micro == root))
}

/// The market of a contract ("ESZ6").
pub fn by_contract(short: &str) -> Option<&'static Market> {
    let n = short.len().checked_sub(2)?;
    let (root, tail) = (short.get(..n)?, short.get(n..)?.as_bytes());
    if !tail[0].is_ascii_uppercase() || !tail[1].is_ascii_digit() {
        return None;
    }
    by_root(root)
}

/// The market a broker's symbol is, whatever its suffix: "NAS100.r",
/// "XAUUSDm", "US500.cash". A longer name is not a match: "US300" and
/// "GOLDMAN" are something else.
pub fn for_chart(symbol: &str) -> Option<&'static Market> {
    let raw = symbol.trim();
    let up = raw.to_ascii_uppercase();
    MARKETS.iter().find(|m| {
        m.aliases.iter().any(|a| {
            let Some(rest) = up.strip_prefix(*a) else {
                return false;
            };
            let tail = &raw[raw.len() - rest.len()..];
            // Nothing, a marked suffix, or one lower-case account letter.
            tail.is_empty()
                || tail.starts_with(|c: char| !c.is_ascii_alphanumeric())
                || (tail.len() == 1 && tail.as_bytes()[0].is_ascii_lowercase())
        })
    })
}

fn weekday(day: i64) -> i64 {
    (day + 4).rem_euclid(7)
} // 0 = Sunday

/// The nth given weekday of a month.
fn nth(y: i64, m: u32, wd: i64, n: i64) -> i64 {
    let first = days_from_civil(y, m, 1);
    first + (wd - weekday(first)).rem_euclid(7) + 7 * (n - 1)
}

fn good_friday(y: i64) -> i64 {
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let k = (a + 11 * h + 22 * l) / 451;
    let n = h + l - 7 * k + 114;
    days_from_civil(y, (n / 31) as u32, (n % 31 + 1) as u32) - 2
}

/// A US exchange holiday, on the weekday it is kept.
fn holiday(day: i64) -> bool {
    let (y, ..) = civil_from_days(day);
    let kept = |d: i64| match weekday(d) {
        6 => d - 1,
        0 => d + 1,
        _ => d,
    };
    let last_monday_may = {
        let d = days_from_civil(y, 5, 31);
        d - (weekday(d) - 1).rem_euclid(7)
    };
    [
        kept(days_from_civil(y, 1, 1)),
        nth(y, 1, 1, 3),
        nth(y, 2, 1, 3),
        good_friday(y),
        last_monday_may,
        kept(days_from_civil(y, 6, 19)),
        kept(days_from_civil(y, 7, 4)),
        nth(y, 9, 1, 1),
        nth(y, 11, 4, 4),
        kept(days_from_civil(y, 12, 25)),
        kept(days_from_civil(y + 1, 1, 1)),
    ]
    .contains(&day)
}

fn business(day: i64) -> bool {
    !matches!(weekday(day), 0 | 6) && !holiday(day)
}

fn before(mut day: i64, n: u32) -> i64 {
    for _ in 0..n {
        day -= 1;
        while !business(day) {
            day -= 1;
        }
    }
    day
}

fn roll_day(rule: Rule, y: i64, m: u32) -> i64 {
    let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    match rule {
        Rule::Gold => crate::roll::roll_day(y, m),
        Rule::Notice => before(days_from_civil(y, m, 1), 6),
        Rule::Index => {
            let d = nth(y, m, 5, 3) - 4;
            if business(d) { d } else { before(d, 1) }
        }
        Rule::Currency => before(nth(y, m, 3, 3), 7),
        Rule::Crude => {
            let d = days_from_civil(py, pm, 25);
            before(d, if business(d) { 8 } else { 9 })
        }
    }
}

impl Market {
    /// The contract to follow at `now_ms`.
    pub fn front(&self, now_ms: i64) -> Contract {
        if self.rule == Rule::Gold {
            return front(now_ms);
        }
        let today = now_ms.div_euclid(86_400_000);
        let (mut y, mut m, _) = civil_from_days(today);
        loop {
            let code = CODES.as_bytes()[m as usize - 1] as char;
            if self.months.contains(code) {
                let r = roll_day(self.rule, y, m);
                if today < r {
                    return Contract {
                        year: y,
                        month: m,
                        code,
                        roll_ms: r * 86_400_000,
                    };
                }
            }
            if m == 12 {
                y += 1;
                m = 1;
            } else {
                m += 1;
            }
        }
    }

    /// "/ESZ26:XCME": the dxLink symbol.
    pub fn dxlink(&self, c: &Contract, root: &str) -> String {
        format!(
            "/{root}{}{:02}:{}",
            c.code,
            c.year.rem_euclid(100),
            self.venue
        )
    }

    pub fn source(&self) -> String {
        format!("{} {} futures order flow", self.exchange, self.name)
    }
}

#[cfg(feature = "venues")]
fn json(m: &Market) -> serde_json::Value {
    serde_json::json!({"sym": m.sym, "root": m.root, "micro": m.micro, "exchange": m.exchange, "name": m.name, "price_decimals": m.price_decimals, "tick": m.tick})
}

/// [`MARKETS`] as JSON, for the hosts' lists.
#[cfg(feature = "venues")]
pub fn list_json() -> String {
    serde_json::Value::Array(MARKETS.iter().map(json).collect()).to_string()
}

/// [`for_chart`] as JSON, or "null".
#[cfg(feature = "venues")]
pub fn chart_json(symbol: &str) -> String {
    for_chart(symbol)
        .map(json)
        .unwrap_or(serde_json::Value::Null)
        .to_string()
}

/// `{"short":"ESZ6","dxlink":"/ESZ26:XCME","roll_ms":…}`, or "null".
#[cfg(feature = "venues")]
pub fn front_json(now_ms: i64, root: &str) -> String {
    by_root(root).map(|m| {
        let c = m.front(now_ms);
        serde_json::json!({"short": c.short(root), "dxlink": m.dxlink(&c, root), "roll_ms": c.roll_ms})
    }).unwrap_or(serde_json::Value::Null).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ms(y: i64, m: u32, d: u32) -> i64 {
        days_from_civil(y, m, d) * 86_400_000
    }
    fn at(root: &str, now: (i64, u32, u32)) -> (String, (i64, u32, u32)) {
        let c = by_root(root).unwrap().front(ms(now.0, now.1, now.2));
        (c.short(root), civil_from_days(c.roll_ms / 86_400_000))
    }

    #[test]
    fn fronts_on_30_november_2026() {
        let now = (2026, 11, 30);
        for (root, want, roll) in [
            ("ES", "ESZ6", (2026, 12, 14)),
            ("NQ", "NQZ6", (2026, 12, 14)),
            ("YM", "YMZ6", (2026, 12, 14)),
            ("MES", "MESZ6", (2026, 12, 14)),
            ("6E", "6EZ6", (2026, 12, 7)),
            ("6B", "6BZ6", (2026, 12, 7)),
            ("6A", "6AZ6", (2026, 12, 7)),
            ("CL", "CLF7", (2026, 12, 14)),
            ("SI", "SIH7", (2027, 2, 19)),
        ] {
            assert_eq!(at(root, now), (want.into(), roll), "{root}");
        }
        assert_eq!(at("GC", now).0, "GCG7");
    }

    #[test]
    fn rolls_through_2027_count_exchange_holidays() {
        for (root, now, want, roll) in [
            ("ES", (2026, 12, 14), "ESH7", (2027, 3, 15)),
            ("ES", (2027, 3, 15), "ESM7", (2027, 6, 14)),
            ("ES", (2027, 6, 14), "ESU7", (2027, 9, 13)),
            ("6E", (2026, 12, 7), "6EH7", (2027, 3, 8)),
            ("6E", (2027, 3, 8), "6EM7", (2027, 6, 7)),
            ("6E", (2027, 6, 7), "6EU7", (2027, 9, 3)),
            ("CL", (2026, 12, 14), "CLG7", (2027, 1, 12)),
            ("CL", (2027, 1, 12), "CLH7", (2027, 2, 12)),
            ("CL", (2027, 2, 12), "CLJ7", (2027, 3, 15)),
            ("CL", (2027, 3, 15), "CLK7", (2027, 4, 13)),
        ] {
            assert_eq!(at(root, now), (want.into(), roll), "{root} from {now:?}");
        }
    }

    #[test]
    fn every_day_has_a_live_contract() {
        for m in &MARKETS {
            for d in 0..4_000 {
                let now = ms(2026, 1, 1) + d * 86_400_000;
                let c = m.front(now);
                assert!(
                    c.roll_ms > now && m.months.contains(c.code),
                    "{} day {d}",
                    m.root
                );
            }
        }
    }

    #[test]
    fn dxlink_symbols_name_the_exchange() {
        for (root, want) in [
            ("ES", "/ESZ26:XCME"),
            ("MYM", "/MYMZ26:XCBT"),
            ("CL", "/CLF27:XNYM"),
            ("SI", "/SIH27:XCEC"),
            ("6E", "/6EZ26:XCME"),
        ] {
            let m = by_root(root).unwrap();
            assert_eq!(m.dxlink(&m.front(ms(2026, 11, 30)), root), want);
        }
    }

    #[test]
    fn broker_names_reach_the_right_market_and_only_that() {
        for (s, want) in [
            ("XAUUSD.r", "GC"),
            ("XAUUSDm", "GC"),
            ("gold.i", "GC"),
            ("NAS100.r", "NQ"),
            ("US500.cash", "ES"),
            ("SP500.r", "ES"),
            ("DJ30", "YM"),
            ("XTIUSD", "CL"),
            ("CL-OIL", "CL"),
            ("USOUSD", "CL"),
            ("EURUSD+", "6E"),
            ("GBPUSDc", "6B"),
            ("XAGUSD", "SI"),
        ] {
            assert_eq!(for_chart(s).map(|m| m.root), Some(want), "{s}");
        }
        for s in [
            "",
            "UKOIL",
            "XBRUSD",
            "GER40",
            "USDJPY",
            "USDCAD",
            "US300",
            "GOLDMAN",
            "XAUEUR",
            "EURUSDT",
            "BTCUSD",
            "EURUS\u{e9}",
        ] {
            assert!(for_chart(s).is_none(), "{s}");
        }
    }

    #[test]
    fn contracts_name_their_market() {
        assert_eq!(by_contract("MESZ6").map(|m| m.sym), Some("US500"));
        assert_eq!(by_contract("6EH7").map(|m| m.sym), Some("EURUSD"));
        for s in ["", "Z6", "ES", "XXZ6", "ESZZ", "\u{e9}6"] {
            assert!(by_contract(s).is_none(), "{s}");
        }
    }
}
