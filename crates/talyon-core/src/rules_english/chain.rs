//! A chained rule read from one sentence: "After 2 losses in a row pause for 30 minutes, and if I lose again
//! stop for the day, then close what is open." The first part is read like any rule; each later part, after a
//! joiner ("and if", "then", "after that"), must be read in full from a small fixed set of words, or the
//! sentence is not a chain. A later part that talks about losing but cannot be read is unclear: it is never guessed.

use super::*;
use crate::rulebook::{ChainStep, MAX_LINKS};

/// Joins that start the next link. Longest first at the same place.
const JOINERS: &[&str] = &[
    " and after that ",
    " and if ",
    " and then ",
    " after that ",
    " then ",
];

const LOSS_WORDS: &[&str] = &[
    "lose", "loses", "lost", "loss", "losses", "losing", "loser", "losers",
];

/// Every word a later link may use. Numbers and time units are allowed on top of these.
const LINK_WORDS: &[&str] = &[
    "i",
    "im",
    "ive",
    "if",
    "and",
    "the",
    "a",
    "an",
    "my",
    "all",
    "any",
    "it",
    "is",
    "its",
    "what",
    "whats",
    "that",
    "same",
    "today",
    "time",
    "anytime",
    "again",
    "another",
    "more",
    "down",
    "%",
    "percent",
    "pct",
    "on",
    "day",
    "for",
    "of",
    "rest",
    "stop",
    "done",
    "finished",
    "quit",
    "trading",
    "trade",
    "trades",
    "pause",
    "break",
    "wait",
    "off",
    "close",
    "everything",
    "open",
    "positions",
    "position",
    "out",
    "in",
    "after",
    "take",
    "just",
    "even",
    "whole",
    "then",
    "get",
    "still",
    "lose",
    "loses",
    "lost",
    "loss",
    "losses",
    "losing",
    "loser",
    "losers",
];

/// The metrics a chain can start from (as `Rule::validate` allows).
fn can_lead(m: Metric) -> bool {
    matches!(
        m,
        Metric::LossesDay
            | Metric::LossStreak
            | Metric::DayPnlPct
            | Metric::WeekPnlPct
            | Metric::DrawdownPct
    )
}

/// A chain as read. `open_day` lists the links (index into `rule.then`) whose "lose again" did not say
/// "the same day" or "any time": the owner is asked before the rule is offered.
#[derive(Debug, Clone)]
pub(crate) struct ChainDraft {
    pub rule: Rule,
    pub open_day: Vec<usize>,
}

impl ChainDraft {
    pub fn needs_day(&self) -> bool {
        !self.open_day.is_empty()
    }
    /// The owner's answer to "the same day, or any time?" for every link that left it open.
    pub fn settle(&mut self, same_day: bool) {
        for &i in &self.open_day {
            if let Some(s) = self.rule.then.get_mut(i) {
                s.same_day = same_day;
            }
        }
        self.open_day.clear();
    }
}

#[derive(Debug, Clone)]
pub(crate) enum ChainRead {
    Chain(ChainDraft),
    NotChain,
    Unclear,
}

