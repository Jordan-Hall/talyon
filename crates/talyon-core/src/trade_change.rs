//! A reviewed change to one open trade or waiting order: what the broker is
//! asked for, and every check before it. Pure, so the engine and the browser
//! refuse the same things in the same words.
use crate::{entry_preflight::Refusal, model::*};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MobileAccount {
    pub login: i64,
    pub server: String,
    pub currency: String,
}
impl From<&AccountSnapshot> for MobileAccount {
    fn from(s: &AccountSnapshot) -> Self {
        Self {
            login: s.login,
            server: s.server.clone(),
            currency: s.currency.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradeVersion {
    pub symbol: String,
    pub direction: String,
    pub volume: f64,
    pub entry: f64,
    pub sl: f64,
    pub tp: f64,
    #[serde(default)]
    pub stop_limit: f64,
    #[serde(default)]
    pub expiry: i64,
}
impl TradeVersion {
    pub fn position(p: &Position) -> Self {
        Self {
            symbol: p.symbol.clone(),
            direction: if p.side == Side::Buy { "buy" } else { "sell" }.into(),
            volume: p.volume,
            entry: p.price_open,
            sl: p.sl,
            tp: p.tp,
            stop_limit: 0.0,
            expiry: 0,
        }
    }
    pub fn order(o: &Order) -> Self {
        Self {
            symbol: o.symbol.clone(),
            direction: o.kind.wire().into(),
            volume: o.volume,
            entry: o.price,
            sl: o.sl,
            tp: o.tp,
            stop_limit: o.stop_limit,
            expiry: o.expiry,
        }
    }
    /// The same trade as reviewed. Prices and lots travel through JSON, and
    /// serde_json's default parser can land a bit off a long decimal, so an
    /// unchanged trade was refused as changed; nothing real moves by 1e-6.
    fn same(&self, reviewed: &Self) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-6;
        self.symbol == reviewed.symbol
            && self.direction == reviewed.direction
            && self.expiry == reviewed.expiry
            && near(self.volume, reviewed.volume)
            && near(self.entry, reviewed.entry)
            && near(self.sl, reviewed.sl)
            && near(self.tp, reviewed.tp)
            && near(self.stop_limit, reviewed.stop_limit)
    }
}
/// What is asked for. The engine's own scheduled breakeven is not one of these: nothing is sent.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Edit {
        sl: f64,
        tp: f64,
        #[serde(default)]
        entry: Option<f64>,
    },
    Breakeven {
        price: f64,
    },
    Partial {
        volume: f64,
    },
    Close,
    Cancel,
}
fn invalid(reason: &str) -> Refusal {
    Refusal::Invalid(reason.into())
}
fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0
}
fn on_grid(value: f64, step: f64) -> bool {
    positive(step) && value.is_finite() && ((value / step) - (value / step).round()).abs() < 1e-7
}
pub fn breakeven_price(entry: f64, tick: f64, side: Side) -> f64 {
    let units = entry / tick;
    let nearest = units.round();
    let steps = if (units - nearest).abs() < 1e-7 {
        nearest
    } else if side == Side::Buy {
        units.ceil()
    } else {
        units.floor()
    };
    steps * tick
}
fn pending_kind(value: &str) -> Option<OrderKind> {
    match value {
        "buy_limit" => Some(OrderKind::BuyLimit),
        "sell_limit" => Some(OrderKind::SellLimit),
        "buy_stop" => Some(OrderKind::BuyStop),
        "sell_stop" => Some(OrderKind::SellStop),
        "buy_stop_limit" => Some(OrderKind::BuyStopLimit),
        "sell_stop_limit" => Some(OrderKind::SellStopLimit),
        _ => None,
    }
}
/// The broker command a reviewed change asks for.
pub fn command(
    ticket: i64,
    expected: &TradeVersion,
    operation: Change,
) -> Result<BrokerCommand, Refusal> {
    if ticket <= 0 {
        return Err(invalid("invalid_mobile_mutation_identity"));
    }
    let pending = pending_kind(&expected.direction).is_some();
    if !pending && !matches!(expected.direction.as_str(), "buy" | "sell") {
        return Err(invalid("unknown_trade_direction"));
    }
    Ok(match operation {
        Change::Edit { sl, tp, entry } => {
            if !sl.is_finite() || sl < 0.0 || !tp.is_finite() || tp < 0.0 {
                return Err(invalid("invalid_stop_or_target"));
            }
            if pending {
                let price = entry.unwrap_or(expected.entry);
                if !positive(price) {
                    return Err(invalid("invalid_entry_price"));
                }
                BrokerCommand::ModifyOrder {
                    ticket: ticket,
                    price,
                    sl,
                    tp,
                }
            } else {
                if entry.is_some() {
                    return Err(invalid("filled_entry_price_is_immutable"));
                }
                // MT5 reads 0 as "remove". A filled position never loses a
                // stop or target it has from the phone: a stale screen or a
                // fat finger must not strip a live trade. One it never had
                // may stay off, so either can be added without the other.
                if (sl == 0.0 && expected.sl > 0.0) || (tp == 0.0 && expected.tp > 0.0) {
                    return Err(invalid("filled_position_keeps_stop_and_target"));
                }
                BrokerCommand::ModifyPosition {
                    ticket: ticket,
                    sl,
                    tp,
                }
            }
        }
        Change::Breakeven { price } => {
            if pending || !positive(price) {
                return Err(invalid("breakeven_requires_an_open_position"));
            }
            BrokerCommand::ModifyPosition {
                ticket: ticket,
                sl: price,
                tp: expected.tp,
            }
        }
        Change::Partial { volume } => {
            if pending || !positive(volume) {
                return Err(invalid("partial_requires_positive_position_volume"));
            }
            BrokerCommand::ClosePosition {
                ticket: ticket,
                volume: Some(volume),
            }
        }
        Change::Close => {
            if pending {
                return Err(invalid("use_cancel_for_pending_orders"));
            }
            BrokerCommand::ClosePosition {
                ticket: ticket,
                volume: None,
            }
        }
        Change::Cancel => {
            if !pending {
                return Err(invalid("use_close_for_open_positions"));
            }
            BrokerCommand::CancelOrder { ticket: ticket }
        }
    })
}

