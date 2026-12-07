//! Tidying what a speech recogniser wrote, before the assistant reads it.
//!
//! Offline recognisers punctuate, hyphenate and mishear in a few steady ways ("Buy gold 0.02." from Whisper,
//! "Add v-wap", "By gold" for "buy gold", "Celebit coin" for "sell bitcoin", "for hour" for "four hour").
//! `tidy_speech` repairs only those, and only with a context check, so that ordinary text passes through
//! unchanged apart from casing and punctuation. It never invents a number: a digit string comes only out of
//! digit words that were said ("three nine four zero" after stop, target, at, alert ... is 3940), and no
//! alias adds a digit or a number word except the timeframe "for hour" to "four hour".
//!
//! A request that mentions a rule is returned as typed (trimmed), because the rule text is kept verbatim.

/// Words that make a request look like a trade or chart request (used before the looser aliases).
const TRADE_WORDS: &[&str] = &[
    "buy", "sell", "short", "long", "alert", "notify", "ping", "remind", "show", "open", "pull",
    "bring", "switch", "go", "read", "close", "draw", "mark", "chart", "price", "stop", "target",
    "lots", "lot", "hourly", "daily", "weekly",
];

/// Markets by the names a person says (and the instruments the assistant knows).
const MARKETS: &[&str] = &[
    "gold", "bitcoin", "silver", "nasdaq", "dax", "oil", "euro", "cable", "aussie", "yen", "pound",
    "dollar", "sterling", "swissie", "loonie", "kiwi", "ether", "ethereum", "sp",
];

/// Words that come just before a price.
const PRICE_CUES: &[&str] = &[
    "stop",
    "loss",
    "target",
    "profit",
    "at",
    "alert",
    "above",
    "below",
    "hits",
    "hit",
    "reaches",
    "reach",
    "breaks",
    "under",
    "over",
    "price",
    "line",
    "support",
    "resistance",
    "level",
    "tp",
    "sl",
    "to",
    "than",
];

/// Words that make a request about a price level ("alert gold three nine five zero").
const ALERT_WORDS: &[&str] = &[
    "alert",
    "notify",
    "ping",
    "remind",
    "mark",
    "draw",
    "line",
    "level",
    "support",
    "resistance",
    "bookmark",
    "highlight",
];

/// Words that follow a number which is not a price.
const NOT_PRICE_AFTER: &[&str] = &[
    "lots", "lot", "percent", "pips", "pip", "pct", "%", "minute", "minutes", "min", "mins",
    "hour", "hours", "k",
];

/// Fixed rewrites of a phrase that is not English as it stands, so safe whatever the rest says.
const PHRASES: &[(&[&str], &[&str])] = &[
    (&["nas", "daq"], &["nasdaq"]),
    (&["nas", "dak"], &["nasdaq"]),
    (&["naz", "daq"], &["nasdaq"]),
    (&["naz", "dak"], &["nasdaq"]),
    (&["bit", "coin"], &["bitcoin"]),
    (&["bid", "coin"], &["bitcoin"]),
    (&["selbit", "coin"], &["sell", "bitcoin"]),
    (&["celebit", "coin"], &["sell", "bitcoin"]),
    (&["celeb", "coin"], &["sell", "bitcoin"]),
    (&["cellbit", "coin"], &["sell", "bitcoin"]),
    (&["for", "hour"], &["four", "hour"]),
    (&["fore", "hour"], &["four", "hour"]),
    (&["balling", "her"], &["bollinger"]),
    (&["bollinger", "ban"], &["bollinger", "bands"]),
    (&["bollinger", "bans"], &["bollinger", "bands"]),
    (&["v", "wap"], &["vwap"]),
];

/// Single words that are always one particular thing here.
const WORDS: &[(&str, &[&str])] = &[
    ("nasdak", &["nasdaq"]),
    ("nazdak", &["nasdaq"]),
    ("nasdac", &["nasdaq"]),
    ("nastik", &["nasdaq"]),
    ("nastic", &["nasdaq"]),
    ("nastick", &["nasdaq"]),
    ("nasdic", &["nasdaq"]),
    ("nazdic", &["nasdaq"]),
    ("ballinger", &["bollinger"]),
    ("bolinger", &["bollinger"]),
    ("ozzie", &["aussie"]),
    ("ozzy", &["aussie"]),
    ("goldstop", &["gold", "stop"]),
];

