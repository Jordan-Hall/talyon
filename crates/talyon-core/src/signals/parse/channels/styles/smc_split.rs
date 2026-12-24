//! Zone-split template style: a "DIRECTION BUY/SELL" block with an entry range,
//! a stop and numbered targets, sometimes headed "BUY LIMIT". A one-line "gold
//! buy/sell now <price>" before the block is the entry itself: a market call on
//! no stop yet, which the engine takes on the topic's default stop and the block
//! completes with its stop and targets. A "Re enter" reply to a call is that call
//! again (`Intent::Again`): the engine looks the call up by the reply, never as
//! the topic's last call.

use super::*;

pub(super) static READER: Topic = Topic {
    order,
    words: Some(&WORDS),
    again: &[
        "re enter",
        "re-enter",
        "reenter",
        "re enter again",
        "re-enter again",
        "reenter again",
    ],
    layer: None,
    as_written: never,
    context: None,
};

/// Management words: close, take a partial, set breakeven at the entry or at
/// the limit of the range, a price after "be at".
const WORDS: Words = Words {
    close_starts: &["close"],
    not_close_starts: &["close to", "close partial"],
    closing_starts: &["closing"],
    closing: &["close trade", "close this", "close it"],
    closing_lines: &[],
    closed: &["i closed"],
    some: &[],
    at_entry: &[],
    at_be: &[],
    partial: &["take partial", "partial here", "take full partial"],
    take_pips_partial: true,
    reported: &["be hit", "hit be"],
    breakeven: &[
        "set be",
        "set breakeven",
        "be at entry",
        "go for breakeven",
        "risk free",
        "sl to be",
        "be to entry",
        "sl to break even",
        "sl. to be",
        "set your breakeven",
        "set your beat breakeven",
    ],
    breakeven_limit: &[
        "be at lower",
        "be at upper",
        "be at limit",
        "breakeven is limit",
        "breakeven is at limit",
        "sl to limit",
    ],
    bare_breakeven: false,
    breakeven_at_price: true,
    stop_verbs: &["move", "set"],
    cancel: &["not valid", "cancel"],
    pull_pending: &[],
    pull_alone: &[],
    breakeven_from: &[],
    keep: &[],
    stop_is: &["sl should be", "update sl at", "update sl to"],
    target_is: &[],
    targets_alone: false,
    not_instructions: &[],
};

fn order(lower: &str, _reference: f64) -> Option<Intent> {
    if lower.contains("direction") && lower.contains("entry") {
        return premium(lower);
    }
    teaser(lower)
}

/// The one-line call: in at market on the topic's default stop; the block that
/// follows completes the same trade (the engine's bare call). Only the whole
/// post in that shape: the same words followed by a result are not one.
fn teaser(lower: &str) -> Option<Intent> {
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != ':')
        .filter(|w| !w.is_empty())
        .collect();
    let rest = match words.first() {
        Some(&("gold" | "xau" | "xauusd")) => &words[1..],
        _ => &words[..],
    };
    let [side, now, price] = rest else {
        return None;
    };
    let side = match *side {
        "buy" => Side::Buy,
        "sell" => Side::Sell,
        _ => return None,
    };
    let priced = price
        .split(':')
        .next()
        .is_some_and(|p| p.len() == 4 && p.chars().all(|c| c.is_ascii_digit()));
    (*now == "now" && priced).then(|| call(side, Vec::new(), None, Vec::new(), "premium", "XAUUSD"))
}

