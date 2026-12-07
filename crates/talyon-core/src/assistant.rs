//! The assistant button: a typed or spoken request read into ONE app action, by keywords.
//!
//! "gold m15" opens the chart, "add ema 21" adds a study, "alert me when gold hits 3950" sets an alert,
//! "buy half a lot of gold" fills an order ticket. This is the reader that runs first and needs no model;
//! a small on-device model may later handle only what these words miss, and its answer must pass the same
//! checks. The rules, the owner's, are hard:
//!   * never a guess: every number in an action (price, lots, stop, target, risk, study period) is a number
//!     the request said, as digits or words (`numbers_come_from`); a field the request did not give is left
//!     out (None), never defaulted, and never filled for money;
//!   * nothing is sent: an order request only PREPARES a ticket (`PrepareOrder`); closing or changing an
//!     order opens the positions, where the user acts with one tap. There is no "send" action at all;
//!   * no opinions: "what is gold doing" is `ReadMarket` (the app answers from fixed market-reader
//!     templates); "should I buy gold" is not an action;
//!   * a request the list does not cover is `Unknown`; one that lacks a required piece is `Ask`.
//! Nothing here saves or sends anything: the caller shows what was read.
//!
//! The fixed timeframe codes (`M15`, `H1`...) and the bare study names (`rsi`, `vwap`, `vwap_week`, `bollinger`,
//! `macd`, `volume`, which the app resolves to its presets) are the app's own vocabulary, not numbers the
//! user said. A study with a period is `ema:21` / `sma:200` / `rsi:14`, and that period is checked.
use crate::rules_english::read_book;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Buy,
    Sell,
}

/// The fixed list of things the assistant can ask the app to do. Each is a small data object the app runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AppAction {
    OpenChart {
        symbol: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        timeframe: Option<String>,
    },
    AddStudy {
        study: String,
    },
    RemoveStudy {
        study: String,
    },
    DrawLevel {
        price: f64,
    },
    MarkPrice {
        price: f64,
    },
    SetAlert {
        #[serde(skip_serializing_if = "Option::is_none")]
        symbol: Option<String>,
        price: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        above: Option<bool>,
    },
    ShowPositions,
    ShowHistory,
    ReadMarket {
        #[serde(skip_serializing_if = "Option::is_none")]
        symbol: Option<String>,
    },
    /// A sentence for the rule reader (T3); the app shows what was read and the user confirms it.
    StartRule {
        text: String,
    },
    /// Toggle an automatic chart markup layer (BOS/CHoCH, FVG, iFVG, S/R levels, sessions, swings).
    ToggleOverlay {
        overlay: String,
        show: bool,
    },
    /// Plain-English strategy idea routed to the Strategy Reader (switched off until tested).
    StartStrategy {
        text: String,
    },
    /// Plain-English Pine Script charting or strategy prompt routed to Pine Studio.
    OpenPine {
        prompt: String,
    },
    /// Fills the order ticket; the user taps. Fields the request did not give stay None.
    PrepareOrder {
        side: Side,
        #[serde(skip_serializing_if = "Option::is_none")]
        symbol: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        lots: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        sl: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tp: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        risk_pct: Option<f64>,
    },
}

/// What a request came to. `words` is the fixed read-back of the action (`describe`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reading", rename_all = "snake_case")]
pub enum Reading {
    Action {
        action: AppAction,
        words: String,
    },
    /// Not on the list: "I can't do that yet".
    Unknown {
        message: String,
    },
    /// A required piece is missing or unclear: the question to put to the user.
    /// `pending` is what was understood so far (an order or an alert missing a piece): the app sends it back as
    /// the `context` of the user's next turn, so a short answer ("0.02", "stop 3940") fills the missing field.
    Ask {
        question: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pending: Option<PendingAction>,
    },
}

/// An order ticket or an alert that waits for a missing piece, with the user's earlier turns as typed (`said`):
/// the numbers it holds are checked against ALL the turns, never made up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingAction {
    #[serde(flatten)]
    pub kind: PendingKind,
    #[serde(default)]
    pub said: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PendingKind {
    SetAlert {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        symbol: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        price: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        above: Option<bool>,
    },
    PrepareOrder {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        side: Option<Side>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        symbol: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lots: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sl: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tp: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        risk_pct: Option<f64>,
    },
}

const UNKNOWN: &str = "I can't do that yet";
const LARGE: &str = "That is a large size \u{2014} type it in the ticket";
const LARGE_RISK: &str = "That is a large risk \u{2014} type it in the ticket";
const PRICE_Q: &str = "At what price?";
const WHICH_PRICE: &str = "Which price? I heard more than one number.";
const PIPS_Q: &str =
    "Give it as a price, not pips: I do not know where the market is in this request.";
const ONE_MARKET: &str = "One market at a time: which one?";
const MARKET_Q: &str = "Which market?";
const FRAME_Q: &str =
    "Which timeframe? I have 1, 5, 15 and 30 minutes, 1 and 4 hours, daily, weekly and monthly.";
const SIDE_Q: &str = "Buy or sell?";
const ENTRY_Q: &str =
    "Orders are prepared at the market price. Type a pending entry in the ticket.";
const WHAT_NUMBER: &str = "Say what that number is: lots, stop, target or risk.";
const TWICE: &str = "I heard that more than once. Say it once.";
const ZERO: &str = "The size must be more than zero.";
const PERIOD_Q: &str = "Which period? For example 21 or 50.";
const PERIOD_BAD: &str = "Use a whole number of bars from 2 to 500.";
const ONE_STUDY: &str = "One study at a time: which first?";
const ONE_PERIOD: &str = "One period at a time: which one?";
const RULE_Q: &str = "What should the rule say?";
const BAD_NUMBER: &str = "I could not read one of the numbers. Please say or type it again.";

/// The most lots a request may carry; more is "type it in the ticket".
pub const MAX_LOTS: f64 = 5.0;
/// The most risk in percent a request may carry.
pub const MAX_RISK_PCT: f64 = 10.0;

fn unknown() -> Reading {
    Reading::Unknown {
        message: UNKNOWN.to_string(),
    }
}
fn ask(q: &str) -> Reading {
    Reading::Ask {
        question: q.to_string(),
        pending: None,
    }
}

/// `q` (a question) with what is understood so far, so the next turn can answer it.
fn pend(q: Reading, kind: PendingKind, said: Vec<String>) -> Reading {
    match q {
        Reading::Ask { question, .. } => Reading::Ask {
            question,
            pending: Some(PendingAction { kind, said }),
        },
        other => other,
    }
}

/// An order question a restated answer can settle keeps the order; the size warnings do not.
fn pend_order(q: Reading, side: Option<Side>, r: &Req) -> Reading {
    let keep = matches!(&q, Reading::Ask { question, .. } if [ONE_MARKET, WHAT_NUMBER, TWICE, SIDE_Q].contains(&question.as_str()));
    if !keep {
        return q;
    }
    let symbol = if r.syms.len() > 1 { None } else { r.symbol() };
    pend(
        q,
        PendingKind::PrepareOrder {
            side,
            symbol,
            lots: None,
            sl: None,
            tp: None,
            risk_pct: None,
        },
        vec![r.text.clone()],
    )
}

/// "Buy or sell?" with the size, stop and target the request already gave.
fn pend_side(r: &Req) -> Reading {
    let (lots, sl, tp, risk_pct) = order_fields(r, false).unwrap_or((None, None, None, None));
    let symbol = if r.syms.len() > 1 { None } else { r.symbol() };
    pend(
        ask(SIDE_Q),
        PendingKind::PrepareOrder {
            side: None,
            symbol,
            lots,
            sl,
            tp,
            risk_pct,
        },
        vec![r.text.clone()],
    )
}
fn act(a: AppAction) -> Reading {
    let words = describe(&a);
    Reading::Action { action: a, words }
}

// ---------------------------------------------------------------------------
// Words, numbers, timeframes, markets
// ---------------------------------------------------------------------------

fn push_piece(p: &str, out: &mut Vec<String>, bad: &mut bool) {
    let p = p.trim_end_matches('.');
    let p = if p.starts_with('.') && !p.chars().nth(1).is_some_and(|c| c.is_ascii_digit()) {
        p.trim_start_matches('.')
    } else {
        p
    };
    if p.is_empty() {
        return;
    }
    let first = p.chars().next().unwrap_or(' ');
    if first.is_ascii_digit() || first == '.' {
        let end = p
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(p.len());
        let (num, rest) = p.split_at(end);
        if num.matches('.').count() > 1 || num.parse::<f64>().is_err() {
            *bad = true;
            out.push(p.to_string());
            return;
        }
        out.push(num.to_string());
        if let Some(r) = rest.strip_prefix('%') {
            out.push("%".to_string());
            if !r.is_empty() {
                out.push(r.to_string());
            }
        } else if !rest.is_empty() {
            out.push(rest.to_string());
        }
        return;
    }
    for pre in ["ema", "sma", "rsi"] {
        if let Some(d) = p.strip_prefix(pre) {
            if !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()) {
                out.push(pre.to_string());
                out.push(d.to_string());
                return;
            }
        }
    }
    out.push(p.to_string());
}

/// "3,950.5" as "3950.5"; None when the commas are not thousands separators ("1,5" is two numbers).
fn thousands(chunk: &str) -> Option<String> {
    if !chunk.contains(',') {
        return None;
    }
    let all_digit = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit());
    let parts: Vec<&str> = chunk.split(',').collect();
    if !(parts[0].len() <= 3 && all_digit(parts[0])) {
        return None;
    }
    for (k, p) in parts.iter().enumerate().skip(1) {
        let p: &str = p;
        let last = k == parts.len() - 1;
        let (int, frac) = if last {
            p.split_once('.').unwrap_or((p, ""))
        } else {
            (p, "")
        };
        if int.len() != 3 || !all_digit(int) {
            return None;
        }
        if !frac.is_empty() && !all_digit(frac) {
            return None;
        }
    }
    Some(parts.join(""))
}

