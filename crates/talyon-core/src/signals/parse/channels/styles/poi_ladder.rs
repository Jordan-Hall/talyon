//! Numbered-setup ladder template style: a "<n> gold buy/sell setup" heading, a
//! buy or sell zone line, "SL :" and "TPn :" lines (the last may be "Hold"). Two
//! numbers with the same zone are two trades. Update posts end with a partial and
//! a breakeven reminder.

use super::*;

pub(super) static READER: Topic = Topic {
    order,
    words: Some(&WORDS),
    again: &[],
    layer: None,
    as_written: never,
    context: None,
};

/// Management words: close all, partials, set breakeven, adjust the stop.
const WORDS: Words = Words {
    close_starts: &["close"],
    not_close_starts: &["close to", "close partial"],
    closing_starts: &[],
    closing: &[],
    closing_lines: &[],
    closed: &["close all now", "close all ", "secure profits"],
    some: &[],
    at_entry: &[],
    at_be: &[],
    partial: &["take partial"],
    take_pips_partial: false,
    reported: &[],
    breakeven: &["set be"],
    breakeven_limit: &[],
    bare_breakeven: false,
    breakeven_at_price: false,
    stop_verbs: &["adjusting", "adjusted", "set"],
    cancel: &[],
    pull_pending: &[],
    pull_alone: &[],
    breakeven_from: &[],
    keep: &[],
    stop_is: &[],
    target_is: &[],
    targets_alone: false,
    not_instructions: &[],
};

fn order(lower: &str, _reference: f64) -> Option<Intent> {
    if lower.contains(" setup") && lower.contains(" zone") {
        return setup(lower);
    }
    None
}

/// The heading, the zone line, then stop and targets.
fn setup(lower: &str) -> Option<Intent> {
    let line = lower.lines().find(|l| l.contains(" zone"))?;
    let (side, _) = side_in(line)?;
    let entries = entry_from(&line[line.find(" zone")? + 5..]);
    Some(call(
        side,
        entries,
        after_label(lower, "sl"),
        targets(lower, &["tp"]),
        "numbered",
        instrument(lower, line),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::testing::{actions, open};
    use crate::signals::parse::Action;

    fn id() -> &'static str {
        "forum_poi_ladder"
    }

    #[test]
    fn the_numbered_setup() {
        let d = open(
            id(),
            "Setup 2: gold sell setup\nSell zone 2902 - 2908 (gold)\nSL: 2913\nTP1: 2897\nTP2: 2892\nTP3: 2887\nTP4: Hold",
            2903.0,
        );
        assert_eq!(
            (
                d.symbol.as_str(),
                d.entries.clone(),
                d.stop,
                d.targets.clone()
            ),
            (
                "XAUUSD",
                vec![2902.0, 2908.0],
                Some(2913.0),
                vec![2897.0, 2892.0, 2887.0]
            )
        );
    }

    #[test]
    fn his_management_words() {
        assert_eq!(actions(id(), "Close all now"), vec![Action::CloseAll]);
    }
}
