//! Split-entry zone template style: a "TRADE SIGNAL" card (direction, entry
//! zone, stop loss, numbered targets) and plain calls (side, price, targets,
//! stop). Limits are taken exactly as written, so one too far from the market is
//! refused rather than moved nearer.

use super::*;

pub(super) static READER: Topic = Topic {
    order,
    words: Some(&WORDS),
    again: &[],
    layer: None,
    as_written: always,
    context: None,
};

/// Management words: close, move the stop to breakeven, take a partial,
/// adjust the stop to a price, take a numbered target by hand. Sentences that
/// describe a plan ("when we get to ..") are not instructions.
const WORDS: Words = Words {
    close_starts: &["close"],
    not_close_starts: &["close to", "close partial"],
    closing_starts: &["closing"],
    closing: &["close trade"],
    closing_lines: &[],
    closed: &[],
    some: &["worst", "higher layer"],
    at_entry: &[],
    at_be: &["at be"],
    partial: &[
        "take tp",
        "take partial",
        "secure a partial",
        "secure partial",
        "higher layer",
        "small partial",
        "close one entry",
    ],
    take_pips_partial: false,
    reported: &[
        "be hit",
        "out at",
        "when we get",
        "keep at be",
        "hold runner at be",
        "we are at be",
    ],
    breakeven: &[
        "sl to be",
        "move to be",
        "entry to be",
        "at be",
        "go be",
        "break even here",
    ],
    breakeven_limit: &[],
    bare_breakeven: false,
    breakeven_at_price: true,
    stop_verbs: &["move", "moving", "change", "adjust", "set"],
    cancel: &["cancel"],
    pull_pending: &[],
    pull_alone: &[],
    breakeven_from: &[],
    keep: &[],
    stop_is: &["close to be", "my sl is at"],
    target_is: &["runner target is"],
    targets_alone: true,
    not_instructions: &["was sl hit", "if you want", "as always", "if you prefer"],
};

/// The headed signal card, taken as written; or a plain call, whose slipped
/// hundreds are repaired against the market.
pub(super) fn order(lower: &str, reference: f64) -> Option<Intent> {
    if lower.contains("desk trades") {
        if lower.contains("trade signal") {
            return signal(lower);
        }
    }
    plain_call(lower, reference).map(|i| repaired(i, reference))
}

/// The headed card: direction line, "ENTRY ZONE" with the two ends below it,
/// "STOP LOSS" with the price below it, then "TPn:" lines.
fn signal(lower: &str) -> Option<Intent> {
    let line = lower.lines().find(|l| l.contains("direction"))?;
    let (side, _) = side_in(line)?;
    let at = lower.find("entry zone")? + "entry zone".len();
    let rest = &lower[at..];
    let line = rest.lines().find(|l| !nums(l).is_empty()).unwrap_or("");
    // "2815.00 2808.50": a zone written with a space between its ends.
    let ns = nums(line);
    let entries = match ns.as_slice() {
        [a, b] if line[a.end..b.at].trim().is_empty() => vec![a.value, second_of_pair(a.value, b)],
        _ => entry_from(line),
    };
    let side_line = lower.lines().find(|l| l.contains("market")).unwrap_or("");
    Some(call(
        side,
        entries,
        after_label(lower, "stop loss"),
        targets(lower, &["tp"]),
        "desk",
        instrument(lower, side_line),
    ))
}

/// Plain calls, with the entry beside the side, on a line of its own, after an
/// "Entry" label, or as a price the market has to reach. A stop line and targets
/// make it a call. An entry stated as already taken, with its stop, is a call at
/// market.
fn plain_call(lower: &str, reference: f64) -> Option<Intent> {
    let targets = targets(lower, &["tp"]);
    let side_line = lower.lines().find(|l| side_in(l).is_some()).unwrap_or("");
    let symbol = instrument(lower, side_line);
    let side_of = |stop: f64| {
        side_in(side_line)
            .map(|(s, _)| s)
            .unwrap_or(if stop > reference {
                Side::Sell
            } else {
                Side::Buy
            })
    };
    if let Some(at) = ["instant entry at", "back in at"]
        .iter()
        .filter_map(|p| word_at(lower, p))
        .min()
    {
        let rest = &lower[at..];
        let stop = stop_line(lower).or_else(|| after_label(rest, "sl"))?;
        return Some(call(
            side_of(stop),
            Vec::new(),
            Some(stop),
            targets,
            "desk",
            symbol,
        ));
    }
    let stop = stop_line(lower)?;
    if targets.is_empty() {
        return None;
    }
    let entries = entry_line(lower)
        .or_else(|| {
            let at = word_at(lower, "goes to")?;
            nums(&lower[at..]).first().map(|n| vec![n.value])
        })
        .or_else(|| {
            let (_, at) = side_in(side_line)?;
            Some(entry_from(&side_line[at..])).filter(|e| !e.is_empty())
        })
        .or_else(|| {
            // "BUY GOLD / 2603 / TP1..": the price on a line of its own.
            lower
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_digit() || c == '.'))
                .map(entry_from)
        })?;
    Some(call(
        side_of(stop),
        entries,
        Some(stop),
        targets,
        "desk",
        symbol,
    ))
}

