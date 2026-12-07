//! Retracement levels on the swing the market is actually working on.
//!
//! A Fibonacci drawn by hand is two taps and a judgement about which leg
//! matters. The judgement is the part worth automating: the leg is the most
//! recent completed swing — the last high and the last low, in whichever order
//! they happened — and the levels are measured from its end back toward its
//! start, which is the direction a retracement travels.
//!
//! What makes this worth drawing rather than decorative is `reached`: how deep
//! price has already pulled back. A 61.8% that price has not come near is a
//! line on a chart; one price is sitting in is a decision.

use super::swings::Swing;
use crate::model::SymbolSpec;
use serde::{Deserialize, Serialize};

/// The ratios drawn, matching the app's manual tool so the two agree.
pub const RATIOS: [f64; 5] = [0.236, 0.382, 0.5, 0.618, 0.786];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FibLevel {
    pub ratio: f64,
    pub price: f64,
    /// Price has traded to this level at some point since the leg completed.
    pub reached: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fib {
    /// Where the leg started and ended, as times so the chart can anchor it.
    pub from_time: i64,
    pub to_time: i64,
    pub from_price: f64,
    pub to_price: f64,
    /// True when the leg ran upwards, so retracements are pullbacks down.
    pub up: bool,
    pub levels: Vec<FibLevel>,
    /// How far price has retraced right now, as a fraction of the leg.
    /// Negative once price has pushed beyond the leg's end.
    pub retraced: f64,
}

/// The retracement of the latest completed swing leg, if there is one.
///
/// Returns `None` rather than guessing when the swings do not describe a leg:
/// fewer than two of them, or two of the same kind, or a leg of no height.
pub fn fib(
    swings: &[Swing],
    last_price: f64,
    extreme_since: Option<f64>,
    spec: &SymbolSpec,
) -> Option<Fib> {
    if swings.len() < 2 || !last_price.is_finite() {
        return None;
    }
    let mut ordered: Vec<&Swing> = swings.iter().collect();
    ordered.sort_by_key(|s| s.index);
    let end = ordered[ordered.len() - 1];
    // The leg runs between the two most recent swings of opposite kinds. Two
    // highs in a row describe a range, not a leg.
    let start = ordered[..ordered.len() - 1]
        .iter()
        .rev()
        .find(|s| s.high != end.high)?;
    let height = end.price - start.price;
    if !height.is_finite() || height.abs() <= spec.point {
        return None;
    }
    let up = height > 0.0;
    // Retracement runs back from the leg's end toward its start.
    let levels = RATIOS
        .iter()
        .map(|r| {
            let price = spec.round_price(end.price - height * r);
            // Reached is judged against the furthest price has travelled back
            // since the leg ended, not against the latest tick: a level that
            // was tested and left is still a level that was tested.
            let deepest = extreme_since.unwrap_or(last_price);
            let reached = if up {
                deepest <= price
            } else {
                deepest >= price
            };
            FibLevel {
                ratio: *r,
                price,
                reached,
            }
        })
        .collect();
    let retraced = (end.price - last_price) / height;
    Some(Fib {
        from_time: start.time,
        to_time: end.time,
        from_price: start.price,
        to_price: end.price,
        up,
        levels,
        retraced: if retraced.is_finite() { retraced } else { 0.0 },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(index: usize, price: f64, high: bool) -> Swing {
        Swing {
            index,
            time: index as i64 * 60,
            price,
            high,
            label: String::new(),
        }
    }

    fn gold() -> SymbolSpec {
        SymbolSpec::xauusd()
    }

    #[test]
    fn an_up_leg_retraces_downwards_from_its_high() {
        // 4300 -> 4400: a 100 leg, so 61.8% back is 4338.2.
        let f = fib(
            &[s(0, 4300.0, false), s(10, 4400.0, true)],
            4400.0,
            None,
            &gold(),
        )
        .unwrap();
        assert!(f.up);
        assert_eq!(f.from_price, 4300.0);
        assert_eq!(f.to_price, 4400.0);
        let at = |r: f64| {
            f.levels
                .iter()
                .find(|l| (l.ratio - r).abs() < 1e-9)
                .unwrap()
                .price
        };
        assert_eq!(at(0.5), 4350.0);
        assert!((at(0.618) - 4338.2).abs() < 0.01, "{}", at(0.618));
        assert!((at(0.236) - 4376.4).abs() < 0.01);
    }

    #[test]
    fn a_down_leg_is_the_mirror() {
        let f = fib(
            &[s(0, 4400.0, true), s(10, 4300.0, false)],
            4300.0,
            None,
            &gold(),
        )
        .unwrap();
        assert!(!f.up);
        let at = |r: f64| {
            f.levels
                .iter()
                .find(|l| (l.ratio - r).abs() < 1e-9)
                .unwrap()
                .price
        };
        assert_eq!(at(0.5), 4350.0);
        assert!((at(0.618) - 4361.8).abs() < 0.01);
    }

    #[test]
    fn reached_is_judged_on_how_far_back_price_actually_came() {
        let legs = [s(0, 4300.0, false), s(10, 4400.0, true)];
        // Price pulled back to 4345 then bounced to 4390. The 50% was tested,
        // and still counts as tested now that price has left it.
        let f = fib(&legs, 4390.0, Some(4345.0), &gold()).unwrap();
        let reached = |r: f64| {
            f.levels
                .iter()
                .find(|l| (l.ratio - r).abs() < 1e-9)
                .unwrap()
                .reached
        };
        assert!(reached(0.236) && reached(0.382) && reached(0.5));
        assert!(!reached(0.618) && !reached(0.786));
    }

    #[test]
    fn retraced_says_how_deep_the_pullback_is_now() {
        let legs = [s(0, 4300.0, false), s(10, 4400.0, true)];
        assert!((fib(&legs, 4400.0, None, &gold()).unwrap().retraced - 0.0).abs() < 1e-9);
        assert!((fib(&legs, 4350.0, None, &gold()).unwrap().retraced - 0.5).abs() < 1e-9);
        // Beyond the leg's high is a negative retracement: an extension.
        assert!(fib(&legs, 4420.0, None, &gold()).unwrap().retraced < 0.0);
    }

    #[test]
    fn two_swings_of_the_same_kind_are_not_a_leg() {
        assert!(
            fib(
                &[s(0, 4300.0, true), s(10, 4400.0, true)],
                4400.0,
                None,
                &gold()
            )
            .is_none()
        );
    }

    #[test]
    fn it_refuses_rather_than_divides_by_a_flat_leg() {
        assert!(
            fib(
                &[s(0, 4300.0, false), s(10, 4300.0, true)],
                4300.0,
                None,
                &gold()
            )
            .is_none()
        );
        assert!(fib(&[s(0, 4300.0, false)], 4300.0, None, &gold()).is_none());
        assert!(fib(&[], 4300.0, None, &gold()).is_none());
        assert!(
            fib(
                &[s(0, 4300.0, false), s(10, 4400.0, true)],
                f64::NAN,
                None,
                &gold()
            )
            .is_none()
        );
    }

    #[test]
    fn the_leg_is_the_most_recent_one_not_the_biggest() {
        // A huge old leg and a small fresh one: the fresh one is what the
        // market is working on, and what a trader would have drawn.
        let sw = [
            s(0, 4000.0, false),
            s(10, 4500.0, true),
            s(20, 4400.0, false),
        ];
        let f = fib(&sw, 4400.0, None, &gold()).unwrap();
        assert_eq!((f.from_price, f.to_price), (4500.0, 4400.0));
        assert!(!f.up);
    }
}
