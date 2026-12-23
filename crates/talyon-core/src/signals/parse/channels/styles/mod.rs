//! Structured forum-topic template readers, selected strictly by `Dialect::reader`
//! configured on the hosted hub (no Telegram group or topic IDs are hardcoded).
//!
//! This module holds only the shared parsing mechanics with no vocabulary: how a
//! number, a zone, a label and a side are found, and how a list of words is
//! applied. Each style module defines its own template vocabulary so a phrase
//! added for one template cannot affect another.

use super::ChannelReader;
use crate::model::Side;
use crate::signals::parse::lexicon::{Written, complete};
use crate::signals::parse::{
    Action, Context, Dialect, Draft, InContext, Intent, NO_INSTRUMENT, hundreds_near,
};

mod analysis;
mod ema_swing;
mod fib_limit;
mod multi_fx;
mod poi_ladder;
mod silent;
mod smc_split;
mod watch;
mod zone_split;
mod zone_xau;

/// Select a template reader by its configured `Dialect::reader` name.
pub(super) fn reader(name: &str) -> Option<&'static dyn ChannelReader> {
    match name {
        "forum_zone_xau" => Some(&zone_xau::READER),
        "forum_smc_split" => Some(&smc_split::READER),
        "forum_ema_swing" => Some(&ema_swing::READER),
        "forum_poi_ladder" => Some(&poi_ladder::READER),
        "forum_fib_limit" => Some(&fib_limit::READER),
        "forum_analysis" => Some(&analysis::READER),
        "forum_zone_split" => Some(&zone_split::READER),
        "forum_multi_fx" => Some(&multi_fx::READER),
        "forum_watch" => Some(&watch::READER),
        "forum_silent" => Some(&silent::READER),
        _ => None,
    }
}

/// Lower-cased, with the curly quotes, dashes and odd spaces these templates
/// use straightened, so every template reads with plain ASCII words.
pub(super) fn plain(text: &str) -> String {
    text.to_lowercase()
        .replace(['\u{2019}', '\u{2018}'], "'")
        .replace(['\u{2013}', '\u{2014}'], "-")
        .replace(['\u{a0}', '\u{2009}', '\u{202f}'], " ")
}

pub(super) fn has_any(lower: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| lower.contains(p))
}

/// Any of `phrases` as whole words: "at be" is not in "that because".
pub(super) fn has_phrase(lower: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| word_at(lower, p).is_some())
}

/// A whole word: "sl" in "sl 2887" but not in "slow".
pub(super) fn word_at(hay: &str, needle: &str) -> Option<usize> {
    let b = hay.as_bytes();
    let mut from = 0;
    while let Some(rel) = hay[from..].find(needle) {
        let at = from + rel;
        let end = at + needle.len();
        let before = at == 0 || !b[at - 1].is_ascii_alphanumeric();
        let after = end >= b.len() || !b[end].is_ascii_alphanumeric();
        if before && after {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

/// Whether a line starts with `w` as a word: "sl 2887", not "slow".
pub(super) fn line_starts(lower: &str, w: &str) -> bool {
    lower.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with(w) && !t[w.len()..].starts_with(|c: char| c.is_ascii_alphabetic())
    })
}

/// A number as written, with where it starts and ends.
#[derive(Debug, Clone, Copy)]
pub(super) struct Num {
    pub at: usize,
    pub end: usize,
    pub value: f64,
    pub digits: usize,
}

/// Every number in `s`, in order. "2845:50" (a price typed with a colon) is
/// one number, 2845.50.
pub(super) fn nums(s: &str) -> Vec<Num> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let digits = i - start;
        if i + 1 < b.len() && (b[i] == b'.' || b[i] == b':') && b[i + 1].is_ascii_digit() {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        }
        let raw = s[start..i].replace(':', ".");
        if let Ok(value) = raw.parse::<f64>() {
            out.push(Num {
                at: start,
                end: i,
                value,
                digits,
            });
        }
    }
    out
}

/// A number followed by "pips" is a distance, not a price.
pub(super) fn is_pips(s: &str, n: &Num) -> bool {
    s[n.end..].trim_start().starts_with("pip")
}

