//! Gold zone template style: side, market and entry on one line, then a stop
//! line and target lines. The entry may be a pair in shorthand. A bitcoin call
//! uses the same shape. A call that names no symbol names no market.
//!
//! Layers: one entry, and a second only when a later post says so (a layer
//! price, a layer range, or "layer here" for at market), or when the call itself
//! carries a "layered entry" line.

use super::*;

pub(super) static READER: Topic = Topic {
    order,
    words: Some(&WORDS),
    again: &[],
    layer: Some(layer),
    as_written: never,
    context: None,
};

/// Management words: close, close the worst entries, breakeven, risk free, a
/// bare "BE".
const WORDS: Words = Words {
    close_starts: &["close"],
    not_close_starts: &["close to", "close partial"],
    closing_starts: &["closing"],
    closing: &["close this", "close worst"],
    closing_lines: &["close worst", "close original"],
    closed: &["i am now out"],
    some: &["original", "worst"],
    at_entry: &["overall breakeven"],
    at_be: &["at be", "at breakeven"],
    partial: &["take a partial", "take some partial", "secure some profit"],
    take_pips_partial: false,
    reported: &[
        "be hit",
        "out at",
        "then be",
        "didn't set",
        "didn't go",
        "profit secured",
    ],
    breakeven: &[
        "set breakeven",
        "go breakeven",
        "risk free",
        "breakeven if you wish",
        "at be",
        "at breakeven",
        "breakeven if",
        "go be",
        "breakeven this",
        "pips breakeven",
        "and breakeven",
        "breakeven now",
        "breakeven early",
        "breakeven team",
        "breakeven stay safe",
        "stay safe be",
        "let's breakeven",
        "break even if",
    ],
    breakeven_limit: &[],
    bare_breakeven: true,
    breakeven_at_price: false,
    stop_verbs: &["move", "moving", "change", "extend", "set"],
    cancel: &["cancel"],
    pull_pending: &["delete limit", "delete the limit"],
    pull_alone: &["delete", "deleted", "cancelled", "canceled"],
    breakeven_from: &[],
    keep: &[],
    stop_is: &[],
    target_is: &[],
    targets_alone: false,
    not_instructions: &[],
};

/// A call: one naming its market with a side, or one with a side or "entry
/// here" and a stop line and a target line.
fn order(lower: &str, _reference: f64) -> Option<Intent> {
    // "High riskSell xauusd 3742": the side run into the word before it.
    let split = lower
        .replace("risksell", "risk sell")
        .replace("riskbuy", "risk buy");
    let lower = split.as_str();
    let named = !crate::assistant::markets_named(lower).is_empty();
    if named && side_in(lower).is_some() {
        return call_of(lower);
    }
    if line_starts(lower, "sl")
        && line_starts(lower, "tp")
        && (side_in(lower).is_some()
            || lower.contains("entry here")
            || lower.contains("entry again"))
    {
        return call_of(lower);
    }
    None
}

/// A stop line makes it a call; without one it is a heads-up.
fn call_of(lower: &str) -> Option<Intent> {
    let stop = lower.lines().find_map(|l| {
        let t = l.trim_start();
        (t.starts_with("sl") && !t[2..].starts_with(|c: char| c.is_ascii_alphabetic()))
            .then(|| nums(t).first().map(|n| n.value))
            .flatten()
    })?;
    let targets = targets(lower, &["tp"]);
    let side_line = lower.lines().find(|l| side_in(l).is_some()).unwrap_or("");
    let symbol = instrument(lower, side_line);
    // Bitcoin: at market when it says "now", otherwise a price or a zone. A
    // target that lost a digit is read as the one meant.
    if symbol == "BTCUSD" {
        let (side, at) = side_in(side_line)?;
        let scale = |t: f64| {
            if t * 10.0 > stop * 0.8 && t * 10.0 < stop * 1.25 {
                t * 10.0
            } else {
                t
            }
        };
        let targets: Vec<f64> = targets.into_iter().map(scale).collect();
        let entries = if word_at(side_line, "now").is_some() {
            Vec::new()
        } else {
            entry_from(&side_line[at..])
        };
        return Some(call(side, entries, Some(stop), targets, "primary", symbol));
    }
    let line = lower.lines().find(|l| {
        !l.trim_start().starts_with("sl")
            && !l.trim_start().starts_with("tp")
            && !nums(l).is_empty()
    })?;
    let mut entries = entry_from(line);
    let first = *entries.first()?;
    let side = match side_in(line).or_else(|| lower.lines().find_map(side_in)) {
        Some((s, _)) => s,
        // No side word ("small entry here"): the stop says which side.
        None if stop > first => Side::Sell,
        None => Side::Buy,
    };
    // A "layered entry" line in the call is a second entry, on the same stop and
    // targets. One on or past the stop is not taken.
    let layered = (entries.len() == 1)
        .then(|| {
            lower
                .lines()
                .find(|l| l.trim_start().starts_with("layered entry"))
                .and_then(|l| nums(l).first().map(|n| price(n, first)))
        })
        .flatten()
        .filter(|l| (l - stop) * side.sign() > 0.0 && (*l - first).abs() > 1e-9);
    if let Some(l) = layered {
        entries.push(l);
    }
    match call(side, entries, Some(stop), targets, "primary", symbol) {
        // Two named entries, not a zone to cut.
        Intent::Open(d) if layered.is_some() => Some(Intent::Open(Draft {
            entry_is_range: false,
            ..d
        })),
        other => Some(other),
    }
}

