//! Rules written in plain English, read into rulebook [`Rule`]s by keywords.
//!
//! "Stop me for the day after two losses in a row. Never risk more than 1% a
//! trade." becomes two rules. This is the reader that runs first and needs no
//! model: it only accepts a sentence when it finds the rule's words and the
//! number that goes with it, and hands back every sentence it could not read
//! so the owner can deal with those. Nothing here saves a rule: the caller
//! shows what was read and the owner confirms.
use serde::Serialize;

/// The sentences of `text`. A full stop ends one only before a space or the end, so "1.5%" stays whole.
pub(crate) fn sentences(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in text.char_indices() {
        let ends = matches!(c, ';' | '\n' | '!')
            || (c == '.' && bytes.get(i + 1).map_or(true, |n| n.is_ascii_whitespace()));
        if ends {
            out.push(&text[start..i]);
            start = i + c.len_utf8();
        }
    }
    out.push(&text[start..]);
    out.into_iter()
        .map(str::trim)
        .filter(|s| s.len() > 3)
        .collect()
}

// ---------------------------------------------------------------------------
// The general reader: sentences into `rulebook::Rule`s, by keywords.
//
// One sentence gives at most ONE rule. A rule is only produced when the
// sentence has the rule's words AND its number (where the metric takes one),
// every number in the rule is in the sentence (`numbers_come_from`), and the
// rule passes `Rule::validate`. Anything else is handed back as unread.
// ---------------------------------------------------------------------------
use crate::rulebook::{self, Action, Event, Hours, Limit, Metric, Rule, When, Who, Window, Zone};

mod fill;
pub use fill::fill_rule;
mod chain;
pub(crate) use chain::{ChainRead, read_chain};

/// One sentence, the rule read from it, and the fixed read-back (`describe`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReadRule {
    pub sentence: String,
    pub rule: Rule,
    pub text: String,
}

/// What a block of text came to: the rules found and the sentences left over, as typed.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct BookReading {
    pub rules: Vec<ReadRule>,
    pub unread: Vec<String>,
}

pub(crate) const MARKETS: &[(&str, &str)] = &[
    ("gold", "XAUUSD"),
    ("xau", "XAUUSD"),
    ("xauusd", "XAUUSD"),
    ("bitcoin", "BTCUSD"),
    ("btc", "BTCUSD"),
    ("btcusd", "BTCUSD"),
    ("nasdaq", "NAS100"),
    ("nas100", "NAS100"),
    ("nas", "NAS100"),
    ("us100", "NAS100"),
    ("ustec", "NAS100"),
    ("dax", "GER40"),
    ("ger40", "GER40"),
    ("s&p", "SP500"),
    ("s&p500", "SP500"),
    ("sp500", "SP500"),
    ("us500", "SP500"),
];

const DAY_NAMES: &[(&str, u8)] = &[
    ("monday", 1),
    ("mondays", 1),
    ("mon", 1),
    ("tuesday", 2),
    ("tuesdays", 2),
    ("tue", 2),
    ("tues", 2),
    ("wednesday", 3),
    ("wednesdays", 3),
    ("wed", 3),
    ("thursday", 4),
    ("thursdays", 4),
    ("thu", 4),
    ("thur", 4),
    ("thurs", 4),
    ("friday", 5),
    ("fridays", 5),
    ("fri", 5),
    ("saturday", 6),
    ("saturdays", 6),
    ("sunday", 7),
    ("sundays", 7),
];

/// Things the app cannot check: a sentence with one of these stems is never turned into a rule.
const UNCHECKABLE: &[&str] = &[
    "tired",
    "angry",
    "emotion",
    "feel",
    "mood",
    "revenge",
    "fomo",
    "gut",
    "patien",
    "disciplin",
    "trust",
    "conviction",
    "greed",
    "stress",
    "setup",
    "a+",
];

fn day_num(t: &str) -> Option<u8> {
    DAY_NAMES.iter().find(|(n, _)| *n == t).map(|(_, d)| *d)
}

fn small_word(t: &str) -> Option<f64> {
    Some(match t {
        "zero" | "nought" | "naught" | "nil" => 0.0,
        "one" => 1.0,
        "two" => 2.0,
        "three" => 3.0,
        "four" => 4.0,
        "five" => 5.0,
        "six" => 6.0,
        "seven" => 7.0,
        "eight" => 8.0,
        "nine" => 9.0,
        "ten" => 10.0,
        "eleven" => 11.0,
        "twelve" => 12.0,
        "thirteen" => 13.0,
        "fourteen" => 14.0,
        "fifteen" => 15.0,
        "sixteen" => 16.0,
        "seventeen" => 17.0,
        "eighteen" => 18.0,
        "nineteen" => 19.0,
        _ => return None,
    })
}

fn tens_word(t: &str) -> Option<f64> {
    Some(match t {
        "twenty" => 20.0,
        "thirty" => 30.0,
        "forty" => 40.0,
        "fifty" => 50.0,
        "sixty" => 60.0,
        "seventy" => 70.0,
        "eighty" => 80.0,
        "ninety" => 90.0,
        _ => return None,
    })
}

fn word_value(t: &str) -> Option<f64> {
    small_word(t).or_else(|| tens_word(t)).or(match t {
        "half" => Some(0.5),
        "quarter" => Some(0.25),
        "twice" => Some(2.0),
        _ => None,
    })
}

fn digit_of(t: &str) -> Option<char> {
    if let Some(v) = small_word(t) {
        if v <= 9.0 {
            return char::from_digit(v as u32, 10);
        }
    }
    let mut c = t.chars();
    match (c.next(), c.next()) {
        (Some(d), None) if d.is_ascii_digit() => Some(d),
        _ => None,
    }
}

fn ampm(t: &str) -> Option<bool> {
    match t {
        "am" | "a.m" => Some(false),
        "pm" | "p.m" => Some(true),
        _ => None,
    }
}

/// Minutes into the day for hour `h` and minute `m`; `pm` Some means a 12-hour clock.
fn clock_min(h: u32, m: u32, pm: Option<bool>) -> Option<u32> {
    if m > 59 {
        return None;
    }
    match pm {
        Some(p) => {
            if (1..=12).contains(&h) {
                Some(((h % 12) + if p { 12 } else { 0 }) * 60 + m)
            } else {
                None
            }
        }
        None => {
            if h <= 23 {
                Some(h * 60 + m)
            } else {
                None
            }
        }
    }
}

fn unit_mult(u: &str) -> Option<f64> {
    if u.starts_with("min") {
        Some(1.0)
    } else if matches!(u, "hour" | "hours" | "hr" | "hrs" | "h") {
        Some(60.0)
    } else {
        None
    }
}

fn push_tok(cur: &mut String, out: &mut Vec<String>) {
    let t = cur.trim_end_matches(['.', ':']);
    let t = if t.starts_with('.') && !t.chars().nth(1).is_some_and(|c| c.is_ascii_digit()) {
        t.trim_start_matches('.')
    } else {
        t
    };
    if !t.is_empty() {
        out.push(t.to_string());
    }
    cur.clear();
}

/// Lower-case words; apostrophes dropped ("don't" is "dont"), "%" and currency signs on their own,
/// "monday-friday" as "monday to friday", other hyphens as spaces.
fn raw_tokens(sentence: &str) -> Vec<String> {
    let lower = sentence
        .to_lowercase()
        .replace(['\u{2019}', '\''], "")
        .replace("s/l", " stop loss ");
    let mut out: Vec<String> = Vec::new();
    for chunk in lower.split_whitespace() {
        if let Some((a, b)) = chunk.split_once('-') {
            let (a, b) = (
                a.trim_matches(|c: char| !c.is_alphanumeric()),
                b.trim_matches(|c: char| !c.is_alphanumeric()),
            );
            if day_num(a).is_some() && day_num(b).is_some() {
                out.extend([a.to_string(), "to".to_string(), b.to_string()]);
                continue;
            }
        }
        let mut cur = String::new();
        for c in chunk.chars() {
            match c {
                '%' | '$' | '\u{a3}' | '\u{20ac}' => {
                    push_tok(&mut cur, &mut out);
                    out.push(c.to_string());
                }
                ',' | ';' | '(' | ')' | '"' | '?' | '!' | '-' | '/' | '=' | '*' | '[' | ']'
                | '\u{201c}' | '\u{201d}' => push_tok(&mut cur, &mut out),
                _ => cur.push(c),
            }
        }
        push_tok(&mut cur, &mut out);
    }
    out
}

/// Common typos and shorthand, token for token ("stoploss" is "stop loss", "tp" is "take profit"). A small fixed table:
/// nothing is guessed from how a word looks.
const TYPOS: &[(&str, &[&str])] = &[
    ("stoploss", &["stop", "loss"]),
    ("stoplosses", &["stop", "losses"]),
    ("tp", &["take", "profit"]),
    ("lotsize", &["lot", "size"]),
    ("loosing", &["losing"]),
    ("precent", &["percent"]),
    ("percnt", &["percent"]),
    ("perecent", &["percent"]),
    ("maximun", &["maximum"]),
    ("minimun", &["minimum"]),
    ("minumum", &["minimum"]),
    ("tradeing", &["trading"]),
    ("positon", &["position"]),
    ("positons", &["positions"]),
];

/// Words that add nothing to a rule ("i want to", "make sure", "no exceptions"): left out before reading. Longest first.
const FILLERS: &[&[&str]] = &[
    &["make", "sure", "that"],
    &["make", "sure"],
    &["i", "want", "to"],
    &["i", "would", "like", "to"],
    &["id", "like", "to"],
    &["i", "wanna"],
    &["please"],
    &["no", "exceptions"],
    &["without", "exception"],
    &["no", "matter", "what"],
    &["at", "all", "times"],
    &["ever"],
];

/// Words that make a sentence a wish, a habit or a guess rather than a rule: it is never turned into one.
const HEDGES: &[&str] = &[
    "maybe",
    "perhaps",
    "might",
    "wonder",
    "think",
    "suppose",
    "guess",
    "probably",
    "hope",
    "hopefully",
    "wish",
    "ideally",
    "try",
    "trying",
    "aim",
    "aiming",
    "usually",
    "often",
    "sometimes",
    "generally",
    "normally",
    "typically",
    "mostly",
    "tend",
    "preferably",
];

