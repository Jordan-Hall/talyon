//! What the engine on this computer reports about the account it is logged in
//! to: the money, the open trades, and the broker's own terms and prices.

use serde_json::{json, Value};
use std::collections::BTreeMap;

use super::json::{at, flag, int, list, num, text, words};
use super::markets::{friendly, plain, same_market, Quote};
use super::order_draft::{side_words, Spec};
use super::price_axis::format_price;

/// An open trade or a waiting order, the same shape for both. `direction` is
/// "buy" or "sell" for an open trade, the order's kind for a waiting one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Trade {
    pub ticket: i64,
    pub symbol: String,
    pub direction: String,
    pub volume: f64,
    pub entry: f64,
    pub sl: f64,
    pub tp: f64,
    pub stop_limit: f64,
    pub expiry: i64,
    /// Swap and commission included: what closing now would come to.
    pub net: f64,
    pub time: i64,
    pub comment: String,
}

impl Trade {
    pub fn pending(&self) -> bool {
        !matches!(self.direction.as_str(), "buy" | "sell")
    }

    pub fn buy(&self) -> bool {
        self.direction.starts_with("buy")
    }

    /// "▼ Sell 0.02 Gold at 2650.15", "▲ Buy limit 0.10 EUR/USD at 1.05120".
    pub fn title(&self, digits: usize) -> String {
        let what = self
            .direction
            .split_once('_')
            .map_or(String::new(), |(_, k)| format!(" {}", k.replace('_', " ")));
        format!(
            "{}{what} {:.2} {} at {}",
            side_words(self.buy()),
            self.volume,
            friendly(&self.symbol),
            format_price(self.entry, digits)
        )
    }

    pub fn levels(&self, digits: usize) -> String {
        let one = |name: &str, none: &str, v: f64| {
            if v > 0.0 {
                format!("{name} {}", format_price(v, digits))
            } else {
                none.into()
            }
        };
        format!(
            "{} · {}",
            one("Stop", "No stop", self.sl),
            one("Target", "No target", self.tp)
        )
    }

    pub fn close(&self) -> Value {
        json!({ "action": if self.pending() { "cancel" } else { "close" } })
    }

    pub fn breakeven(&self) -> Value {
        json!({ "action": "breakeven", "price": self.entry })
    }

    pub fn partial(lots: f64) -> Value {
        json!({ "action": "partial", "volume": lots })
    }

    pub fn edit(&self, sl: f64, tp: f64, entry: Option<f64>) -> Value {
        let mut o = json!({ "action": "edit", "sl": sl, "tp": tp });
        if self.pending() {
            o["entry"] = json!(entry.unwrap_or(self.entry));
        }
        o
    }

    /// Why these levels make no sense for this trade.
    pub fn edit_problem(&self, sl: f64, tp: f64, entry: f64, q: Option<&Quote>) -> Option<String> {
        if !(sl >= 0.0 && tp >= 0.0 && sl.is_finite() && tp.is_finite()) {
            return Some("A stop or target is a price above 0. Leave it blank for none.".into());
        }
        if self.pending() && !(entry > 0.0) {
            return Some("Enter the price.".into());
        }
        // An open trade's stop is judged from the price now: past the entry it locks in profit.
        let (from, of) = match (self.pending(), q) {
            (true, _) => (entry, "the entry"),
            (false, Some(q)) => (if self.buy() { q.bid } else { q.ask }, "the price now"),
            _ => return None,
        };
        if !(from > 0.0) {
            return None;
        }
        let side = |below: bool| if below { "below" } else { "above" };
        let buy = self.buy();
        if sl > 0.0 && (if buy { sl >= from } else { sl <= from }) {
            return Some(format!("The stop must be {} {of}.", side(buy)));
        }
        if tp > 0.0 && (if buy { tp <= from } else { tp >= from }) {
            return Some(format!("The target must be {} {of}.", side(!buy)));
        }
        None
    }

    /// The trade exactly as it was looked at: the engine refuses if it has moved since.
    pub fn expected(&self) -> Value {
        json!({
            "symbol": self.symbol, "direction": self.direction, "volume": self.volume, "entry": self.entry,
            "sl": self.sl, "tp": self.tp, "stop_limit": self.stop_limit, "expiry": self.expiry,
        })
    }
}

/// An order that stopped half-way (gd-core order_plan.rs): what is in place, what is not, and the two buttons.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Unfinished {
    pub id: String,
    pub title: String,
    pub in_place: Vec<String>,
    pub missing: Vec<String>,
    /// Empty while the broker's answer is still out.
    pub finish: String,
    pub finish_note: String,
    pub cancel: String,
    pub cancel_note: String,
}