/// A price as written, completed against `reference` when it is shorthand
/// ("08" near 2500 is 2508, "20.9" is 2520.9).
pub(super) fn price(n: &Num, reference: f64) -> f64 {
    if n.digits >= 4 || reference <= 0.0 {
        return n.value;
    }
    if n.digits <= 2 {
        let near = hundreds_near(n.value, reference);
        return near
            .into_iter()
            .min_by(|a, b| (a - reference).abs().total_cmp(&(b - reference).abs()))
            .unwrap_or(n.value);
    }
    complete(
        Written {
            at: n.at,
            value: n.value,
            digits: n.digits,
        },
        &Dialect::default(),
        reference,
    )
}

/// A zone or a pair written in shorthand takes the second price's hundreds
/// from the first.
pub(super) fn second_of_pair(first: f64, second: &Num) -> f64 {
    if second.digits >= 4 {
        return second.value;
    }
    let m = 10f64.powi(second.digits as i32);
    (first / m).floor() * m + second.value
}

/// The side a line names first.
pub(super) fn side_in(line: &str) -> Option<(Side, usize)> {
    let buy = ["buy", "buys"]
        .iter()
        .filter_map(|w| word_at(line, w))
        .min();
    let sell = ["sell", "sells"]
        .iter()
        .filter_map(|w| word_at(line, w))
        .min();
    match (buy, sell) {
        (Some(b), Some(s)) => Some(if b < s {
            (Side::Buy, b)
        } else {
            (Side::Sell, s)
        }),
        (Some(b), None) => Some((Side::Buy, b)),
        (None, Some(s)) => Some((Side::Sell, s)),
        (None, None) => None,
    }
}

/// The first number after `label` (a whole word) on the same line, or on the
/// next line when the label stands alone.
pub(super) fn after_label(lower: &str, label: &str) -> Option<f64> {
    let mut from = 0;
    while let Some(rel) = word_at(&lower[from..], label) {
        let at = from + rel + label.len();
        let rest = &lower[at..];
        let mut lines = rest.split('\n');
        let this = lines.next().unwrap_or("");
        if let Some(n) = nums(this).first() {
            return Some(n.value);
        }
        if this.trim().trim_matches([':', '-', ' ']).is_empty() {
            if let Some(n) = lines.next().and_then(|l| nums(l).first().copied()) {
                return Some(n.value);
            }
        }
        from = at;
    }
    None
}

/// The targets: every line that starts with one of `labels` (after bullets
/// and emoji) and carries a price. "TP4: Hold", "TP7: OPEN" carry none.
pub(super) fn targets(lower: &str, labels: &[&str]) -> Vec<f64> {
    let mut out = Vec::new();
    for line in lower.lines() {
        let t = line.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        let Some(label) = labels.iter().find(|l| t.starts_with(**l)) else {
            continue;
        };
        // Several targets on one line: each label owns its number.
        // "TP1 : 2913" and "Takeprofit 1: 2779" number the target; "TP 2895"
        // does not.
        for piece in t[label.len()..].split(label) {
            let ns = nums(piece);
            let price = match ns.as_slice() {
                [index, p, ..] if index.digits <= 1 => Some(p),
                [p, ..] if p.digits > 1 => Some(p),
                _ => None,
            };
            // Only the number the label owns, not one in the words after it.
            if let Some(p) =
                price.filter(|p| piece[..p.at].chars().all(|c| !c.is_ascii_alphabetic()))
            {
                out.push(p.value);
            }
        }
    }
    out
}

/// An entry written as one price or a pair ("2904-2900", "2896_2891",
/// "2861/47"), from the first number in `s`.
pub(super) fn entry_from(s: &str) -> Vec<f64> {
    let ns = nums(s);
    let Some(first) = ns.first() else {
        return Vec::new();
    };
    let joined = ns.get(1).filter(|n| {
        let between = &s[first.end..n.at];
        !between.is_empty()
            && between
                .trim()
                .chars()
                .all(|c| matches!(c, '-' | '_' | '/' | ' '))
            && between.trim().len() == 1
    });
    match joined {
        // "2589_388": the second price lost a digit. Which one is a guess (2593? 2601?), and a
        // wrong guess can sit on the stop, so only the price written whole is taken.
        Some(second) if first.digits >= 4 && second.digits == 3 => vec![first.value],
        Some(second) => vec![first.value, second_of_pair(first.value, second)],
        None => vec![first.value],
    }
}

