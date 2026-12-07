//! Analysis template style: market commentary. It never orders unless a
//! message is a clear signal, and it gives no instructions about trades.

use super::*;

pub(super) static READER: Topic = Topic {
    order,
    words: None,
    again: &[],
    layer: None,
    as_written: always,
    context: None,
};

/// A structured zone-split call template, and only a complete one: a named market, a
/// side, a stop and targets. Everything else here is commentary.
fn order(lower: &str, reference: f64) -> Option<Intent> {
    match super::zone_split::order(lower, reference)? {
        Intent::Open(d)
            if d.symbol != NO_INSTRUMENT
                && !d.symbol.is_empty()
                && d.side.is_some()
                && d.stop.is_some()
                && !d.targets.is_empty() =>
        {
            Some(Intent::Open(d))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{nothing, open};

    fn id() -> &'static str {
        "forum_analysis"
    }

    #[test]
    fn only_a_complete_call_on_a_named_market_is_an_order() {
        let d = open(
            id(),
            "BUY XAUUSD\nEntry: 2568\nTP1: 2573\nTP2: 2578\nStop Loss: 2559.50",
            2569.0,
        );
        assert_eq!((d.symbol.as_str(), d.stop), ("XAUUSD", Some(2559.5)));
        for text in [
            "Watching 2563 on gold for a possible reaction before any buy",
            "Tiny instant entry at 2572, buy limits are set\n\nSL 1752",
            "Close trade",
            "Move SL to BE",
        ] {
            assert!(nothing(id(), text, 2563.0), "{text:?}");
        }
    }
}
