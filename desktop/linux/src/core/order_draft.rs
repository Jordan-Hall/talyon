//! An order being drawn on the chart or typed in the ticket. Nothing here
//! sends anything: it works out what an order would be and whether it makes sense.

use serde_json::{json, Value};

use super::markets::Quote;
use super::money::plain;

/// What the broker says about trading a market.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Spec {
    pub symbol: String,
    pub digits: usize,
    pub point: f64,
    pub tick_size: f64,
    pub tick_value: f64,
    pub volume_min: f64,
    pub volume_step: f64,
    pub volume_max: f64,
    pub reference_price: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Market,
    Limit,
    Stop,
    StopLimit,
}

impl Kind {
    pub fn code(self) -> &'static str {
        match self {
            Kind::Market => "market",
            Kind::Limit => "limit",
            Kind::Stop => "stop",
            Kind::StopLimit => "stop_limit",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Kind::Market => "now",
            Kind::Limit => "limit",
            Kind::Stop => "stop",
            Kind::StopLimit => "stop limit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Entry,
    Stop,
    Target,
}

/// `sl` and `tp` are 0 for none. Nothing is added unless the trader or one of
/// their rules asks for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub symbol: String,
    pub buy: bool,
    pub kind: Kind,
    pub entry: f64,
    pub sl: f64,
    pub tp: f64,
    pub lots: f64,
    /// For a stop limit: the limit it becomes once the price reaches the entry.
    pub limit_price: f64,
    /// When a waiting order is dropped, in unix seconds. 0 waits until cancelled.
    pub expiry: i64,
}

pub fn at_digits(price: f64, digits: usize) -> f64 {
    let m = 10f64.powi(digits.min(10) as i32);
    (price * m).round() / m
}

fn round8(v: f64) -> f64 {
    (v * 1e8).round() / 1e8
}

/// Below the price to buy is a limit, above it is a stop. Selling is the reverse.
pub fn kind_at(buy: bool, price: f64, q: &Quote) -> Kind {
    let limit = if buy { price < q.ask } else { price > q.bid };
    if limit {
        Kind::Limit
    } else {
        Kind::Stop
    }
}

impl Draft {
    /// At a price, or at the market when there is none, with no stop or target.
    pub fn new(
        symbol: &str,
        buy: bool,
        price: Option<f64>,
        q: &Quote,
        lots: f64,
        digits: usize,
    ) -> Self {
        let entry = at_digits(price.unwrap_or(if buy { q.ask } else { q.bid }), digits);
        Self {
            symbol: symbol.into(),
            buy,
            kind: if price.is_some() {
                kind_at(buy, entry, q)
            } else {
                Kind::Market
            },
            entry,
            sl: 0.0,
            tp: 0.0,
            lots,
            limit_price: 0.0,
            expiry: 0,
        }
    }

    pub fn entry_at(&self, q: &Quote) -> f64 {
        match self.kind {
            Kind::Market if self.buy => q.ask,
            Kind::Market => q.bid,
            _ => self.entry,
        }
    }

    /// Adds a stop or target the trader asked for, where there is room to drag it.
    pub fn add_line(&mut self, stop: bool, q: &Quote, range: f64, digits: usize) {
        let entry = self.entry_at(q);
        let dir = if self.buy != stop { 1.0 } else { -1.0 };
        // A target starts at twice the stop's distance.
        let gap = match stop {
            true => range * 0.1,
            false if self.sl > 0.0 => (entry - self.sl).abs() * 2.0,
            false => range * 0.2,
        };
        let at = at_digits(entry + dir * gap, digits);
        if stop {
            self.sl = at
        } else {
            self.tp = at
        }
    }