/// The parts of a sentence split at `JOINERS`, commas trimmed.
fn links(sentence: &str) -> Vec<&str> {
    let lower = sentence.to_ascii_lowercase();
    let mut out: Vec<&str> = Vec::new();
    let (mut start, mut from) = (0usize, 0usize);
    loop {
        let hit = JOINERS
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
        .map(|c| {
            c.trim_matches(|ch: char| ch.is_whitespace() || ch == ',' || ch == '.' || ch == ':')
        })
        .filter(|c| !c.is_empty())
        .collect()
}

/// What one later part says: a trigger, an action, or both, and whether it said which day.
#[derive(Debug, Clone, Default)]
struct Part {
    after: Option<Limit>,
    action: Option<Action>,
    day: Option<bool>,
    loss_trigger: bool,
}

/// True when a part talks about losing or the day falling: if it cannot be read, the sentence is unclear.
fn talks_of_losing(part: &str) -> bool {
    tokens(part).iter().any(|t| {
        LOSS_WORDS.contains(&t.as_str()) || matches!(t.as_str(), "again" | "another" | "down")
    })
}

fn limit(metric: Metric, value: f64) -> Limit {
    Limit {
        metric,
        op: metric.op(),
        value,
        window: window_for(metric),
    }
}

/// One later part read in full, or None when any word or number is not understood.
fn part(text: &str) -> Option<Part> {
    let sc = scan(text, true);
    if sc.bad || !sc.times.is_empty() || !sc.ratios.is_empty() {
        return None;
    }
    let known = |t: &str| {
        t.chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '.')
            || LINK_WORDS.contains(&t)
            || word_value(t).is_some()
            || unit_mult(t).is_some()
    };
    if !sc.toks.iter().all(|t| known(t)) {
        return None;
    }
    let (mut minutes, mut pct, mut count): (Option<f64>, Option<f64>, Option<f64>) =
        (None, None, None);
    for n in &sc.nums {
        let slot = if let Some(m) = unit_mult(&n.unit) {
            minutes.replace(n.v * m)
        } else if matches!(n.unit.as_str(), "%" | "percent" | "pct") {
            pct.replace(n.v)
        } else if n.unit == "more" || LOSS_WORDS.contains(&n.unit.as_str()) {
            count.replace(n.v)
        } else {
            return None;
        };
        if slot.is_some() {
            return None;
        }
    }
    let loss = tok(&sc, LOSS_WORDS);
    let again = tok(&sc, &["again", "another"]) || hasw(&sc.s, &["more"]);
    let mut out = Part::default();
    // Which day: "today", "the same day", "that day" = the same day; "any time" = any time.
    let same = hasw(&sc.s, &["today", "same day", "that day"]);
    let any = hasw(&sc.s, &["any time", "anytime"]);
    if same && any {
        return None;
    }
    out.day = if same {
        Some(true)
    } else if any {
        Some(false)
    } else {
        None
    };
    // The trigger.
    if let Some(p) = pct {
        if count.is_some() || !tok(&sc, &["down"]) || p <= 0.0 {
            return None;
        }
        out.after = Some(limit(Metric::DayPnlPct, -p));
    } else if tok(&sc, &["down"]) {
        return None;
    } else if loss {
        // "2 losses" alone could be counted from the start of the day or from the step above: not a link.
        let n = match count {
            Some(n) if again => n,
            None if again => 1.0,
            _ => return None,
        };
        out.after = Some(limit(Metric::LossesDay, n));
        out.loss_trigger = true;
    } else if count.is_some() || tok(&sc, &["again", "another"]) {
        return None;
    }
    // The action.
    let has = |l: &[&str]| tok(&sc, l);
    if has(&["close"]) {
        if minutes.is_some()
            || !has(&[
                "everything",
                "all",
                "open",
                "positions",
                "position",
                "trades",
                "out",
            ])
        {
            return None;
        }
        out.action = Some(Action::CloseTrades);
    } else if let Some(m) = minutes {
        if !has(&["pause", "break", "wait", "stop", "off"])
            || m.fract() != 0.0
            || !(1.0..=1440.0).contains(&m)
        {
            return None;
        }
        out.action = Some(Action::PauseMinutes(m as u32));
    } else if has(&["stop", "done", "finished", "quit"]) || (has(&["rest"]) && has(&["off"])) {
        out.action = Some(Action::StopForDay);
    } else if has(&["pause", "break", "wait"]) {
        return None;
    }
    if out.after.is_none() && out.action.is_none() {
        return None;
    }
    Some(out)
}

/// The sentence as a chain, if it is one.
pub(crate) fn read_chain(sentence: &str) -> ChainRead {
    use ChainRead::*;
    let parts = links(sentence);
    if parts.len() < 2 {
        return NotChain;
    }
    let Some(head) = read_checked(parts[0]) else {
        return NotChain;
    };
    if !can_lead(head.rule.limit.metric) {
        return NotChain;
    }
    let mut steps: Vec<ChainStep> = Vec::new();
    let mut open_day: Vec<usize> = Vec::new();
    let mut waiting: Option<Part> = None;
    for text in &parts[1..] {
        let Some(p) = part(text) else {
            return if talks_of_losing(text) {
                Unclear
            } else {
                NotChain
            };
        };
        let p = match (waiting.take(), p) {
            // A trigger on its own waits for the action in the next part.
            (None, p) if p.action.is_none() => {
                waiting = Some(p);
                continue;
            }
            (None, p) => p,
            (Some(w), p) if p.after.is_none() => Part {
                action: p.action,
                day: w.day.or(p.day),
                ..w
            },
            (Some(_), _) => return Unclear,
        };
        let Some(action) = p.action else {
            return Unclear;
        };
        // "then stop" with nothing to happen first is the same rule said twice, not a link (only closing can follow at once).
        if p.after.is_none() && action != Action::CloseTrades {
            return if steps.is_empty() { NotChain } else { Unclear };
        }
        if p.loss_trigger && p.day.is_none() {
            open_day.push(steps.len());
        }
        steps.push(ChainStep {
            after: p.after,
            same_day: p.day.unwrap_or(false),
            action,
        });
    }
    if waiting.is_some() {
        return Unclear;
    }
    if steps.is_empty() || steps.len() + 1 > MAX_LINKS {
        return Unclear;
    }
    let mut rule = head.rule;
    rule.then = steps;
    rule.note = sentence.chars().take(200).collect();
    Chain(ChainDraft { rule, open_day })
}

