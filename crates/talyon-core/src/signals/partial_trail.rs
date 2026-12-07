//! What "close half" means when there is no half to close.
//!
//! A 0.01-lot position is the broker's minimum: it cannot be split. So when a
//! channel manages its trade by saying "close half, secure some profit", the
//! instruction arrives, finds nothing it can sell, and is dropped — leaving
//! the full original risk on a trade the channel has just told us to de-risk.
//! That is the worst of both readings: we neither bank the move nor keep the
//! channel's protection.
//!
//! The intent behind a partial is "guarantee part of this gain". On a position
//! that cannot be split, the stop can guarantee it instead. Closing fraction
//! `f` at price `P` banks `f * (P - E)` and leaves `(1 - f)` running to the
//! old stop `S0`, so the outcome if it later stops out is
//!
//! ```text
//! f * (P - E) + (1 - f) * (S0 - E)
//! ```
//!
//! and the stop that makes the *whole* position finish exactly there is
//!
//! ```text
//! S = E + f * (P - E) + (1 - f) * (S0 - E)
//! ```
//!
//! Same worst case, and the whole position keeps running instead of a
//! fraction of it, so the upside is larger rather than smaller. Half closed at
//! 1R comes out as "stop to breakeven", which is what a trader does by hand.
//!
//! This only ever tightens. If the arithmetic asks the stop to move further
//! away, or through the market, or the broker's stop distance forbids it,
//! nothing happens and the caller keeps the position as it was.

use crate::model::{Side, SymbolSpec};

