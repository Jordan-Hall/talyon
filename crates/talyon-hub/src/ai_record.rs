//! What the AI desk called, and how each call turned out, losses included.
//!
//! A call goes on the record when the AI says buy or sell: when a member asks,
//! and on a sweep of its markets after every 15-minute candle, so the record
//! does not depend on who asked, or when. It is filled at the live price a
//! trader would get (a buy at the ask, a sell at the bid) and followed on the
//! other side of the same feed, so the spread is paid. It ends at its first
//! target, at its stop (at the price then, so a gap costs more than it
//! risked), or at the market once the time the model was trained to hold for
//! is up. Results are in R, multiples of what the call risked.
//!
//! One call per market, holding style, side and model is open at a time: the
//! same answer given twenty times is one call, not twenty. Prices are read
//! every second, so a shorter wick is missed, and commission and swap are not
//! counted. A row names no member.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use talyon_core::evidence::MIN_TRADES;
use talyon_core::market_models::{AiTradeDecision, normalize_symbol};

use crate::signal::LiveQuote;
use crate::storage::{Connection, Result, params, q};

/// How often the AI is asked about its markets with nobody asking.
pub const SWEEP_MS: i64 = 15 * 60_000;
/// After the candle closes, for the last price of it to arrive.
const SWEEP_AFTER_CLOSE_MS: i64 = 20_000;
/// A model that does not say how long it holds: 16 candles of 15 minutes, the trainers' usual.
const USUAL_HOLD_MIN: u32 = 240;
/// A call past its time with no price from its own feed for this long, longer than a
/// holiday weekend, is given up on and counted apart.
const GIVE_UP_AFTER_MS: i64 = 4 * 24 * 3_600_000;
/// The finished calls listed in full.
const LISTED: usize = 50;
/// Under this profit factor a gain is too small to call one.
const ABOUT_EVEN: f64 = 1.10;

pub fn until_next_sweep_ms(now_ms: i64) -> u64 {
    let since = (now_ms - SWEEP_AFTER_CLOSE_MS).rem_euclid(SWEEP_MS);
    (SWEEP_MS - since) as u64
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Call {
    pub symbol: String,
    /// auto, scalp or swing.
    pub mode: String,
    /// buy or sell.
    pub side: String,
    /// The model that made it, or "rule" when a tested rule did.
    pub made_by: String,
    pub rule: String,
    pub confidence: f64,
    pub entry: f64,
    pub stop: f64,
    pub target: f64,
    /// Where the price came from. Two feeds differ by more than a stop on some markets, so
    /// a call is only ever followed on the one it was filled on.
    pub feed: String,
    /// Made on the hub's own sweep, not because somebody asked.
    pub scheduled: bool,
    /// open, target, stop, time or unknown.
    pub state: String,
    pub opened_ms: i64,
    pub expires_ms: i64,
    pub closed_ms: Option<i64>,
    pub exit_price: Option<f64>,
    pub r: Option<f64>,
    /// What made it may no longer make calls. The call and its result stay.
    pub withdrawn: bool,
}

fn quote<'a>(live: &'a HashMap<String, LiveQuote>, symbol: &str) -> Option<&'a LiveQuote> {
    live.get(symbol)
        .or_else(|| (symbol == "SPX500").then(|| live.get("SP500")).flatten())
        .filter(|q| q.bid > 0.0 && q.ask >= q.bid)
}

