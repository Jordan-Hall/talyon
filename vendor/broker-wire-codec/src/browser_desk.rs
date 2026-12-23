//! The account as the apps show it, worked out from the session's own book and prices:
//! profit, equity and margin in the account currency, and times in UTC.
//!
//! The same sums as the native client's, so a trade reads the same in the
//! browser as on the phone and desktop.
use crate::{
    account::AccountState,
    error::{ProtocolError, Result},
    margin::{Exposure, hedging_margin, order_margin},
    records::{AccountTerms, Deal, Order, Symbol},
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

/// A two-sided price on the broker's own clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Price {
    pub bid: f64,
    pub ask: f64,
    pub time_ms: i64,
}

/// Everything one picture of the account is made from.
pub(crate) struct Desk<'a> {
    pub account: AccountState,
    pub mode: &'a str,
    pub server: &'a str,
    pub terms: &'a AccountTerms,
    /// Broker clock minus UTC.
    pub offset_seconds: i64,
    pub symbols: Vec<&'a Symbol>,
    pub orders: Vec<&'a Order>,
    pub positions: Vec<&'a Deal>,
    pub prices: HashMap<&'a str, Price>,
}

fn error(message: impl Into<String>) -> ProtocolError {
    ProtocolError::new(message)
}
fn ticket(value: u64) -> Result<i64> {
    i64::try_from(value).map_err(|_| error("broker ticket is out of range"))
}
fn side(kind: i32) -> Result<&'static str> {
    match kind {
        0 => Ok("buy"),
        1 => Ok("sell"),
        _ => Err(error("unsupported native side")),
    }
}
fn order_kind(kind: i32) -> Result<&'static str> {
    Ok(match kind {
        2 => "buy_limit",
        3 => "sell_limit",
        4 => "buy_stop",
        5 => "sell_stop",
        6 => "buy_stop_limit",
        7 => "sell_stop_limit",
        _ => return Err(error("unsupported native pending type")),
    })
}
fn tick_size(s: &Symbol) -> f64 {
    if s.tick_size > 0.0 {
        s.tick_size
    } else {
        s.point
    }
}

impl<'a> Desk<'a> {
    fn price(&self, name: &str) -> Option<Price> {
        self.prices.get(name).copied()
    }

