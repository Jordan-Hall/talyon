//! Simple TradingView Pine (v4 and v5) strategies read into a [`Strategy`] by pattern.
//!
//! Pine is never run. The importer reads the file line by line against a short
//! list of patterns (inputs and numbers, `sma`/`ema`, `highest`/`lowest`, `rsi`,
//! `atr`, crossovers, comparisons, `strategy.entry`, `strategy.exit`) and maps
//! only what a [`Strategy`] can express exactly:
//!
//! * a close above the highest high (below the lowest low) of the last N bars,
//!   `[1]`-shifted, on both sides, becomes the hourly breakout entry;
//! * `crossover`/`crossunder` of two `sma`/`ema` of the close (directly or
//!   through variables) becomes the moving averages cross: buys when the
//!   shorter average crosses above the longer, sells when it crosses below,
//!   on one side or both, on the timeframe the file's comment names (1 hour
//!   when it names none);
//! * an RSI test that is the mirror on the two sides becomes the RSI check;
//! * a stop and a target at the entry price plus or minus a multiple of the 14-bar
//!   ATR become the ATR stop and the target in R.
//!
//! Everything else is reported in `not_convertible` with the line and the reason,
//! and then no strategy is produced: a crossover of anything but two averages of
//! the close, percent or fixed-distance stops, loops, arrays, `security()`,
//! custom functions, pyramiding, a script with no exit, a one-sided breakout.
//! The strategy that does come back is switched off, has no market (the app asks
//! for it before the replay) and passes `Strategy::validate_plan`.
use crate::rules::confirm::Confirmation;
use crate::rules::h1_breakout::{H4Filter, Model};
use crate::rules::ma_cross::Average;
use crate::rules::strategy::{Entry, StopMode, Strategy};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PineImport {
    /// The strategy, switched off; `None` whenever anything could not be converted.
    pub strategy: Option<Strategy>,
    /// What the import did and what it left out on purpose.
    pub notes: Vec<String>,
    /// Lines (and whole-file reasons) that could not be converted, with why.
    pub not_convertible: Vec<String>,
}

/// A moving average of the close: (exponential, length).
type Ma = (bool, u32);

#[derive(Debug, Clone, PartialEq)]
enum Atom {
    /// `crossover(a, b)` (`up`) or `crossunder(a, b)`.
    Cross {
        line: usize,
        text: String,
        up: bool,
        a: Ma,
        b: Ma,
    },
    BreakUp(u32),
    BreakDown(u32),
    Rsi {
        period: u32,
        above: bool,
        level: f64,
    },
}

struct Stmt {
    line: usize,
    indent: usize,
    text: String,
}
struct PEntry {
    line: usize,
    id: String,
    long: bool,
    atoms: Vec<Atom>,
}
struct PExit {
    line: usize,
    from: String,
    stop: Option<String>,
    limit: Option<String>,
}

fn reason(line: usize, text: &str, why: &str) -> String {
    format!("line {line}: {} ({why})", text.trim())
}

// ---------------------------------------------------------------------------
// Text helpers.
// ---------------------------------------------------------------------------