/// Lower-case words, apostrophes dropped ("what's" is "whats"), hyphens as spaces ("thirty-nine"), digits split from
/// their units ("15m", "1%", "0.02lots"), thousands commas removed. The flag is true when a number could not be read.
fn tokens(text: &str) -> (Vec<String>, bool) {
    let lower = text.to_lowercase().replace(['\u{2019}', '\''], "");
    let sep = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '$' | '\u{a3}'
                    | '\u{20ac}'
                    | '-'
                    | '/'
                    | '('
                    | ')'
                    | '"'
                    | '?'
                    | '!'
                    | ';'
                    | ':'
                    | '='
                    | '*'
                    | '['
                    | ']'
                    | '\u{201c}'
                    | '\u{201d}'
                    | '\u{2013}'
                    | '\u{2014}'
                    | '+'
                    | '_'
                    | '#'
                    | '@'
            )
    };
    let mut out = Vec::new();
    let mut bad = false;
    for chunk in lower.split(sep) {
        let chunk = chunk
            .trim_end_matches(|c: char| c == '.' || c == ',')
            .trim_start_matches(',');
        if chunk.is_empty() {
            continue;
        }
        if let Some(n) = thousands(chunk) {
            push_piece(&n, &mut out, &mut bad);
            continue;
        }
        for piece in chunk.split(',') {
            if !piece.is_empty() {
                push_piece(piece, &mut out, &mut bad);
            }
        }
    }
    (out, bad)
}

fn small(t: &str) -> Option<u64> {
    Some(match t {
        "one" => 1,
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        _ => return None,
    })
}

fn teen(t: &str) -> Option<u64> {
    Some(match t {
        "ten" => 10,
        "eleven" => 11,
        "twelve" => 12,
        "thirteen" => 13,
        "fourteen" => 14,
        "fifteen" => 15,
        "sixteen" => 16,
        "seventeen" => 17,
        "eighteen" => 18,
        "nineteen" => 19,
        _ => return None,
    })
}

fn tens(t: &str) -> Option<u64> {
    Some(match t {
        "twenty" => 20,
        "thirty" => 30,
        "forty" => 40,
        "fifty" => 50,
        "sixty" => 60,
        "seventy" => 70,
        "eighty" => 80,
        "ninety" => 90,
        _ => return None,
    })
}

fn zero_word(t: &str) -> bool {
    matches!(t, "zero" | "nought" | "naught" | "nil")
}

/// A digit said after "point": "nought point nought two" is 0.02.
fn digit_word(t: &str) -> Option<char> {
    if zero_word(t) || t == "oh" {
        return Some('0');
    }
    small(t).and_then(|v| char::from_digit(v as u32, 10))
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Start,
    Unit,
    Teen,
    Tens,
    Hundred,
    Thousand,
    And,
}

/// A number said in words at `i`: the value and how many tokens it took. "thirty nine hundred" is 3900, "three
/// thousand nine hundred and fifty" 3950, "nought point nought two" 0.02, "half a percent" 0.5, "one and a half" 1.5.
fn word_num(toks: &[String], i: usize) -> Option<(f64, usize)> {
    let t = |k: usize| toks.get(k).map(String::as_str).unwrap_or("");
    if matches!(t(i), "half" | "quarter") {
        let v = if t(i) == "half" { 0.5 } else { 0.25 };
        let n = if matches!(t(i + 1), "a" | "an")
            && matches!(
                t(i + 2),
                "percent" | "per" | "lot" | "lots" | "hour" | "pip"
            ) {
            2
        } else {
            1
        };
        return Some((v, n));
    }
    if t(i) == "a" && t(i + 1) == "percent" {
        return Some((1.0, 1));
    }
    // "one" as a pronoun or a count of things is not a number here.
    if t(i) == "one"
        && matches!(
            t(i + 1),
            "market"
                | "markets"
                | "symbol"
                | "pair"
                | "instrument"
                | "time"
                | "of"
                | "another"
                | "other"
                | "more"
                | "thing"
                | "study"
        )
    {
        return None;
    }
    let mut j = i;
    let mut int: u64 = 0;
    let mut have_int = false;
    if zero_word(t(i)) {
        have_int = true;
        j = i + 1;
    } else {
        let (mut total, mut cur, mut last) = (0u64, 0u64, Kind::Start);
        loop {
            let w = t(j);
            if let Some(v) = small(w) {
                let ok = match last {
                    Kind::Tens => cur % 10 == 0,
                    Kind::Start | Kind::Hundred | Kind::Thousand | Kind::And => cur % 100 == 0,
                    _ => false,
                };
                if !ok {
                    break;
                }
                cur += v;
                last = Kind::Unit;
            } else if let Some(v) = teen(w) {
                if !matches!(
                    last,
                    Kind::Start | Kind::Hundred | Kind::Thousand | Kind::And
                ) || cur % 100 != 0
                {
                    break;
                }
                cur += v;
                last = Kind::Teen;
            } else if let Some(v) = tens(w) {
                if !matches!(
                    last,
                    Kind::Start | Kind::Hundred | Kind::Thousand | Kind::And
                ) || cur % 100 != 0
                {
                    break;
                }
                cur += v;
                last = Kind::Tens;
            } else if w == "hundred" {
                if !matches!(last, Kind::Unit | Kind::Teen | Kind::Tens) || !(1..=99).contains(&cur)
                {
                    break;
                }
                cur *= 100;
                last = Kind::Hundred;
            } else if w == "thousand" {
                if !matches!(last, Kind::Unit | Kind::Teen | Kind::Tens | Kind::Hundred) || cur == 0
                {
                    break;
                }
                total += cur * 1000;
                cur = 0;
                last = Kind::Thousand;
            } else if w == "and" {
                let next = t(j + 1);
                if matches!(last, Kind::Hundred | Kind::Thousand)
                    && (small(next).is_some() || teen(next).is_some() || tens(next).is_some())
                {
                    last = Kind::And;
                } else {
                    break;
                }
            } else {
                break;
            }
            j += 1;
        }
        if last == Kind::And {
            j -= 1;
        } // a trailing "and" is not part of the number
        if j > i {
            have_int = true;
        }
        int = total + cur;
    }
    // "point" and the digits after it.
    let mut frac = String::new();
    if t(j) == "point" {
        let mut k = j + 1;
        while let Some(d) = digit_word(t(k)) {
            frac.push(d);
            k += 1;
        }
        if !frac.is_empty() {
            j = k;
        }
    }
    if !have_int && frac.is_empty() {
        return None;
    }
    let mut v: f64 = if frac.is_empty() {
        int as f64
    } else {
        format!("{int}.{frac}").parse().unwrap_or(0.0)
    };
    if frac.is_empty() && have_int && t(j) == "and" && t(j + 1) == "a" && t(j + 2) == "half" {
        v += 0.5;
        j += 3;
    }
    Some((v, j - i))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Unit {
    None,
    Percent,
    Lots,
    Pips,
}

/// A number in the request: its value, the tokens it takes (`start..val_end` the number, `..end` with its unit).
#[derive(Debug, Clone)]
struct Num {
    v: f64,
    start: usize,
    end: usize,
    unit: Unit,
}

/// Every number in the tokens, in order, digits and words alike.
fn scan_nums(toks: &[String]) -> Vec<Num> {
    let t = |k: usize| toks.get(k).map(String::as_str).unwrap_or("");
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let w = toks[i].as_str();
        let first = w.chars().next().unwrap_or(' ');
        let (mut v, mut n): (f64, usize) =
            if first.is_ascii_digit() || (first == '.' && w.len() > 1) {
                match w.parse::<f64>() {
                    Ok(x) => (x, 1),
                    Err(_) => {
                        i += 1;
                        continue;
                    }
                }
            } else if let Some((x, c)) = word_num(toks, i) {
                (x, c)
            } else {
                i += 1;
                continue;
            };
        if (first.is_ascii_digit() || first == '.')
            && t(i + 1) == "and"
            && t(i + 2) == "a"
            && t(i + 3) == "half"
        {
            v += 0.5;
            n += 3;
        }
        let mut end = i + n;
        if t(end) == "k" {
            v *= 1000.0;
            end += 1;
        }
        let unit = match t(end) {
            "%" | "percent" | "pct" => {
                end += 1;
                Unit::Percent
            }
            "per" if t(end + 1) == "cent" => {
                end += 2;
                Unit::Percent
            }
            "lot" | "lots" => {
                end += 1;
                Unit::Lots
            }
            "pip" | "pips" | "point" | "points" => {
                end += 1;
                Unit::Pips
            }
            _ => Unit::None,
        };
        out.push(Num {
            v,
            start: i,
            end,
            unit,
        });
        i = end.max(i + 1);
    }
    out
}

const FRAME_CODES: &[(&str, &str)] = &[
    ("m1", "M1"),
    ("m5", "M5"),
    ("m15", "M15"),
    ("m30", "M30"),
    ("h1", "H1"),
    ("h4", "H4"),
    ("d1", "D1"),
    ("w1", "W1"),
    ("mn", "MN"),
    ("mn1", "MN"),
];

/// Minutes in one of a timeframe word: "5 minutes", "an hour", "daily".
fn frame_unit(t: &str) -> Option<f64> {
    Some(match t {
        "m" | "min" | "mins" | "minute" | "minutes" => 1.0,
        "h" | "hr" | "hrs" | "hour" | "hours" | "hourly" => 60.0,
        "d" | "day" | "days" | "daily" => 1440.0,
        "w" | "week" | "weeks" | "weekly" => 10080.0,
        "mn" | "month" | "months" | "monthly" => 43200.0,
        _ => return None,
    })
}