impl Call {
    /// The call a decision makes, filled now, or None: it waits, there is no live price, or
    /// the price is already past its stop or target.
    pub fn from_decision(
        d: &AiTradeDecision,
        live: &HashMap<String, LiveQuote>,
        scheduled: bool,
        now_ms: i64,
    ) -> Option<Call> {
        let buy = match d.action.as_str() {
            "BUY" => true,
            "SELL" => false,
            _ => return None,
        };
        let symbol = normalize_symbol(&d.symbol);
        let q = quote(live, &symbol)?;
        let (stop, target) = (d.stop_loss, d.take_profit);
        let entry = if buy { q.ask } else { q.bid };
        let ahead = if buy {
            stop < q.bid && target > entry
        } else {
            stop > q.ask && target < entry
        };
        if !ahead || !stop.is_finite() || !target.is_finite() || stop <= 0.0 || target <= 0.0 {
            return None;
        }
        let hold = if d.hold_minutes == 0 {
            USUAL_HOLD_MIN
        } else {
            d.hold_minutes
        };
        let rule = d.matched_rule.clone().unwrap_or_default();
        Some(Call {
            symbol,
            // What the phone or browser sent, as the model read it.
            mode: match d.mode.trim().to_ascii_lowercase().as_str() {
                "scalp" | "m5" => "scalp",
                "swing" | "h1" => "swing",
                _ => "auto",
            }
            .into(),
            side: if buy { "buy" } else { "sell" }.into(),
            made_by: if rule.is_empty() {
                d.model_used.clone()
            } else {
                "rule".into()
            },
            rule,
            confidence: d.confidence,
            entry,
            stop,
            target,
            feed: q.source.into(),
            scheduled,
            state: "open".into(),
            opened_ms: now_ms,
            expires_ms: now_ms + i64::from(hold) * 60_000,
            closed_ms: None,
            exit_price: None,
            r: None,
            withdrawn: false,
        })
    }

    fn close(&mut self, state: &str, price: f64, now_ms: i64) {
        let buy = self.side == "buy";
        let moved = if buy {
            price - self.entry
        } else {
            self.entry - price
        };
        self.state = state.into();
        self.exit_price = Some(price);
        self.closed_ms = Some(now_ms);
        self.r = Some(moved / (self.entry - self.stop).abs());
    }

    /// Move on the latest prices. True when it ended.
    fn step(&mut self, live: &HashMap<String, LiveQuote>, now_ms: i64) -> bool {
        if self.state != "open" {
            return false;
        }
        let Some(q) = quote(live, &self.symbol).filter(|q| q.source == self.feed) else {
            if now_ms - self.expires_ms > GIVE_UP_AFTER_MS {
                self.state = "unknown".into();
                self.closed_ms = Some(now_ms);
                return true;
            }
            return false;
        };
        let buy = self.side == "buy";
        let price = if buy { q.bid } else { q.ask };
        let (stopped, reached) = if buy {
            (price <= self.stop, price >= self.target)
        } else {
            (price >= self.stop, price <= self.target)
        };
        if stopped {
            self.close("stop", price, now_ms);
        } else if reached {
            self.close("target", self.target, now_ms);
        } else if now_ms >= self.expires_ms {
            self.close("time", price, now_ms);
        } else {
            return false;
        }
        true
    }
}

fn row(r: &crate::storage::Row) -> Result<Call> {
    Ok(Call {
        symbol: r.get("symbol")?,
        mode: r.get("mode")?,
        side: r.get("side")?,
        made_by: r.get("made_by")?,
        rule: r.get("rule")?,
        confidence: r.get("confidence")?,
        entry: r.get("entry")?,
        stop: r.get("stop")?,
        target: r.get("target")?,
        feed: r.get("feed")?,
        scheduled: r.get::<_, i64>("scheduled")? != 0,
        state: r.get("state")?,
        opened_ms: r.get("opened_ms")?,
        expires_ms: r.get("expires_ms")?,
        closed_ms: r.get("closed_ms")?,
        exit_price: r.get("exit_price")?,
        r: r.get("r")?,
        withdrawn: false,
    })
}

fn open_calls(c: &Connection) -> Result<Vec<Call>> {
    let mut st = c.prepare(q(
        "SELECT * FROM ai_calls WHERE state = 'open' ORDER BY opened_ms",
        "SELECT * FROM ai_calls WHERE state = 'open' ORDER BY opened_ms",
    ))?;
    let rows = st.query_map([], row)?;
    rows.collect()
}