/// An "Entry" or "Entry Zone" label, the price beside it or on the next line.
fn entry_line(lower: &str) -> Option<Vec<f64>> {
    let mut lines = lower.lines();
    while let Some(line) = lines.next() {
        let t = line.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        let Some(rest) = t
            .strip_prefix("entry zone")
            .or_else(|| t.strip_prefix("entry"))
        else {
            continue;
        };
        if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let here = entry_from(rest);
        if !here.is_empty() {
            return Some(here);
        }
        if rest.trim().trim_matches([':', '-', ' ']).is_empty() {
            return lines.next().map(entry_from).filter(|e| !e.is_empty());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::testing::{actions, nothing, open};
    use crate::model::Side;
    use crate::signals::parse::{Action, NO_INSTRUMENT};

    fn id() -> &'static str {
        "forum_zone_split"
    }

    #[test]
    fn the_headed_signal_is_taken_as_written() {
        let d = open(
            id(),
            "DESK TRADES: TRADE SIGNAL\nMarket: XAUUSD\nDirection: BUY LIMIT\nENTRY ZONE\n2725.50-2718.00\nSTOP LOSS\n2710.00\nTP1: 2738\nTP2: 2753",
            2733.0,
        );
        assert_eq!(
            (
                d.symbol.as_str(),
                d.side,
                d.entries.clone(),
                d.stop,
                d.targets.clone(),
                d.source.as_deref()
            ),
            (
                "XAUUSD",
                Some(Side::Buy),
                vec![2725.5, 2718.0],
                Some(2710.0),
                vec![2738.0, 2753.0],
                Some("desk")
            )
        );
        let d = open(
            id(),
            "DESK TRADES: TRADE SIGNAL\nMarket: gold\nDirection: SELL LIMIT\nENTRY ZONE\n2815.00 2808.50\nSTOP LOSS\n2826.85\nTP1: 2793",
            2803.0,
        );
        assert_eq!((d.entries, d.stop), (vec![2815.0, 2808.5], Some(2826.85)));
    }

    #[test]
    fn plain_calls_are_orders() {
        let d = open(
            id(),
            "BUY XAUUSD\nEntry: 2568\nTP1: 2573\nTP2: 2578\nStop Loss: 2559.50",
            2569.0,
        );
        assert_eq!(
            (
                d.symbol.as_str(),
                d.entries.clone(),
                d.stop,
                d.targets.clone(),
                d.source.as_deref()
            ),
            (
                "XAUUSD",
                vec![2568.0],
                Some(2559.5),
                vec![2573.0, 2578.0],
                Some("desk")
            )
        );
        // No market named: a question for the user, and the stop's slipped
        // hundreds are repaired.
        let d = open(
            id(),
            "Tiny instant entry at 2572, buy limits are set\n\nSL 1752",
            2572.0,
        );
        assert_eq!(
            (d.symbol.as_str(), d.side, d.stop),
            (NO_INSTRUMENT, Some(Side::Buy), Some(2552.0))
        );
    }

    #[test]
    fn heads_ups_reports_and_choices_are_nothing() {
        for text in [
            "GOLD SELL NOW 2590",
            "TP1 +45pips",
            "Hold runner at BE",
            "Optional: adjust SL down to 2553 if you want the second layer to stay",
        ] {
            assert!(nothing(id(), text, 2593.0), "{text:?}");
        }
    }

    #[test]
    fn management_words() {
        assert_eq!(
            actions(id(), "Break even here, it is not behaving"),
            vec![Action::Breakeven]
        );
        assert_eq!(
            actions(id(), "Per the voice chat, move SL to 2580"),
            vec![Action::SetStop(2580.0)]
        );
        assert_eq!(actions(id(), "Move to BE"), vec![Action::Breakeven]);
        assert_eq!(
            actions(id(), "TP1 2578\nTP2 2583\nTP3 2593"),
            vec![Action::SetTargets(vec![2578.0, 2583.0, 2593.0])]
        );
        assert_eq!(
            actions(id(), "Runner target is 2321"),
            vec![Action::SetTargets(vec![2321.0])]
        );
        // A target taken by hand: a partial each time.
        assert_eq!(
            actions(id(), "Take TP2 now, +90 pips"),
            vec![Action::PartialClose { fraction: 0.5 }]
        );
        assert_eq!(
            actions(id(), "Take TP5 now, +250 pips"),
            vec![Action::PartialClose { fraction: 0.5 }]
        );
    }
}
