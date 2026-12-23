//! Swing template style: a headed "Personal Trade Idea" with side and market,
//! an entry range, "Stop Loss" and numbered targets.
//!
//! A short split call (side and price, then the stop) is a heads-up: the full
//! idea follows as a reply, so the two are one trade and the idea is the order. A
//! split call marked "hedge" makes the idea that follows it a hedge even when the
//! idea itself does not say so, and one marked "half risk" makes it half the size;
//! that is what this reader keeps between messages.

use super::*;

pub(super) static READER: Topic = Topic {
    order,
    words: Some(&WORDS),
    again: &[],
    layer: None,
    as_written: never,
    context: Some(split_context),
};

/// Management words: close half, out at entry, cutting it, breakeven at a
/// price, risk free from a price, trail the stop, a bare "BE".
const WORDS: Words = Words {
    close_starts: &["close"],
    not_close_starts: &["close to", "close partial"],
    closing_starts: &["closing"],
    closing: &["close this", "i'm closing", "im closing", "cutting this"],
    closing_lines: &[],
    closed: &["out @ entry", "out at entry", "close @ entry"],
    some: &["original", "worst", "half", "50%"],
    at_entry: &["@ be", "@ breakeven", "@ entry", "at entry"],
    at_be: &["at be", "at breakeven"],
    partial: &[
        "take partial",
        "take a partial",
        "take more partial",
        "secure partial",
        "partials can be taken",
        "partial can be taken",
        "partial here",
        "partials can be secured",
        "taking out half",
        "by closing half",
        "by closing 50%",
    ],
    take_pips_partial: false,
    reported: &[
        "be hit",
        "out at",
        "then be",
        "then breakeven",
        "stopped at",
        "tapped at",
        "back at be",
        "half the position at breakeven",
    ],
    breakeven: &[
        "risk free",
        "sl to be",
        "at be",
        "at breakeven",
        "breakeven if",
    ],
    breakeven_limit: &[],
    bare_breakeven: true,
    breakeven_at_price: false,
    stop_verbs: &[
        "move",
        "moving",
        "change",
        "trail",
        "trailing",
        "tighten",
        "tightening",
        "set",
        "putting",
    ],
    cancel: &["cancel"],
    pull_pending: &[],
    pull_alone: &[],
    breakeven_from: &["risk free from", "be @"],
    keep: &["hold with breakeven"],
    stop_is: &[],
    target_is: &[],
    targets_alone: false,
    not_instructions: &["for example", "if you'd prefer"],
};

fn order(lower: &str, _reference: f64) -> Option<Intent> {
    if lower.contains("personal trade idea") {
        return idea(lower);
    }
    None
}

/// The headed idea: side on the heading, "Entry:", "Stop Loss:", "TPn:".
fn idea(lower: &str) -> Option<Intent> {
    let head = lower.lines().find(|l| l.contains("personal trade idea"))?;
    let (side, _) = side_in(head)?;
    let at = word_at(lower, "entry")?;
    // The entry and the stop can share a line.
    let entry = lower[at + 5..].lines().next().unwrap_or("");
    let entries = entry_from(entry.split("stop").next().unwrap_or(entry));
    let stop = after_label(lower, "stop loss");
    let read = call(
        side,
        entries,
        stop,
        targets(&lower.replace(" • ", "\n• "), &["tp"]),
        "personal",
        instrument(lower, head),
    );
    match read {
        // Said with the split call and put under the idea by `split_context`.
        Intent::Open(d) if lower.lines().last() == Some(HALF_RISK) => Some(Intent::Open(Draft {
            size_multiple: 0.5,
            ..d
        })),
        other => Some(other),
    }
}

const HALF_RISK: &str = "half risk";

/// A split call or a heads-up: a side and a price on a line or two, with no
/// targets and no symbol.
fn split_call(lower: &str) -> bool {
    lower.len() < 100
        && !lower.contains("xauusd")
        && !lower.contains("gold")
        && word_at(lower, "tp").is_none()
        && side_in(lower).is_some()
        && !nums(lower).is_empty()
}

