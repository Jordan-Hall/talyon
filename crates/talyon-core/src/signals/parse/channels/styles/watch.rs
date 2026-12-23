//! Watch-only template style: watched, not copied, until its labelled history
//! passes the gate. Only an unmistakable full
//! signal is read -- a side, a named market, an entry, a stop and a target --
//! and nothing else.

use super::*;

pub(super) static READER: Topic = Topic {
    order: full_signal,
    words: Some(&WORDS),
    again: &[],
    layer: None,
    as_written: always,
    context: None,
};

/// Standard management words, so early exits, breakeven moves, partial closes,
/// stop adjustments and limit cancels are always followed.
const WORDS: Words = Words {
    close_starts: &["close"],
    not_close_starts: &["close to", "close partial"],
    closing_starts: &["closing"],
    closing: &["close this", "close trade", "close now", "close all"],
    closing_lines: &[],
    closed: &["out @ entry", "out at entry", "i am now out"],
    some: &["half", "partial"],
    at_entry: &["at entry", "@ entry", "@ be", "@ breakeven"],
    at_be: &["at be", "at breakeven"],
    partial: &[
        "take partial",
        "take a partial",
        "secure partial",
        "secure profit",
        "partials",
    ],
    take_pips_partial: false,
    reported: &[
        "tp1 hit",
        "tp2 hit",
        "tp3 hit",
        "be hit",
        "sl hit",
        "out at",
        "stopped at",
    ],
    breakeven: &[
        "move sl to be",
        "sl to be",
        "set be",
        "set breakeven",
        "go breakeven",
        "go risk free",
        "risk free",
        "breakeven now",
    ],
    breakeven_limit: &[],
    bare_breakeven: true,
    breakeven_at_price: false,
    stop_verbs: &[
        "move", "moving", "adjust", "set", "trail", "trailing", "tighten",
    ],
    cancel: &["cancel"],
    pull_pending: &["cancel limit", "cancel pending", "delete limit"],
    pull_alone: &[],
    breakeven_from: &[],
    keep: &[],
    stop_is: &[],
    target_is: &[],
    targets_alone: false,
    not_instructions: &[],
};

/// "EURUSD BUY 1.0850 / SL 1.0820 / TP1 1.0880": a side and a market named
/// on one line, an entry (or "now"), a stop line and target lines, read as
/// written (no gold shorthand: these are forex prices too).
fn full_signal(lower: &str, _reference: f64) -> Option<Intent> {
    let line = lower
        .lines()
        .find(|l| side_in(l).is_some() && !crate::assistant::markets_named(l).is_empty())?;
    let symbol = instrument(lower, line);
    if symbol == NO_INSTRUMENT {
        return None;
    }
    let (side, at) = side_in(line)?;
    let stop = stop_line(lower)?;
    let targets = targets(lower, &["tp"]);
    if targets.is_empty() {
        return None;
    }
    let entries = entry_from(&line[at..]);
    if entries.is_empty() && word_at(line, "now").is_none() {
        return None;
    }
    Some(call(side, entries, Some(stop), targets, "primary", symbol))
}

#[cfg(test)]
mod tests {
    use super::super::testing::{nothing, open};

    #[test]
    fn only_a_full_signal_on_a_named_market_is_read() {
        use super::super::testing::actions;
        use crate::signals::parse::Action;
        for t in ["forum_watch"] {
            let d = open(
                t,
                "EURUSD BUY 1.0850\n\nSL 1.0820\n\nTP1 1.0880\nTP2 1.0910",
                1.085,
            );
            assert_eq!(
                (
                    d.symbol.as_str(),
                    d.entries.clone(),
                    d.stop,
                    d.targets.clone()
                ),
                ("EURUSD", vec![1.085], Some(1.082), vec![1.088, 1.091]),
                "{t}"
            );
            for text in [
                "EURUSD BUY 1.0850",
                "Buy 2813\nSL 2803\nTP1 2823",
                "TP1 hit +30 pips",
            ] {
                assert!(nothing(t, text, 2813.0), "{t} {text:?}");
            }
            assert!(actions(t, "Close this").contains(&Action::CloseAll), "{t}");
            assert_eq!(actions(t, "Move SL to BE"), vec![Action::Breakeven], "{t}");
        }
    }
}
