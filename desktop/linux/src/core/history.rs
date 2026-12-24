//! What closed over a period: which of it is shown, and what it adds up to.

use super::clock;
use super::trade_book::Closed;

/// (key, name, the same in a sentence)
pub const PERIODS: [(&str, &str, &str); 6] = [
    ("today", "Today", "today"),
    ("7", "Week", "in the last week"),
    ("30", "Month", "in the last month"),
    ("90", "3 months", "in the last 3 months"),
    ("365", "Year", "in the last year"),
    ("dates", "Choose dates", ""),
];
pub const SOURCES: [&str; 4] = ["Signals", "Strategies", "By hand", "Something else"];

/// What placed a trade, from what it was opened with.
pub fn source(comment: &str) -> &'static str {
    let c = comment.trim();
    let low = c.to_lowercase();
    let starts = |with: &[&str]| with.iter().any(|w| low.starts_with(w));
    if starts(&["auto", "st:", "layer:", "quality ", "template ", "htf "]) {
        return SOURCES[1];
    }
    if c.is_empty() || starts(&["mobile", "manual", "oneclick", "re-"]) {
        return SOURCES[2];
    }
    if let Some(rest) = low.strip_prefix("bkt-") {
        return if rest.starts_with(|c: char| c.is_ascii_digit()) {
            SOURCES[0]
        } else {
            SOURCES[3]
        };
    }
    let named = c
        .split('#')
        .next()
        .unwrap_or_default()
        .trim()
        .rsplit_once(' ')
        .is_some_and(|(name, id)| {
            !id.is_empty()
                && id.bytes().all(|b| b.is_ascii_digit())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b' ' || b == b'-')
                && !name.ends_with(' ')
                && name.bytes().filter(u8::is_ascii_alphanumeric).count() >= 4
        });
    if named {
        SOURCES[0]
    } else {
        SOURCES[3]
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Filter {
    pub market: String,
    pub side: String,
    pub result: String,
    pub from: String,
}

impl Filter {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }

    pub fn of(&self, all: &[Closed]) -> Vec<Closed> {
        all.iter()
            .filter(|t| {
                (self.market.is_empty() || t.symbol == self.market)
                    && (self.side.is_empty() || t.buy == (self.side == "buy"))
                    && (self.result.is_empty()
                        || if self.result == "won" {
                            t.net > 0.004
                        } else {
                            t.net < -0.004
                        })
                    && (self.from.is_empty() || source(&t.comment) == self.from)
            })
            .cloned()
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sums {
    pub count: usize,
    pub won: usize,
    pub lost: usize,
    pub net: f64,
    pub gained: f64,
    /// What was lost, as a positive amount.
    pub given: f64,
}

impl Sums {
    pub fn of(all: &[Closed]) -> Self {
        all.iter().fold(Self::default(), |s, t| Self {
            count: s.count + 1,
            won: s.won + usize::from(t.net > 0.004),
            lost: s.lost + usize::from(t.net < -0.004),
            net: s.net + t.net,
            gained: s.gained + t.net.max(0.0),
            given: s.given + (-t.net).max(0.0),
        })
    }

    /// What was won for each 1 lost; None when nothing was lost.
    pub fn factor(&self) -> Option<f64> {
        (self.given > 0.004).then(|| self.gained / self.given)
    }

    pub fn words(&self, over: &str) -> String {
        if self.count == 0 {
            return format!("No closed trades {over}.");
        }
        format!(
            "{} closed {} {over}, {} won ({:.0}%).",
            self.count,
            if self.count == 1 { "trade" } else { "trades" },
            self.won,
            (self.won as f64 * 100.0 / self.count as f64).round()
        )
    }
}

/// A file any spreadsheet opens. Text one would run as a formula is kept as text.
pub fn csv(all: &[Closed]) -> String {
    let words = |s: &str| {
        format!(
            "\"{}{}\"",
            if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
                "'"
            } else {
                ""
            },
            s.replace('"', "\"\"")
        )
    };
    let time = |t: i64| {
        clock::iso(t)
            .replace('T', " ")
            .trim_end_matches('Z')
            .to_string()
    };
    let mut out = String::from(
        "\u{feff}Position,Market,Side,Lots,Opened (UTC),Closed (UTC),Entry,Exit,Net,Opened by\r\n",
    );
    for t in all {
        out += &format!(
            "{},{},{},{},{},{},{},{},{:.2},{}\r\n",
            t.position,
            words(&t.symbol),
            if t.buy { "Buy" } else { "Sell" },
            t.volume,
            time(t.open_time),
            time(t.close_time),
            (t.open * 1e8).round() / 1e8,
            (t.close * 1e8).round() / 1e8,
            t.net,
            words(&t.comment)
        );
    }
    out
}

/// "2026-12-23" as the number of days since 1970.
pub fn day_number(s: &str) -> Option<i64> {
    let mut p = s.trim().split('-').map(|n| n.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    if p.next().is_some()
        || !(1970..3000).contains(&y)
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
    {
        return None;
    }
    let (yy, mm) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let (era, yoe) = (yy.div_euclid(400), yy.rem_euclid(400));
    let n = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * mm + 2) / 5 + d - 1 - 719_468;
    clock::iso(n * 86_400)
        .starts_with(&format!("{y:04}-{m:02}-{d:02}"))
        .then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(net: f64, buy: bool, comment: &str) -> Closed {
        Closed {
            position: 1,
            symbol: "XAUUSD".into(),
            buy,
            volume: 0.1,
            open: 1.0,
            close: 2.0,
            open_time: 0,
            close_time: 60,
            net,
            comment: comment.into(),
            deals: vec![],
        }
    }

    #[test]
    fn what_placed_a_trade_is_read_from_its_comment() {
        for (c, s) in [
            ("", 2),
            ("manual", 2),
            ("auto 7", 1),
            ("ST:gold", 1),
            ("Omegas Pulses 4203", 0),
            ("Omegas Pulses 4203 #2", 0),
            ("bkt-12", 0),
            ("bkt-x", 3),
            ("ab 1", 3),
            ("hello", 3),
        ] {
            assert_eq!(source(c), SOURCES[s], "{c}");
        }
    }

    #[test]
    fn the_total_is_of_what_is_listed() {
        let all = [t(10.0, true, ""), t(-4.0, false, "auto"), t(0.0, true, "")];
        let s = Sums::of(&all);
        assert_eq!(
            (s.count, s.won, s.lost, s.net, s.factor()),
            (3, 1, 1, 6.0, Some(2.5))
        );
        assert_eq!(s.words("today"), "3 closed trades today, 1 won (33%).");
        let f = Filter {
            result: "lost".into(),
            ..Filter::default()
        };
        assert!(f.any() && f.of(&all).len() == 1);
        assert_eq!(
            Filter {
                from: "By hand".into(),
                side: "buy".into(),
                ..Filter::default()
            }
            .of(&all)
            .len(),
            2
        );
        assert_eq!(Sums::of(&[]).words("today"), "No closed trades today.");
    }

    #[test]
    fn a_comment_cannot_run_in_a_spreadsheet() {
        let s = csv(&[t(1.5, true, "=1+\"x\"")]);
        assert!(s.ends_with(",1.50,\"'=1+\"\"x\"\"\"\r\n"), "{s}");
        assert!(s.contains("1970-01-01 00:01:00"), "{s}");
    }

    #[test]
    fn a_typed_day_is_a_real_one() {
        assert_eq!(day_number("1970-01-02"), Some(1));
        assert_eq!(day_number("2024-02-29"), Some(19_782));
        assert_eq!(day_number("2023-02-29"), None);
        assert_eq!(day_number("yesterday"), None);
    }
}
