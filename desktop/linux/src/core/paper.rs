//! A paper account behind the same engine as an MT5 account, so the chart, the
//! trades and the trader's own rules treat both alike. The engine asks for the
//! account, its history, candles and orders; this answers from the hub.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use super::accounts::Paper;
use super::hub::HubError;
use super::json::{capital, int, list, num, text};
use super::markets::{bar_json, now_ms, Bar, Quote};

pub const ROOT: &str = "/v1/paper/accounts";
/// The hub numbers positions and waiting orders apart; the engine has one list.
pub const ORDER_BASE: i64 = 1_000_000_000;
const FRESH_MS: i64 = 4_000;
const OLDEST_MS: i64 = 20_000;
/// A lost answer is asked about again only while the engine still waits for it.
const RETRY_MS: i64 = 12_000;

/// (method, path, body) to the hub's answer.
pub type Call = Box<dyn Fn(&str, &str, Option<&Value>) -> Result<Value, HubError> + Send + Sync>;
/// (symbol, timeframe, count, before) to candles.
pub type Bars = Box<dyn Fn(&str, &str, i64, Option<i64>) -> Result<Vec<Bar>, String> + Send + Sync>;

pub fn accounts(answer: &Value) -> Vec<Paper> {
    list(answer, "accounts")
        .into_iter()
        .filter_map(Paper::read)
        .collect()
}

/// Whether a change to `path` on the engine changes what a paper account's other
/// devices share: its settings (the Guardian's limits and its strategies are in
/// them) and its rules.
pub fn shared_by(path: &str) -> bool {
    matches!(path, "/settings" | "/propguard" | "/standings/hold")
        || path.starts_with("/rulebook/rules")
        || path.starts_with("/rulebook/pending")
        || (path.starts_with("/strategies/") && path.ends_with("/split"))
}

/// The rules and waiting changes to keep on the hub, out of what the engine
/// shows: it wraps each rule with its words and dates, and an account saved
/// with the wrapping could not be opened again.
pub fn plain_book(shown: &Value) -> Option<(Value, Value)> {
    let lines = shown.get("rules")?.as_array()?;
    let rules: Option<Vec<Value>> = lines
        .iter()
        .map(|l| l.get("rule").filter(|r| r.is_object()).cloned())
        .collect();
    let pending: Vec<Value> = list(shown, "pending")
        .into_iter()
        .map(|c| json!({ "id": c["id"], "to": c["to"], "requested_ms": c["requested_ms"], "effective_ms": c["effective_ms"] }))
        .collect();
    Some((json!(rules?), json!(pending)))
}

/// Why an order did not happen: the hub said no, or nobody knows.
enum Fail {
    Rejected(String),
    Unavailable(String),
    Unknown,
}

#[derive(Default)]
struct Kept {
    account: Option<Value>,
    quotes: BTreeMap<String, Quote>,
    read_ms: i64,
    stale: bool,
    asked: u64,
    shown: u64,
}

pub struct PaperDesk {
    pub id: i64,
    call: Call,
    bars: Bars,
    now: fn() -> i64,
    kept: Mutex<Kept>,
    reading: Mutex<()>,
}

