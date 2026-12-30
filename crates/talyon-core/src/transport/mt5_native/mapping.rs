use super::super::TransportError;
use super::worker::error;
use crate::{candles::Timeframe, model::*};
use broker_wire_session::{
    client::Client,
    protocol::{
        margin::order_margin as margin_amount,
        records,
        trade::{MarketTradeFields, build_trade_record},
    },
};
use std::collections::{BTreeMap, HashMap};

pub fn offset(c: &Client) -> Result<i64, TransportError> {
    let minutes = c
        .state
        .server_timezone_minutes
        .ok_or_else(|| TransportError::Unavailable("native server timezone is missing".into()))?;
    if !(-840..=840).contains(&minutes) {
        return Err(TransportError::Unavailable(
            "native server timezone is invalid".into(),
        ));
    }
    Ok(minutes as i64 * 60)
}

fn side(code: i32) -> Result<Side, TransportError> {
    match code {
        0 => Ok(Side::Buy),
        1 => Ok(Side::Sell),
        _ => Err(TransportError::Other(format!(
            "unsupported native side {code}"
        ))),
    }
}
fn kind(code: i32) -> Result<OrderKind, TransportError> {
    match code {
        2 => Ok(OrderKind::BuyLimit),
        3 => Ok(OrderKind::SellLimit),
        4 => Ok(OrderKind::BuyStop),
        5 => Ok(OrderKind::SellStop),
        6 => Ok(OrderKind::BuyStopLimit),
        7 => Ok(OrderKind::SellStopLimit),
        _ => Err(TransportError::Other(format!(
            "unsupported native pending type {code}"
        ))),
    }
}
fn kind_code(kind: OrderKind) -> i32 {
    match kind {
        OrderKind::BuyLimit => 2,
        OrderKind::SellLimit => 3,
        OrderKind::BuyStop => 4,
        OrderKind::SellStop => 5,
        OrderKind::BuyStopLimit => 6,
        OrderKind::SellStopLimit => 7,
    }
}