impl Unfinished {
    /// What a finish came to: whole, or why not.
    pub fn came(answer: &Value) -> Result<String, String> {
        if answer.get("ok").and_then(Value::as_bool) == Some(true) {
            return Ok("Done. Everything is in place.".into());
        }
        let why = Some(text(answer, "stopped")).filter(|s| !s.is_empty()).unwrap_or_else(|| words(answer, "missing").join(". "));
        Err(format!("Still not finished. {}", if why.is_empty() { "Check your trades.".into() } else { format!("{}.", why.trim_end_matches('.')) }))
    }
}

/// The day so far, as the engine keeps it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Today {
    pub start_equity: f64,
    /// What today's percentage is measured against: the start, carried over money paid in or out today.
    pub share_start: f64,
    /// How that is known when the engine was not running at midnight.
    pub start_note: String,
    pub equity: Vec<f64>,
    pub loss_limit_pct: f64,
    pub losses: i64,
    pub loss_streak: i64,
    pub days: Vec<(i64, f64)>,
}

impl Today {
    /// The day's start for a percentage. An older engine sends no other than the start itself.
    pub fn for_percent(&self) -> f64 {
        if self.share_start > 0.0 { self.share_start } else { self.start_equity }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub login: i64,
    pub server: String,
    pub currency: String,
    pub balance: f64,
    pub equity: f64,
    pub margin: f64,
    pub margin_free: f64,
    pub transport_up: bool,
    pub broker_error: String,
    pub armed: bool,
    pub positions: Vec<Trade>,
    pub orders: Vec<Trade>,
    /// By the broker's own symbol names.
    pub specs: BTreeMap<String, Spec>,
    pub quotes: BTreeMap<String, Quote>,
    /// Requests the broker has not settled yet.
    pub uncertain: Vec<String>,
    pub groups: Vec<Vec<i64>>,
    pub today: Option<Today>,
    /// Orders that stopped half-way, for the trader to finish or cancel.
    pub unfinished: Vec<Unfinished>,
}

fn tick(v: &Value, name: &str) -> Option<Quote> {
    let symbol = Some(text(v, "symbol"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| name.into());
    let (bid, ask) = (num(v, "bid"), num(v, "ask"));
    (!symbol.is_empty() && bid > 0.0 && ask > 0.0).then(|| Quote {
        symbol,
        bid,
        ask,
        updated_ms: int(v, "time_ms"),
    })
}

/// One "tick" event of the engine's stream, under the broker's own name.
pub fn parse_tick(body: &str) -> Option<Quote> {
    tick(&serde_json::from_str(body).ok()?, "")
}

impl Snapshot {
    pub fn parse(body: &str) -> Option<Self> {
        let root: Value = serde_json::from_str(body).ok()?;
        root.is_object().then_some(())?;
        let engine = root.get("engine").cloned().unwrap_or(Value::Null);
        let trade = |v: &Value, open: bool| Trade {
            ticket: int(v, "ticket"),
            symbol: text(v, "symbol"),
            direction: if !open {
                text(v, "kind")
            } else if text(v, "side") == "sell" {
                "sell".into()
            } else {
                "buy".into()
            },
            volume: num(v, "volume"),
            entry: num(v, if open { "price_open" } else { "price" }),
            sl: num(v, "sl"),
            tp: num(v, "tp"),
            stop_limit: num(v, "stop_limit"),
            expiry: int(v, "expiry"),
            net: num(v, "profit") + num(v, "swap") + num(v, "commission"),
            time: int(v, if open { "time_open" } else { "time_setup" }),
            comment: text(v, "comment"),
        };
        let entries = |key: &str| {
            root.get(key)
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
        };
        Some(Self {
            login: int(&root, "login"),
            server: text(&root, "server"),
            currency: text(&root, "currency"),
            balance: num(&root, "balance"),
            equity: num(&root, "equity"),
            margin: num(&root, "margin"),
            margin_free: num(&root, "margin_free"),
            transport_up: flag(&engine, "transport_up"),
            broker_error: text(&engine, "broker_error"),
            armed: flag(&engine, "armed"),
            positions: list(&root, "positions")
                .into_iter()
                .map(|v| trade(v, true))
                .collect(),
            orders: list(&root, "orders")
                .into_iter()
                .map(|v| trade(v, false))
                .collect(),
            specs: entries("specs")
                .filter(|(_, v)| {
                    v.get("digits")
                        .and_then(Value::as_u64)
                        .is_some_and(|d| d <= 12)
                })
                .map(|(name, v)| {
                    let spec = Spec {
                        symbol: name.clone(),
                        digits: int(v, "digits") as usize,
                        point: num(v, "point"),
                        tick_size: num(v, "tick_size"),
                        tick_value: num(v, "tick_value"),
                        volume_min: num(v, "volume_min"),
                        volume_step: num(v, "volume_step"),
                        volume_max: num(v, "volume_max"),
                        reference_price: num(v, "reference_price"),
                    };
                    (name.clone(), spec)
                })
                .collect(),
            quotes: entries("quotes")
                .filter_map(|(name, v)| Some((name.clone(), tick(v, name)?)))
                .collect(),
            uncertain: words(&engine, "uncertain"),
            groups: root
                .get("trade_groups")
                .and_then(Value::as_array)
                .map(|g| {
                    g.iter()
                        .filter_map(Value::as_array)
                        .map(|x| x.iter().filter_map(Value::as_i64).collect())
                        .collect()
                })
                .unwrap_or_default(),
            unfinished: list(&root, "unfinished")
                .into_iter()
                .map(|u| Unfinished {
                    id: text(u, "id"),
                    title: text(u, "title"),
                    in_place: words(u, "in_place"),
                    missing: words(u, "missing"),
                    finish: text(u, "finish"),
                    finish_note: text(u, "finish_note"),
                    cancel: text(u, "cancel"),
                    cancel_note: text(u, "cancel_note"),
                })
                .collect(),
            today: at(&root, "today").filter(|t| t.is_object()).map(|t| Today {
                start_equity: num(t, "start_equity"),
                share_start: num(t, "share_start"),
                start_note: text(t, "start_note"),
                equity: t
                    .get("equity")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_f64).collect())
                    .unwrap_or_default(),
                loss_limit_pct: num(t, "loss_limit_pct"),
                losses: int(t, "losses"),
                loss_streak: int(t, "loss_streak"),
                days: list(t, "days")
                    .into_iter()
                    .map(|d| (int(d, "day_ms"), num(d, "equity")))
                    .collect(),
            }),
        })
    }

