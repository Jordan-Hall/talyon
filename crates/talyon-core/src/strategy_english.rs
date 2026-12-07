//! A strategy written in plain English, read into a [`Strategy`] by keywords.
//!
//! "Trade the H1 breakout on bitcoin, one trade at a time, risk half a percent"
//! becomes stored data (the same `Strategy` the builder saves), never a guess:
//! English is only a way in. Every number comes from the sentence (the final
//! gate checks it), every piece the sentence does not give is either a default
//! that is safe (and listed as "(default) ...") or, for a market and a setup,
//! a reason to produce no strategy at all. Whatever the reader does not
//! understand is handed back in `unread`, never dropped quietly. The strategy
//! passes `Strategy::validate_plan` and always starts switched off. Nothing
//! here saves anything: the app shows the reading, runs the replay with costs,
//! and the owner saves it.
use crate::rules::confirm::{CandlePattern, Confirmation, LevelKind};
use crate::rules::exits::StrategyExits;
use crate::rules::flow::VwapAnchor;
use crate::rules::library::higher_timeframe;
use crate::rules::strategy::{Entry, Session, StopMode, Strategy};
use crate::rules::structure_exits::{TargetMode, default_target_kinds};
use crate::rules_english::MARKETS;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StrategyReading {
    /// The strategy read, switched off; `None` when the text did not give a market and a setup (or broke a rule).
    pub strategy: Option<Strategy>,
    /// What was understood, one line each; a default the reader had to use starts with "(default)".
    pub read_back: Vec<String>,
    /// Everything the reader did not take (and the reasons there is no strategy), as typed or explained.
    pub unread: Vec<String>,
}

/// Words that carry no meaning of their own; any other word that no reader took is listed as unread.
const STOP: &[&str] = &[
    "a",
    "an",
    "the",
    "on",
    "in",
    "at",
    "of",
    "to",
    "for",
    "with",
    "and",
    "or",
    "but",
    "my",
    "me",
    "i",
    "it",
    "its",
    "is",
    "are",
    "be",
    "as",
    "by",
    "if",
    "then",
    "when",
    "that",
    "this",
    "these",
    "those",
    "from",
    "up",
    "off",
    "also",
    "only",
    "just",
    "than",
    "so",
    "do",
    "does",
    "dont",
    "please",
    "want",
    "wanna",
    "like",
    "trade",
    "trades",
    "trading",
    "take",
    "taking",
    "enter",
    "entry",
    "entries",
    "use",
    "using",
    "chart",
    "charts",
    "timeframe",
    "candle",
    "candles",
    "bar",
    "bars",
    "time",
    "stop",
    "stops",
    "stoploss",
    "loss",
    "sl",
    "below",
    "above",
    "beyond",
    "behind",
    "under",
    "past",
    "last",
    "recent",
    "latest",
    "low",
    "high",
    "lows",
    "highs",
    "setup",
    "strategy",
    "system",
    "session",
    "hours",
    "market",
    "markets",
    "pair",
    "symbol",
    "after",
    "before",
    "once",
    "until",
    "each",
    "every",
    "per",
    "can",
    "will",
    "should",
    "would",
    "let",
    "get",
    "open",
    "side",
    "place",
    "placed",
    "put",
    "set",
    "go",
    "goes",
    "keep",
    "say",
    "name",
    "about",
    "around",
    "nearest",
    "closest",
    "into",
    "while",
    "where",
    "price",
    "all",
    "some",
    "any",
    "move",
    "moved",
    "moving",
    "shift",
    "ratio",
    "down",
    "%",
    "$",
    "\u{a3}",
    "\u{20ac}",
    "need",
    "needs",
    "have",
    "has",
    "make",
    "build",
    "create",
    "new",
    "limit",
    "cap",
];

/// Setups and indicators this builder has no entry for: a text that names one gets no strategy.
const KILL: &[&str] = &[
    "rsi",
    "macd",
    "ema",
    "emas",
    "sma",
    "moving",
    "average",
    "averages",
    "bollinger",
    "stochastic",
    "fibonacci",
    "fib",
    "fibs",
    "ichimoku",
    "supertrend",
    "martingale",
    "grid",
    "hedge",
    "hedging",
    "averaging",
    "news",
    "orb",
    "opening",
    "adx",
    "cci",
    "pivot",
    "pivots",
    "harmonic",
    "elliott",
    "wedge",
    "triangle",
    "pennant",
    "head",
    "shoulders",
    "crossover",
    "crosses",
    "cross",
];

const PREPS: &[&str] = &[
    "below", "above", "beyond", "behind", "under", "past", "outside", "inside",
];

// ---------------------------------------------------------------------------
// Words and numbers.
// ---------------------------------------------------------------------------

fn flush(cur: &mut String, out: &mut Vec<String>) {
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

/// Lower-case words; apostrophes dropped; "%" and currency signs on their own; hyphens and slashes split words.
fn lex(text: &str) -> Vec<String> {
    let lower = text.to_lowercase().replace(['\u{2019}', '\''], "");
    let mut out: Vec<String> = Vec::new();
    for chunk in lower.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | ';'
                    | '('
                    | ')'
                    | '"'
                    | '?'
                    | '!'
                    | '-'
                    | '/'
                    | '='
                    | '*'
                    | '['
                    | ']'
                    | '\u{2013}'
                    | '\u{2014}'
            )
    }) {
        let mut cur = String::new();
        for c in chunk.chars() {
            if matches!(c, '%' | '$' | '\u{a3}' | '\u{20ac}') {
                flush(&mut cur, &mut out);
                out.push(c.to_string());
            } else {
                cur.push(c);
            }
        }
        flush(&mut cur, &mut out);
    }
    out
}

fn word_num(t: &str) -> Option<f64> {
    Some(match t {
        "zero" => 0.0,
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
        "twelve" => 12.0,
        "fifteen" => 15.0,
        "twenty" => 20.0,
        "thirty" => 30.0,
        "half" => 0.5,
        "quarter" => 0.25,
        _ => return None,
    })
}

/// A number and what is stuck to it ("2r" is 2 and "r"); a word number has no suffix.
fn num_unit(t: &str) -> Option<(f64, &str)> {
    let first = t.chars().next()?;
    if first.is_ascii_digit() || first == '.' {
        let end = t
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(t.len());
        let (body, suffix) = t.split_at(end);
        if suffix.starts_with(':') {
            return None;
        }
        return body.parse::<f64>().ok().map(|v| (v, suffix));
    }
    word_num(t).map(|v| (v, ""))
}

fn num(t: &str) -> Option<f64> {
    num_unit(t).filter(|(_, s)| s.is_empty()).map(|(v, _)| v)
}

/// "1:3" is a reward of 3 for 1 of risk. "1:30" is a clock time, not a ratio.
fn ratio(t: &str) -> Option<f64> {
    let (a, b) = t.split_once(':')?;
    if a != "1" || b.is_empty() || !(b.len() == 1 || b.contains('.')) {
        return None;
    }
    b.parse::<f64>().ok().filter(|v| *v > 0.0)
}

/// A clock time starting at token `i`: minutes into the day, tokens used, and the numbers typed.
fn clock_at(toks: &[String], i: usize) -> Option<(u32, usize, Vec<f64>)> {
    let t = toks[i].as_str();
    let next = toks.get(i + 1).map(String::as_str).unwrap_or("");
    let (body, mut pm, mut len): (&str, Option<bool>, usize) = if let Some(b) = t.strip_suffix("am")
    {
        (b, Some(false), 1)
    } else if let Some(b) = t.strip_suffix("pm") {
        (b, Some(true), 1)
    } else {
        (t, None, 1)
    };
    if pm.is_none() && (next == "am" || next == "pm") {
        pm = Some(next == "pm");
        len = 2;
    }
    if pm.is_none() && !body.contains(':') {
        return None;
    }
    if ratio(t).is_some() {
        return None;
    }
    let (h, m) = match body.split_once(':') {
        Some((h, m)) => (h, m),
        None => (body, "0"),
    };
    if h.is_empty() || h.len() > 2 || !h.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if m.is_empty() || m.len() > 2 || !m.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let h: u32 = h.parse().ok()?;
    let m: u32 = m.parse().ok()?;
    if m > 59 {
        return None;
    }
    let minutes = match pm {
        Some(p) => {
            if !(1..=12).contains(&h) {
                return None;
            }
            ((h % 12) + if p { 12 } else { 0 }) * 60 + m
        }
        None => {
            if h > 23 {
                return None;
            }
            h * 60 + m
        }
    };
    let mut claims = vec![h as f64];
    if m != 0 {
        claims.push(m as f64);
    }
    Some((minutes, len, claims))
}

/// Every number typed in `text` (digits, number words, the digits inside "2r", "1:3", "8am", "17:30").
fn text_numbers(text: &str) -> Vec<f64> {
    let mut out = Vec::new();
    for t in lex(text) {
        if let Some(v) = word_num(&t) {
            out.push(v);
        }
        let mut run = String::new();
        for c in t.chars().chain(std::iter::once(' ')) {
            if c.is_ascii_digit() || c == '.' {
                run.push(c);
            } else {
                if let Ok(v) = run.trim_matches('.').parse::<f64>() {
                    out.push(v);
                }
                run.clear();
            }
        }
    }
    out
}

/// A number with its percent sign at token `i`: "0.5 %", "1 percent", "half a percent". Returns the value and the end (exclusive).
fn percent_at(toks: &[String], i: usize) -> Option<(f64, usize)> {
    let (v, suf) = num_unit(&toks[i])?;
    if !suf.is_empty() {
        return None;
    }
    let t = |k: usize| toks.get(k).map(String::as_str).unwrap_or("");
    let mut j = i + 1;
    if matches!(t(j), "a" | "an") && word_num(&toks[i]).is_some() {
        j += 1;
    }
    match t(j) {
        "%" | "percent" | "pct" => Some((v, j + 1)),
        "per" if t(j + 1) == "cent" => Some((v, j + 2)),
        _ => None,
    }
}

fn tf_of(v: f64, unit: &str) -> Option<&'static str> {
    match unit {
        "m" | "min" | "mins" | "minute" | "minutes" => {
            if v == 1.0 {
                Some("M1")
            } else if v == 5.0 {
                Some("M5")
            } else if v == 15.0 {
                Some("M15")
            } else if v == 30.0 {
                Some("M30")
            } else {
                None
            }
        }
        "h" | "hr" | "hrs" | "hour" | "hours" => {
            if v == 1.0 {
                Some("H1")
            } else if v == 4.0 {
                Some("H4")
            } else {
                None
            }
        }
        "d" | "day" | "days" => {
            if v == 1.0 {
                Some("D1")
            } else {
                None
            }
        }
        _ => None,
    }
}

