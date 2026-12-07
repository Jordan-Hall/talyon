//! Price alerts on the lines you drew.
//!
//! The engine owns these rather than the app, because the interesting moment
//! is usually while you are not looking: the engine sees every tick whether or
//! not a phone is awake, and an alert it emits reaches whatever is listening —
//! the app's notification service, the desk, the event stream.
//!
//! An alert fires on the *crossing*, not on proximity: price resting on a level
//! must not repeat itself, so the side is remembered and only a change of side
//! counts.

use crate::ledger::Drawing;
use std::collections::HashMap;

/// Which side of a line the price was on last time we looked.
#[derive(Debug, Default)]
pub struct AlertState {
    sides: HashMap<(String, String), i8>,
}

/// One crossing worth telling someone about.
#[derive(Debug, Clone, PartialEq)]
pub struct Crossing {
    pub drawing_id: String,
    pub symbol: String,
    pub kind: String,
    pub level: f64,
    pub price: f64,
    /// True when price came up through the line.
    pub upward: bool,
}

impl AlertState {
    /// Forget deleted lines for this market without resetting other markets.
    pub fn retain(&mut self, symbol: &str, live: &[Drawing]) {
        self.sides.retain(|(market, id), _| {
            !market.eq_ignore_ascii_case(symbol) || live.iter().any(|d| &d.id == id)
        });
    }

    /// Check one symbol's price against every alerting drawing on it.
    pub fn check(
        &mut self,
        symbol: &str,
        price: f64,
        time: i64,
        drawings: &[Drawing],
    ) -> Vec<Crossing> {
        let mut out = Vec::new();
        for d in drawings
            .iter()
            .filter(|d| d.symbol.eq_ignore_ascii_case(symbol) && alerting(d))
        {
            let Some(level) = level_at(d, time) else {
                continue;
            };
            let side: i8 = if price >= level { 1 } else { -1 };
            match self
                .sides
                .insert((symbol.to_ascii_uppercase(), d.id.clone()), side)
            {
                // First sighting only establishes which side we are on: a line
                // drawn below the market must not fire the instant it appears.
                None => {}
                Some(previous) if previous != side => out.push(Crossing {
                    drawing_id: d.id.clone(),
                    symbol: symbol.to_string(),
                    kind: d.kind.clone(),
                    level,
                    price,
                    upward: side > 0,
                }),
                Some(_) => {}
            }
        }
        out
    }
}