pub fn snapshot(c: &Client, server: String) -> Result<AccountSnapshot, TransportError> {
    let offset = offset(c)?;
    let terms = c
        .state
        .terms
        .as_ref()
        .ok_or_else(|| TransportError::Unavailable("native account terms missing".into()))?;
    if !(0..=8).contains(&terms.currency_digits) {
        return Err(TransportError::Unavailable(
            "native currency precision is invalid".into(),
        ));
    }
    let scale = 10f64.powi(terms.currency_digits);
    let money = |value: f64| (value * scale).round() / scale;
    let quotes: HashMap<_, _> = c
        .quotes
        .iter()
        .map(|(name, q)| {
            (
                name.clone(),
                Tick {
                    symbol: name.clone(),
                    bid: q.bid,
                    ask: q.ask,
                    time_ms: q.time_ms - offset * 1000,
                },
            )
        })
        .collect();
    let mut conversions = HashMap::new();
    let specs = c
        .state
        .symbols
        .iter()
        .map(|s| {
            let tick_size = if s.tick_size > 0.0 {
                s.tick_size
            } else {
                s.point
            };
            let conversion = *conversions
                .entry(s.profit_currency.as_str())
                .or_insert_with(|| c.conversion_rate(&s.profit_currency, &terms.currency, true));
            let margin_conversion = *conversions
                .entry(s.margin_currency.as_str())
                .or_insert_with(|| c.conversion_rate(&s.margin_currency, &terms.currency, true));
            let tick_value = super::account_tick_value(
                s.calculation_mode,
                tick_size,
                s.contract_size,
                s.tick_value,
                conversion,
            );
            let margin_per_lot = c
                .quotes
                .get(&s.name)
                .and_then(|q| margin_amount(s, 1.0, q.ask, 0, c.state.account.leverage, false))
                .zip(margin_conversion)
                .map(|(amount, rate)| amount * rate)
                .unwrap_or(0.0);
            (
                s.name.clone(),
                SymbolSpec {
                    symbol: s.name.clone(),
                    digits: s.digits as u32,
                    point: s.point,
                    tick_size,
                    tick_value,
                    volume_min: s.volume_min as f64 / 1e8,
                    volume_max: s.volume_max as f64 / 1e8,
                    volume_step: s.volume_step as f64 / 1e8,
                    contract_size: s.contract_size,
                    stops_level_points: s.stops_level as i64,
                    freeze_level_points: s.freeze_level as i64,
                    margin_per_lot,
                    reference_price: quotes.get(&s.name).map(|q| q.bid).unwrap_or(0.0),
                    // Only swap quoted in points becomes money here; any other
                    // mode stays unknown rather than guessed.
                    swap: (s.swap_mode == 1 && s.swap_long.is_finite() && s.swap_short.is_finite())
                        .then(|| crate::model::SwapTerms {
                            long_points: s.swap_long,
                            short_points: s.swap_short,
                            triple_day: s.triple_swap_day().map(|d| d as u8),
                        }),
                },
            )
        })
        .collect();
    let positions: Vec<_> = c
        .state
        .positions
        .iter()
        .map(|p| {
            Ok(Position {
                ticket: p.ticket as i64,
                symbol: p.symbol.clone(),
                side: side(p.kind)?,
                volume: p.volume as f64 / 1e8,
                price_open: p.price_open,
                sl: p.sl,
                tp: p.tp,
                profit: position_profit(c, p)?,
                swap: p.swap,
                // An MT5 position carries no commission: the broker charges it
                // on the deals, and history has it there. The slot the deal
                // record keeps it in holds the entry price on a live position
                // (24 Nov: a 1.67 profit showed as 3613.56, the 3611.89 entry
                // added on), so it is never read here.
                commission: 0.0,
                time_open: p.time - offset,
                comment: p.comment.clone(),
                magic: p.magic,
            })
        })
        .collect::<Result<_, TransportError>>()?;
    let orders = c
        .state
        .orders
        .iter()
        .filter(|o| o.kind >= 2)
        .map(|o| {
            Ok(Order {
                ticket: o.ticket as i64,
                symbol: o.symbol.clone(),
                kind: kind(o.kind)?,
                volume: o.volume as f64 / 1e8,
                price: o.price,
                sl: o.sl,
                tp: o.tp,
                time_setup: o.time - offset,
                comment: o.comment.clone(),
                stop_limit: o.stop_limit,
                expiry: if o.expiration > 0 {
                    o.expiration - offset
                } else {
                    0
                },
            })
        })
        .collect::<Result<_, TransportError>>()?;
    let equity = money(
        c.state.account.balance
            + c.state.account.credit
            + positions.iter().map(|p| p.profit + p.swap).sum::<f64>(),
    );
    let margin = c.margin().map_err(error)?;
    Ok(AccountSnapshot {
        login: c.state.account.login as i64,
        account_mode: c.account_mode.clone(),
        server,
        currency: terms.currency.clone(),
        balance: c.state.account.balance,
        equity,
        margin,
        margin_free: money(equity - margin),
        margin_level: if margin > 0.0 {
            equity / margin * 100.0
        } else {
            0.0
        },
        positions,
        orders,
        specs,
        quotes,
        timestamp_ms: super::now() * 1000,
        server_utc_offset_seconds: Some(offset),
    })
}

fn position_profit(c: &Client, p: &records::Deal) -> Result<f64, TransportError> {
    let Some(q) = c.quotes.get(&p.symbol) else {
        return Ok(p.profit);
    };
    let s = c.symbol(&p.symbol).map_err(error)?;
    let move_price = if p.kind == 0 {
        q.bid - p.price_open
    } else {
        p.price_open - q.ask
    };
    let multiplier = match s.calculation_mode {
        0 | 2 | 3 | 4 | 5 | 32 => s.contract_size,
        1 | 33 | 34 if s.tick_size > 0.0 => s.tick_value / s.tick_size,
        _ => {
            return Err(TransportError::Unavailable(format!(
                "native profit calculation mode {} is not verified",
                s.calculation_mode
            )));
        }
    };
    let money = &c.state.terms.as_ref().unwrap().currency;
    let rate = c
        .conversion_rate(&s.profit_currency, money, move_price < 0.0)
        .unwrap_or(p.profit_rate);
    if rate <= 0.0 {
        return Err(TransportError::Unavailable(
            "position currency conversion unavailable".into(),
        ));
    }
    let scale = 10f64.powi(p.money_digits);
    Ok((move_price * multiplier * p.volume as f64 / 1e8 * rate * scale).round() / scale)
}

