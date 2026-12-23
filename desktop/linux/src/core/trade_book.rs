//! Rules that ask for a stop, merged trades, and closed trades put together
//! from the account's deals.

use serde_json::Value;
use std::collections::BTreeMap;

use super::engine_state::{Snapshot, Trade};
use super::json::{int, list, num, num_opt, rows, text, words};
use super::order_draft::part;
use super::orders::{Outcome, State};

/// The trader's own rule that asks for a stop on a new trade. None is the usual case.
#[derive(Debug, Clone, PartialEq)]
pub struct StopRule {
    pub text: String,
    pub symbols: Vec<String>,
}

pub fn stop_rules(book: &Value) -> Vec<StopRule> {
    list(book, "rules")
        .into_iter()
        .filter_map(|e| {
            let rule = e.get("rule")?;
            let (when, limit) = (rule.get("when")?, rule.get("limit")?);
            let asks = text(when, "event") == "entry"
                && text(when, "who") != "auto"
                && text(limit, "metric") == "has_stop"
                && num_opt(limit, "value") == Some(0.0);
            asks.then(|| StopRule {
                text: Some(text(e, "text"))
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| "Every trade carries a stop".into()),
                symbols: words(when, "symbols"),
            })
        })
        .collect()
}

/// Markets match by their start, as in the engine.
pub fn stop_rule_for<'a>(rules: &'a [StopRule], symbol: &str) -> Option<&'a str> {
    let symbol = symbol.to_ascii_uppercase();
    rules
        .iter()
        .find(|r| {
            r.symbols.is_empty()
                || r.symbols
                    .iter()
                    .any(|s| symbol.starts_with(&s.to_ascii_uppercase()))
        })
        .map(|r| r.text.as_str())
}

/// Trades their owner merged into one.
#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    pub id: i64,
    pub symbol: String,
    pub buy: bool,
    pub trades: Vec<Trade>,
}

/// Only the listed tickets belong: a trade opened later is not pulled in.
pub fn merged(s: &Snapshot) -> Vec<Merged> {
    s.groups
        .iter()
        .filter_map(|tickets| {
            let found: Vec<&Trade> = tickets
                .iter()
                .filter_map(|n| s.trades().find(|t| t.ticket == *n))
                .collect();
            let first = *found.first()?;
            let trades: Vec<Trade> = found
                .into_iter()
                .filter(|t| t.symbol == first.symbol && t.buy() == first.buy())
                .cloned()
                .collect();
            (trades.len() >= 2).then(|| Merged {
                id: trades.iter().map(|t| t.ticket).min().unwrap_or(0),
                symbol: first.symbol.clone(),
                buy: first.buy(),
                trades,
            })
        })
        .collect()
}

pub fn merge_problem(trades: &[Trade]) -> Option<&'static str> {
    if trades.len() < 2 {
        return Some("Choose at least two trades.");
    }
    if trades.iter().any(|t| t.symbol != trades[0].symbol) {
        return Some("Choose trades on one market.");
    }
    trades
        .iter()
        .any(|t| t.buy() != trades[0].buy())
        .then_some("Choose all buys or all sells.")
}

/// What an action asks of one trade; None where it cannot be done.
pub enum Action {
    Close,
    Breakeven,
    Partial(f64),
    /// None leaves each trade's own.
    Edit {
        sl: Option<f64>,
        tp: Option<f64>,
    },
}

impl Action {
    pub fn on(&self, s: &Snapshot, t: &Trade) -> Option<Value> {
        match self {
            Action::Close => Some(t.close()),
            Action::Breakeven => (!t.pending()).then(|| t.breakeven()),
            Action::Partial(pct) if !t.pending() => {
                part(t.volume, *pct, s.specs.get(&t.symbol)).map(Trade::partial)
            }
            Action::Partial(_) => None,
            Action::Edit { sl, tp } => Some(t.edit(sl.unwrap_or(t.sl), tp.unwrap_or(t.tp), None)),
        }
    }
}

/// One request per trade. A clear refusal is noted and the rest carry on; an
/// answer that never came stops it: sending more without knowing is how a
/// trade is changed twice.
pub fn run_group(
    trades: &[Trade],
    op: impl Fn(&Trade) -> Option<Value>,
    mut send: impl FnMut(&Trade, Value) -> Outcome,
) -> String {
    let (mut done, mut skipped, mut refused, mut lost) = (0, 0, Vec::new(), None);
    for t in trades {
        let Some(op) = op(t) else {
            skipped += 1;
            continue;
        };
        let o = send(t, op);
        match o.state {
            State::Placed => done += 1,
            State::Refused => {
                refused.push(format!("#{}: {}", t.ticket, o.words.trim_end_matches('.')))
            }
            State::Unknown => {
                lost = Some(t.ticket);
                break;
            }
        }
    }
    let mut words = vec![format!(
        "{done} of {} confirmed by the broker.",
        trades.len()
    )];
    if skipped > 0 {
        words.push(format!("{skipped} left unchanged (not possible there)."));
    }
    if !refused.is_empty() {
        words.push(format!("Refused: {}.", refused.join("; ")));
    }
    if let Some(n) = lost {
        words.push(format!("#{n} is not confirmed yet, so the rest were not sent. Check your trades before trying again."));
    }
    words.join(" ")
}