    pub fn trades(&self) -> impl Iterator<Item = &Trade> {
        self.positions.iter().chain(&self.orders)
    }

    /// The broker's own name for a chart market, when exactly one of its
    /// markets is it. An order is never sent on a guess.
    pub fn broker_symbol(&self, chart: &str) -> Option<String> {
        let one = |found: Vec<&String>| (found.len() == 1).then(|| found[0].clone());
        one(self
            .specs
            .keys()
            .filter(|k| k.eq_ignore_ascii_case(chart.trim()))
            .collect())
        .or_else(|| {
            one(self
                .specs
                .keys()
                .filter(|k| same_market(k, chart))
                .collect())
        })
    }

    pub fn spec(&self, chart: &str) -> Option<&Spec> {
        self.broker_symbol(chart).and_then(|s| self.specs.get(&s))
    }

    /// The broker's latest price, named as the chart names it.
    pub fn quote(&self, chart: &str) -> Option<Quote> {
        self.broker_symbol(chart)
            .and_then(|s| self.quotes.get(&s))
            .or_else(|| {
                self.quotes
                    .iter()
                    .find(|(n, _)| same_market(n, chart))
                    .map(|(_, q)| q)
            })
            .map(|q| Quote {
                symbol: chart.trim().to_ascii_uppercase(),
                ..q.clone()
            })
    }

    pub fn digits(&self, symbol: &str) -> usize {
        self.specs
            .get(symbol)
            .or_else(|| self.spec(&plain(symbol)))
            .map_or(2, |s| s.digits)
    }

    /// The result of everything open.
    pub fn open_result(&self) -> f64 {
        self.positions.iter().map(|p| p.net).sum()
    }

