//! Limit-order template style: a numbered set-up with the market, side and limit
//! price on one line, "Stoploss:" and numbered "Takeprofit" lines (the last is
//! often "Open"). Limits are taken as written, sometimes far from the price, so
//! one too far away is refused rather than moved a hundred nearer.

use super::*;

pub(super) static READER: Topic = Topic {
    order,
    words: Some(&WORDS),
    again: &[],
    layer: Some(layer),
    as_written: always,
    context: None,
};

/// Management words: close, risk free, partials, adjust the stop to a price,
/// cancel or delete pending limits. "Risk free after N pips" is a plan, not an
/// instruction.
const WORDS: Words = Words {
    close_starts: &["close"],
    not_close_starts: &["close to", "close partial"],
    closing_starts: &["closing"],
    closing: &["close this", "close it"],
    closing_lines: &[],
    closed: &["close all ", "out at entry"],
    some: &["worst"],
    at_entry: &["@ be", "at entry"],
    at_be: &["at be"],
    partial: &[
        "take partial",
        "take a partial",
        "take some partial",
        "secure a partial",
        "secure some partial",
        "take some more partial",
        "small partial",
        "close some profit",
    ],
    take_pips_partial: false,
    reported: &["out at", "when we get", "risk free after"],
    breakeven: &["set be", "risk free", "sl to be", "at be", "go be"],
    breakeven_limit: &[],
    bare_breakeven: false,
    breakeven_at_price: false,
    stop_verbs: &[
        "move",
        "moving",
        "change",
        "adjust",
        "adjusting",
        "adjusted",
        "set",
        "putting",
    ],
    cancel: &["cancel"],
    pull_pending: &["you can delete", "close all other limits"],
    pull_alone: &[],
    breakeven_from: &[],
    keep: &[],
    stop_is: &[],
    target_is: &[],
    targets_alone: false,
    not_instructions: &[],
};

/// A set-up under any heading. "SELLL" is a sell.
fn order(lower: &str, _reference: f64) -> Option<Intent> {
    if !(lower.contains("stoploss") && lower.contains("takeprofit")) {
        return None;
    }
    setup(&lower.replace("selll", "sell"))
}

/// The market-and-side line, then stop and targets.
fn setup(lower: &str) -> Option<Intent> {
    let line = lower
        .lines()
        .find(|l| side_in(l).is_some() && !crate::assistant::markets_named(l).is_empty())?;
    let (side, at) = side_in(line)?;
    let entries = entry_from(&line[at..]);
    Some(call(
        side,
        entries,
        after_label(lower, "stoploss"),
        targets(lower, &["takeprofit"]),
        "vip",
        instrument(lower, line),
    ))
}

/// An entry added on a set-up already on, at market unless a price follows.
fn layer(lower: &str, reference: f64) -> Option<(Vec<f64>, bool)> {
    let at = ["adding one entry", "take an entry"]
        .iter()
        .filter_map(|p| word_at(lower, p))
        .min()?;
    Some(layer_at(lower, at, reference, &["/"]).unwrap_or((Vec::new(), false)))
}

#[cfg(test)]
mod tests {
    use super::super::testing::{actions, open};
    use super::READER;
    use crate::signals::parse::channels::ChannelReader;
    use crate::signals::parse::{Action, Dialect};

    fn id() -> &'static str {
        "forum_fib_limit"
    }

    #[test]
    fn set_ups_are_taken_as_written() {
        let d = open(
            id(),
            "Setup B\nXAUUSD BUY LIMIT 2775\nStoploss 2770\nTakeprofit 1: 2779\nTakeprofit 4: Open",
            2783.0,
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
                vec![2775.0],
                Some(2770.0),
                vec![2779.0],
                Some("vip")
            )
        );
        let d = open(
            id(),
            "Longer hold, keep size small\nXAUUSD SELLL LIMIT 2865\nStoploss: 2871\nTakeprofit 1: 2859",
            2853.0,
        );
        assert_eq!(
            (d.side, d.entries.clone(), d.stop),
            (Some(crate::model::Side::Sell), vec![2865.0], Some(2871.0))
        );
    }

    #[test]
    fn a_big_desk_offset_never_refuses_a_set_up() {
        // A large desk offset must not push the entry past the stated stop.
        use crate::signals::{ChannelConfig, plan};
        let mut cfg = ChannelConfig::risk_sized(-1001, "Limit Channel");
        cfg.entry_offset_pips = 80.0;
        let gold = crate::model::SymbolSpec::xauusd();
        let sell = open(
            id(),
            "Setup C\nXAUUSD SELL LIMIT 2373\nStoploss: 2379\nTakeprofit 1: 2367\nTakeprofit 2: 2363",
            2368.0,
        );
        let p = plan(&sell, &cfg, &gold, 5_000.0, 2368.0, true).unwrap();
        assert_eq!((p.legs[0].entry, p.stop), (2373.0, 2379.0));
        let buy = open(
            id(),
            "Setup D\nXAUUSD BUY LIMIT 2323 - 22\nStoploss: 2317\nTakeprofit 1: 2327\nTakeprofit 2: 2331",
            2328.0,
        );
        assert_eq!(
            (buy.entries.clone(), buy.stop, buy.targets.clone()),
            (vec![2323.0, 2322.0], Some(2317.0), vec![2327.0, 2331.0])
        );
        let q = plan(&buy, &cfg, &gold, 5_000.0, 2328.0, true).unwrap();
        assert_eq!(q.stop, 2317.0);
        assert!(
            q.legs.iter().all(|l| (2322.0..=2323.0).contains(&l.entry)),
            "the zone as posted: {:?}",
            q.legs
        );
    }

    #[test]
    fn the_stop_is_moved() {
        assert_eq!(
            actions(id(), "Please adjust SL to 2870.50"),
            vec![Action::SetStop(2870.5)]
        );
        assert_eq!(
            actions(id(), "Adjusting the SL below that low to 2844"),
            vec![Action::SetStop(2844.0)]
        );
    }

    #[test]
    fn pending_limits_are_pulled_and_entries_added() {
        assert!(
            actions(id(), "The other pending at 2613, you can delete it")
                .contains(&Action::CancelPending)
        );
        assert_eq!(
            READER.read_layer("Adding one entry now", &Dialect::default(), 2813.0),
            Some((vec![], false))
        );
    }
}