/// A sentence that opens like a question is a question, with or without the mark.
const QUESTION_OPENERS: &[&str] = &[
    "should", "what", "whats", "why", "how", "hows", "which", "would", "could", "can", "does",
    "is", "are", "will", "whether",
];

/// Joins that start a second rule in a run-on sentence; plain "and" is not one (it also joins the parts of one rule).
const CLAUSE_BREAKS: &[&str] = &[
    " and then also ",
    " and then ",
    " and also ",
    " then also ",
    " then ",
    " also ",
];

/// Words that open a condition ("when volatility is high", "unless ..."). Everything after the first one must be words the rule
/// has mapped (`COND_BASE` plus the words of its own metric's group), else the sentence is left unread: a rule that
/// silently ignores its condition is worse than no rule.
const COND_MARKERS: &[&str] = &[
    "when",
    "whenever",
    "if",
    "unless",
    "while",
    "whilst",
    "during",
    "once",
    "provided",
    "except",
    "excluding",
    "besides",
];

/// Words that carry no condition of their own: grammar, trading verbs, units, comparisons, days and clock words.
const COND_BASE: &[&str] = &[
    "the",
    "a",
    "an",
    "i",
    "im",
    "ive",
    "ill",
    "my",
    "me",
    "we",
    "you",
    "is",
    "am",
    "are",
    "be",
    "it",
    "its",
    "there",
    "this",
    "that",
    "of",
    "to",
    "on",
    "in",
    "at",
    "for",
    "and",
    "or",
    "than",
    "more",
    "less",
    "over",
    "under",
    "above",
    "below",
    "within",
    "from",
    "by",
    "with",
    "no",
    "not",
    "never",
    "dont",
    "do",
    "does",
    "only",
    "just",
    "stop",
    "stops",
    "stopped",
    "trading",
    "trade",
    "trades",
    "entry",
    "entries",
    "enter",
    "take",
    "taking",
    "day",
    "days",
    "week",
    "today",
    "tomorrow",
    "row",
    "then",
    "also",
    "done",
    "finished",
    "rest",
    "off",
    "out",
    "minutes",
    "minute",
    "mins",
    "min",
    "hours",
    "hour",
    "hrs",
    "hr",
    "half",
    "pause",
    "wait",
    "break",
    "sit",
    "cool",
    "away",
    "walk",
    "step",
    "time",
    "times",
    "per",
    "cent",
    "percent",
    "pct",
    "%",
    "$",
    "\u{a3}",
    "\u{20ac}",
    "account",
    "open",
    "positions",
    "position",
    "all",
    "any",
    "every",
    "each",
    "same",
    "market",
    "markets",
    "pair",
    "symbol",
    "ok",
    "go",
    "goes",
    "am",
    "pm",
    "point",
    "between",
    "till",
    "until",
    "noon",
    "midday",
    "midnight",
    "weekday",
    "weekdays",
    "weekend",
    "weekends",
    "london",
    "uk",
    "utc",
    "gmt",
    "ny",
    "nyc",
    "est",
    "new",
    "york",
    "much",
    "many",
    "one",
];
const COND_LOSS: &[&str] = &[
    "loss",
    "losses",
    "lose",
    "loses",
    "lost",
    "losing",
    "loser",
    "losers",
    "straight",
    "consecutive",
    "back",
];
const COND_PNL: &[&str] = &[
    "down", "falls", "fall", "fallen", "drop", "dropped", "drawdown", "draws", "draw", "peak",
];
const COND_WIN: &[&str] = &["win", "wins", "won", "winning", "winner", "winners"];
const COND_SPREAD: &[&str] = &[
    "spread",
    "spreads",
    "pip",
    "pips",
    "wider",
    "exceeds",
    "exceed",
    "exceeding",
    "greater",
    "higher",
];
const COND_NEWS: &[&str] = &[
    "news",
    "high",
    "impact",
    "red",
    "folder",
    "book",
    "calendar",
    "either",
    "side",
    "before",
    "after",
    "around",
    "all",
    "any",
    "medium",
    "low",
    "scheduled",
];
const COND_SESSION: &[&str] = &[
    "session", "open", "opens", "opening", "market", "first", "after", "london", "ny", "new",
    "york", "asia", "asian",
];
const COND_TREND: &[&str] = &[
    "trend", "trends", "counter", "h1", "h4", "d1", "daily", "hourly", "against", "follow",
    "follows",
];
const COND_STOP: &[&str] = &[
    "loss", "sl", "has", "have", "had", "set", "needs", "need", "needed",
];
const COND_ADD: &[&str] = &[
    "add",
    "adding",
    "average",
    "averaging",
    "double",
    "doubling",
    "stack",
    "stacking",
    "pyramid",
    "underwater",
    "red",
];

/// The extra words a rule on `m` may have in its condition: the ones its own measure maps.
fn cond_groups(m: Metric) -> Vec<&'static [&'static str]> {
    use Metric::*;
    match m {
        LossesDay | LossStreak | MinutesSinceLoss | MinutesSinceLossSymbol => vec![COND_LOSS],
        WinStreak => vec![COND_WIN],
        DayPnlPct | WeekPnlPct | DrawdownPct => vec![COND_LOSS, COND_PNL],
        SpreadPips => vec![COND_SPREAD],
        MinutesToNews | MinutesToAllNews => vec![COND_NEWS],
        SessionOpenWait => vec![COND_SESSION],
        WithTrend => vec![COND_TREND],
        HasStop | StopFurther | StopRemoved => vec![COND_STOP],
        AddToLoser => vec![COND_ADD, COND_LOSS],
        _ => vec![],
    }
}

/// True when the sentence has a condition clause with a word the rule does not map ("when volatility is high").
fn condition_unmapped(sc: &Scan, m: Metric) -> bool {
    let Some(at) = sc
        .toks
        .iter()
        .position(|t| COND_MARKERS.contains(&t.as_str()))
    else {
        return false;
    };
    let groups = cond_groups(m);
    sc.toks[at + 1..].iter().any(|t| {
        let t = t.as_str();
        let ok = t
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '.')
            || COND_MARKERS.contains(&t)
            || COND_BASE.contains(&t)
            || groups.iter().any(|g| g.contains(&t))
            || word_value(t).is_some()
            || day_num(t).is_some()
            || MARKETS.iter().any(|(w, _)| *w == t);
        !ok
    })
}

/// The words of a sentence with fillers left out and typos fixed.
fn tokens(sentence: &str) -> Vec<String> {
    let toks = raw_tokens(sentence);
    let mut out: Vec<String> = Vec::with_capacity(toks.len());
    let mut i = 0;
    'next: while i < toks.len() {
        for f in FILLERS {
            if i + f.len() <= toks.len() && f.iter().zip(&toks[i..]).all(|(a, b)| *a == b.as_str())
            {
                i += f.len();
                continue 'next;
            }
        }
        match TYPOS.iter().find(|(from, _)| *from == toks[i].as_str()) {
            Some((_, to)) => out.extend(to.iter().map(|t| t.to_string())),
            None => out.push(toks[i].clone()),
        }
        i += 1;
    }
    out
}

#[derive(Debug, Clone)]
struct Num {
    v: f64,
    unit: String,
}

/// A sentence taken apart: words, numbers (digits and number words), clock times, "1:2" ratios.
struct Scan {
    toks: Vec<String>,
    s: String,
    nums: Vec<Num>,
    times: Vec<u32>,
    ratios: Vec<(f64, f64)>,
    bad: bool,
}