    /// The broker's figures are shown only when the engine is logged in on the
    /// account that was chosen. Another account's are never shown under its name.
    pub fn is_of(&self, login: i64) -> bool {
        self.transport_up && login > 0 && self.login == login
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample() -> Snapshot {
        Snapshot::parse(
            &json!({
                "login": 7, "server": "Paper", "currency": "GBP", "balance": 1000, "equity": 1010,
                "engine": {"transport_up": true, "armed": true, "uncertain": ["desktop:1"]},
                "positions": [
                    {"ticket": 1, "symbol": "XAUUSD+", "side": "buy", "volume": 0.1, "price_open": 4000, "sl": 0, "tp": 4100, "profit": 12, "swap": -1, "commission": -0.5, "time_open": 5, "comment": "x"},
                    {"ticket": 2, "symbol": "XAUUSD+", "side": "sell", "volume": 0.2, "price_open": 4010, "sl": 4020, "tp": 0}
                ],
                "orders": [{"ticket": 3, "symbol": "EURUSD", "kind": "buy_limit", "volume": 0.1, "price": 1.0512}],
                "specs": {"XAUUSD+": {"digits": 2, "tick_size": 0.01, "tick_value": 1, "volume_min": 0.01, "volume_step": 0.01, "volume_max": 50}, "EURUSD": {"digits": 5}, "BAD": {"digits": 99}},
                "quotes": {"XAUUSD+": {"bid": 4001, "ask": 4001.2, "time_ms": 9}},
                "trade_groups": [[1, 2]],
            })
            .to_string(),
        )
        .unwrap()
    }

    #[test]
    fn reads_the_account_and_what_is_open() {
        let s = sample();
        assert_eq!(
            (s.positions.len(), s.orders.len(), s.specs.len()),
            (2, 1, 2)
        );
        assert_eq!(s.positions[0].net, 10.5);
        assert_eq!(s.positions[0].title(2), "▲ Buy 0.10 Gold at 4000.00");
        assert_eq!(s.positions[1].title(2), "▼ Sell 0.20 Gold at 4010.00");
        assert_eq!(s.positions[0].levels(2), "No stop · Target 4100.00");
        assert_eq!(s.orders[0].title(5), "▲ Buy limit 0.10 EUR/USD at 1.05120");
        assert!(s.is_of(7) && !s.is_of(8) && !s.is_of(0));
        assert_eq!(s.uncertain, ["desktop:1"]);
        assert!(Snapshot::parse("[]").is_none() && Snapshot::parse("").is_none());
    }

    #[test]
    fn an_order_that_stopped_half_way_is_read_whole() {
        assert!(sample().unfinished.is_empty());
        let s = Snapshot::parse(&json!({ "login": 7, "unfinished": [{ "id": "p", "title": "Partly in place", "in_place": ["one"], "missing": ["two"], "finish": null, "finish_note": "wait", "cancel": "Leave it", "cancel_note": "n" }] }).to_string()).unwrap();
        let u = &s.unfinished[0];
        assert_eq!((u.in_place.len(), u.missing.len(), u.finish.as_str(), u.cancel.as_str()), (1, 1, "", "Leave it"));
        assert_eq!(Unfinished::came(&json!({ "ok": true })), Ok("Done. Everything is in place.".into()));
        assert_eq!(Unfinished::came(&json!({ "ok": false, "stopped": "No money." })), Err("Still not finished. No money.".into()));
    }

    #[test]
    fn a_percentage_is_measured_from_the_start_carried_over_money_paid_in() {
        let t = Today { start_equity: 20_000.0, share_start: 20_500.0, ..Today::default() };
        assert_eq!((t.for_percent(), Today { share_start: 0.0, ..t.clone() }.for_percent()), (20_500.0, 20_000.0));
    }

    #[test]
    fn a_market_is_never_guessed() {
        let mut s = sample();
        assert_eq!(s.broker_symbol("xauusd").as_deref(), Some("XAUUSD+"));
        assert_eq!(s.quote("XAUUSD").unwrap().symbol, "XAUUSD");
        s.specs.insert("XAUUSD.r".into(), Spec::default());
        assert_eq!(s.broker_symbol("XAUUSD"), None);
        assert_eq!(s.broker_symbol("BTCUSD"), None);
    }

    #[test]
    fn levels_are_judged_from_the_price_now() {
        let s = sample();
        let q = Quote::new("XAUUSD", 4050.0, 4050.2);
        // A stop past the entry locks in profit.
        assert_eq!(
            s.positions[0].edit_problem(4020.0, 0.0, 0.0, Some(&q)),
            None
        );
        assert_eq!(
            s.positions[0]
                .edit_problem(4060.0, 0.0, 0.0, Some(&q))
                .unwrap(),
            "The stop must be below the price now."
        );
        assert_eq!(
            s.orders[0].edit_problem(0.0, 1.0, 1.05, None).unwrap(),
            "The target must be above the entry."
        );
        assert!(s.positions[0].edit_problem(-1.0, 0.0, 0.0, None).is_some());
        assert_eq!(s.orders[0].close(), json!({"action": "cancel"}));
        assert_eq!(
            s.positions[0].edit(1.0, 2.0, Some(3.0)),
            json!({"action": "edit", "sl": 1.0, "tp": 2.0})
        );
    }
}
