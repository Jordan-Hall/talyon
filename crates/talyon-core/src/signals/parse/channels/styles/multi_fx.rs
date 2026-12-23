//! Multi-asset FX/index/crypto template style: gold, indices and bitcoin in one
//! template whose dress varies but whose lines do not: a title naming the market
//! and the side, an entry line ("En", "Entry (EN)", "Entry"), a stop line ("SL",
//! "Stop Loss (SL)") and target lines ("TPn", "Take Profit n (TPn)", "Take Profit
//! (TP)"). Prices are taken as written: these are index and bitcoin prices too, so
//! no gold shorthand and no hundreds repair. A call re-posted with a better entry
//! moves the unfilled order; it is not a second trade.

use super::*;

pub(super) struct MultiFx;

pub(super) static READER: MultiFx = MultiFx;

static TOPIC: Topic = Topic {
    order,
    words: Some(&WORDS),
    again: &[],
    layer: None,
    as_written: always,
    context: None,
};

impl ChannelReader for MultiFx {
    fn read(&self, text: &str, dialect: &Dialect, known: &str, reference: f64) -> Intent {
        TOPIC.read(text, dialect, known, reference)
    }
    fn read_layer(
        &self,
        text: &str,
        dialect: &Dialect,
        reference: f64,
    ) -> Option<(Vec<f64>, bool)> {
        TOPIC.read_layer(text, dialect, reference)
    }
    fn reprices(&self) -> bool {
        true
    }
    fn as_written(&self, _draft: &Draft) -> bool {
        true
    }
}

/// Words for a trade already on. Result posts and notes to the group are
/// reports, never instructions.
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
        "tp hit",
        "tp1 hit",
        "tp2 hit",
        "tp3 hit",
        "be hit",
        "sl hit",
        "stop loss hit",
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
    not_instructions: &["be patient", "for illustration", "not advice"],
};

/// A call is a title with a side and a named market, an entry line and at
/// least one target line. The stop is the stop line; a call posted without one is
/// read without one, for the member's own rule on calls with no stop to decide. A
/// stop or a target on the wrong side of the entry is a typo or not a call:
/// nothing is read.
fn order(lower: &str, _reference: f64) -> Option<Intent> {
    // "GER30" is another name for the German index.
    let lower = lower.replace("ger30", "ger40").replace("ger 30", "ger 40");
    let lower = lower.as_str();
    let title = lower
        .lines()
        .find(|l| side_in(l).is_some() && !crate::assistant::markets_named(l).is_empty())?;
    let (side, _) = side_in(title)?;
    let symbol = instrument(lower, title);
    if symbol == NO_INSTRUMENT {
        return None;
    }
    let entry = labelled(lower, &["entry", "en"]).into_iter().next()?;
    let targets = labelled(lower, &["take profit", "tp"]);
    if targets.is_empty() {
        return None;
    }
    let stop = stop_line(lower);
    let beyond = |p: f64| {
        if side == Side::Buy {
            p > entry
        } else {
            p < entry
        }
    };
    if stop.is_some_and(|s| beyond(s) || s == entry) || targets.iter().any(|t| !beyond(*t)) {
        return None;
    }
    Some(call(side, vec![entry], stop, targets, "primary", symbol))
}