    /// Moving the entry takes any stop and target with it.
    pub fn move_line(&mut self, line: Line, price: f64, digits: usize, q: &Quote) {
        let p = at_digits(price, digits);
        match line {
            Line::Stop => self.sl = p,
            Line::Target => self.tp = p,
            Line::Entry => {
                let by = if self.entry.is_finite() {
                    p - self.entry
                } else {
                    0.0
                };
                if self.kind != Kind::StopLimit {
                    self.kind = kind_at(self.buy, p, q);
                }
                self.entry = p;
                if self.sl != 0.0 {
                    self.sl = at_digits(self.sl + by, digits);
                }
                if self.tp != 0.0 {
                    self.tp = at_digits(self.tp + by, digits);
                }
            }
        }
    }

    /// Why this order cannot be sent as it is, in words. `stop_rule` is the
    /// trader's own rule that asks for a stop; None when they have none.
    pub fn problem(&self, q: &Quote, t: &Spec, stop_rule: Option<&str>) -> Option<String> {
        let entry = self.entry_at(q);
        let side = |yes: bool| if yes { "below" } else { "above" };
        if !(entry > 0.0) {
            return Some(
                if self.kind == Kind::Market {
                    "Waiting for a live price."
                } else {
                    "Enter the price."
                }
                .into(),
            );
        }
        let asked = if self.kind == Kind::StopLimit {
            Kind::Stop
        } else {
            self.kind
        };
        if self.kind != Kind::Market && kind_at(self.buy, self.entry, q) != asked {
            return Some(format!("The price has passed your entry, so this can’t be a {} there now. Move the entry, or cancel.", self.kind.words()));
        }
        if let Some(rule) = stop_rule.filter(|_| self.sl == 0.0) {
            return Some(format!("Your rule: {rule}. Add a stop."));
        }
        if self.kind == Kind::StopLimit && !(self.limit_price > 0.0) {
            return Some("Enter the limit price.".into());
        }
        if self.kind == Kind::StopLimit && self.sl == 0.0 {
            // The engine refuses one without (execution.rs, entry_risk_policy).
            return Some("A stop limit order needs a stop.".into());
        }
        if !(self.sl >= 0.0) {
            return Some("Enter the stop, or remove it.".into());
        }
        if !(self.tp >= 0.0) {
            return Some("Enter the target, or remove it.".into());
        }
        if self.sl > 0.0
            && (if self.buy {
                self.sl >= entry
            } else {
                self.sl <= entry
            })
        {
            return Some(format!("The stop must be {} the entry.", side(self.buy)));
        }
        if self.tp > 0.0
            && (if self.buy {
                self.tp <= entry
            } else {
                self.tp >= entry
            })
        {
            return Some(format!("The target must be {} the entry.", side(!self.buy)));
        }
        size_problem(self.lots, t)
    }

    /// "▲ Buy limit", "▼ Sell now".
    pub fn words(&self) -> String {
        format!("{} {}", side_words(self.buy), self.kind.words())
    }

    pub fn money_at(&self, level: f64, q: &Quote, t: &Spec) -> Option<f64> {
        money_at_level(self.buy, self.entry_at(q), level, self.lots, t)
    }

    /// The order as the engine takes it.
    pub fn command(&self) -> Value {
        let side = if self.buy { "buy" } else { "sell" };
        let mut o = match self.kind {
            Kind::Market => json!({ "type": "market", "side": side }),
            k => {
                json!({ "type": "pending", "kind": format!("{side}_{}", k.code()), "price": self.entry })
            }
        };
        o["symbol"] = json!(self.symbol);
        o["volume"] = json!(self.lots);
        o["sl"] = json!(self.sl);
        o["tp"] = json!(self.tp);
        if self.kind != Kind::Market && self.limit_price > 0.0 {
            o["stop_limit"] = json!(self.limit_price);
        }
        if self.kind != Kind::Market && self.expiry > 0 {
            o["expiry"] = json!(self.expiry);
        }
        o["comment"] = json!("chart");
        o
    }