/// A trade that has closed, put together from its deals.
#[derive(Debug, Clone, PartialEq)]
pub struct Closed {
    pub position: i64,
    pub symbol: String,
    pub buy: bool,
    pub volume: f64,
    pub open: f64,
    pub close: f64,
    pub open_time: i64,
    pub close_time: i64,
    pub net: f64,
    /// What it was opened with.
    pub comment: String,
    pub deals: Vec<Value>,
}

/// Newest first. One whose opening is older than what was read is left out:
/// its result could not be told in full.
pub fn closed(deals: &Value) -> Vec<Closed> {
    let mut by_position: BTreeMap<i64, Vec<&Value>> = BTreeMap::new();
    for d in rows(deals) {
        if !text(d, "symbol").is_empty() && int(d, "position_id") != 0 {
            by_position
                .entry(int(d, "position_id"))
                .or_default()
                .push(d);
        }
    }
    let mut out: Vec<Closed> = by_position
        .into_iter()
        .filter_map(|(position, mut deals)| {
            deals.sort_by_key(|d| int(d, "time"));
            let (ins, outs): (Vec<&Value>, Vec<&Value>) =
                deals.iter().partition(|d| text(d, "entry") == "in");
            let size = |list: &[&Value]| list.iter().map(|d| num(d, "volume")).sum::<f64>();
            let price = |list: &[&Value]| {
                list.iter()
                    .map(|d| num(d, "price") * num(d, "volume"))
                    .sum::<f64>()
                    / size(list)
            };
            let (first, last) = (*ins.first()?, *outs.last()?);
            if size(&ins) <= 0.0 || size(&outs) + 1e-8 < size(&ins) {
                return None;
            }
            Some(Closed {
                position,
                symbol: text(first, "symbol"),
                buy: text(first, "side") == "buy",
                volume: (size(&ins) * 1e8).round() / 1e8,
                open: price(&ins),
                close: price(&outs),
                open_time: int(first, "time"),
                close_time: int(last, "time"),
                net: deals
                    .iter()
                    .map(|d| num(d, "profit") + num(d, "swap") + num(d, "commission"))
                    .sum(),
                comment: text(first, "comment"),
                deals: deals.into_iter().cloned().collect(),
            })
        })
        .collect();
    out.sort_by_key(|t| std::cmp::Reverse(t.close_time));
    out
}

#[cfg(test)]
mod tests {
    use super::super::engine_state::tests::sample;
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_rule_the_trader_set_asks_for_a_stop() {
        let rule = |who: &str, symbols: Value| json!({"text": "Gold needs a stop", "rule": {"when": {"event": "entry", "who": who, "symbols": symbols}, "limit": {"metric": "has_stop", "value": 0}}});
        assert!(stop_rules(&json!({"rules": []})).is_empty());
        assert!(stop_rules(&json!({"rules": [rule("auto", json!([]))]})).is_empty());
        let r = stop_rules(&json!({"rules": [rule("any", json!(["XAU"]))]}));
        assert_eq!(stop_rule_for(&r, "xauusd+"), Some("Gold needs a stop"));
        assert_eq!(stop_rule_for(&r, "EURUSD"), None);
    }

    #[test]
    fn an_unanswered_change_stops_the_rest() {
        let s = sample();
        let t = s.positions.clone();
        let mut sent = 0;
        let words = run_group(
            &t,
            |t| Action::Close.on(&s, t),
            |_, _| {
                sent += 1;
                Outcome {
                    state: State::Unknown,
                    words: String::new(),
                }
            },
        );
        assert_eq!(sent, 1);
        assert!(words.starts_with("0 of 2") && words.contains("#1 is not confirmed yet"));
        let words = run_group(
            &t,
            |t| Action::Close.on(&s, t),
            |t, _| {
                if t.ticket == 1 {
                    Outcome::refused("No.")
                } else {
                    Outcome {
                        state: State::Placed,
                        words: String::new(),
                    }
                }
            },
        );
        assert_eq!(words, "1 of 2 confirmed by the broker. Refused: #1: No.");
        assert!(Action::Breakeven.on(&s, &s.orders[0]).is_none());
    }

    #[test]
    fn only_trades_of_one_market_and_side_are_merged() {
        let s = sample();
        assert!(merged(&s).is_empty());
        assert_eq!(
            merge_problem(&s.positions),
            Some("Choose all buys or all sells.")
        );
        assert_eq!(
            merge_problem(&s.positions[..1]),
            Some("Choose at least two trades.")
        );
    }

    #[test]
    fn closed_trades_come_from_their_deals() {
        let d = |pos: i64,
                 entry: &str,
                 side: &str,
                 vol: f64,
                 price: f64,
                 profit: f64,
                 time: i64| json!({"position_id": pos, "entry": entry, "side": side, "volume": vol, "price": price, "profit": profit, "commission": -1, "time": time, "symbol": "XAUUSD"});
        let list = closed(&json!([
            d(1, "in", "buy", 0.2, 100.0, 0.0, 10),
            d(1, "out", "sell", 0.1, 110.0, 10.0, 20),
            d(1, "out", "sell", 0.1, 120.0, 20.0, 30),
            d(2, "in", "sell", 0.1, 100.0, 0.0, 40),
            d(3, "out", "sell", 0.1, 100.0, 5.0, 50),
        ]));
        assert_eq!(list.len(), 1);
        assert_eq!(
            (
                list[0].buy,
                list[0].volume,
                list[0].open,
                list[0].close,
                list[0].net
            ),
            (true, 0.2, 100.0, 115.0, 27.0)
        );
    }
}