fn cents(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

impl PaperDesk {
    pub fn new(id: i64, call: Call, bars: Bars) -> Self {
        Self {
            id,
            call,
            bars,
            now: now_ms,
            kept: Mutex::new(Kept {
                stale: true,
                ..Kept::default()
            }),
            reading: Mutex::new(()),
        }
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A live public price. Only a market the hub said it fills now takes it:
    /// the hub alone decides what is open.
    pub fn price(&self, q: &Quote) {
        if let Some(was) = self.kept().quotes.get_mut(&q.symbol) {
            *was = q.clone();
        }
    }

    pub fn markets(&self) -> Vec<String> {
        self.kept()
            .account
            .as_ref()
            .map(|a| {
                list(a, "markets")
                    .iter()
                    .map(|m| text(m, "symbol"))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Answers one request of the engine's: {"ok"}, {"rejected"}, {"unavailable"} or {"unknown"}.
    pub fn answer(&self, request: &str) -> Value {
        let r: Value = serde_json::from_str(request).unwrap_or(Value::Null);
        let done = match text(&r, "ask").as_str() {
            "snapshot" => self.snapshot(),
            "deals" => self.deals(int(&r, "from"), int(&r, "to")),
            "bars" => (self.bars)(
                &text(&r, "symbol"),
                &text(&r, "tf"),
                int(&r, "count"),
                r.get("before").and_then(Value::as_i64),
            )
            .map(|b| b.iter().map(bar_json).collect())
            .map_err(Fail::Unavailable),
            "send" if r["command"].is_object() => {
                self.send(&r["command"], &text(&r, "mutation_id"))
            }
            _ => Err(Fail::Unavailable(
                "a paper account does not have that".into(),
            )),
        };
        match done {
            Ok(v) => json!({ "ok": v }),
            Err(Fail::Rejected(why)) => json!({ "rejected": why }),
            Err(Fail::Unavailable(why)) => json!({ "unavailable": why }),
            Err(Fail::Unknown) => {
                // It may have been placed. The next look must be a fresh one.
                self.kept().stale = true;
                json!({ "unknown": true })
            }
        }
    }

    fn turn(&self) -> u64 {
        let mut k = self.kept();
        k.asked += 1;
        k.asked
    }

    fn read(&self) -> Result<Value, Fail> {
        let _one = self.reading.lock().unwrap_or_else(|e| e.into_inner());
        {
            let k = self.kept();
            if let Some(a) = k
                .account
                .as_ref()
                .filter(|_| !k.stale && (self.now)() - k.read_ms < FRESH_MS)
            {
                return Ok(a.clone());
            }
        }
        let (turn, began) = (self.turn(), (self.now)());
        match (self.call)("GET", ROOT, None) {
            Ok(answer) => self.take(&answer, turn, began, true),
            // One missed look is not a lost account, unless an order is in doubt.
            Err(e)
                if (e.code == 0 || e.code >= 500) && {
                    let k = self.kept();
                    k.account.is_some() && !k.stale && (self.now)() - k.read_ms <= OLDEST_MS
                } => {}
            Err(e) => {
                return Err(Fail::Unavailable(if e.code == 401 {
                    "Sign in to use this paper account".into()
                } else {
                    e.error
                }))
            }
        }
        self.kept()
            .account
            .clone()
            .ok_or_else(|| Fail::Unavailable("This paper account no longer exists".into()))
    }

    /// Answers can cross; one older than what is shown is dropped.
    fn take(&self, answer: &Value, turn: u64, began: i64, prices: bool) {
        let mut k = self.kept();
        if turn < k.shown {
            return;
        }
        let mine = list(answer, "accounts")
            .into_iter()
            .find(|a| int(a, "id") == self.id);
        if mine.is_none() && !prices {
            return;
        }
        k.shown = turn;
        k.account = mine.cloned();
        k.read_ms = began;
        k.stale = false;
        if prices {
            k.quotes = list(answer, "symbols")
                .into_iter()
                .map(|q| Quote {
                    symbol: text(q, "symbol"),
                    bid: num(q, "bid"),
                    ask: num(q, "ask"),
                    updated_ms: began,
                })
                .filter(|q| q.bid > 0.0 && q.ask >= q.bid)
                .map(|q| (q.symbol.clone(), q))
                .collect();
        }
    }

    fn snapshot(&self) -> Result<Value, Fail> {
        let a = self.read()?;
        let now = (self.now)();
        let quotes = self.kept().quotes.clone();
        let per_unit: BTreeMap<String, f64> = list(&a, "markets")
            .iter()
            .map(|m| (text(m, "symbol"), num(m, "per_unit")))
            .collect();
        let leverage = num(&a, "leverage").clamp(1.0, 2000.0);
        let (mut floating, mut margin) = (0.0, 0.0);
        let positions: Vec<Value> = list(&a, "positions")
            .into_iter()
            .map(|p| {
                let symbol = text(p, "symbol");
                let buy = text(p, "side") == "buy";
                let (entry, volume) = (num(p, "entry_price"), num(p, "volume"));
                let mut profit = 0.0;
                if let (Some(q), Some(unit)) = (quotes.get(&symbol), per_unit.get(&symbol)) {
                    profit = cents(if buy { q.bid - entry } else { entry - q.ask } * unit * volume);
                    margin += cents(volume * unit * entry / leverage);
                }
                floating += profit;
                json!({
                    "ticket": int(p, "id"), "symbol": symbol, "side": if buy { "buy" } else { "sell" }, "volume": volume, "price_open": entry,
                    "sl": num(p, "sl"), "tp": num(p, "tp"), "profit": profit, "swap": 0, "commission": 0,
                    "time_open": int(p, "opened_ms") / 1000, "comment": text(p, "comment"), "magic": 0,
                })
            })
            .collect();
        let orders: Vec<Value> = list(&a, "orders")
            .into_iter()
            .map(|o| {
                json!({
                    "ticket": ORDER_BASE + int(o, "id"), "symbol": text(o, "symbol"), "kind": text(o, "kind"), "volume": num(o, "volume"),
                    "price": num(o, "price"), "sl": num(o, "sl"), "tp": num(o, "tp"), "time_setup": int(o, "created_ms") / 1000,
                    "comment": text(o, "comment"), "stop_limit": 0, "expiry": 0,
                })
            })
            .collect();
        let specs: serde_json::Map<String, Value> = list(&a, "markets")
            .into_iter()
            .map(|m| {
                let symbol = text(m, "symbol");
                let digits = int(m, "digits").clamp(0, 12);
                let tick: f64 = format!("1e-{digits}").parse().unwrap_or(0.01);
                let mid = quotes.get(&symbol).map_or(0.0, Quote::mid);
                let spec = json!({
                    "symbol": symbol, "digits": digits, "point": tick, "tick_size": tick, "tick_value": num(m, "per_unit") * tick,
                    "volume_min": 0.01, "volume_step": 0.01, "volume_max": 100, "contract_size": num(m, "contract_size"),
                    "stops_level_points": 0, "freeze_level_points": 0, "reference_price": mid,
                    "margin_per_lot": num(m, "per_unit") * mid / leverage,
                });
                (symbol, spec)
            })
            .collect();
        // The hub lists only prices it will fill at now, so each is as fresh as this answer.
        let quotes: serde_json::Map<String, Value> = quotes
            .values()
            .map(|q| {
                (
                    q.symbol.clone(),
                    json!({ "symbol": q.symbol, "bid": q.bid, "ask": q.ask, "time_ms": now }),
                )
            })
            .collect();
        let balance = num(&a, "balance");
        let equity = cents(balance + floating);
        Ok(json!({
            "login": self.id, "account_mode": "demo", "server": "Paper", "currency": text(&a, "currency"),
            "balance": balance, "equity": equity, "margin": cents(margin), "margin_free": cents(equity - margin),
            "margin_level": if margin > 0.0 { equity / margin * 100.0 } else { 0.0 },
            "positions": positions, "orders": orders, "specs": specs, "quotes": quotes, "timestamp_ms": now, "server_utc_offset_seconds": 0,
        }))
    }

    /// Closed trades and open ones as the deals a broker would list, and when
    /// they were read, which is null when the list cannot be called complete.
    fn deals(&self, from: i64, to: i64) -> Result<Value, Fail> {
        let a = self.read()?;
        let read = self.kept().read_ms;
        // Parts of one trade share the moment it was opened; an open one keeps its own number.
        let mut parts: Vec<((i64, String, String), i64, f64, &Value)> = Vec::new();
        let mut part = |t: &'_ Value, id: i64| -> i64 {
            // SAFETY of meaning: `t` borrows from `a`, which outlives `parts`.
            let key = (int(t, "opened_ms"), text(t, "symbol"), text(t, "side"));
            match parts.iter_mut().find(|p| p.0 == key) {
                Some(p) => {
                    p.2 += num(t, "volume");
                    p.1
                }
                None => {
                    parts.push((key, id, num(t, "volume"), find(&a, t)));
                    id
                }
            }
        };
        for p in list(&a, "positions") {
            part(p, int(p, "id"));
        }
        let mut rows = Vec::new();
        let mut unnamed = false;
        for t in list(&a, "recent_trades") {
            let opened = int(t, "opened_ms");
            // A closed trade does not say which order made it, so one opened since the send could be the one
            // asked about. The engine asks from an hour before the send; a minute is left for clocks.
            unnamed |= opened / 1000 >= from + 3_600 - 60;
            let position = part(t, opened);
            let side = if text(t, "side") == "buy" {
                "sell"
            } else {
                "buy"
            };
            rows.push(deal(
                int(t, "id") * 2 + 1,
                position,
                t,
                side,
                "out",
                num(t, "volume"),
                "exit_price",
                num(t, "pnl"),
                "closed_ms",
                "reason",
            ));
        }
        for (_, id, volume, at) in &parts {
            rows.push(deal(
                id * 2,
                *id,
                at,
                &text(at, "side"),
                "in",
                *volume,
                "entry_price",
                0.0,
                "opened_ms",
                "comment",
            ));
        }
        rows.retain(|d| (from..=to).contains(&int(d, "time")));
        rows.sort_by_key(|d| int(d, "time"));
        let complete = !unnamed && num(&a, "trades_since_ms") <= from as f64 * 1000.0;
        Ok(json!([
            rows,
            if complete { json!(read) } else { Value::Null }
        ]))
    }

    fn send(&self, c: &Value, mutation: &str) -> Result<Value, Fail> {
        let (turn, began) = (self.turn(), (self.now)());
        let kind = text(c, "type");
        let held = self.kept().account.clone().unwrap_or(Value::Null);
        let before: HashSet<i64> = list(&held, "positions")
            .into_iter()
            .chain(list(&held, "orders"))
            .map(|p| int(p, "id"))
            .collect();
        let new = matches!(kind.as_str(), "market" | "pending");
        let answer = if new {
            self.place(c, &kind, &order_id(mutation), began)?
        } else {
            self.change(c, &kind, &held)?
        };
        self.take(&answer, turn, began, false);
        let mut result = json!({ "ok": true, "retcode": 10009, "order": null, "deal": null, "position": null, "price": null });
        let Some(mine) = list(&answer, "accounts")
            .into_iter()
            .find(|a| int(a, "id") == self.id)
            .filter(|_| new)
        else {
            return Ok(result);
        };
        let comment = text(c, "comment").trim().to_string();
        let named = |p: &Value| !comment.is_empty() && text(p, "comment") == comment;
        let made = list(
            mine,
            if kind == "market" {
                "positions"
            } else {
                "orders"
            },
        )
        .into_iter()
        .filter(|p| named(p) || !before.contains(&int(p, "id")))
        .max_by_key(|p| (named(p), int(p, "id")));
        if let Some(made) = made {
            let id = int(made, "id");
            if kind == "pending" {
                result["order"] = json!(ORDER_BASE + id);
            } else {
                result["position"] = json!(id);
                result["deal"] = json!(id * 2);
                result["price"] = json!(num(made, "entry_price"));
            }
        }
        Ok(result)
    }

    fn place(&self, c: &Value, kind: &str, id: &str, began: i64) -> Result<Value, Fail> {
        let order = text(c, "kind");
        if kind == "pending"
            && !["buy_limit", "sell_limit", "buy_stop", "sell_stop"].contains(&order.as_str())
        {
            return Err(Fail::Rejected(
                "A paper account does not take stop-limit orders.".into(),
            ));
        }
        if num(c, "expiry") > 0.0 {
            return Err(Fail::Rejected(
                "A paper account does not take orders with an end date.".into(),
            ));
        }
        let side = match kind {
            "market" => text(c, "side"),
            _ => if order.starts_with("buy") {
                "buy"
            } else {
                "sell"
            }
            .into(),
        };
        let mut body = json!({ "symbol": text(c, "symbol"), "side": side, "volume": num(c, "volume"), "comment": text(c, "comment"), "client_mutation_id": id });
        if kind == "pending" {
            body["price"] = json!(num(c, "price"));
        }
        // Left out, there is none.
        for level in ["sl", "tp"] {
            if num(c, level) > 0.0 {
                body[level] = json!(num(c, level));
            }
        }
        for again in 0.. {
            match self.order("POST", &format!("/{}/orders", self.id), Some(&body)) {
                // The same number again: the hub places it once.
                Err(Fail::Unknown) if again < 2 && (self.now)() - began < RETRY_MS => {
                    std::thread::sleep(Duration::from_millis(600 * (again + 1)))
                }
                done => return done,
            }
        }
        unreachable!("the loop above returns")
    }

    fn change(&self, c: &Value, kind: &str, held: &Value) -> Result<Value, Fail> {
        let ticket = int(c, "ticket");
        let mut levels = json!({ "sl": num(c, "sl"), "tp": num(c, "tp") });
        let (position, order) = (
            format!("/{}/positions/{ticket}", self.id),
            format!("/{}/orders/{}", self.id, ticket - ORDER_BASE),
        );
        match kind {
            "modify_position" => self.order("PATCH", &position, Some(&levels)),
            "modify_order" => {
                levels["price"] = json!(num(c, "price"));
                self.order("PATCH", &order, Some(&levels))
            }
            "cancel_order" => self.order("DELETE", &order, None),
            "close_position" => {
                let mut pct = 100.0;
                if num(c, "volume") > 0.0 {
                    let open = list(held, "positions")
                        .into_iter()
                        .find(|p| int(p, "id") == ticket)
                        .map(|p| num(p, "volume"))
                        .filter(|v| *v > 0.0);
                    let open =
                        open.ok_or_else(|| Fail::Rejected("That trade is no longer open.".into()))?;
                    pct = (num(c, "volume") / open * 100.0).min(100.0);
                }
                self.order(
                    "POST",
                    &format!("{position}/close"),
                    Some(&json!({ "close_pct": pct, "reason": "Closed by you" })),
                )
            }
            _ => Err(Fail::Rejected("A paper account does not have that.".into())),
        }
    }

    /// The hub said no, so nothing happened. A lost answer, or a session that
    /// ended on the way, says nothing.
    fn order(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, Fail> {
        (self.call)(method, &format!("{ROOT}{path}"), body).map_err(|e| match e.code {
            401 | 408 => Fail::Unknown,
            400..=499 => Fail::Rejected(capital(&e.error)),
            _ => Fail::Unknown,
        })
    }
}

/// The same row, borrowed from the account that is kept.
fn find<'a>(account: &'a Value, row: &Value) -> &'a Value {
    ["positions", "recent_trades"]
        .iter()
        .flat_map(|k| list(account, k))
        .find(|r| *r == row)
        .unwrap_or(&Value::Null)
}

#[allow(clippy::too_many_arguments)]
fn deal(
    ticket: i64,
    position: i64,
    at: &Value,
    side: &str,
    entry: &str,
    volume: f64,
    price: &str,
    profit: f64,
    time: &str,
    comment: &str,
) -> Value {
    json!({
        "ticket": ticket, "order": 0, "position_id": position, "symbol": text(at, "symbol"), "side": side, "entry": entry,
        "volume": (volume * 1e8).round() / 1e8, "price": num(at, price), "profit": profit, "swap": 0, "commission": 0,
        "time": int(at, time) / 1000, "comment": text(at, comment),
    })
}

/// The engine's own id when the hub accepts it, so a second send never places it twice.
fn order_id(mutation: &str) -> String {
    let ok = (8..=80).contains(&mutation.len())
        && mutation
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.:-".contains(c));
    if ok {
        mutation.into()
    } else {
        hex::encode(Sha256::digest(mutation.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    type Log = Arc<Mutex<Vec<(String, String, Value)>>>;

    fn world(positions: Value) -> Value {
        json!({
            "accounts": [{
                "id": 5, "currency": "GBP", "balance": 1000, "leverage": 100, "positions": positions,
                "orders": [{"id": 3, "symbol": "XAUUSD", "kind": "buy_limit", "volume": 0.1, "price": 3900}],
                "markets": [{"symbol": "XAUUSD", "digits": 2, "per_unit": 80, "contract_size": 100}],
                "recent_trades": [
                    {"id": 1, "symbol": "XAUUSD", "side": "buy", "volume": 0.1, "entry_price": 4000, "exit_price": 4010, "pnl": 80, "opened_ms": 1_000_000, "closed_ms": 2_000_000},
                    {"id": 2, "symbol": "XAUUSD", "side": "buy", "volume": 0.1, "entry_price": 4000, "exit_price": 4020, "pnl": 160, "opened_ms": 1_000_000, "closed_ms": 3_000_000}
                ],
                "trades_since_ms": 0
            }],
            "symbols": [{"symbol": "XAUUSD", "bid": 4001, "ask": 4001.2}]
        })
    }

    fn open() -> Value {
        json!([{"id": 9, "symbol": "XAUUSD", "side": "buy", "volume": 0.2, "entry_price": 4000, "opened_ms": 5_000_000, "comment": "chart abc"}])
    }

    fn desk(
        answer: impl Fn(&str, &str) -> Result<Value, HubError> + Send + Sync + 'static,
    ) -> (PaperDesk, Log) {
        let log: Log = Arc::default();
        let l = log.clone();
        let call: Call = Box::new(move |m, p, b| {
            l.lock()
                .unwrap()
                .push((m.into(), p.into(), b.cloned().unwrap_or(Value::Null)));
            answer(m, p)
        });
        (
            PaperDesk::new(5, call, Box::new(|_, _, _, _| Ok(vec![Bar::default()]))),
            log,
        )
    }

    #[test]
    fn the_account_moves_with_live_prices_between_two_looks() {
        let (d, log) = desk(|_, _| Ok(world(open())));
        let s = d.answer(r#"{"ask":"snapshot"}"#);
        assert_eq!(s["ok"]["equity"], 1016.0);
        assert_eq!(s["ok"]["orders"][0]["ticket"], ORDER_BASE + 3);
        d.price(&Quote::new("XAUUSD", 4002.0, 4002.2));
        d.price(&Quote::new("BTCUSD", 1.0, 2.0));
        let s = d.answer(r#"{"ask":"snapshot"}"#);
        assert_eq!(s["ok"]["equity"], 1032.0);
        assert!(s["ok"]["quotes"].get("BTCUSD").is_none());
        assert_eq!(log.lock().unwrap().len(), 1);
        assert_eq!(d.markets(), ["XAUUSD"]);
    }

    #[test]
    fn an_order_goes_without_a_stop_and_with_the_same_number_when_the_answer_is_lost() {
        let tries = Arc::new(Mutex::new(0));
        let t = tries.clone();
        let (d, log) = desk(move |m, _| {
            if m == "GET" {
                return Ok(world(json!([])));
            }
            *t.lock().unwrap() += 1;
            if *t.lock().unwrap() == 1 {
                Err(HubError::new(0, "lost"))
            } else {
                Ok(world(open()))
            }
        });
        d.answer(r#"{"ask":"snapshot"}"#);
        let r = d.answer(&json!({"ask": "send", "mutation_id": "desktop:12345678", "command": {"type": "market", "side": "buy", "symbol": "XAUUSD", "volume": 0.2, "sl": 0, "tp": 0, "comment": "chart abc"}}).to_string());
        assert_eq!(r["ok"]["position"], 9);
        let log = log.lock().unwrap();
        let sent: Vec<_> = log.iter().filter(|c| c.0 == "POST").collect();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].2, sent[1].2);
        assert_eq!(sent[0].2["client_mutation_id"], "desktop:12345678");
        assert!(sent[0].2.get("sl").is_none());
    }

    #[test]
    fn a_no_is_a_no_and_a_lost_answer_is_unknown() {
        let (d, _) = desk(|m, _| {
            if m == "GET" {
                Ok(world(open()))
            } else {
                Err(HubError::new(409, "market is closed"))
            }
        });
        d.answer(r#"{"ask":"snapshot"}"#);
        let close = r#"{"ask":"send","command":{"type":"close_position","ticket":9,"volume":0.1}}"#;
        assert_eq!(d.answer(close), json!({"rejected": "Market is closed"}));
        for code in [0, 401, 408, 500] {
            let (d, _) = desk(move |m, _| {
                if m == "GET" {
                    Ok(world(open()))
                } else {
                    Err(HubError::new(code, "x"))
                }
            });
            d.answer(r#"{"ask":"snapshot"}"#);
            assert_eq!(d.answer(close), json!({"unknown": true}), "{code}");
        }
    }

    #[test]
    fn a_part_is_closed_by_percent_and_an_end_date_is_refused() {
        let (d, log) = desk(|_, _| Ok(world(open())));
        d.answer(r#"{"ask":"snapshot"}"#);
        d.answer(r#"{"ask":"send","command":{"type":"close_position","ticket":9,"volume":0.05}}"#);
        assert_eq!(log.lock().unwrap().last().unwrap().2["close_pct"], 25.0);
        let r = d
            .answer(r#"{"ask":"send","command":{"type":"pending","kind":"buy_limit","expiry":5}}"#);
        assert!(r["rejected"].as_str().unwrap().contains("end date"));
        d.answer(&format!(
            r#"{{"ask":"send","command":{{"type":"cancel_order","ticket":{}}}}}"#,
            ORDER_BASE + 3
        ));
        let log = log.lock().unwrap();
        let last = log.last().unwrap();
        assert_eq!(
            (last.0.as_str(), last.1.as_str()),
            ("DELETE", "/v1/paper/accounts/5/orders/3")
        );
    }

    #[test]
    fn parts_of_one_trade_are_one_trade() {
        let (d, _) = desk(|_, _| Ok(world(json!([]))));
        let r = d.answer(r#"{"ask":"deals","from":0,"to":9999}"#);
        let closed = super::super::trade_book::closed(&r["ok"][0]);
        assert_eq!(closed.len(), 1);
        assert_eq!(
            (closed[0].volume, closed[0].net, closed[0].close),
            (0.2, 240.0, 4015.0)
        );
        assert!(r["ok"][1].is_i64());
        // A trade opened since the send could be the one asked about: the list is not called complete.
        assert!(d.answer(r#"{"ask":"deals","from":-3000,"to":9999}"#)["ok"][1].is_null());
    }

    #[test]
    fn signed_out_and_gone_are_said_plainly() {
        let (d, _) = desk(|_, _| Err(HubError::new(401, "x")));
        assert_eq!(
            d.answer(r#"{"ask":"snapshot"}"#),
            json!({"unavailable": "Sign in to use this paper account"})
        );
        let (d, _) = desk(|_, _| Ok(json!({"accounts": []})));
        assert_eq!(
            d.answer(r#"{"ask":"snapshot"}"#),
            json!({"unavailable": "This paper account no longer exists"})
        );
        assert!(d.answer("rubbish").get("unavailable").is_some());
    }

    #[test]
    fn rules_are_kept_without_their_wrapping() {
        let shown = json!({"rules": [{"rule": {"id": 1}, "text": "x"}], "pending": [{"id": 1, "to": 2, "requested_ms": 3, "effective_ms": 4, "text": "y"}]});
        assert_eq!(
            plain_book(&shown),
            Some((
                json!([{"id": 1}]),
                json!([{"id": 1, "to": 2, "requested_ms": 3, "effective_ms": 4}])
            ))
        );
        assert_eq!(plain_book(&json!({"rules": [{"text": "x"}]})), None);
    }

    #[test]
    fn the_guardians_limits_reach_the_other_devices() {
        for path in [
            "/settings",
            "/propguard",
            "/standings/hold",
            "/rulebook/rules",
            "/rulebook/rules/r1",
            "/rulebook/pending/r1",
            "/strategies/s1/split",
        ] {
            assert!(shared_by(path), "{path}");
        }
        for path in [
            "/arm",
            "/rulebook/read",
            "/trade-groups/split",
            "/strategies/test",
        ] {
            assert!(!shared_by(path), "{path}");
        }
    }
}