    /// The engine has one door for an order without a stop and one that
    /// expects it. This is not the 1-click setting.
    pub fn endpoint(&self) -> &'static str {
        if self.sl == 0.0 {
            "/one-click"
        } else {
            "/mutate"
        }
    }
}

pub fn side_words(buy: bool) -> &'static str {
    if buy {
        "▲ Buy"
    } else {
        "▼ Sell"
    }
}

/// Money at a level, without swap and commission. None when the broker has not
/// said what a tick is worth.
pub fn money_at_level(buy: bool, entry: f64, level: f64, lots: f64, t: &Spec) -> Option<f64> {
    let known = [t.tick_size, t.tick_value, entry, level, lots]
        .iter()
        .all(|v| *v > 0.0);
    known
        .then(|| (level - entry) * if buy { 1.0 } else { -1.0 } * lots * t.tick_value / t.tick_size)
}

/// A size the broker takes, nearest to this one.
pub fn broker_lots(lots: f64, t: &Spec) -> f64 {
    let step = if t.volume_step > 0.0 {
        t.volume_step
    } else {
        0.01
    };
    let steps = (if lots.is_finite() { lots } else { 0.0 } / step).round();
    round8(t.volume_max.min(steps * step).max(t.volume_min))
}

/// Why a size someone set cannot be sent, or none. It is never moved into the broker's range: a price
/// typed as lots would become the largest order there is.
pub fn size_problem(lots: f64, t: &Spec) -> Option<String> {
    let step = if t.volume_step > 0.0 { t.volume_step } else { 0.01 };
    let steps = lots / step;
    if !lots.is_finite() || lots <= 0.0 {
        Some("Enter a size in lots.".into())
    } else if lots > t.volume_max + 1e-9 {
        Some(format!("The most you can enter is {} lots.", plain(t.volume_max)))
    } else if lots < t.volume_min - 1e-9 {
        Some(format!("The least you can enter is {} lots.", plain(t.volume_min)))
    } else if (steps - steps.round()).abs() > 1e-6 {
        Some(format!("The size must go up in steps of {} lots.", plain(step)))
    } else {
        None
    }
}