/// The stop that banks what closing `fraction` of the position would have.
///
/// Returns `None` when there is nothing safe and strictly better to do —
/// an invalid input, a trade not far enough in profit, or a level the broker
/// would refuse. A `None` means "leave the stop alone", never "close".
pub fn partial_as_stop(
    side: Side,
    entry: f64,
    stop: f64,
    market: f64,
    fraction: f64,
    spec: &SymbolSpec,
) -> Option<f64> {
    if ![entry, stop, market, fraction]
        .iter()
        .all(|v| v.is_finite())
        || entry <= 0.0
        || stop <= 0.0
        || market <= 0.0
        || fraction <= 0.0
        || fraction > 1.0
    {
        return None;
    }
    // +1 when profit is up the page, -1 when it is down, so one expression
    // serves both sides.
    let sign = if side == Side::Buy { 1.0 } else { -1.0 };

    let mut target = entry + fraction * (market - entry) + (1.0 - fraction) * (stop - entry);

    // The broker will not accept a stop nearer the market than this, and a
    // stop level at or beyond the market is an instant close by another name.
    let gap = spec.min_stop_distance().max(spec.point);
    let nearest = market - sign * gap;
    if sign * (target - nearest) > 0.0 {
        target = nearest;
    }
    let target = spec.round_price(target);

    // Only ever tighten. Rounding can erase a marginal gain, so this is
    // checked after rounding, not before.
    if sign * (target - stop) <= 0.0 {
        return None;
    }
    // And never on the wrong side of the market.
    if sign * (market - target) < gap - 1e-9 {
        return None;
    }
    Some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gold() -> SymbolSpec {
        SymbolSpec {
            stops_level_points: 0,
            ..SymbolSpec::xauusd()
        }
    }

    #[test]
    fn half_closed_at_one_r_is_breakeven() {
        // The trader's own rule, arrived at from the arithmetic rather than
        // assumed: bank half at 1R and the rest rides risk-free.
        let s = partial_as_stop(Side::Buy, 4300.0, 4290.0, 4310.0, 0.5, &gold()).unwrap();
        assert_eq!(s, 4300.0);
    }

    #[test]
    fn half_closed_at_two_r_locks_half_an_r() {
        // Banking 0.5 * $20 while risking 0.5 * $10 nets +$5 guaranteed; the
        // stop that guarantees +$5 on the whole position is entry + $5.
        let s = partial_as_stop(Side::Buy, 4300.0, 4290.0, 4320.0, 0.5, &gold()).unwrap();
        assert_eq!(s, 4305.0);
    }

    #[test]
    fn a_sell_is_the_mirror_image() {
        let s = partial_as_stop(Side::Sell, 4300.0, 4310.0, 4280.0, 0.5, &gold()).unwrap();
        assert_eq!(s, 4295.0);
        // and at 1R it is breakeven, exactly as the buy is
        assert_eq!(
            partial_as_stop(Side::Sell, 4300.0, 4310.0, 4290.0, 0.5, &gold()).unwrap(),
            4300.0
        );
    }

    #[test]
    fn it_tightens_an_already_locked_in_stop_further() {
        // Stop already banks $8. Half closed at $10 banks $5 and leaves half
        // riding to that $8, so $9 is guaranteed either way.
        let s = partial_as_stop(Side::Buy, 4300.0, 4308.0, 4310.0, 0.5, &gold()).unwrap();
        assert_eq!(s, 4309.0);
        assert!(s < 4310.0, "and still behind the market");
    }

    #[test]
    fn under_water_it_still_cuts_risk_rather_than_adding_any() {
        // "Close half" while losing is damage limitation, and the honest
        // translation cuts the remaining risk instead of ignoring the order.
        let s = partial_as_stop(Side::Buy, 4300.0, 4290.0, 4295.0, 0.5, &gold()).unwrap();
        assert_eq!(s, 4292.5);
        assert!(s > 4290.0, "risk fell from $10 to $7.50");
    }

    #[test]
    fn it_never_loosens_a_stop() {
        let g = gold();
        // Nothing gained since the stop was set: leave it alone.
        assert!(partial_as_stop(Side::Buy, 4300.0, 4290.0, 4290.0, 0.5, &g).is_none());
        // Market already through the stop: never chase it downwards.
        assert!(partial_as_stop(Side::Buy, 4300.0, 4290.0, 4285.0, 0.5, &g).is_none());
        assert!(partial_as_stop(Side::Sell, 4300.0, 4310.0, 4315.0, 0.5, &g).is_none());
    }

    #[test]
    fn it_respects_the_brokers_stop_distance() {
        // 200 points = $2.00 minimum distance; the unclamped answer would be
        // $0.50 under the market, which the broker refuses.
        let spec = SymbolSpec {
            stops_level_points: 200,
            ..SymbolSpec::xauusd()
        };
        let s = partial_as_stop(Side::Buy, 4300.0, 4290.0, 4311.0, 0.95, &spec).unwrap();
        assert_eq!(s, 4309.0);
        assert!(s < 4311.0);
    }

    #[test]
    fn it_gives_up_rather_than_place_an_illegal_stop() {
        // Barely in profit and a wide stop distance: the only legal levels are
        // worse than the stop already set, so nothing is done.
        let spec = SymbolSpec {
            stops_level_points: 500,
            ..SymbolSpec::xauusd()
        };
        assert!(partial_as_stop(Side::Buy, 4300.0, 4299.0, 4301.0, 0.5, &spec).is_none());
    }

    #[test]
    fn a_bigger_fraction_protects_more() {
        let g = gold();
        let quarter = partial_as_stop(Side::Buy, 4300.0, 4290.0, 4320.0, 0.25, &g).unwrap();
        let half = partial_as_stop(Side::Buy, 4300.0, 4290.0, 4320.0, 0.5, &g).unwrap();
        let most = partial_as_stop(Side::Buy, 4300.0, 4290.0, 4320.0, 0.75, &g).unwrap();
        assert!(quarter < half && half < most, "{quarter} {half} {most}");
    }

    #[test]
    fn nonsense_in_nothing_out() {
        let g = gold();
        for (e, s, m, f) in [
            (f64::NAN, 4290.0, 4310.0, 0.5),
            (4300.0, 0.0, 4310.0, 0.5),
            (4300.0, 4290.0, 4310.0, 0.0),
            (4300.0, 4290.0, 4310.0, 1.5),
            (4300.0, 4290.0, -1.0, 0.5),
        ] {
            assert!(
                partial_as_stop(Side::Buy, e, s, m, f, &g).is_none(),
                "{e} {s} {m} {f}"
            );
        }
    }
}