fn frame_name(minutes: f64) -> Option<&'static str> {
    [
        (1.0, "M1"),
        (5.0, "M5"),
        (15.0, "M15"),
        (30.0, "M30"),
        (60.0, "H1"),
        (240.0, "H4"),
        (1440.0, "D1"),
        (10080.0, "W1"),
        (43200.0, "MN"),
    ]
    .iter()
    .find(|(m, _)| (m - minutes).abs() < 1e-9)
    .map(|(_, n)| *n)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Frame {
    None,
    One(&'static str),
    Bad,
}

/// The timeframe named, marking its tokens used. Bad: a timeframe the app does not have, or two of them.
fn read_frames(toks: &[String], nums: &[Num], used: &mut [bool]) -> Frame {
    let t = |k: usize| toks.get(k).map(String::as_str).unwrap_or("");
    let mut found: Vec<&'static str> = Vec::new();
    let mut bad = false;
    for n in nums {
        if n.unit != Unit::None || used[n.start] {
            continue;
        }
        if let Some(mult) = frame_unit(t(n.end)) {
            match frame_name(n.v * mult) {
                Some(f) => {
                    found.push(f);
                    for k in n.start..=n.end {
                        used[k] = true;
                    }
                }
                None => {
                    if !matches!(t(n.end), "hourly" | "daily" | "weekly" | "monthly") {
                        bad = true;
                    }
                }
            }
        }
    }
    for i in 0..toks.len() {
        if used[i] {
            continue;
        }
        let w = toks[i].as_str();
        if let Some((_, f)) = FRAME_CODES.iter().find(|(c, _)| *c == w) {
            found.push(*f);
            used[i] = true;
            continue;
        }
        let f = match w {
            "hourly" => Some("H1"),
            "daily" => Some("D1"),
            "weekly" => Some("W1"),
            "monthly" => Some("MN"),
            _ => None,
        };
        if let Some(f) = f {
            found.push(f);
            used[i] = true;
            continue;
        }
        if w == "an" && t(i + 1) == "hour" {
            found.push("H1");
            used[i] = true;
            used[i + 1] = true;
        }
    }
    found.sort_unstable();
    found.dedup();
    if bad || found.len() > 1 {
        Frame::Bad
    } else if let Some(f) = found.first() {
        Frame::One(*f)
    } else {
        Frame::None
    }
}

/// Market words and the app's symbol for each; longer phrases win ("s&p 500" over "s&p").
const SYMBOLS: &[(&[&str], &str)] = &[
    (&["gold"], "XAUUSD"),
    (&["xau"], "XAUUSD"),
    (&["xauusd"], "XAUUSD"),
    (&["xau", "usd"], "XAUUSD"),
    (&["bitcoin"], "BTCUSD"),
    (&["btc"], "BTCUSD"),
    (&["btcusd"], "BTCUSD"),
    (&["btc", "usd"], "BTCUSD"),
    (&["ethereum"], "ETHUSD"),
    (&["eth"], "ETHUSD"),
    (&["ethusd"], "ETHUSD"),
    (&["silver"], "XAGUSD"),
    (&["xag"], "XAGUSD"),
    (&["xagusd"], "XAGUSD"),
    (&["oil"], "USOIL"),
    (&["crude"], "USOIL"),
    (&["wti"], "USOIL"),
    (&["usoil"], "USOIL"),
    (&["brent"], "UKOIL"),
    (&["nasdaq"], "NAS100"),
    (&["nas100"], "NAS100"),
    (&["nas"], "NAS100"),
    (&["us100"], "NAS100"),
    (&["ustec"], "NAS100"),
    (&["nas", "100"], "NAS100"),
    (&["us", "100"], "NAS100"),
    (&["dax"], "GER40"),
    (&["dax40"], "GER40"),
    (&["ger40"], "GER40"),
    (&["ger", "40"], "GER40"),
    (&["s&p"], "SP500"),
    (&["s&p", "500"], "SP500"),
    (&["sp500"], "SP500"),
    (&["sp", "500"], "SP500"),
    (&["us500"], "SP500"),
    (&["spx"], "SP500"),
    (&["dow"], "US30"),
    (&["dow", "jones"], "US30"),
    (&["us30"], "US30"),
    (&["us", "30"], "US30"),
    (&["ftse"], "UK100"),
    (&["ftse", "100"], "UK100"),
    (&["uk100"], "UK100"),
    (&["nikkei"], "JP225"),
    (&["jp225"], "JP225"),
    (&["eurusd"], "EURUSD"),
    (&["euro"], "EURUSD"),
    (&["euro", "dollar"], "EURUSD"),
    (&["eur", "usd"], "EURUSD"),
    (&["gbpusd"], "GBPUSD"),
    (&["cable"], "GBPUSD"),
    (&["sterling"], "GBPUSD"),
    (&["pound", "dollar"], "GBPUSD"),
    (&["gbp", "usd"], "GBPUSD"),
    (&["usdjpy"], "USDJPY"),
    (&["yen"], "USDJPY"),
    (&["dollar", "yen"], "USDJPY"),
    (&["usd", "jpy"], "USDJPY"),
    (&["audusd"], "AUDUSD"),
    (&["aussie"], "AUDUSD"),
    (&["aud", "usd"], "AUDUSD"),
    (&["usdcad"], "USDCAD"),
    (&["loonie"], "USDCAD"),
    (&["usd", "cad"], "USDCAD"),
    (&["usdchf"], "USDCHF"),
    (&["swissy"], "USDCHF"),
    (&["dollar", "swiss"], "USDCHF"),
    (&["usd", "chf"], "USDCHF"),
    (&["nzdusd"], "NZDUSD"),
    (&["kiwi"], "NZDUSD"),
    (&["eurgbp"], "EURGBP"),
    (&["eurjpy"], "EURJPY"),
    (&["gbpjpy"], "GBPJPY"),
];

/// The markets a message names, in order, each once: "XAUUSD (Gold)" is one
/// market, "BTC USD" bitcoin, "oil" USOIL. Emoji, bullets and other marks are
/// spaces, so "🟢BUY GOLD" names gold.
pub fn markets_named(text: &str) -> Vec<&'static str> {
    let cleaned: String = text
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '&' | '.' | ',' | '\'') {
                c
            } else {
                ' '
            }
        })
        .collect();
    let (toks, _) = tokens(&cleaned);
    let mut used = vec![false; toks.len()];
    read_symbols(&toks, &mut used)
}

/// The markets named, in order, marking their tokens used.
fn read_symbols(toks: &[String], used: &mut [bool]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let mut best: Option<(usize, &'static str)> = None;
        for &(words, sym) in SYMBOLS {
            let n = words.len();
            if i + n <= toks.len()
                && words.iter().enumerate().all(|(k, w)| toks[i + k] == *w)
                && best.map_or(true, |(bn, _)| n > bn)
            {
                best = Some((n, sym));
            }
        }
        match best {
            Some((n, sym)) => {
                if !out.contains(&sym) {
                    out.push(sym);
                }
                for k in i..i + n {
                    used[k] = true;
                }
                i += n;
            }
            None => i += 1,
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The request
// ---------------------------------------------------------------------------

struct Req {
    text: String,
    toks: Vec<String>,
    /// The tokens joined with a space at each end, for whole-word phrase matches.
    s: String,
    nums: Vec<Num>,
    /// Tokens taken by a market or a timeframe.
    used: Vec<bool>,
    /// Tokens inside any number (value and unit).
    in_num: Vec<bool>,
    frame: Frame,
    syms: Vec<&'static str>,
    bad: bool,
}

impl Req {
    fn new(text: &str) -> Req {
        let text: String = text.chars().take(500).collect();
        let (toks, bad) = tokens(&text);
        let nums = scan_nums(&toks);
        let mut used = vec![false; toks.len()];
        let syms = read_symbols(&toks, &mut used);
        let frame = read_frames(&toks, &nums, &mut used);
        let mut in_num = vec![false; toks.len()];
        for n in &nums {
            for k in n.start..n.end.min(toks.len()) {
                in_num[k] = true;
            }
        }
        let s = format!(" {} ", toks.join(" "));
        Req {
            text,
            toks,
            s,
            nums,
            used,
            in_num,
            frame,
            syms,
            bad,
        }
    }

    /// Numbers that are not part of a market name or a timeframe.
    fn free(&self) -> Vec<&Num> {
        self.nums.iter().filter(|n| !self.used[n.start]).collect()
    }
    fn has(&self, list: &[&str]) -> bool {
        self.toks.iter().any(|t| list.contains(&t.as_str()))
    }
    fn phrase(&self, list: &[&str]) -> bool {
        list.iter().any(|p| self.s.contains(&format!(" {p} ")))
    }
    fn symbol(&self) -> Option<String> {
        self.syms.first().map(|s| s.to_string())
    }
}

fn one_price(r: &Req) -> Result<f64, Reading> {
    let free = r.free();
    if free.is_empty() {
        return Err(ask(PRICE_Q));
    }
    if free.len() > 1 {
        return Err(ask(WHICH_PRICE));
    }
    let n = free[0];
    match n.unit {
        Unit::Pips => return Err(ask(PIPS_Q)),
        Unit::Percent | Unit::Lots => return Err(ask(PRICE_Q)),
        Unit::None => {}
    }
    if n.v <= 0.0 {
        return Err(ask(PRICE_Q));
    }
    Ok(n.v)
}

const RULE_LEADS: &[&str] = &[
    "make me a rule",
    "make a rule",
    "make a new rule",
    "add a rule",
    "add a new rule",
    "add rule",
    "new rule",
    "start a rule",
    "start a new rule",
    "create a rule",
    "create a new rule",
    "set a rule",
    "set up a rule",
    "write a rule",
    "make rule",
    "rule that",
    "rule saying",
    "rule says",
    "a rule to",
    "a rule for",
    "rule for me",
];

const STRATEGY_LEADS: &[&str] = &[
    "build me a strategy",
    "build a strategy",
    "build a new strategy",
    "make me a strategy",
    "make a strategy",
    "make a new strategy",
    "create a strategy",
    "create a new strategy",
    "start a strategy",
    "new strategy",
    "design a strategy",
    "write a strategy",
    "strategy for",
    "strategy that",
    "strategy on",
    "strategy:",
];

const PINE_LEADS: &[&str] = &[
    "write a pine script",
    "write pine script",
    "create a pine script",
    "create pine script",
    "build a pine script",
    "build pine script",
    "make a pine script",
    "make pine script",
    "generate a pine script",
    "generate pine script",
    "pine script for",
    "pine script",
    "pinescript for",
    "pinescript",
    "write a pine indicator",
    "create a pine indicator",
    "pine indicator for",
    "pine indicator",
    "write a pine strategy",
    "create a pine strategy",
    "pine strategy for",
    "pine strategy",
    "open pine studio",
];

fn lead_remainder(text: &str, leads: &[&str]) -> Option<String> {
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return None;
    }
    let mut best: Option<(usize, usize)> = None;
    for p in leads {
        if let Some(i) = lower.find(p) {
            let e = i + p.len();
            let boundary = lower[e..]
                .chars()
                .next()
                .map_or(true, |c| !c.is_alphanumeric());
            if boundary && best.map_or(true, |(bi, be)| i < bi || (i == bi && e > be)) {
                best = Some((i, e));
            }
        }
    }
    let (_, end) = best?;
    let mut rest = text
        .get(end..)?
        .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | ',' | '-' | '.'));
    for w in [
        "that ", "saying ", "says ", "to ", "for me ", "for ", "with ",
    ] {
        if rest.to_lowercase().starts_with(w) {
            if let Some(r) = rest.get(w.len()..) {
                rest = r;
            }
            break;
        }
    }
    Some(rest.trim().to_string())
}

/// The words after "make a rule ..." as typed; Some("") when nothing follows.
fn rule_remainder(text: &str) -> Option<String> {
    lead_remainder(text, RULE_LEADS)
}