/// With `consume`, the digits inside clock times and ratios are left out of `nums` (they are not limits);
/// without it every digit group is kept, which is what the anti-guess check wants.
fn scan(sentence: &str, consume: bool) -> Scan {
    let toks = tokens(sentence);
    let n = toks.len();
    let nx = |k: usize| toks.get(k).map(String::as_str).unwrap_or("");
    let mut used = vec![false; n];
    let (mut times, mut ratios, mut bad) = (Vec::new(), Vec::new(), false);
    for i in 0..n {
        let t = nx(i);
        if matches!(t, "noon" | "midday") {
            times.push(720);
            used[i] = true;
            if i > 0 && nx(i - 1) == "12" {
                used[i - 1] = true;
            }
            continue;
        }
        if t == "midnight" {
            times.push(0);
            used[i] = true;
            continue;
        }
        if !t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        let end = t
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ':'))
            .unwrap_or(t.len());
        let (body, suffix) = t.split_at(end);
        let own = ampm(suffix);
        let next = if suffix.is_empty() {
            ampm(nx(i + 1))
        } else {
            None
        };
        let pm = own.or(next);
        if !suffix.is_empty() && own.is_none() {
            if body.contains(':') {
                bad = true;
            }
            continue;
        }
        if let Some((a, b)) = body.split_once(':') {
            let digits = |x: &str| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit());
            let b = b.trim_end_matches('.');
            if !digits(a) || b.is_empty() || !b.chars().all(|c| c.is_ascii_digit() || c == '.') {
                bad = true;
                continue;
            }
            if a.len() <= 2 && b.len() == 2 && digits(b) {
                match clock_min(a.parse().unwrap_or(99), b.parse().unwrap_or(99), pm) {
                    Some(m) => {
                        times.push(m);
                        used[i] = true;
                        if next.is_some() {
                            used[i + 1] = true;
                        }
                    }
                    None => bad = true,
                }
            } else if pm.is_none() {
                match (a.parse::<f64>(), b.parse::<f64>()) {
                    (Ok(x), Ok(y)) if x > 0.0 && y > 0.0 => {
                        ratios.push((x, y));
                        used[i] = true;
                    }
                    _ => bad = true,
                }
            } else {
                bad = true;
            }
        } else if let Some(p) = pm {
            let body = body.trim_end_matches('.');
            let (h, m) = match body.split_once('.') {
                Some((h, m)) if m.len() == 2 => (h, m),
                Some(_) => {
                    bad = true;
                    continue;
                }
                None => (body, "0"),
            };
            if h.is_empty()
                || !h.chars().all(|c| c.is_ascii_digit())
                || !m.chars().all(|c| c.is_ascii_digit())
            {
                bad = true;
                continue;
            }
            match clock_min(h.parse().unwrap_or(99), m.parse().unwrap_or(99), Some(p)) {
                Some(mm) => {
                    times.push(mm);
                    used[i] = true;
                    if next.is_some() {
                        used[i + 1] = true;
                    }
                }
                None => bad = true,
            }
        }
    }
    let mut nums: Vec<Num> = Vec::new();
    let mut i = 0;
    while i < n {
        let t = nx(i);
        if used[i] {
            if !consume {
                for g in t.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
                    if let Ok(v) = g.trim_matches('.').parse::<f64>() {
                        nums.push(Num {
                            v,
                            unit: String::new(),
                        });
                    }
                }
            }
            i += 1;
            continue;
        }
        let first = t.chars().next().unwrap_or(' ');
        if first.is_ascii_digit()
            || (first == '.' && t.chars().nth(1).is_some_and(|c| c.is_ascii_digit()))
        {
            let end = t
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(t.len());
            let (body, suffix) = t.split_at(end);
            match body.trim_end_matches('.').parse::<f64>() {
                Ok(mut v) => {
                    let mut skip = 0;
                    if suffix.is_empty()
                        && nx(i + 1) == "and"
                        && nx(i + 2) == "a"
                        && nx(i + 3) == "half"
                    {
                        v += 0.5;
                        skip = 3;
                    }
                    let unit = if suffix.is_empty() {
                        nx(i + 1 + skip).to_string()
                    } else {
                        suffix.to_string()
                    };
                    nums.push(Num { v, unit });
                    i += 1 + skip;
                }
                Err(_) => {
                    bad = true;
                    i += 1;
                }
            }
            continue;
        }
        // "an hour", "an hour and a half"
        if (t == "an" || t == "a") && matches!(nx(i + 1), "hour" | "hours") {
            let (v, skip) = if nx(i + 2) == "and" && nx(i + 3) == "a" && nx(i + 4) == "half" {
                (1.5, 4)
            } else {
                (1.0, 1)
            };
            nums.push(Num {
                v,
                unit: "hour".into(),
            });
            i += 1 + skip;
            continue;
        }
        if t == "one"
            && matches!(
                nx(i + 1),
                "market"
                    | "markets"
                    | "symbol"
                    | "pair"
                    | "instrument"
                    | "time"
                    | "of"
                    | "another"
                    | "other"
            )
        {
            i += 1;
            continue;
        }
        // "half an hour"
        if t == "half" && matches!(nx(i + 1), "an" | "a") && matches!(nx(i + 2), "hour" | "hours") {
            nums.push(Num {
                v: 0.5,
                unit: "hour".into(),
            });
            i += 3;
            continue;
        }
        if let Some(mut v) = word_value(t) {
            let mut end = i;
            if tens_word(t).is_some() {
                if let Some(o) = small_word(nx(i + 1)).filter(|o| (1.0..=9.0).contains(o)) {
                    v += o;
                    end += 1;
                }
            }
            // "nought point five"
            if small_word(t).is_some() && nx(end + 1) == "point" {
                let mut frac = String::new();
                let mut j = end + 2;
                while let Some(d) = digit_of(nx(j)) {
                    frac.push(d);
                    j += 1;
                }
                if !frac.is_empty() {
                    v += format!("0.{frac}").parse::<f64>().unwrap_or(0.0);
                    end = j - 1;
                }
            }
            // "one and a half"
            if t != "half" && nx(end + 1) == "and" && nx(end + 2) == "a" && nx(end + 3) == "half" {
                v += 0.5;
                end += 3;
            }
            nums.push(Num {
                v,
                unit: nx(end + 1).to_string(),
            });
            i = end + 1;
            continue;
        }
        // "point five"
        if t == "point" {
            let mut frac = String::new();
            let mut j = i + 1;
            while let Some(d) = digit_of(nx(j)) {
                frac.push(d);
                j += 1;
            }
            if !frac.is_empty() {
                nums.push(Num {
                    v: format!("0.{frac}").parse::<f64>().unwrap_or(0.0),
                    unit: nx(j).to_string(),
                });
                i = j;
                continue;
            }
        }
        i += 1;
    }
    let s = format!(" {} ", toks.join(" "));
    Scan {
        toks,
        s,
        nums,
        times,
        ratios,
        bad,
    }
}

fn tok(sc: &Scan, list: &[&str]) -> bool {
    sc.toks.iter().any(|t| list.contains(&t.as_str()))
}
fn stem(sc: &Scan, list: &[&str]) -> bool {
    sc.toks
        .iter()
        .any(|t| list.iter().any(|p| t.starts_with(p)))
}
/// Whole-word phrase match on the normalised sentence.
fn hasw(s: &str, list: &[&str]) -> bool {
    list.iter().any(|p| s.contains(&format!(" {p} ")))
}

fn has_loss(sc: &Scan) -> bool {
    sc.toks.iter().enumerate().any(|(i, t)| match t.as_str() {
        "loss" => !(i > 0 && sc.toks[i - 1] == "stop"),
        "losses" | "losing" | "loser" | "losers" | "lost" | "lose" | "loses" | "stopout"
        | "stopouts" => true,
        _ => false,
    }) || hasw(&sc.s, &["stop out", "stop outs", "stopped out"])
}

/// Days named in the sentence: "monday to friday", "weekdays", "tuesday and thursday" (1 = Monday .. 7 = Sunday).
fn parse_days(toks: &[String]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i].as_str();
        match t {
            "weekdays" | "weekday" => out.extend(1..=5u8),
            "weekends" | "weekend" => out.extend([6u8, 7]),
            _ => {
                if let Some(d) = day_num(t) {
                    if matches!(
                        toks.get(i + 1).map(String::as_str),
                        Some("to" | "through" | "thru" | "till" | "until")
                    ) {
                        if let Some(e) = toks.get(i + 2).and_then(|x| day_num(x)) {
                            let mut k = d;
                            loop {
                                out.push(k);
                                if k == e {
                                    break;
                                }
                                k = k % 7 + 1;
                            }
                            i += 3;
                            continue;
                        }
                    }
                    out.push(d);
                }
            }
        }
        i += 1;
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The scope words of a sentence. London/UK and New York/NY/EST name a zone that follows daylight saving
/// (`rulebook::Zone`; `offset` is only its standard-time fallback when the date is unknown). UTC/GMT stay a fixed 0.
struct Ctx<'a> {
    s: &'a str,
    who: Option<Who>,
    symbols: Vec<String>,
    per_market: bool,
    days: Vec<u8>,
    times: Vec<u32>,
    zone: Zone,
    offset: i32,
    only: bool,
    outside: bool,
    stop_strong: bool,
    pair: Option<usize>,
    money: bool,
}

fn context(sc: &Scan) -> Option<Ctx<'_>> {
    let s = sc.s.as_str();
    let own = hasw(
        s,
        &[
            "my own",
            "by hand",
            "manual",
            "manually",
            "hand trades",
            "hand placed",
            "placed by me",
            "discretionary",
            "own trades",
        ],
    );
    let auto = stem(sc, &["signal", "strateg", "automat", "autotrad", "algo"])
        || tok(
            sc,
            &[
                "copied", "copy", "copying", "auto", "robot", "robots", "bot", "bots", "ea",
            ],
        );
    if own && auto {
        return None;
    }
    let who = if own {
        Some(Who::Own)
    } else if auto {
        Some(Who::Auto)
    } else {
        None
    };
    let mut symbols: Vec<String> = Vec::new();
    for t in &sc.toks {
        if let Some((_, sym)) = MARKETS.iter().find(|(w, _)| *w == t.as_str()) {
            if !symbols.iter().any(|x| x == sym) {
                symbols.push(sym.to_string());
            }
        }
    }
    let london = tok(sc, &["london", "uk"]);
    let utc = tok(sc, &["utc", "gmt"]);
    let ny = tok(sc, &["ny", "nyc", "est"]) || hasw(s, &["new york"]);
    if (london || utc) && ny {
        return None;
    }
    Some(Ctx {
        s,
        who,
        symbols,
        per_market: hasw(
            s,
            &[
                "per market",
                "per symbol",
                "per pair",
                "per instrument",
                "each market",
                "each symbol",
                "each pair",
                "each instrument",
                "same market",
                "same symbol",
                "same pair",
                "same instrument",
                "one market",
                "single market",
                "one symbol",
                "one pair",
                "one instrument",
            ],
        ),
        days: parse_days(&sc.toks),
        times: sc.times.clone(),
        zone: if ny {
            Zone::NewYork
        } else if london {
            Zone::London
        } else {
            Zone::Fixed
        },
        offset: if ny { -300 } else { 0 },
        only: tok(sc, &["only", "just"]),
        outside: hasw(s, &["outside", "outside of"]),
        stop_strong: hasw(
            s,
            &[
                "until tomorrow",
                "till tomorrow",
                "rest of the day",
                "rest of today",
                "call it a day",
                "im done",
                "am done",
                "done for",
                "finished for",
                "finish for",
                "stop for the day",
                "stop for today",
                "stop me for",
                "stop trading for",
                "shut down for",
                "no more trading today",
                "no more trading for the day",
            ],
        ),
        pair: sc.nums.iter().position(|n| unit_mult(&n.unit).is_some()),
        money: tok(
            sc,
            &[
                "$", "\u{a3}", "\u{20ac}", "dollar", "dollars", "pound", "pounds", "usd", "gbp",
                "euro", "euros", "cash", "money",
            ],
        ),
    })
}

fn lone(sc: &Scan, skip: Option<usize>) -> Option<&Num> {
    let mut it = sc
        .nums
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != skip)
        .map(|(_, n)| n);
    let first = it.next()?;
    if it.next().is_some() {
        None
    } else {
        Some(first)
    }
}