/// The market a call is in, from its own words through the app's symbol
/// names ("XAUUSD (Gold)" is one market, "BTC USD" is bitcoin, "oil" is
/// USOIL). One named is that one; several, the one on `line` (the call's
/// side line); none, or several with none on the line, is no instrument:
/// a question for the user, never gold by default.
pub(super) fn instrument(lower: &str, line: &str) -> &'static str {
    let all = crate::assistant::markets_named(lower);
    match all.as_slice() {
        [one] => one,
        [] => NO_INSTRUMENT,
        _ => match crate::assistant::markets_named(line).as_slice() {
            [one] => one,
            _ => NO_INSTRUMENT,
        },
    }
}

pub(super) fn call(
    side: Side,
    entries: Vec<f64>,
    stop: Option<f64>,
    targets: Vec<f64>,
    source: &str,
    symbol: &str,
) -> Intent {
    let entry_is_range = entries.len() == 2;
    Intent::Open(Draft {
        symbol: symbol.into(),
        side: Some(side),
        market: entries.is_empty(),
        entries,
        entry_is_range,
        stop,
        targets,
        size_multiple: 1.0,
        source: Some(source.into()),
        ..Default::default()
    })
}

/// One topic's words for managing a trade already on. Each topic's reader
/// has its own; nothing here decides what any phrase means.
pub(super) struct Words {
    /// A post that opens with one of these closes, unless it goes on to one of
    /// `not_close_starts`.
    pub close_starts: &'static [&'static str],
    pub not_close_starts: &'static [&'static str],
    /// A post that opens with one of these is closing it.
    pub closing_starts: &'static [&'static str],
    /// Whole-word phrases that close it.
    pub closing: &'static [&'static str],
    /// Lines that start with one of these close some of it.
    pub closing_lines: &'static [&'static str],
    /// Anywhere in the post: it is closed.
    pub closed: &'static [&'static str],
    /// A close of only some of it.
    pub some: &'static [&'static str],
    /// Out at the entry, which is breakeven, not a close.
    pub at_entry: &'static [&'static str],
    /// "at be": a close said with it is breakeven.
    pub at_be: &'static [&'static str],
    /// Take some profit.
    pub partial: &'static [&'static str],
    /// A post opening "take" that says "pips partial".
    pub take_pips_partial: bool,
    /// Reports and plans, never instructions: "be hit", "then be".
    pub reported: &'static [&'static str],
    /// Breakeven, as whole words.
    pub breakeven: &'static [&'static str],
    /// Breakeven at the far price of the call's range, whatever else the post
    /// says of it.
    pub breakeven_limit: &'static [&'static str],
    /// A line that is only "breakeven" or "be" is breakeven.
    pub bare_breakeven: bool,
    /// A price after "be at" is breakeven.
    pub breakeven_at_price: bool,
    /// The verbs that move a stop: "move", "tighten", "adjust".
    pub stop_verbs: &'static [&'static str],
    /// Pull the call: "not valid", "cancel" (whole words).
    pub cancel: &'static [&'static str],
    /// Pull only what has not filled.
    pub pull_pending: &'static [&'static str],
    /// The same, only when it is the whole post: "Delete". In a sentence the
    /// word is about something else.
    pub pull_alone: &'static [&'static str],
    /// Breakeven said with the price the stop goes to. The stop goes to that
    /// price.
    pub breakeven_from: &'static [&'static str],
    /// Keep the trade, stop at entry, whatever else the post reports.
    pub keep: &'static [&'static str],
    /// The stop is the subject and the price follows.
    pub stop_is: &'static [&'static str],
    /// The runner's target follows.
    pub target_is: &'static [&'static str],
    /// A post of target lines alone sets the targets.
    pub targets_alone: bool,
    /// Posts that only recap, teach or offer a choice, never an instruction.
    pub not_instructions: &'static [&'static str],
}