/// The price on each line that starts with one of `labels` (after bullets and
/// emoji): the last number on the line that is not a target's own index, so
/// "Take Profit 1 (TP1): 27792" is 27792 and "TP1 2380" is 2380. "🎯 Take
/// Profit Targets:" carries none.
fn labelled(lower: &str, labels: &[&str]) -> Vec<f64> {
    let mut out = Vec::new();
    for line in lower.lines() {
        let t = line.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        let Some(label) = labels.iter().find(|l| t.starts_with(**l)) else {
            continue;
        };
        let rest = &t[label.len()..];
        // "enter", "tprofit": another word, not the label; "Take Profits:" is the label.
        let rest = rest
            .strip_prefix('s')
            .filter(|r| !r.starts_with(|c: char| c.is_ascii_alphabetic()))
            .unwrap_or(rest);
        if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let ns = nums(rest);
        if let Some(n) = ns.last().filter(|n| {
            n.digits > 1 && !is_pips(rest, n) && !rest[n.end..].trim_start().starts_with("pt")
        }) {
            out.push(n.value);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::testing::{actions, dialect, nothing, open};
    use crate::model::Side;
    use crate::signals::parse::Action;

    const STYLE: &str = "forum_multi_fx";

    fn read(text: &str) -> (String, Option<Side>, Vec<f64>, Option<f64>, Vec<f64>) {
        let d = open(STYLE, text, 0.0);
        assert_eq!(d.source.as_deref(), Some("primary"));
        (d.symbol, d.side, d.entries, d.stop, d.targets)
    }

    #[test]
    fn every_dress_of_the_template_is_one_call() {
        assert_eq!(
            read("Gold buy\nEn: 2340\nSl: 2321\nTp1: 2380\nTp2: 2403\n\nSize it sensibly"),
            (
                "XAUUSD".into(),
                Some(Side::Buy),
                vec![2340.0],
                Some(2321.0),
                vec![2380.0, 2403.0]
            )
        );
        assert_eq!(
            read("SELL NASDAQ\nEN 26205\nSL 26670\nTP1 25362"),
            (
                "NAS100".into(),
                Some(Side::Sell),
                vec![26205.0],
                Some(26670.0),
                vec![25362.0]
            )
        );
        assert_eq!(
            read("XAUUSD SELL idea\nENTRY 2295\nSL 2327\nTP1 2263\nTP2 2241\nTP3 2213"),
            (
                "XAUUSD".into(),
                Some(Side::Sell),
                vec![2295.0],
                Some(2327.0),
                vec![2263.0, 2241.0, 2213.0]
            )
        );
        assert_eq!(
            read(
                "NASDAQ plan: SELL\nEntry (EN): 26530\nStop Loss (SL): 26686\nTake Profit Targets:\n- TP1: 26196\n- TP2: 25792\n- TP3: 25364\nKeep the size modest."
            ),
            (
                "NAS100".into(),
                Some(Side::Sell),
                vec![26530.0],
                Some(26686.0),
                vec![26196.0, 25792.0, 25364.0]
            )
        );
        assert_eq!(
            read(
                "BTCUSD SELL\nEntry: 59821\nStop Loss (SL): 60057\nTP1: 59411\nTP2: 59138\nStop chasing, plan first."
            ),
            (
                "BTCUSD".into(),
                Some(Side::Sell),
                vec![59821.0],
                Some(60057.0),
                vec![59411.0, 59138.0]
            )
        );
        assert_eq!(
            read(
                "XAUUSD - SELL\nDirection: SELL\nEntry: 2392\nStop Loss (SL): 2417\nTake Profit Targets:\n- TP1: 2339\n- TP2: 2277\nStay patient."
            ),
            (
                "XAUUSD".into(),
                Some(Side::Sell),
                vec![2392.0],
                Some(2417.0),
                vec![2339.0, 2277.0]
            )
        );
        // "Secure profits" in the footer is part of the call, not a partial.
        assert_eq!(
            read(
                "BUY XAUUSD\nEntry: 2350\nStop Loss: 2333\nTake Profit Levels:\n- TP1: 2377\n- TP2: 2390\n- TP3: 2411\nSecure profits step by step."
            ),
            (
                "XAUUSD".into(),
                Some(Side::Buy),
                vec![2350.0],
                Some(2333.0),
                vec![2377.0, 2390.0, 2411.0]
            )
        );
        assert_eq!(
            read(
                "NASDAQ BUY\nEntry (EN): 27922\nStop Loss (SL): 27767\nTake Profit 1 (TP1): 28162\nTake Profit 2 (TP2): 28589"
            ),
            (
                "NAS100".into(),
                Some(Side::Buy),
                vec![27922.0],
                Some(27767.0),
                vec![28162.0, 28589.0]
            )
        );
        assert_eq!(
            read(
                "GER30 BUY idea\nEntry (EN): 26244\nStop Loss (SL): 26091\nTP1: 26514\nTP2: 26780\nTP3: 26977\nSecure partial profits along the way."
            ),
            (
                "GER40".into(),
                Some(Side::Buy),
                vec![26244.0],
                Some(26091.0),
                vec![26514.0, 26780.0, 26977.0]
            )
        );
        assert_eq!(
            read(
                "GOLD BUY idea\nEntry (EN): 2355\nStop Loss (SL): 2343\nTake Profit (TP): 2410\nNews is due, so trade smaller."
            ),
            (
                "XAUUSD".into(),
                Some(Side::Buy),
                vec![2355.0],
                Some(2343.0),
                vec![2410.0]
            )
        );
        assert_eq!(
            read(
                "GOLD BUY idea\nEntry (EN): 2458\nStop Loss (SL): 2415\nTake Profits:\nTP1: 2571\nTP2: 2688\nDirection: BUY"
            ),
            (
                "XAUUSD".into(),
                Some(Side::Buy),
                vec![2458.0],
                Some(2415.0),
                vec![2571.0, 2688.0]
            )
        );
    }

    #[test]
    fn a_call_without_a_stop_is_read_without_one() {
        assert_eq!(
            read(
                "GER30 BUY\nDirection: BUY\nEntry (EN): 26326\nTake Profit Levels:\nTP1: 26514\nTP2: 26783\nTP3: 26977\nUse a suitable stop loss for your account."
            ),
            (
                "GER40".into(),
                Some(Side::Buy),
                vec![26326.0],
                None,
                vec![26514.0, 26783.0, 26977.0]
            )
        );
    }

    #[test]
    fn reports_lessons_and_chat_are_not_calls_or_instructions() {
        for text in [
            "+150points\n\nThe last loss is made back",
            "+80pts then SL Hit\n\n-120pts",
            "TP HIT\n\n+250PIPS",
            "+350pts since entry",
            "+900PIP SINCE THE ENTRY, FOR ILLUSTRATION ONLY",
            "Hello all",
            "STOP LOSS 26084",
            "Your platform may list the Nasdaq as US100. Try a small size first and check the stop distance before you commit.",
            "+70pips\n\nFor illustration: risk the same share whatever the stop distance",
            "Apologies if updates lag, watching the open trade comes before typing about a stop loss hit.",
            // A stop on the wrong side of the entry is not taken.
            "GOLD BUY SIGNAL\nEntry: 2355\nStop Loss: 2403\nTP1: 2410",
            // No market named.
            "BUY SIGNAL\nEntry: 2355\nStop Loss: 2343\nTP1: 2410",
        ] {
            assert!(nothing(STYLE, text, 2353.0), "{text:?}");
        }
    }

    #[test]
    fn management_is_followed_and_a_repost_moves_the_order() {
        assert!(actions(STYLE, "Close this").contains(&Action::CloseAll));
        assert_eq!(actions(STYLE, "Move SL to BE"), vec![Action::Breakeven]);
        assert!(crate::signals::parse::reprices_dialect(&dialect(STYLE)));
        assert!(!crate::signals::parse::reprices_dialect(&dialect(
            "forum_watch"
        )));
    }
}