/// A chain that needs no question, checked like any rule: `Rule::validate` and its numbers in the sentence.
pub(crate) fn checked(sentence: &str, rule: Rule) -> Option<ReadRule> {
    (rule.validate().is_ok() && numbers_come_from(sentence, &rule)).then(|| {
        let text = rulebook::describe(&rule);
        ReadRule {
            sentence: sentence.to_string(),
            rule,
            text,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = "After 2 losses in a row pause for 30 minutes, and if I lose again stop for the day, then close what is open.";

    fn chain(s: &str) -> ChainDraft {
        match read_chain(s) {
            ChainRead::Chain(d) => d,
            other => panic!("{s}: {other:?}"),
        }
    }

    #[test]
    fn the_example_reads_as_three_links_and_asks_which_day() {
        let d = chain(EXAMPLE);
        assert_eq!(d.rule.limit.metric, Metric::LossStreak);
        assert_eq!(d.rule.limit.value, 2.0);
        assert_eq!(d.rule.action, Action::PauseMinutes(30));
        assert_eq!(d.rule.then.len(), 2);
        assert_eq!(
            d.rule.then[0].after.as_ref().map(|l| (l.metric, l.value)),
            Some((Metric::LossesDay, 1.0))
        );
        assert_eq!(d.rule.then[0].action, Action::StopForDay);
        assert_eq!(
            d.rule.then[1],
            ChainStep {
                after: None,
                same_day: false,
                action: Action::CloseTrades
            }
        );
        assert!(d.needs_day(), "\"if I lose again\" did not say which day");
        // Never guessed: the book reader leaves it for the question.
        let book = read_book(EXAMPLE);
        assert!(book.rules.is_empty());
        assert_eq!(book.unread.len(), 1);
    }

    #[test]
    fn saying_the_day_makes_it_a_rule_with_steps() {
        let s = "After 2 losses in a row pause for 30 minutes, and if I lose again the same day stop for the day, then close what is open.";
        let d = chain(s);
        assert!(!d.needs_day());
        assert!(d.rule.then[0].same_day);
        let book = read_book(s);
        assert_eq!(book.rules.len(), 1, "{book:?}");
        assert_eq!(book.rules[0].rule.then.len(), 2);
        assert_eq!(
            book.rules[0].text,
            "Pause trading for 30 min after 2 losses in a row. Then, 1 more loss today: stop all trading for the day. Then: close all trades"
        );
        // "any time" is kept as said.
        let any = chain(
            "after 2 losses in a row pause for 30 minutes and if i lose again any time stop for the day",
        );
        assert!(!any.needs_day());
        assert!(!any.rule.then[0].same_day);
    }

    #[test]
    fn the_answer_settles_every_open_link() {
        let mut d = chain(EXAMPLE);
        d.settle(true);
        assert!(!d.needs_day());
        assert!(d.rule.then[0].same_day);
        assert!(checked(EXAMPLE, d.rule).is_some());
    }

    #[test]
    fn other_joiners_and_triggers() {
        let d = chain(
            "if im down 2% on the day pause for an hour, after that if im down 3% stop for the day",
        );
        assert_eq!(d.rule.limit.metric, Metric::DayPnlPct);
        assert_eq!(
            d.rule.then[0].after.as_ref().map(|l| (l.metric, l.value)),
            Some((Metric::DayPnlPct, -3.0))
        );
        assert!(!d.needs_day());
        let d = chain(
            "after 2 losses in a row pause for 30 minutes and then 2 more losses today stop for the day",
        );
        assert_eq!(d.rule.then[0].after.as_ref().map(|l| l.value), Some(2.0));
        assert!(d.rule.then[0].same_day);
        // A trigger part followed by an action part makes one link.
        let d = chain(
            "after 2 losses in a row pause for 30 minutes, and if i lose again today, then stop for the day",
        );
        assert_eq!(d.rule.then.len(), 1);
        assert_eq!(d.rule.then[0].action, Action::StopForDay);
    }

    #[test]
    fn unclear_links_are_never_guessed() {
        for s in [
            // "2 losses": from the start of the day, or after the pause?
            "after 2 losses in a row pause for 30 minutes then after 2 losses stop for the day",
            // a trigger with no action
            "after 2 losses in a row pause for 30 minutes and if i lose again",
            // a word the reader does not know
            "after 2 losses in a row pause for 30 minutes and if i lose again on gold stop for the day",
        ] {
            assert!(matches!(read_chain(s), ChainRead::Unclear), "{s}");
            assert!(read_book(s).rules.is_empty(), "{s}");
        }
    }

    #[test]
    fn run_on_rules_and_repeats_are_not_chains() {
        for s in [
            "if i lose 3 times in a day then stop",
            "after 2 losses in a row then stop for the day",
            "stop after 2 losses in a row then the rest of the day off",
            "never risk more than 1 percent a trade then also no more than 3 trades a day",
            "i never risk more than 1 percent a trade then i stop for the day after 2 losses in a row",
            "wait an hour after a loss then also stop for the day after 3 losses in a row",
        ] {
            assert!(matches!(read_chain(s), ChainRead::NotChain), "{s}");
        }
    }

    #[test]
    fn a_step_that_can_never_happen_is_not_offered() {
        // Pausing after stopping for the day can never happen.
        let s = "after 2 losses in a row stop for the day and if i lose again today pause for 30 minutes";
        let d = chain(s);
        assert!(checked(s, d.rule).is_none());
        assert!(read_book(s).rules.is_empty());
    }
}
