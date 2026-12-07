//! Take-partial points: prices at which part of one open position is closed
//! by itself, set on that trade (from the chart or its manage sheet). Each
//! point is a price on the profit side of the entry and a share of the lots
//! the trade had when the points were set. Optionally the stop goes to the
//! entry once the first point is taken. Kept per position and forgotten when
//! it closes.
use crate::model::{Position, Side, SymbolSpec, Tick};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub price: f64,
    /// Share of the trade's lots (when the points were set) to close here, 1 to 90.
    pub close_pct: f64,
    #[serde(default)]
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub ticket: i64,
    pub symbol: String,
    pub side: Side,
    pub entry: f64,
    /// The lots the trade had when the points were set.
    pub base_volume: f64,
    pub points: Vec<Point>,
    /// Move the stop to the entry once the first point is taken.
    #[serde(default)]
    pub breakeven_after_first: bool,
}

impl Plan {
    pub fn matches(&self, p: &Position) -> bool {
        p.ticket == self.ticket
            && p.symbol == self.symbol
            && p.side == self.side
            && (p.price_open - self.entry).abs() < 1e-9
    }
}

/// What the owner asks for: the points and the breakeven switch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Request {
    pub points: Vec<Point>,
    #[serde(default)]
    pub breakeven_after_first: bool,
}

/// The plan for `p` from `req`, or why it is refused, in plain words.
pub fn plan(p: &Position, spec: &SymbolSpec, req: &Request) -> Result<Plan, String> {
    replan(p, spec, req, None)
}

/// [plan], replacing [prev] (this position's plan so far, if any). A replacement keeps the
/// lots the trade had when the points were first set, so "25%" still means a quarter of the
/// whole trade after a point has been taken, and the points already taken stay taken: the
/// app may send them back or leave them out, and neither re-arms them (15 Nov).
pub fn replan(
    p: &Position,
    spec: &SymbolSpec,
    req: &Request,
    prev: Option<&Plan>,
) -> Result<Plan, String> {
    let prev = prev.filter(|pl| pl.matches(p));
    let base = prev.map_or(p.volume, |pl| pl.base_volume);
    let taken: Vec<Point> = prev
        .map(|pl| pl.points.iter().filter(|pt| pt.done).copied().collect())
        .unwrap_or_default();
    let was_taken = |pt: &Point| {
        taken
            .iter()
            .any(|t| (t.price - pt.price).abs() < 1e-9 && (t.close_pct - pt.close_pct).abs() < 1e-9)
    };
    let open: Vec<Point> = req
        .points
        .iter()
        .filter(|pt| !was_taken(pt))
        .map(|pt| Point { done: false, ..*pt })
        .collect();
    if open.is_empty() || open.len() + taken.len() > 4 {
        return Err("partials: 1 to 4 points".into());
    }
    let sign = p.side.sign();
    let mut total: f64 = taken.iter().map(|t| t.close_pct).sum();
    let mut closing = 0.0;
    for pt in &open {
        if !pt.price.is_finite() || (pt.price - p.price_open) * sign <= 0.0 {
            return Err(format!(
                "partials: {:.2} is not on the profit side of the entry {:.2}",
                pt.price, p.price_open
            ));
        }
        if !pt.close_pct.is_finite() || !(1.0..=90.0).contains(&pt.close_pct) {
            return Err("partials: close 1% to 90% at each point".into());
        }
        let lots = spec.round_volume(base * pt.close_pct / 100.0);
        if lots < spec.volume_min - 1e-12 {
            return Err(format!(
                "partials: {}% of {} lots is under the broker's smallest lot ({})",
                pt.close_pct, base, spec.volume_min
            ));
        }
        total += pt.close_pct;
        closing += lots;
    }
    if total > 95.0 {
        return Err("partials: leave at least 5% of the trade running".into());
    }
    if p.volume - closing < spec.volume_min - 1e-12 {
        return Err(format!(
            "partials: these would leave less than the broker's smallest lot ({}) running",
            spec.volume_min
        ));
    }
    let mut points: Vec<Point> = taken.into_iter().chain(open).collect();
    // Nearest the entry first: the order price reaches them.
    points.sort_by(|a, b| {
        ((a.price - p.price_open).abs()).total_cmp(&(b.price - p.price_open).abs())
    });
    Ok(Plan {
        ticket: p.ticket,
        symbol: p.symbol.clone(),
        side: p.side,
        entry: p.price_open,
        base_volume: base,
        points,
        breakeven_after_first: req.breakeven_after_first,
    })
}