/// The size a press of plus or minus gives. From a size the broker does not take, it starts again at the smallest.
pub fn stepped(lots: f64, by: f64, t: &Spec) -> f64 {
    if size_problem(lots, t).is_some() {
        return t.volume_min;
    }
    broker_lots(lots + by * if t.volume_step > 0.0 { t.volume_step } else { 0.01 }, t)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeBy {
    Lots,
    Cash,
    Percent,
}

/// Lots and the money at risk, never rounded up past the risk asked for.
pub fn sized(
    by: SizeBy,
    value: f64,
    equity: f64,
    entry: f64,
    stop: f64,
    t: Option<&Spec>,
) -> Result<(f64, f64), String> {
    let good = |v: f64| v.is_finite() && v > 0.0;
    let t = t
        .filter(|t| {
            [
                t.tick_size,
                t.tick_value,
                t.volume_step,
                t.volume_min,
                t.volume_max,
            ]
            .into_iter()
            .all(good)
        })
        .ok_or("Waiting for the account’s terms for this market.")?;
    if !good(value) {
        return Err("Type a number above 0.".into());
    }
    if !good(entry) {
        return Err("Waiting for a live price.".into());
    }
    if !good(stop) || entry == stop {
        return Err("Sizing by risk needs a stop. Add one, or choose a size in lots.".into());
    }
    if by == SizeBy::Percent && (value > 100.0 || !good(equity)) {
        return Err("Use a percent between 0 and 100.".into());
    }
    let per_lot = (entry - stop).abs() / t.tick_size * t.tick_value;
    let raw = match by {
        SizeBy::Lots => value,
        SizeBy::Cash => value / per_lot,
        SizeBy::Percent => equity * value / 100.0 / per_lot,
    };
    if let (SizeBy::Lots, Some(wrong)) = (by, size_problem(raw, t)) {
        return Err(wrong);
    }
    if raw > t.volume_max + 1e-9 {
        return Err(format!(
            "That risk works out at {} lots. The most you can enter is {} lots.",
            plain((raw * 100.0).round() / 100.0),
            plain(t.volume_max)
        ));
    }
    let lots = down_to_step(raw, t.volume_step);
    if lots + 1e-9 < t.volume_min {
        return Err(format!(
            "That is less than the smallest size this account takes, {} lots.",
            plain(t.volume_min)
        ));
    }
    Ok((lots, per_lot * lots))
}

fn down_to_step(lots: f64, step: f64) -> f64 {
    round8((lots / step + 1e-9).floor() * step)
}

/// The lots that closing this percent takes off; None when it is too small to split.
pub fn part(lots: f64, percent: f64, t: Option<&Spec>) -> Option<f64> {
    let t = t.filter(|t| t.volume_step > 0.0)?;
    let cut = down_to_step(lots * percent / 100.0, t.volume_step);
    (cut > 0.0 && cut >= t.volume_min - 1e-9 && lots - cut >= t.volume_min - 1e-9).then_some(cut)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn gold() -> Spec {
        Spec {
            symbol: "XAUUSD".into(),
            digits: 2,
            point: 0.01,
            tick_size: 0.01,
            tick_value: 1.0,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 50.0,
            reference_price: 4000.0,
        }
    }

    fn q() -> Quote {
        Quote::new("XAUUSD", 4000.0, 4000.2)
    }

    #[test]
    fn a_new_order_has_no_stop_and_no_target() {
        let d = Draft::new("XAUUSD", true, None, &q(), 0.1, 2);
        assert_eq!(
            (d.kind, d.sl, d.tp, d.entry),
            (Kind::Market, 0.0, 0.0, 4000.2)
        );
        assert_eq!(d.problem(&q(), &gold(), None), None);
        assert_eq!(d.endpoint(), "/one-click");
        assert_eq!(d.words(), "▲ Buy now");
        assert_eq!(d.command()["type"], "market");
    }

    #[test]
    fn only_the_traders_own_rule_asks_for_a_stop() {
        let mut d = Draft::new("XAUUSD", true, None, &q(), 0.1, 2);
        assert_eq!(
            d.problem(&q(), &gold(), Some("Every trade carries a stop"))
                .unwrap(),
            "Your rule: Every trade carries a stop. Add a stop."
        );
        d.sl = 3990.0;
        assert_eq!(
            d.problem(&q(), &gold(), Some("Every trade carries a stop")),
            None
        );
        assert_eq!(d.endpoint(), "/mutate");
    }

    #[test]
    fn where_it_is_placed_makes_it_a_limit_or_a_stop() {
        for (buy, price, kind) in [
            (true, 3990.0, Kind::Limit),
            (true, 4010.0, Kind::Stop),
            (false, 4010.0, Kind::Limit),
            (false, 3990.0, Kind::Stop),
        ] {
            let d = Draft::new("XAUUSD", buy, Some(price), &q(), 0.1, 2);
            assert_eq!(d.kind, kind);
            assert_eq!(d.problem(&q(), &gold(), None), None);
        }
        let d = Draft::new("XAUUSD", true, Some(3990.0), &q(), 0.1, 2);
        assert_eq!(d.command()["kind"], "buy_limit");
        let passed = Quote::new("XAUUSD", 3980.0, 3980.2);
        assert!(d
            .problem(&passed, &gold(), None)
            .unwrap()
            .starts_with("The price has passed your entry"));
    }

    #[test]
    fn moving_the_entry_takes_the_stop_and_target_along() {
        let mut d = Draft::new("XAUUSD", true, Some(3990.0), &q(), 0.1, 2);
        d.sl = 3980.0;
        d.move_line(Line::Entry, 3985.004, 2, &q());
        assert_eq!((d.entry, d.sl, d.tp), (3985.0, 3975.0, 0.0));
        d.add_line(false, &q(), 100.0, 2);
        assert_eq!(d.tp, 4005.0);
        d.move_line(Line::Target, 4001.239, 2, &q());
        assert_eq!(d.tp, 4001.24);
    }

    #[test]
    fn levels_on_the_wrong_side_and_odd_sizes_are_named() {
        let mut d = Draft::new("XAUUSD", false, None, &q(), 0.1, 2);
        d.sl = 3990.0;
        assert_eq!(
            d.problem(&q(), &gold(), None).unwrap(),
            "The stop must be above the entry."
        );
        d.sl = 0.0;
        d.tp = 4010.0;
        assert_eq!(
            d.problem(&q(), &gold(), None).unwrap(),
            "The target must be below the entry."
        );
        d.tp = 0.0;
        for (lots, why) in [
            (59990.29, "The most you can enter is 50 lots."),
            (500.0, "The most you can enter is 50 lots."),
            (0.001, "The least you can enter is 0.01 lots."),
            (0.015, "The size must go up in steps of 0.01 lots."),
            (0.0, "Enter a size in lots."),
            (f64::NAN, "Enter a size in lots."),
        ] {
            d.lots = lots;
            assert_eq!(d.problem(&q(), &gold(), None).as_deref(), Some(why), "{lots}");
        }
        for lots in [0.01, 0.07, 0.29, 50.0] {
            d.lots = lots;
            assert_eq!(d.problem(&q(), &gold(), None), None, "{lots}");
        }
        // A size kept from another market starts again at the smallest: it never lands on the largest.
        let t = gold();
        assert_eq!([(59990.29, -1.0), (0.015, 1.0), (0.1, 1.0), (50.0, 1.0)].map(|(l, by)| stepped(l, by, &t)), [0.01, 0.01, 0.11, 50.0]);
    }

    #[test]
    fn size_from_risk_is_never_rounded_up() {
        let t = gold();
        // 10.00 away is 1000 a lot.
        let (lots, risk) = sized(SizeBy::Cash, 159.0, 0.0, 4000.0, 3990.0, Some(&t)).unwrap();
        assert_eq!(lots, 0.15);
        assert!((risk - 150.0).abs() < 1e-6);
        assert_eq!(
            sized(SizeBy::Percent, 1.0, 10_000.0, 4000.0, 3990.0, Some(&t))
                .unwrap()
                .0,
            0.1
        );
        assert!(sized(SizeBy::Cash, 5.0, 0.0, 4000.0, 3990.0, Some(&t))
            .unwrap_err()
            .contains("smallest size"));
        assert_eq!(
            sized(SizeBy::Cash, 100_000.0, 0.0, 4000.0, 3990.0, Some(&t)).unwrap_err(),
            "That risk works out at 100 lots. The most you can enter is 50 lots."
        );
        assert!(sized(SizeBy::Cash, 5.0, 0.0, 4000.0, 0.0, Some(&t))
            .unwrap_err()
            .contains("needs a stop"));
        assert!(sized(SizeBy::Cash, 5.0, 0.0, 4000.0, 3990.0, None).is_err());
    }

    #[test]
    fn a_part_leaves_something_the_broker_takes() {
        let t = gold();
        assert_eq!(part(0.1, 50.0, Some(&t)), Some(0.05));
        assert_eq!(part(0.03, 50.0, Some(&t)), Some(0.01));
        assert_eq!(part(0.01, 50.0, Some(&t)), None);
        assert_eq!(part(0.1, 50.0, None), None);
    }

    #[test]
    fn money_at_a_level_has_its_sign() {
        let t = gold();
        assert_eq!(money_at_level(true, 4000.0, 3990.0, 0.1, &t), Some(-100.0));
        assert_eq!(money_at_level(false, 4000.0, 3990.0, 0.1, &t), Some(100.0));
        assert_eq!(money_at_level(true, 4000.0, 0.0, 0.1, &t), None);
    }
}