fn is_digit_word(t: &str) -> Option<char> {
    Some(match t {
        "zero" | "nought" | "naught" => '0',
        "one" => '1',
        "two" => '2',
        "three" => '3',
        "four" => '4',
        "five" => '5',
        "six" => '6',
        "seven" => '7',
        "eight" => '8',
        "nine" => '9',
        _ if t.len() == 1 && t.as_bytes()[0].is_ascii_digit() => t.chars().next()?,
        _ => return None,
    })
}

fn is_number_token(t: &str) -> bool {
    t.chars().any(|c| c.is_ascii_digit())
        || is_digit_word(t).is_some()
        || matches!(
            t,
            "ten"
                | "eleven"
                | "twelve"
                | "thirteen"
                | "fourteen"
                | "fifteen"
                | "sixteen"
                | "seventeen"
                | "eighteen"
                | "nineteen"
                | "twenty"
                | "thirty"
                | "forty"
                | "fifty"
                | "sixty"
                | "seventy"
                | "eighty"
                | "ninety"
                | "hundred"
                | "thousand"
                | "half"
        )
}

/// Lower case (when asked); punctuation to spaces except a point or comma between two digits; apostrophes dropped;
/// hyphens to spaces.
fn flatten(text: &str, lower: bool) -> String {
    let chars: Vec<char> = if lower {
        text.to_lowercase().chars().collect()
    } else {
        text.chars().collect()
    };
    let digit = |i: usize| chars.get(i).is_some_and(|c| c.is_ascii_digit());
    let mut out = String::with_capacity(chars.len());
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '\'' | '\u{2019}' => {}
            '.' | ',' if i > 0 && digit(i - 1) && digit(i + 1) => out.push(c),
            '.' | ',' | ';' | ':' | '!' | '?' | '"' | '(' | ')' | '-' | '\u{201c}' | '\u{201d}'
            | '\u{2013}' | '\u{2014}' | '$' | '\u{a3}' | '\u{20ac}' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

/// Three or more single letters in a row ("e m a", "r s i") are one word ("ema").
fn join_letters(toks: Vec<String>) -> Vec<String> {
    let single = |t: &str| t.chars().count() == 1 && t.chars().all(|c| c.is_ascii_alphabetic());
    let mut out: Vec<String> = Vec::new();
    let mut run: Vec<String> = Vec::new();
    let flush = |run: &mut Vec<String>, out: &mut Vec<String>| {
        if run.len() >= 3 {
            out.push(run.concat());
        } else {
            out.append(run);
        }
        run.clear();
    };
    for t in toks {
        if single(&t) {
            run.push(t);
        } else {
            flush(&mut run, &mut out);
            out.push(t);
        }
    }
    flush(&mut run, &mut out);
    out
}

fn apply_phrases(toks: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    'next: while i < toks.len() {
        for (from, to) in PHRASES {
            if i + from.len() <= toks.len()
                && toks[i..i + from.len()]
                    .iter()
                    .map(String::as_str)
                    .eq(from.iter().copied())
            {
                out.extend(to.iter().map(|s| s.to_string()));
                i += from.len();
                continue 'next;
            }
        }
        if let Some((_, to)) = WORDS.iter().find(|(w, _)| *w == toks[i]) {
            out.extend(to.iter().map(|s| s.to_string()));
        } else {
            out.push(toks[i].clone());
        }
        i += 1;
    }
    out
}