/// The one number a rule is about. With `pause_ok` a "for 30 minutes" is the pause, not the limit.
fn value_of(sc: &Scan, c: &Ctx, pause_ok: bool) -> Option<f64> {
    let skip = if pause_ok { c.pair } else { None };
    let n = lone(sc, skip)?;
    if skip.is_none() && unit_mult(&n.unit).is_some() {
        return None;
    }
    Some(n.v)
}

fn count_ok(v: f64) -> bool {
    v.fract() == 0.0 && (1.0..=100.0).contains(&v)
}

/// What happens: a pause when the sentence gives one (only for rules that can pause), "stop for the day" when
/// said outright, else the metric's own default. None when the sentence asks for something the rule cannot do.
fn act(sc: &Scan, c: &Ctx, pause_ok: bool, strong_ok: bool, default: Action) -> Option<Action> {
    if let Some(p) = c.pair {
        if !pause_ok || c.stop_strong {
            return None;
        }
        let m = sc.nums[p].v * unit_mult(&sc.nums[p].unit)?;
        if m.fract() != 0.0 || !(1.0..=1440.0).contains(&m) {
            return None;
        }
        return Some(Action::PauseMinutes(m as u32));
    }
    if c.stop_strong {
        return if strong_ok {
            Some(Action::StopForDay)
        } else {
            None
        };
    }
    Some(default)
}

fn default_who(m: Metric) -> Who {
    use Metric::*;
    match m {
        TradesDay
        | TradesDaySymbol
        | MinutesSinceLoss
        | MinutesSinceLossSymbol
        | RewardRisk
        | HasStop
        | WithTrend => Who::Own,
        _ => Who::All,
    }
}

pub fn window_for(m: Metric) -> Window {
    use Metric::*;
    match m {
        RiskPct | Lots | RewardRisk | HasStop | AddToLoser | StopFurther | StopRemoved => {
            Window::Trade
        }
        TradesDay | TradesDaySymbol | LossesDay | LossStreak | WinStreak | DayPnlPct => Window::Day,
        WeekPnlPct => Window::Week,
        DrawdownPct => Window::Peak,
        _ => Window::Now,
    }
}

fn sym_variant(c: &Ctx, plain: Metric, per_market: Metric) -> Metric {
    if !c.symbols.is_empty() || c.per_market {
        per_market
    } else {
        plain
    }
}

enum Pick {
    Found(Metric, f64, Action, Option<Hours>),
    Reject,
    Nothing,
}

macro_rules! rej {
    ($e:expr) => {
        match $e {
            Some(x) => x,
            None => return Pick::Reject,
        }
    };
}