/// "ta.sma(" is "sma(": v5 names without the namespace, only where "ta." starts a name.
fn strip_ta(s: &str) -> String {
    let mut out = String::new();
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == 't'
            && b.get(i + 1) == Some(&'a')
            && b.get(i + 2) == Some(&'.')
            && (i == 0 || !(b[i - 1].is_alphanumeric() || b[i - 1] == '_' || b[i - 1] == '.'))
        {
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn split_args(inner: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (mut depth, mut cur, mut in_str): (i32, String, Option<char>) = (0, String::new(), None);
    for c in inner.chars() {
        if let Some(q) = in_str {
            cur.push(c);
            if c == q {
                in_str = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                in_str = Some(c);
                cur.push(c);
            }
            '(' | '[' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// "name(args)rest": the name, the top-level arguments and whatever follows the closing bracket.
fn split_call(expr: &str) -> Option<(String, Vec<String>, String)> {
    let e = expr.trim();
    let open = e.find('(')?;
    let name = e[..open].trim();
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    {
        return None;
    }
    let (mut depth, mut in_str, mut close): (i32, Option<char>, Option<usize>) = (0, None, None);
    for (i, c) in e.char_indices() {
        if i < open {
            continue;
        }
        if let Some(q) = in_str {
            if c == q {
                in_str = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => in_str = Some(c),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    Some((
        name.to_string(),
        split_args(&e[open + 1..close]),
        e[close + 1..].trim().to_string(),
    ))
}

/// "name = value" at the top level (not "==", ">=", "<=", "!=", ":=", "=>").
fn assign_split(text: &str) -> Option<(String, String)> {
    let b: Vec<char> = text.chars().collect();
    let (mut depth, mut in_str): (i32, Option<char>) = (0, None);
    for i in 0..b.len() {
        let c = b[i];
        if let Some(q) = in_str {
            if c == q {
                in_str = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => in_str = Some(c),
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { ' ' };
                let next = b.get(i + 1).copied().unwrap_or(' ');
                if !matches!(prev, '<' | '>' | '=' | '!' | ':') && next != '=' && next != '>' {
                    let lhs: String = b[..i].iter().collect();
                    let rhs: String = b[i + 1..].iter().collect();
                    return Some((lhs.trim().to_string(), rhs.trim().to_string()));
                }
            }
            _ => {}
        }
    }
    None
}

/// The text without one pair of brackets that wraps all of it.
fn strip_outer(s: &str) -> String {
    let mut t = s.trim().to_string();
    loop {
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0;
        let mut wraps = true;
        for (i, c) in t.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i != t.len() - 1 {
                        wraps = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if !wraps {
            return t;
        }
        t = t[1..t.len() - 1].trim().to_string();
    }
}

fn split_and(e: &str) -> Vec<String> {
    let e = e.replace("&&", " and ");
    let mut out: Vec<String> = Vec::new();
    let (mut depth, mut cur) = (0i32, String::new());
    let mut i = 0;
    while i < e.len() {
        let rest = &e[i..];
        if depth == 0 && rest.starts_with(" and ") {
            out.push(cur.trim().to_string());
            cur.clear();
            i += 5;
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        cur.push(c);
        i += c.len_utf8();
    }
    out.push(cur.trim().to_string());
    out
}

/// The first ">", ">=", "<" or "<=" outside brackets: left side, operator, right side.
fn split_cmp(p: &str) -> Option<(String, String, String)> {
    let mut depth = 0i32;
    for (i, c) in p.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '>' | '<' if depth == 0 => {
                let op = if p[i + 1..].starts_with('=') {
                    format!("{c}=")
                } else {
                    c.to_string()
                };
                return Some((
                    p[..i].trim().to_string(),
                    op.clone(),
                    p[i + op.len()..].trim().to_string(),
                ));
            }
            _ => {}
        }
    }
    None
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches(|c| c == '"' || c == '\'').to_string()
}

fn tf_hint(comment: &str) -> Option<&'static str> {
    let lower = comment.to_lowercase();
    let at = lower.find("timeframe")?;
    let rest =
        lower[at + 9..].trim_start_matches(|c: char| c == ':' || c == '=' || c.is_whitespace());
    let mut it = rest
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|w| !w.is_empty());
    let first = it.next()?.trim_end_matches('.');
    let second = it.next().unwrap_or("");
    let key: String = if second.starts_with("hour") {
        format!("{first}h")
    } else if second.starts_with("min") {
        format!("{first}m")
    } else {
        first.to_string()
    };
    Some(match key.as_str() {
        "h1" | "1h" | "60" | "60m" | "hourly" => "H1",
        "m15" | "15m" | "15" => "M15",
        "m5" | "5m" | "5" => "M5",
        "m30" | "30m" | "30" => "M30",
        "m1" | "1m" | "1" => "M1",
        "h4" | "4h" | "240" | "240m" => "H4",
        "d1" | "1d" | "d" | "daily" | "1440" => "D1",
        _ => return None,
    })
}

fn continues(t: &str) -> bool {
    [" and", " or", "&&", "||", ",", "+", "*", "/"]
        .iter()
        .any(|o| t.ends_with(o))
}

/// The file as statements: comments gone, bracketed and trailing-operator lines joined.
fn statements(source: &str, version: &mut Option<u32>, hints: &mut Vec<&'static str>) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    let mut cur: Option<(Stmt, i32)> = None;
    for (idx, raw) in source.lines().enumerate() {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("//@version") {
            *version = rest.trim_start_matches('=').trim().parse().ok();
            continue;
        }
        let (code, comment) = match raw.find("//") {
            Some(i) => (&raw[..i], Some(&raw[i + 2..])),
            None => (raw, None),
        };
        if let Some(cm) = comment {
            if let Some(tf) = tf_hint(cm) {
                if !hints.contains(&tf) {
                    hints.push(tf);
                }
            }
        }
        let code_t = code.trim();
        if code_t.is_empty() {
            continue;
        }
        let opened = code_t.chars().filter(|c| *c == '(').count() as i32;
        let closed = code_t.chars().filter(|c| *c == ')').count() as i32;
        match cur.take() {
            Some((mut st, depth)) => {
                st.text.push(' ');
                st.text.push_str(code_t);
                let d = depth + opened - closed;
                if d > 0 || continues(code_t) {
                    cur = Some((st, d.max(0)));
                } else {
                    out.push(st);
                }
            }
            None => {
                let indent: usize = raw
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .map(|c| if c == '\t' { 4 } else { 1 })
                    .sum();
                let st = Stmt {
                    line: idx + 1,
                    indent,
                    text: code_t.to_string(),
                };
                let d = opened - closed;
                if d > 0 || continues(code_t) {
                    cur = Some((st, d.max(0)));
                } else {
                    out.push(st);
                }
            }
        }
    }
    if let Some((st, _)) = cur {
        out.push(st);
    }
    out
}

/// The text with the insides of string literals removed, so a title never looks like code.
fn without_strings(s: &str) -> String {
    let mut out = String::new();
    let mut in_str: Option<char> = None;
    for c in s.chars() {
        match in_str {
            Some(q) => {
                if c == q {
                    in_str = None;
                    out.push(c);
                }
            }
            None => {
                if c == '"' || c == '\'' {
                    in_str = Some(c);
                }
                out.push(c);
            }
        }
    }
    out
}

/// Constructs that are never read, with the plain reason.
fn forbidden(text: &str) -> Option<&'static str> {
    let words: Vec<&str> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
        .filter(|w| !w.is_empty())
        .collect();
    let has = |w: &str| words.iter().any(|x| *x == w);
    let starts = |p: &str| words.iter().any(|x| x.starts_with(p));
    if has("for") || has("while") {
        return Some("loops are not read");
    }
    if text.contains("=>") {
        return Some("custom functions and switch cases are not read");
    }
    if has("var") || has("varip") || text.contains(":=") {
        return Some("values kept from bar to bar (var, :=) are not read");
    }
    if starts("array.") || starts("matrix.") || starts("map.") {
        return Some("arrays, matrices and maps are not read");
    }
    if starts("request.") || has("security") || has("security_lower_tf") {
        return Some("data from another symbol or timeframe (security) is not read");
    }
    if has("import") || has("export") || has("type") || has("method") {
        return Some("libraries, types and methods are not read");
    }
    if has("strategy.position_size")
        || has("strategy.opentrades")
        || has("strategy.closedtrades")
        || has("strategy.netprofit")
        || has("strategy.equity")
        || has("strategy.wintrades")
        || has("strategy.losstrades")
    {
        return Some("decisions that depend on the open position or on results are not read");
    }
    if has("strategy.order")
        || has("strategy.close")
        || has("strategy.close_all")
        || has("strategy.cancel")
        || has("strategy.cancel_all")
    {
        return Some(
            "closing or ordering by hand (strategy.close, strategy.order) is not read: exits here are a stop and a target",
        );
    }
    if starts("strategy.risk.") {
        return Some("strategy.risk rules are not read: risk is set per strategy here");
    }
    None
}

// ---------------------------------------------------------------------------
// The reader.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Importer {
    nums: HashMap<String, f64>,
    mas: HashMap<String, (bool, u32)>,
    chans: HashMap<String, (bool, u32, bool)>,
    rsis: HashMap<String, u32>,
    atrs: HashMap<String, u32>,
    conds: HashMap<String, Vec<Atom>>,
    entries: Vec<PEntry>,
    exits: Vec<PExit>,
    bad: Vec<String>,
    notes: Vec<String>,
}

impl Importer {
    fn num_of(&self, s: &str) -> Option<f64> {
        let t = s.trim();
        t.parse::<f64>().ok().or_else(|| self.nums.get(t).copied())
    }
    fn int_of(&self, s: &str, lo: f64, hi: f64) -> Option<u32> {
        self.num_of(s)
            .filter(|v| v.fract() == 0.0 && *v >= lo && *v <= hi)
            .map(|v| v as u32)
    }
    fn ma_of(&self, s: &str) -> Option<(bool, u32)> {
        let t = s.trim();
        if let Some(m) = self.mas.get(t) {
            return Some(*m);
        }
        let (name, args, rest) = split_call(t)?;
        if !rest.is_empty()
            || args.len() != 2
            || args[0] != "close"
            || !matches!(name.as_str(), "sma" | "ema")
        {
            return None;
        }
        Some((name == "ema", self.int_of(&args[1], 1.0, 500.0)?))
    }
    fn rsi_of(&self, s: &str) -> Option<u32> {
        let t = s.trim();
        if let Some(p) = self.rsis.get(t) {
            return Some(*p);
        }
        let (name, args, rest) = split_call(t)?;
        if !rest.is_empty() || name != "rsi" || args.len() != 2 || args[0] != "close" {
            return None;
        }
        self.int_of(&args[1], 2.0, 200.0)
    }
    fn atr_of(&self, s: &str) -> Option<u32> {
        let t = s.trim();
        if let Some(p) = self.atrs.get(t) {
            return Some(*p);
        }
        let (name, args, rest) = split_call(t)?;
        if !rest.is_empty() || name != "atr" || args.len() != 1 {
            return None;
        }
        self.int_of(&args[0], 1.0, 200.0)
    }
    /// highest(high, n) or lowest(low, n): direction (true = highest) and length.
    fn channel_call(&self, name: &str, args: &[String]) -> Option<(bool, u32)> {
        let up = match name {
            "highest" => true,
            "lowest" => false,
            _ => return None,
        };
        let want = if up { "high" } else { "low" };
        let (src, n) = match args.len() {
            2 => (args[0].as_str(), args[1].as_str()),
            1 => (want, args[0].as_str()),
            _ => return None,
        };
        if src != want {
            return None;
        }
        Some((up, self.int_of(n, 2.0, 200.0)?))
    }
    fn chan_of(&self, s: &str) -> Option<(bool, u32, bool)> {
        let s = s.trim();
        let (base, shift) = match s.strip_suffix("[1]") {
            Some(b) => (b.trim(), true),
            None => (s, false),
        };
        if let Some(&(up, n, sh)) = self.chans.get(base) {
            return Some((up, n, sh || shift));
        }
        let (name, args, rest) = split_call(base)?;
        if !rest.is_empty() {
            return None;
        }
        self.channel_call(&name, &args)
            .map(|(up, n)| (up, n, shift))
    }

    fn atom(&self, p: &str, line: usize) -> Result<Vec<Atom>, String> {
        let p = strip_outer(p);
        if let Some(c) = self.conds.get(p.as_str()) {
            return Ok(c.clone());
        }
        if let Some((name, args, rest)) = split_call(&p) {
            if rest.is_empty() && (name == "crossover" || name == "crossunder") && args.len() == 2 {
                return match (self.ma_of(&args[0]), self.ma_of(&args[1])) {
                    (Some(a), Some(b)) => Ok(vec![Atom::Cross {
                        line,
                        text: p.clone(),
                        up: name == "crossover",
                        a,
                        b,
                    }]),
                    _ => Err(
                        "a crossover of something other than two moving averages of the close"
                            .into(),
                    ),
                };
            }
        }
        let (l, op, r) =
            split_cmp(&p).ok_or_else(|| format!("`{p}` is not a condition this importer reads"))?;
        let gt = op.starts_with('>');
        if l == "close" {
            if let Some((up, n, shifted)) = self.chan_of(&r) {
                if !shifted {
                    return Err("the channel includes the signal bar itself, so a close can never break it; the usual form ends in [1]".into());
                }
                return match (up, gt) {
                    (true, true) => Ok(vec![Atom::BreakUp(n)]),
                    (false, false) => Ok(vec![Atom::BreakDown(n)]),
                    _ => {
                        Err("a close below a highest, or above a lowest, is not a breakout".into())
                    }
                };
            }
        }
        if let Some(period) = self.rsi_of(&l) {
            if let Some(level) = self.num_of(&r) {
                return Ok(vec![Atom::Rsi {
                    period,
                    above: gt,
                    level,
                }]);
            }
        }
        Err(format!(
            "the comparison `{p}` is not one this importer reads"
        ))
    }

    fn atoms(&self, expr: &str, line: usize) -> Result<Vec<Atom>, String> {
        let mut out = Vec::new();
        for part in split_and(&strip_outer(expr)) {
            out.extend(self.atom(&part, line)?);
        }
        Ok(out)
    }

    fn assign(&mut self, name: &str, expr: &str, line: usize, text: &str) {
        let e = strip_outer(expr);
        if let Some(v) = self.num_of(&e) {
            self.nums.insert(name.to_string(), v);
            return;
        }
        if let Some((fname, args, rest)) = split_call(&e) {
            let mut why: Option<&str> = None;
            match fname.as_str() {
                "input" | "input.int" | "input.float" => {
                    let mut val: Option<f64> = None;
                    for (i, a) in args.iter().enumerate() {
                        match assign_split(a) {
                            Some((k, v)) => {
                                if k == "defval" {
                                    val = self.num_of(&v);
                                }
                            }
                            None => {
                                if i == 0 {
                                    val = self.num_of(a);
                                }
                            }
                        }
                    }
                    match val {
                        Some(v) => {
                            self.nums.insert(name.to_string(), v);
                        }
                        None => why = Some("an input that is not a plain number"),
                    }
                }
                "sma" | "ema" => match self.ma_of(&e) {
                    Some(m) => {
                        self.mas.insert(name.to_string(), m);
                    }
                    None => {
                        why = Some(
                            "a moving average of something other than the close, or with a length that is not a plain number",
                        )
                    }
                },
                "highest" | "lowest" => match (self.channel_call(&fname, &args), rest.as_str()) {
                    (Some((up, n)), "") => {
                        self.chans.insert(name.to_string(), (up, n, false));
                    }
                    (Some((up, n)), "[1]") => {
                        self.chans.insert(name.to_string(), (up, n, true));
                    }
                    _ => {
                        why = Some(
                            "highest needs the highs and lowest the lows, with a plain length from 2 to 200",
                        )
                    }
                },
                "rsi" => match self.rsi_of(&e) {
                    Some(p) => {
                        self.rsis.insert(name.to_string(), p);
                    }
                    None => {
                        why = Some(
                            "an RSI of something other than the close, or with a length that is not a plain number",
                        )
                    }
                },
                "atr" => match self.atr_of(&e) {
                    Some(p) => {
                        self.atrs.insert(name.to_string(), p);
                    }
                    None => why = Some("an ATR with a length that is not a plain number"),
                },
                // A crossover, maybe with more tests after it ("crossover(f, s) and r > 50").
                "crossover" | "crossunder" => match self.atoms(&e, line) {
                    Ok(a) => {
                        self.conds.insert(name.to_string(), a);
                    }
                    Err(w) => {
                        self.bad.push(reason(line, text, &w));
                    }
                },
                _ => why = Some("not a pattern this importer reads"),
            }
            if let Some(w) = why {
                self.bad.push(reason(line, text, w));
            }
            return;
        }
        match self.atoms(&e, line) {
            Ok(a) => {
                self.conds.insert(name.to_string(), a);
            }
            Err(w) => self.bad.push(reason(line, text, &w)),
        }
    }

    fn entry(&mut self, st: &Stmt, text: &str, cond: &Option<(usize, Option<Vec<Atom>>)>) {
        let Some((_, args, _)) = split_call(text) else {
            self.bad.push(reason(
                st.line,
                &st.text,
                "an entry call that cannot be read",
            ));
            return;
        };
        let (mut long, mut id, mut atoms, mut have) = (None, String::new(), Vec::new(), false);
        for (i, a) in args.iter().enumerate() {
            if let Some((k, v)) = assign_split(a) {
                match k.as_str() {
                    "when" => match self.atoms(&v, st.line) {
                        Ok(x) => {
                            atoms.extend(x);
                            have = true;
                        }
                        Err(w) => {
                            self.bad.push(reason(st.line, &st.text, &w));
                            return;
                        }
                    },
                    "qty" | "comment" | "alert_message" | "oca_name" | "oca_type" => {}
                    "limit" | "stop" => {
                        self.bad.push(reason(st.line, &st.text, "entries at a limit or stop price are not read: entries here are at the close of the signal bar"));
                        return;
                    }
                    _ => {
                        self.bad.push(reason(
                            st.line,
                            &st.text,
                            "an entry option this importer does not read",
                        ));
                        return;
                    }
                }
            } else if i == 0 {
                id = unquote(a);
            } else if i == 1 {
                long = match a.as_str() {
                    "strategy.long" | "true" => Some(true),
                    "strategy.short" | "false" => Some(false),
                    _ => None,
                };
            }
        }
        let Some(long) = long else {
            self.bad.push(reason(
                st.line,
                &st.text,
                "the direction is not strategy.long or strategy.short",
            ));
            return;
        };
        match cond {
            Some((ind, Some(a))) if st.indent > *ind => {
                atoms.extend(a.iter().cloned());
                have = true;
            }
            Some((ind, None)) if st.indent > *ind => return,
            _ => {}
        }
        if !have {
            self.bad.push(reason(
                st.line,
                &st.text,
                "an entry with no condition would enter on every bar",
            ));
            return;
        }
        self.entries.push(PEntry {
            line: st.line,
            id,
            long,
            atoms,
        });
    }

    fn exit(&mut self, st: &Stmt, text: &str) {
        let Some((_, args, _)) = split_call(text) else {
            self.bad.push(reason(
                st.line,
                &st.text,
                "an exit call that cannot be read",
            ));
            return;
        };
        let (mut from, mut stop, mut limit) = (String::new(), None, None);
        for (i, a) in args.iter().enumerate() {
            if let Some((k, v)) = assign_split(a) {
                match k.as_str() {
                    "stop" => stop = Some(v),
                    "limit" => limit = Some(v),
                    "from_entry" => from = unquote(&v),
                    "loss" | "profit" => {
                        self.bad.push(reason(st.line, &st.text, "loss and profit are in ticks, the smallest price step of the chart's own market, and the pips here depend on the market chosen in the app, so the number cannot be carried over without a guess"));
                        return;
                    }
                    "trail_points" | "trail_offset" | "trail_price" => {
                        self.bad
                            .push(reason(st.line, &st.text, "trailing by points is not read"));
                        return;
                    }
                    "qty" | "comment" | "oca_name" | "alert_message" => {}
                    "qty_percent" => {
                        self.bad
                            .push(reason(st.line, &st.text, "partial exits are not read"));
                        return;
                    }
                    _ => {
                        self.bad.push(reason(
                            st.line,
                            &st.text,
                            "an exit option this importer does not read",
                        ));
                        return;
                    }
                }
            } else if i == 1 {
                from = unquote(a);
            }
        }
        if from.is_empty() {
            self.bad.push(reason(
                st.line,
                &st.text,
                "an exit that does not name its entry",
            ));
            return;
        }
        self.exits.push(PExit {
            line: st.line,
            from,
            stop,
            limit,
        });
    }

    /// (ATR length, multiple) of "strategy.position_avg_price - atr * 1.5" and its mirrors.
    fn atr_mult(&self, expr: &str, long: bool, is_stop: bool) -> Result<(u32, f64), String> {
        const BASE: &str = "strategy.position_avg_price";
        let e: String = strip_ta(expr)
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let Some(rest) = e.strip_prefix(BASE) else {
            return Err(if e.parse::<f64>().is_ok() {
                "a fixed price level is not a stop or target here: they are an ATR multiple, pips or structure".into()
            } else {
                "a stop or target that is not the entry price plus or minus a multiple of the ATR"
                    .into()
            });
        };
        let (plus, body) = match rest.chars().next() {
            Some('-') => (false, &rest[1..]),
            Some('+') => (true, &rest[1..]),
            Some('*') => return Err("a percent of the entry price is not a stop type here (an ATR multiple, pips or structure)".into()),
            _ => return Err("a stop or target that is not the entry price plus or minus a multiple of the ATR".into()),
        };
        let want_minus = long == is_stop;
        if plus == want_minus {
            return Err("the stop or target is on the wrong side of the entry".into());
        }
        let (mut period, mut mult): (Option<u32>, Option<f64>) = (None, None);
        for piece in body.split('*') {
            let piece = strip_outer(piece);
            if let Some(p) = self.atr_of(&piece) {
                if period.replace(p).is_some() {
                    return Err("two ATRs multiplied together".into());
                }
            } else if let Some(v) = self.num_of(&piece) {
                if mult.replace(v).is_some() {
                    return Err("two multipliers".into());
                }
            } else {
                return Err(format!("`{piece}` is neither an ATR nor a number"));
            }
        }
        match (period, mult) {
            (Some(p), m) => Ok((p, m.unwrap_or(1.0))),
            (None, Some(_)) => Err("a fixed distance in price units is not a stop or target here: the pips here depend on the market chosen in the app, so the number cannot be carried over without a guess".into()),
            _ => Err("a stop or target that is not the entry price plus or minus a multiple of the ATR".into()),
        }
    }
}

/// `source` read by pattern. Nothing is run and nothing is saved.
pub fn import_pine(source: &str) -> PineImport {
    let mut version: Option<u32> = None;
    let mut hints: Vec<&'static str> = Vec::new();
    let stmts = statements(source, &mut version, &mut hints);
    let mut im = Importer::default();
    let mut saw_header = false;
    let mut drawn = false;
    let mut cur_if: Option<(usize, Option<Vec<Atom>>)> = None;
    match version {
        Some(4) | Some(5) => {}
        Some(v) => im.bad.push(format!(
            "Pine version {v} is not read (versions 4 and 5 are)"
        )),
        None => im
            .notes
            .push("no //@version line: read as version 5".into()),
    }
    for st in &stmts {
        if let Some((ind, _)) = &cur_if {
            if st.indent <= *ind {
                cur_if = None;
            }
        }
        let text = strip_ta(&st.text);
        if let Some(why) = forbidden(&without_strings(&text)) {
            im.bad.push(reason(st.line, &st.text, why));
            continue;
        }
        if text.starts_with("strategy(") {
            saw_header = true;
            let lower = text.replace(' ', "");
            if let Some(i) = lower.find("pyramiding=") {
                let n: String = lower[i + 11..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if n.parse::<u32>().map_or(true, |v| v > 1) {
                    im.bad.push(reason(st.line, &st.text, "pyramiding (adding to an open trade) is not read: a strategy here holds one trade at a time"));
                }
            }
            if lower.contains("calc_on_every_tick=true") {
                im.bad.push(reason(st.line, &st.text, "calc_on_every_tick decides inside the bar; this strategy decides on closed bars"));
            }
            if lower.contains("default_qty")
                || lower.contains("initial_capital")
                || lower.contains("commission")
                || lower.contains("slippage")
            {
                im.notes.push("order size, starting capital, commission and slippage in the file are not carried over: size comes from risk % and the replay shows the costs".into());
            }
            continue;
        }
        if text.starts_with("indicator(")
            || text.starts_with("study(")
            || text.starts_with("library(")
        {
            im.bad.push(reason(
                st.line,
                &st.text,
                "this is an indicator or a library, not a strategy",
            ));
            continue;
        }
        if [
            "plot(",
            "plotshape(",
            "plotchar(",
            "plotarrow(",
            "plotcandle(",
            "bgcolor(",
            "barcolor(",
            "hline(",
            "fill(",
            "alertcondition(",
            "label.",
            "line.",
            "box.",
            "table.",
        ]
        .iter()
        .any(|p| text.starts_with(p))
        {
            drawn = true;
            continue;
        }
        if let Some(rest) = text.strip_prefix("if ") {
            cur_if = match im.atoms(rest, st.line) {
                Ok(a) => Some((st.indent, Some(a))),
                Err(w) => {
                    im.bad.push(reason(st.line, &st.text, &w));
                    Some((st.indent, None))
                }
            };
            continue;
        }
        if text.starts_with("strategy.entry(") {
            im.entry(st, &text, &cur_if);
            continue;
        }
        if text.starts_with("strategy.exit(") {
            im.exit(st, &text);
            continue;
        }
        if let Some((lhs, rhs)) = assign_split(&text) {
            match lhs.split_whitespace().last() {
                Some(name) if name.chars().all(|c| c.is_alphanumeric() || c == '_') => {
                    im.assign(name, &rhs, st.line, &st.text)
                }
                _ => im.bad.push(reason(
                    st.line,
                    &st.text,
                    "an assignment this importer does not read",
                )),
            }
            continue;
        }
        im.bad.push(reason(
            st.line,
            &st.text,
            "not a pattern this importer reads",
        ));
    }
    if drawn {
        im.notes.push(
            "plots, labels and alerts in the file only draw on a chart and were left out".into(),
        );
    }
    if !saw_header && im.bad.is_empty() {
        im.bad
            .push("no strategy(...) line: this is not a Pine strategy".into());
    }
    finish(im, &hints)
}

fn finish(mut im: Importer, hints: &[&'static str]) -> PineImport {
    let mut out = PineImport {
        notes: std::mem::take(&mut im.notes),
        ..PineImport::default()
    };
    if im.entries.is_empty() && im.bad.is_empty() {
        im.bad
            .push("no strategy.entry with a condition was found".into());
    }
    if !im.bad.is_empty() {
        out.not_convertible = std::mem::take(&mut im.bad);
        return out;
    }
    if im
        .entries
        .iter()
        .any(|e| e.atoms.iter().any(|a| matches!(a, Atom::Cross { .. })))
    {
        return finish_cross(im, hints, out);
    }

    let mut bad: Vec<String> = Vec::new();
    let longs: Vec<&PEntry> = im.entries.iter().filter(|e| e.long).collect();
    let shorts: Vec<&PEntry> = im.entries.iter().filter(|e| !e.long).collect();
    if longs.is_empty() || shorts.is_empty() {
        bad.push(format!("only {} entries were found: a strategy here trades both ways, so a one-sided script would trade differently", if longs.is_empty() { "short" } else { "long" }));
    }
    if !bad.is_empty() {
        out.not_convertible = bad;
        return out;
    }
    for side in [&longs, &shorts] {
        if side.iter().any(|e| e.atoms != side[0].atoms) {
            bad.push("two entries on the same side have different conditions".into());
        }
    }
    if !bad.is_empty() {
        out.not_convertible = bad;
        return out;
    }
    let (la, sa) = (&longs[0].atoms, &shorts[0].atoms);
    let up = la.iter().find_map(|a| {
        if let Atom::BreakUp(n) = a {
            Some(*n)
        } else {
            None
        }
    });
    let down = sa.iter().find_map(|a| {
        if let Atom::BreakDown(n) = a {
            Some(*n)
        } else {
            None
        }
    });
    let (n, line0) = match (up, down) {
        (Some(u), Some(d)) if u == d => (u, longs[0].line),
        (Some(_), Some(_)) => {
            out.not_convertible.push(
                "the long and the short breakouts look back different numbers of bars".into(),
            );
            return out;
        }
        _ => {
            out.not_convertible.push(format!("line {}: the entries are not a close above the highest high (and below the lowest low) of the last N bars, which is the only entry this importer can map (an RSI level alone, for instance, is only a filter here, not an entry)", longs[0].line));
            return out;
        }
    };
    let _ = line0;
    let extra = |atoms: &Vec<Atom>, up_side: bool| {
        atoms.iter().any(|a| match a {
            Atom::BreakUp(_) => !up_side,
            Atom::BreakDown(_) => up_side,
            Atom::Rsi { .. } => false,
            Atom::Cross { .. } => true,
        })
    };
    if extra(la, true) || extra(sa, false) {
        out.not_convertible
            .push("a side asks for a breakout in the other direction".into());
        return out;
    }
    let confirmations = match rsi_check(Some(la), Some(sa)) {
        Ok(c) => c,
        Err(w) => {
            out.not_convertible.push(w);
            return out;
        }
    };
    let exits = atr_exits(&im);
    let mut bad = exits.clone().err().unwrap_or_default();
    if hints.iter().any(|h| *h != "H1") {
        bad.push(format!(
            "the breakout entry runs on the 1 hour chart only; the file's comment says {}",
            hints
                .iter()
                .filter(|h| **h != "H1")
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !bad.is_empty() {
        out.not_convertible = bad;
        return out;
    }
    let Ok((stop_mult, limit_mult, tp)) = exits else {
        return out;
    };
    let mut s = Strategy::default();
    s.enabled = false;
    s.alert = false;
    s.name = "Imported from Pine".into();
    s.timeframe = "H1".into();
    s.entry = Entry::H1Breakout {
        model: Model {
            lookback: n as usize,
            stop_atr: stop_mult,
            h4: H4Filter::NotAgainst,
            max_spread_fraction: 0.0,
            ..Model::default()
        },
    };
    s.stop = StopMode::Atr {
        multiple: stop_mult,
    };
    s.tp_r = tp;
    s.with_bias_only = false;
    s.cooldown_bars = 0;
    s.max_positions = 1;
    s.confirmations = confirmations;
    if let Err(why) = s.validate_plan() {
        out.not_convertible.push(format!(
            "the imported strategy is not allowed: {}",
            crate::rules::library::plain_problem(&why)
        ));
        return out;
    }
    out.notes
        .push("no market in a Pine file: choose it in the app before the replay".into());
    if hints.is_empty() {
        out.notes.push("no timeframe in the file: the breakout entry runs on the 1 hour chart, so that is what was used".into());
    }
    out.notes.push("the breakout entry also skips trades against the 4-hour trend, which the Pine file does not do; the replay shows what that changes".into());
    out.notes.push("the ATR here is the plain mean of the last 14 true ranges; Pine's ta.atr is smoothed, so stops differ slightly".into());
    out.notes.push(format!("target {tp}R is the target distance divided by the stop distance ({limit_mult} / {stop_mult} ATR); risk per trade is the strategy default of 0.5%"));
    out.notes.push("as in the Pine file: no waiting between trades, one trade at a time, and no market-bias filter".into());
    out.strategy = Some(s);
    out
}

/// Crossovers of two moving averages of the close: the moving averages cross
/// entry. The shorter average is the fast one, so `crossover(slow, fast)` is
/// read, exactly, as the fast crossing below.
fn finish_cross(im: Importer, hints: &[&'static str], mut out: PineImport) -> PineImport {
    let mut bad: Vec<String> = Vec::new();
    let mut pair: Option<(Ma, Ma)> = None;
    let (mut buy, mut sell) = (false, false);
    for e in &im.entries {
        if e.atoms
            .iter()
            .any(|a| matches!(a, Atom::BreakUp(_) | Atom::BreakDown(_)))
        {
            bad.push(format!("line {}: a crossover and a breakout in one script is not read: the moving averages cross and the breakout are separate entries here", e.line));
            continue;
        }
        let crosses: Vec<&Atom> = e
            .atoms
            .iter()
            .filter(|a| matches!(a, Atom::Cross { .. }))
            .collect();
        let [
            Atom::Cross {
                line,
                text,
                up,
                a,
                b,
            },
        ] = crosses.as_slice()
        else {
            bad.push(format!(
                "line {}: every entry needs exactly one crossover of the two averages: {}",
                e.line,
                if crosses.is_empty() {
                    "this one has none, next to one that has"
                } else {
                    "two crossings on the same candle are not read"
                }
            ));
            continue;
        };
        let (fast, slow, fast_up) = if a.1 < b.1 {
            (*a, *b, *up)
        } else if b.1 < a.1 {
            (*b, *a, !*up)
        } else {
            bad.push(reason(*line, text, "the two averages have the same length, so neither is the fast one: the fast average needs fewer candles than the slow one"));
            continue;
        };
        if fast_up != e.long {
            bad.push(reason(*line, text, if e.long {
                "a buy when the shorter average crosses below the longer one is the opposite of the moving averages cross, which buys when the fast average crosses above"
            } else {
                "a sell when the shorter average crosses above the longer one is the opposite of the moving averages cross, which sells when the fast average crosses below"
            }));
            continue;
        }
        match pair {
            None => pair = Some((fast, slow)),
            Some(p) if p != (fast, slow) => {
                bad.push("the entries cross different moving averages: a strategy here crosses one pair, the same for buys and sells".into());
                continue;
            }
            Some(_) => {}
        }
        if e.long {
            buy = true;
        } else {
            sell = true;
        }
    }
    // Same side, same condition (the line a crossover was read from aside).
    let key = |atoms: &Vec<Atom>| -> Vec<Atom> {
        atoms
            .iter()
            .map(|a| match a {
                Atom::Cross { up, a, b, .. } => Atom::Cross {
                    line: 0,
                    text: String::new(),
                    up: *up,
                    a: *a,
                    b: *b,
                },
                x => x.clone(),
            })
            .collect()
    };
    let longs: Vec<&PEntry> = im.entries.iter().filter(|e| e.long).collect();
    let shorts: Vec<&PEntry> = im.entries.iter().filter(|e| !e.long).collect();
    for side in [&longs, &shorts] {
        if side.iter().any(|e| key(&e.atoms) != key(&side[0].atoms)) {
            bad.push("two entries on the same side have different conditions".into());
        }
    }
    let timeframe = match hints {
        [] => "H1",
        [one] => *one,
        many => {
            bad.push(format!("the file's comments name more than one timeframe ({}): a strategy here runs on one", many.join(", ")));
            "H1"
        }
    };
    if !bad.is_empty() {
        out.not_convertible = bad;
        return out;
    }
    let Some((fast, slow)) = pair else { return out };
    let confirmations = match rsi_check(
        longs.first().map(|e| &e.atoms),
        shorts.first().map(|e| &e.atoms),
    ) {
        Ok(c) => c,
        Err(w) => {
            out.not_convertible.push(w);
            return out;
        }
    };
    let (stop_mult, limit_mult, tp) = match atr_exits(&im) {
        Ok(x) => x,
        Err(b) => {
            out.not_convertible = b;
            return out;
        }
    };
    let avg = |ema: bool| if ema { Average::Ema } else { Average::Sma };
    let mut s = Strategy::default();
    s.enabled = false;
    s.alert = false;
    s.name = "Imported from Pine".into();
    s.timeframe = timeframe.into();
    s.entry = Entry::MaCross {
        fast: fast.1,
        fast_ma: avg(fast.0),
        slow: slow.1,
        slow_ma: avg(slow.0),
        buy,
        sell,
    };
    s.stop = StopMode::Atr {
        multiple: stop_mult,
    };
    s.tp_r = tp;
    s.with_bias_only = false;
    s.cooldown_bars = 0;
    s.max_positions = 1;
    s.confirmations = confirmations;
    if let Err(why) = s.validate_plan() {
        out.not_convertible.push(format!(
            "the imported strategy is not allowed: {}",
            crate::rules::library::plain_problem(&why)
        ));
        return out;
    }
    out.notes
        .push("no market in a Pine file: choose it in the app before the replay".into());
    if hints.is_empty() {
        out.notes.push("no timeframe in the file: the 1 hour chart was used; change it in the app if the script ran on another".into());
    }
    if !buy || !sell {
        out.notes.push(format!(
            "only {} entries in the file: {} are switched off",
            if buy { "long" } else { "short" },
            if buy { "sells" } else { "buys" }
        ));
    }
    if fast.0 || slow.0 {
        out.notes.push(format!("an exponential average here starts from the simple average {} candles back; Pine's starts from the chart's first candle, so the averages differ very slightly and a cross on a near tie can move by a candle",
            crate::rules::ma_cross::bars_needed(avg(fast.0), fast.1, avg(slow.0), slow.1)));
    }
    out.notes.push("the ATR here is the plain mean of the last 14 true ranges; Pine's ta.atr is smoothed, so stops differ slightly".into());
    out.notes.push(format!("target {tp}R is the target distance divided by the stop distance ({limit_mult} / {stop_mult} ATR); risk per trade is the strategy default of 0.5%"));
    out.notes.push("as in the Pine file: no waiting between trades, one trade at a time, and no market-bias filter".into());
    out.strategy = Some(s);
    out
}

/// RSI tests as the RSI check, which mirrors for sells: on two sides they must
/// be mirrors; a side with no entries asks nothing.
fn rsi_check(
    longs: Option<&Vec<Atom>>,
    shorts: Option<&Vec<Atom>>,
) -> Result<Vec<Confirmation>, String> {
    let rsi_of = |atoms: &Vec<Atom>| -> Vec<(u32, f64, f64)> {
        atoms
            .iter()
            .filter_map(|a| {
                if let Atom::Rsi {
                    period,
                    above,
                    level,
                } = a
                {
                    Some(if *above {
                        (*period, *level, 100.0)
                    } else {
                        (*period, 0.0, *level)
                    })
                } else {
                    None
                }
            })
            .collect()
    };
    let (lr, sr) = (
        longs.map(rsi_of).unwrap_or_default(),
        shorts.map(rsi_of).unwrap_or_default(),
    );
    if lr.len() > 1 || sr.len() > 1 {
        return Err("more than one RSI test on a side is not read".into());
    }
    let check = |period: u32, min: f64, max: f64| {
        vec![Confirmation::Rsi {
            period: period as usize,
            min,
            max,
            mirror: true,
        }]
    };
    match (lr.first(), sr.first()) {
        (None, None) => Ok(Vec::new()),
        (Some(&(p1, lo1, hi1)), Some(&(p2, lo2, hi2))) => {
            if p1 != p2 || (lo2 - (100.0 - hi1)).abs() > 1e-9 || (hi2 - (100.0 - lo1)).abs() > 1e-9 {
                return Err("the RSI tests are not mirrors of each other: the RSI check here mirrors for sells (an RSI above 50 to buy means below 50 to sell), so different levels would trade differently".into());
            }
            Ok(check(p1, lo1, hi1))
        }
        // Buys only: the check as written. Sells only: the buy side it mirrors from.
        (Some(&(p, lo, hi)), None) if shorts.is_none() => Ok(check(p, lo, hi)),
        (None, Some(&(p, lo, hi))) if longs.is_none() => Ok(check(p, 100.0 - hi, 100.0 - lo)),
        _ => Err("an RSI test on one side only: the RSI check here mirrors for sells, so it cannot apply to just one side".into()),
    }
}

/// Every entry's stop and target as one ATR stop and a target in R:
/// (stop multiple, target multiple, target in R), or why not.
fn atr_exits(im: &Importer) -> Result<(f64, f64, f64), Vec<String>> {
    let mut bad: Vec<String> = Vec::new();
    let mut found: Vec<(u32, f64, f64)> = Vec::new();
    for e in &im.entries {
        let Some(x) = im.exits.iter().find(|x| x.from == e.id) else {
            bad.push(format!("line {}: no strategy.exit for entry \"{}\": a strategy here always has a stop and a target, and a script that holds until the opposite signal would trade differently", e.line, e.id));
            continue;
        };
        let (Some(s), Some(l)) = (&x.stop, &x.limit) else {
            bad.push(format!("line {}: the exit for \"{}\" needs both a stop and a limit: a strategy here always has both", x.line, e.id));
            continue;
        };
        match (im.atr_mult(s, e.long, true), im.atr_mult(l, e.long, false)) {
            (Ok((p1, m1)), Ok((p2, m2))) => {
                if p1 != p2 {
                    bad.push(format!(
                        "line {}: the stop and the target use different ATR lengths",
                        x.line
                    ));
                } else if p1 != 14 {
                    bad.push(format!(
                        "line {}: the ATR here is the 14-bar ATR; the file uses {p1}",
                        x.line
                    ));
                } else if m1 <= 0.0 || m2 <= 0.0 {
                    bad.push(format!(
                        "line {}: the stop and the target need ATR multiples above 0",
                        x.line
                    ));
                } else {
                    found.push((p1, m1, m2));
                }
            }
            (a, b) => {
                if let Err(w) = a {
                    bad.push(reason(x.line, "the stop", &w));
                }
                if let Err(w) = b {
                    bad.push(reason(x.line, "the target", &w));
                }
            }
        }
    }
    if bad.is_empty() && found.iter().any(|f| f.1 != found[0].1 || f.2 != found[0].2) {
        bad.push("the stops and targets differ between the entries: a strategy here has one stop and one target in R".into());
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    let Some(&(_, stop_mult, limit_mult)) = found.first() else {
        return Err(vec!["no strategy.entry with a condition was found".into()]);
    };
    let tp = limit_mult / stop_mult;
    if !(0.25..=20.0).contains(&tp) {
        return Err(vec![format!(
            "the target is {tp}R of the stop; a strategy here holds 0.25R to 20R"
        )]);
    }
    Ok((stop_mult, limit_mult, tp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn source_numbers(src: &str) -> Vec<f64> {
        let mut out = Vec::new();
        let mut run = String::new();
        for c in src.chars().chain(std::iter::once(' ')) {
            if c.is_ascii_digit() || c == '.' {
                run.push(c);
            } else {
                if let Ok(v) = run.trim_matches('.').parse::<f64>() {
                    out.push(v);
                }
                run.clear();
            }
        }
        out
    }

    #[test]
    fn the_labelled_pine_files_convert_exactly_as_labelled() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/pine_cases");
        let expected: Vec<Value> = serde_json::from_str(
            &std::fs::read_to_string(format!("{dir}/expected.json")).expect("expected.json"),
        )
        .expect("JSON");
        assert!(expected.len() >= 12, "only {} pine cases", expected.len());
        let mut wrong: Vec<String> = Vec::new();
        for case in &expected {
            let file = case["file"].as_str().expect("file");
            let src = std::fs::read_to_string(format!("{dir}/{file}"))
                .unwrap_or_else(|e| panic!("{file}: {e}"));
            let got = import_pine(&src);
            let verdict: Result<(), String> = if case["convertible"].as_bool() == Some(true) {
                (|| -> Result<(), String> {
                    let s = got
                        .strategy
                        .as_ref()
                        .ok_or_else(|| format!("no strategy: {:?}", got.not_convertible))?;
                    if !got.not_convertible.is_empty() {
                        return Err(format!(
                            "not_convertible is not empty: {:?}",
                            got.not_convertible
                        ));
                    }
                    if s.enabled || s.alert {
                        return Err("not switched off".into());
                    }
                    s.validate_plan()?;
                    let v = serde_json::to_value(s).map_err(|e| e.to_string())?;
                    let nums = source_numbers(&src);
                    let typed = |x: f64| nums.iter().any(|n| (n - x).abs() < 1e-9);
                    if let Some(w) = case.get("lookback") {
                        if v["entry"]["model"]["lookback"] != *w {
                            return Err(format!(
                                "lookback {} not {w}",
                                v["entry"]["model"]["lookback"]
                            ));
                        }
                        if !typed(w.as_f64().unwrap_or(-1.0)) {
                            return Err("lookback is not in the file".into());
                        }
                    }
                    if let Some(w) = case.get("atr") {
                        if v["stop"]["multiple"].as_f64() != w.as_f64() {
                            return Err(format!("atr {} not {w}", v["stop"]["multiple"]));
                        }
                        if !typed(w.as_f64().unwrap_or(-1.0)) {
                            return Err("the ATR multiple is not in the file".into());
                        }
                    }
                    if let Some(w) = case.get("tp_r") {
                        if v["tp_r"].as_f64() != w.as_f64() {
                            return Err(format!("tp_r {} not {w}", v["tp_r"]));
                        }
                    }
                    if let Some(w) = case.get("rsi_min") {
                        if v["confirmations"][0]["min"].as_f64() != w.as_f64() {
                            return Err(format!("rsi min {} not {w}", v["confirmations"]));
                        }
                    }
                    if let Some(w) = case.get("rsi_max") {
                        if v["confirmations"][0]["max"].as_f64() != w.as_f64() {
                            return Err(format!("rsi max {} not {w}", v["confirmations"]));
                        }
                    }
                    if case.get("no_rsi").is_some() && !s.confirmations.is_empty() {
                        return Err("an RSI check appeared".into());
                    }
                    let tf = case
                        .get("timeframe")
                        .and_then(|t| t.as_str())
                        .unwrap_or("H1");
                    if v["timeframe"] != tf {
                        return Err(format!("timeframe {} not {tf}", v["timeframe"]));
                    }
                    // The moving averages cross: the entry's own fields, lengths as typed in the file.
                    for key in ["kind", "fast", "slow", "fast_ma", "slow_ma", "buy", "sell"] {
                        if let Some(w) = case.get(key) {
                            if v["entry"][key] != *w {
                                return Err(format!("entry {key} {} not {w}", v["entry"][key]));
                            }
                        }
                    }
                    for key in ["fast", "slow"] {
                        if let Some(w) = case.get(key) {
                            if !typed(w.as_f64().unwrap_or(-1.0)) {
                                return Err(format!("the {key} length is not in the file"));
                            }
                        }
                    }
                    for key in ["min", "max"] {
                        if let Some(x) = v["confirmations"][0][key].as_f64() {
                            if x != 0.0 && x != 100.0 && !typed(x) {
                                return Err(format!("rsi {key} {x} is not in the file"));
                            }
                        }
                    }
                    Ok(())
                })()
            } else {
                (|| -> Result<(), String> {
                    if got.strategy.is_some() {
                        return Err("a strategy came back".into());
                    }
                    if got.not_convertible.is_empty() {
                        return Err("nothing reported".into());
                    }
                    let all = got.not_convertible.join(" | ").to_lowercase();
                    for w in case["contains"]
                        .as_array()
                        .map(|a| a.as_slice())
                        .unwrap_or(&[])
                    {
                        let w = w.as_str().unwrap_or("").to_lowercase();
                        if !all.contains(&w) {
                            return Err(format!("not_convertible lacks {w:?}: {all}"));
                        }
                    }
                    Ok(())
                })()
            };
            if let Err(why) = verdict {
                wrong.push(format!("{file}: {why}"));
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of {} not as labelled:\n{}",
            wrong.len(),
            expected.len(),
            wrong.join("\n")
        );
        assert!(
            expected
                .iter()
                .filter(|c| c["convertible"].as_bool() == Some(true))
                .count()
                >= 3
        );
    }

    #[test]
    fn a_moving_average_cross_becomes_the_cross_entry_exactly() {
        const EXITS: &str = "a = ta.atr(14)\nstrategy.exit(\"xL\", \"L\", stop = strategy.position_avg_price - a * 2, limit = strategy.position_avg_price + a * 3)\nstrategy.exit(\"xS\", \"S\", stop = strategy.position_avg_price + a * 2, limit = strategy.position_avg_price - a * 3)\n";
        let script = |body: &str| {
            import_pine(&format!(
                "//@version=5\nstrategy(\"x\")\nf = ta.ema(close, 9)\ns = ta.sma(close, 21)\n{body}{EXITS}"
            ))
        };
        let r = script(
            "if ta.crossover(f, s)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(f, s)\n    strategy.entry(\"S\", strategy.short)\n",
        );
        let s = r
            .strategy
            .unwrap_or_else(|| panic!("{:?}", r.not_convertible));
        assert_eq!(
            s.entry,
            Entry::MaCross {
                fast: 9,
                fast_ma: Average::Ema,
                slow: 21,
                slow_ma: Average::Sma,
                buy: true,
                sell: true
            }
        );
        assert_eq!(
            (s.timeframe.as_str(), s.tp_r, s.with_bias_only),
            ("H1", 1.5, false)
        );
        assert!(matches!(s.stop, StopMode::Atr { multiple } if multiple == 2.0));
        assert!(
            r.notes.iter().any(|n| n.contains("exponential average")),
            "{:?}",
            r.notes
        );
        // crossover(slow, fast) is the fast crossing below: the same strategy.
        let r2 = script(
            "if ta.crossover(f, s)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossover(s, f)\n    strategy.entry(\"S\", strategy.short)\n",
        );
        assert_eq!(r2.strategy.map(|x| x.entry), Some(s.entry.clone()));
        // Inline averages, and buys only: sells are switched off and the RSI is read as written.
        let r3 = import_pine(&format!(
            "//@version=5\nstrategy(\"x\")\nr = ta.rsi(close, 14)\nif ta.crossover(ta.ema(close, 9), ta.sma(close, 21)) and r > 55\n    strategy.entry(\"L\", strategy.long)\n{EXITS}"
        ));
        let s3 = r3
            .strategy
            .unwrap_or_else(|| panic!("{:?}", r3.not_convertible));
        assert_eq!(
            s3.entry,
            Entry::MaCross {
                fast: 9,
                fast_ma: Average::Ema,
                slow: 21,
                slow_ma: Average::Sma,
                buy: true,
                sell: false
            }
        );
        assert_eq!(
            s3.confirmations,
            vec![Confirmation::Rsi {
                period: 14,
                min: 55.0,
                max: 100.0,
                mirror: true
            }]
        );
        assert!(
            r3.notes
                .iter()
                .any(|n| n.contains("sells are switched off")),
            "{:?}",
            r3.notes
        );
        // A timeframe in a comment is used.
        let r4 = import_pine(&format!(
            "//@version=5\n// timeframe: 15m\nstrategy(\"x\")\nf = ta.sma(close, 9)\ns = ta.sma(close, 21)\nif ta.crossunder(f, s)\n    strategy.entry(\"S\", strategy.short)\n{EXITS}"
        ));
        let s4 = r4
            .strategy
            .unwrap_or_else(|| panic!("{:?}", r4.not_convertible));
        assert_eq!(s4.timeframe, "M15");
        assert_eq!(
            s4.entry,
            Entry::MaCross {
                fast: 9,
                fast_ma: Average::Sma,
                slow: 21,
                slow_ma: Average::Sma,
                buy: false,
                sell: true
            }
        );
    }

    #[test]
    fn a_cross_that_is_not_the_cross_entry_says_why_and_is_never_approximated() {
        let refused = |src: &str, why: &str| {
            let r = import_pine(src);
            assert!(r.strategy.is_none(), "{src}");
            assert!(
                r.not_convertible.iter().any(|l| l.contains(why)),
                "{why:?} in {:?}",
                r.not_convertible
            );
        };
        let head = "//@version=5\nstrategy(\"x\")\na = ta.atr(14)\n";
        let exits = "strategy.exit(\"xL\", \"L\", stop = strategy.position_avg_price - a * 2, limit = strategy.position_avg_price + a * 3)\nstrategy.exit(\"xS\", \"S\", stop = strategy.position_avg_price + a * 2, limit = strategy.position_avg_price - a * 3)\n";
        // Same length: no fast one.
        refused(
            &format!(
                "{head}if ta.crossover(ta.ema(close, 20), ta.sma(close, 20))\n    strategy.entry(\"L\", strategy.long)\n{exits}"
            ),
            "same length",
        );
        // Buying the fast crossing below.
        refused(
            &format!(
                "{head}if ta.crossunder(ta.ema(close, 9), ta.ema(close, 21))\n    strategy.entry(\"L\", strategy.long)\n{exits}"
            ),
            "opposite of the moving averages cross",
        );
        // Different pairs for buys and sells.
        refused(
            &format!(
                "{head}if ta.crossover(ta.ema(close, 9), ta.ema(close, 21))\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(ta.ema(close, 5), ta.ema(close, 21))\n    strategy.entry(\"S\", strategy.short)\n{exits}"
            ),
            "different moving averages",
        );
        // A cross of something that is not an average of the close.
        refused(
            &format!(
                "{head}if ta.crossover(close, ta.ema(close, 21))\n    strategy.entry(\"L\", strategy.long)\n{exits}"
            ),
            "something other than two moving averages",
        );
        refused(
            &format!(
                "{head}if ta.crossover(ta.ema(high, 9), ta.ema(close, 21))\n    strategy.entry(\"L\", strategy.long)\n{exits}"
            ),
            "something other than two moving averages",
        );
        // Over 500 candles.
        refused(
            &format!(
                "{head}if ta.crossover(ta.sma(close, 50), ta.sma(close, 600))\n    strategy.entry(\"L\", strategy.long)\n{exits}"
            ),
            "something other than two moving averages",
        );
        // No exit: held to the opposite signal, which a strategy here does not do.
        refused(
            "//@version=5\nstrategy(\"x\")\nif ta.crossover(ta.ema(close, 9), ta.ema(close, 21))\n    strategy.entry(\"L\", strategy.long)\n",
            "strategy.exit",
        );
        // Two timeframes named.
        refused(
            &format!(
                "//@version=5\n// timeframe: 15m\n// timeframe: 4h\nstrategy(\"x\")\na = ta.atr(14)\nif ta.crossover(ta.ema(close, 9), ta.ema(close, 21))\n    strategy.entry(\"L\", strategy.long)\n{exits}"
            ),
            "more than one timeframe",
        );
    }

    #[test]
    fn nothing_is_executed_and_garbage_gives_nothing() {
        assert!(import_pine("").strategy.is_none());
        assert!(import_pine("hello world").strategy.is_none());
        assert!(!import_pine("hello world").not_convertible.is_empty());
    }
}