/// Is the trade still the one that was reviewed, on the account it was reviewed on? Answers it
/// as it is now.
pub fn current(
    account: &MobileAccount,
    ticket: i64,
    expected: &TradeVersion,
    snap: &AccountSnapshot,
    now: i64,
    max_stale_ms: u64,
) -> Result<TradeVersion, Refusal> {
    if MobileAccount::from(snap) != *account {
        return Err(invalid("account_changed_refresh_required"));
    }
    let age = now.saturating_sub(snap.timestamp_ms);
    if snap.timestamp_ms <= 0 || age < -5000 || age > max_stale_ms as i64 {
        return Err(Refusal::Stale(age));
    }
    let actual = if pending_kind(&expected.direction).is_some() {
        TradeVersion::order(
            snap.order(ticket)
                .ok_or_else(|| invalid("pending_order_missing_or_already_filled"))?,
        )
    } else {
        TradeVersion::position(
            snap.position(ticket)
                .ok_or_else(|| invalid("position_already_closed"))?,
        )
    };
    // Quote/P&L changes are fine. Changed entry/size/protection requires a new review.
    if !actual.same(expected) {
        return Err(invalid("trade_changed_refresh_and_review"));
    }
    Ok(actual)
}

/// Would the broker's own limits take this change to `actual`, the trade as it is now?
pub fn validate(
    actual: &TradeVersion,
    operation: Change,
    snap: &AccountSnapshot,
    now: i64,
    max_quote_age_ms: u64,
) -> Result<(), Refusal> {
    let kind = pending_kind(&actual.direction);
    if matches!(operation, Change::Close | Change::Cancel) {
        return Ok(());
    }
    let spec = snap
        .specs
        .get(&actual.symbol)
        .ok_or_else(|| invalid("missing_broker_symbol_spec"))?;
    crate::execution::validate_spec(spec).map_err(Refusal::Invalid)?;
    if let Change::Partial { volume } = operation {
        let remainder = actual.volume - volume;
        if volume < spec.volume_min - 1e-9
            || remainder < spec.volume_min - 1e-9
            || volume > spec.volume_max + 1e-9
            || !on_grid(volume, spec.volume_step)
            || !on_grid(remainder, spec.volume_step)
        {
            return Err(invalid("partial_must_leave_a_broker_valid_remainder"));
        }
        return Ok(());
    }
    let quote = snap
        .quotes
        .get(&actual.symbol)
        .ok_or_else(|| invalid("no_quote"))?;
    let quote_age = now.saturating_sub(quote.time_ms);
    if quote.time_ms <= 0 || quote_age < -5000 || quote_age > max_quote_age_ms as i64 {
        return Err(Refusal::StaleQuote(quote_age));
    }
    if !positive(quote.bid) || !positive(quote.ask) || quote.ask < quote.bid {
        return Err(invalid("invalid_quote"));
    }
    let side = if actual.direction.starts_with("buy") {
        Side::Buy
    } else {
        Side::Sell
    };
    let sign = side.sign();
    let (sl, tp, entry) = match operation {
        Change::Edit { sl, tp, entry } => (sl, tp, entry.unwrap_or(actual.entry)),
        Change::Breakeven { price } => {
            let expected_be = breakeven_price(actual.entry, spec.tick_size, side);
            if (price - expected_be).abs() > spec.tick_size * 1e-7 {
                return Err(invalid("breakeven_price_must_equal_entry_on_broker_grid"));
            }
            if actual.sl > 0.0 && (price - actual.sl) * sign <= 0.0 {
                return Err(invalid("stop_already_at_or_beyond_breakeven"));
            }
            (price, actual.tp, actual.entry)
        }
        _ => unreachable!(),
    };
    for value in [sl, tp] {
        if !value.is_finite() || value < 0.0 || (value > 0.0 && !on_grid(value, spec.tick_size)) {
            return Err(invalid("protection_not_on_broker_tick_grid"));
        }
    }
    let distance = spec.stops_level_points.max(0) as f64 * spec.point;
    let freeze = spec.freeze_level_points.max(0) as f64 * spec.point;
    let liquidation = if side == Side::Buy {
        quote.bid
    } else {
        quote.ask
    };
    if let Some(kind) = kind {
        // Native MT5 and WebTerminal preserve the broker order's stop-limit
        // and expiry. The reviewed snapshot binds both to this edit.
        if kind.needs_stop_limit() {
            let limit = actual.stop_limit;
            if !positive(limit) || !on_grid(limit, spec.tick_size) {
                return Err(invalid("stop_limit_not_on_broker_tick_grid"));
            }
            if (entry - limit) * sign < -1e-9 {
                return Err(invalid("stop_limit_on_wrong_side_of_trigger"));
            }
            if sl > 0.0 && ((limit - sl) * sign <= 0.0 || (limit - sl) * sign + 1e-9 < distance) {
                return Err(invalid("pending_stop_on_wrong_side_or_too_close"));
            }
            if tp > 0.0 && ((tp - limit) * sign <= 0.0 || (tp - limit) * sign + 1e-9 < distance) {
                return Err(invalid("pending_target_on_wrong_side_or_too_close"));
            }
        }
        if !positive(entry) || !on_grid(entry, spec.tick_size) {
            return Err(invalid("entry_not_on_broker_tick_grid"));
        }
        let market = if side == Side::Buy {
            quote.ask
        } else {
            quote.bid
        };
        let gap = if kind.is_limit() {
            (market - entry) * sign
        } else {
            (entry - market) * sign
        };
        if gap <= 0.0 || gap + 1e-9 < distance {
            return Err(invalid("pending_entry_on_wrong_side_or_too_close"));
        }
        if freeze > 0.0 && (market - actual.entry).abs() <= freeze + 1e-9 {
            return Err(invalid("pending_order_inside_broker_freeze_distance"));
        }
        if sl > 0.0 && ((entry - sl) * sign <= 0.0 || (entry - sl) * sign + 1e-9 < distance) {
            return Err(invalid("pending_stop_on_wrong_side_or_too_close"));
        }
        if tp > 0.0 && ((tp - entry) * sign <= 0.0 || (tp - entry) * sign + 1e-9 < distance) {
            return Err(invalid("pending_target_on_wrong_side_or_too_close"));
        }
    } else {
        for (old, next, stop) in [(actual.sl, sl, true), (actual.tp, tp, false)] {
            if old == next {
                continue;
            }
            if freeze > 0.0 && old > 0.0 && (liquidation - old).abs() <= freeze + 1e-9 {
                return Err(invalid("protection_inside_broker_freeze_distance"));
            }
            if next == 0.0 {
                continue;
            }
            let gap = if stop {
                (liquidation - next) * sign
            } else {
                (next - liquidation) * sign
            };
            if gap <= 0.0 || gap + 1e-9 < distance || (freeze > 0.0 && gap <= freeze + 1e-9) {
                return Err(invalid("protection_on_wrong_side_or_too_close"));
            }
        }
    }
    Ok(())
}