/// Longer than this is not an instruction about a trade: a lesson, a recap,
/// an announcement. The longest real instruction on record is under 300.
pub(super) const MAX_INSTRUCTION: usize = 400;

/// What a reply or a note tells members to do with a trade already on, by
/// one topic's `w`.
pub(super) fn manage(lower: &str, reference: f64, w: &Words) -> Vec<Action> {
    let mut out = Vec::new();
    if lower.chars().count() > MAX_INSTRUCTION || has_phrase(lower, w.not_instructions) {
        return out;
    }
    let first = lower.trim_start();
    let at_be = has_phrase(lower, w.at_be);
    let close_word = w.close_starts.iter().any(|s| first.starts_with(s))
        && !w.not_close_starts.iter().any(|s| first.starts_with(s));
    let closing = w.closing_starts.iter().any(|s| first.starts_with(s))
        || has_phrase(lower, w.closing)
        || lower.lines().any(|l| {
            let t = l.trim_start();
            w.closing_lines.iter().any(|s| t.starts_with(s))
        });
    let keep = has_phrase(lower, w.keep);
    let closed = (close_word || closing || has_any(lower, w.closed)) && !keep;
    let some = has_phrase(lower, w.some);
    let at_entry = closing && has_any(lower, w.at_entry);
    if closed && !at_be && !at_entry && !some {
        out.push(Action::CloseAll);
    }
    if (closed && some)
        || has_any(lower, w.partial)
        || (w.take_pips_partial && first.starts_with("take") && lower.contains("pips partial"))
    {
        out.push(Action::PartialClose { fraction: 0.5 });
    }
    let reported = has_phrase(lower, w.reported) || lower.contains("out @");
    let said = at_entry
        || has_phrase(lower, w.breakeven)
        || (w.bare_breakeven
            && lower.lines().any(|l| {
                matches!(
                    l.trim().trim_matches(|c: char| !c.is_ascii_alphanumeric()),
                    "breakeven" | "be"
                )
            }))
        || (w.breakeven_at_price
            && word_at(lower, "be at").is_some_and(|at| {
                lower[at + 5..]
                    .trim_start()
                    .starts_with(|c: char| c.is_ascii_digit())
            }));
    if has_phrase(lower, w.breakeven_limit) && !reported {
        out.push(Action::BreakevenAtLimit);
    } else if (said && !reported) || keep {
        out.push(Action::Breakeven);
        if let Some(p) = w
            .breakeven_from
            .iter()
            .filter_map(|f| word_at(lower, f).map(|at| at + f.len()))
            .min()
            .and_then(|at| nums(&lower[at..]).first().map(|n| price(n, reference)))
        {
            out.push(Action::SetStop(p));
        }
    }
    if !out.iter().any(|a| {
        matches!(
            a,
            Action::CloseAll | Action::Breakeven | Action::BreakevenAtLimit
        )
    }) {
        let stated = w
            .stop_is
            .iter()
            .filter_map(|f| word_at(lower, f).map(|at| at + f.len()))
            .min()
            .and_then(|at| nums(&lower[at..]).first().map(|n| price(n, reference)));
        if let Some(p) = stated.or_else(|| stop_moved(lower, reference, w.stop_verbs)) {
            out.push(Action::SetStop(p));
        }
    }
    let target = w
        .target_is
        .iter()
        .filter_map(|f| word_at(lower, f).map(|at| at + f.len()))
        .min()
        .and_then(|at| nums(&lower[at..]).first().map(|n| price(n, reference)));
    // A target with a pip count or a tick is reported, not set.
    let alone = w.targets_alone
        && !lower.contains("pip")
        && !lower.contains('\u{2705}')
        && lower
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .all(|l| l.starts_with("tp") && !nums(l).is_empty());
    if let Some(t) = target {
        out.push(Action::SetTargets(vec![t]));
    } else if alone {
        let ts = targets(lower, &["tp"]);
        if !ts.is_empty() {
            out.push(Action::SetTargets(ts));
        }
    }
    if has_phrase(lower, w.cancel) {
        out.push(Action::Cancel);
    }
    let whole = lower.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    if has_any(lower, w.pull_pending) || w.pull_alone.contains(&whole) {
        out.push(Action::CancelPending);
    }
    out
}