/// Layer calls: "layer here", "layering here", "and layer", "layer is",
/// "layer between", with a price or a pair, or none for at market. A full call
/// is an order, and a report about a layer already on is neither.
fn called_layer(lower: &str, reference: f64) -> Option<(Vec<f64>, bool)> {
    if lower.contains("xauusd") || lower.lines().any(|l| l.trim_start().starts_with("sl ")) {
        return None;
    }
    const SAID: &[&str] = &[
        "layer here",
        "layering here",
        "layer between",
        "layer is",
        "and layer",
    ];
    let at = SAID.iter().filter_map(|p| word_at(lower, p)).min()?;
    let rest = &lower[at..];
    if !nums(rest).iter().any(|n| !is_pips(rest, n)) {
        // "Layer here" with no price: now, at market.
        return rest.starts_with("layer here").then(|| (Vec::new(), false));
    }
    layer_at(lower, at, reference, &["/", "-", "_"])
}

/// A layer on a call already on: an "add entry" or "adding an entry" post
/// (which may move the stop too), or one of the layer calls.
fn layer(lower: &str, reference: f64) -> Option<(Vec<f64>, bool)> {
    match [
        "add entry",
        "add an entry",
        "adding an entry",
        "adding entry",
    ]
    .iter()
    .filter_map(|p| lower.find(p))
    .min()
    {
        Some(at) => {
            let rest = &lower[at..];
            let cut = rest.split(" and ").next().unwrap_or(rest).len();
            layer_at(&lower[..at + cut], at, reference, &["/"])
        }
        None => called_layer(lower, reference),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{actions, nothing, open};
    use super::READER;
    use crate::model::Side;
    use crate::signals::parse::channels::ChannelReader;
    use crate::signals::parse::{Action, Dialect, Intent, NO_INSTRUMENT, read};

    fn id() -> &'static str {
        "forum_zone_xau"
    }

    #[test]
    fn a_call_names_its_market() {
        let d = open(
            id(),
            "XAUUSD buy 2861/60\nSl 2854\nTP 2864\nTP OPEN",
            2861.0,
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
                vec![2861.0, 2860.0],
                Some(2854.0),
                vec![2864.0],
                Some("primary")
            )
        );
        // Bitcoin is bitcoin, never gold: the target that lost a digit is made whole.
        let d = open(
            id(),
            "BTC USD buy now\nTp 91700\nTp 9200\nTp 95000\nSl 90900",
            2813.0,
        );
        assert_eq!(
            (d.symbol.as_str(), d.side, d.stop, d.targets.clone()),
            (
                "BTCUSD",
                Some(Side::Buy),
                Some(90900.0),
                vec![91700.0, 92000.0, 95000.0]
            )
        );
        // No market named: a question for the user, not gold.
        let d = open(id(), "Buy limit 2780\nSl 2772\nTP 2783\nTP 2789", 2781.0);
        assert_eq!(
            (d.symbol.as_str(), d.entries.clone()),
            (NO_INSTRUMENT, vec![2780.0])
        );
    }

    #[test]
    fn heads_ups_hedges_and_results_are_not_orders() {
        for text in [
            "Gold buy now 2905",
            "Buy xauusd 2892",
            "Buy 2904",
            "SL 2898",
            "Hedge buy 2883 SL 2877",
            "Hedge only: sell xauusd 2897\nTp 2892\nSl 2901",
            "TP1 HIT \u{1f525}",
            "+35 pips",
            "out @ BE",
            "+60 then BE",
            "BE HIT",
            "Out at breakeven, nice one",
        ] {
            assert!(nothing(id(), text, 2893.0), "{text:?}");
        }
    }

    #[test]
    fn management_words() {
        assert_eq!(
            actions(id(), "Close this one at breakeven"),
            vec![Action::Breakeven]
        );
        assert_eq!(
            actions(id(), "Move Sl to 21"),
            vec![Action::SetStop(2821.0)]
        );
        assert_eq!(
            actions(id(), "Move Sl by 15 pips to 2908.3"),
            vec![Action::SetStop(2908.3)]
        );
        assert_eq!(
            actions(id(), "SL updated:\n2893"),
            vec![Action::SetStop(2893.0)]
        );
    }

    #[test]
    fn breakeven_and_pulled_limits_are_told_from_results() {
        for text in [
            "Breakeven now!",
            "Breakeven early! keep what you have",
            "Breakeven team",
            "Breakeven stay safe",
            "Stay safe be",
            "Let\u{2019}s breakeven, missed tp by 10 pips",
            "Break even if TP1 did not fill for you",
        ] {
            assert_eq!(actions(id(), text), vec![Action::Breakeven], "{text:?}");
        }
        for text in ["Delete limit", "Delete", "Cancelled"] {
            assert_eq!(actions(id(), text), vec![Action::CancelPending], "{text:?}");
        }
        for text in [
            "Breakeven missed tp by 10 pips",
            "Breakeven tapped",
            "Tapped out at be",
            "Those that didn\u{2019}t go breakeven here, TP1 has been hit",
            "Stream cancelled tonight",
            "I will delete old posts later",
        ] {
            assert_eq!(
                read(
                    -1001,
                    text,
                    &super::super::testing::dialect(id()),
                    "XAUUSD",
                    2813.0
                ),
                Intent::None,
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_side_run_into_the_word_before_it_is_still_a_call() {
        let d = open(
            id(),
            "High riskSell xauusd 2942\n\nSl 2950\n\nTP 2937\nTP 2932",
            2942.0,
        );
        assert_eq!(
            (d.side, d.entries.clone(), d.stop),
            (Some(Side::Sell), vec![2942.0], Some(2950.0))
        );
    }

    #[test]
    fn layers_are_only_those_called() {
        let d = Dialect::default();
        assert_eq!(
            READER.read_layer("Add entry at 2904/05", &d, 2903.0),
            Some((vec![2904.0, 2905.0], true))
        );
        assert_eq!(
            READER.read_layer("Adding an entry now 60/61 and moving Sl to 66", &d, 2758.0),
            Some((vec![2760.0, 2761.0], true))
        );
        assert_eq!(
            READER.read_layer("Layer here at 2871", &d, 2873.0),
            Some((vec![2871.0], false))
        );
        assert_eq!(
            READER.read_layer("And layer 2713-2712 too", &d, 2716.0),
            Some((vec![2713.0, 2712.0], true))
        );
        assert_eq!(
            READER.read_layer("Layer here if your risk allows", &d, 2883.0),
            Some((vec![], false)),
            "at market"
        );
        assert_eq!(
            READER.read_layer("Move Sl to 81, then layer between 85/83", &d, 2887.0),
            Some((vec![2885.0, 2883.0], true))
        );
        assert_eq!(
            read(
                -1001,
                "Move Sl to 81, then layer between 85/83",
                &super::super::testing::dialect(id()),
                "XAUUSD",
                2887.0
            ),
            Intent::Manage(vec![Action::SetStop(2881.0)])
        );
        for text in [
            "Well done to anyone who layered, the 10 pip stop held",
            "Nearly said layer at 2733",
            "One layer",
        ] {
            assert_eq!(READER.read_layer(text, &d, 2733.0), None, "{text:?}");
        }
    }

    #[test]
    fn a_layer_named_in_the_call_is_a_second_entry() {
        let d = open(
            id(),
            "Buy xauusd 2758 (high risk)\nLayered entry 2753\nSl 2750\nTp 2761\nTP 2768\nTP 2785",
            2759.0,
        );
        assert_eq!(
            (d.entries.clone(), d.stop),
            (vec![2758.0, 2753.0], Some(2750.0))
        );
    }
}