/// Which metric a sentence is about, its number and its action. `Nothing` means no rule words at all
/// (the caller then tries a plain hours/days sentence); `Reject` means rule words without what they need.
fn pick(sc: &Scan, c: &Ctx) -> Pick {
    use Metric::*;
    let s = c.s;
    let nt = c.times.len();
    let percent = tok(sc, &["%", "percent", "pct", "percentage"]) || hasw(s, &["per cent"]);
    let per_day = hasw(
        s,
        &[
            "a day",
            "per day",
            "daily",
            "today",
            "each day",
            "every day",
            "the day",
            "for today",
        ],
    );
    let per_day_strict = hasw(
        s,
        &[
            "a day",
            "per day",
            "daily",
            "today",
            "each day",
            "every day",
            "on the day",
        ],
    );
    let per_week = hasw(
        s,
        &[
            "weekly",
            "a week",
            "per week",
            "the week",
            "this week",
            "each week",
            "every week",
        ],
    );
    let loss = has_loss(sc);
    let win = tok(sc, &["win", "wins", "winning", "winner", "winners", "won"]);
    let neg = tok(
        sc,
        &[
            "never", "dont", "not", "no", "cant", "cannot", "wont", "mustnt", "shouldnt", "avoid",
        ],
    );

    // Holding: close before the weekend, flat by a time, never overnight.
    let weekend = tok(sc, &["weekend", "weekends"]);
    let friday = tok(sc, &["friday", "fridays"]);
    let overnight =
        tok(sc, &["overnight"]) || hasw(s, &["over night", "past midnight", "through the night"]);
    let flat_close = tok(sc, &["flat"])
        || hasw(
            s,
            &[
                "close everything",
                "close all",
                "close out",
                "close my",
                "close trades",
                "close the trades",
                "close any",
                "close positions",
                "close open",
            ],
        );
    let hold = flat_close
        || stem(sc, &["hold", "carry", "carrying"])
        || tok(sc, &["positions", "leave", "left"])
        || hasw(
            s,
            &[
                "open over",
                "open through",
                "open into",
                "stay open",
                "trades open",
                "keep trades",
                "keep positions",
            ],
        );
    let which = if weekend && hold {
        Some(true)
    } else if friday && flat_close && nt == 1 {
        Some(true)
    } else if overnight && (hold || neg) {
        Some(false)
    } else if flat_close && nt == 1 {
        Some(false)
    } else {
        None
    };
    if let Some(is_weekend) = which {
        if !sc.nums.is_empty() || !sc.ratios.is_empty() || nt > 1 {
            return Pick::Reject;
        }
        let to = if nt == 1 { c.times[0] } else { 1260 };
        return Pick::Found(
            if is_weekend {
                HoldingWeekend
            } else {
                HoldingOvernight
            },
            1.0,
            Action::CloseTrades,
            Some(Hours {
                from_min: 0,
                to_min: to,
                zone: c.zone,
                utc_offset_min: c.offset,
            }),
        );
    }
    if flat_close {
        return Pick::Reject;
    }

    // Stops: never moved further, never taken off, always there.
    let stop_out = hasw(s, &["stop out", "stop outs", "stopped out"]);
    let stop_noun = !stop_out
        && hasw(
            s,
            &[
                "my stop",
                "the stop",
                "a stop",
                "any stop",
                "each stop",
                "every stop",
                "your stop",
                "stop loss",
                "stoploss",
                "sl",
                "stops",
                "my stops",
                "the stops",
                "no stop",
                "stop losses",
            ],
        );
    let remove = tok(
        sc,
        &[
            "remove", "removing", "removed", "delete", "deleting", "deleted",
        ],
    ) || (tok(sc, &["take", "taking", "pull", "pulling"]) && tok(sc, &["off"]));
    let further = tok(
        sc,
        &[
            "further",
            "wider",
            "widen",
            "widening",
            "farther",
            "loosen",
            "loosening",
            "bigger",
            "extend",
        ],
    ) || hasw(s, &["away from", "from entry", "from price"]);
    let mover = tok(sc, &["move", "moving", "moved", "shift"]);
    if stop_noun && (remove || further || mover) {
        if !neg || !sc.nums.is_empty() || !sc.ratios.is_empty() {
            return Pick::Reject;
        }
        if remove {
            if further || mover {
                return Pick::Reject;
            }
            return Pick::Found(StopRemoved, 1.0, Action::Refuse, None);
        }
        if tok(
            sc,
            &[
                "breakeven",
                "closer",
                "tighten",
                "tighter",
                "trail",
                "trailing",
                "profit",
                "except",
                "unless",
                "only",
            ],
        ) || hasw(s, &["break even"])
        {
            return Pick::Reject;
        }
        return Pick::Found(StopFurther, 1.0, Action::Refuse, None);
    }
    let stop_gate =
        tok(sc, &["unless"]) || (tok(sc, &["only"]) && tok(sc, &["if", "with", "when"]));
    if stop_noun && stop_gate
        || stop_noun
            && tok(
                sc,
                &[
                    "every",
                    "always",
                    "must",
                    "without",
                    "needs",
                    "need",
                    "needed",
                    "require",
                    "required",
                    "compulsory",
                    "mandatory",
                    "attach",
                    "set",
                    "put",
                    "use",
                    "carry",
                    "have",
                    "has",
                ],
            )
    {
        let without = tok(sc, &["without", "unless"]);
        if !sc.nums.is_empty() || !sc.ratios.is_empty() || neg != without {
            return Pick::Reject;
        }
        return Pick::Found(HasStop, 0.0, Action::Refuse, None);
    }

    // Adding to a loser.
    let adder = tok(
        sc,
        &[
            "add",
            "adding",
            "average",
            "averaging",
            "double",
            "doubling",
            "stack",
            "stacking",
            "pyramid",
        ],
    );
    let loser = tok(sc, &["loser", "losers", "losing", "losses", "underwater"])
        || hasw(s, &["in the red", "against me"]);
    if (adder && loser)
        || hasw(
            s,
            &[
                "average down",
                "averaging down",
                "martingale",
                "double down",
                "doubling down",
            ],
        )
    {
        if !neg || !sc.nums.is_empty() || !sc.ratios.is_empty() {
            return Pick::Reject;
        }
        return Pick::Found(AddToLoser, 1.0, Action::Refuse, None);
    }

    // With the trend (H4 when no chart is named).
    if stem(sc, &["trend"]) {
        let cue = tok(
            sc,
            &[
                "with", "against", "only", "never", "no", "counter", "dont", "not", "avoid",
                "follow", "follows", "opposite",
            ],
        );
        let h1 = tok(sc, &["h1", "hourly", "1h"]) || hasw(s, &["1 hour", "one hour"]);
        let h4 =
            tok(sc, &["h4", "4h"]) || hasw(s, &["4 hour", "4 hours", "four hour", "four hours"]);
        let d1 = tok(sc, &["d1", "daily", "1d"]);
        let charts = [h1, h4, d1].iter().filter(|b| **b).count();
        if !cue
            || charts > 1
            || c.stop_strong
            || tok(sc, &["weekly", "w1", "monthly"])
            || !sc.ratios.is_empty()
            || sc.nums.len() > charts
        {
            return Pick::Reject;
        }
        let v = if h1 {
            1.0
        } else if d1 {
            24.0
        } else {
            4.0
        };
        return Pick::Found(WithTrend, v, Action::Refuse, None);
    }

    // Session open wait ("wait 15 min after session open", "no trading first 15 min of a session").
    if hasw(
        s,
        &[
            "session open",
            "session opens",
            "market open",
            "market opens",
            "opening range",
            "opening timeframe",
            "after open",
            "after the open",
            "of a session",
            "of the session",
        ],
    ) {
        if let Some(p) = c.pair {
            if sc.nums.len() == 1 && sc.ratios.is_empty() && !c.stop_strong {
                let m = sc.nums[p].v * rej!(unit_mult(&sc.nums[p].unit));
                if m.fract() == 0.0 && (1.0..=180.0).contains(&m) {
                    return Pick::Found(SessionOpenWait, m, Action::Refuse, None);
                }
            }
        }
    }

    // News (red-folder / high-impact only vs all scheduled news).
    if tok(sc, &["news"])
        || hasw(
            s,
            &["high impact", "red folder", "red book", "economic calendar"],
        )
    {
        let p = rej!(c.pair);
        // "before" or "after" alone is one side only; the rule covers both sides, so it is not read.
        let one_sided = tok(sc, &["before"]) != tok(sc, &["after"])
            && !tok(sc, &["around", "within"])
            && !hasw(s, &["either side", "each side", "both sides", "either way"]);
        if sc.nums.len() != 1 || !sc.ratios.is_empty() || c.stop_strong || one_sided {
            return Pick::Reject;
        }
        let m = sc.nums[p].v * rej!(unit_mult(&sc.nums[p].unit));
        if m.fract() != 0.0 || m < 1.0 {
            return Pick::Reject;
        }
        let red_only = tok(sc, &["red", "high", "big", "major"])
            || hasw(s, &["red folder", "red book", "high impact"]);
        let all_news = !red_only
            && (tok(sc, &["all", "any", "every", "medium", "low", "scheduled"])
                || hasw(s, &["all news", "any news"]));
        return Pick::Found(
            if all_news {
                MinutesToAllNews
            } else {
                MinutesToNews
            },
            m,
            Action::Refuse,
            None,
        );
    }

    // Spread.
    if tok(sc, &["spread", "spreads"]) && stem(sc, &["pip"]) {
        // The cue must point the way the sentence's own negation does: "no entries when the spread is under 3" is not a limit.
        let flip = tok(sc, &["only", "unless", "except"]);
        let over = tok(
            sc,
            &[
                "over",
                "above",
                "exceeds",
                "exceed",
                "exceeding",
                "wider",
                "greater",
                "higher",
                "more",
                "max",
                "maximum",
                "beyond",
            ],
        );
        let under = tok(sc, &["under", "below", "less", "within"]);
        let wrong_way = (flip && over && !under && !neg) || (neg && !flip && under && !over);
        let cue = (over || under) && !wrong_way;
        let v = rej!(value_of(sc, c, false));
        if !cue || v <= 0.0 || c.stop_strong || !sc.ratios.is_empty() {
            return Pick::Reject;
        }
        return Pick::Found(SpreadPips, v, Action::Refuse, None);
    }

    // Lot size.
    if tok(sc, &["lots", "lot"]) && !hasw(s, &["a lot", "lots of", "a lot of"]) {
        let cue = tok(
            sc,
            &[
                "max", "maximum", "most", "more", "over", "above", "exceed", "exceeds", "larger",
                "bigger", "limit", "cap", "never", "no", "under", "below", "size", "only", "up",
                "upto", "capped", "limited",
            ],
        );
        let v = rej!(value_of(sc, c, false));
        if !cue || v <= 0.0 || c.stop_strong || !sc.ratios.is_empty() {
            return Pick::Reject;
        }
        return Pick::Found(Lots, v, Action::Refuse, None);
    }

    // Reward for risk.
    let reward_word = tok(sc, &["reward", "rewards", "rr", "r:r"])
        || hasw(
            s,
            &[
                "risk to reward",
                "reward to risk",
                "risk reward",
                "reward risk",
                "times the risk",
                "times my risk",
                "times what i risk",
                "times the stop",
                "times my stop",
                "x the risk",
            ],
        );
    let r_unit = sc.nums.iter().any(|n| n.unit == "r");
    let least = tok(
        sc,
        &[
            "least", "minimum", "min", "target", "ratio", "better", "below",
        ],
    );
    if reward_word || (!sc.ratios.is_empty() && least) || (r_unit && least) {
        if c.stop_strong {
            return Pick::Reject;
        }
        let v = if let Some(&(a, b)) = sc.ratios.first() {
            if sc.ratios.len() > 1 || !sc.nums.is_empty() {
                return Pick::Reject;
            }
            let v = if hasw(s, &["reward to risk", "reward risk", "rewards to risk"]) {
                a / b
            } else {
                b / a
            };
            if v < 1.0 {
                return Pick::Reject;
            }
            v
        } else {
            rej!(lone(sc, None)).v
        };
        if v <= 0.0 {
            return Pick::Reject;
        }
        return Pick::Found(RewardRisk, v, Action::Refuse, None);
    }
    if !sc.ratios.is_empty() {
        return Pick::Reject;
    }

    // Losses and wins in a row.
    let streak = hasw(
        s,
        &[
            "in a row",
            "consecutive",
            "consecutively",
            "straight",
            "back to back",
            "one after another",
            "on the trot",
            "successive",
            "streak",
        ],
    );
    if streak && (loss || win) {
        if loss && win {
            return Pick::Reject;
        }
        let v = rej!(value_of(sc, c, true));
        if !count_ok(v) {
            return Pick::Reject;
        }
        let a = rej!(act(
            sc,
            c,
            true,
            true,
            if loss {
                Action::StopForDay
            } else {
                Action::Refuse
            }
        ));
        return Pick::Found(if loss { LossStreak } else { WinStreak }, v, a, None);
    }

    // Wait after a loss.
    let waitw = stem(sc, &["wait", "cool", "break", "pause", "rest"])
        || hasw(
            s,
            &[
                "sit out",
                "step away",
                "no trading",
                "no trades",
                "no trade",
                "time out",
                "timeout",
                "stop trading",
                "stop for",
                "walk away",
                "dont trade",
                "do not trade",
                "cant trade",
                "stay out",
                "stay away",
            ],
        );
    if loss && c.pair.is_some() && sc.nums.len() == 1 && waitw && !c.money {
        let p = rej!(c.pair);
        let m = sc.nums[p].v * rej!(unit_mult(&sc.nums[p].unit));
        if m.fract() != 0.0 || m < 1.0 {
            return Pick::Reject;
        }
        return Pick::Found(
            sym_variant(c, MinutesSinceLoss, MinutesSinceLossSymbol),
            m,
            Action::Refuse,
            None,
        );
    }

    // Drawdown from the equity peak.
    if percent
        && !per_day_strict
        && !per_week
        && (tok(sc, &["drawdown", "dd"])
            || hasw(
                s,
                &[
                    "draw down",
                    "below its peak",
                    "below my peak",
                    "below the peak",
                    "from its peak",
                    "from my peak",
                    "from the peak",
                    "off the peak",
                    "from the high",
                    "below its high",
                    "below the high",
                    "from my high",
                    "equity high",
                    "from the top",
                    "from the equity peak",
                ],
            ))
    {
        let v = rej!(value_of(sc, c, true));
        if v <= 0.0 {
            return Pick::Reject;
        }
        let a = rej!(act(sc, c, true, true, Action::Refuse));
        return Pick::Found(DrawdownPct, v, a, None);
    }

    // The day's or week's change in percent (a loss limit).
    if percent && (per_day || per_week) {
        let down = tok(
            sc,
            &[
                "down", "loss", "losses", "lose", "loses", "lost", "losing", "minus", "drop",
                "dropped", "fall", "fallen", "drawdown", "negative", "red",
            ],
        ) || hasw(s, &["draw down"]);
        let up = tok(
            sc,
            &[
                "up", "profit", "profits", "gain", "gains", "green", "positive", "made", "target",
                "earn",
            ],
        );
        if !down || up || (per_day && per_week) {
            return Pick::Reject;
        }
        let v = rej!(value_of(sc, c, true));
        if v <= 0.0 {
            return Pick::Reject;
        }
        let default = if per_week && hasw(s, &["for the week"]) {
            Action::Refuse
        } else {
            Action::StopForDay
        };
        let a = rej!(act(sc, c, true, true, default));
        return Pick::Found(if per_week { WeekPnlPct } else { DayPnlPct }, -v, a, None);
    }

    // Risk in percent: a trade, or everything open together.
    if tok(sc, &["risk", "risking", "risks", "risked"]) && percent {
        if per_day || per_week || c.stop_strong {
            return Pick::Reject;
        }
        let together = tok(
            sc,
            &[
                "total",
                "combined",
                "altogether",
                "overall",
                "exposure",
                "together",
            ],
        ) || hasw(
            s,
            &[
                "open risk",
                "across all",
                "all open",
                "at once",
                "at any one time",
                "at one time",
                "at the same time",
                "same time",
            ],
        );
        let v = rej!(value_of(sc, c, false));
        if v <= 0.0 {
            return Pick::Reject;
        }
        return Pick::Found(
            if together { OpenRiskPct } else { RiskPct },
            v,
            Action::Refuse,
            None,
        );
    }

    // Losing trades in a day.
    if loss && per_day && !percent && !c.money && !stem(sc, &["pip", "point"]) {
        let v = rej!(value_of(sc, c, true));
        if !count_ok(v) {
            return Pick::Reject;
        }
        let a = rej!(act(sc, c, true, true, Action::StopForDay));
        return Pick::Found(LossesDay, v, a, None);
    }

    // Trades open at once.
    if !per_day
        && hasw(
            s,
            &[
                "open trades",
                "open trade",
                "open positions",
                "open position",
                "open orders",
                "at once",
                "at a time",
                "at the same time",
                "same time",
                "simultaneous",
                "simultaneously",
                "concurrent",
                "concurrently",
                "trades open",
                "positions open",
                "trades running",
                "live trades",
                "active trades",
                "at any one time",
            ],
        )
    {
        let v = rej!(value_of(sc, c, false));
        if !count_ok(v) || c.stop_strong {
            return Pick::Reject;
        }
        return Pick::Found(
            sym_variant(c, OpenTrades, OpenTradesSymbol),
            v,
            Action::Refuse,
            None,
        );
    }

    // Trades in a day.
    if per_day
        && !loss
        && tok(
            sc,
            &[
                "trade",
                "trades",
                "entries",
                "entry",
                "orders",
                "positions",
                "trading",
            ],
        )
    {
        let v = rej!(value_of(sc, c, false));
        if !count_ok(v) {
            return Pick::Reject;
        }
        let a = rej!(act(sc, c, false, true, Action::Refuse));
        return Pick::Found(sym_variant(c, TradesDay, TradesDaySymbol), v, a, None);
    }
    Pick::Nothing
}