/// Take-partial points set on a pending order, kept until it fills. MT5 gives
/// the position the ticket of the order that opened it, so the plan moves to
/// the position with the same ticket the moment it appears.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub ticket: i64,
    pub symbol: String,
    pub side: Side,
    pub request: Request,
}

/// A pending order as the position it will become at its own price, for
/// checking points before it fills.
pub fn as_position(o: &crate::model::Order) -> Position {
    let entry = if o.stop_limit > 0.0 {
        o.stop_limit
    } else {
        o.price
    };
    Position {
        ticket: o.ticket,
        symbol: o.symbol.clone(),
        side: o.kind.side(),
        volume: o.volume,
        price_open: entry,
        sl: o.sl,
        tp: o.tp,
        ..Default::default()
    }
}

/// The first point not yet taken that the price has reached, with the lots to close there.
pub fn due(plan: &Plan, p: &Position, spec: &SymbolSpec, tick: &Tick) -> Option<(usize, f64)> {
    let exit = if plan.side == Side::Buy {
        tick.bid
    } else {
        tick.ask
    };
    if !(exit > 0.0) {
        return None;
    }
    let (i, pt) = plan.points.iter().enumerate().find(|(_, pt)| !pt.done)?;
    if (exit - pt.price) * plan.side.sign() < 0.0 {
        return None;
    }
    let lots = spec
        .round_volume(plan.base_volume * pt.close_pct / 100.0)
        .min(p.volume - spec.volume_min);
    (lots >= spec.volume_min - 1e-12).then_some((i, spec.round_volume(lots)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(side: Side, volume: f64) -> Position {
        Position {
            ticket: 7,
            symbol: "XAUUSD".into(),
            side,
            volume,
            price_open: 3885.85,
            sl: 3879.5,
            tp: 3898.0,
            ..Default::default()
        }
    }
    fn tick(bid: f64) -> Tick {
        Tick {
            symbol: "XAUUSD".into(),
            bid,
            ask: bid + 0.2,
            time_ms: 1,
            ..Default::default()
        }
    }

    #[test]
    fn moving_a_point_after_one_is_taken_keeps_the_first_size_and_the_taken_point() {
        let spec = SymbolSpec::xauusd();
        let first = plan(
            &pos(Side::Buy, 0.20),
            &spec,
            &Request {
                points: vec![
                    Point {
                        price: 3890.0,
                        close_pct: 50.0,
                        done: false,
                    },
                    Point {
                        price: 3895.0,
                        close_pct: 25.0,
                        done: false,
                    },
                ],
                breakeven_after_first: false,
            },
        )
        .unwrap();
        let mut after = first.clone();
        after.points[0].done = true;
        // TP1 took 0.10: 0.10 lots are left. The owner drags TP2 to 3896, sending only the open point.
        let now = pos(Side::Buy, 0.10);
        let moved = replan(
            &now,
            &spec,
            &Request {
                points: vec![Point {
                    price: 3896.0,
                    close_pct: 25.0,
                    done: false,
                }],
                breakeven_after_first: false,
            },
            Some(&after),
        )
        .unwrap();
        assert_eq!(
            moved.base_volume, 0.20,
            "25% still means a quarter of the whole trade"
        );
        assert_eq!(moved.points.len(), 2);
        assert!(
            moved.points[0].done && moved.points[0].price == 3890.0,
            "the taken point stays taken"
        );
        assert!(!moved.points[1].done && moved.points[1].price == 3896.0);
        assert_eq!(due(&moved, &now, &spec, &tick(3896.5)), Some((1, 0.05)));
        // Sending the taken point back (marked or not) does not re-arm it.
        let again = replan(
            &now,
            &spec,
            &Request {
                points: vec![
                    Point {
                        price: 3890.0,
                        close_pct: 50.0,
                        done: false,
                    },
                    Point {
                        price: 3896.0,
                        close_pct: 25.0,
                        done: false,
                    },
                ],
                breakeven_after_first: false,
            },
            Some(&after),
        )
        .unwrap();
        assert!(again.points[0].done);
        assert_eq!(
            due(&again, &now, &spec, &tick(3891.0)),
            None,
            "price back at TP1 does not take it twice"
        );
    }

    #[test]
    fn points_are_checked_ordered_and_taken_as_price_reaches_them() {
        let spec = SymbolSpec::xauusd();
        let p = pos(Side::Buy, 0.10);
        let req = Request {
            points: vec![
                Point {
                    price: 3895.0,
                    close_pct: 30.0,
                    done: false,
                },
                Point {
                    price: 3890.0,
                    close_pct: 50.0,
                    done: false,
                },
            ],
            breakeven_after_first: true,
        };
        let mut plan = plan(&p, &spec, &req).unwrap();
        assert_eq!(plan.points[0].price, 3890.0, "nearest the entry first");
        assert!(due(&plan, &p, &spec, &tick(3889.9)).is_none());
        assert_eq!(due(&plan, &p, &spec, &tick(3890.1)), Some((0, 0.05)));
        plan.points[0].done = true;
        let after = Position {
            volume: 0.05,
            ..p.clone()
        };
        assert!(due(&plan, &after, &spec, &tick(3894.0)).is_none());
        assert_eq!(
            due(&plan, &after, &spec, &tick(3895.5)),
            Some((1, 0.03)),
            "30% of the lots it had when set"
        );
    }

    #[test]
    fn a_pending_orders_points_are_checked_at_its_own_price() {
        let spec = SymbolSpec::xauusd();
        let o = crate::model::Order {
            ticket: 9,
            symbol: "XAUUSD".into(),
            kind: crate::model::OrderKind::BuyLimit,
            volume: 0.10,
            price: 3870.0,
            sl: 0.0,
            tp: 0.0,
            time_setup: 0,
            comment: String::new(),
            stop_limit: 0.0,
            expiry: 0,
        };
        let req = Request {
            points: vec![Point {
                price: 3880.0,
                close_pct: 50.0,
                done: false,
            }],
            breakeven_after_first: true,
        };
        let plan = plan(&as_position(&o), &spec, &req).unwrap();
        assert_eq!((plan.ticket, plan.entry), (9, 3870.0));
        let below = Request {
            points: vec![Point {
                price: 3865.0,
                close_pct: 50.0,
                done: false,
            }],
            breakeven_after_first: false,
        };
        assert!(
            super::plan(&as_position(&o), &spec, &below).is_err(),
            "a buy limit's points sit above its price"
        );
    }

    #[test]
    fn what_cannot_be_done_is_refused_in_words() {
        let spec = SymbolSpec::xauusd();
        let one = |price: f64, pct: f64| Request {
            points: vec![Point {
                price,
                close_pct: pct,
                done: false,
            }],
            breakeven_after_first: false,
        };
        assert!(
            plan(&pos(Side::Buy, 0.10), &spec, &one(3880.0, 50.0))
                .unwrap_err()
                .contains("profit side")
        );
        assert!(
            plan(&pos(Side::Sell, 0.10), &spec, &one(3880.0, 50.0)).is_ok(),
            "a sell takes profit below its entry"
        );
        assert!(
            plan(&pos(Side::Buy, 0.01), &spec, &one(3890.0, 50.0))
                .unwrap_err()
                .contains("smallest lot")
        );
        let greedy = Request {
            points: vec![
                Point {
                    price: 3890.0,
                    close_pct: 60.0,
                    done: false,
                },
                Point {
                    price: 3895.0,
                    close_pct: 40.0,
                    done: false,
                },
            ],
            breakeven_after_first: false,
        };
        assert!(
            plan(&pos(Side::Buy, 0.10), &spec, &greedy)
                .unwrap_err()
                .contains("5%")
        );
    }
}
