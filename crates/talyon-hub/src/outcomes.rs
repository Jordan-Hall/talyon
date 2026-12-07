//! How each channel's calls turn out, followed on the desk's live prices, so
//! the owner can judge a channel on its record before switching Auto on.
//!
//! A call with a side, a stop and a first target is followed from the moment
//! it arrives: a market call is in at once at the live price, a priced one
//! when the price reaches its entry (24 h, else it lapsed unfilled). In, it
//! is won at the first target or lost at the stop, in multiples of what it
//! risked (R); after 7 days it is closed at the market. The prices are mids
//! read every 5 s, so a wick shorter than that, and the spread, are missed:
//! an estimate of the channel, not of any account.

use crate::storage::{Connection, OptionalExtension, params, q};
use serde::Serialize;

use crate::signal::Call;

const FILL_WITHIN_MS: i64 = 24 * 3_600_000;
const HOLD_AT_MOST_MS: i64 = 7 * 24 * 3_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Open,
    Won,
    Lost,
    Lapsed,
    Closed,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Open => "open",
            State::Won => "won",
            State::Lost => "lost",
            State::Lapsed => "lapsed",
            State::Closed => "closed",
        }
    }
    fn parse(s: &str) -> State {
        match s {
            "open" => State::Open,
            "won" => State::Won,
            "lost" => State::Lost,
            "lapsed" => State::Lapsed,
            "closed" => State::Closed,
            _ => State::Waiting,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tracked {
    pub event_id: i64,
    pub channel_id: i64,
    pub symbol: String,
    pub buy: bool,
    pub entry: f64,
    pub stop: f64,
    pub target: f64,
    pub state: State,
    pub opened_ms: i64,
    pub filled_ms: Option<i64>,
    pub closed_ms: Option<i64>,
    pub r: Option<f64>,
    /// The price when the call arrived: a priced entry is reached once the
    /// market is on its other side.
    pub start_price: f64,
}

impl Tracked {
    /// A call worth following, or None: it needs a side, a stop and a target
    /// on the right sides of an entry. `market` is the live price, used for a
    /// market call or one that gave no entry.
    pub fn from_call(
        event_id: i64,
        channel_id: i64,
        call: &Call,
        market: f64,
        now_ms: i64,
    ) -> Option<Tracked> {
        let buy = match call.side.as_deref()? {
            "buy" => true,
            "sell" => false,
            _ => return None,
        };
        let stop = call.stop?;
        let target = *call.targets.first()?;
        let (entry, filled) = match call.entries.as_slice() {
            _ if call.market => (market, true),
            [] => (market, true),
            [one] => (*one, false),
            [first, .., last] if call.entry_is_range => ((first + last) / 2.0, false),
            [first, ..] => (*first, false),
        };
        let sides_right = if buy {
            stop < entry && target > entry
        } else {
            stop > entry && target < entry
        };
        if !sides_right
            || ![entry, stop, target, market]
                .iter()
                .all(|v| v.is_finite() && *v > 0.0)
        {
            return None;
        }
        Some(Tracked {
            event_id,
            channel_id,
            symbol: call.symbol.to_uppercase(),
            buy,
            entry,
            stop,
            target,
            state: if filled { State::Open } else { State::Waiting },
            opened_ms: now_ms,
            filled_ms: filled.then_some(now_ms),
            closed_ms: None,
            r: None,
            start_price: market,
        })
    }

    fn risk(&self) -> f64 {
        (self.entry - self.stop).abs()
    }

    fn r_at(&self, price: f64) -> f64 {
        let moved = if self.buy {
            price - self.entry
        } else {
            self.entry - price
        };
        moved / self.risk()
    }

    /// Move on one price. True when the state changed.
    pub fn step(&mut self, price: f64, now_ms: i64) -> bool {
        let before = self.state;
        if self.state == State::Waiting {
            if (self.start_price - self.entry) * (price - self.entry) <= 0.0 {
                self.state = State::Open;
                self.filled_ms = Some(now_ms);
            } else if now_ms - self.opened_ms > FILL_WITHIN_MS {
                self.state = State::Lapsed;
                self.closed_ms = Some(now_ms);
            }
        }
        if self.state == State::Open {
            let (lost, won) = if self.buy {
                (price <= self.stop, price >= self.target)
            } else {
                (price >= self.stop, price <= self.target)
            };
            if lost {
                self.state = State::Lost;
                self.r = Some(-1.0);
            } else if won {
                self.state = State::Won;
                self.r = Some(self.r_at(self.target));
            } else if now_ms - self.filled_ms.unwrap_or(now_ms) > HOLD_AT_MOST_MS {
                self.state = State::Closed;
                self.r = Some(self.r_at(price));
            }
            if self.r.is_some() {
                self.closed_ms = Some(now_ms);
            }
        }
        self.state != before
    }
}

fn row(r: &crate::storage::Row) -> crate::storage::Result<Tracked> {
    Ok(Tracked {
        event_id: r.get("event_id")?,
        channel_id: r.get("channel_id")?,
        symbol: r.get("symbol")?,
        buy: r.get::<_, String>("side")? == "buy",
        entry: r.get("entry")?,
        stop: r.get("stop")?,
        target: r.get("target")?,
        state: State::parse(&r.get::<_, String>("state")?),
        opened_ms: r.get("opened_ms")?,
        filled_ms: r.get("filled_ms")?,
        closed_ms: r.get("closed_ms")?,
        r: r.get("r")?,
        start_price: r.get("start_price")?,
    })
}

pub fn save(c: &Connection, t: &Tracked) -> crate::storage::Result<()> {
    c.execute(
        q("INSERT INTO call_outcomes (event_id, channel_id, symbol, side, entry, stop, target, state, opened_ms, filled_ms, closed_ms, r, start_price)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
         ON CONFLICT (event_id) DO UPDATE SET state = excluded.state, filled_ms = excluded.filled_ms,
         closed_ms = excluded.closed_ms, r = excluded.r",
          "LET $f = (SELECT VALUE id FROM call_outcomes WHERE event_id = $p1)[0];
           IF $f != NONE {
               UPDATE $f SET state = $p8, filled_ms = $p10, closed_ms = $p11, r = $p12
           } ELSE {
               CREATE call_outcomes SET event_id = $p1, channel_id = $p2, symbol = $p3, side = $p4, entry = $p5, stop = $p6, target = $p7,
                 state = $p8, opened_ms = $p9, filled_ms = $p10, closed_ms = $p11, r = $p12, start_price = $p13
           }"),
        params![t.event_id, t.channel_id, t.symbol, if t.buy { "buy" } else { "sell" }, t.entry, t.stop, t.target,
            t.state.as_str(), t.opened_ms, t.filled_ms, t.closed_ms, t.r, t.start_price],
    )?;
    Ok(())
}

pub fn following(c: &Connection) -> crate::storage::Result<Vec<Tracked>> {
    let mut st = c.prepare(q(
        "SELECT * FROM call_outcomes WHERE state IN ('waiting','open') ORDER BY event_id",
        "SELECT * FROM call_outcomes WHERE state IN ['waiting', 'open'] ORDER BY event_id",
    ))?;
    let rows = st.query_map([], row)?;
    rows.collect()
}

pub fn get(c: &Connection, event_id: i64) -> crate::storage::Result<Option<Tracked>> {
    c.query_row(
        q(
            "SELECT * FROM call_outcomes WHERE event_id = ?1",
            "SELECT * FROM call_outcomes WHERE event_id = $p1",
        ),
        [event_id],
        row,
    )
    .optional()
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct ChannelRecord {
    pub channel_id: i64,
    pub calls: i64,
    pub filled: i64,
    pub won: i64,
    pub lost: i64,
    pub lapsed: i64,
    pub open: i64,
    /// Won over won plus lost; None before any has closed.
    pub win_rate: Option<f64>,
    /// Sum and mean of R over the calls that closed in.
    pub total_r: f64,
    pub average_r: Option<f64>,
    /// The deepest fall in R from a running high, taking closed calls in the order they were made.
    pub max_drawdown_r: f64,
    /// The most losing calls in a row.
    pub worst_losing_run: i64,
}

/// Each of `channels`' record over calls since `since_ms`.
pub fn records(
    c: &Connection,
    channels: &[i64],
    since_ms: i64,
) -> crate::storage::Result<Vec<ChannelRecord>> {
    let mut out = Vec::new();
    let mut st = c.prepare(q(
        "SELECT state, r, filled_ms, opened_ms FROM call_outcomes WHERE channel_id = ?1 AND opened_ms >= ?2",
        "SELECT VALUE [state, r, filled_ms, opened_ms] FROM call_outcomes WHERE channel_id = $p1 AND opened_ms >= $p2",
    ))?;
    for &ch in channels {
        let mut rec = ChannelRecord {
            channel_id: ch,
            ..Default::default()
        };
        let rows = st.query_map(params![ch, since_ms], |r| {
            Ok((
                State::parse(&r.get::<_, String>(0)?),
                r.get::<_, Option<f64>>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, Option<i64>>(3)?.unwrap_or(0),
            ))
        })?;
        let mut rows = rows.collect::<Result<Vec<_>, _>>()?;
        rows.sort_by_key(|row| row.3);
        let mut closed = 0i64;
        let (mut run, mut peak, mut losing) = (0.0f64, 0.0f64, 0i64);
        for (state, r, filled, _) in rows {
            rec.calls += 1;
            if filled.is_some() {
                rec.filled += 1;
            }
            match state {
                State::Won => rec.won += 1,
                State::Lost => rec.lost += 1,
                State::Lapsed => rec.lapsed += 1,
                State::Waiting | State::Open => rec.open += 1,
                State::Closed => {}
            }
            if let Some(r) = r {
                rec.total_r += r;
                closed += 1;
                run += r;
                peak = peak.max(run);
                rec.max_drawdown_r = rec.max_drawdown_r.max(peak - run);
                losing = if r < 0.0 { losing + 1 } else { 0 };
                rec.worst_losing_run = rec.worst_losing_run.max(losing);
            }
        }
        if rec.won + rec.lost > 0 {
            rec.win_rate = Some(rec.won as f64 / (rec.won + rec.lost) as f64);
        }
        if closed > 0 {
            rec.average_r = Some(rec.total_r / closed as f64);
        }
        if rec.calls > 0 {
            out.push(rec);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3_600_000;

    fn call(side: &str, entries: Vec<f64>, market: bool, stop: f64, target: f64) -> Call {
        Call {
            symbol: "XAUUSD".into(),
            side: Some(side.into()),
            entries,
            entry_is_range: false,
            market,
            stop: Some(stop),
            hard_stop: None,
            targets: vec![target],
            stop_distance_pips: None,
            size_multiple: 1.0,
        }
    }

    #[test]
    fn a_market_buy_is_won_at_its_target_in_multiples_of_its_risk() {
        let mut t =
            Tracked::from_call(1, -5, &call("buy", vec![], true, 4190.0, 4230.0), 4200.0, 0)
                .unwrap();
        assert_eq!(t.state, State::Open);
        assert!(!t.step(4210.0, 1000));
        assert!(t.step(4230.5, 2000));
        assert_eq!((t.state, t.r), (State::Won, Some(3.0)));
        assert!(!t.step(4100.0, 3000), "a closed call does not move");
    }

    #[test]
    fn a_priced_sell_waits_for_its_entry_then_is_lost_at_its_stop() {
        let mut t = Tracked::from_call(
            2,
            -5,
            &call("sell", vec![4210.0], false, 4220.0, 4180.0),
            4200.0,
            0,
        )
        .unwrap();
        assert_eq!(t.state, State::Waiting);
        t.step(4205.0, 1000);
        assert_eq!(t.state, State::Waiting);
        t.step(4211.0, 2000);
        assert_eq!(t.state, State::Open);
        t.step(4221.0, 3000);
        assert_eq!((t.state, t.r), (State::Lost, Some(-1.0)));
    }

    #[test]
    fn an_unfilled_call_lapses_and_a_long_one_is_closed_at_the_market() {
        let mut t = Tracked::from_call(
            3,
            -5,
            &call("buy", vec![4150.0], false, 4140.0, 4170.0),
            4200.0,
            0,
        )
        .unwrap();
        t.step(4199.0, 25 * H);
        assert_eq!((t.state, t.r), (State::Lapsed, None));
        let mut t =
            Tracked::from_call(4, -5, &call("buy", vec![], true, 4190.0, 4260.0), 4200.0, 0)
                .unwrap();
        t.step(4205.0, 8 * 24 * H);
        assert_eq!(t.state, State::Closed);
        assert!((t.r.unwrap() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_call_with_its_stop_on_the_wrong_side_is_not_followed() {
        assert!(
            Tracked::from_call(
                5,
                -5,
                &call("buy", vec![4200.0], false, 4210.0, 4230.0),
                4200.0,
                0
            )
            .is_none()
        );
        let mut no_stop = call("buy", vec![], true, 4190.0, 4230.0);
        no_stop.stop = None;
        assert!(Tracked::from_call(6, -5, &no_stop, 4200.0, 0).is_none());
    }

    #[test]
    fn a_channel_record_counts_wins_losses_and_r() {
        let c = crate::db::open_in_memory().unwrap();
        for (id, state, r) in [
            (1, State::Won, Some(2.0)),
            (2, State::Lost, Some(-1.0)),
            (3, State::Lapsed, None),
            (4, State::Open, None),
        ] {
            let mut t = Tracked::from_call(
                id,
                -5,
                &call("buy", vec![], true, 4190.0, 4220.0),
                4200.0,
                10,
            )
            .unwrap();
            t.state = state;
            t.r = r;
            save(&c, &t).unwrap();
        }
        let rec = &records(&c, &[-5, -6], 0).unwrap();
        assert_eq!(rec.len(), 1);
        let r = &rec[0];
        assert_eq!(
            (r.calls, r.won, r.lost, r.lapsed, r.open, r.filled),
            (4, 1, 1, 1, 1, 4)
        );
        assert_eq!(r.win_rate, Some(0.5));
        assert_eq!(r.average_r, Some(0.5));
    }

    #[test]
    fn a_channel_record_names_its_worst_fall_and_losing_run_in_call_order() {
        let c = crate::db::open_in_memory().unwrap();
        // Saved out of order on purpose: the record takes them in the order they were called.
        for (id, at, state, r) in [
            (4, 40, State::Lost, -1.0),
            (1, 10, State::Won, 2.0),
            (3, 30, State::Lost, -1.0),
            (2, 20, State::Lost, -1.0),
            (5, 50, State::Won, 1.0),
        ] {
            let mut t = Tracked::from_call(
                id,
                -7,
                &call("buy", vec![], true, 4190.0, 4220.0),
                4200.0,
                at,
            )
            .unwrap();
            t.state = state;
            t.r = Some(r);
            save(&c, &t).unwrap();
        }
        let r = &records(&c, &[-7], 0).unwrap()[0];
        assert_eq!(r.max_drawdown_r, 3.0, "from +2 down to -1");
        assert_eq!(r.worst_losing_run, 3);
    }
}