/// The aliases that need the rest of the request to say it is a trade or chart request.
fn apply_context(toks: Vec<String>) -> Vec<String> {
    let t = |v: &[String], i: usize| v.get(i).map(String::as_str).unwrap_or("").to_string();
    let mut v = toks;
    // The order verb at the start ("by gold", "bye, bitcoin", "cell gold"), or after "to" ("I want to by gold").
    // What follows the verb: a market, a number, "lot(s)", with "the" or "a" allowed in between.
    let market_after = |v: &[String], i: usize| {
        let mut k = i + 1;
        if matches!(t(v, k).as_str(), "the" | "a") {
            k += 1;
        }
        let w = t(v, k);
        MARKETS.contains(&w.as_str()) || is_number_token(&w) || matches!(w.as_str(), "lot" | "lots")
    };
    for i in 0..v.len() {
        let w = t(&v, i);
        let lead = i == 0
            || (i == 1 && matches!(t(&v, 0).as_str(), "i" | "please" | "to"))
            || (i >= 1 && t(&v, i - 1) == "to");
        if lead && matches!(w.as_str(), "by" | "bye" | "bi") && market_after(&v, i) {
            v[i] = "buy".to_string();
        } else if lead && matches!(w.as_str(), "cell" | "sale" | "sail") && market_after(&v, i) {
            v[i] = "sell".to_string();
        }
    }
    let trade = v.iter().any(|w| TRADE_WORDS.contains(&w.as_str()));
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let w = v[i].as_str();
        let prev = if i > 0 { v[i - 1].as_str() } else { "" };
        let next = v.get(i + 1).map(String::as_str).unwrap_or("");
        // "the coin", "at coin", "it coin" for bitcoin, in a request that is about trading.
        if trade && next == "coin" && matches!(w, "the" | "at" | "it" | "but" | "a") {
            out.push("bitcoin".to_string());
            i += 2;
            continue;
        }
        // "fifteen men" for "fifteen min": only straight after a number.
        if matches!(w, "men" | "mint" | "mints") && is_number_token(prev) {
            out.push(
                if w == "men" || w == "mint" {
                    "min"
                } else {
                    "mins"
                }
                .to_string(),
            );
            i += 1;
            continue;
        }
        // "goal" for "gold", beside a word that makes it a market.
        if w == "goal"
            && (matches!(prev, "buy" | "sell" | "open" | "show" | "short" | "long")
                || matches!(
                    next,
                    "doing" | "price" | "chart" | "hourly" | "daily" | "weekly" | "now" | "today"
                ))
        {
            out.push("gold".to_string());
            i += 1;
            continue;
        }
        out.push(v[i].clone());
        i += 1;
    }
    out
}

/// "three nine four zero" after a price cue is 3940 (four to six digits, no leading zero, optional "point" and
/// one or two more digits). The digits come only from the digit words that were said.
fn digit_prices(toks: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let mut j = i;
        while j < toks.len() && is_digit_word(&toks[j]).is_some() {
            j += 1;
        }
        let run = j - i;
        let cue = i > 0
            && (PRICE_CUES.contains(&toks[i - 1].as_str())
                || (MARKETS.contains(&toks[i - 1].as_str())
                    && toks[..i - 1]
                        .iter()
                        .any(|t| ALERT_WORDS.contains(&t.as_str()))));
        let words_only = toks[i..j].iter().any(|t| t.len() > 1); // a run of "3 9 4 0" digits is read as it stands only when spoken words are in it
        let first_ok = run > 0 && is_digit_word(&toks[i]) != Some('0');
        if (4..=6).contains(&run) && cue && first_ok && words_only {
            let mut s: String = toks[i..j].iter().filter_map(|t| is_digit_word(t)).collect();
            let mut end = j;
            if toks.get(j).map(String::as_str) == Some("point") {
                let mut k = j + 1;
                let mut dec = String::new();
                while k < toks.len() && dec.len() < 2 && is_digit_word(&toks[k]).is_some() {
                    dec.push(is_digit_word(&toks[k]).unwrap_or('0'));
                    k += 1;
                }
                if !dec.is_empty() {
                    s = format!("{s}.{dec}");
                    end = k;
                }
            }
            let after = toks.get(end).map(String::as_str).unwrap_or("");
            if !NOT_PRICE_AFTER.contains(&after) {
                out.push(s);
                i = end;
                continue;
            }
        }
        if run == 0 {
            out.push(toks[i].clone());
            i += 1;
        } else {
            out.extend(toks[i..j].iter().cloned());
            i = j;
        }
    }
    out
}

fn mentions_rule(text: &str) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphabetic())
        .any(|w| w == "rule" || w == "rules")
}