/// A sentence that is only about when trading is allowed: "only trade between 8am and 5pm London",
/// "no trading on fridays", "after 7pm no trading".
fn schedule(sc: &Scan, c: &Ctx) -> Option<Rule> {
    let s = c.s;
    if c.days.is_empty() && c.times.is_empty() {
        return None;
    }
    if !sc.nums.is_empty() || !sc.ratios.is_empty() || c.stop_strong {
        return None;
    }
    // "except Friday mornings" or "unless ..." adds a condition the rule cannot hold: left unread.
    if c.times.is_empty()
        && hasw(
            s,
            &[
                "except",
                "unless",
                "apart from",
                "other than",
                "excluding",
                "besides",
            ],
        )
    {
        return None;
    }
    if !(stem(
        sc,
        &[
            "trad", "enter", "entr", "open", "position", "order", "session",
        ],
    ) || c.only
        || hasw(s, &["not on"])
        || (tok(sc, &["off"]) && c.times.is_empty()))
    {
        return None;
    }
    let neg = tok(
        sc,
        &[
            "no", "not", "never", "dont", "cant", "cannot", "avoid", "avoiding", "except", "skip",
            "nothing", "wont", "shouldnt", "mustnt", "without", "stop", "stay", "off",
        ],
    );
    let positive = c.only || c.outside || !neg;
    let mut days = c.days.clone();
    if !days.is_empty() && !positive {
        if !c.times.is_empty() {
            return None;
        }
        days = (1..=7u8).filter(|d| !c.days.contains(d)).collect();
        if days.is_empty() {
            return None;
        }
    }
    let after = tok(
        sc,
        &[
            "after",
            "past",
            "from",
            "since",
            "starting",
            "start",
            "starts",
            "begin",
            "begins",
            "beginning",
        ],
    );
    let before = tok(sc, &["before", "until", "till", "prior"]);
    // The sentence names what is forbidden (not what is allowed).
    let forbid = neg && !c.only;
    let window = match c.times.as_slice() {
        [] => None,
        [a, b] => {
            if after && before {
                return None;
            }
            if forbid && !c.outside && !hasw(s, &["except", "unless"]) {
                Some((*b, *a))
            } else {
                Some((*a, *b))
            }
        }
        [t] => {
            let t = *t;
            if after && before {
                return None;
            }
            Some(if after {
                if forbid { (0, t) } else { (t, 0) }
            } else if before {
                if forbid { (t, 0) } else { (0, t) }
            } else if tok(
                sc,
                &["stop", "finish", "finished", "done", "end", "ends", "close"],
            ) {
                (0, t)
            } else {
                return None;
            })
        }
        _ => return None,
    };
    let metric = Metric::OutsideHours;
    Some(Rule {
        id: String::new(),
        note: String::new(),
        when: When {
            event: Event::Entry,
            who: c.who.unwrap_or(Who::All),
            symbols: c.symbols.clone(),
            days,
            hours: window.map(|(from_min, to_min)| Hours {
                from_min,
                to_min,
                zone: c.zone,
                utc_offset_min: c.offset,
            }),
        },
        limit: Limit {
            metric,
            op: metric.op(),
            value: 1.0,
            window: Window::Now,
        },
        action: Action::Refuse,
        since_ms: 0,
        then: vec![],
    })
}

/// One sentence as one rule, or None. Not yet checked against `Rule::validate` or the sentence's numbers.
fn read_one(sentence: &str) -> Option<Rule> {
    if sentence.contains('?') {
        return None;
    }
    let sc = scan(sentence, true);
    if sc.bad || stem(&sc, UNCHECKABLE) || tok(&sc, HEDGES) {
        return None;
    }
    if sc
        .toks
        .first()
        .is_some_and(|t| QUESTION_OPENERS.contains(&t.as_str()))
    {
        return None;
    }
    let c = context(&sc)?;
    let (metric, value, action, hours) = match pick(&sc, &c) {
        Pick::Found(m, v, a, h) => (m, v, a, h),
        Pick::Reject => return None,
        Pick::Nothing => {
            return schedule(&sc, &c).filter(|_| !condition_unmapped(&sc, Metric::OutsideHours));
        }
    };
    if condition_unmapped(&sc, metric) {
        return None;
    }
    let mut when = When {
        event: metric.event(),
        who: c.who.unwrap_or_else(|| default_who(metric)),
        symbols: c.symbols.clone(),
        days: vec![],
        hours,
    };
    if metric.event() != Event::Holding {
        // Days and a clock range narrow where the rule applies; a lone time or "only ..." is not a scope.
        if c.only && (!c.days.is_empty() || !c.times.is_empty()) {
            return None;
        }
        if !c.days.is_empty() {
            if hasw(
                c.s,
                &["except", "excluding", "not on", "other than", "apart from"],
            ) {
                return None;
            }
            when.days = c.days.clone();
        }
        match c.times.len() {
            0 => {}
            2 => {
                when.hours = Some(Hours {
                    from_min: c.times[0],
                    to_min: c.times[1],
                    zone: c.zone,
                    utc_offset_min: c.offset,
                })
            }
            _ => return None,
        }
    }
    Some(Rule {
        id: String::new(),
        note: String::new(),
        when,
        limit: Limit {
            metric,
            op: metric.op(),
            value,
            window: window_for(metric),
        },
        action,
        since_ms: 0,
        then: vec![],
    })
}

/// The anti-guess check: true only when every number the reader put into [rule] from the sentence is in the
/// sentence, as digits or a number word. Units are allowed ("two hours" gives 120 minutes, "half an hour" 30), a
/// loss limit's sign is ignored, a "1:2" gives 2, and a clock time needs its hour (and minutes) in the sentence.
/// The 0/1 flag values, the trend chart choice, a start of 00:00 and the default 21:00 of a holding rule need not appear.
pub fn numbers_come_from(sentence: &str, rule: &Rule) -> bool {
    use Metric::*;
    let sc = scan(sentence, false);
    let mut have: Vec<f64> = Vec::new();
    for n in &sc.nums {
        have.push(n.v);
        have.push(n.v * 60.0);
    }
    for &(a, b) in &sc.ratios {
        have.extend([a, b, a / b, b / a]);
    }
    let has = |v: f64| have.iter().any(|h| (h - v).abs() < 1e-9);
    let m = rule.limit.metric;
    let flag = matches!(
        m,
        HasStop
            | AddToLoser
            | OutsideHours
            | StopFurther
            | StopRemoved
            | HoldingOvernight
            | HoldingWeekend
            | WithTrend
    );
    if !flag && !has(rule.limit.value.abs()) {
        return false;
    }
    if let Action::PauseMinutes(n) = rule.action {
        if !has(n as f64) {
            return false;
        }
    }
    if let Some(h) = rule.when.hours {
        let holding = matches!(m, HoldingOvernight | HoldingWeekend);
        for min in [h.from_min, h.to_min] {
            if min == 0 || (holding && min == 1260) {
                continue;
            }
            if min == 720 && tok(&sc, &["noon", "midday"]) {
                continue;
            }
            let h24 = min / 60;
            let h12 = if h24 % 12 == 0 { 12 } else { h24 % 12 };
            let mm = min % 60;
            if !(has(h24 as f64) || has(h12 as f64)) || (mm != 0 && !has(mm as f64)) {
                return false;
            }
        }
    }
    // Each later step: its count or day loss, and its pause. "Again" and "another" say 1.
    let again = tok(&sc, &["again", "another"]);
    for st in &rule.then {
        if let Some(l) = &st.after {
            let v = l.value.abs();
            if !(has(v) || (v == 1.0 && again)) {
                return false;
            }
        }
        if let Action::PauseMinutes(n) = st.action {
            if !has(n as f64) {
                return false;
            }
        }
    }
    true
}

/// `text` read sentence by sentence into general rules. Each sentence gives at most one rule, which passes
/// `Rule::validate` and has its numbers from the sentence; everything else comes back in `unread`, as typed.
/// Nothing is saved: the caller shows `text` beside each sentence and the owner confirms.
pub fn read_book(text: &str) -> BookReading {
    let mut out = BookReading::default();
    for sentence in sentences(text) {
        // A chain ("..., and if I lose again stop for the day") is one rule with steps. One that leaves a
        // question open (which day?) or cannot be read in full is left unread, never split or guessed.
        match read_chain(sentence) {
            ChainRead::NotChain => {}
            ChainRead::Chain(d) if !d.needs_day() => {
                match chain::checked(sentence, d.rule) {
                    Some(r) => out.rules.push(r),
                    None => out.unread.push(sentence.to_string()),
                }
                continue;
            }
            ChainRead::Chain(_) | ChainRead::Unclear => {
                out.unread.push(sentence.to_string());
                continue;
            }
        }
        // A run-on joined by "then" or "also" is several rules only when EVERY part reads on its own;
        // otherwise the whole sentence is read as one, exactly as before.
        let parts = clauses(sentence);
        if parts.len() > 1 {
            let all: Option<Vec<ReadRule>> = parts.iter().map(|p| read_checked(p)).collect();
            if let Some(rules) = all {
                out.rules.extend(rules);
                continue;
            }
        }
        match read_checked(sentence) {
            Some(r) => out.rules.push(r),
            None => out.unread.push(sentence.to_string()),
        }
    }
    out
}

/// What a sentence says about who, which markets, which days and hours, a pause or "stop for the day",
/// read with the reader's own extractors, for the follow-up dialogue (`clarify`). Nothing here decides a metric.
#[derive(Debug, Clone, Default)]
pub(crate) struct SentenceScope {
    pub who: Option<Who>,
    pub symbols: Vec<String>,
    pub days: Vec<u8>,
    pub times: Vec<u32>,
    pub zone: Zone,
    pub offset: i32,
    pub pause: Option<u32>,
    pub stop_day: bool,
}