/// The price the stop goes to, by one of `verbs` or a stop that is the
/// subject. Moving it "to BE" is breakeven, not a level.
pub(super) fn stop_moved(lower: &str, reference: f64, verbs: &[&str]) -> Option<f64> {
    let sl = ["sl", "stop loss", "stoploss", "stop"]
        .iter()
        .filter_map(|w| word_at(lower, w))
        .min();
    let verb = verbs.iter().filter_map(|w| word_at(lower, w)).min();
    let from = match (verb, sl) {
        (Some(v), _) => v,
        // "SL to <price>", or "updated" with the price below.
        (None, Some(s))
            if lower[s..].starts_with("sl to ")
                || lower.contains("updated")
                || lower.contains("update your sl") =>
        {
            s
        }
        _ => return None,
    };
    // Only where the stop is the subject.
    let rest = &lower[from..];
    if sl.is_none() && !lower.trim_start().starts_with("adjust to") {
        return None;
    }
    let n = nums(rest).into_iter().find(|n| !is_pips(rest, n))?;
    let before = &rest[..n.at];
    if word_at(before, "be").is_some() || before.contains("breakeven") {
        return None;
    }
    Some(price(&n, reference))
}

/// A layer at a price (or a pair) from where `at` starts in `lower`: the
/// first price after it that is not a distance, and the one after it when the
/// two are joined by `joins`.
pub(super) fn layer_at(
    lower: &str,
    at: usize,
    reference: f64,
    joins: &[&str],
) -> Option<(Vec<f64>, bool)> {
    let rest = &lower[at..];
    let ns: Vec<Num> = nums(rest)
        .into_iter()
        .filter(|n| !is_pips(rest, n))
        .collect();
    let first = ns.first()?;
    let p = price(first, reference);
    let pair = ns
        .get(1)
        .filter(|n| joins.contains(&rest[first.end..n.at].trim()));
    Some(match pair {
        Some(second) => (vec![p, second_of_pair(p, second)], true),
        None => (vec![p], false),
    })
}

/// A "re enter" phrase as the first line: the call it answers, again. A word
/// in a sentence is not.
pub(super) fn re_enter(lower: &str, said: &[&str]) -> bool {
    let first = lower
        .trim()
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches(['!', '.', ' ']);
    said.contains(&first)
}

/// A topic's reader: its own templates and words, and which of the shared
/// behaviours it has.
pub(super) struct Topic {
    /// The topic's calls, by its own templates, read against the market.
    pub order: fn(&str, f64) -> Option<Intent>,
    /// Its words for managing a trade; `None` reads no management at all.
    pub words: Option<&'static Words>,
    /// The first lines that mean the call answered, again.
    pub again: &'static [&'static str],
    /// The layers it calls on a trade already on.
    pub layer: Option<fn(&str, f64) -> Option<(Vec<f64>, bool)>>,
    /// Whether a call is taken exactly as written (deliberate limits far
    /// from the market), without the mistyped-hundred repair.
    pub as_written: fn(&Draft) -> bool,
    /// What it says that carries to the next message.
    pub context: Option<fn(&str, i64, &mut Context) -> InContext>,
}

impl ChannelReader for Topic {
    fn read(&self, text: &str, _dialect: &Dialect, _known: &str, reference: f64) -> Intent {
        let lower = plain(text);
        // A hedge is never an order: hedging is off by default.
        if !lower.contains("hedg") {
            if let Some(open) = (self.order)(&lower, reference) {
                return open;
            }
        }
        if re_enter(&lower, self.again) {
            return Intent::Again;
        }
        let actions = self
            .words
            .map(|w| manage(&lower, reference, w))
            .unwrap_or_default();
        if actions.is_empty() {
            Intent::None
        } else {
            Intent::Manage(actions)
        }
    }