/// The block: direction line, "Entry:" range, "SL:", "TPn:" lines.
fn premium(lower: &str) -> Option<Intent> {
    let line = lower.lines().find(|l| l.contains("direction"))?;
    let (side, _) = side_in(line)?;
    let at = word_at(lower, "entry")?;
    let entries = entry_from(lower[at + 5..].lines().next().unwrap_or(""));
    Some(call(
        side,
        entries,
        after_label(lower, "sl"),
        targets(lower, &["tp"]),
        "premium",
        instrument(lower, line),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::testing::{actions, open};
    use crate::model::Side;
    use crate::signals::parse::{Action, Intent, read};

    fn id() -> &'static str {
        "forum_smc_split"
    }

    #[test]
    fn the_direction_block() {
        let d = open(
            id(),
            "Direction: BUY\u{a0}XAU/USD\nEntry: 2896_2891\nSL: 2886\nTP1: 2899\nTP2: 2903\nTP6: 2928\nProtect the trade as targets fill.",
            2896.0,
        );
        assert_eq!(
            (
                d.symbol.as_str(),
                d.side,
                d.entries.clone(),
                d.stop,
                d.targets.clone()
            ),
            (
                "XAUUSD",
                Some(Side::Buy),
                vec![2896.0, 2891.0],
                Some(2886.0),
                vec![2899.0, 2903.0, 2928.0]
            )
        );
    }

    #[test]
    fn management_words() {
        assert_eq!(
            actions(id(), "Set BE at entry now"),
            vec![Action::Breakeven]
        );
        assert_eq!(
            actions(id(), "Take partial at +40 pips and set BE at lower limit"),
            vec![
                Action::PartialClose { fraction: 0.5 },
                Action::BreakevenAtLimit
            ]
        );
        // "Risk free" in the same post says what that made it.
        assert_eq!(
            actions(id(), "Take partial, set BE at limit\nNow risk free"),
            vec![
                Action::PartialClose { fraction: 0.5 },
                Action::BreakevenAtLimit
            ]
        );
        assert_eq!(
            actions(id(), "Check the breakeven is at limit"),
            vec![Action::BreakevenAtLimit]
        );
        assert_eq!(actions(id(), "Close trade"), vec![Action::CloseAll]);
        assert_eq!(actions(id(), "This one is not valid"), vec![Action::Cancel]);
        assert_eq!(
            actions(id(), "SL should be 83"),
            vec![Action::SetStop(2783.0)]
        );
    }

    #[test]
    fn stop_and_breakeven_words_as_he_types_them() {
        assert_eq!(
            actions(id(), "Update sl at 2830"),
            vec![Action::SetStop(2830.0)]
        );
        for text in [
            "Set your breakeven hold it",
            "SET YOUR BEAT BREAKEVEN",
            "Running 60 pips move sl. To be",
        ] {
            assert_eq!(actions(id(), text), vec![Action::Breakeven], "{text:?}");
        }
        assert_eq!(
            actions(id(), "Take partial move sl to limit"),
            vec![
                Action::PartialClose { fraction: 0.5 },
                Action::BreakevenAtLimit
            ]
        );
        let d = super::super::testing::dialect(id());
        for text in ["Parameter updated", "40 pips sl required"] {
            assert_eq!(
                read(-1001, text, &d, "XAUUSD", 2813.0),
                Intent::None,
                "{text:?}"
            );
        }
    }

    /// The one-line call is in at market, on the topic's default stop until
    /// the block gives its own.
    #[test]
    fn the_one_line_call_is_a_market_call_on_no_stop_yet() {
        for (text, side) in [
            ("GOLD BUY NOW 2903", Side::Buy),
            ("Gold buy now 2905", Side::Buy),
            ("GOLD SELL.NOW 2905", Side::Sell),
            ("GOLD SELL NOW 2910:50", Side::Sell),
        ] {
            let d = open(id(), text, 2904.0);
            assert_eq!(
                (
                    d.side,
                    d.market,
                    d.stop,
                    d.targets.is_empty(),
                    d.source.as_deref(),
                    d.symbol.as_str()
                ),
                (Some(side), true, None, true, Some("premium"), "XAUUSD"),
                "{text:?}"
            );
        }
        // Talk about price, a result or a target is not that call.
        let d = super::super::testing::dialect(id());
        for text in [
            "Gold is now at 2905, everyone",
            "TP2 HIT 2905 NOW",
            "GOLD BUY NOW 2905 hit TP1 +25 pips",
            "Buy now only if you are not in",
        ] {
            assert!(
                !matches!(read(-1001, text, &d, "XAUUSD", 2904.0), Intent::Open(_)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn re_enter_is_the_call_it_answers_again() {
        let d = super::super::testing::dialect(id());
        for text in ["Re enter", "Re enter again", "Reenter"] {
            assert_eq!(
                read(-1001, text, &d, "XAUUSD", 2893.0),
                Intent::Again,
                "{text:?}"
            );
        }
    }
}