/// Put a call on the record, unless the same one is already open. True when it was added.
pub fn note(c: &Connection, call: &Call) -> Result<bool> {
    let same = |o: &Call| {
        (&o.symbol, &o.mode, &o.side, &o.made_by)
            == (&call.symbol, &call.mode, &call.side, &call.made_by)
    };
    if open_calls(c)?.iter().any(same) {
        return Ok(false);
    }
    c.execute(
        q(
            "INSERT INTO ai_calls (symbol, mode, side, made_by, rule, confidence, entry, stop, target, feed, scheduled, state, opened_ms, expires_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'open',?12,?13)",
            "CREATE ai_calls SET symbol = $p1, mode = $p2, side = $p3, made_by = $p4, rule = $p5, confidence = $p6,
             entry = $p7, stop = $p8, target = $p9, feed = $p10, scheduled = $p11, state = 'open', opened_ms = $p12, expires_ms = $p13",
        ),
        params![
            call.symbol,
            call.mode,
            call.side,
            call.made_by,
            call.rule,
            call.confidence,
            call.entry,
            call.stop,
            call.target,
            call.feed,
            i64::from(call.scheduled),
            call.opened_ms,
            call.expires_ms
        ],
    )?;
    Ok(true)
}

/// Move every open call on the latest prices.
pub fn follow(c: &Connection, live: &HashMap<String, LiveQuote>, now_ms: i64) -> Result<()> {
    for mut call in open_calls(c)? {
        if call.step(live, now_ms) {
            c.execute(
                q(
                    "UPDATE ai_calls SET state = ?1, closed_ms = ?2, exit_price = ?3, r = ?4
                     WHERE opened_ms = ?5 AND symbol = ?6 AND mode = ?7 AND side = ?8 AND made_by = ?9",
                    "UPDATE ai_calls SET state = $p1, closed_ms = $p2, exit_price = $p3, r = $p4
                     WHERE opened_ms = $p5 AND symbol = $p6 AND mode = $p7 AND side = $p8 AND made_by = $p9",
                ),
                params![
                    call.state,
                    call.closed_ms,
                    call.exit_price,
                    call.r,
                    call.opened_ms,
                    call.symbol,
                    call.mode,
                    call.side,
                    call.made_by
                ],
            )?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Tally {
    pub calls: usize,
    pub open: usize,
    /// Finished with a known result.
    pub finished: usize,
    /// Finished with money made, and with money lost, after the spread.
    pub won: usize,
    pub lost: usize,
    /// How they ended.
    pub at_target: usize,
    pub at_stop: usize,
    pub out_of_time: usize,
    /// The price feed stopped before they ended. In no other figure.
    pub unknown: usize,
    pub win_rate: Option<f64>,
    pub net_r: f64,
    pub average_r: Option<f64>,
    /// None with no losing call yet.
    pub profit_factor: Option<f64>,
    /// The deepest fall in R from a running high, calls taken in the order they ended.
    pub max_drawdown_r: f64,
    pub worst_losing_run: usize,
    /// Enough finished calls to say anything.
    pub enough: bool,
    /// What the figures do and do not show, in a sentence.
    pub verdict: String,
}

fn tally(calls: &[&Call]) -> Tally {
    let mut t = Tally {
        calls: calls.len(),
        ..Tally::default()
    };
    let mut ended: Vec<(i64, f64)> = Vec::new();
    for c in calls {
        match c.state.as_str() {
            "open" => t.open += 1,
            "target" => t.at_target += 1,
            "stop" => t.at_stop += 1,
            "time" => t.out_of_time += 1,
            _ => t.unknown += 1,
        }
        if let Some(r) = c.r {
            ended.push((c.closed_ms.unwrap_or(c.opened_ms), r));
        }
    }
    ended.sort_by_key(|e| e.0);
    let (mut gains, mut losses, mut peak, mut losing) = (0.0f64, 0.0f64, 0.0f64, 0usize);
    for (_, r) in &ended {
        t.net_r += r;
        if *r > 0.0 {
            t.won += 1;
            gains += r;
            losing = 0;
        } else if *r < 0.0 {
            t.lost += 1;
            losses -= r;
            losing += 1;
        } else {
            losing = 0;
        }
        t.worst_losing_run = t.worst_losing_run.max(losing);
        peak = peak.max(t.net_r);
        t.max_drawdown_r = t.max_drawdown_r.max(peak - t.net_r);
    }
    t.finished = ended.len();
    if t.finished > 0 {
        t.win_rate = Some(t.won as f64 / t.finished as f64);
        t.average_r = Some(t.net_r / t.finished as f64);
    }
    t.profit_factor = (losses > 0.0).then(|| gains / losses);
    t.enough = t.finished >= MIN_TRADES;
    t.verdict = if t.calls == 0 {
        "No calls yet.".into()
    } else if !t.enough {
        format!(
            "Too few to judge: {} of the {MIN_TRADES} finished calls it takes.",
            t.finished
        )
    } else if t.net_r <= 0.0 {
        format!("It has lost over {} finished calls.", t.finished)
    } else if t.profit_factor.is_some_and(|pf| pf < ABOUT_EVEN) {
        format!("About even over {} finished calls.", t.finished)
    } else {
        format!(
            "Ahead over {} finished calls. That is no promise about the next ones.",
            t.finished
        )
    };
    t
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    pub symbol: String,
    pub made_by: String,
    pub withdrawn: bool,
    #[serde(flatten)]
    pub tally: Tally,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Record {
    /// When the first call on the record was made.
    pub since_ms: Option<i64>,
    pub enough_calls: usize,
    pub total: Tally,
    /// By market and what made the call, the most calls first.
    pub groups: Vec<Group>,
    pub open: Vec<Call>,
    /// The latest to finish, newest first.
    pub finished: Vec<Call>,
}

/// `in_use` says whether what made a call may still make them.
pub fn record(c: &Connection, in_use: impl Fn(&Call) -> bool) -> Result<Record> {
    let mut st = c.prepare(q(
        "SELECT * FROM ai_calls ORDER BY opened_ms",
        "SELECT * FROM ai_calls ORDER BY opened_ms",
    ))?;
    let mut calls: Vec<Call> = st.query_map([], row)?.collect::<Result<_>>()?;
    for c in &mut calls {
        c.withdrawn = !in_use(c);
    }
    let mut by: BTreeMap<(&str, &str), Vec<&Call>> = BTreeMap::new();
    for c in &calls {
        by.entry((&c.symbol, &c.made_by)).or_default().push(c);
    }
    let mut groups: Vec<Group> = by
        .iter()
        .map(|((symbol, made_by), calls)| Group {
            symbol: (*symbol).into(),
            made_by: (*made_by).into(),
            withdrawn: calls.iter().all(|c| c.withdrawn),
            tally: tally(calls),
        })
        .collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.tally.calls));
    let (open, mut finished): (Vec<Call>, Vec<Call>) =
        calls.iter().cloned().partition(|c| c.state == "open");
    finished.sort_by_key(|c| std::cmp::Reverse(c.closed_ms));
    finished.truncate(LISTED);
    Ok(Record {
        since_ms: calls.first().map(|c| c.opened_ms),
        enough_calls: MIN_TRADES,
        total: {
            let mut t = tally(&calls.iter().collect::<Vec<_>>());
            // In the words every app already shows, so an older one says it too.
            let gone = calls.iter().filter(|c| c.withdrawn).count();
            if gone > 0 {
                let which = if gone == calls.len() {
                    "All of them".into()
                } else {
                    format!("{gone} of them")
                };
                t.verdict = format!(
                    "{} {which} came from rules and models since withdrawn, because none has proven that it makes money.",
                    t.verdict
                );
            }
            t
        },
        groups,
        open,
        finished,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    fn decision(action: &str) -> AiTradeDecision {
        serde_json::from_value(serde_json::json!({
            "symbol": "GOLD", "mode": "M15", "action": action, "raw_signal": action,
            "confidence": 0.6, "p_buy": 0.6, "p_sell": 0.2, "p_flat": 0.2,
            "model_used": "XAUUSD:m", "model_params": 1, "model_unseen_pf": 1.2, "model_unseen_net_r": 3.0,
            "matched_rule": null, "entry": 4200.0,
            "stop_loss": if action == "SELL" { 4210.0 } else { 4190.0 },
            "take_profit": if action == "SELL" { 4180.0 } else { 4220.0 },
            "risk_distance": 10.0, "rr": 2.0, "spread_r": 0.04, "recommended_risk_pct": 0.5,
            "exit_plan": null, "timeframe_summary": {}, "top_drivers": [],
            "discipline": { "allow_execution": true, "score": 100, "daily_loss_ok": true,
                "consecutive_loss_ok": true, "spread_ok": true, "rr_ok": true, "sl_tp_ok": true,
                "blocks": [], "checklist": [] },
            "explanation": "", "hold_minutes": 60
        }))
        .unwrap()
    }

    fn at(bid: f64, ask: f64, source: &'static str) -> HashMap<String, LiveQuote> {
        let q = LiveQuote {
            bid,
            ask,
            mid: (bid + ask) / 2.0,
            at_ms: 0,
            source,
        };
        HashMap::from([("XAUUSD".to_string(), q)])
    }

    fn call(action: &str) -> Call {
        Call::from_decision(&decision(action), &at(4199.8, 4200.2, "a"), true, 0).unwrap()
    }

    #[test]
    fn a_buy_pays_the_spread_and_is_won_at_its_target() {
        let mut t = call("BUY");
        assert_eq!((t.symbol.as_str(), t.mode.as_str()), ("XAUUSD", "auto"));
        assert_eq!((t.entry, t.expires_ms), (4200.2, 60 * MIN));
        // The ask is there but a buy is sold at the bid.
        assert!(!t.step(&at(4219.8, 4220.2, "a"), MIN));
        assert!(t.step(&at(4221.0, 4221.4, "a"), 2 * MIN));
        assert_eq!((t.state.as_str(), t.exit_price), ("target", Some(4220.0)));
        assert!((t.r.unwrap() - 19.8 / 10.2).abs() < 1e-9);
        assert!(!t.step(&at(4100.0, 4100.4, "a"), 3 * MIN), "it has ended");
    }

    #[test]
    fn a_gap_past_the_stop_costs_more_than_was_risked() {
        let mut t = call("SELL");
        assert_eq!(t.entry, 4199.8);
        assert!(t.step(&at(4214.6, 4215.0, "a"), MIN));
        assert_eq!(t.state, "stop");
        assert!((t.r.unwrap() + 15.2 / 10.2).abs() < 1e-9, "{:?}", t.r);
    }

    #[test]
    fn a_call_out_of_time_is_closed_at_the_market() {
        let mut t = call("BUY");
        assert!(!t.step(&at(4195.1, 4195.5, "a"), 59 * MIN));
        assert!(t.step(&at(4195.1, 4195.5, "a"), 60 * MIN));
        assert_eq!(t.state, "time");
        assert!((t.r.unwrap() + 0.5).abs() < 1e-9);
    }

    #[test]
    fn another_feeds_price_never_ends_a_call() {
        let mut t = call("BUY");
        assert!(!t.step(&at(4100.0, 4100.4, "b"), 90 * MIN));
        assert!(t.step(&at(4100.0, 4100.4, "b"), 60 * MIN + GIVE_UP_AFTER_MS + 1));
        assert_eq!((t.state.as_str(), t.r), ("unknown", None));
    }

    #[test]
    fn waiting_or_with_no_price_or_past_its_levels_it_is_no_call() {
        let live = at(4199.8, 4200.2, "a");
        assert!(Call::from_decision(&decision("WAIT"), &live, true, 0).is_none());
        assert!(Call::from_decision(&decision("BUY"), &HashMap::new(), true, 0).is_none());
        for live in [at(4189.0, 4190.5, "a"), at(4220.5, 4221.0, "a")] {
            assert!(Call::from_decision(&decision("BUY"), &live, true, 0).is_none());
        }
    }

    #[test]
    fn the_same_answer_again_is_one_call_until_it_ends() {
        let c = crate::db::open_in_memory().unwrap();
        assert!(note(&c, &call("BUY")).unwrap());
        let mut again = call("BUY");
        again.opened_ms = MIN;
        assert!(!note(&c, &again).unwrap());
        assert!(
            note(&c, &call("SELL")).unwrap(),
            "the other side is another call"
        );
        follow(&c, &at(4230.0, 4230.4, "a"), 2 * MIN).unwrap();
        again.opened_ms = 3 * MIN;
        assert!(note(&c, &again).unwrap());
        let r = record(&c, |_| true).unwrap();
        assert_eq!((r.total.calls, r.total.open, r.total.finished), (3, 1, 2));
        assert_eq!((r.total.won, r.total.lost), (1, 1));
        assert_eq!((r.total.at_target, r.total.at_stop), (1, 1));
        assert_eq!(r.since_ms, Some(0));
        assert_eq!((r.open.len(), r.finished.len(), r.groups.len()), (1, 2, 1));
        assert!(!r.total.enough);
        assert!(
            r.total.verdict.starts_with("Too few to judge: 2 of"),
            "{}",
            r.total.verdict
        );
    }

    #[test]
    fn a_withdrawn_rules_calls_stay_and_are_marked() {
        let c = crate::db::open_in_memory().unwrap();
        note(&c, &call("BUY")).unwrap();
        follow(&c, &at(4230.0, 4230.4, "a"), MIN).unwrap();
        let r = record(&c, |_| false).unwrap();
        assert_eq!(
            (r.total.calls, r.total.won),
            (1, 1),
            "the result still counts"
        );
        assert!(r.finished[0].withdrawn && r.groups[0].withdrawn);
        assert!(
            r.total
                .verdict
                .contains("All of them came from rules and models since withdrawn"),
            "{}",
            r.total.verdict
        );
        let kept = record(&c, |_| true).unwrap();
        assert!(!kept.finished[0].withdrawn && !kept.total.verdict.contains("withdrawn"));
    }

    #[test]
    fn the_verdict_says_when_it_has_lost() {
        let ended = |n: i64, r: f64| Call {
            state: "time".into(),
            closed_ms: Some(n),
            r: Some(r),
            ..call("BUY")
        };
        let mut calls: Vec<Call> = (0..60).map(|n| ended(n, -1.0)).collect();
        let t = tally(&calls.iter().collect::<Vec<_>>());
        assert!(t.enough && t.verdict.starts_with("It has lost"), "{t:?}");
        assert_eq!(
            (t.worst_losing_run, t.max_drawdown_r, t.profit_factor),
            (60, 60.0, Some(0.0))
        );
        calls.iter_mut().for_each(|c| c.r = Some(1.0));
        let t = tally(&calls.iter().collect::<Vec<_>>());
        assert!(t.verdict.starts_with("Ahead"), "{t:?}");
        assert_eq!((t.win_rate, t.profit_factor), (Some(1.0), None));
    }

    #[test]
    fn the_sweep_comes_twenty_seconds_after_each_quarter_hour() {
        assert_eq!(until_next_sweep_ms(0), 20_000);
        assert_eq!(until_next_sweep_ms(20_000), SWEEP_MS as u64);
        assert_eq!(until_next_sweep_ms(20_001), SWEEP_MS as u64 - 1);
    }
}