    fn as_written(&self, draft: &Draft) -> bool {
        (self.as_written)(draft)
    }

    fn read_layer(
        &self,
        text: &str,
        _dialect: &Dialect,
        reference: f64,
    ) -> Option<(Vec<f64>, bool)> {
        self.layer.and_then(|l| l(&plain(text), reference))
    }

    fn in_context(
        &self,
        text: &str,
        _dialect: &Dialect,
        _known: &str,
        _reference: f64,
        at: i64,
        context: &mut Context,
    ) -> InContext {
        match self.context {
            Some(c) => c(&plain(text), at, context),
            None => InContext::AsWritten,
        }
    }
}

/// Every call as written.
pub(super) fn always(_: &Draft) -> bool {
    true
}

/// No call as written: a mistyped hundred is repaired.
pub(super) fn never(_: &Draft) -> bool {
    false
}

/// Reads no call.
pub(super) fn no_order(_lower: &str, _reference: f64) -> Option<Intent> {
    None
}

/// The stop on a line of its own, after any bullet or emoji, or the label
/// alone with the price on the next line.
pub(super) fn stop_line(lower: &str) -> Option<f64> {
    let mut lines = lower.lines();
    while let Some(line) = lines.next() {
        let t = line.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        let Some(label) = ["stop loss", "stoploss", "sl"]
            .iter()
            .find(|l| t.starts_with(**l))
        else {
            continue;
        };
        let rest = &t[label.len()..];
        if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        if let Some(n) = nums(rest).first() {
            return Some(n.value);
        }
        if rest.trim().trim_matches([':', '-', ' ']).is_empty() {
            return lines.next().and_then(|l| nums(l).first().map(|n| n.value));
        }
    }
    None
}

/// A call with its mistyped hundreds repaired against the market (a target
/// 200 from the entry, "SL 1752" on a buy at 2572), for a topic whose other
/// calls are taken as written. Only gold's, or one naming no market (read
/// against the topic's own market, as its shorthand is).
pub(super) fn repaired(intent: Intent, reference: f64) -> Intent {
    match intent {
        Intent::Open(d) if d.symbol == "XAUUSD" || d.symbol == NO_INSTRUMENT => {
            Intent::Open(crate::signals::parse::typos_fixed(d, reference))
        }
        other => other,
    }
}

#[cfg(test)]
pub(super) mod testing {
    use crate::signals::parse::{Action, Dialect, Draft, Intent, read};

    pub fn dialect(reader: &str) -> Dialect {
        Dialect {
            reader: Some(reader.to_string()),
            ..Default::default()
        }
    }

    pub fn open(reader: &str, text: &str, reference: f64) -> Draft {
        match read(-1001, text, &dialect(reader), "XAUUSD", reference) {
            Intent::Open(d) => d,
            other => panic!("{text:?}: {other:?}"),
        }
    }

    pub fn actions(reader: &str, text: &str) -> Vec<Action> {
        match read(-1001, text, &dialect(reader), "XAUUSD", 2813.0) {
            Intent::Manage(a) => a,
            other => panic!("{text:?}: {other:?}"),
        }
    }

    /// Neither an order nor an instruction (a reported target or a pulled
    /// pending is cleanup, not an instruction).
    pub fn nothing(reader: &str, text: &str, reference: f64) -> bool {
        let r = read(-1001, text, &dialect(reader), "XAUUSD", reference);
        let acts = matches!(&r, Intent::Manage(a) if a.iter().any(|x| !matches!(x, Action::TargetHit(_) | Action::CancelPending | Action::EntryMissed)));
        !matches!(r, Intent::Open(_)) && !acts
    }
}

#[cfg(test)]
mod tests {
    /// The silent forum reader reads nothing: chat never triggers trades.
    #[test]
    fn silent_reader_reads_nothing() {
        let call = "Buy xauusd 2892\n\nSl 2887\n\nTP 2895";
        assert!(super::testing::nothing("forum_silent", call, 2892.0));
        assert!(super::testing::nothing(
            "forum_silent",
            "Close trade",
            2892.0
        ));
    }
}