/// What was said, written the way the assistant reads it. See the module comment.
pub fn tidy_speech(text: &str) -> String {
    let trimmed = text.trim();
    if mentions_rule(trimmed) {
        return trimmed.to_string();
    }
    let toks: Vec<String> = flatten(trimmed, true)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let plain = toks.join(" ");
    let toks = join_letters(toks);
    let toks = apply_phrases(apply_phrases(toks)); // twice: a single-word fix can complete a phrase ("ballinger bans")
    let toks = apply_context(toks);
    let repaired = digit_prices(toks).join(" ");
    // Nothing needed repairing: keep the words as typed, capitals included (the text of a rule is kept
    // verbatim); the reader lower-cases for itself.
    if repaired == plain {
        flatten(trimmed, false)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        repaired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn low(s: &str) -> String {
        tidy_speech(s).to_lowercase()
    }

    #[test]
    fn capitals_are_kept_when_nothing_is_repaired() {
        assert_eq!(
            tidy_speech("Never risk more than 1% on a trade."),
            "Never risk more than 1% on a trade"
        );
        assert_eq!(
            tidy_speech("Stop for the day after three losses"),
            "Stop for the day after three losses"
        );
        assert_eq!(tidy_speech("Buy gold 0.02."), "Buy gold 0.02");
        assert_eq!(tidy_speech("By gold"), "buy gold");
    }

    #[test]
    fn punctuation_hyphens_letters_and_case() {
        assert_eq!(low("Buy gold 0.02."), "buy gold 0.02");
        assert_eq!(low("Add E.M.A. twenty one"), "add ema twenty one");
        assert_eq!(low("Add v-wap"), "add vwap");
        assert_eq!(low("add e-m-a-21"), "add ema 21");
        assert_eq!(low("turn on r s i"), "turn on rsi");
        assert_eq!(
            low("\"Alert me at 3,950.5, please!\""),
            "alert me at 3,950.5 please"
        );
        assert_eq!(low("Sell BTC stop $66,000"), "sell btc stop 66,000");
        assert_eq!(low("what's gold doing?"), "whats gold doing");
        assert_eq!(low("thirty-nine hundred"), "thirty nine hundred");
        assert_eq!(low("s&p 500 hourly"), "s&p 500 hourly");
    }

    #[test]
    fn a_rule_is_left_as_typed() {
        assert_eq!(
            tidy_speech("  Make a rule: never risk more than 1%. "),
            "Make a rule: never risk more than 1%."
        );
    }

    #[test]
    fn order_verbs_and_instruments() {
        assert_eq!(
            low("By gold stop 3,940 target 3,960"),
            "buy gold stop 3,940 target 3,960"
        );
        assert_eq!(low("Bye, gold"), "buy gold");
        assert_eq!(low("by two lots of gold"), "buy two lots of gold");
        assert_eq!(low("I want to by gold"), "i want to buy gold");
        assert_eq!(low("Cell gold 0.1 lots"), "sell gold 0.1 lots");
        assert_eq!(low("Celebit coin"), "sell bitcoin");
        assert_eq!(low("Selbit coin 0.01 lots"), "sell bitcoin 0.01 lots");
        assert_eq!(
            low("show me bit coin on the hourly"),
            "show me bitcoin on the hourly"
        );
        assert_eq!(
            low("Notify me when the coin goes over 70,000."),
            "notify me when bitcoin goes over 70,000"
        );
        assert_eq!(low("open the Nastik daily"), "open the nasdaq daily");
        assert_eq!(low("nas daq 30 minute"), "nasdaq 30 minute");
        assert_eq!(low("pull up silver for hour"), "pull up silver four hour");
        assert_eq!(
            low("pull up bitcoin 15 men please"),
            "pull up bitcoin 15 min please"
        );
        assert_eq!(low("what is goal doing"), "what is gold doing");
        assert_eq!(low("add Ballinger bans"), "add bollinger bands");
    }

    #[test]
    fn ordinary_words_are_left_alone() {
        for s in [
            "stand by for news",
            "by the way",
            "bye",
            "by",
            "sell gold",
            "buy gold",
            "he sat by the coin",
            "the coin is small",
            "a lot of men",
            "what is the goal",
            "cell phone",
            "by the way",
            "have a lot of gold",
            "open gold",
            "show positions",
        ] {
            assert_eq!(low(s), s.to_lowercase(), "{s}");
        }
        // "by" or "cell" at the start without a market after it is not an order.
        assert_eq!(low("by tomorrow"), "by tomorrow");
        assert_eq!(low("cell phone signal"), "cell phone signal");
    }

    #[test]
    fn digit_by_digit_prices() {
        assert_eq!(
            low("buy gold stop three nine four zero"),
            "buy gold stop 3940"
        );
        assert_eq!(
            low("alert gold three nine five zero point five"),
            "alert gold 3950.5"
        );
        assert_eq!(
            low("alert me when gold hits four zero zero zero"),
            "alert me when gold hits 4000"
        );
        assert_eq!(
            low("buy gold target three nine six zero stop three nine four zero"),
            "buy gold target 3960 stop 3940"
        );
        assert_eq!(
            low("draw a line at three nine five zero"),
            "draw a line at 3950"
        );
        // Not a price: no cue before, a unit after, a leading zero, too few digits, a decimal lot size.
        assert_eq!(
            low("gold three nine four zero"),
            "gold three nine four zero"
        );
        assert_eq!(
            low("buy gold zero point zero two lots"),
            "buy gold zero point zero two lots"
        );
        assert_eq!(
            low("stop zero three nine four"),
            "stop zero three nine four"
        );
        assert_eq!(low("stop four zero zero"), "stop four zero zero");
        assert_eq!(
            low("buy gold at three nine four zero lots"),
            "buy gold at three nine four zero lots"
        );
    }

    /// Digit characters and number words in a text, as a sorted list.
    fn numbers_in(s: &str) -> Vec<String> {
        let mut v: Vec<String> = flatten(s, true)
            .split_whitespace()
            .filter(|t| is_number_token(t))
            .map(str::to_string)
            .collect();
        v.sort();
        v
    }

    /// The digits of every run of digit words in a text ("three nine four zero" gives "3940"), so a digit string
    /// in the output can be traced to words that were said.
    fn spoken_digits(s: &str) -> String {
        flatten(s, true)
            .split_whitespace()
            .map(|t| is_digit_word(t).unwrap_or(' '))
            .collect()
    }

    #[test]
    fn tidying_never_invents_a_number() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("assistant_cases.json"))
                .expect("the cases file is JSON");
        let mut checked = 0;
        for c in &cases {
            let say = c["say"].as_str().unwrap();
            let out = tidy_speech(say);
            // Every number in the output was in the input (the one allowed new word is "four" from "for hour").
            let have = numbers_in(say);
            let mut pool = have.clone();
            for n in numbers_in(&out) {
                match pool.iter().position(|p| *p == n) {
                    Some(k) => {
                        pool.remove(k);
                    }
                    None => assert!(
                        (n == "four" && say.to_lowercase().contains("for hour"))
                            || spoken_digits(say).contains(n.split('.').next().unwrap_or("")),
                        "{say:?} became {out:?}: new number {n}"
                    ),
                }
            }
            checked += 1;
        }
        assert!(checked >= 150);
        // Digit runs: the output digits are exactly the digit words that were said, in order.
        for (said, digits) in [
            ("stop three nine four zero", "3940"),
            ("target four zero five five point two five", "4055.25"),
        ] {
            let out = tidy_speech(said);
            assert!(out.ends_with(digits), "{out}");
        }
        // Mishearings never add a digit.
        for said in [
            "by gold",
            "Celebit coin",
            "for hour",
            "the coin",
            "nastik",
            "15 men",
        ] {
            let out = tidy_speech(said);
            assert_eq!(
                out.chars().filter(|c| c.is_ascii_digit()).count(),
                said.chars().filter(|c| c.is_ascii_digit()).count(),
                "{said}"
            );
        }
    }

    #[test]
    fn the_reader_sees_the_tidied_text() {
        use crate::assistant::{AppAction, Reading, read_request};
        match read_request("By gold stop three nine four zero.") {
            Reading::Action {
                action: AppAction::PrepareOrder { sl, .. },
                ..
            } => assert_eq!(sl, Some(3940.0)),
            other => panic!("{other:?}"),
        }
        // The labelled set once held this one as "ask which price"; read as digits it is a plain alert.
        match read_request("ok so can you put an alert on gold at three nine five zero") {
            Reading::Action {
                action: AppAction::SetAlert { price, symbol, .. },
                ..
            } => {
                assert_eq!(price, 3950.0);
                assert_eq!(symbol.as_deref(), Some("XAUUSD"));
            }
            other => panic!("{other:?}"),
        }
        match read_request("Buy gold 0.02.") {
            Reading::Action {
                action: AppAction::PrepareOrder { lots, .. },
                ..
            } => assert_eq!(lots, Some(0.02)),
            other => panic!("{other:?}"),
        }
    }
}
