//! The web-gateway session as a gd-core transport.
//!
//! Everything about the web-gateway session — refresh, login backoff, quotes
//! that never read zero, equity, tick streams, ticket tracking, server clock
//! and symbol specifications — lives in `broker_wire_webterm::Session`. This file
//! only maps between its types and the engine's.

use super::{Capabilities, TickStream, Transport, TransportError};
use crate::candles::Timeframe;
use crate::model::*;
use async_trait::async_trait;
use broker_wire_webterm::{DirectoryConfig, Session, SessionError, session};
use futures::stream::StreamExt;
use std::collections::HashMap;

pub struct WebTermTransport {
    session: Session,
    /// Deposits, credits and charges seen in the history, by ticket.
    moves: std::sync::Mutex<std::collections::BTreeMap<i64, crate::model::MoneyMove>>,
}

fn default_directory() -> DirectoryConfig {
    DirectoryConfig::from_env().unwrap_or_else(|_| {
        DirectoryConfig::new(
            "https://updates.metaquotes.net/public/mt5/network",
            "mt5",
            "MetaTrader 5 Terminal/5.5830 (Windows NT 10.0.22621; x64)",
        )
    })
}

impl WebTermTransport {
    pub fn new(login: u64, password: String, server: String) -> Self {
        Self {
            session: Session::with_directory(login, password, server, default_directory()),
            moves: Default::default(),
        }
    }
}

fn err(e: SessionError) -> TransportError {
    match e {
        SessionError::Unavailable(m) => TransportError::Unavailable(m),
        SessionError::Rejected { retcode, message } => TransportError::Rejected {
            retcode: retcode as i32,
            msg: message,
        },
        SessionError::Other(m) if m == "timeout" => TransportError::Timeout,
        SessionError::Other(m) => TransportError::Other(m),
    }
}

fn tf_name(tf: Timeframe) -> &'static str {
    match tf {
        Timeframe::M1 => "M1",
        Timeframe::M5 => "M5",
        Timeframe::M15 => "M15",
        Timeframe::M30 => "M30",
        Timeframe::H1 => "H1",
        Timeframe::H4 => "H4",
        Timeframe::D1 => "D1",
    }
}

fn side(s: session::Side) -> Side {
    match s {
        session::Side::Buy => Side::Buy,
        session::Side::Sell => Side::Sell,
    }
}

fn their_side(s: Side) -> session::Side {
    match s {
        Side::Buy => session::Side::Buy,
        Side::Sell => session::Side::Sell,
    }
}

fn kind(k: session::OrderKind) -> OrderKind {
    match k {
        session::OrderKind::BuyLimit => OrderKind::BuyLimit,
        session::OrderKind::SellLimit => OrderKind::SellLimit,
        session::OrderKind::BuyStop => OrderKind::BuyStop,
        session::OrderKind::SellStop => OrderKind::SellStop,
        session::OrderKind::BuyStopLimit => OrderKind::BuyStopLimit,
        session::OrderKind::SellStopLimit => OrderKind::SellStopLimit,
    }
}

fn their_kind(k: OrderKind) -> session::OrderKind {
    match k {
        OrderKind::BuyLimit => session::OrderKind::BuyLimit,
        OrderKind::SellLimit => session::OrderKind::SellLimit,
        OrderKind::BuyStop => session::OrderKind::BuyStop,
        OrderKind::SellStop => session::OrderKind::SellStop,
        OrderKind::BuyStopLimit => session::OrderKind::BuyStopLimit,
        OrderKind::SellStopLimit => session::OrderKind::SellStopLimit,
    }
}

fn money(d: &broker_wire_webterm::Deal) -> Option<crate::model::MoneyMove> {
    crate::model::MoneyMove::from_mt5(
        d.kind as i32,
        d.ticket,
        d.time,
        d.profit + d.commission + d.swap,
    )
}

/// A web-terminal deal in the engine's model. Balance, credit and other
/// non-trade deals are not trades and are left out, as the native transport
/// does; so is an entry code not yet seen.
fn deal(d: broker_wire_webterm::Deal) -> Option<Deal> {
    use broker_wire_webterm::parse::{ENTRY_IN, ENTRY_INOUT, ENTRY_OUT, ENTRY_OUT_BY};
    let side = match d.kind {
        0 => Side::Buy,
        1 => Side::Sell,
        _ => return None,
    };
    let entry = match d.entry {
        ENTRY_IN => DealEntry::In,
        ENTRY_OUT | ENTRY_OUT_BY => DealEntry::Out,
        ENTRY_INOUT => DealEntry::InOut,
        other => {
            tracing::warn!(target: "talyon_core::webterm", ticket = d.ticket, entry = other, "web-terminal deal with an unknown entry left out");
            return None;
        }
    };
    Some(Deal {
        ticket: d.ticket,
        order: d.order,
        position_id: d.position,
        symbol: d.symbol,
        side,
        entry,
        volume: d.volume,
        price: d.price,
        profit: d.profit,
        swap: d.swap,
        commission: d.commission,
        time: d.time,
        comment: d.comment,
    })
}