pub fn history(
    rows: Vec<broker_wire_session::protocol::bars::Bar>,
    offset: i64,
    tf: Timeframe,
    from: i64,
    to: i64,
) -> Result<Vec<Bar>, TransportError> {
    let mut bars: BTreeMap<i64, Bar> = BTreeMap::new();
    for b in rows {
        let bucket = b.time.div_euclid(tf.seconds()) * tf.seconds() - offset;
        if bucket < from || bucket >= to {
            continue;
        }
        bars.entry(bucket)
            .and_modify(|v| {
                v.high = v.high.max(b.high);
                v.low = v.low.min(b.low);
                v.close = b.close;
                v.volume += b.tick_volume as f64;
            })
            .or_insert(Bar {
                time: bucket,
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                volume: b.tick_volume as f64,
            });
    }
    Ok(bars.into_values().collect())
}

/// Deposits, credits and charges among the rows. Their amount is where a trade's profit is.
pub fn money(rows: &[records::Deal], offset: i64) -> Vec<crate::model::MoneyMove> {
    rows.iter()
        .filter_map(|d| {
            crate::model::MoneyMove::from_mt5(
                d.kind,
                d.ticket as i64,
                d.time - offset,
                d.profit + d.commission + d.swap,
            )
        })
        .collect()
}

pub fn deals(rows: Vec<records::Deal>, offset: i64) -> Result<Vec<Deal>, TransportError> {
    rows.into_iter()
        .filter(|d| matches!(d.kind, 0 | 1))
        .map(|d| {
            Ok(Deal {
                ticket: d.ticket as i64,
                order: d.order as i64,
                position_id: d.position as i64,
                symbol: d.symbol,
                side: side(d.kind)?,
                entry: match d.entry {
                    0 => DealEntry::In,
                    1 | 3 => DealEntry::Out,
                    2 => DealEntry::InOut,
                    _ => return Err(TransportError::Other("unknown native deal entry".into())),
                },
                volume: d.volume as f64 / 1e8,
                price: d.price_open,
                profit: d.profit,
                swap: d.swap,
                commission: d.commission,
                time: d.time - offset,
                comment: d.comment,
            })
        })
        .collect()
}