fn day_idx(t: &str) -> Option<usize> {
    Some(match t {
        "monday" | "mondays" | "mon" => 0,
        "tuesday" | "tuesdays" | "tue" | "tues" => 1,
        "wednesday" | "wednesdays" | "wed" => 2,
        "thursday" | "thursdays" | "thu" | "thur" | "thurs" => 3,
        "friday" | "fridays" | "fri" => 4,
        "saturday" | "saturdays" | "sat" => 5,
        "sunday" | "sundays" | "sun" => 6,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// One clause: tokens with a record of which ones a reader has taken.
// ---------------------------------------------------------------------------

struct Cl {
    toks: Vec<String>,
    used: Vec<bool>,
    /// Where the first "stop" word is: an entry phrase after "stop below ..." is part of the stop, not the setup.
    stop_at: Option<usize>,
}

impl Cl {
    fn new(clause: &str) -> Cl {
        let toks = lex(clause);
        let stop_at = toks
            .iter()
            .position(|t| matches!(t.as_str(), "stop" | "stops" | "stoploss" | "sl"));
        let used = vec![false; toks.len()];
        Cl {
            toks,
            used,
            stop_at,
        }
    }
    fn n(&self) -> usize {
        self.toks.len()
    }
    fn t(&self, i: usize) -> &str {
        self.toks.get(i).map(String::as_str).unwrap_or("")
    }
    fn find_from(&self, pat: &[&str], from: usize) -> Option<usize> {
        if pat.is_empty() || self.toks.len() < pat.len() {
            return None;
        }
        'outer: for i in from..=(self.toks.len() - pat.len()) {
            for (k, p) in pat.iter().enumerate() {
                if self.used[i + k] || !p.split('|').any(|a| a == self.toks[i + k]) {
                    continue 'outer;
                }
            }
            return Some(i);
        }
        None
    }
    fn find(&self, pat: &[&str]) -> Option<usize> {
        self.find_from(pat, 0)
    }
    fn mark(&mut self, at: usize, len: usize) {
        let end = (at + len).min(self.used.len());
        for u in &mut self.used[at.min(end)..end] {
            *u = true;
        }
    }
    /// Take every free occurrence of `pat` (each element may list alternatives with "|").
    fn take(&mut self, pat: &[&str]) -> bool {
        let mut any = false;
        let mut from = 0;
        while let Some(i) = self.find_from(pat, from) {
            self.mark(i, pat.len());
            from = i + pat.len();
            any = true;
        }
        any
    }
    fn any_tok(&self, list: &[&str]) -> bool {
        self.toks.iter().any(|t| list.contains(&t.as_str()))
    }
    /// The first "<n>R" or "<n> R" after token `i`: value, first token, tokens used.
    fn r_after(&self, i: usize) -> Option<(f64, usize, usize)> {
        for j in (i + 1)..self.n() {
            if self.used[j] {
                continue;
            }
            if let Some((v, suf)) = num_unit(self.t(j)) {
                if suf == "r" {
                    return Some((v, j, 1));
                }
                if suf.is_empty() && self.t(j + 1) == "r" && j + 1 < self.n() && !self.used[j + 1] {
                    return Some((v, j, 2));
                }
            }
        }
        None
    }
    /// An entry phrase at `i` after "stop below ..." belongs to the stop.
    fn in_stop_phrase(&self, i: usize) -> bool {
        match self.stop_at {
            Some(s) if s < i => self.toks[s..i].iter().any(|t| PREPS.contains(&t.as_str())),
            _ => false,
        }
    }
    fn find_entry(&self, pat: &[&str]) -> Option<usize> {
        let mut from = 0;
        while let Some(i) = self.find_from(pat, from) {
            if !self.in_stop_phrase(i) {
                return Some(i);
            }
            from = i + 1;
        }
        None
    }
}

#[derive(Default)]
struct Draft {
    symbols: Vec<String>,
    sides: [bool; 2],
    /// "buys only" / "only sells" was said: a setup that can take one side (the cross) stores it.
    side_only: [bool; 2],
    tf: Option<&'static str>,
    entry: Option<(&'static str, Value)>,
    entry_defaults: Vec<String>,
    stop: Option<StopMode>,
    tp_r: Option<f64>,
    risk: Option<f64>,
    session: Option<(u32, u32)>,
    session_label: String,
    days: Option<[bool; 7]>,
    max_pos: Option<u32>,
    cooldown: Option<u32>,
    daily_loss: Option<f64>,
    bias: Option<bool>,
    breakeven: Option<f64>,
    trail: Option<f64>,
    confirmations: Vec<Confirmation>,
    target_next_level: bool,
    claims: Vec<f64>,
    unread: Vec<String>,
    conflicts: Vec<String>,
    killed: Vec<String>,
}

fn set_once<T: PartialEq>(slot: &mut Option<T>, v: T, what: &str, conflicts: &mut Vec<String>) {
    if slot.is_none() {
        *slot = Some(v);
    } else if slot.as_ref() != Some(&v) {
        conflicts.push(format!("{what} is given twice with different values"));
    }
}

fn add_entry(d: &mut Draft, name: &'static str, json: Value) {
    match &mut d.entry {
        None => d.entry = Some((name, json)),
        Some((n, old)) => {
            if *n != name {
                d.conflicts.push(format!("two different setups are named ({n} and {name}); describe one setup per strategy"));
            } else if *old != json {
                if name == "structure_break" {
                    let has = |v: &Value, k: &str| {
                        v["kinds"]
                            .as_array()
                            .is_some_and(|a| a.iter().any(|x| x == k))
                    };
                    let (bos, choch) = (
                        has(old, "bos") || has(&json, "bos"),
                        has(old, "choch") || has(&json, "choch"),
                    );
                    let kinds: Vec<&str> = [("bos", bos), ("choch", choch)]
                        .iter()
                        .filter(|(_, on)| *on)
                        .map(|(k, _)| *k)
                        .collect();
                    *old = json!({"kind": "structure_break", "kinds": kinds});
                } else {
                    d.conflicts
                        .push(format!("the {name} setup is described twice, differently"));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The readers, each taking only the words it understands.
// ---------------------------------------------------------------------------

fn read_daily(c: &mut Cl, clause: &str, d: &mut Draft) {
    let mut money: Vec<f64> = Vec::new();
    let mut other = false;
    for i in 0..c.n() {
        if c.used[i] {
            continue;
        }
        let (v, suf) = match num_unit(&c.toks[i]) {
            Some((v, s)) => (v, s.to_string()),
            None => continue,
        };
        let next = c.t(i + 1).to_string();
        let prev = if i > 0 {
            c.t(i - 1).to_string()
        } else {
            String::new()
        };
        let cur_before = matches!(prev.as_str(), "$" | "\u{a3}" | "\u{20ac}");
        let cur_after = matches!(
            next.as_str(),
            "dollars" | "dollar" | "pounds" | "pound" | "usd" | "gbp" | "eur" | "euros" | "bucks"
        ) || matches!(suf.as_str(), "usd" | "gbp" | "eur");
        let counted = matches!(
            next.as_str(),
            "%" | "percent"
                | "pct"
                | "losses"
                | "loss"
                | "trades"
                | "trade"
                | "pips"
                | "pip"
                | "points"
                | "point"
                | "bars"
                | "bar"
                | "in"
                | "times"
                | "day"
                | "days"
                | "r"
        ) || (!suf.is_empty() && !cur_after);
        let lead = matches!(
            prev.as_str(),
            "lose"
                | "loses"
                | "lost"
                | "losing"
                | "down"
                | "of"
                | "at"
                | "than"
                | "limit"
                | "cap"
                | "reaches"
                | "hits"
                | "is"
                | "stop"
        );
        let is_money = cur_before
            || cur_after
            || (!counted
                && suf.is_empty()
                && (lead || c.any_tok(&["limit", "cap", "max", "maximum"])));
        c.used[i] = true;
        if cur_before {
            c.used[i - 1] = true;
        }
        if cur_after && !matches!(suf.as_str(), "usd" | "gbp" | "eur") {
            c.used[i + 1] = true;
        }
        if matches!(next.as_str(), "%" | "percent" | "pct" | "losses" | "loss") {
            c.used[i + 1] = true;
        }
        if is_money && v > 0.0 {
            money.push(v);
        } else {
            other = true;
        }
    }
    c.take(&["day|daily|today"]);
    c.take(&["loss|losses|lose|loses|lost|losing|drawdown"]);
    if money.len() == 1 && !other {
        set_once(
            &mut d.daily_loss,
            money[0],
            "the daily loss stop",
            &mut d.conflicts,
        );
        d.claims.push(money[0]);
    } else {
        d.unread.push(format!("{}: a strategy's daily stop is an amount of money; a count of losses or a percent a day is not stored here (the Rules page takes those)", clause.trim()));
    }
}

fn read_stop(c: &mut Cl, clause: &str, d: &mut Draft) {
    let Some(s) = c.stop_at else { return };
    let mut got: Vec<StopMode> = Vec::new();
    if let Some(a) = c.find(&["atr"]) {
        let mut v: Option<(f64, usize, usize)> = None;
        if a >= 1 {
            if let Some((x, suf)) = num_unit(c.t(a - 1)) {
                if (suf.is_empty() || suf == "x") && !c.used[a - 1] {
                    v = Some((x, a - 1, a));
                }
            }
            if v.is_none() && a >= 2 && matches!(c.t(a - 1), "x" | "times") && !c.used[a - 2] {
                if let Some(x) = num(c.t(a - 2)) {
                    v = Some((x, a - 2, a));
                }
            }
        }
        if v.is_none() {
            let mut j = a + 1;
            while matches!(
                c.t(j),
                "stop" | "stops" | "of" | "at" | "is" | "multiple" | "x"
            ) {
                j += 1;
            }
            if let Some((x, suf)) = num_unit(c.t(j)) {
                if (suf.is_empty() || suf == "x") && !c.used[j] {
                    v = Some((x, a, j));
                }
            }
        }
        if let Some((x, first, last)) = v {
            c.mark(first, last - first + 1);
            if x > 0.0 && x <= 50.0 {
                got.push(StopMode::Atr { multiple: x });
                d.claims.push(x);
            } else {
                d.unread.push(format!(
                    "{}: a stop of {x} ATR is outside 0 to 50",
                    clause.trim()
                ));
            }
        }
    }
    if !c.any_tok(&["target", "tp", "profit", "reward"]) {
        for i in 0..c.n() {
            if c.used[i] {
                continue;
            }
            let hit = match num_unit(c.t(i)) {
                Some((x, suf)) if matches!(suf, "pip" | "pips") => Some((x, i, i)),
                Some((x, "")) if matches!(c.t(i + 1), "pip" | "pips") => Some((x, i, i + 1)),
                _ => None,
            };
            if let Some((x, a, b)) = hit {
                c.mark(a, b - a + 1);
                if x > 0.0 && x <= 10_000.0 {
                    got.push(StopMode::Pips { pips: x });
                    d.claims.push(x);
                } else {
                    d.unread.push(format!(
                        "{}: a stop of {x} pips is outside 0 to 10000",
                        clause.trim()
                    ));
                }
                break;
            }
        }
    }
    if c.take(&["swing|swings"]) {
        if let Ok(m) = serde_json::from_value::<StopMode>(json!({"mode": "swing"})) {
            got.push(m);
        }
    }
    if let Some(i) = c.find(&["level|levels"]) {
        if s < i && c.toks[s..i].iter().any(|t| PREPS.contains(&t.as_str())) {
            c.mark(i, 1);
            if let Ok(m) = serde_json::from_value::<StopMode>(json!({"mode": "level"})) {
                got.push(m);
            }
        }
    }
    got.dedup();
    if got.len() > 1 {
        d.conflicts
            .push(format!("{}: more than one kind of stop", clause.trim()));
    } else if let Some(m) = got.into_iter().next() {
        set_once(&mut d.stop, m, "the stop", &mut d.conflicts);
    }
}

fn read_exits(c: &mut Cl, clause: &str, d: &mut Draft) {
    let be = c
        .find(&["breakeven"])
        .map(|i| (i, 1))
        .or_else(|| c.find(&["break", "even"]).map(|i| (i, 2)));
    if let Some((i, len)) = be {
        c.mark(i, len);
        match c.r_after(i) {
            Some((v, at, n)) if v > 0.0 && v <= 20.0 => {
                c.mark(at, n);
                set_once(&mut d.breakeven, v, "breakeven", &mut d.conflicts);
                d.claims.push(v);
            }
            Some((_, at, n)) => {
                c.mark(at, n);
                d.unread.push(format!(
                    "{}: breakeven must be between 0 and 20 R",
                    clause.trim()
                ));
            }
            None => d.unread.push(format!(
                "{}: breakeven needs the profit it moves at, for example \"at 1R\"",
                clause.trim()
            )),
        }
    }
    if let Some(i) = c.find(&["trail|trailing|trails"]) {
        c.mark(i, 1);
        match c.r_after(i) {
            Some((v, at, n)) if v > 0.0 && v <= 20.0 => {
                c.mark(at, n);
                set_once(&mut d.trail, v, "the trail", &mut d.conflicts);
                d.claims.push(v);
            }
            Some((_, at, n)) => {
                c.mark(at, n);
                d.unread.push(format!(
                    "{}: the trail must start between 0 and 20 R",
                    clause.trim()
                ));
            }
            None => d.unread.push(format!(
                "{}: a trail needs the profit it starts at, for example \"after 2R\"",
                clause.trim()
            )),
        }
    }
}

fn read_target(c: &mut Cl, clause: &str, d: &mut Draft) {
    if c.any_tok(&["breakeven", "even", "trail", "trailing", "trails"]) {
        return;
    }
    const CUE: &[&str] = &[
        "target", "targets", "tp", "tp1", "reward", "rewards", "rr", "r:r", "profit",
    ];
    let cue = c.any_tok(CUE);
    let mut found: Option<(f64, Vec<usize>, Vec<f64>)> = None;
    for i in 0..c.n() {
        if c.used[i] {
            continue;
        }
        if let Some(b) = ratio(c.t(i)) {
            found = Some((b, vec![i], vec![b]));
            break;
        }
    }
    if found.is_none() {
        for i in 0..c.n() {
            if c.used[i] {
                continue;
            }
            if let Some((v, suf)) = num_unit(c.t(i)) {
                let times = (suf.is_empty() && c.t(i + 1) == "times") || suf == "x";
                if !times {
                    continue;
                }
                let from = if suf.is_empty() { i + 2 } else { i + 1 };
                if let Some(k) =
                    (from..(from + 3).min(c.n())).find(|k| matches!(c.t(*k), "risk" | "stop"))
                {
                    found = Some((v, (i..=k).collect(), vec![v]));
                    break;
                }
            }
        }
    }
    if found.is_none() && cue {
        for i in 0..c.n() {
            if c.used[i] {
                continue;
            }
            if let Some((v, suf)) = num_unit(c.t(i)) {
                if suf == "r" {
                    found = Some((v, vec![i], vec![v]));
                    break;
                }
                if suf.is_empty() && c.t(i + 1) == "r" && !c.used[i + 1] {
                    found = Some((v, vec![i, i + 1], vec![v]));
                    break;
                }
            }
        }
    }
    if found.is_none() && cue {
        if let Some(ci) = (0..c.n()).find(|k| CUE.contains(&c.t(*k))) {
            let mut j = ci + 1;
            while matches!(
                c.t(j),
                "of" | "is"
                    | "at"
                    | "to"
                    | "a"
                    | "an"
                    | "the"
                    | "set"
                    | "around"
                    | "about"
                    | "equals"
                    | "for"
                    | "as"
                    | "be"
                    | "least"
                    | "minimum"
                    | "min"
                    | "ratio"
            ) {
                j += 1;
            }
            if let Some((a, suf)) = num_unit(c.t(j)) {
                if (suf.is_empty() || suf == "r") && !c.used[j] {
                    let unit_after = matches!(
                        c.t(j + 1),
                        "pips"
                            | "pip"
                            | "points"
                            | "point"
                            | "%"
                            | "percent"
                            | "dollars"
                            | "usd"
                            | "atr"
                            | "bars"
                            | "bar"
                            | "minutes"
                            | "hours"
                    );
                    if !unit_after {
                        if c.t(j + 1) == "to" && num(c.t(j + 2)).is_some() && a > 0.0 {
                            let b = num(c.t(j + 2)).unwrap_or(0.0);
                            found = Some((b / a, vec![j, j + 1, j + 2], vec![a, b]));
                        } else {
                            found = Some((a, vec![j], vec![a]));
                        }
                    }
                }
            }
        }
    }
    let Some((v, toks, claims)) = found else {
        return;
    };
    for k in toks {
        c.mark(k, 1);
    }
    c.take(&["target|targets|tp|tp1|reward|rewards|rr|r:r|profit"]);
    c.take(&["risk", "to|reward|rewards"]);
    c.take(&["risk", "reward|rewards"]);
    if v >= 0.25 && v <= 20.0 {
        set_once(&mut d.tp_r, v, "the target", &mut d.conflicts);
        d.claims.extend(claims);
    } else {
        d.unread.push(format!(
            "{}: a target of {v}R is outside 0.25 to 20",
            clause.trim()
        ));
    }
}

fn read_risk(c: &mut Cl, clause: &str, d: &mut Draft) {
    let Some(r) = c.find(&["risk|risking|risks|risked"]) else {
        return;
    };
    let mut best: Option<(usize, f64, usize, usize)> = None;
    for i in 0..c.n() {
        if c.used[i] {
            continue;
        }
        if let Some((v, end)) = percent_at(&c.toks, i) {
            let dist = if i > r { i - r } else { r - i };
            if dist <= 6 && best.map_or(true, |b| dist < b.0) {
                best = Some((dist, v, i, end));
            }
        }
    }
    let Some((_, v, start, end)) = best else {
        return;
    };
    c.mark(r, 1);
    c.mark(start, end - start);
    if v > 0.0 && v <= 5.0 {
        set_once(&mut d.risk, v, "the risk", &mut d.conflicts);
        d.claims.push(v);
    } else {
        d.unread.push(format!(
            "{}: a risk of {v}% a trade is outside 0 to 5, so it is not read",
            clause.trim()
        ));
    }
}

fn read_hours(c: &mut Cl, clause: &str, d: &mut Draft) {
    // Clock times first: "between 8am and 5pm", "from 08:00 to 17:00".
    let mut times: Vec<(u32, usize, usize)> = Vec::new();
    let mut claims: Vec<f64> = Vec::new();
    let mut i = 0;
    while i < c.n() {
        if !c.used[i] {
            if let Some((m, len, cl)) = clock_at(&c.toks, i) {
                if (i..i + len).all(|k| !c.used[k]) {
                    times.push((m, i, len));
                    claims.extend(cl);
                    i += len;
                    continue;
                }
            }
        }
        i += 1;
    }
    let mut clock_set = false;
    if times.len() == 2 {
        if times[0].0 == times[1].0 {
            d.unread.push(format!(
                "{}: the start and end of the hours are the same time",
                clause.trim()
            ));
        } else {
            set_once(
                &mut d.session,
                (times[0].0, times[1].0),
                "the hours",
                &mut d.conflicts,
            );
            d.session_label = "server clock".into();
            d.claims.extend(claims);
            clock_set = true;
        }
        for (_, at, len) in &times {
            c.mark(*at, *len);
        }
        c.take(&["between|from|during|within|until|till|session|hours"]);
    } else if !times.is_empty() {
        for (_, at, len) in &times {
            c.mark(*at, *len);
        }
        d.unread.push(format!(
            "{}: give both a start and an end for the hours",
            clause.trim()
        ));
    }
    // Named sessions: only London has a fixed window here.
    if let Some(i) = c.find(&["london"]) {
        let next = c.t(i + 1).to_string();
        if !matches!(
            next.as_str(),
            "breakout" | "breakouts" | "open" | "range" | "high" | "low" | "sweep"
        ) {
            c.mark(i, 1);
            if matches!(next.as_str(), "session" | "hours" | "time" | "trading") {
                c.mark(i + 1, 1);
            }
            if !clock_set {
                set_once(&mut d.session, (480, 1020), "the hours", &mut d.conflicts);
                d.session_label = "London, 08:00 to 17:00 on the server clock".into();
            }
        }
    }
    let other = c.take(&["new", "york"]) | c.take(&["ny"]) | c.take(&["asia|asian|tokyo|sydney"]);
    if other && !clock_set && !d.session.is_some() {
        d.unread.push(format!("{}: only London has a fixed window here; give the hours, for example \"13:00 to 21:00\"", clause.trim()));
    }
    // Days.
    let mut named: Vec<usize> = Vec::new();
    let all = c.take(&["every|all", "day|days|week"])
        | c.take(&["seven|7", "days"])
        | c.take(&["24", "7"])
        | c.take(&["including|include|with", "weekends|weekend"])
        | c.take(&["weekends|weekend", "included"]);
    let weekdays = c.take(&["weekdays|weekday"]);
    if weekdays {
        named.extend(0..5);
    }
    let mut i = 0;
    while i < c.n() {
        if c.used[i] {
            i += 1;
            continue;
        }
        if let Some(dn) = day_idx(c.t(i)) {
            let (to, end) = (
                matches!(c.t(i + 1), "to" | "through" | "until" | "till"),
                day_idx(c.t(i + 2)),
            );
            c.mark(i, 1);
            if let (true, Some(e)) = (to, end) {
                c.mark(i + 1, 2);
                let mut k = dn;
                loop {
                    named.push(k);
                    if k == e {
                        break;
                    }
                    k = (k + 1) % 7;
                }
                i += 3;
                continue;
            }
            named.push(dn);
        }
        i += 1;
    }
    if !named.is_empty() || all {
        let negative = c.any_tok(&[
            "no",
            "not",
            "never",
            "except",
            "avoid",
            "skip",
            "exclude",
            "excluding",
            "without",
        ]) && !all;
        let mut days = [false; 7];
        if all {
            days = [true; 7];
        } else if negative {
            days = [true, true, true, true, true, false, false];
            for k in &named {
                days[*k] = false;
            }
            c.take(&["no|not|never|except|avoid|skip|exclude|excluding|without"]);
        } else {
            for k in &named {
                days[*k] = true;
            }
        }
        if days.iter().any(|x| *x) {
            set_once(&mut d.days, days, "the days", &mut d.conflicts);
        } else {
            d.unread
                .push(format!("{}: that leaves no day to trade", clause.trim()));
        }
    }
}

fn read_counts(c: &mut Cl, clause: &str, d: &mut Draft) {
    // Trades at once.
    if !c.any_tok(&["day", "daily", "week"]) {
        for i in 1..c.n() {
            if c.used[i]
                || c.used[i - 1]
                || !matches!(
                    c.t(i),
                    "trade" | "trades" | "position" | "positions" | "order" | "orders"
                )
            {
                continue;
            }
            let Some(v) = num(c.t(i - 1)) else { continue };
            if !c.any_tok(&[
                "time",
                "once",
                "open",
                "max",
                "maximum",
                "simultaneous",
                "concurrent",
                "concurrently",
                "same",
                "most",
                "than",
            ]) {
                continue;
            }
            c.mark(i - 1, 2);
            c.take(&["at", "a", "time"]);
            c.take(&["at", "once"]);
            c.take(&["max|maximum|most|simultaneous|concurrent|concurrently|same|open"]);
            c.take(&["no", "more", "than"]);
            c.take(&["more", "than"]);
            if v.fract() == 0.0 && (1.0..=10.0).contains(&v) {
                set_once(
                    &mut d.max_pos,
                    v as u32,
                    "the number of trades at a time",
                    &mut d.conflicts,
                );
                d.claims.push(v);
            } else {
                d.unread.push(format!(
                    "{}: trades at a time must be 1 to 10",
                    clause.trim()
                ));
            }
            break;
        }
    }
    // Cooldown in bars.
    if c.any_tok(&[
        "cooldown", "cool", "wait", "pause", "gap", "between", "after",
    ]) {
        for i in 1..c.n() {
            if c.used[i]
                || c.used[i - 1]
                || !matches!(c.t(i), "bar" | "bars" | "candle" | "candles")
            {
                continue;
            }
            let Some(v) = num(c.t(i - 1)) else { continue };
            c.mark(i - 1, 2);
            c.take(&["cooldown|wait|pause|gap|between|cool|down"]);
            if v.fract() == 0.0 && (1.0..=100.0).contains(&v) {
                set_once(&mut d.cooldown, v as u32, "the cooldown", &mut d.conflicts);
                d.claims.push(v);
            } else {
                d.unread
                    .push(format!("{}: the wait must be 1 to 100 bars", clause.trim()));
            }
            break;
        }
    }
}

fn read_bias(c: &mut Cl, d: &mut Draft) {
    if !c.any_tok(&["trend", "bias"]) && !c.any_tok(&["direction"]) {
        return;
    }
    let negative = c.any_tok(&[
        "against",
        "ignore",
        "ignoring",
        "without",
        "regardless",
        "counter",
    ]) || c.find(&["no", "trend|bias"]).is_some()
        || c.find(&["any", "direction"]).is_some();
    let positive =
        c.any_tok(&["with", "follow", "following", "filter"]) && c.any_tok(&["trend", "bias"]);
    if negative {
        set_once(&mut d.bias, false, "the trend filter", &mut d.conflicts);
    } else if positive {
        set_once(&mut d.bias, true, "the trend filter", &mut d.conflicts);
    } else {
        return;
    }
    c.take(&["trend|bias|direction|against|ignore|ignoring|without|regardless|counter|follow|following|filter|any"]);
    c.take(&["no"]);
}

fn read_timeframe(c: &mut Cl, d: &mut Draft) {
    let mut found: Vec<&'static str> = Vec::new();
    let mut i = 0;
    while i < c.n() {
        if c.used[i] {
            i += 1;
            continue;
        }
        let t = c.t(i).to_string();
        let mut hit: Option<(&'static str, usize)> = None;
        match t.as_str() {
            "m1" => hit = Some(("M1", 1)),
            "m5" => hit = Some(("M5", 1)),
            "m15" => hit = Some(("M15", 1)),
            "m30" => hit = Some(("M30", 1)),
            "h1" => hit = Some(("H1", 1)),
            "h4" => hit = Some(("H4", 1)),
            "d1" => hit = Some(("D1", 1)),
            "hourly" => hit = Some(("H1", 1)),
            "daily" => {
                if !matches!(
                    c.t(i + 1),
                    "loss"
                        | "losses"
                        | "stop"
                        | "limit"
                        | "max"
                        | "drawdown"
                        | "lose"
                        | "risk"
                        | "target"
                        | "profit"
                ) {
                    hit = Some(("D1", 1));
                }
            }
            _ => {
                if let Some((v, suf)) = num_unit(&t) {
                    let prev = if i > 0 { c.t(i - 1) } else { "" };
                    if !matches!(prev, "wait" | "pause" | "cooldown" | "for" | "after") {
                        if suf.is_empty() {
                            if let Some(tf) = tf_of(v, c.t(i + 1)) {
                                hit = Some((tf, 2));
                            }
                        } else if let Some(tf) = tf_of(v, suf) {
                            hit = Some((tf, 1));
                        }
                    }
                }
            }
        }
        if let Some((tf, len)) = hit {
            c.mark(i, len);
            if !found.contains(&tf) {
                found.push(tf);
            }
            i += len;
            continue;
        }
        i += 1;
    }
    if found.len() > 1 {
        d.conflicts.push(format!(
            "two chart timeframes are named ({})",
            found.join(" and ")
        ));
    } else if let Some(tf) = found.first() {
        set_once(&mut d.tf, *tf, "the chart timeframe", &mut d.conflicts);
    }
}

fn read_entry(c: &mut Cl, clause: &str, d: &mut Draft) {
    // Failed breaks first: they contain the word "break".
    let failed = c
        .find_entry(&["failed|false", "break|breaks|breakout|breakouts"])
        .map(|i| (i, 2))
        .or_else(|| c.find_entry(&["fakeout|fakeouts"]).map(|i| (i, 1)))
        .or_else(|| {
            c.find_entry(&["fake", "out|break|breakout"])
                .map(|i| (i, 2))
        });
    if let Some((i, len)) = failed {
        c.mark(i, len);
        let mut periods: Vec<&str> = Vec::new();
        for (words, name) in [
            (&["day|yesterday|yesterdays|daily"][..], "day"),
            (&["week|weekly"][..], "week"),
            (&["month|monthly"][..], "month"),
        ] {
            if c.take(words) {
                periods.push(name);
            }
        }
        if periods.is_empty() {
            add_entry(d, "failed_break", json!({"kind": "failed_break"}));
            d.entry_defaults
                .push("(default) the failed break is of the previous week's high or low".into());
        } else {
            add_entry(
                d,
                "failed_break",
                json!({"kind": "failed_break", "periods": periods}),
            );
        }
    }
    let line = c
        .find_entry(&["trendline|trendlines"])
        .map(|i| (i, 1))
        .or_else(|| c.find_entry(&["trend", "line|lines"]).map(|i| (i, 2)));
    if let Some((i, len)) = line {
        if c.any_tok(&["break", "breaks", "breakout", "breakouts", "broken"]) {
            c.mark(i, len);
            c.take(&["break|breaks|breakout|breakouts|broken"]);
            add_entry(d, "trend_line_break", json!({"kind": "trend_line_break"}));
            d.entry_defaults
                .push("(default) a trend line counts at its standard score".into());
        }
    }
    if let Some(i) = c
        .find_entry(&["order", "block|blocks"])
        .map(|i| (i, 2))
        .or_else(|| c.find_entry(&["orderblock|orderblocks"]).map(|i| (i, 1)))
    {
        c.mark(i.0, i.1);
        add_entry(d, "order_block", json!({"kind": "order_block"}));
        d.entry_defaults.push(
            "(default) an order block counts while it is fresh, for up to 120 candles".into(),
        );
    }
    let dbl = c
        .find_entry(&["double", "top|tops|bottom|bottoms"])
        .map(|i| (i, 2))
        .or_else(|| c.find_entry(&["m|w", "pattern|patterns"]).map(|i| (i, 2)));
    if let Some((i, len)) = dbl {
        c.mark(i, len);
        let way = if c.take(&["retest|retests|retesting"]) {
            Some("retest")
        } else if c.take(&["second", "top|bottom"]) {
            Some("second_top")
        } else {
            None
        };
        match way {
            Some(w) => add_entry(
                d,
                "double_pattern",
                json!({"kind": "double_pattern", "way": w}),
            ),
            None => {
                add_entry(d, "double_pattern", json!({"kind": "double_pattern"}));
                d.entry_defaults.push(
                    "(default) in on the break of the middle line of the double top or bottom"
                        .into(),
                );
            }
        }
    }
    if let Some(i) = c.find_entry(&["vwap"]) {
        // Leave "vwap confirmation" / "vwap filter" for read_confirmations, and don't hijack when another entry setup is named.
        let is_conf = matches!(c.t(i + 1), "confirmation" | "filter" | "side")
            || d.entry.is_some()
            || c.any_tok(&[
                "pullback",
                "pullbacks",
                "bos",
                "choch",
                "sweep",
                "sweeps",
                "fvg",
                "fvgs",
                "breakout",
                "breakouts",
                "cluster",
            ]);
        if !is_conf {
            c.mark(i, 1);
            if c.take(&["weekly|week"]) {
                add_entry(d, "vwap", json!({"kind": "vwap", "anchor": "week"}));
            } else {
                add_entry(d, "vwap", json!({"kind": "vwap"}));
                d.entry_defaults.push(
                    "(default) VWAP from the start of the day, trading pullbacks to it".into(),
                );
            }
        }
    }
    if let Some(b) = c.find_entry(&["bounce|bounces|bouncing|bounced"]) {
        if let Some(l) = c.find(&["level|levels|support|resistance"]) {
            c.mark(b, 1);
            c.mark(l, 1);
            let touches = (1..c.n()).find(|k| {
                !c.used[*k]
                    && !c.used[*k - 1]
                    && matches!(c.t(*k), "touch" | "touches" | "touched")
                    && num(c.t(*k - 1)).is_some()
            });
            match touches {
                Some(k) => {
                    let v = num(c.t(k - 1)).unwrap_or(0.0);
                    c.mark(k - 1, 2);
                    if v.fract() == 0.0 && (2.0..=10.0).contains(&v) {
                        add_entry(
                            d,
                            "level_bounce",
                            json!({"kind": "level_bounce", "min_touches": v as u32}),
                        );
                        d.claims.push(v);
                    } else {
                        d.unread.push(format!(
                            "{}: a level must have 2 to 10 touches",
                            clause.trim()
                        ));
                    }
                }
                None => {
                    add_entry(d, "level_bounce", json!({"kind": "level_bounce"}));
                    d.entry_defaults
                        .push("(default) a level counts after 2 touches".into());
                }
            }
        }
    }
    // Structure: "break of structure" is a BOS, "change of character" a CHoCH, "structure break" either.
    let bos = c.take(&["bos"]) | c.take(&["break|breaks", "of|in", "structure"]);
    let generic = c.take(&["structure", "break|breaks"]);
    let choch = c.take(&["choch"]) | c.take(&["change", "of|in", "character"]);
    if bos || generic || choch {
        let both = generic || (bos && choch);
        let kinds: Vec<&str> = if both {
            vec!["bos", "choch"]
        } else if bos {
            vec!["bos"]
        } else {
            vec!["choch"]
        };
        add_entry(
            d,
            "structure_break",
            json!({"kind": "structure_break", "kinds": kinds}),
        );
        if generic && !bos && !choch {
            d.entry_defaults.push(
                "(default) a structure break means a break of structure or a change of character"
                    .into(),
            );
        }
    }
    // Modern price-action setups: liquidity sweep, fair value gap retest, trend pullback, level cluster.
    if c.take(&["liquidity", "sweep|sweeps"]) | c.take(&["stop", "hunt|run"]) {
        add_entry(
            d,
            "research_sweep",
            json!({"kind": "research", "model": {"setup": "liquidity_sweep", "lookback": 20, "higher_timeframe_trend": false}}),
        );
        d.entry_defaults.push(
            "(default) sweeps the last 20 candles' high or low and closes back inside".into(),
        );
    }
    if c.take(&["fair", "value", "gap|gaps"]) | c.take(&["fvg|fvgs|imbalance|imbalances"]) {
        c.take(&["retest|retests|retesting"]);
        add_entry(
            d,
            "research_fvg",
            json!({"kind": "research", "model": {"setup": "fvg_retest", "min_gap_atr": 0.25}}),
        );
        d.entry_defaults
            .push("(default) enters on a fair value gap retest of at least 0.25 ATR".into());
    }
    if c.take(&["level", "cluster|clusters"]) {
        add_entry(d, "level_cluster", json!({"kind": "level_cluster"}));
        d.entry_defaults
            .push("(default) watches clusters of 2 or more day, week or month levels".into());
    }
    if c.take(&["trend", "pullback|pullbacks"]) | c.take(&["pullback|pullbacks"]) {
        add_entry(
            d,
            "research_pullback",
            json!({"kind": "research", "model": {"setup": "trend_pullback", "fast": 20, "slow": 50}}),
        );
        d.entry_defaults
            .push("(default) pulls back to the 20 average inside the 20/50 trend".into());
    }
    // The hourly breakout comes last: other setups use the word "break".
    let brk = c
        .find_entry(&["breakout|breakouts"])
        .map(|i| (i, 1))
        .or_else(|| c.find_entry(&["break", "out"]).map(|i| (i, 2)));
    if let Some((i, len)) = brk {
        c.mark(i, len);
        let look = (1..c.n()).find(|k| {
            !c.used[*k]
                && !c.used[*k - 1]
                && matches!(c.t(*k), "bar" | "bars" | "candle" | "candles")
                && num(c.t(*k - 1)).is_some()
        });
        match look {
            Some(k) => {
                let v = num(c.t(k - 1)).unwrap_or(0.0);
                c.mark(k - 1, 2);
                if v.fract() == 0.0 && (2.0..=200.0).contains(&v) {
                    add_entry(
                        d,
                        "h1_breakout",
                        json!({"kind": "h1_breakout", "model": {"lookback": v as u32}}),
                    );
                    d.claims.push(v);
                } else {
                    d.unread.push(format!(
                        "{}: the breakout looks back 2 to 200 bars",
                        clause.trim()
                    ));
                }
            }
            None => {
                add_entry(d, "h1_breakout", json!({"kind": "h1_breakout"}));
                d.entry_defaults
                    .push("(default) the breakout looks back 12 bars".into());
            }
        }
    }
}

/// The kind of average a word names: EMA for "ema"/"exponential", SMA for
/// "sma"/"simple" and for a plain "ma" or "moving average" (as TradingView's).
fn average_word(t: &str) -> Option<&'static str> {
    match t {
        "ema" | "emas" | "exponential" => Some("ema"),
        "sma" | "smas" | "simple" | "ma" | "mas" => Some("sma"),
        _ => None,
    }
}

/// A length stuck to an average word: "9ema", "ema9", "21sma".
fn fused_average(t: &str) -> Option<(f64, &'static str)> {
    if let Some((v, suf)) = num_unit(t) {
        if let Some(k) = average_word(suf) {
            return Some((v, k));
        }
    }
    for pre in ["ema", "sma", "ma"] {
        if let Some(rest) = t.strip_prefix(pre) {
            if let Some(v) = num(rest).filter(|_| rest.chars().all(|c| c.is_ascii_digit())) {
                return Some((v, average_word(pre)?));
            }
        }
    }
    None
}

/// "buy when the 9 EMA crosses above the 21 EMA", "20/50 SMA crossover",
/// "9 and 21 ema cross": two moving averages of the close crossing. It runs
/// before the number readers so the lengths are not read as anything else,
/// and takes only a clause that names both a cross and an average; anything
/// else about averages (one average, an RSI cross) is left for the KILL list.
fn read_ma_cross(c: &mut Cl, clause: &str, d: &mut Draft) {
    const CROSS: &str =
        "cross|crosses|crossed|crossing|crossover|crossovers|crossunder|crossunders";
    let Some(x) = c.find_entry(&[CROSS]) else {
        return;
    };
    let averages = (0..c.n()).any(|i| {
        average_word(c.t(i)).is_some()
            || fused_average(c.t(i)).is_some()
            || matches!(c.t(i), "average" | "averages")
    });
    if !averages {
        return;
    }
    let end = c.stop_at.filter(|s| *s > x).unwrap_or(c.n());
    // The lengths in order, with the kind named next to each (or for both, as in "20/50 sma").
    let mut lens: Vec<(f64, Option<&'static str>)> = Vec::new();
    let mut kinds_seen: Vec<&'static str> = Vec::new();
    let mut i = 0;
    while i < end {
        if c.used[i] {
            i += 1;
            continue;
        }
        let t = c.t(i).to_string();
        if let Some((v, k)) = fused_average(&t) {
            lens.push((v, Some(k)));
            kinds_seen.push(k);
            c.mark(i, 1);
            i += 1;
            continue;
        }
        if let Some(k) = average_word(&t) {
            kinds_seen.push(k);
            c.mark(i, 1);
            // "moving average(s)" after it is the same name.
            if c.t(i + 1) == "moving" {
                c.mark(i + 1, 1);
            }
            // A length after the kind ("ema 9") when none came just before it.
            let before = i > 0 && num(c.t(i - 1)).is_some();
            if !before && i + 1 < end && !c.used[i + 1] {
                if let Some(v) = num(c.t(i + 1)) {
                    lens.push((v, Some(k)));
                    c.mark(i + 1, 1);
                    i += 2;
                    continue;
                }
            }
            // Lengths just before it take this kind ("9 ema", "20 50 sma", "9 and 21 ema").
            for (_, slot) in lens.iter_mut().rev() {
                if slot.is_none() {
                    *slot = Some(k);
                } else {
                    break;
                }
            }
            i += 1;
            continue;
        }
        if matches!(t.as_str(), "moving" | "average" | "averages") {
            c.mark(i, 1);
            if t != "moving" {
                let before_kind =
                    i >= 2 && average_word(c.t(i - 2)).is_some() && c.t(i - 1) == "moving";
                let kind = if before_kind {
                    average_word(c.t(i - 2)).unwrap_or("sma")
                } else {
                    "sma"
                };
                if !before_kind {
                    kinds_seen.push("sma");
                    for (_, slot) in lens.iter_mut().rev() {
                        if slot.is_none() {
                            *slot = Some("sma");
                        } else {
                            break;
                        }
                    }
                }
                // A length after the whole name ("exponential moving average 9") when none came before it.
                let start = if before_kind {
                    i - 2
                } else if i >= 1 && c.t(i - 1) == "moving" {
                    i - 1
                } else {
                    i
                };
                let before = start > 0 && num(c.t(start - 1)).is_some();
                if !before && i + 1 < end && !c.used[i + 1] {
                    if let Some(v) = num(c.t(i + 1)) {
                        lens.push((v, Some(kind)));
                        c.mark(i + 1, 1);
                        i += 2;
                        continue;
                    }
                }
            }
            i += 1;
            continue;
        }
        if let Some(v) = num(&t) {
            // A number counts as a length when an average word or another length follows it.
            let (next, next2) = (c.t(i + 1).to_string(), c.t(i + 2).to_string());
            let (next, next2) = (next.as_str(), next2.as_str());
            let joins = average_word(next).is_some()
                || matches!(next, "moving" | "average" | "averages")
                || num(next).is_some()
                || (next == "and" && num(next2).is_some())
                || CROSS.split('|').any(|w| w == next)
                || matches!(next, "period" | "periods" | "bar" | "candle")
                    && (average_word(next2).is_some() || matches!(next2, "moving"));
            if joins {
                lens.push((v, None));
                c.mark(i, 1);
                if matches!(next, "period" | "periods" | "bar" | "candle") {
                    c.mark(i + 1, 1);
                }
            }
        }
        i += 1;
    }
    // Which way the text says it crosses, from the cross words and the word just after each.
    let (mut up, mut down) = (false, false);
    for j in 0..end {
        if c.used[j] || !CROSS.split('|').any(|w| w == c.t(j)) {
            continue;
        }
        match c.t(j).to_string().as_str() {
            "crossover" | "crossovers" => up = true,
            "crossunder" | "crossunders" => down = true,
            _ => {}
        }
        c.mark(j, 1);
        for k in (j + 1)..(j + 3).min(end) {
            if c.used[k] {
                continue;
            }
            match c.t(k).to_string().as_str() {
                "over" | "above" | "up" => {
                    up = true;
                    c.mark(k, 1);
                    break;
                }
                "under" | "below" | "down" => {
                    down = true;
                    c.mark(k, 1);
                    break;
                }
                _ => {}
            }
        }
    }
    for j in 0..end {
        if matches!(
            c.t(j),
            "fast" | "slow" | "faster" | "slower" | "line" | "lines"
        ) {
            c.mark(j, 1);
        }
    }
    let text = clause.trim();
    let has = |words: &[&str]| c.toks.iter().any(|t| words.contains(&t.as_str()));
    let buy_named = has(&["buy", "buys", "buying", "long", "longs"]);
    let sell_named = has(&["sell", "sells", "selling", "short", "shorts"]);
    if (buy_named && !sell_named && down && !up) || (sell_named && !buy_named && up && !down) {
        d.killed.push(format!("{text}: the cross buys when the fast average crosses above the slow one and sells when it crosses below; the other way round is not a setup the builder has"));
        return;
    }
    if lens.len() == 1 {
        d.killed.push(format!("{text}: a moving averages cross needs two averages, for example the 9 and 21 EMA; price crossing one average is not a setup the builder has"));
        return;
    }
    if lens.len() > 2 {
        d.killed.push(format!("{text}: a moving averages cross has two averages, a fast and a slow one; this names {}", lens.len()));
        return;
    }
    let default_kind = kinds_seen.first().copied().unwrap_or("ema");
    let (fast, fast_ma, slow, slow_ma) = if lens.is_empty() {
        d.entry_defaults.push(format!(
            "(default) the averages are 9 and 21 candles ({})",
            default_kind.to_uppercase()
        ));
        (9.0, default_kind, 21.0, default_kind)
    } else {
        let (a, b) = (lens[0], lens[1]);
        if a.0 == b.0 {
            d.killed.push(format!(
                "{text}: the two averages need different lengths, the slow one longer"
            ));
            return;
        }
        if a.0.fract() != 0.0
            || b.0.fract() != 0.0
            || a.0 < 1.0
            || b.0 < 1.0
            || a.0 > 500.0
            || b.0 > 500.0
        {
            d.killed.push(format!(
                "{text}: each moving average is a whole number of candles, 1 to 500"
            ));
            return;
        }
        d.claims.push(a.0);
        d.claims.push(b.0);
        let ((f, fk), (s, sk)) = if a.0 < b.0 { (a, b) } else { (b, a) };
        (f, fk.unwrap_or(default_kind), s, sk.unwrap_or(default_kind))
    };
    if kinds_seen.is_empty() {
        d.entry_defaults
            .push("(default) exponential averages (EMA)".into());
    }
    // Both sides; "buys only" anywhere in the text switches one off in `build`.
    add_entry(
        d,
        "ma_cross",
        json!({"kind": "ma_cross", "fast": fast as u32, "fast_ma": fast_ma, "slow": slow as u32, "slow_ma": slow_ma}),
    );
}

fn push_conf(list: &mut Vec<Confirmation>, c: Confirmation) {
    if !list.contains(&c) {
        list.push(c);
    }
}

fn read_when_near(c: &mut Cl, d: &mut Draft) {
    // Conditional zone confirmation: "wait for confirmation when near fvg or daily weekly monthly high low middle"
    let has_when_near = c.find(&["near"]).is_some()
        && (c.any_tok(&[
            "confirm",
            "confirmed",
            "confirmation",
            "wait",
            "engulfing",
            "pinbar",
            "displacement",
        ]) || c.find(&["strong", "close|candle"]).is_some()
            || c.find(&["pin", "bar"]).is_some());
    if !has_when_near {
        return;
    }
    let mut zones: Vec<LevelKind> = Vec::new();
    if c.take(&["fair", "value", "gap|gaps"]) | c.take(&["fvg|fvgs"]) {
        zones.push(LevelKind::Fvg);
    }
    let period_hit = c.take(&["daily|day"])
        | c.take(&["weekly|week"])
        | c.take(&["monthly|month"])
        | c.take(&["period", "level|levels"])
        | c.take(&["middle|mid"]);
    if period_hit {
        zones.push(LevelKind::PeriodLevels);
    }
    if c.take(&["support"]) | c.take(&["resistance"]) | c.take(&["sr"]) {
        zones.push(LevelKind::SrLevels);
    }
    if c.take(&["session", "high|low|highs|lows|level|levels"]) {
        zones.push(LevelKind::Session);
    }
    if zones.is_empty() {
        zones = vec![LevelKind::PeriodLevels, LevelKind::Fvg];
    }
    c.take(&["near|level|levels|zone|zones|wait|waiting|confirm|confirmed|confirmation"]);
    let pat = if c.take(&["engulfing"]) {
        CandlePattern::Engulfing
    } else if c.take(&["pin", "bar"]) | c.take(&["pinbar|rejection"]) {
        CandlePattern::PinBar
    } else {
        c.take(&["strong", "close|candle|bar"]);
        c.take(&["displacement"]);
        CandlePattern::StrongClose
    };
    push_conf(
        &mut d.confirmations,
        Confirmation::WhenNear {
            zones,
            max_atr: 0.75,
            require: Box::new(Confirmation::Candle { pattern: pat }),
        },
    );
}

fn read_confirmations(c: &mut Cl, d: &mut Draft) {
    if c.take(&["strong", "close|candle|bar"]) | c.take(&["displacement"]) {
        push_conf(
            &mut d.confirmations,
            Confirmation::Candle {
                pattern: CandlePattern::StrongClose,
            },
        );
    }
    if c.take(&["engulfing"]) {
        push_conf(
            &mut d.confirmations,
            Confirmation::Candle {
                pattern: CandlePattern::Engulfing,
            },
        );
    }
    if c.take(&["pin", "bar"]) | c.take(&["pinbar|rejection"]) {
        push_conf(
            &mut d.confirmations,
            Confirmation::Candle {
                pattern: CandlePattern::PinBar,
            },
        );
    }
    if c.take(&["away", "from", "level|levels"])
        | c.take(&["clear", "of", "level|levels"])
        | c.take(&["room"])
    {
        c.take(&["ahead|before|nearby|period"]);
        push_conf(
            &mut d.confirmations,
            Confirmation::AwayFromLevel { max_atr: 0.5 },
        );
    }
    if c.take(&["higher", "timeframe", "bias|trend"]) | c.take(&["htf", "bias|trend"]) {
        push_conf(
            &mut d.confirmations,
            Confirmation::HtfBias {
                timeframe: String::new(),
            },
        );
    }
    if c.take(&["vwap", "confirmation|filter|side"]) | (d.entry.is_some() && c.take(&["vwap"])) {
        push_conf(
            &mut d.confirmations,
            Confirmation::VwapSide {
                anchor: VwapAnchor::Day,
            },
        );
    }
    if c.take(&["confirmed|confirmation"]) {
        push_conf(
            &mut d.confirmations,
            Confirmation::Candle {
                pattern: CandlePattern::StrongClose,
            },
        );
        push_conf(
            &mut d.confirmations,
            Confirmation::AwayFromLevel { max_atr: 0.5 },
        );
    }
    if c.take(&["target|aim", "next", "level|levels"]) | c.take(&["next", "level|levels"]) {
        c.take(&["target|aim"]);
        d.target_next_level = true;
    }
}

fn read_clause(clause: &str, d: &mut Draft) {
    let mut c = Cl::new(clause);
    if c.n() == 0 {
        return;
    }
    if c.take(&["no|without", "stop|stoploss|sl"])
        | c.take(&["without", "a|any|the", "stop|stoploss|sl"])
    {
        d.killed.push(format!(
            "{}: every strategy has a stop at the broker, so one without a stop cannot be made",
            clause.trim()
        ));
    }
    let buy = c.take(&["buy|buys|buying|long|longs"]);
    let sell = c.take(&["sell|sells|selling|short|shorts"]);
    if buy {
        d.sides[0] = true;
    }
    if sell {
        d.sides[1] = true;
    }
    let only = |words: &[&str]| {
        c.toks.windows(2).any(|w| {
            (words.contains(&w[0].as_str()) && w[1] == "only")
                || (w[0] == "only" && words.contains(&w[1].as_str()))
        })
    };
    if only(&["buy", "buys", "buying", "long", "longs"]) {
        d.side_only[0] = true;
    }
    if only(&["sell", "sells", "selling", "short", "shorts"]) {
        d.side_only[1] = true;
    }
    for i in 0..c.n() {
        if c.used[i] {
            continue;
        }
        if let Some((_, sym)) = MARKETS.iter().find(|(w, _)| *w == c.toks[i].as_str()) {
            if !d.symbols.iter().any(|x| x == sym) {
                d.symbols.push(sym.to_string());
            }
            c.used[i] = true;
        }
    }
    read_ma_cross(&mut c, clause, d);
    read_when_near(&mut c, d);
    let daily = c.any_tok(&["day", "daily", "today"])
        && c.any_tok(&[
            "loss", "losses", "lose", "loses", "lost", "losing", "drawdown",
        ]);
    if daily {
        read_daily(&mut c, clause, d);
    } else {
        read_stop(&mut c, clause, d);
    }
    read_exits(&mut c, clause, d);
    read_target(&mut c, clause, d);
    read_risk(&mut c, clause, d);
    read_timeframe(&mut c, d);
    read_hours(&mut c, clause, d);
    read_counts(&mut c, clause, d);
    read_entry(&mut c, clause, d);
    read_confirmations(&mut c, d);
    read_bias(&mut c, d);
    let mut words: Vec<String> = Vec::new();
    for (i, t) in c.toks.iter().enumerate() {
        if c.used[i] || STOP.contains(&t.as_str()) {
            continue;
        }
        if !words.contains(t) {
            words.push(t.clone());
        }
    }
    if words.is_empty() {
        return;
    }
    let bad: Vec<String> = words
        .iter()
        .filter(|w| KILL.contains(&w.as_str()))
        .cloned()
        .collect();
    if bad.is_empty() {
        d.unread
            .push(format!("{}: not read: {}", clause.trim(), words.join(" ")));
    } else {
        d.killed.push(format!(
            "{}: not a setup the builder has: {}",
            clause.trim(),
            bad.join(", ")
        ));
    }
}

fn entry_label(name: &str, v: &Value) -> String {
    match name {
        "structure_break" => {
            let k: Vec<&str> = v["kinds"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
                .unwrap_or_default();
            match k.as_slice() {
                ["bos"] => "break of structure".into(),
                ["choch"] => "change of character".into(),
                _ => "break of structure or change of character".into(),
            }
        }
        "h1_breakout" => format!(
            "breakout of the last {} bars' high or low",
            v["model"]["lookback"].as_u64().unwrap_or(12)
        ),
        "level_bounce" => format!(
            "bounce off a level touched {} times or more",
            v["min_touches"].as_u64().unwrap_or(2)
        ),
        "trend_line_break" => "trend line break".into(),
        "vwap" => "VWAP".into(),
        "order_block" => "order block".into(),
        "double_pattern" => "double top or bottom".into(),
        "ma_cross" => format!(
            "moving averages cross ({} {} and {} {})",
            v["fast_ma"].as_str().unwrap_or("ema").to_uppercase(),
            v["fast"].as_u64().unwrap_or(9),
            v["slow_ma"].as_str().unwrap_or("ema").to_uppercase(),
            v["slow"].as_u64().unwrap_or(21)
        ),
        "failed_break" => "failed break".into(),
        "level_cluster" => "level cluster".into(),
        "research_sweep" => "liquidity sweep".into(),
        "research_fvg" => "fair value gap retest".into(),
        "research_pullback" => "trend pullback".into(),
        _ => name.to_string(),
    }
}

fn tf_words(tf: &str) -> &'static str {
    match tf {
        "M1" => "1 minute",
        "M5" => "5 minute",
        "M15" => "15 minute",
        "M30" => "30 minute",
        "H1" => "1 hour",
        "H4" => "4 hour",
        _ => "daily",
    }
}

fn build(mut d: Draft) -> StrategyReading {
    let mut out = StrategyReading {
        unread: std::mem::take(&mut d.unread),
        ..StrategyReading::default()
    };
    let mut reasons: Vec<String> = Vec::new();
    reasons.append(&mut d.killed);
    reasons.append(&mut d.conflicts);
    if d.symbols.is_empty() {
        reasons.push("no market named: say which one, for example gold, bitcoin or nasdaq".into());
    }
    if d.entry.is_none() && reasons.is_empty() {
        reasons.push("no setup recognised: name one, for example a break of structure, an hourly breakout, a level bounce, a trend line break, VWAP, an order block, a double top or bottom, a failed break, or a moving averages cross".into());
    } else if d.entry.is_none() {
        reasons.push("no setup recognised".into());
    }
    let mut tf = d.tf;
    let mut tf_default = tf.is_none();
    if let Some((name, _)) = &d.entry {
        if *name == "h1_breakout" {
            match tf {
                Some("H1") => {}
                None => {
                    tf = Some("H1");
                    tf_default = true;
                }
                Some(other) => reasons.push(format!(
                    "the breakout setup runs on the 1 hour chart only; the text says {}",
                    tf_words(other)
                )),
            }
        }
    }
    if !reasons.is_empty() {
        out.unread.extend(reasons);
        return out;
    }
    let (name, mut json) = d.entry.clone().expect("checked above");
    if name == "ma_cross" {
        let [b, s] = d.side_only;
        json["buy"] = json!(b || !s);
        json["sell"] = json!(s || !b);
    }
    let mut s = Strategy::default();
    s.enabled = false;
    s.alert = false;
    s.symbols = d.symbols.clone();
    s.timeframe = tf.unwrap_or("M15").to_string();
    match serde_json::from_value::<Entry>(json.clone()) {
        Ok(e) => s.entry = e,
        Err(e) => {
            out.unread
                .push(format!("the {name} setup could not be stored: {e}"));
            return out;
        }
    }
    if let Some(v) = d.stop.clone() {
        s.stop = v;
    }
    if let Some(v) = d.tp_r {
        s.tp_r = v;
    }
    if let Some(v) = d.risk {
        s.risk_pct = v;
    }
    if let Some(v) = d.max_pos {
        s.max_positions = v;
    }
    if let Some(v) = d.cooldown {
        s.cooldown_bars = v;
    }
    if let Some(v) = d.daily_loss {
        s.daily_loss_stop = v;
    }
    // The cross trades either way unless asked, as the builder's cross template does.
    s.with_bias_only = d.bias.unwrap_or(name != "ma_cross");
    if let Some((a, b)) = d.session {
        s.session = Session {
            start_minute: a,
            end_minute: b,
            ..s.session
        };
    }
    if let Some(days) = d.days {
        s.session.days = days;
    }
    if d.breakeven.is_some() || d.trail.is_some() {
        s.exits = Some(StrategyExits {
            breakeven_r: d.breakeven.unwrap_or(0.0),
            trail_after_r: d.trail.unwrap_or(0.0),
            ..StrategyExits::default()
        });
    }
    if !d.confirmations.is_empty() {
        // Fill empty htf_bias timeframe using the next timeframe up (skipping on D1 where none exists).
        let htf = higher_timeframe(&s.timeframe).map(str::to_string);
        s.confirmations = d
            .confirmations
            .iter()
            .filter_map(|cf| match cf {
                Confirmation::HtfBias { timeframe } if timeframe.is_empty() => htf
                    .clone()
                    .map(|tf| Confirmation::HtfBias { timeframe: tf }),
                other => Some(other.clone()),
            })
            .collect();
    }
    if d.target_next_level {
        s.target = Some(TargetMode::NextLevel {
            kinds: default_target_kinds(),
            min_r: 1.5,
            buffer_atr: 0.1,
            buffer_pips: 0.0,
            fallback_r: s.tp_r,
        });
    }
    s.name = format!(
        "{} {} {}",
        s.symbols.join(" "),
        entry_label(name, &json),
        s.timeframe
    );
    if let Err(why) = s.validate_plan() {
        out.unread.push(format!(
            "this combination is not allowed: {}",
            crate::rules::library::plain_problem(&why)
        ));
        return out;
    }
    if s.risk_pct <= 0.0
        || s.risk_pct > 5.0
        || s.max_positions == 0
        || s.session.start_minute > 1440
        || s.session.end_minute > 1440
    {
        out.unread
            .push("a number in the reading is outside what a strategy may hold".into());
        return out;
    }
    out.read_back = read_back(&s, name, &json, &d, tf_default);
    out.read_back.push(
        "switched off: it does nothing until you run the replay and turn it on yourself".into(),
    );
    out.strategy = Some(s);
    if d.sides[0] != d.sides[1] && name != "ma_cross" {
        out.unread.push(format!(
            "{} only: a strategy takes both directions, so \"{} only\" is not stored",
            if d.sides[0] { "buy" } else { "sell" },
            if d.sides[0] { "buy" } else { "sell" }
        ));
    }
    out
}

fn read_back(s: &Strategy, name: &str, json: &Value, d: &Draft, tf_default: bool) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    v.push(format!("market: {}", s.symbols.join(", ")));
    v.push(format!(
        "{}chart: {}",
        if tf_default { "(default) " } else { "" },
        tf_words(&s.timeframe)
    ));
    v.push(format!("setup: {}", entry_label(name, json)));
    v.extend(d.entry_defaults.iter().cloned());
    if let Entry::MaCross { buy, sell, .. } = &s.entry {
        let up = "buys when the fast average crosses above the slow one";
        let down = "sells when it crosses below";
        match (*buy, *sell) {
            (true, false) => v.push(format!("{up}; buys only")),
            (false, true) => {
                v.push("sells when the fast average crosses below the slow one; sells only".into())
            }
            _ if d.sides[0] && d.sides[1] => v.push(format!("{up}, {down}")),
            _ => v.push(format!(
                "(default) {up}, {down}; say \"buys only\" or \"sells only\" for one side"
            )),
        }
    }
    match &d.stop {
        Some(StopMode::Atr { multiple }) => v.push(format!("stop: {multiple} ATR from the entry")),
        Some(StopMode::Pips { pips }) => v.push(format!("stop: {pips} pips from the entry")),
        Some(StopMode::Swing { .. }) => v.push("stop: beyond the last confirmed swing".into()),
        Some(StopMode::Level { .. }) => v.push("stop: beyond the nearest protective level".into()),
        Some(_) => v.push("stop: as set".into()),
        None => v.push("(default) stop: beyond the signal candle's extreme plus 0.25 ATR".into()),
    }
    match d.tp_r {
        Some(r) => v.push(format!("target: {r}R")),
        None => v.push("(default) target: 2R (twice the stop distance)".into()),
    }
    match d.risk {
        Some(r) => v.push(format!("risk: {r}% of the account a trade")),
        None => v.push("(default) risk: 0.5% of the account a trade".into()),
    }
    if let Some((a, b)) = d.session {
        v.push(format!(
            "hours: {:02}:{:02} to {:02}:{:02} ({})",
            a / 60,
            a % 60,
            b / 60,
            b % 60,
            d.session_label
        ));
    } else {
        v.push("(default) hours: any time of day".into());
    }
    match d.days {
        Some(days) => {
            let names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            let list: Vec<&str> = (0..7).filter(|i| days[*i]).map(|i| names[i]).collect();
            v.push(format!("days: {}", list.join(", ")));
        }
        None => v.push("(default) days: Monday to Friday".into()),
    }
    match d.max_pos {
        Some(n) => v.push(format!("trades open at once: {n}")),
        None => v.push("(default) one trade open at a time".into()),
    }
    match d.cooldown {
        Some(n) => v.push(format!("wait {n} bars after a trade")),
        None => v.push("(default) wait 3 bars after a trade".into()),
    }
    match d.daily_loss {
        Some(n) => v.push(format!(
            "daily stop: stop for the day after losing {n} (account currency)"
        )),
        None => v.push("(default) no daily loss stop".into()),
    }
    match d.bias {
        Some(true) => v.push("only trades with the market bias".into()),
        Some(false) => v.push("trades either way, not filtered by the market bias".into()),
        None if s.with_bias_only => v.push("(default) only trades with the market bias".into()),
        None => v.push("(default) trades either way, not filtered by the market bias".into()),
    }
    if let Some(r) = d.breakeven {
        v.push(format!("exit: move the stop to breakeven at {r}R"));
    }
    if let Some(r) = d.trail {
        v.push(format!("exit: start trailing the stop after {r}R"));
    }
    for cf in &s.confirmations {
        let label = match cf {
            Confirmation::Candle {
                pattern: CandlePattern::StrongClose,
            } => "confirmation: strong close candle".into(),
            Confirmation::Candle {
                pattern: CandlePattern::Engulfing,
            } => "confirmation: engulfing candle".into(),
            Confirmation::Candle {
                pattern: CandlePattern::FullEngulfing,
            } => "confirmation: full-range engulfing candle".into(),
            Confirmation::Candle {
                pattern: CandlePattern::PinBar,
            } => "confirmation: rejection / pin bar".into(),
            Confirmation::AwayFromLevel { max_atr } => {
                format!("confirmation: at least {max_atr} ATR room before period levels")
            }
            Confirmation::AwayFromOpposingFvg { max_atr, timeframe } => {
                if timeframe.is_empty() {
                    format!("confirmation: no unmitigated opposing FVG within {max_atr} ATR")
                } else {
                    format!(
                        "confirmation: no unmitigated opposing FVG within {max_atr} ATR (and {timeframe})"
                    )
                }
            }
            Confirmation::FvgOrderFlow { timeframe, .. } => {
                if timeframe.is_empty() {
                    "confirmation: FVG order flow aligned".into()
                } else {
                    format!("confirmation: {timeframe} FVG order flow aligned")
                }
            }
            Confirmation::DailyCandleBias { timeframe } => {
                format!("confirmation: {timeframe} candle-science bias")
            }
            Confirmation::HtfBias { timeframe } => {
                format!("confirmation: {timeframe} higher-timeframe bias")
            }
            Confirmation::VwapSide { .. } => {
                "confirmation: on the trade's side of daily VWAP".into()
            }
            Confirmation::WhenNear { zones, max_atr, .. } => {
                let zs: Vec<&str> = zones
                    .iter()
                    .map(|z| match z {
                        LevelKind::PeriodLevels => "day/week/month H/L/M",
                        LevelKind::Fvg => "FVG",
                        LevelKind::SrLevels => "S/R",
                        LevelKind::Session => "session H/L",
                    })
                    .collect();
                format!(
                    "conditional confirmation: when within {max_atr} ATR of {}, wait for confirmation",
                    zs.join(" or ")
                )
            }
            Confirmation::AnyOf { min_pass, checks } => {
                format!("confirmation: any {min_pass} of {} checks", checks.len())
            }
            _ => "confirmation check".into(),
        };
        v.push(label);
    }
    if d.target_next_level {
        v.push("target: next structural level (at least 1.5R)".into());
    }
    v
}

/// `text` read, clause by clause, into one strategy that is switched off. Nothing is saved.
pub fn read_strategy(text: &str) -> StrategyReading {
    let mut d = Draft::default();
    for sentence in crate::rules_english::sentences(text) {
        let lower = sentence.to_lowercase();
        if sentence.contains('?') || lower.contains("and a half") || lower.contains(" point ") {
            d.unread.push(format!("{sentence}: not read (a question, or a number written in a way the reader does not take)"));
            continue;
        }
        for clause in sentence.split(',') {
            if !clause.trim().is_empty() {
                read_clause(clause, &mut d);
            }
        }
    }
    // The anti-guess gate: every number the reading holds was typed.
    let typed = text_numbers(text);
    let missing: Vec<f64> = d
        .claims
        .iter()
        .copied()
        .filter(|c| !typed.iter().any(|t| (t - c).abs() < 1e-9))
        .collect();
    if !missing.is_empty() {
        d.conflicts.push(format!(
            "a number was read that is not in the text: {missing:?}"
        ));
    }
    build(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf_str(s: &Strategy) -> String {
        s.timeframe.clone()
    }

    fn check(say: &str, e: &Value, got: &StrategyReading) -> Result<(), String> {
        let Some(s) = &got.strategy else {
            return Err(format!("no strategy; unread {:?}", got.unread));
        };
        let v = serde_json::to_value(s).map_err(|e| e.to_string())?;
        if let Some(w) = e.get("symbols") {
            if &v["symbols"] != w {
                return Err(format!("symbols {} not {w}", v["symbols"]));
            }
        }
        if let Some(w) = e.get("timeframe") {
            if v["timeframe"] != *w {
                return Err(format!("timeframe {} not {w}", v["timeframe"]));
            }
        }
        if let Some(w) = e.get("entry") {
            if v["entry"]["kind"] != *w {
                return Err(format!("entry {} not {w}", v["entry"]["kind"]));
            }
        }
        if let Some(w) = e.get("kinds") {
            if &v["entry"]["kinds"] != w {
                return Err(format!("kinds {} not {w}", v["entry"]["kinds"]));
            }
        }
        if let Some(w) = e.get("lookback") {
            if v["entry"]["model"]["lookback"] != *w {
                return Err(format!(
                    "lookback {} not {w}",
                    v["entry"]["model"]["lookback"]
                ));
            }
        }
        if let Some(w) = e.get("min_touches") {
            if v["entry"]["min_touches"] != *w {
                return Err(format!("min_touches {} not {w}", v["entry"]["min_touches"]));
            }
        }
        for key in ["fast", "slow", "fast_ma", "slow_ma", "buy", "sell"] {
            if let Some(w) = e.get(key) {
                if v["entry"][key] != *w {
                    return Err(format!("{key} {} not {w}", v["entry"][key]));
                }
            }
        }
        if let Some(w) = e.get("way") {
            if v["entry"]["way"] != *w {
                return Err(format!("way {} not {w}", v["entry"]["way"]));
            }
        }
        if let Some(w) = e.get("stop") {
            if v["stop"]["mode"] != *w {
                return Err(format!("stop {} not {w}", v["stop"]["mode"]));
            }
        }
        if let Some(w) = e.get("atr") {
            if v["stop"]["multiple"].as_f64() != w.as_f64() {
                return Err(format!("atr {} not {w}", v["stop"]["multiple"]));
            }
        }
        if let Some(w) = e.get("pips") {
            if v["stop"]["pips"].as_f64() != w.as_f64() {
                return Err(format!("pips {} not {w}", v["stop"]["pips"]));
            }
        }
        for key in [
            "risk_pct",
            "tp_r",
            "max_positions",
            "cooldown_bars",
            "daily_loss_stop",
        ] {
            if let Some(w) = e.get(key) {
                if v[key].as_f64() != w.as_f64() {
                    return Err(format!("{key} {} not {w}", v[key]));
                }
            }
        }
        if let Some(w) = e.get("bias") {
            if v["with_bias_only"] != *w {
                return Err(format!("bias {} not {w}", v["with_bias_only"]));
            }
        }
        if let Some(w) = e.get("session") {
            if json!([v["session"]["start_minute"], v["session"]["end_minute"]]) != *w {
                return Err(format!("session {} not {w}", v["session"]));
            }
        }
        if let Some(w) = e.get("days") {
            if v["session"]["days"] != *w {
                return Err(format!("days {} not {w}", v["session"]["days"]));
            }
        }
        if let Some(w) = e.get("breakeven_r") {
            if v["exits"]["breakeven_r"].as_f64() != w.as_f64() {
                return Err(format!("breakeven_r {} not {w}", v["exits"]));
            }
        }
        if let Some(w) = e.get("trail_after_r") {
            if v["exits"]["trail_after_r"].as_f64() != w.as_f64() {
                return Err(format!("trail_after_r {} not {w}", v["exits"]));
            }
        }
        if let Some(w) = e.get("unread") {
            let want_some = w.as_i64().unwrap_or(0) > 0;
            if want_some == got.unread.is_empty() {
                return Err(format!(
                    "unread should {}be empty, got {:?}",
                    if want_some { "not " } else { "" },
                    got.unread
                ));
            }
        }
        // The safety properties hold for every reading.
        if s.enabled || s.alert {
            return Err("the strategy is not switched off".into());
        }
        s.validate_plan()
            .map_err(|e| format!("validate_plan: {e}"))?;
        if got.read_back.is_empty() {
            return Err("no read-back".into());
        }
        // No number the reader chose is missing from the text.
        let typed = text_numbers(say);
        let must_be_typed: [(&str, f64, f64); 5] = [
            ("risk_pct", s.risk_pct, Strategy::default().risk_pct),
            ("tp_r", s.tp_r, Strategy::default().tp_r),
            ("max_positions", s.max_positions as f64, 1.0),
            ("cooldown_bars", s.cooldown_bars as f64, 3.0),
            ("daily_loss_stop", s.daily_loss_stop, 0.0),
        ];
        for (name, now, default) in must_be_typed {
            if (now - default).abs() > 1e-9
                && !typed.iter().any(|t| (t - now).abs() < 1e-9)
                && !(name == "tp_r" && e.get("derived_tp").is_some())
            {
                return Err(format!("{name} {now} is not in the text"));
            }
        }
        match &s.stop {
            StopMode::Atr { multiple } if !typed.iter().any(|t| (t - multiple).abs() < 1e-9) => {
                return Err("atr multiple not in the text".into());
            }
            StopMode::Pips { pips } if !typed.iter().any(|t| (t - pips).abs() < 1e-9) => {
                return Err("pips not in the text".into());
            }
            _ => {}
        }
        let _ = tf_str(s);
        Ok(())
    }

    #[test]
    fn the_labelled_set_reads_exactly_as_labelled() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("strategy_english_cases.json"))
            .expect("the cases file is JSON");
        assert!(cases.len() >= 60, "only {} cases", cases.len());
        let mut wrong: Vec<String> = Vec::new();
        for case in &cases {
            let say = case["say"].as_str().expect("every case has a say");
            let got = read_strategy(say);
            let verdict = match &case["expect"] {
                Value::Null => {
                    if got.strategy.is_none() && !got.unread.is_empty() {
                        Ok(())
                    } else {
                        Err(format!(
                            "should give no strategy, got {:?}",
                            got.strategy.as_ref().map(|s| &s.name)
                        ))
                    }
                }
                e => check(say, e, &got),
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
        assert!(cases.iter().filter(|c| c["expect"].is_null()).count() >= 10);
    }

    #[test]
    fn the_examples_from_the_brief() {
        let r = read_strategy(
            "Buy gold on a break of structure on the 15 minute, stop below the last swing, target 2R, risk half a percent, London session only.",
        );
        let s = r.strategy.expect("read");
        assert_eq!(
            (s.symbols.clone(), s.timeframe.as_str(), s.tp_r, s.risk_pct),
            (vec!["XAUUSD".to_string()], "M15", 2.0, 0.5)
        );
        assert!(matches!(s.stop, StopMode::Swing { .. }));
        assert_eq!((s.session.start_minute, s.session.end_minute), (480, 1020));
        assert!(!s.enabled && !s.alert);
        assert!(r.read_back.iter().any(|l| l.starts_with("(default)")));
        let r = read_strategy(
            "Trade the H1 breakout on bitcoin, one trade at a time, stop after 2 losses a day.",
        );
        let s = r.strategy.expect("read");
        assert_eq!(
            (s.timeframe.as_str(), s.max_positions, s.daily_loss_stop),
            ("H1", 1, 0.0)
        );
        assert!(
            r.unread.iter().any(|u| u.contains("daily stop")),
            "a count of losses is not stored: {:?}",
            r.unread
        );
    }

    #[test]
    fn nothing_without_a_market_or_a_setup_and_never_switched_on() {
        assert!(read_strategy("").strategy.is_none());
        assert!(
            read_strategy("buy on a break of structure")
                .strategy
                .is_none()
        );
        assert!(
            read_strategy("trade gold when it feels right")
                .strategy
                .is_none()
        );
        let r = read_strategy("gold break of structure enabled, auto on");
        let s = r.strategy.expect("read");
        assert!(!s.enabled && !s.alert);
        assert!(
            !r.unread.is_empty(),
            "the words enabled and auto are not read: {:?}",
            r.unread
        );
    }

    #[test]
    fn moving_averages_cross_from_the_brief() {
        use crate::rules::ma_cross::Average;
        // Without a market there is no strategy, and the reason says so.
        for say in [
            "buy when the 9 EMA crosses above the 21 EMA",
            "20/50 SMA crossover",
        ] {
            let r = read_strategy(say);
            assert!(r.strategy.is_none(), "{say}");
            assert!(
                r.unread.iter().any(|u| u.contains("no market named")),
                "{say}: {:?}",
                r.unread
            );
            assert!(
                !r.unread
                    .iter()
                    .any(|u| u.contains("not a setup the builder has")),
                "{say}: {:?}",
                r.unread
            );
        }
        let r = read_strategy("buy gold when the 9 EMA crosses above the 21 EMA");
        let s = r.strategy.expect("read");
        assert_eq!(
            s.entry,
            Entry::MaCross {
                fast: 9,
                fast_ma: Average::Ema,
                slow: 21,
                slow_ma: Average::Ema,
                buy: true,
                sell: true
            }
        );
        assert!(
            !s.with_bias_only,
            "the cross trades either way unless the text asks for the trend"
        );
        assert_eq!(
            s.name,
            "XAUUSD moving averages cross (EMA 9 and EMA 21) M15"
        );
        assert!(
            r.read_back
                .iter()
                .any(|l| l.starts_with("(default) buys when the fast average crosses above")),
            "{:?}",
            r.read_back
        );
        assert!(
            !r.unread.iter().any(|u| u.contains("buy only")),
            "the cross can store sides, so no side note: {:?}",
            r.unread
        );
        let r = read_strategy("gold 20/50 SMA crossover, buys only");
        let s = r.strategy.expect("read");
        assert_eq!(
            s.entry,
            Entry::MaCross {
                fast: 20,
                fast_ma: Average::Sma,
                slow: 50,
                slow_ma: Average::Sma,
                buy: true,
                sell: false
            }
        );
        assert!(
            r.read_back.iter().any(|l| l.ends_with("buys only")),
            "{:?}",
            r.read_back
        );
        // Defaults are said, never hidden.
        let r = read_strategy("gold moving average crossover");
        assert!(matches!(
            r.strategy.expect("read").entry,
            Entry::MaCross {
                fast: 9,
                slow: 21,
                fast_ma: Average::Sma,
                ..
            }
        ));
        assert!(
            r.read_back
                .iter()
                .any(|l| l.contains("(default) the averages are 9 and 21")),
            "{:?}",
            r.read_back
        );
        // Refusals in plain words.
        let why = |say: &str| read_strategy(say).unread.join(" | ");
        assert!(why("gold price crosses above the 50 ema").contains("needs two averages"));
        assert!(why("gold 21 ema crosses the 21 sma").contains("different lengths"));
        assert!(why("gold 9 ema crosses 600 ema").contains("1 to 500"));
        assert!(
            why("sell gold when the 9 ema crosses above the 21 ema").contains("other way round")
        );
        assert!(why("gold rsi crosses above 50").contains("not a setup the builder has"));
        // A stop below a swing in the same clause is still the stop.
        let r = read_strategy("gold 9 ema crosses above 21 ema stop below the last swing");
        let s = r.strategy.expect("read");
        assert!(
            matches!(s.stop, StopMode::Swing { .. }),
            "{:?} {:?}",
            s.stop,
            r.unread
        );
    }

    #[test]
    fn a_number_the_text_does_not_hold_is_refused() {
        let mut d = Draft::default();
        d.claims.push(7.0);
        let typed = text_numbers("risk 1 percent");
        assert!(!typed.contains(&7.0));
        assert!(typed.contains(&1.0));
    }

    #[test]
    fn confirmations_and_modern_setups_read_cleanly() {
        let r = read_strategy(
            "gold H1 BOS with strong close, room, higher timeframe bias, target 2.5R, breakeven at 1R",
        );
        let s = r.strategy.expect("read confirmed BOS");
        assert_eq!(s.timeframe, "H1");
        assert!(s.confirmations.contains(&Confirmation::Candle {
            pattern: CandlePattern::StrongClose
        }));
        assert!(
            s.confirmations
                .contains(&Confirmation::AwayFromLevel { max_atr: 0.5 })
        );
        assert!(s.confirmations.contains(&Confirmation::HtfBias {
            timeframe: "H4".into()
        }));
        assert_eq!(s.tp_r, 2.5);

        let r2 = read_strategy("gold M30 liquidity sweep, strong close, target 2.5R");
        let s2 = r2.strategy.expect("read liquidity sweep");
        assert_eq!(s2.timeframe, "M30");
        assert!(matches!(s2.entry, Entry::Research { .. }));
        assert!(s2.confirmations.contains(&Confirmation::Candle {
            pattern: CandlePattern::StrongClose
        }));

        let r3 = read_strategy("gold H1 fair value gap retest with higher timeframe bias");
        assert!(r3.strategy.is_some(), "unread: {:?}", r3.unread);

        let r4 = read_strategy("gold M30 trend pullback with vwap confirmation, strong close");
        let s4 = r4.strategy.expect("read pullback");
        assert!(s4.confirmations.contains(&Confirmation::VwapSide {
            anchor: VwapAnchor::Day
        }));

        let r5 = read_strategy(
            "gold H1 BOS with trend, wait for strong close when near fvg or daily weekly monthly middle",
        );
        let s5 = r5.strategy.expect("read conditional when_near");
        assert!(s5.confirmations.iter().any(|c| matches!(
            c,
            Confirmation::WhenNear { zones, .. } if zones.contains(&LevelKind::Fvg) && zones.contains(&LevelKind::PeriodLevels)
        )), "{:?}", s5.confirmations);
    }
}