/// The engine's specification of a web-terminal symbol. Fields the web
/// terminal has not specified stay zero, which the engine refuses to size
/// against rather than trusting a default.
fn spec(x: &broker_wire_webterm::Symbol, tick_value: f64, reference_price: f64) -> SymbolSpec {
    SymbolSpec {
        symbol: x.name.clone(),
        digits: x.digits,
        point: x.point,
        tick_size: if x.tick_size > 0.0 {
            x.tick_size
        } else {
            x.point
        },
        tick_value,
        volume_min: x.min_volume,
        volume_step: x.volume_step,
        volume_max: x.max_volume,
        contract_size: x.contract_size,
        stops_level_points: x.stops_level as i64,
        freeze_level_points: x.freeze_level as i64,
        margin_per_lot: 0.0,
        swap: None,
        reference_price,
    }
}

fn bar(c: broker_wire_webterm::Candle) -> Bar {
    Bar {
        time: c.time,
        open: c.open,
        high: c.high,
        low: c.low,
        close: c.close,
        volume: c.volume,
    }
}

#[async_trait]
impl Transport for WebTermTransport {
    fn name(&self) -> &'static str {
        "webterm"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            ticks: true,
            history: true,
            deals: true,
            orders: true,
        }
    }

    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
        let s = self.session.snapshot().await.map_err(err)?;
        if s.refreshed {
            tracing::info!(target: "talyon_core::webterm", "refreshed the web-terminal session before it could go stale");
        }
        let quotes: HashMap<String, Tick> = s
            .quotes
            .into_iter()
            .map(|(k, q)| {
                (
                    k,
                    Tick {
                        symbol: q.symbol,
                        time_ms: q.time_ms,
                        bid: q.bid,
                        ask: q.ask,
                    },
                )
            })
            .collect();
        let specs = s
            .symbols
            .iter()
            .map(|(name, x)| {
                let tick_value = s.tick_values.get(name).copied().unwrap_or(0.0);
                (
                    name.clone(),
                    spec(
                        x,
                        tick_value,
                        quotes.get(name).map(|t| t.bid).unwrap_or(0.0),
                    ),
                )
            })
            .collect();
        // The web terminal sends no used margin; it is a display field here and
        // nothing decides on it, so it is reported as unknown, not invented.
        let equity = s.account.equity;
        Ok(AccountSnapshot {
            login: s.account.login as i64,
            account_mode: Some(if s.account.server.to_lowercase().contains("demo") {
                "demo".into()
            } else {
                "real".into()
            }),
            server_utc_offset_seconds: Some(s.account.timezone_shift_seconds),
            server: s.account.server,
            currency: s.account.currency,
            balance: s.account.balance,
            equity,
            margin: 0.0,
            margin_free: equity,
            margin_level: 0.0,
            positions: s
                .positions
                .into_iter()
                .map(|p| Position {
                    ticket: p.ticket,
                    symbol: p.symbol,
                    side: side(session::Side::from_code(p.side)),
                    volume: p.volume,
                    price_open: p.price,
                    sl: p.sl,
                    tp: p.tp,
                    profit: p.profit,
                    swap: p.swap,
                    commission: p.commission,
                    time_open: p.time,
                    comment: p.comment,
                    magic: p.magic,
                })
                .collect(),
            orders: s
                .orders
                .into_iter()
                // A market order still with the dealer is listed as a plain buy or sell.
                .filter(|o| o.kind >= 2)
                .map(|o| Order {
                    ticket: o.ticket,
                    symbol: o.symbol,
                    kind: kind(session::OrderKind::from_code(o.kind)),
                    volume: o.volume,
                    price: o.price,
                    sl: o.sl,
                    tp: o.tp,
                    time_setup: o.time,
                    comment: o.comment,
                    stop_limit: o.stop_limit,
                    expiry: o.expiry,
                })
                .collect(),
            specs,
            quotes,
            timestamp_ms: s.timestamp_ms,
        })
    }

    async fn history(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        let rows = self
            .session
            .history(symbol, tf_name(tf), tf.seconds(), from, to)
            .await
            .map_err(err)?;
        Ok(rows.into_iter().map(bar).collect())
    }

    async fn history_latest(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        let rows = self
            .session
            .history_latest(symbol, tf_name(tf), count, before)
            .await
            .map_err(err)?;
        Ok(rows.into_iter().map(bar).collect())
    }

    async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError> {
        let rows = self.session.deals(from, to).await.map_err(err)?;
        self.moves
            .lock()
            .unwrap()
            .extend(rows.iter().filter_map(money).map(|m| (m.ticket, m)));
        Ok(rows.into_iter().filter_map(deal).collect())
    }

    fn money_moves(&self, from: i64) -> Option<Vec<crate::model::MoneyMove>> {
        Some(
            self.moves
                .lock()
                .unwrap()
                .values()
                .filter(|m| m.time >= from)
                .cloned()
                .collect(),
        )
    }

    async fn ticks(&self, symbols: &[String]) -> Result<TickStream, TransportError> {
        let stream = self.session.ticks(symbols).await.map_err(err)?;
        Ok(stream
            .map(|q| Tick {
                symbol: q.symbol,
                time_ms: q.time_ms,
                bid: q.bid,
                ask: q.ask,
            })
            .boxed())
    }

    async fn resubscribe(&self, symbols: &[String]) -> Result<(), TransportError> {
        self.session.resubscribe(symbols).await.map_err(err)
    }

    async fn send(
        &self,
        cmd: &BrokerCommand,
        mutation_id: &str,
    ) -> Result<BrokerResult, TransportError> {
        let command = match cmd {
            BrokerCommand::Market {
                symbol,
                side,
                volume,
                sl,
                tp,
                comment,
            } => session::Command::Market {
                symbol: symbol.clone(),
                side: their_side(*side),
                volume: *volume,
                sl: *sl,
                tp: *tp,
                comment: comment.clone(),
            },
            BrokerCommand::Pending {
                symbol,
                kind,
                volume,
                price,
                sl,
                tp,
                stop_limit,
                comment,
                ..
            } => session::Command::Pending {
                symbol: symbol.clone(),
                kind: their_kind(*kind),
                volume: *volume,
                price: *price,
                sl: *sl,
                tp: *tp,
                stop_limit: *stop_limit,
                comment: comment.clone(),
            },
            BrokerCommand::ClosePosition { ticket, volume } => session::Command::ClosePosition {
                ticket: *ticket,
                volume: *volume,
            },
            BrokerCommand::CancelOrder { ticket } => {
                session::Command::CancelOrder { ticket: *ticket }
            }
            BrokerCommand::ModifyPosition { ticket, sl, tp } => session::Command::ModifyPosition {
                ticket: *ticket,
                sl: *sl,
                tp: *tp,
            },
            BrokerCommand::ModifyOrder {
                ticket,
                price,
                sl,
                tp,
            } => session::Command::ModifyOrder {
                ticket: *ticket,
                price: *price,
                sl: *sl,
                tp: *tp,
            },
        };
        let receipt = self
            .session
            .send_with_id(&command, mutation_id)
            .await
            .map_err(err)?;
        // An accepted entry without a ticket remains uncertain. Never assign
        // it an unrelated order merely because that order appeared recently.
        if receipt.ticket.is_none()
            && matches!(
                cmd,
                BrokerCommand::Market { .. } | BrokerCommand::Pending { .. }
            )
        {
            return Err(TransportError::Other(format!(
                "web-terminal order sent (code {}) but not yet seen in the book",
                receipt.retcode
            )));
        }
        Ok(broker_result_for(cmd, receipt))
    }

    async fn settled(&self, mutation_id: &str, receipt: &BrokerResult) {
        let result = if receipt.ok {
            Ok(session::Receipt {
                retcode: receipt.retcode.unwrap_or(0) as u32,
                ticket: receipt.order.or(receipt.position),
                deal: receipt.deal,
                price: receipt.price,
            })
        } else {
            Err(SessionError::Rejected {
                retcode: receipt.retcode.unwrap_or(0) as u32,
                message: receipt.error.clone(),
            })
        };
        self.session.settled(mutation_id, result).await;
    }

    async fn receipt(
        &self,
        mutation_id: &str,
        command: &BrokerCommand,
    ) -> Result<Option<BrokerResult>, TransportError> {
        match self.session.receipt(mutation_id).await {
            Ok(receipt) => Ok(receipt
                .filter(|r| !command.is_entry() || r.ticket.is_some())
                .map(|r| broker_result_for(command, r))),
            Err(SessionError::Rejected { retcode, message }) => Ok(Some(BrokerResult {
                ok: false,
                retcode: Some(retcode as i32),
                order: None,
                deal: None,
                position: None,
                price: None,
                error: message,
            })),
            Err(error) => Err(err(error)),
        }
    }
}