fn alerting(d: &Drawing) -> bool {
    d.props
        .get("alert")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// The price a drawing marks at `time`. Mirrors the app's `levelAt`.
pub fn level_at(d: &Drawing, time: i64) -> Option<f64> {
    match d.kind.as_str() {
        "hline" | "hray" => d.points.first().map(|p| p.1),
        "trend_line" | "ray" => {
            let (t0, p0) = *d.points.first()?;
            let (t1, p1) = *d.points.get(1)?;
            let dt = (t1 - t0) as f64;
            if dt == 0.0 {
                return Some(p0);
            }
            let t = (time - t0) as f64 / dt;
            // a trend line ends at its second anchor; a ray carries on
            if d.kind == "trend_line" && !(0.0..=1.0).contains(&t) {
                None
            } else {
                Some(p0 + (p1 - p0) * t)
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn drawing(id: &str, kind: &str, points: Vec<(i64, f64)>, alert: bool) -> Drawing {
        Drawing {
            id: id.into(),
            symbol: "XAUUSD".into(),
            kind: kind.into(),
            points,
            props: json!({ "alert": alert }),
            updated_ms: 0,
        }
    }

    #[test]
    fn the_first_look_only_learns_the_side() {
        let mut st = AlertState::default();
        let d = vec![drawing("a", "hline", vec![(0, 2000.0)], true)];
        // drawn below the market: appearing there is not a crossing
        assert!(st.check("XAUUSD", 2010.0, 100, &d).is_empty());
        assert!(st.check("XAUUSD", 2011.0, 101, &d).is_empty());
    }

    #[test]
    fn only_a_change_of_side_fires_and_it_fires_once() {
        let mut st = AlertState::default();
        let d = vec![drawing("a", "hline", vec![(0, 2000.0)], true)];
        st.check("XAUUSD", 2010.0, 100, &d);
        let crossed = st.check("XAUUSD", 1999.0, 101, &d);
        assert_eq!(crossed.len(), 1);
        assert!(!crossed[0].upward);
        assert_eq!(crossed[0].level, 2000.0);
        // hovering under it says nothing more
        assert!(st.check("XAUUSD", 1999.5, 102, &d).is_empty());
        assert!(st.check("XAUUSD", 1998.0, 103, &d).is_empty());
        // and back up is a crossing again
        let back = st.check("XAUUSD", 2001.0, 104, &d);
        assert_eq!(back.len(), 1);
        assert!(back[0].upward);
    }

    #[test]
    fn alternating_markets_preserve_each_others_crossing_state() {
        let mut state = AlertState::default();
        let gold = vec![drawing("gold", "hline", vec![(0, 2000.0)], true)];
        let mut bitcoin = vec![drawing("bitcoin", "hline", vec![(0, 4000.0)], true)];
        bitcoin[0].symbol = "BTCUSD".into();
        state.retain("XAUUSD", &gold);
        state.check("XAUUSD", 2001.0, 100, &gold);
        state.retain("BTCUSD", &bitcoin);
        state.check("BTCUSD", 4001.0, 101, &bitcoin);
        state.retain("XAUUSD", &gold);
        let crossed = state.check("XAUUSD", 1999.0, 102, &gold);
        assert_eq!(
            crossed.len(),
            1,
            "gold must alert after an intervening bitcoin tick"
        );
        assert_eq!(crossed[0].drawing_id, "gold");
        state.retain("XAUUSD", &[]);
        assert_eq!(state.check("BTCUSD", 3999.0, 103, &bitcoin).len(), 1);
    }

    #[test]
    fn lines_without_the_flag_or_of_another_symbol_are_ignored() {
        let mut st = AlertState::default();
        let quiet = drawing("q", "hline", vec![(0, 2000.0)], false);
        let mut other = drawing("o", "hline", vec![(0, 2000.0)], true);
        other.symbol = "BTCUSD".into();
        let d = vec![quiet, other];
        st.check("XAUUSD", 2010.0, 100, &d);
        assert!(st.check("XAUUSD", 1990.0, 101, &d).is_empty());
    }

    #[test]
    fn a_sloped_line_moves_its_level_with_time() {
        let mut st = AlertState::default();
        // 1000 at t=0 rising to 2000 at t=100, extended as a ray
        let d = vec![drawing("r", "ray", vec![(0, 1000.0), (100, 2000.0)], true)];
        st.check("XAUUSD", 1600.0, 50, &d); // above the line's 1500
        // the same price later is below the line, which by then is 1800
        let crossed = st.check("XAUUSD", 1600.0, 80, &d);
        assert_eq!(crossed.len(), 1);
        assert!(!crossed[0].upward);
        assert!((crossed[0].level - 1800.0).abs() < 1e-9);
    }

    #[test]
    fn a_trend_line_stops_alerting_past_its_end() {
        let d = drawing("t", "trend_line", vec![(0, 1000.0), (100, 2000.0)], true);
        assert_eq!(level_at(&d, 50), Some(1500.0));
        assert_eq!(level_at(&d, 150), None);
        // a redrawn line starts over rather than inheriting a stale side
        let mut st = AlertState::default();
        st.check("XAUUSD", 1600.0, 50, std::slice::from_ref(&d));
        st.retain("XAUUSD", &[]);
        assert!(
            st.check("XAUUSD", 1000.0, 50, std::slice::from_ref(&d))
                .is_empty()
        );
    }
}