fn overlay_target(r: &Req) -> Option<&'static str> {
    if r.has(&["ifvg", "ifvgs"])
        || r.phrase(&[
            "inverse gap",
            "inverse gaps",
            "inverse fvg",
            "inverse fair value",
        ])
    {
        return Some("ifvg");
    }
    if r.has(&["fvg", "fvgs", "imbalance", "imbalances"])
        || r.phrase(&["fair value gap", "fair value gaps"])
    {
        return Some("fvg");
    }
    if r.has(&["bos", "choch", "mss", "structure"])
        || r.phrase(&[
            "market structure",
            "break of structure",
            "change of character",
        ])
    {
        return Some("structure");
    }
    if r.has(&["sessions"])
        || r.phrase(&[
            "session high",
            "session highs",
            "session low",
            "session lows",
            "session levels",
            "session boxes",
        ])
    {
        return Some("sessions");
    }
    if r.has(&["swings"]) || r.phrase(&["swing highs", "swing lows", "swing points"]) {
        return Some("swings");
    }
    if r.free().is_empty()
        && (r.phrase(&[
            "support and resistance",
            "sr zones",
            "sr levels",
            "s r zones",
            "auto levels",
        ]) || r.has(&["zones"]))
    {
        return Some("levels");
    }
    None
}

fn overlay_label(overlay: &str) -> &'static str {
    match overlay {
        "structure" => "BOS / CHoCH / MSS",
        "fvg" => "Fair value gaps (FVG)",
        "ifvg" => "Inverse gaps (iFVG)",
        "levels" => "S/R zones",
        "sessions" => "Session high / low",
        "swings" => "Swings (HH/HL)",
        _ => "Chart overlay",
    }
}

const ADVICE: &[&str] = &[
    "should",
    "shall",
    "predict",
    "prediction",
    "forecast",
    "opinion",
    "think",
    "bullish",
    "bearish",
    "advise",
    "advice",
    "recommend",
    "tip",
    "tips",
    "worth",
    "safe",
    "likely",
    "go up",
    "going up",
    "go down",
    "going down",
    "good time",
    "bad time",
    "buy or sell",
    "sell or buy",
];
const NEG: &[&str] = &[
    "never", "dont", "not", "no", "cant", "cannot", "avoid", "wont", "mustnt", "shouldnt",
    "without",
];
const UNSUPPORTED: &[&str] = &[
    "trendline",
    "trendlines",
    "trend line",
    "fibonacci",
    "fib",
    "fibs",
    "channel",
    "channels",
    "rectangle",
    "arrow",
    "triangle",
    "stochastic",
    "stoch",
    "atr",
    "adx",
    "ichimoku",
    "pivot",
    "pivots",
    "supertrend",
    "cci",
    "obv",
    "sar",
    "parabolic",
    "keltner",
    "donchian",
    "heikin",
    "heiken",
];
const HISTORY: &[&str] = &[
    "history",
    "histories",
    "past trades",
    "closed trades",
    "old trades",
    "trade log",
    "journal",
    "previous trades",
    "what did i trade",
    "trade record",
];
const POSITIONS: &[&str] = &[
    "positions",
    "position",
    "open trades",
    "open trade",
    "open orders",
    "my trades",
    "current trades",
    "live trades",
    "exposure",
    "what am i in",
    "what do i have open",
    "whats open",
    "what is open",
    "my orders",
    "running trades",
    "pending orders",
    "portfolio",
];
const READ_ANY: &[&str] = &[
    "market read",
    "market reader",
    "read the market",
    "read the markets",
    "read market",
    "market notes",
    "market summary",
    "market update",
    "briefing",
    "brief me",
    "catch me up",
    "market doing",
    "markets doing",
    "how is the market",
];
const READ_SYM: &[&str] = &[
    "doing",
    "happening",
    "going on",
    "up to",
    "looking",
    "how is",
    "hows",
    "how are",
    "whats",
    "what is",
    "where is",
    "wheres",
    "how much is",
    "trading at",
    "price",
    "price of",
    "update on",
    "tell me about",
    "talk me through",
    "walk me through",
    "news on",
    "anything on",
    "read",
    "summary of",
];
const UP: &[&str] = &[
    "above", "over", "rises", "rise", "higher", "climbs", "exceeds", "goes up", "up to",
];
const DOWN: &[&str] = &[
    "below",
    "under",
    "falls",
    "fall",
    "drops",
    "drop",
    "lower",
    "dips",
    "dip",
    "down to",
    "goes down",
    "less than",
];
const QUESTION_FIRST: &[&str] = &[
    "what", "whats", "why", "which", "who", "how", "hows", "when", "whens", "where", "wheres",
];
const REMOVE: &[&str] = &[
    "remove", "delete", "hide", "drop", "clear", "disable", "kill", "strip", "off",
];
const ADD: &[&str] = &[
    "add", "show", "put", "plot", "apply", "enable", "display", "overlay", "load", "bring", "on",
];
const CHART_FILLER: &[&str] = &[
    "open",
    "show",
    "me",
    "the",
    "a",
    "an",
    "my",
    "chart",
    "charts",
    "graph",
    "screen",
    "page",
    "view",
    "market",
    "go",
    "to",
    "switch",
    "take",
    "bring",
    "up",
    "pull",
    "load",
    "please",
    "can",
    "could",
    "you",
    "would",
    "i",
    "id",
    "like",
    "want",
    "wanna",
    "see",
    "look",
    "at",
    "lets",
    "let",
    "us",
    "on",
    "in",
    "of",
    "for",
    "and",
    "with",
    "then",
    "timeframe",
    "time",
    "frame",
    "tf",
    "back",
    "change",
    "set",
    "use",
    "into",
    "display",
    "jump",
    "navigate",
    "goto",
    "check",
    "hey",
    "hi",
    "ok",
    "okay",
    "thanks",
    "thank",
    "now",
    "just",
    "so",
    "pair",
    "symbol",
    "instrument",
    "candles",
];
const ORDER_FILLER: &[&str] = &[
    "buy",
    "sell",
    "long",
    "short",
    "go",
    "going",
    "now",
    "please",
    "a",
    "an",
    "the",
    "my",
    "at",
    "market",
    "order",
    "trade",
    "ticket",
    "place",
    "send",
    "submit",
    "execute",
    "enter",
    "open",
    "new",
    "me",
    "i",
    "want",
    "to",
    "would",
    "like",
    "can",
    "you",
    "could",
    "lets",
    "let",
    "us",
    "for",
    "of",
    "on",
    "in",
    "with",
    "and",
    "lots",
    "lot",
    "size",
    "sized",
    "stop",
    "stops",
    "sl",
    "stoploss",
    "loss",
    "tp",
    "target",
    "targets",
    "profit",
    "takeprofit",
    "take",
    "risk",
    "risking",
    "risks",
    "limit",
    "hey",
    "ok",
    "okay",
    "thanks",
    "instant",
    "instantly",
    "quick",
    "quickly",
    "just",
    "some",
    "up",
    "out",
    "half",
    "all",
    "everything",
    "it",
    "position",
    "positions",
    "trades",
    "close",
    "exit",
    "flatten",
    "closing",
    "get",
    "that",
    "this",
    "one",
    "percent",
    "per",
    "cent",
    "pips",
    "pip",
    "points",
    "point",
    "price",
    "level",
    "around",
    "near",
    "about",
    "set",
    "put",
    "by",
    "from",
    "is",
    "entry",
    "ticket",
];

/// Which study words the request has: "vwap", "ema", "sma", "rsi", "bollinger", "macd", "volume".
fn study_kinds(r: &Req) -> Vec<&'static str> {
    let mut k: Vec<&'static str> = Vec::new();
    for t in &r.toks {
        let kind = match t.as_str() {
            "vwap" => "vwap",
            "ema" | "emas" => "ema",
            "sma" => "sma",
            "rsi" => "rsi",
            "macd" => "macd",
            "bollinger" | "bollingers" | "bb" | "bands" | "band" => "bollinger",
            "volume" | "volumes" => "volume",
            _ => continue,
        };
        if !k.contains(&kind) {
            k.push(kind);
        }
    }
    if r.phrase(&["exponential moving average", "exponential moving averages"]) {
        if !k.contains(&"ema") {
            k.push("ema");
        }
    } else if r.phrase(&["moving average", "moving averages"])
        && !k.contains(&"ema")
        && !k.contains(&"sma")
    {
        k.push("sma");
    }
    k
}

/// The one study period in the request: Ok(None) when there is none.
fn study_period(r: &Req) -> Result<Option<u32>, Reading> {
    let free = r.free();
    match free.len() {
        0 => Ok(None),
        1 => {
            let n = free[0];
            if n.unit != Unit::None || n.v.fract() != 0.0 || !(2.0..=500.0).contains(&n.v) {
                return Err(ask(PERIOD_BAD));
            }
            Ok(Some(n.v as u32))
        }
        _ => Err(ask(ONE_PERIOD)),
    }
}

/// Where the number is, as the order ticket field it names: 'l' lots, 's' stop, 't' target, 'r' risk, 'e' an entry
/// price, '?' nothing it can tell.
fn label(r: &Req, n: &Num) -> char {
    const FILL: &[&str] = &[
        "to", "of", "is", "a", "the", "price", "level", "my", "on", "with", "for", "set", "put",
        "order", "about", "by",
    ];
    let mut at = false;
    let mut k = n.start;
    let mut steps = 0;
    while k > 0 && steps < 3 {
        k -= 1;
        steps += 1;
        let w = r.toks[k].as_str();
        match w {
            "stop" | "stops" | "sl" | "stoploss" | "loss" => return 's',
            "tp" | "target" | "targets" | "profit" | "takeprofit" | "limit" => return 't',
            "risk" | "risking" | "risks" => return 'r',
            "lots" | "lot" | "size" | "sized" | "volume" | "vol" => return 'l',
            "at" | "around" | "near" | "from" | "entry" => at = true,
            _ if FILL.contains(&w) => {}
            _ => break,
        }
    }
    if at {
        return 'e';
    }
    match r.toks.get(n.end).map(String::as_str).unwrap_or("") {
        "stop" | "sl" | "stoploss" => 's',
        "tp" | "target" | "profit" => 't',
        _ => '?',
    }
}