/// A split call marked "hedge" makes the idea posted after it a hedge: not
/// taken, whatever the idea says. Any other split call clears it, and it lasts
/// ten minutes. "Half risk", in the split call or just after it, is the idea's
/// size in the same way; said of a trade already on, it is not.
fn split_context(lower: &str, at: i64, context: &mut Context) -> InContext {
    const WINDOW: i64 = 10 * 60;
    /// How soon after the split call "half risk" is still said of it.
    const JUST_AFTER: i64 = 2 * 60;
    if lower.contains("personal trade idea") {
        let hedged = context.skip > 0 && at <= context.skip_until;
        context.skip = 0;
        if hedged {
            context.skipped_at = at;
            return InContext::Skip;
        }
        // The split call is answered: what follows is about the trade itself.
        // The size stays for the same idea posted again.
        context.split_at = 0;
        if at <= context.half_until {
            return InContext::ReadAs {
                text: format!("{lower}\n{HALF_RISK}"),
                replaces: false,
            };
        }
        return InContext::AsWritten;
    }
    let half = lower.contains(HALF_RISK);
    if split_call(lower) {
        context.split_at = at;
        context.half_until = if half { at + WINDOW } else { 0 };
        if lower.contains("hedg") {
            context.skip = 1;
            context.skip_until = at + WINDOW;
        } else {
            context.skip = 0;
        }
    } else if half && context.split_at > 0 && at - context.split_at <= JUST_AFTER {
        context.half_until = at + WINDOW;
    }
    InContext::AsWritten
}

#[cfg(test)]
mod tests {
    use super::super::testing::{actions, nothing, open};
    use super::READER;
    use crate::model::Side;
    use crate::signals::parse::channels::ChannelReader;
    use crate::signals::parse::{Action, Context, Dialect, InContext};