    fn symbol(&self, name: &str) -> Result<&'a Symbol> {
        self.symbols
            .iter()
            .find(|s| s.name == name)
            .copied()
            .ok_or_else(|| error(format!("unknown symbol {name}")))
    }

    /// Up to three markets that turn one currency into another; `true` is base to profit currency.
    fn path(&self, from: &str, to: &str, quoted: bool) -> Option<Vec<(&'a Symbol, bool)>> {
        if from == to {
            return Some(Vec::new());
        }
        let mut queue = VecDeque::from([(from.to_string(), Vec::new())]);
        let mut visited: HashSet<String> = HashSet::from([from.to_string()]);
        while let Some((currency, path)) = queue.pop_front() {
            if currency == to {
                return Some(path);
            }
            if path.len() >= 3 {
                continue;
            }
            for s in &self.symbols {
                if quoted && self.price(&s.name).is_none() {
                    continue;
                }
                let (next, forward) = if s.base_currency == currency {
                    (&s.profit_currency, true)
                } else if s.profit_currency == currency {
                    (&s.base_currency, false)
                } else {
                    continue;
                };
                if next.is_empty() || !visited.insert(next.clone()) {
                    continue;
                }
                let mut longer = path.clone();
                longer.push((*s, forward));
                queue.push_back((next.clone(), longer));
            }
        }
        None
    }

    fn rate(&self, from: &str, to: &str, loss: bool) -> Option<f64> {
        let mut rate = 1.0;
        for (s, forward) in self.path(from, to, true)? {
            let q = self.price(&s.name)?;
            rate *= if forward {
                if loss { q.ask } else { q.bid }
            } else {
                1.0 / if loss { q.bid } else { q.ask }
            };
        }
        Some(rate)
    }

    fn profit(&self, p: &Deal) -> Result<f64> {
        let Some(q) = self.price(&p.symbol) else {
            return Ok(p.profit);
        };
        let s = self.symbol(&p.symbol)?;
        let moved = if p.kind == 0 {
            q.bid - p.price_open
        } else {
            p.price_open - q.ask
        };
        let per_lot = match s.calculation_mode {
            0 | 2 | 3 | 4 | 5 | 32 => s.contract_size,
            1 | 33 | 34 if s.tick_size > 0.0 => s.tick_value / s.tick_size,
            mode => {
                return Err(error(format!(
                    "native profit calculation mode {mode} is not verified"
                )));
            }
        };
        let rate = self
            .rate(&s.profit_currency, &self.terms.currency, moved < 0.0)
            .unwrap_or(p.profit_rate);
        if rate.is_nan() || rate <= 0.0 {
            return Err(error("position currency conversion unavailable"));
        }
        let scale = 10f64.powi(p.money_digits);
        Ok((moved * per_lot * p.volume as f64 / 1e8 * rate * scale).round() / scale)
    }

    fn margin(&self) -> Result<f64> {
        let mut held: BTreeMap<&str, (Vec<Exposure>, Vec<Exposure>)> = BTreeMap::new();
        for p in self.positions.iter().filter(|p| p.volume != 0) {
            held.entry(&p.symbol).or_default().0.push(Exposure {
                kind: usize::try_from(p.kind).map_err(|_| error("invalid position margin side"))?,
                volume_units: p.volume,
                price: p.price_open,
                conversion: p.margin_rate,
            });
        }
        // Below 2 is a market order still with the dealer; it counts once it is a position.
        for o in self.orders.iter().filter(|o| o.volume != 0 && o.kind >= 2) {
            let kind = usize::try_from(o.kind)
                .ok()
                .filter(|kind| *kind <= 7)
                .ok_or_else(|| error("invalid pending margin type"))?;
            let s = self.symbol(&o.symbol)?;
            if s.margin_rates[kind] == 0.0 {
                continue;
            }
            let conversion = self
                .rate(
                    &s.margin_currency,
                    &self.terms.currency,
                    kind.is_multiple_of(2),
                )
                .ok_or_else(|| error("pending margin currency conversion is unavailable"))?;
            held.entry(&o.symbol).or_default().1.push(Exposure {
                kind,
                volume_units: o.volume,
                price: o.price,
                conversion,
            });
        }
        let leverage = self.account.leverage;
        let mut total = 0.0;
        for (name, (positions, orders)) in held {
            if self.terms.margin_mode != 1 {
                return Err(error("unsupported account margin model"));
            }
            let s = self.symbol(name)?;
            if self.terms.accounting_method == 2 {
                total += hedging_margin(s, leverage, &positions, &orders)?;
            } else if positions.len() <= 1 && orders.is_empty() {
                for p in positions {
                    if !p.conversion.is_finite() || p.conversion <= 0.0 {
                        return Err(error("position margin conversion is missing"));
                    }
                    let lots = p.volume_units as f64 / 1e8;
                    total += order_margin(s, lots, p.price, p.kind, leverage, true)
                        .ok_or_else(|| error("unsupported native retail margin terms"))?
                        * p.conversion;
                }
            } else {
                return Err(error(
                    "native netting order margin requires broker validation",
                ));
            }
        }
        if !total.is_finite() || total < 0.0 {
            return Err(error("invalid calculated account margin"));
        }
        Ok(self.money(total))
    }

    fn money(&self, value: f64) -> f64 {
        let scale = 10f64.powi(self.terms.currency_digits);
        (value * scale).round() / scale
    }

    fn spec(&self, s: &Symbol, rates: &mut HashMap<String, Option<f64>>) -> Value {
        let mut rate = |currency: &str| {
            *rates
                .entry(currency.to_string())
                .or_insert_with(|| self.rate(currency, &self.terms.currency, true))
                .as_ref()
                .filter(|r| r.is_finite() && **r > 0.0)
                .unwrap_or(&0.0)
        };
        let tick = tick_size(s);
        let per_tick = match s.calculation_mode {
            0 | 2 | 3 | 4 | 5 | 32 => tick * s.contract_size,
            _ => s.tick_value,
        } * rate(&s.profit_currency);
        let quote = self.price(&s.name);
        let margin = quote
            .and_then(|q| order_margin(s, 1.0, q.ask, 0, self.account.leverage, false))
            .map_or(0.0, |amount| amount * rate(&s.margin_currency));
        let lots = |units: u64| units as f64 / 1e8;
        let mut out = json!({
            "symbol": s.name,
            "digits": s.digits,
            "point": s.point,
            "tick_size": tick,
            "tick_value": if per_tick.is_finite() && per_tick > 0.0 { per_tick } else { 0.0 },
            "volume_min": lots(s.volume_min),
            "volume_max": lots(s.volume_max),
            "volume_step": lots(s.volume_step),
            "contract_size": s.contract_size,
            "stops_level_points": s.stops_level,
            "freeze_level_points": s.freeze_level,
            "margin_per_lot": margin,
            "reference_price": quote.map_or(0.0, |q| q.bid),
        });
        // Only swap quoted in points becomes money; any other kind stays unknown, not guessed.
        if s.swap_mode == 1 && s.swap_long.is_finite() && s.swap_short.is_finite() {
            out["swap"] = json!({
                "long_points": s.swap_long,
                "short_points": s.swap_short,
                "triple_day": s.triple_swap_day(),
            });
        }
        out
    }

    /// The picture as the engine writes it. `only` names the markets whose
    /// details are wanted (all when empty); those traded are always there.
    pub fn snapshot(&self, now_ms: i64, only: &[String]) -> Result<Value> {
        if !(0..=8).contains(&self.terms.currency_digits) {
            return Err(error("native currency precision is invalid"));
        }
        let mut wanted: BTreeSet<&str> = only.iter().map(String::as_str).collect();
        if !only.is_empty() {
            wanted.extend(self.positions.iter().map(|p| p.symbol.as_str()));
            wanted.extend(self.orders.iter().map(|o| o.symbol.as_str()));
        }
        let shown = |name: &str| only.is_empty() || wanted.contains(name);
        let offset = self.offset_seconds;
        let mut held = 0.0;
        let positions = self
            .positions
            .iter()
            .map(|p| {
                let profit = self.profit(p)?;
                held += profit + p.swap;
                Ok(json!({
                    "ticket": ticket(p.ticket)?, "symbol": p.symbol, "side": side(p.kind)?,
                    "volume": p.volume as f64 / 1e8, "price_open": p.price_open,
                    "sl": p.sl, "tp": p.tp, "profit": profit, "swap": p.swap,
                    // The broker charges commission on the deals, not here.
                    "commission": 0.0, "time_open": p.time - offset,
                    "comment": p.comment, "magic": p.magic,
                }))
            })
            .collect::<Result<Vec<_>>>()?;
        let orders = self
            .orders
            .iter()
            .filter(|o| o.kind >= 2)
            .map(|o| {
                Ok(json!({
                    "ticket": ticket(o.ticket)?, "symbol": o.symbol, "kind": order_kind(o.kind)?,
                    "volume": o.volume as f64 / 1e8, "price": o.price, "sl": o.sl, "tp": o.tp,
                    "time_setup": o.time - offset, "comment": o.comment, "stop_limit": o.stop_limit,
                    "expiry": if o.expiration > 0 { o.expiration - offset } else { 0 },
                }))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut rates = HashMap::new();
        let specs: Map<String, Value> = self
            .symbols
            .iter()
            .filter(|s| shown(&s.name))
            .map(|s| (s.name.clone(), self.spec(s, &mut rates)))
            .collect();
        let quotes: Map<String, Value> = self
            .prices
            .iter()
            .filter(|(name, _)| shown(name))
            .map(|(name, q)| (name.to_string(), tick(name, *q, offset)))
            .collect();
        let equity = self.money(self.account.balance + self.account.credit + held);
        let margin = self.margin()?;
        Ok(json!({
            "login": ticket(self.account.login)?, "account_mode": self.mode, "server": self.server,
            "currency": self.terms.currency, "balance": self.account.balance, "equity": equity,
            "margin": margin, "margin_free": self.money(equity - margin),
            "margin_level": if margin > 0.0 { equity / margin * 100.0 } else { 0.0 },
            "positions": positions, "orders": orders, "specs": specs, "quotes": quotes,
            "timestamp_ms": now_ms, "server_utc_offset_seconds": offset,
        }))
    }

    /// The market ids to follow for these names: the ones asked for, the ones
    /// traded, and those that turn their profit and margin into account money.
    pub fn follow(&self, names: &[String], most: usize) -> Vec<i32> {
        let mut ids = Vec::new();
        let mut add = |id: i32| {
            if ids.len() < most && !ids.contains(&id) {
                ids.push(id);
            }
        };
        let traded = self
            .positions
            .iter()
            .map(|p| p.symbol.as_str())
            .chain(self.orders.iter().map(|o| o.symbol.as_str()));
        let mut markets: Vec<&Symbol> = Vec::new();
        // Traded markets first: the account's own value rests on them.
        for name in traded.chain(names.iter().map(String::as_str)) {
            let Ok(s) = self.symbol(name) else { continue };
            if !markets.iter().any(|m| m.id == s.id) {
                markets.push(s);
            }
        }
        let mut currencies: Vec<&str> = Vec::new();
        for s in markets {
            add(s.id);
            for currency in [s.profit_currency.as_str(), s.margin_currency.as_str()] {
                if currencies.contains(&currency) {
                    continue;
                }
                currencies.push(currency);
                for (leg, _) in self
                    .path(currency, &self.terms.currency, false)
                    .unwrap_or_default()
                {
                    add(leg.id);
                }
            }
        }
        ids
    }
}

/// One price as the engine writes it, in UTC.
pub(crate) fn tick(name: &str, q: Price, offset_seconds: i64) -> Value {
    json!({"symbol": name, "time_ms": q.time_ms - offset_seconds * 1000, "bid": q.bid, "ask": q.ask})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn symbol(id: i32, name: &str, base: &str, profit: &str, contract: f64) -> Symbol {
        let mut s = Symbol::parse(&[0; 1952], &[0; 1228]).unwrap();
        s.id = id;
        s.name = name.into();
        s.digits = 5;
        s.point = 0.00001;
        s.base_currency = base.into();
        s.margin_currency = base.into();
        s.profit_currency = profit.into();
        s.contract_size = contract;
        s.volume_min = 1_000_000;
        s.volume_step = 1_000_000;
        s.volume_max = 10_000_000_000;
        s.margin_rates = [1.0; 8];
        s.maintenance_margin_rates = [1.0; 8];
        s
    }
    fn position(symbol: &str, kind: i32, open: f64) -> Deal {
        let mut p = Deal::parse(&[0; 672]).unwrap();
        p.ticket = 7;
        p.position = 7;
        p.symbol = symbol.into();
        p.kind = kind;
        p.volume = 100_000_000;
        p.price_open = open;
        p.money_digits = 2;
        p.margin_rate = 1.25;
        p.time = 7_200;
        p.swap = -1.5;
        p
    }
    const TERMS: fn() -> AccountTerms = || AccountTerms {
        currency: "GBP".into(),
        currency_digits: 2,
        accounting_method: 2,
        margin_mode: 1,
    };
    fn at(bid: f64, ask: f64) -> Price {
        Price {
            bid,
            ask,
            time_ms: 7_200_000,
        }
    }
    fn desk<'a>(
        terms: &'a AccountTerms,
        symbols: &'a [Symbol],
        positions: &'a [Deal],
        prices: &[(&'a str, Price)],
    ) -> Desk<'a> {
        Desk {
            account: AccountState {
                login: 42,
                balance: 1000.0,
                credit: 0.0,
                blocked: 0.0,
                leverage: 100,
                trade_flags: 0,
            },
            mode: "demo",
            server: "Demo",
            terms,
            offset_seconds: 7_200,
            symbols: symbols.iter().collect(),
            orders: vec![],
            positions: positions.iter().collect(),
            prices: prices.iter().copied().collect(),
        }
    }

    #[test]
    fn profit_is_in_account_money_and_times_are_utc() {
        let terms = TERMS();
        let symbols = [
            symbol(1, "EURUSD", "EUR", "USD", 100_000.0),
            symbol(2, "GBPUSD", "GBP", "USD", 100_000.0),
        ];
        let open = [position("EURUSD", 0, 1.1000)];
        let prices = [("EURUSD", at(1.1010, 1.1012)), ("GBPUSD", at(1.25, 1.2502))];
        let out = desk(&terms, &symbols, &open, &prices)
            .snapshot(5, &[])
            .unwrap();
        // 100 dollars of profit, bought back into pounds at the ask.
        assert_eq!(out["positions"][0]["profit"], 79.99);
        assert_eq!(out["positions"][0]["time_open"], 0);
        assert_eq!(out["equity"], 1078.49);
        // 100,000 / 100 at the broker's own 1.25.
        assert_eq!(out["margin"], 1250.0);
        assert_eq!(out["quotes"]["EURUSD"]["time_ms"], 0);
        // One tick lost is priced at the bid: 1 dollar / 1.25.
        let tick = out["specs"]["EURUSD"]["tick_value"].as_f64().unwrap();
        assert!((tick - 0.8).abs() < 1e-9, "{tick}");
        // With no price the broker's own last figure stands.
        let quiet = desk(&terms, &symbols, &open, &[]).snapshot(5, &[]).unwrap();
        assert_eq!(quiet["positions"][0]["profit"], 0.0);
        assert_eq!(quiet["specs"]["EURUSD"]["tick_value"], 0.0);
    }

    #[test]
    fn only_the_markets_asked_for_and_traded_are_written() {
        let terms = TERMS();
        let symbols = [
            symbol(1, "EURUSD", "EUR", "USD", 1.0),
            symbol(2, "GBPUSD", "GBP", "USD", 1.0),
            symbol(3, "USDJPY", "USD", "JPY", 1.0),
        ];
        let open = [position("EURUSD", 1, 1.1)];
        let desk = desk(&terms, &symbols, &open, &[]);
        let out = desk.snapshot(5, &["USDJPY".into()]).unwrap();
        let names: Vec<&String> = out["specs"].as_object().unwrap().keys().collect();
        assert_eq!(names, ["EURUSD", "USDJPY"]);
        // The pound pair is followed although nobody asked: it prices both.
        assert_eq!(desk.follow(&["USDJPY".into()], 200), [1, 2, 3]);
        assert_eq!(desk.follow(&["USDJPY".into()], 1), [1]);
    }
}