/// An order ticket for `side`. Only what the request says goes in; nothing is defaulted.
fn ticket(r: &Req, side: Side) -> Reading {
    if r.syms.len() > 1 {
        return pend_order(ask(ONE_MARKET), Some(side), r);
    }
    // Every word is about an order, or the request is about something else ("buy a house").
    let stray = r
        .toks
        .iter()
        .enumerate()
        .any(|(i, t)| !(r.used[i] || r.in_num[i] || ORDER_FILLER.contains(&t.as_str())));
    if stray {
        return unknown();
    }
    let (lots, sl, tp, risk) = match order_fields(r, false) {
        Ok(f) => f,
        Err(q) => return pend_order(q, Some(side), r),
    };
    finish_ticket(side, r.symbol(), lots, sl, tp, risk)
}

/// Lots, stop, target and risk named in the request. With `bare_is_lots` (an answer to a question) a bare small
/// number is the size even when it does not follow the side or the market.
fn order_fields(
    r: &Req,
    bare_is_lots: bool,
) -> Result<(Option<f64>, Option<f64>, Option<f64>, Option<f64>), Reading> {
    let (mut lots, mut sl, mut tp, mut risk): (Option<f64>, Option<f64>, Option<f64>, Option<f64>) =
        (None, None, None, None);
    for n in r.free() {
        let which = match n.unit {
            Unit::Lots => 'l',
            Unit::Percent => 'r',
            Unit::Pips => return Err(ask(PIPS_Q)),
            Unit::None => label(r, n),
        };
        let slot = match which {
            'l' => &mut lots,
            's' => &mut sl,
            't' => &mut tp,
            'r' => &mut risk,
            'e' => return Err(ask(ENTRY_Q)),
            _ => {
                // A bare small number right after the side or the market is the size: "buy 0.02 gold".
                let adjacent = n.start > 0
                    && (matches!(
                        r.toks[n.start - 1].as_str(),
                        "buy" | "sell" | "long" | "short"
                    ) || r.used[n.start - 1]);
                if lots.is_none() && (adjacent || bare_is_lots) && n.v < 100.0 {
                    &mut lots
                } else {
                    return Err(ask(WHAT_NUMBER));
                }
            }
        };
        if slot.is_some() {
            return Err(ask(TWICE));
        }
        *slot = Some(n.v);
    }
    Ok((lots, sl, tp, risk))
}

/// The ticket for what was said, after the size checks. Only what the request says goes in.
fn finish_ticket(
    side: Side,
    symbol: Option<String>,
    lots: Option<f64>,
    sl: Option<f64>,
    tp: Option<f64>,
    risk: Option<f64>,
) -> Reading {
    if let Some(v) = lots {
        if v <= 0.0 {
            return ask(ZERO);
        }
        if v > MAX_LOTS {
            return ask(LARGE);
        }
    }
    if let Some(v) = risk {
        if v <= 0.0 {
            return ask(ZERO);
        }
        if v > MAX_RISK_PCT {
            return ask(LARGE_RISK);
        }
    }
    if sl.is_some_and(|v| v <= 0.0) || tp.is_some_and(|v| v <= 0.0) {
        return ask(PRICE_Q);
    }
    act(AppAction::PrepareOrder {
        side,
        symbol,
        lots,
        sl,
        tp,
        risk_pct: risk,
    })
}

/// A request to buy, sell, close or change something. Always a ticket or the positions: never a send.
fn order(r: &Req) -> Option<Reading> {
    let long_ok =
        !r.syms.is_empty() || r.phrase(&["go long", "going long", "go short", "going short"]);
    let buy = r.has(&["buy", "buying"]) || (long_ok && r.has(&["long", "longs"]));
    let sell = r.has(&["sell", "selling"]) || (long_ok && r.has(&["short", "shorts"]));
    let closing = r.has(&["close", "closing", "exit", "flatten"]) || r.phrase(&["get out"]);
    let close_ok = closing
        && (!r.syms.is_empty()
            || r.has(&[
                "trade",
                "trades",
                "position",
                "positions",
                "order",
                "orders",
                "everything",
                "all",
                "half",
                "it",
                "long",
                "short",
                "buy",
                "sell",
            ]));
    let modify = r.has(&[
        "modify",
        "amend",
        "adjust",
        "edit",
        "change",
        "move",
        "trail",
        "tighten",
        "widen",
        "raise",
        "breakeven",
    ]) && r.has(&[
        "stop", "stops", "sl", "tp", "target", "targets", "profit", "order", "orders",
    ]) || r.phrase(&["break even"]);
    let order_verb = (r.has(&["send", "place", "submit", "execute"])
        && r.has(&["order", "orders", "trade", "trades", "ticket"]))
        || r.has(&["ticket"])
        || r.phrase(&[
            "new trade",
            "new order",
            "open a trade",
            "open an order",
            "take a trade",
            "make a trade",
            "place a trade",
            "order ticket",
            "trade ticket",
        ]);

    if modify && !buy && !sell && !closing {
        return Some(act(AppAction::ShowPositions));
    }
    if close_ok {
        let was_long = r.has(&["long", "longs", "buy"]);
        let was_short = r.has(&["short", "shorts", "sell"]);
        return Some(match (was_long, was_short) {
            (true, false) => ticket(r, Side::Sell),
            (false, true) => ticket(r, Side::Buy),
            _ => act(AppAction::ShowPositions),
        });
    }
    if closing {
        return None;
    }
    if buy && sell {
        return Some(pend_side(r));
    }
    if (buy || sell) && r.has(&["position", "positions"]) {
        return Some(act(AppAction::ShowPositions));
    }
    if buy {
        return Some(ticket(r, Side::Buy));
    }
    if sell {
        return Some(ticket(r, Side::Sell));
    }
    if order_verb {
        return Some(pend_side(r));
    }
    None
}

fn route(r: &Req) -> Reading {
    if r.bad {
        return ask(BAD_NUMBER);
    }
    if r.toks.is_empty() {
        return unknown();
    }

    // "Make a rule ...": the rest goes to the rule reader.
    if let Some(rest) = rule_remainder(&r.text) {
        return if rest.chars().count() < 4 {
            ask(RULE_Q)
        } else {
            act(AppAction::StartRule { text: rest })
        };
    }
    // "Write a pine script ..." / "Pine indicator ...": opens Pine Studio with the AI composer prompt.
    if let Some(rest) = lead_remainder(&r.text, PINE_LEADS) {
        let lower_full = r.text.to_lowercase();
        let prompt = if rest.is_empty() {
            r.text.trim().to_string()
        } else if lower_full.contains("indicator") && !rest.to_lowercase().contains("indicator") {
            format!("indicator {rest}")
        } else {
            rest
        };
        return act(AppAction::OpenPine { prompt });
    }
    // "Build a strategy ...": opens the Strategy Reader with the description.
    if let Some(rest) = lead_remainder(&r.text, STRATEGY_LEADS) {
        return if rest.chars().count() < 4 {
            ask(
                "Describe the strategy: market, timeframe and setup, for example \"gold H1 BOS with strong close\".",
            )
        } else {
            act(AppAction::StartStrategy { text: rest })
        };
    }
    // No opinions, no predictions.
    if r.phrase(ADVICE) {
        return unknown();
    }
    // A sentence the rule reader reads whole is a rule ("never risk more than 1% a trade").
    let sides = r.has(&["buy", "sell", "long", "short"]);
    if !sides {
        let b = read_book(&r.text);
        if b.rules.len() == 1 && b.unread.is_empty() {
            return act(AppAction::StartRule {
                text: r.text.trim().to_string(),
            });
        }
    }
    if r.has(NEG) || r.phrase(UNSUPPORTED) {
        return unknown();
    }

    if r.phrase(HISTORY) {
        return act(AppAction::ShowHistory);
    }
    if r.phrase(POSITIONS)
        && !sides
        && !r.has(&[
            "close", "closing", "exit", "flatten", "modify", "amend", "adjust", "move", "change",
        ])
    {
        return act(AppAction::ShowPositions);
    }

    // Price alerts.
    let alert = r.has(&[
        "alert",
        "alerts",
        "alarm",
        "notify",
        "notification",
        "notifications",
        "remind",
        "reminder",
        "ping",
        "buzz",
    ]) || r.phrase(&[
        "tell me when",
        "tell me if",
        "let me know when",
        "let me know if",
        "warn me",
        "wake me",
        "message me when",
        "shout when",
        "text me when",
    ]);
    if alert {
        if r.has(&["cancel", "delete", "remove", "clear", "disable", "off"]) {
            return unknown();
        }
        if r.syms.len() > 1 {
            return ask(ONE_MARKET);
        }
        let (up, down) = (r.phrase(UP), r.phrase(DOWN));
        let above = if up && !down {
            Some(true)
        } else if down && !up {
            Some(false)
        } else {
            None
        };
        let price = match one_price(r) {
            Ok(p) => p,
            Err(q) => {
                return pend(
                    q,
                    PendingKind::SetAlert {
                        symbol: r.symbol(),
                        price: None,
                        above,
                    },
                    vec![r.text.clone()],
                );
            }
        };
        return act(AppAction::SetAlert {
            symbol: r.symbol(),
            price,
            above,
        });
    }

    // Reading the market: facts through fixed templates, never an opinion.
    let kinds = study_kinds(r);
    let read_any = r.phrase(READ_ANY);
    let read_sym = !r.syms.is_empty() && kinds.is_empty() && r.phrase(READ_SYM);
    if (read_any || read_sym) && r.free().is_empty() {
        if r.syms.len() > 1 {
            return ask(ONE_MARKET);
        }
        return act(AppAction::ReadMarket { symbol: r.symbol() });
    }

    if let Some(reading) = order(r) {
        return reading;
    }

    let question = r
        .toks
        .first()
        .is_some_and(|t| QUESTION_FIRST.contains(&t.as_str()));

    // Levels and marked prices.
    let draw = r.has(&["draw", "line", "lines", "horizontal"]);
    let level = r.has(&["level", "levels", "support", "resistance"]);
    let mark = r.has(&["mark", "pin", "flag", "highlight", "bookmark", "marker"]);
    if !question && (draw || mark || (level && !r.free().is_empty())) {
        let price = match one_price(r) {
            Ok(p) => p,
            Err(q) => return q,
        };
        return act(if mark && !draw && !level {
            AppAction::MarkPrice { price }
        } else {
            AppAction::DrawLevel { price }
        });
    }

    // Chart auto-markup overlays (BOS/CHoCH, FVG, iFVG, S/R zones, sessions, swings).
    if let Some(ov) = overlay_target(r) {
        let removing =
            r.has(REMOVE) || r.phrase(&["turn off", "switch off", "take off", "get rid of"]);
        let adding = r.has(ADD) || r.phrase(&["turn on", "switch on", "put on", "bring up"]);
        if !question || removing || adding {
            return act(AppAction::ToggleOverlay {
                overlay: ov.to_string(),
                show: !removing,
            });
        }
    }

    // Studies.
    if !kinds.is_empty() {
        let removing =
            r.has(REMOVE) || r.phrase(&["turn off", "switch off", "take off", "get rid of"]);
        let adding = r.has(ADD) || r.phrase(&["turn on", "switch on", "put on", "bring up"]);
        if question && !removing && !adding {
            return unknown();
        }
        if kinds.len() > 1 {
            return ask(ONE_STUDY);
        }
        let study = match kinds[0] {
            "ema" | "sma" => match study_period(r) {
                Ok(Some(p)) => format!("{}:{p}", kinds[0]),
                Ok(None) => return ask(PERIOD_Q),
                Err(q) => return q,
            },
            "rsi" => match study_period(r) {
                Ok(Some(p)) => format!("rsi:{p}"),
                Ok(None) => "rsi".to_string(),
                Err(q) => return q,
            },
            "vwap" => {
                if r.has(&["week", "weekly"]) {
                    "vwap_week".to_string()
                } else {
                    "vwap".to_string()
                }
            }
            other => other.to_string(),
        };
        return act(if removing {
            AppAction::RemoveStudy { study }
        } else {
            AppAction::AddStudy { study }
        });
    }

    // A chart: a market, a timeframe, and no other words ("gold m15").
    if r.frame == Frame::Bad && !r.syms.is_empty() {
        return ask(FRAME_Q);
    }
    let stray = r
        .toks
        .iter()
        .enumerate()
        .any(|(i, t)| !(r.used[i] || CHART_FILLER.contains(&t.as_str())));
    if stray {
        return unknown();
    }
    if r.syms.len() > 1 {
        return ask(ONE_MARKET);
    }
    if let Some(sym) = r.symbol() {
        let timeframe = if let Frame::One(f) = r.frame {
            Some(f.to_string())
        } else {
            None
        };
        return act(AppAction::OpenChart {
            symbol: sym,
            timeframe,
        });
    }
    if matches!(r.frame, Frame::One(_)) {
        return ask(MARKET_Q);
    }
    unknown()
}