    fn id() -> &'static str {
        "forum_ema_swing"
    }

    #[test]
    fn trade_ideas_name_their_market() {
        let d = open(
            id(),
            "SELL XAUUSD \u{2014} Personal Trade Idea\nShared for information only.\nEntry: 2890.5\u{2013}2894.5\nStop Loss: 2896.5\nTP1: 2888.5\nTP7: OPEN",
            2891.0,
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
                Some(Side::Sell),
                vec![2890.5, 2894.5],
                Some(2896.5),
                vec![2888.5]
            )
        );
        // Oil is oil, never gold.
        let d = open(
            id(),
            "BUY OIL | Personal Trade Idea\nEntry: 61.40\u{2013}61.20\nStop Loss: 61.00\nTP1: 61.70",
            2813.0,
        );
        assert_eq!(d.symbol.as_str(), "USOIL");
    }

    #[test]
    fn management_words() {
        assert_eq!(
            actions(id(), "Tightening the stop loss to 79 now (35 pips)"),
            vec![Action::SetStop(2779.0)]
        );
        assert_eq!(
            actions(id(), "+30 pips on TP1, risk free from 98.29"),
            vec![Action::Breakeven, Action::SetStop(2798.29)]
        );
        assert_eq!(
            actions(id(), "Closing half now"),
            vec![Action::PartialClose { fraction: 0.5 }]
        );
        assert_eq!(
            actions(
                id(),
                "I'm out at entry. If your fill is lower, hold with breakeven"
            ),
            vec![Action::Breakeven]
        );
        // Half out where it was bought; the other half keeps its stop.
        assert_eq!(
            actions(
                id(),
                "I was late again, taking out half the position at breakeven"
            ),
            vec![Action::PartialClose { fraction: 0.5 }]
        );
        for text in [
            "With a lower fill you could, for example, leave it all on risk free",
            "Make it risk free if you\u{2019}d prefer, I have exited",
            "out @ BE",
            "+60 then BE",
        ] {
            assert!(nothing(id(), text, 2813.0), "{text:?}");
        }
    }

    #[test]
    fn cutting_the_risk_of_a_trade_already_on_closes_half() {
        assert_eq!(
            actions(
                id(),
                "Make this half risk by closing 50% now in small profit"
            ),
            vec![Action::PartialClose { fraction: 0.5 }]
        );
        assert_eq!(
            actions(id(), "Closing 50% at entry to reduce risk"),
            vec![Action::PartialClose { fraction: 0.5 }, Action::Breakeven]
        );
        assert!(nothing(id(), "Tapped at breakeven", 2813.0));
    }

    /// The size of the idea read after `before`, each post five seconds after the last.
    fn size_after(before: &[&str]) -> f64 {
        let d = Dialect {
            reader: Some(id().into()),
            ..Default::default()
        };
        let mut c = Context::default();
        let mut at = 1_000;
        for text in before {
            READER.in_context(text, &d, "XAUUSD", 2863.0, at, &mut c);
            at += 5;
        }
        let idea = "SELL XAUUSD \u{2014} Personal Trade Idea\nEntry: 2864\u{2013}2868\nStop Loss: 2870\nTP1: 2862";
        let text = match READER.in_context(idea, &d, "XAUUSD", 2863.0, at + 60, &mut c) {
            InContext::ReadAs { text, replaces } => {
                assert!(!replaces);
                text
            }
            _ => idea.to_string(),
        };
        let read = open(id(), &text, 2863.0);
        assert_eq!((read.stop, read.entries.len()), (Some(2870.0), 2));
        read.size_multiple
    }

    #[test]
    fn half_risk_said_with_the_split_call_is_the_ideas_size() {
        for before in [
            &["Sell 2864 half risk", "SL 2870"][..],
            &["Half risk sell 2864", "SL 2870"],
            &["Sell 2864", "Half risk", "SL 2870"],
            &[
                "Sell 2864",
                "SL 2870",
                "risky trade hence half risk to protect the day",
            ],
        ] {
            assert_eq!(size_after(before), 0.5, "{before:?}");
        }
        for before in [
            &["Sell 2864", "SL 2870"][..],
            &["Half risk on this position now", "Sell 2864", "SL 2870"],
            &["-10 pips loss (20 but at half risk)"],
            &["Buy 2860 half risk", "SL 2854", "Sell 2864", "SL 2870"],
        ] {
            assert_eq!(size_after(before), 1.0, "{before:?}");
        }
    }

    #[test]
    fn the_idea_after_a_hedge_split_call_is_a_hedge() {
        let mut c = Context::default();
        let d = Dialect::default();
        let idea = "SELL XAUUSD \u{2014} Personal Trade Idea\nEntry: 2864\u{2013}2868\nStop Loss: 2870\nTP1: 2862";
        assert_eq!(
            READER.in_context("Sell hedge 2864", &d, "XAUUSD", 2863.0, 1_000, &mut c),
            InContext::AsWritten
        );
        assert_eq!(
            READER.in_context("SL 2870", &d, "XAUUSD", 2863.0, 1_010, &mut c),
            InContext::AsWritten
        );
        assert_eq!(
            READER.in_context(idea, &d, "XAUUSD", 2863.0, 1_060, &mut c),
            InContext::Skip
        );
        assert_eq!(
            READER.in_context("Sell 2864", &d, "XAUUSD", 2863.0, 2_000, &mut c),
            InContext::AsWritten
        );
        assert_eq!(
            READER.in_context(idea, &d, "XAUUSD", 2863.0, 2_060, &mut c),
            InContext::AsWritten
        );
        READER.in_context("Buy hedge 2865", &d, "XAUUSD", 2863.0, 3_000, &mut c);
        assert_eq!(
            READER.in_context(idea, &d, "XAUUSD", 2863.0, 3_000 + 3_600, &mut c),
            InContext::AsWritten
        );
    }
}