/// A close or modify acts on a position the command names; its receipt's
/// ticket is the closing order's, not the position's.
fn broker_result_for(command: &BrokerCommand, receipt: session::Receipt) -> BrokerResult {
    let mut r = broker_result(receipt);
    if let BrokerCommand::ClosePosition { ticket, .. }
    | BrokerCommand::ModifyPosition { ticket, .. } = command
    {
        r.position = Some(*ticket);
    }
    r
}

fn broker_result(receipt: session::Receipt) -> BrokerResult {
    BrokerResult {
        ok: true,
        retcode: Some(receipt.retcode as i32),
        order: receipt.ticket,
        deal: receipt.deal,
        position: receipt.ticket,
        price: receipt.price,
        error: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wt(kind: u32, entry: u32) -> broker_wire_webterm::Deal {
        broker_wire_webterm::Deal {
            ticket: 7,
            order: 8,
            position: 6,
            magic: 3,
            symbol: "XAUUSD".into(),
            kind,
            entry,
            volume: 0.02,
            price: 2650.5,
            sl: 0.0,
            tp: 0.0,
            profit: 12.34,
            commission: -0.7,
            swap: -1.25,
            contract_size: 100.0,
            time: 1_758_800_000,
            time_ms: 1_758_800_000_250,
            comment: "x".into(),
        }
    }

    #[test]
    fn web_terminal_deals_pair_by_position_with_their_entry() {
        let open = deal(wt(0, 0)).unwrap();
        assert_eq!(
            (open.side, open.entry, open.position_id),
            (Side::Buy, DealEntry::In, 6)
        );
        assert_eq!(
            (open.time, open.swap, open.commission, open.profit),
            (1_758_800_000, -1.25, -0.7, 12.34)
        );
        let close = deal(wt(1, 1)).unwrap();
        assert_eq!(
            (close.side, close.entry, close.position_id),
            (Side::Sell, DealEntry::Out, 6)
        );
        assert_eq!(
            deal(wt(1, 3)).unwrap().entry,
            DealEntry::Out,
            "a close-by closes"
        );
        assert_eq!(deal(wt(0, 2)).unwrap().entry, DealEntry::InOut);
    }

    #[test]
    fn balance_deals_and_unknown_entries_are_not_trades() {
        assert!(deal(wt(2, 0)).is_none(), "a deposit is not a buy");
        use crate::model::MoneyKind;
        let mut put_in = wt(2, 0);
        (put_in.profit, put_in.commission, put_in.swap) = (500.0, 0.0, 0.0);
        assert!(money(&put_in).is_some_and(|m| m.kind == MoneyKind::Deposit && m.amount == 500.0));
        assert!(money(&wt(0, 0)).is_none(), "a trade is not a deposit");
        assert!(deal(wt(0, 9)).is_none());
    }

    #[test]
    fn an_unspecified_symbol_cannot_be_sized_and_a_specified_one_can() {
        let listed = broker_wire_webterm::Symbol {
            name: "USDX".into(),
            digits: 3,
            point: 0.001,
            ..Default::default()
        };
        assert!(
            crate::execution::loss_to_stop(&spec(&listed, 0.0, 0.0), 100.0, 99.0, 0.1).is_err()
        );
        let full = broker_wire_webterm::Symbol {
            contract_size: 100.0,
            min_volume: 0.1,
            volume_step: 0.1,
            max_volume: 500.0,
            full: true,
            ..listed
        };
        let s = spec(&full, 0.08, 100.5);
        assert_eq!(
            (s.tick_size, s.tick_value, s.volume_min, s.contract_size),
            (0.001, 0.08, 0.1, 100.0)
        );
        let loss = crate::execution::loss_to_stop(&s, 100.0, 99.0, 0.1).unwrap();
        assert!(
            (loss - 8.0).abs() < 1e-9,
            "a 1.000 move is 1000 ticks x 0.08 x 0.1 lots, got {loss}"
        );
    }
}