pub(crate) fn sentence_scope(sentence: &str) -> SentenceScope {
    let sc = scan(sentence, true);
    let Some(c) = context(&sc) else {
        return SentenceScope::default();
    };
    let mut symbols = c.symbols.clone();
    for t in fill::tickers(sentence) {
        if !symbols.contains(&t) {
            symbols.push(t);
        }
    }
    let except = hasw(
        c.s,
        &["except", "excluding", "not on", "other than", "apart from"],
    );
    let pause = c.pair.and_then(|p| {
        let m = sc.nums[p].v * unit_mult(&sc.nums[p].unit)?;
        (m.fract() == 0.0 && (1.0..=1440.0).contains(&m)).then_some(m as u32)
    });
    SentenceScope {
        who: c.who,
        symbols,
        days: if except { Vec::new() } else { c.days.clone() },
        times: c.times.clone(),
        zone: c.zone,
        offset: c.offset,
        pause,
        stop_day: c.stop_strong,
    }
}

/// The one number in a typed answer: "1.5", "1.5%", "two", "1:2" (reward over risk). With `minutes`, a unit
/// of hours is turned into minutes ("an hour" is 60). None when there is no number or more than one.
pub(crate) fn typed_number(text: &str, minutes: bool) -> Option<f64> {
    let sc = scan(text, true);
    if sc.bad {
        return None;
    }
    if let Some(&(a, b)) = sc.ratios.first() {
        return (sc.nums.is_empty() && sc.ratios.len() == 1 && sc.times.is_empty())
            .then_some(b / a);
    }
    if sc.nums.len() != 1 || !sc.times.is_empty() {
        return None;
    }
    let n = &sc.nums[0];
    Some(if minutes {
        n.v * unit_mult(&n.unit).unwrap_or(1.0)
    } else {
        n.v
    })
}

/// A clock time typed as an answer: "8am", "17:30", "noon", or a bare hour "8".
pub(crate) fn typed_clock(text: &str) -> Option<u32> {
    let sc = scan(text, true);
    if sc.bad {
        return None;
    }
    if sc.times.len() == 1 && sc.nums.is_empty() {
        return Some(sc.times[0]);
    }
    if sc.times.is_empty() && sc.nums.len() == 1 {
        let v = sc.nums[0].v;
        if v.fract() == 0.0 && (0.0..24.0).contains(&v) {
            return Some(v as u32 * 60);
        }
    }
    None
}

/// Days typed as an answer ("weekdays", "monday to friday", "tue and thu"), 1 = Monday .. 7 = Sunday.
pub(crate) fn typed_days(text: &str) -> Vec<u8> {
    parse_days(&tokens(text))
}

/// A market typed or chosen as an answer: a known name ("gold") or a ticker ("EURUSD"), as the ticker.
pub(crate) fn typed_market(text: &str) -> Option<String> {
    let t = text.trim();
    if let Some((_, sym)) = MARKETS.iter().find(|(w, _)| w.eq_ignore_ascii_case(t)) {
        return Some(sym.to_string());
    }
    let up = t.to_ascii_uppercase();
    ((3..=10).contains(&up.len()) && up.chars().all(|c| c.is_ascii_alphanumeric())).then_some(up)
}

/// One sentence or clause as a rule that passed `Rule::validate` and the numbers check, with its read-back.
fn read_checked(sentence: &str) -> Option<ReadRule> {
    let rule = read_one(sentence).and_then(|mut rule| {
        rule.note = sentence.chars().take(200).collect();
        (rule.validate().is_ok() && numbers_come_from(sentence, &rule)).then_some(rule)
    })?;
    let text = rulebook::describe(&rule);
    Some(ReadRule {
        sentence: sentence.to_string(),
        rule,
        text,
    })
}

/// The parts of a sentence split at `CLAUSE_BREAKS` (the longest join at the earliest place), commas trimmed.
fn clauses(sentence: &str) -> Vec<&str> {
    let lower = sentence.to_ascii_lowercase();
    let mut out: Vec<&str> = Vec::new();
    let (mut start, mut from) = (0usize, 0usize);
    loop {
        let hit = CLAUSE_BREAKS
            .iter()
            .filter_map(|b| lower[from..].find(*b).map(|p| (from + p, b.len())))
            .min_by_key(|&(p, len)| (p, usize::MAX - len));
        let Some((p, len)) = hit else { break };
        out.push(&sentence[start..p]);
        start = p + len;
        from = start;
    }
    out.push(&sentence[start..]);
    out.into_iter()
        .map(|c| c.trim_matches(|ch: char| ch.is_whitespace() || ch == ','))
        .filter(|c| !c.is_empty())
        .collect()
}

#[cfg(test)]
mod book_tests {
    use super::*;
    use serde_json::Value;

    fn one(text: &str) -> Rule {
        let r = read_book(text);
        assert!(
            r.unread.is_empty() && r.rules.len() == 1,
            "not read as one rule: {text:?} -> {r:?}"
        );
        r.rules[0].rule.clone()
    }

    fn matches_expect(rule: &Rule, e: &Value) -> Result<(), String> {
        let want_metric = e["metric"].as_str().ok_or("expect has no metric")?;
        let got_metric = serde_json::to_value(rule.limit.metric).unwrap();
        if got_metric != want_metric {
            return Err(format!("metric {got_metric} not {want_metric}"));
        }
        let want = e["value"].as_f64().ok_or("expect has no value")?;
        if (rule.limit.value - want).abs() > 1e-9 {
            return Err(format!("value {} not {want}", rule.limit.value));
        }
        if let Some(w) = e.get("who") {
            let got = serde_json::to_value(rule.when.who).unwrap();
            if &got != w {
                return Err(format!("who {got} not {w}"));
            }
        }
        if let Some(w) = e.get("symbols") {
            let got = serde_json::to_value(&rule.when.symbols).unwrap();
            if &got != w {
                return Err(format!("symbols {got} not {w}"));
            }
        }
        if let Some(w) = e.get("days") {
            let got = serde_json::to_value(&rule.when.days).unwrap();
            if &got != w {
                return Err(format!("days {got} not {w}"));
            }
        }
        for (key, got) in [
            ("from_min", rule.when.hours.map(|h| h.from_min as i64)),
            ("to_min", rule.when.hours.map(|h| h.to_min as i64)),
            (
                "utc_offset_min",
                rule.when.hours.map(|h| h.utc_offset_min as i64),
            ),
        ] {
            if let Some(w) = e.get(key) {
                if got != w.as_i64() {
                    return Err(format!("{key} {got:?} not {w}"));
                }
            }
        }
        if let Some(w) = e.get("action") {
            let got = serde_json::to_value(rule.action).unwrap();
            if &got != w {
                return Err(format!("action {got} not {w}"));
            }
        }
        Ok(())
    }