pub fn trade_record(
    c: &Client,
    command: &BrokerCommand,
    id: i32,
    mutation_id: &str,
) -> Result<Vec<u8>, TransportError> {
    let mut f = MarketTradeFields {
        request_id: id,
        login: c.state.account.login,
        ..Default::default()
    };
    let position = |ticket: i64| {
        c.state
            .positions
            .iter()
            .find(|p| p.ticket == ticket as u64)
            .ok_or_else(|| TransportError::Rejected {
                retcode: 10036,
                msg: "position not found".into(),
            })
    };
    let order = |ticket: i64| {
        c.state
            .orders
            .iter()
            .find(|o| o.ticket == ticket as u64)
            .ok_or_else(|| TransportError::Rejected {
                retcode: 10035,
                msg: "order not found".into(),
            })
    };
    let volume = |v: f64, s: &records::Symbol| -> Result<u64, TransportError> {
        let scaled = v * 1e8;
        if !v.is_finite() || scaled < 0.0 || scaled > u64::MAX as f64 {
            return Err(TransportError::Rejected {
                retcode: 10014,
                msg: "invalid volume".into(),
            });
        }
        let units = scaled.round() as u64;
        if units < s.volume_min
            || units > s.volume_max
            || s.volume_step == 0
            || units % s.volume_step != 0
        {
            return Err(TransportError::Rejected {
                retcode: 10014,
                msg: "volume violates native symbol limits".into(),
            });
        }
        Ok(units)
    };
    match command {
        BrokerCommand::Market {
            symbol,
            side,
            volume: v,
            sl,
            tp,
            comment,
        } => {
            let s = c.symbol(symbol).map_err(error)?;
            f.symbol = symbol.clone();
            f.trade_type = s.execution_mode + 1;
            f.order_type = i32::from(*side == Side::Sell);
            f.volume_units = volume(*v, s)?;
            f.stop_loss = *sl;
            f.take_profit = *tp;
            f.comment = comment.clone();
        }
        BrokerCommand::Pending {
            symbol,
            kind,
            volume: v,
            price,
            sl,
            tp,
            stop_limit,
            expiry,
            comment,
        } => {
            let s = c.symbol(symbol).map_err(error)?;
            f.symbol = symbol.clone();
            f.trade_type = 5;
            f.order_type = kind_code(*kind);
            f.volume_units = volume(*v, s)?;
            f.price = *price;
            f.stop_loss = *sl;
            f.take_profit = *tp;
            f.stop_limit_price = *stop_limit;
            f.comment = comment.clone();
            if *expiry > 0 {
                f.expiration_type = 2;
                f.expiration_time = *expiry + offset(c)?;
            }
        }
        BrokerCommand::ModifyPosition { ticket, sl, tp } => {
            let p = position(*ticket)?;
            f.symbol = p.symbol.clone();
            f.trade_type = 6;
            f.position_ticket = *ticket;
            f.order_type = p.kind;
            f.stop_loss = *sl;
            f.take_profit = *tp;
        }
        BrokerCommand::ModifyOrder {
            ticket,
            price,
            sl,
            tp,
        } => {
            let o = order(*ticket)?;
            f.symbol = o.symbol.clone();
            f.trade_type = 7;
            f.order_ticket = *ticket;
            f.order_type = o.kind;
            f.price = *price;
            f.stop_loss = *sl;
            f.take_profit = *tp;
            f.stop_limit_price = o.stop_limit;
            f.expiration_time = o.expiration;
            if o.expiration > 0 {
                f.expiration_type = 2;
            }
        }
        BrokerCommand::ClosePosition { ticket, volume: v } => {
            let p = position(*ticket)?;
            let s = c.symbol(&p.symbol).map_err(error)?;
            f.symbol = p.symbol.clone();
            f.trade_type = s.execution_mode + 1;
            f.position_ticket = *ticket;
            f.order_type = 1 - p.kind;
            f.volume_units = volume(v.unwrap_or(p.volume as f64 / 1e8), s)?;
            if f.volume_units > p.volume {
                return Err(TransportError::Rejected {
                    retcode: 10038,
                    msg: "close volume exceeds position".into(),
                });
            }
        }
        BrokerCommand::CancelOrder { ticket } => {
            let o = order(*ticket)?;
            f.symbol = o.symbol.clone();
            f.trade_type = 8;
            f.order_ticket = *ticket;
            f.order_type = o.kind;
        }
    }
    let s = c.symbol(&f.symbol).map_err(error)?;
    f.digits = s.digits;
    f.fill_policy = if f.trade_type == 5 {
        2
    } else if s.execution_mode >= 2 && s.filling_flags & 2 != 0 {
        1
    } else {
        0
    };
    if matches!(f.trade_type, 1..=4) && s.execution_mode < 2 {
        let q = c.quotes.get(&f.symbol).ok_or_else(|| {
            TransportError::Unavailable("native execution requires a current quote".into())
        })?;
        f.price = if f.order_type == 0 { q.ask } else { q.bid };
        f.deviation = 20;
    }
    for p in [f.price, f.stop_loss, f.take_profit, f.stop_limit_price] {
        if !p.is_finite() || p < 0.0 {
            return Err(TransportError::Rejected {
                retcode: 10015,
                msg: "invalid price".into(),
            });
        }
    }
    if f.comment.is_empty() {
        f.comment = format!("gd:{}", mutation_id.chars().take(24).collect::<String>());
    }
    if f.comment.encode_utf16().count() > 31 {
        return Err(TransportError::Rejected {
            retcode: 10013,
            msg: "trade comment exceeds 31 UTF-16 units".into(),
        });
    }
    build_trade_record(&f).map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_and_maintenance_margin_use_separate_amounts_and_rates() {
        let info = [0; 1952];
        let mut group = [0; 1228];
        for (offset, value) in [(836, 800.0f64), (844, 400.0), (852, 2.0), (916, 3.0)] {
            group[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        }
        let symbol = records::Symbol::parse(&info, &group).unwrap();
        assert_eq!(margin_amount(&symbol, 1.0, 1.0, 0, 100, false), Some(16.0));
        assert_eq!(margin_amount(&symbol, 1.0, 1.0, 0, 100, true), Some(12.0));
        assert_eq!(margin_amount(&symbol, 1.0, 1.0, 0, 0, true), None);
    }
}