/// The numbers an action carries (prices, sizes, risk, a study period).
fn action_numbers(a: &AppAction) -> Vec<f64> {
    match a {
        AppAction::DrawLevel { price }
        | AppAction::MarkPrice { price }
        | AppAction::SetAlert { price, .. } => vec![*price],
        AppAction::PrepareOrder {
            lots,
            sl,
            tp,
            risk_pct,
            ..
        } => [*lots, *sl, *tp, *risk_pct].into_iter().flatten().collect(),
        AppAction::AddStudy { study } | AppAction::RemoveStudy { study } => study
            .split_once(':')
            .and_then(|(_, p)| p.parse::<f64>().ok())
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// The anti-guess check: true only when every number in `action` is in the request, as digits or words.
pub fn numbers_come_from(text: &str, action: &AppAction) -> bool {
    let (toks, _) = tokens(text);
    let have: Vec<f64> = scan_nums(&toks).iter().map(|n| n.v).collect();
    action_numbers(action).iter().all(|v| {
        have.iter()
            .any(|h| (h - v).abs() <= 1e-9 * v.abs().max(1.0))
    })
}

/// A number as the user would say it: 0.02, 3950, 1.5.
fn fmt(v: f64) -> String {
    format!("{v}")
}

fn study_label(study: &str) -> String {
    let (kind, period) = match study.split_once(':') {
        Some((k, p)) => (k, Some(p)),
        None => (study, None),
    };
    let name = match kind {
        "vwap" => "VWAP",
        "vwap_week" => "VWAP week",
        "bollinger" => "Bollinger bands",
        "macd" => "MACD",
        "rsi" => "RSI",
        "volume" => "Volume",
        "ema" => "EMA",
        "sma" => "SMA",
        other => other,
    };
    match period {
        Some(p) => format!("{name} {p}"),
        None => name.to_string(),
    }
}

/// The fixed read-back of an action, built only from the action's own fields.
pub fn describe(a: &AppAction) -> String {
    match a {
        AppAction::OpenChart { symbol, timeframe } => match timeframe {
            Some(tf) => format!("Open {symbol} on {tf}"),
            None => format!("Open {symbol}"),
        },
        AppAction::AddStudy { study } => format!("Add {}", study_label(study)),
        AppAction::RemoveStudy { study } => format!("Remove {}", study_label(study)),
        AppAction::DrawLevel { price } => format!("Draw a level at {}", fmt(*price)),
        AppAction::MarkPrice { price } => format!("Mark {}", fmt(*price)),
        AppAction::SetAlert {
            symbol,
            price,
            above,
        } => {
            let what = symbol.as_deref().unwrap_or("the price");
            match above {
                Some(true) => format!("Alert when {what} is above {}", fmt(*price)),
                Some(false) => format!("Alert when {what} is below {}", fmt(*price)),
                None => format!("Alert when {what} reaches {}", fmt(*price)),
            }
        }
        AppAction::ShowPositions => "Show your open positions".to_string(),
        AppAction::ShowHistory => "Show your trade history".to_string(),
        AppAction::ReadMarket { symbol } => match symbol {
            Some(s) => format!("Read the market for {s}"),
            None => "Read the market".to_string(),
        },
        AppAction::StartRule { text } => format!("Start a rule: {text}"),
        AppAction::ToggleOverlay { overlay, show } => format!(
            "{} {}",
            if *show { "Show" } else { "Hide" },
            overlay_label(overlay)
        ),
        AppAction::StartStrategy { text } => format!("Build a strategy: {text}"),
        AppAction::OpenPine { prompt } => format!("Open Pine Studio: {prompt}"),
        AppAction::PrepareOrder {
            side,
            symbol,
            lots,
            sl,
            tp,
            risk_pct,
        } => {
            let mut out = format!(
                "Prepare a {} ticket",
                if *side == Side::Buy { "buy" } else { "sell" }
            );
            if let Some(s) = symbol {
                out.push_str(&format!(" for {s}"));
            }
            if let Some(v) = lots {
                out.push_str(&format!(", {} lots", fmt(*v)));
            }
            if let Some(v) = sl {
                out.push_str(&format!(", stop {}", fmt(*v)));
            }
            if let Some(v) = tp {
                out.push_str(&format!(", target {}", fmt(*v)));
            }
            if let Some(v) = risk_pct {
                out.push_str(&format!(", risk {}%", fmt(*v)));
            }
            out.push_str(". Nothing is sent until you tap.");
            out
        }
    }
}

/// The numbers of an action checked against EVERY turn the user typed, each turn on its own (two turns never
/// join into one number).
fn numbers_come_from_turns(turns: &[String], action: &AppAction) -> bool {
    let mut have: Vec<f64> = Vec::new();
    for t in turns {
        let (toks, _) = tokens(t);
        have.extend(scan_nums(&toks).iter().map(|n| n.v));
    }
    action_numbers(action).iter().all(|v| {
        have.iter()
            .any(|h| (h - v).abs() <= 1e-9 * v.abs().max(1.0))
    })
}

/// Words that start a different request: with one of these the text is not an answer to the pending question.
const NEW_REQUEST: &[&str] = &[
    "close",
    "closing",
    "exit",
    "flatten",
    "add",
    "remove",
    "draw",
    "mark",
    "show",
    "alert",
    "alarm",
    "notify",
    "remind",
    "rule",
    "history",
    "positions",
    "position",
    "chart",
    "what",
    "how",
    "why",
    "should",
];

/// An alert that waits for its price: the answer may give the price, the market, or above/below.
fn continue_alert(
    r: &Req,
    symbol: &Option<String>,
    above: Option<bool>,
    said: &[String],
) -> Option<Reading> {
    if r.has(NEW_REQUEST) || r.has(&["buy", "sell", "long", "short"]) {
        return None;
    }
    let keep = |symbol: Option<String>, above: Option<bool>| PendingKind::SetAlert {
        symbol,
        price: None,
        above,
    };
    let before = said[..said.len().saturating_sub(1)].to_vec();
    if r.bad {
        return Some(pend(ask(BAD_NUMBER), keep(symbol.clone(), above), before));
    }
    if r.syms.len() > 1 {
        return Some(pend(ask(ONE_MARKET), keep(symbol.clone(), above), before));
    }
    let new_symbol = r.symbol().or_else(|| symbol.clone());
    let (up, down) = (r.phrase(UP), r.phrase(DOWN));
    let new_above = if up && !down {
        Some(true)
    } else if down && !up {
        Some(false)
    } else {
        above
    };
    match one_price(r) {
        Ok(price) => Some(act(AppAction::SetAlert {
            symbol: new_symbol,
            price,
            above: new_above,
        })),
        Err(q) => {
            // "which price?" and a unit problem are still about the price; a bare "no price" with nothing else is not an answer.
            let about_price =
                matches!(&q, Reading::Ask { question, .. } if question.as_str() != PRICE_Q);
            if !((r.symbol().is_some() && r.frame == Frame::None) || up || down || about_price) {
                return None;
            }
            Some(pend(q, keep(new_symbol, new_above), said.to_vec()))
        }
    }
}

/// An order ticket that waits for a piece: the answer may give the side, the market, the size, the stop, the
/// target or the risk. A bare small number is the size.
fn continue_order(
    r: &Req,
    side: Option<Side>,
    symbol: &Option<String>,
    cur: [Option<f64>; 4],
    said: &[String],
) -> Option<Reading> {
    if r.has(NEW_REQUEST) {
        return None;
    }
    let keep = |side: Option<Side>, symbol: Option<String>, f: [Option<f64>; 4]| {
        PendingKind::PrepareOrder {
            side,
            symbol,
            lots: f[0],
            sl: f[1],
            tp: f[2],
            risk_pct: f[3],
        }
    };
    let before = said[..said.len().saturating_sub(1)].to_vec();
    if r.bad {
        return Some(pend(
            ask(BAD_NUMBER),
            keep(side, symbol.clone(), cur),
            before,
        ));
    }
    let buy = r.has(&["buy", "buying", "long"]);
    let sell = r.has(&["sell", "selling", "short"]);
    if buy && sell {
        return Some(pend(ask(SIDE_Q), keep(side, symbol.clone(), cur), before));
    }
    if r.syms.len() > 1 {
        return Some(pend(
            ask(ONE_MARKET),
            keep(side, symbol.clone(), cur),
            before,
        ));
    }
    let stray = r
        .toks
        .iter()
        .enumerate()
        .any(|(i, t)| !(r.used[i] || r.in_num[i] || ORDER_FILLER.contains(&t.as_str())));
    if stray {
        return None;
    }
    let new_side = if buy {
        Some(Side::Buy)
    } else if sell {
        Some(Side::Sell)
    } else {
        side
    };
    let new_symbol = r.symbol().or_else(|| symbol.clone());
    let found = match order_fields(r, true) {
        Ok((l, s, t, k)) => [l, s, t, k],
        Err(q) => return Some(pend(q, keep(new_side, new_symbol, cur), said.to_vec())),
    };
    if !(buy
        || sell
        || (r.symbol().is_some() && r.frame == Frame::None)
        || found.iter().any(Option::is_some))
    {
        return None;
    }
    let merged: [Option<f64>; 4] = std::array::from_fn(|i| found[i].or(cur[i]));
    Some(match new_side {
        None => pend(ask(SIDE_Q), keep(None, new_symbol, merged), said.to_vec()),
        Some(s) => finish_ticket(s, new_symbol, merged[0], merged[1], merged[2], merged[3]),
    })
}

/// `text` read as the next turn of a conversation. With a `context` (the `pending` of the engine's last question)
/// a short answer ("0.02", "stop 3940", "buy", "above") fills the missing piece of that order or alert; the
/// numbers are checked against ALL the user's turns. Text that is not an answer is read as a new request.
/// Saves and sends nothing.
pub fn read_request_with(text: &str, context: Option<PendingAction>) -> Reading {
    let Some(ctx) = context else {
        return read_request(text);
    };
    let r = Req::new(text);
    let mut said: Vec<String> = ctx
        .said
        .iter()
        .rev()
        .take(6)
        .rev()
        .map(|s| s.chars().take(500).collect())
        .collect();
    said.push(r.text.clone());
    let out = match &ctx.kind {
        PendingKind::SetAlert { symbol, above, .. } => continue_alert(&r, symbol, *above, &said),
        PendingKind::PrepareOrder {
            side,
            symbol,
            lots,
            sl,
            tp,
            risk_pct,
        } => continue_order(&r, *side, symbol, [*lots, *sl, *tp, *risk_pct], &said),
    };
    match out {
        Some(Reading::Action { action, words }) => {
            if numbers_come_from_turns(&said, &action) {
                Reading::Action { action, words }
            } else {
                unknown()
            }
        }
        Some(other) => other,
        None => read_request(text),
    }
}

/// A request read into one action, a question for a missing piece, or "I can't do that yet". Saves and sends nothing.
pub fn read_request(text: &str) -> Reading {
    let r = Req::new(&crate::speech_text::tidy_speech(text));
    let out = route(&r);
    // The anti-guess check, on every action whatever produced it.
    if let Reading::Action { action, .. } = &out {
        if !numbers_come_from(&r.text, action) {
            return unknown();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn values(text: &str) -> Vec<f64> {
        let (toks, _) = tokens(text);
        scan_nums(&toks).iter().map(|n| n.v).collect()
    }

    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => {
                (x.as_f64().unwrap_or(f64::NAN) - y.as_f64().unwrap_or(f64::NAN)).abs() < 1e-9
            }
            (Value::Object(x), Value::Object(y)) => {
                x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
            }
            _ => a == b,
        }
    }

    #[test]
    fn numbers_in_digits_and_words() {
        assert_eq!(values("nought point nought two"), vec![0.02]);
        assert_eq!(values("zero point five"), vec![0.5]);
        assert_eq!(values("point five"), vec![0.5]);
        assert_eq!(values("thirty pips"), vec![30.0]);
        assert_eq!(values("thirty-nine hundred"), vec![3900.0]);
        assert_eq!(
            values("three thousand nine hundred and fifty"),
            vec![3950.0]
        );
        assert_eq!(
            values("three thousand nine hundred and fifty point five"),
            vec![3950.5]
        );
        assert_eq!(values("3,950.5"), vec![3950.5]);
        assert_eq!(values("half a percent"), vec![0.5]);
        assert_eq!(values("1%"), vec![1.0]);
        assert_eq!(values("one and a half lots"), vec![1.5]);
        assert_eq!(values("twenty one"), vec![21.0]);
        assert_eq!(values("two hundred"), vec![200.0]);
        assert_eq!(values("70k"), vec![70000.0]);
        assert_eq!(values("sixty five thousand five hundred"), vec![65500.0]);
        assert_eq!(values("0.02lots"), vec![0.02]);
        // Two numbers side by side stay two numbers; nothing is joined by guesswork.
        assert_eq!(values("thirty nine fifty"), vec![39.0, 50.0]);
        assert_eq!(values("1,5"), vec![1.0, 5.0]);
        assert_eq!(values("pick one market"), Vec::<f64>::new());
    }

    #[test]
    fn units_and_frames() {
        let (toks, _) = tokens("thirty pips and 0.02 lots and half a percent");
        let n = scan_nums(&toks);
        assert_eq!(
            n.iter().map(|x| x.unit).collect::<Vec<_>>(),
            vec![Unit::Pips, Unit::Lots, Unit::Percent]
        );
        let frame = |t: &str| Req::new(t).frame;
        assert_eq!(frame("15 minute"), Frame::One("M15"));
        assert_eq!(frame("four hour"), Frame::One("H4"));
        assert_eq!(frame("an hour"), Frame::One("H1"));
        assert_eq!(frame("half an hour"), Frame::One("M30"));
        assert_eq!(frame("daily"), Frame::One("D1"));
        assert_eq!(frame("m5"), Frame::One("M5"));
        assert_eq!(frame("2 hour"), Frame::Bad);
        assert_eq!(frame("m5 h1"), Frame::Bad);
        assert_eq!(frame("gold"), Frame::None);
    }

    #[test]
    fn the_labelled_set_reads_exactly_as_labelled() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("assistant_cases.json"))
            .expect("the cases file is JSON");
        assert!(cases.len() >= 150, "only {} cases", cases.len());
        let mut wrong: Vec<String> = Vec::new();
        for case in &cases {
            let say = case["say"].as_str().expect("every case has a say");
            let got = read_request(say);
            let verdict: Result<(), String> = match (&case["expect"], &got) {
                (Value::Null, Reading::Unknown { message }) if message == UNKNOWN => Ok(()),
                (Value::Null, other) => Err(format!("should be unknown, got {other:?}")),
                (e, Reading::Ask { question, .. }) if e.get("ask").is_some() => {
                    let want = e["ask"].as_str().unwrap_or("").to_lowercase();
                    if question.to_lowercase().contains(&want) {
                        Ok(())
                    } else {
                        Err(format!("asked {question:?}, wanted it to contain {want:?}"))
                    }
                }
                (e, Reading::Action { action, words }) if e.get("ask").is_none() => {
                    let got = serde_json::to_value(action).unwrap();
                    if !same(&got, e) {
                        Err(format!("action {got} not {e}"))
                    } else if !numbers_come_from(say, action) {
                        Err("a number is not in the request".to_string())
                    } else if *words != describe(action) {
                        Err("words are not describe(action)".to_string())
                    } else {
                        Ok(())
                    }
                }
                (e, other) => Err(format!("wanted {e}, got {other:?}")),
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

    #[test]
    fn a_large_size_is_never_prepared() {
        for say in [
            "buy 6 lots of gold",
            "sell five point one lots of bitcoin",
            "buy ten lots gold",
            "buy 50 gold",
        ] {
            match read_request(say) {
                Reading::Ask { question, .. } => {
                    assert!(question.contains("large size"), "{say}: {question}")
                }
                other => panic!("{say}: {other:?}"),
            }
        }
        match read_request("buy five lots of gold") {
            Reading::Action {
                action: AppAction::PrepareOrder { lots, .. },
                ..
            } => assert_eq!(lots, Some(5.0)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn money_fields_are_never_defaulted() {
        match read_request("buy gold") {
            Reading::Action {
                action:
                    AppAction::PrepareOrder {
                        side,
                        symbol,
                        lots,
                        sl,
                        tp,
                        risk_pct,
                    },
                ..
            } => {
                assert_eq!(
                    (side, symbol.as_deref(), lots, sl, tp, risk_pct),
                    (Side::Buy, Some("XAUUSD"), None, None, None, None)
                );
            }
            other => panic!("{other:?}"),
        }
        // No request ever produces a send: the only order action is a ticket.
        let json = serde_json::to_string(&read_request("send a sell order for bitcoin")).unwrap();
        assert!(
            json.contains("prepare_order") && !json.contains("\"send"),
            "{json}"
        );
    }

    #[test]
    fn the_reading_serialises_for_the_app() {
        let v = serde_json::to_value(read_request("gold m15")).unwrap();
        assert_eq!(v["reading"], "action");
        assert_eq!(v["action"]["action"], "open_chart");
        assert_eq!(v["action"]["symbol"], "XAUUSD");
        assert_eq!(v["action"]["timeframe"], "M15");
        assert_eq!(
            serde_json::to_value(read_request("hello there")).unwrap()["reading"],
            "unknown"
        );
        assert_eq!(
            serde_json::to_value(read_request("add ema")).unwrap()["reading"],
            "ask"
        );
    }

    fn pending_of(r: &Reading) -> PendingAction {
        match r {
            Reading::Ask {
                pending: Some(p), ..
            } => p.clone(),
            other => panic!("expected a question with a pending action, got {other:?}"),
        }
    }

    fn order_pending(side: Option<Side>, lots: Option<f64>, said: &[&str]) -> PendingAction {
        PendingAction {
            kind: PendingKind::PrepareOrder {
                side,
                symbol: Some("XAUUSD".into()),
                lots,
                sl: None,
                tp: None,
                risk_pct: None,
            },
            said: said.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn an_alert_without_a_price_is_finished_by_the_next_turn() {
        let first = read_request("alert me when gold goes above");
        let Reading::Ask { question, .. } = &first else {
            panic!("{first:?}")
        };
        assert!(question.to_lowercase().contains("price"), "{question}");
        let pending = pending_of(&first);
        assert_eq!(
            pending.kind,
            PendingKind::SetAlert {
                symbol: Some("XAUUSD".into()),
                price: None,
                above: Some(true)
            }
        );
        match read_request_with("3950", Some(pending.clone())) {
            Reading::Action {
                action:
                    AppAction::SetAlert {
                        symbol,
                        price,
                        above,
                    },
                words,
            } => {
                assert_eq!(
                    (symbol.as_deref(), price, above),
                    (Some("XAUUSD"), 3950.0, Some(true))
                );
                assert!(words.contains("3950"));
            }
            other => panic!("{other:?}"),
        }
        // Not a price: still asking, still holding what was understood.
        let again = read_request_with("above", Some(pending.clone()));
        assert_eq!(pending_of(&again).kind, pending.kind);
        // Two prices: asked which one, nothing guessed.
        match read_request_with("3950 or 3960", Some(pending.clone())) {
            Reading::Ask {
                question,
                pending: Some(_),
            } => assert!(question.contains("Which price")),
            other => panic!("{other:?}"),
        }
        // A different request is a new request, not a price.
        assert!(matches!(
            read_request_with("gold m15", Some(pending.clone())),
            Reading::Action {
                action: AppAction::OpenChart { .. },
                ..
            }
        ));
        assert!(matches!(
            read_request_with("show my positions", Some(pending)),
            Reading::Action {
                action: AppAction::ShowPositions,
                ..
            }
        ));
    }

    #[test]
    fn an_order_without_a_side_or_a_size_is_finished_by_short_answers() {
        let first = read_request("send an order for gold");
        let Reading::Ask { question, .. } = &first else {
            panic!("{first:?}")
        };
        assert!(question.contains("Buy or sell"), "{question}");
        let pending = pending_of(&first);
        assert_eq!(
            pending.kind,
            PendingKind::PrepareOrder {
                side: None,
                symbol: Some("XAUUSD".into()),
                lots: None,
                sl: None,
                tp: None,
                risk_pct: None
            }
        );
        // "sell" alone still lacks nothing a ticket needs: the size is for the user's tap.
        match read_request_with("sell", Some(pending.clone())) {
            Reading::Action {
                action:
                    AppAction::PrepareOrder {
                        side, symbol, lots, ..
                    },
                ..
            } => assert_eq!(
                (side, symbol.as_deref(), lots),
                (Side::Sell, Some("XAUUSD"), None)
            ),
            other => panic!("{other:?}"),
        }
        // A bare small number is the size; "stop 3940" is the stop; earlier answers stay.
        let p = order_pending(Some(Side::Buy), None, &["buy gold"]);
        match read_request_with("0.02", Some(p)) {
            Reading::Action {
                action: AppAction::PrepareOrder { side, lots, sl, .. },
                ..
            } => assert_eq!((side, lots, sl), (Side::Buy, Some(0.02), None)),
            other => panic!("{other:?}"),
        }
        let p = order_pending(Some(Side::Buy), Some(0.02), &["buy 0.02 lots gold"]);
        match read_request_with("stop 3940", Some(p)) {
            Reading::Action {
                action: AppAction::PrepareOrder { lots, sl, tp, .. },
                words,
            } => {
                assert_eq!((lots, sl, tp), (Some(0.02), Some(3940.0), None));
                assert!(words.contains("Nothing is sent until you tap"));
            }
            other => panic!("{other:?}"),
        }
        // The two turns together still say "buy" and a size: the side comes from the context.
        let p = order_pending(None, Some(0.05), &["place an order 0.05 lots gold"]);
        assert!(
            matches!(
                read_request_with("hmm", Some(p.clone())),
                Reading::Unknown { .. }
            ),
            "not an answer: read as a new request"
        );
        match read_request_with("buy", Some(p)) {
            Reading::Action {
                action: AppAction::PrepareOrder { side, lots, .. },
                ..
            } => assert_eq!((side, lots), (Side::Buy, Some(0.05))),
            other => panic!("{other:?}"),
        }
        // A size that is too large is still never prepared, whichever turn it came in.
        let p = order_pending(Some(Side::Buy), None, &["buy gold"]);
        match read_request_with("7", Some(p)) {
            Reading::Ask { question, .. } => assert!(question.contains("large size"), "{question}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_number_that_no_turn_said_is_never_carried() {
        // A context that holds a size the user never said: the check against all turns refuses it.
        let p = order_pending(Some(Side::Buy), Some(0.5), &["buy gold"]);
        assert!(matches!(
            read_request_with("stop 3940", Some(p)),
            Reading::Unknown { .. }
        ));
        // With the turn that said it, it passes.
        let p = order_pending(Some(Side::Buy), Some(0.5), &["buy half a lot of gold"]);
        assert!(matches!(
            read_request_with("stop 3940", Some(p)),
            Reading::Action { .. }
        ));
        // Turns are checked one at a time: "three" and "hundred" in two turns are not 300.
        let p = order_pending(Some(Side::Buy), Some(300.0), &["buy three", "gold"]);
        assert!(
            !matches!(read_request_with("hundred", Some(p)), Reading::Action { action: AppAction::PrepareOrder { lots: Some(l), .. }, .. } if l == 300.0)
        );
    }

    #[test]
    fn a_context_never_changes_a_request_that_is_not_an_answer() {
        let p = order_pending(Some(Side::Buy), None, &["buy gold"]);
        for say in [
            "alert me when gold hits 3950",
            "gold m15",
            "add ema 21",
            "close everything",
            "hello there",
        ] {
            assert_eq!(
                read_request_with(say, Some(p.clone())),
                read_request(say),
                "{say}"
            );
        }
        assert_eq!(
            read_request_with("gold m15", None),
            read_request("gold m15")
        );
    }

    #[test]
    fn the_pending_action_goes_to_the_app_and_comes_back() {
        let first = read_request("alert me when gold goes above");
        let v = serde_json::to_value(&first).unwrap();
        assert_eq!(v["reading"], "ask");
        assert_eq!(v["pending"]["action"], "set_alert");
        assert_eq!(v["pending"]["symbol"], "XAUUSD");
        assert_eq!(v["pending"]["said"][0], "alert me when gold goes above");
        let back: PendingAction = serde_json::from_value(v["pending"].clone()).unwrap();
        assert_eq!(back, pending_of(&first));
        // An ask with nothing to carry has no pending field.
        let v = serde_json::to_value(read_request("add ema")).unwrap();
        assert_eq!(v["reading"], "ask");
        assert!(v.get("pending").is_none());
    }

    /// No action ever carries a number that was not in its request: random requests built from a vocabulary
    /// whose numbers are known, each action's numbers checked against the numbers that were put in.
    #[test]
    fn no_action_carries_a_number_the_request_lacks() {
        let words: &[&str] = &[
            "buy",
            "sell",
            "go long on",
            "short",
            "close",
            "alert me when",
            "tell me when",
            "add",
            "remove",
            "draw a line at",
            "mark",
            "set an alert at",
            "gold",
            "bitcoin",
            "the nasdaq",
            "euro dollar",
            "stop",
            "target",
            "take profit",
            "risk",
            "risking",
            "lots",
            "size",
            "above",
            "below",
            "ema",
            "sma",
            "rsi",
            "vwap",
            "bollinger bands",
            "macd",
            "volume",
            "at",
            "of",
            "with",
            "and",
            "a",
            "the",
            "please",
            "hits",
            "m15",
            "hourly",
            "what is",
            "doing",
            "make a rule",
            "never",
            "my position",
            "my stop",
            "pips",
            "per trade",
        ];
        let numbers: &[(&str, f64)] = &[
            ("0.02", 0.02),
            ("3950", 3950.0),
            ("1%", 1.0),
            ("21", 21.0),
            ("3,950.5", 3950.5),
            ("nought point nought two", 0.02),
            ("thirty-nine hundred", 3900.0),
            ("half a percent", 0.5),
            ("twenty one", 21.0),
            ("two", 2.0),
            ("30", 30.0),
            ("5", 5.0),
            ("zero point five", 0.5),
            ("three thousand nine hundred and fifty", 3950.0),
            ("70k", 70000.0),
            ("14", 14.0),
            ("200", 200.0),
            ("15 minute", 15.0),
            ("four hour", 4.0),
            ("an hour", 1.0),
            ("half a lot", 0.5),
        ];
        let mut seed: u64 = 0x2545F4914F6CDD1D;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut acted = 0;
        for _ in 0..30_000 {
            let mut parts: Vec<&str> = Vec::new();
            let mut put: Vec<f64> = Vec::new();
            for _ in 0..(2 + next(6)) {
                if next(3) == 0 {
                    let (s, v) = numbers[next(numbers.len())];
                    parts.push(s);
                    // Words that end a number, so two fragments are never read as one ("hundred" then "two").
                    parts.push("please");
                    put.push(v);
                    // A phrase can say more than its number ("half a lot" also says 1, "an hour" says 60).
                    put.push(v * 60.0);
                } else {
                    parts.push(words[next(words.len())]);
                }
            }
            let say = parts.join(" ");
            if let Reading::Action { action, .. } = read_request(&say) {
                acted += 1;
                for v in action_numbers(&action) {
                    assert!(
                        put.iter().any(|p| (p - v).abs() < 1e-9 * v.abs().max(1.0)),
                        "{say:?} gave {action:?} with {v}, not in {put:?}"
                    );
                }
                assert!(numbers_come_from(&say, &action), "{say:?} {action:?}");
            }
        }
        assert!(
            acted > 300,
            "only {acted} random requests were read; the property is not being exercised"
        );
    }

    #[test]
    fn charting_overlays_strategy_and_pine_actions_route_cleanly() {
        assert_eq!(
            read_request("show fair value gaps"),
            act(AppAction::ToggleOverlay {
                overlay: "fvg".into(),
                show: true
            })
        );
        assert_eq!(
            read_request("hide bos"),
            act(AppAction::ToggleOverlay {
                overlay: "structure".into(),
                show: false
            })
        );
        assert_eq!(
            read_request("show support and resistance"),
            act(AppAction::ToggleOverlay {
                overlay: "levels".into(),
                show: true
            })
        );
        assert_eq!(
            read_request("build a strategy gold H1 BOS with strong close target 2.5R"),
            act(AppAction::StartStrategy {
                text: "gold H1 BOS with strong close target 2.5R".into()
            })
        );
        assert_eq!(
            read_request("write a pine script for EMA 9 and 21 crossover with VWAP"),
            act(AppAction::OpenPine {
                prompt: "EMA 9 and 21 crossover with VWAP".into()
            })
        );
        assert_eq!(
            read_request("create a pine indicator for EMA 20 and 50 with VWAP"),
            act(AppAction::OpenPine {
                prompt: "indicator EMA 20 and 50 with VWAP".into()
            })
        );
    }
}