    #[test]
    fn the_labelled_set_reads_exactly_as_labelled() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("rules_english_cases.json"))
            .expect("the cases file is JSON");
        assert!(cases.len() >= 120, "only {} cases", cases.len());
        let mut wrong: Vec<String> = Vec::new();
        for case in &cases {
            let say = case["say"].as_str().expect("every case has a say");
            let got = read_book(say);
            let verdict: Result<(), String> = match &case["expect"] {
                Value::Null => {
                    if got.rules.is_empty() && got.unread == vec![say.to_string()] {
                        Ok(())
                    } else {
                        Err(format!(
                            "should be unread, got {:?}",
                            got.rules.iter().map(|r| &r.text).collect::<Vec<_>>()
                        ))
                    }
                }
                e => {
                    if got.rules.len() != 1 || !got.unread.is_empty() {
                        Err(format!(
                            "should be one rule, got {} rules and unread {:?}",
                            got.rules.len(),
                            got.unread
                        ))
                    } else {
                        let r = &got.rules[0];
                        matches_expect(&r.rule, e)
                            .and_then(|_| r.rule.validate())
                            .and_then(|_| {
                                if numbers_come_from(say, &r.rule) {
                                    Ok(())
                                } else {
                                    Err("a number is not in the sentence".to_string())
                                }
                            })
                            .and_then(|_| {
                                if r.text == rulebook::describe(&r.rule) {
                                    Ok(())
                                } else {
                                    Err("text is not describe(rule)".to_string())
                                }
                            })
                    }
                }
            };
            if let Err(why) = verdict {
                wrong.push(format!("{say:?}: {why}"));
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of {} not as labelled:\n{}",
            wrong.len(),
            cases.len(),
            wrong.join("\n")
        );
        assert!(cases.iter().filter(|c| c["expect"].is_null()).count() >= 25);
    }

    /// Every number the owner said is in the fixed read-back: the value, a pause, and the clock times.
    fn read_back_has_numbers(r: &ReadRule) -> Result<(), String> {
        use Metric::*;
        let l = &r.rule.limit;
        let mut need: Vec<String> = Vec::new();
        if !matches!(
            l.metric,
            HasStop
                | AddToLoser
                | OutsideHours
                | StopFurther
                | StopRemoved
                | HoldingOvernight
                | HoldingWeekend
                | WithTrend
        ) {
            need.push(rulebook::num(l.value.abs()));
        }
        if let Action::PauseMinutes(m) = r.rule.action {
            need.push(m.to_string());
        }
        if let Some(h) = r.rule.when.hours {
            for m in [h.from_min, h.to_min] {
                if m != 0 {
                    need.push(format!("{:02}:{:02}", m / 60, m % 60));
                }
            }
        }
        for n in need {
            if !r.text.contains(&n) {
                return Err(format!("the read-back {:?} does not hold {n}", r.text));
            }
        }
        Ok(())
    }

    #[test]
    fn the_wider_set_reads_exactly_as_labelled_and_reads_back_its_numbers() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("rules_english_cases_more.json"))
            .expect("the cases file is JSON");
        assert!(cases.len() >= 150, "only {} cases", cases.len());
        let unread = cases.iter().filter(|c| c["expect"].is_null()).count();
        assert!(unread >= 30, "only {unread} unread cases");
        let mut wrong: Vec<String> = Vec::new();
        for case in &cases {
            let say = case["say"].as_str().expect("every case has a say");
            let got = read_book(say);
            let verdict: Result<(), String> = match &case["expect"] {
                Value::Null => {
                    if got.rules.is_empty() && got.unread == vec![say.to_string()] {
                        Ok(())
                    } else {
                        Err(format!(
                            "should be unread, got {:?}",
                            got.rules.iter().map(|r| &r.text).collect::<Vec<_>>()
                        ))
                    }
                }
                e => {
                    // One object is one rule; an array is several rules in order (a run-on joined by "then" or "also").
                    let want: Vec<&Value> = match e {
                        Value::Array(a) => a.iter().collect(),
                        one => vec![one],
                    };
                    if got.rules.len() != want.len() || !got.unread.is_empty() {
                        Err(format!(
                            "should be {} rules, got {} rules and unread {:?}",
                            want.len(),
                            got.rules.len(),
                            got.unread
                        ))
                    } else {
                        got.rules.iter().zip(want).try_for_each(|(r, e)| {
                            matches_expect(&r.rule, e)
                                .and_then(|_| r.rule.validate())
                                .and_then(|_| {
                                    if numbers_come_from(&r.sentence, &r.rule) {
                                        Ok(())
                                    } else {
                                        Err("a number is not in the sentence".to_string())
                                    }
                                })
                                .and_then(|_| {
                                    if r.text == rulebook::describe(&r.rule) {
                                        Ok(())
                                    } else {
                                        Err("text is not describe(rule)".to_string())
                                    }
                                })
                                .and_then(|_| read_back_has_numbers(r))
                        })
                    }
                }
            };
            if let Err(why) = verdict {
                wrong.push(format!("{say:?}: {why}"));
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of {} not as labelled:\n{}",
            wrong.len(),
            cases.len(),
            wrong.join("\n")
        );
    }

    #[test]
    fn run_ons_split_only_when_every_part_reads() {
        let r = read_book("never risk more than 1 percent a trade then also max 3 trades a day");
        assert_eq!(
            r.rules
                .iter()
                .map(|x| x.rule.limit.metric)
                .collect::<Vec<_>>(),
            vec![Metric::RiskPct, Metric::TradesDay]
        );
        assert_eq!(r.rules[1].sentence, "max 3 trades a day");
        // One part does not read: the whole sentence is tried as one rule, as before.
        let r = read_book("after 2 losses in a row then stop for the day");
        assert_eq!((r.rules.len(), r.unread.len()), (1, 0));
        assert_eq!(r.rules[0].rule.limit.metric, Metric::LossStreak);
        // Plain "and" still never splits.
        assert_eq!(
            read_book("never risk more than 1% a trade and stop after 2 losses in a row")
                .unread
                .len(),
            1
        );
    }

    #[test]
    fn several_sentences_stack_into_several_rules_and_the_rest_comes_back() {
        let r = read_book(
            "Never risk more than 1% a trade. Stop for the day after two losses in a row. Be patient and trust the process. \
            Wait 30 minutes after a loss. Only trade between 8am and 5pm London. What is a good stop?",
        );
        assert_eq!(r.rules.len(), 4, "{r:?}");
        assert_eq!(
            r.unread,
            vec![
                "Be patient and trust the process".to_string(),
                "What is a good stop?".to_string()
            ]
        );
        assert_eq!(r.rules[0].rule.limit.metric, Metric::RiskPct);
        assert_eq!(r.rules[1].rule.limit.metric, Metric::LossStreak);
        assert_eq!(r.rules[1].rule.action, Action::StopForDay);
        assert_eq!(r.rules[2].rule.limit.metric, Metric::MinutesSinceLoss);
        assert_eq!(r.rules[3].rule.limit.metric, Metric::OutsideHours);
        assert_eq!(r.rules[0].sentence, "Never risk more than 1% a trade");
        assert_eq!(r.rules[0].rule.note, r.rules[0].sentence);
        assert!(r.rules.iter().all(|x| x.rule.id.is_empty()
            && x.rule.since_ms == 0
            && x.text == rulebook::describe(&x.rule)));
    }

    #[test]
    fn the_note_is_cut_at_200_characters() {
        let long = format!("Never risk more than 1% a trade {}", "really ".repeat(60));
        let r = read_book(&long);
        assert_eq!(r.rules.len(), 1);
        assert_eq!(r.rules[0].rule.note.chars().count(), 200);
    }

    #[test]
    fn clock_times_in_every_style() {
        let times = |s: &str| scan(s, true).times;
        assert_eq!(times("between 8am and 5pm"), vec![480, 1020]);
        assert_eq!(times("from 08:00 to 17:00"), vec![480, 1020]);
        assert_eq!(times("8 am to 5 pm"), vec![480, 1020]);
        assert_eq!(times("8:30am till 4.45pm"), vec![510, 1005]);
        assert_eq!(times("10 a.m. to 2 p.m."), vec![600, 840]);
        assert_eq!(times("until midday"), vec![720]);
        assert_eq!(times("12 noon"), vec![720]);
        assert_eq!(times("after midnight"), vec![0]);
        assert_eq!(times("12am to 12pm"), vec![0, 720]);
        assert!(scan("at 25:00", true).bad);
        assert!(scan("at 13pm", true).bad);
        // Not clock times: ratios, durations and counts.
        let s = scan("at least 1:2 for 30 minutes, 2 trades", true);
        assert!(s.times.is_empty() && !s.bad && s.ratios == vec![(1.0, 2.0)]);
        let hours = |text: &str| {
            one(text)
                .when
                .hours
                .map(|h| (h.from_min, h.to_min, h.utc_offset_min))
        };
        let zone = |text: &str| one(text).when.hours.map(|h| h.zone);
        assert_eq!(
            hours("only trade between 8am and 5pm london"),
            Some((480, 1020, 0))
        );
        assert_eq!(
            zone("only trade between 8am and 5pm london"),
            Some(Zone::London)
        );
        assert_eq!(
            zone("only trade between 8am and 5pm utc"),
            Some(Zone::Fixed)
        );
        assert_eq!(
            zone("only trade between 8am and 5pm new york"),
            Some(Zone::NewYork)
        );
        assert_eq!(
            hours("only trade between 8am and 5pm new york"),
            Some((480, 1020, -300))
        );
        assert_eq!(
            hours("only trade from 08:00 to 17:00 EST"),
            Some((480, 1020, -300))
        );
        assert_eq!(hours("after 7pm no trading"), Some((0, 1140, 0)));
        assert_eq!(hours("no trading before 8am"), Some((480, 0, 0)));
        assert_eq!(
            hours("no trading between 10pm and 6am"),
            Some((360, 1320, 0))
        );
        assert_eq!(
            hours("only trade between 10pm and 6am"),
            Some((1320, 360, 0))
        );
    }

    #[test]
    fn weekday_names_ranges_and_negations() {
        let days = |s: &str| parse_days(&tokens(s));
        assert_eq!(days("monday to friday"), vec![1, 2, 3, 4, 5]);
        assert_eq!(days("Mon-Fri"), vec![1, 2, 3, 4, 5]);
        assert_eq!(days("weekdays"), vec![1, 2, 3, 4, 5]);
        assert_eq!(days("friday to monday"), vec![1, 5, 6, 7]);
        assert_eq!(days("tuesday and thursday"), vec![2, 4]);
        assert_eq!(days("saturdays and sundays"), vec![6, 7]);
        assert_eq!(days("no days named"), Vec::<u8>::new());
        assert_eq!(
            one("no trading on fridays").when.days,
            vec![1, 2, 3, 4, 6, 7]
        );
        assert_eq!(one("not on fridays").when.days, vec![1, 2, 3, 4, 6, 7]);
        assert_eq!(one("only trade tuesday and thursday").when.days, vec![2, 4]);
        assert_eq!(
            one("trade monday to friday only").when.days,
            vec![1, 2, 3, 4, 5]
        );
        let r = one("no trading on fridays");
        assert_eq!(
            (r.limit.metric, r.limit.value, r.action),
            (Metric::OutsideHours, 1.0, Action::Refuse)
        );
    }

    #[test]
    fn a_number_that_is_not_in_the_sentence_is_rejected() {
        let mut r = one("Never risk more than 1% a trade");
        assert!(numbers_come_from("Never risk more than 1% a trade", &r));
        r.limit.value = 7.0;
        assert!(!numbers_come_from("Never risk more than 1% a trade", &r));
        let mut p = one("stop after two losses in a row for two hours");
        assert_eq!(p.action, Action::PauseMinutes(120));
        assert!(numbers_come_from(
            "stop after two losses in a row for two hours",
            &p
        ));
        p.action = Action::PauseMinutes(45);
        assert!(!numbers_come_from(
            "stop after two losses in a row for two hours",
            &p
        ));
        let mut h = one("only trade between 8am and 5pm");
        assert!(numbers_come_from("only trade between 8am and 5pm", &h));
        h.when.hours = Some(Hours {
            from_min: 9 * 60,
            to_min: 17 * 60,
            utc_offset_min: 0,
            zone: Zone::Fixed,
        });
        assert!(!numbers_come_from("only trade between 8am and 5pm", &h));
        let d = one("down 3% on the day and I am done");
        assert_eq!(d.limit.value, -3.0);
        assert!(numbers_come_from("down 3% on the day and I am done", &d));
    }

    #[test]
    fn symbols_scope_and_per_market_metrics() {
        let r = one("no more than 2 trades a day on gold");
        assert_eq!(
            (r.limit.metric, r.when.symbols.clone(), r.when.who),
            (
                Metric::TradesDaySymbol,
                vec!["XAUUSD".to_string()],
                Who::Own
            )
        );
        let r = one("max 1 open trade per market");
        assert_eq!(
            (r.limit.metric, r.when.symbols.is_empty()),
            (Metric::OpenTradesSymbol, true)
        );
        let r = one("never risk more than 0.5% on bitcoin");
        assert_eq!(
            (r.limit.metric, r.when.symbols.clone()),
            (Metric::RiskPct, vec!["BTCUSD".to_string()])
        );
    }
}
