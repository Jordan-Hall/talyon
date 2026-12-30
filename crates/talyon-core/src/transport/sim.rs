//! An in-memory broker. Deterministic, so the engine, rules and API contract can
//! be tested end to end without a terminal. Fills market orders at the touch,
//! triggers pending orders and SL/TP as ticks arrive, records deals, and can
//! generate seeded random-walk history.

use super::{Capabilities, TickStream, Transport, TransportError};
use crate::candles::{Timeframe, bucket};
use crate::model::*;
use async_trait::async_trait;
use futures::StreamExt;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

#[derive(Debug)]
struct SimState {
    balance: f64,
    positions: Vec<Position>,
    orders: Vec<Order>,
    deals: Vec<Deal>,
    specs: HashMap<String, SymbolSpec>,
    quotes: HashMap<String, Tick>,
    next_ticket: i64,
    now_ms: i64,
    /// Fail every send with this retcode (for tests).
    fail_with: Option<(i32, String)>,
    /// Time out every deal-history request (for tests): a busy bridge.
    deals_time_out: bool,
    /// Deposits, credits and charges (for tests).
    moves: Vec<crate::model::MoneyMove>,
    /// Candles to answer with in place of made-up ones (for tests).
    candles: HashMap<String, Vec<Bar>>,
    /// Time out every candle request (for tests): a feed with no older ones.
    history_time_out: bool,
    /// Answer every cancel with a timeout, leaving the order (for tests): a
    /// broker whose dealer is slow.
    cancels_time_out: bool,
    /// Cancels that reached the broker (for tests).
    pub cancels_sent: usize,
}

#[derive(Clone)]
pub struct SimTransport {
    state: Arc<Mutex<SimState>>,
    ticks: broadcast::Sender<Tick>,
}

pub const RETCODE_DONE: i32 = 10009;
pub const RETCODE_INVALID_STOPS: i32 = 10016;
pub const RETCODE_INVALID_VOLUME: i32 = 10014;
pub const RETCODE_POSITION_CLOSED: i32 = 10036;
pub const RETCODE_INVALID_PRICE: i32 = 10015;

impl Default for SimTransport {
    fn default() -> Self {
        Self::new(10_000.0)
    }
}

impl SimTransport {
    pub fn new(balance: f64) -> Self {
        let mut specs = HashMap::new();
        specs.insert("XAUUSD".to_string(), SymbolSpec::xauusd());
        specs.insert("BTCUSD".to_string(), SymbolSpec::btcusd());
        let (tx, _) = broadcast::channel(4096);
        Self {
            state: Arc::new(Mutex::new(SimState {
                balance,
                positions: vec![],
                orders: vec![],
                deals: vec![],
                specs,
                quotes: HashMap::new(),
                next_ticket: 1000,
                now_ms: 1_700_000_000_000,
                fail_with: None,
                cancels_time_out: false,
                cancels_sent: 0,
                deals_time_out: false,
                moves: vec![],
                candles: HashMap::new(),
                history_time_out: false,
            })),
            ticks: tx,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SimState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_spec(&self, spec: SymbolSpec) {
        self.lock().specs.insert(spec.symbol.clone(), spec);
    }

    pub fn fail_next_with(&self, retcode: Option<(i32, String)>) {
        self.lock().fail_with = retcode;
    }

    pub fn cancels_time_out(&self, on: bool) {
        self.lock().cancels_time_out = on;
    }

    pub fn cancels_sent(&self) -> usize {
        self.lock().cancels_sent
    }

    pub fn history_time_out(&self, on: bool) {
        self.lock().history_time_out = on;
    }

    pub fn deals_time_out(&self, on: bool) {
        self.lock().deals_time_out = on;
    }

    /// Money in or out with no trade behind it. `listed` false: the broker's history does not show it.
    pub fn move_money(
        &self,
        amount: f64,
        kind: crate::model::MoneyKind,
        time_s: i64,
        listed: bool,
    ) {
        let mut s = self.lock();
        s.balance += amount;
        let ticket = s.next_ticket;
        s.next_ticket += 1;
        if listed {
            s.moves.push(crate::model::MoneyMove {
                ticket,
                time: time_s,
                amount,
                kind,
            });
        }
    }

    /// Candles the broker would answer with (for tests).
    pub fn set_history(&self, symbol: &str, bars: Vec<Bar>) {
        self.lock().candles.insert(symbol.to_string(), bars);
    }

    /// Move a position's opening (and its entry deal) to `time_s`, as if it
    /// had been opened then: a trade carried over from an earlier day.
    pub fn backdate_position(&self, ticket: i64, time_s: i64) {
        let mut s = self.lock();
        for p in s.positions.iter_mut().filter(|p| p.ticket == ticket) {
            p.time_open = time_s;
        }
        for d in s
            .deals
            .iter_mut()
            .filter(|d| d.position_id == ticket && d.entry == DealEntry::In)
        {
            d.time = time_s;
        }
    }

    pub fn now_ms(&self) -> i64 {
        self.lock().now_ms
    }

    /// Advance the market: updates the quote, fills what the price crossed,
    /// marks positions to market, and publishes the tick to subscribers.
    pub fn push_tick(&self, symbol: &str, bid: f64, ask: f64, time_ms: i64) {
        let tick = Tick {
            symbol: symbol.to_string(),
            time_ms,
            bid,
            ask,
        };
        {
            let mut s = self.lock();
            s.now_ms = s.now_ms.max(time_ms);
            s.quotes.insert(symbol.to_string(), tick.clone());
            Self::fill_pending(&mut s, &tick);
            Self::trigger_stops(&mut s, &tick);
            Self::mark_to_market(&mut s);
        }
        let _ = self.ticks.send(tick);
    }

    fn fill_pending(s: &mut SimState, t: &Tick) {
        // expiry first: an order that has timed out never fills
        let now = t.time_ms / 1000;
        s.orders.retain(|o| o.expiry <= 0 || o.expiry > now);

        let mut filled = Vec::new();
        let mut armed = Vec::new();
        for o in s.orders.iter().filter(|o| o.symbol == t.symbol) {
            let hit = match o.kind {
                OrderKind::BuyLimit => t.ask <= o.price,
                OrderKind::SellLimit => t.bid >= o.price,
                OrderKind::BuyStop | OrderKind::BuyStopLimit => t.ask >= o.price,
                OrderKind::SellStop | OrderKind::SellStopLimit => t.bid <= o.price,
            };
            if !hit {
                continue;
            }
            // A stop-limit does not fill when its stop is touched: it becomes a
            // limit order at stop_limit, which fills on a later tick (or never).
            if o.kind.needs_stop_limit() {
                armed.push(o.ticket);
            } else {
                filled.push(o.clone());
            }
        }
        for ticket in armed {
            if let Some(o) = s.orders.iter_mut().find(|x| x.ticket == ticket) {
                o.kind = o.kind.triggered_into();
                o.price = o.stop_limit;
                o.stop_limit = 0.0;
            }
        }
        for o in filled {
            s.orders.retain(|x| x.ticket != o.ticket);
            let side = o.kind.side();
            let price = o.price;
            Self::open_position(
                s, &o.symbol, side, o.volume, price, o.sl, o.tp, &o.comment, o.ticket, t.time_ms,
            );
        }
    }

    fn open_position(
        s: &mut SimState,
        symbol: &str,
        side: Side,
        volume: f64,
        price: f64,
        sl: f64,
        tp: f64,
        comment: &str,
        order: i64,
        time_ms: i64,
    ) -> (i64, i64) {
        let ticket = order;
        let deal = s.next_ticket;
        s.next_ticket += 1;
        s.positions.push(Position {
            ticket,
            symbol: symbol.to_string(),
            side,
            volume,
            price_open: price,
            sl,
            tp,
            profit: 0.0,
            swap: 0.0,
            commission: 0.0,
            time_open: time_ms / 1000,
            comment: comment.to_string(),
            magic: 0,
        });
        s.deals.push(Deal {
            ticket: deal,
            order,
            position_id: ticket,
            symbol: symbol.to_string(),
            side,
            entry: DealEntry::In,
            volume,
            price,
            profit: 0.0,
            swap: 0.0,
            commission: 0.0,
            time: time_ms / 1000,
            comment: comment.to_string(),
        });
        (ticket, deal)
    }

    fn pnl(spec: &SymbolSpec, p: &Position, price: f64) -> f64 {
        let diff = (price - p.price_open) * p.side.sign();
        if spec.tick_size <= 0.0 {
            return 0.0;
        }
        diff / spec.tick_size * spec.tick_value * p.volume
    }

    fn close_position(
        s: &mut SimState,
        ticket: i64,
        volume: Option<f64>,
        price_hint: Option<f64>,
        comment: &str,
    ) -> Result<BrokerResult, TransportError> {
        let idx = s.positions.iter().position(|p| p.ticket == ticket).ok_or(
            TransportError::Rejected {
                retcode: RETCODE_POSITION_CLOSED,
                msg: "position not found".into(),
            },
        )?;
        let p = s.positions[idx].clone();
        let spec = s.specs.get(&p.symbol).cloned().unwrap_or_default();
        let quote = s
            .quotes
            .get(&p.symbol)
            .cloned()
            .ok_or(TransportError::Unavailable("no quote".into()))?;
        let price = price_hint.unwrap_or(match p.side {
            Side::Buy => quote.bid,
            Side::Sell => quote.ask,
        });
        let vol = volume.unwrap_or(p.volume).min(p.volume);
        if vol <= 0.0 {
            return Err(TransportError::Rejected {
                retcode: RETCODE_INVALID_VOLUME,
                msg: "invalid volume".into(),
            });
        }
        let profit = Self::pnl(&spec, &p, price) * (vol / p.volume);
        let deal = s.next_ticket;
        s.next_ticket += 1;
        s.balance += profit;
        s.deals.push(Deal {
            ticket: deal,
            order: deal,
            position_id: p.ticket,
            symbol: p.symbol.clone(),
            side: p.side.opposite(),
            entry: DealEntry::Out,
            volume: vol,
            price,
            profit,
            swap: 0.0,
            commission: 0.0,
            time: quote.time_ms / 1000,
            comment: comment.into(),
        });
        if vol + 1e-9 >= p.volume {
            s.positions.remove(idx);
        } else {
            s.positions[idx].volume -= vol;
        }
        Ok(BrokerResult {
            ok: true,
            retcode: Some(RETCODE_DONE),
            order: Some(deal),
            deal: Some(deal),
            position: Some(p.ticket),
            price: Some(price),
            error: String::new(),
        })
    }

    fn trigger_stops(s: &mut SimState, t: &Tick) {
        let hits: Vec<(i64, f64, &'static str)> = s
            .positions
            .iter()
            .filter(|p| p.symbol == t.symbol)
            .filter_map(|p| {
                let px = match p.side {
                    Side::Buy => t.bid,
                    Side::Sell => t.ask,
                };
                let sl_hit = p.sl > 0.0
                    && ((p.side == Side::Buy && px <= p.sl)
                        || (p.side == Side::Sell && px >= p.sl));
                let tp_hit = p.tp > 0.0
                    && ((p.side == Side::Buy && px >= p.tp)
                        || (p.side == Side::Sell && px <= p.tp));
                if sl_hit {
                    Some((p.ticket, p.sl, "[sl]"))
                } else if tp_hit {
                    Some((p.ticket, p.tp, "[tp]"))
                } else {
                    None
                }
            })
            .collect();
        for (ticket, price, tag) in hits {
            let _ = Self::close_position(s, ticket, None, Some(price), tag);
        }
    }

    fn mark_to_market(s: &mut SimState) {
        let specs = s.specs.clone();
        let quotes = s.quotes.clone();
        for p in s.positions.iter_mut() {
            if let (Some(spec), Some(q)) = (specs.get(&p.symbol), quotes.get(&p.symbol)) {
                let px = match p.side {
                    Side::Buy => q.bid,
                    Side::Sell => q.ask,
                };
                p.profit = Self::pnl(spec, p, px);
            }
        }
    }

    fn check_stops(
        spec: &SymbolSpec,
        side: Side,
        entry: f64,
        sl: f64,
        tp: f64,
    ) -> Result<(), TransportError> {
        let min = spec.min_stop_distance();
        let bad = |ok: bool| {
            if ok {
                Ok(())
            } else {
                Err(TransportError::Rejected {
                    retcode: RETCODE_INVALID_STOPS,
                    msg: "invalid stops".into(),
                })
            }
        };
        if sl > 0.0 {
            match side {
                Side::Buy => bad(sl <= entry - min)?,
                Side::Sell => bad(sl >= entry + min)?,
            }
        }
        if tp > 0.0 {
            match side {
                Side::Buy => bad(tp >= entry + min)?,
                Side::Sell => bad(tp <= entry - min)?,
            }
        }
        Ok(())
    }

    fn equity(s: &SimState) -> f64 {
        s.balance
            + s.positions
                .iter()
                .map(|p| p.profit + p.swap + p.commission)
                .sum::<f64>()
    }

    pub fn snapshot_sync(&self) -> AccountSnapshot {
        let s = self.lock();
        AccountSnapshot {
            login: 1,
            account_mode: Some("sim".into()),
            server: "Sim".into(),
            currency: "USD".into(),
            balance: s.balance,
            equity: Self::equity(&s),
            margin: 0.0,
            margin_free: Self::equity(&s),
            margin_level: 0.0,
            positions: s.positions.clone(),
            orders: s.orders.clone(),
            specs: s.specs.clone(),
            quotes: s.quotes.clone(),
            timestamp_ms: s.now_ms,
            server_utc_offset_seconds: Some(0),
        }
    }

    /// Deterministic random-walk bars ending at `end` (bar-aligned), oldest first.
    pub fn synthetic_bars(symbol: &str, tf: Timeframe, count: usize, end: i64) -> Vec<Bar> {
        let mut seed: u64 = symbol.bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        });
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 10_000) as f64 / 10_000.0 - 0.5
        };
        let base = if symbol == "BTCUSD" {
            60_000.0
        } else {
            2_400.0
        };
        let step = base * 0.002;
        let last = bucket(end, tf) - tf.seconds();
        let start = last - (count as i64 - 1) * tf.seconds();
        let mut price = base;
        let mut out = Vec::with_capacity(count);
        for i in 0..count as i64 {
            let open = price;
            let a = open + next() * step;
            let b = open + next() * step;
            let close = open + next() * step;
            let high = open.max(a).max(b).max(close);
            let low = open.min(a).min(b).min(close);
            out.push(Bar {
                time: start + i * tf.seconds(),
                open,
                high,
                low,
                close,
                volume: 100.0 + next().abs() * 1000.0,
            });
            price = close;
        }
        out
    }
}

#[async_trait]
impl Transport for SimTransport {
    fn name(&self) -> &'static str {
        "sim"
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
        Ok(self.snapshot_sync())
    }

    async fn history(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        if self.lock().history_time_out {
            return Err(TransportError::Timeout);
        }
        if let Some(bars) = self.lock().candles.get(symbol) {
            return Ok(bars
                .iter()
                .filter(|b| b.time >= from && b.time <= to)
                .copied()
                .collect());
        }
        let count = ((to - from) / tf.seconds()).max(0) as usize;
        Ok(Self::synthetic_bars(symbol, tf, count, to))
    }

    async fn history_latest(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        if self.lock().history_time_out {
            return Err(TransportError::Timeout);
        }
        let end = before.unwrap_or(self.now_ms() / 1000 + tf.seconds());
        Ok(Self::synthetic_bars(symbol, tf, count, end))
    }

    async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError> {
        if self.lock().deals_time_out {
            return Err(TransportError::Timeout);
        }
        Ok(self
            .lock()
            .deals
            .iter()
            .filter(|d| d.time >= from && d.time < to)
            .cloned()
            .collect())
    }

    fn money_moves(&self, from: i64) -> Option<Vec<crate::model::MoneyMove>> {
        Some(
            self.lock()
                .moves
                .iter()
                .filter(|m| m.time >= from)
                .cloned()
                .collect(),
        )
    }

    /// Read straight from the simulated book: as of the call.
    async fn deals_checked(
        &self,
        from: i64,
        to: i64,
    ) -> Result<(Vec<Deal>, Option<i64>), TransportError> {
        let read_ms = crate::engine::now_ms();
        Ok((self.deals(from, to).await?, Some(read_ms)))
    }

    async fn ticks(&self, symbols: &[String]) -> Result<TickStream, TransportError> {
        let wanted: Vec<String> = symbols.to_vec();
        let rx = self.ticks.subscribe();
        let stream = tokio_stream::wrappers::BroadcastStream::new(rx).filter_map(move |r| {
            let wanted = wanted.clone();
            async move {
                match r {
                    Ok(t) if wanted.is_empty() || wanted.contains(&t.symbol) => Some(t),
                    _ => None,
                }
            }
        });
        Ok(stream.boxed())
    }

    async fn send(
        &self,
        cmd: &BrokerCommand,
        mutation_id: &str,
    ) -> Result<BrokerResult, TransportError> {
        let mut s = self.lock();
        if let Some((code, msg)) = s.fail_with.take() {
            return Err(TransportError::Rejected { retcode: code, msg });
        }
        if matches!(cmd, BrokerCommand::CancelOrder { .. }) {
            s.cancels_sent += 1;
            if s.cancels_time_out {
                return Err(TransportError::Timeout);
            }
        }
        let now = s.now_ms;
        match cmd {
            BrokerCommand::Market {
                symbol,
                side,
                volume,
                sl,
                tp,
                comment,
            } => {
                let spec = s
                    .specs
                    .get(symbol)
                    .cloned()
                    .ok_or(TransportError::Rejected {
                        retcode: RETCODE_INVALID_PRICE,
                        msg: "unknown symbol".into(),
                    })?;
                let q = s
                    .quotes
                    .get(symbol)
                    .cloned()
                    .ok_or(TransportError::Unavailable("no quote".into()))?;
                if *volume < spec.volume_min || *volume > spec.volume_max {
                    return Err(TransportError::Rejected {
                        retcode: RETCODE_INVALID_VOLUME,
                        msg: "invalid volume".into(),
                    });
                }
                let price = match side {
                    Side::Buy => q.ask,
                    Side::Sell => q.bid,
                };
                Self::check_stops(&spec, *side, price, *sl, *tp)?;
                let order = s.next_ticket;
                s.next_ticket += 1;
                let c = if comment.is_empty() {
                    mutation_id
                } else {
                    comment
                };
                let (ticket, deal) = Self::open_position(
                    &mut s, symbol, *side, *volume, price, *sl, *tp, c, order, now,
                );
                Self::mark_to_market(&mut s);
                Ok(BrokerResult {
                    ok: true,
                    retcode: Some(RETCODE_DONE),
                    order: Some(order),
                    deal: Some(deal),
                    position: Some(ticket),
                    price: Some(price),
                    error: String::new(),
                })
            }
            BrokerCommand::Pending {
                symbol,
                kind,
                volume,
                price,
                sl,
                tp,
                stop_limit,
                expiry,
                comment,
            } => {
                let spec = s
                    .specs
                    .get(symbol)
                    .cloned()
                    .ok_or(TransportError::Rejected {
                        retcode: RETCODE_INVALID_PRICE,
                        msg: "unknown symbol".into(),
                    })?;
                let q = s
                    .quotes
                    .get(symbol)
                    .cloned()
                    .ok_or(TransportError::Unavailable("no quote".into()))?;
                if *volume < spec.volume_min || *volume > spec.volume_max {
                    return Err(TransportError::Rejected {
                        retcode: RETCODE_INVALID_VOLUME,
                        msg: "invalid volume".into(),
                    });
                }
                let ok_side = match kind {
                    OrderKind::BuyLimit => *price < q.ask,
                    OrderKind::SellLimit => *price > q.bid,
                    OrderKind::BuyStop | OrderKind::BuyStopLimit => *price > q.ask,
                    OrderKind::SellStop | OrderKind::SellStopLimit => *price < q.bid,
                };
                if !ok_side {
                    return Err(TransportError::Rejected {
                        retcode: RETCODE_INVALID_PRICE,
                        msg: "invalid price".into(),
                    });
                }
                if kind.needs_stop_limit() && *stop_limit <= 0.0 {
                    return Err(TransportError::Rejected {
                        retcode: RETCODE_INVALID_PRICE,
                        msg: "stop-limit needs a limit price".into(),
                    });
                }
                Self::check_stops(&spec, kind.side(), *price, *sl, *tp)?;
                let ticket = s.next_ticket;
                s.next_ticket += 1;
                let c = if comment.is_empty() {
                    mutation_id
                } else {
                    comment
                };
                s.orders.push(Order {
                    ticket,
                    symbol: symbol.clone(),
                    kind: *kind,
                    volume: *volume,
                    price: *price,
                    sl: *sl,
                    tp: *tp,
                    time_setup: now / 1000,
                    comment: c.to_string(),
                    stop_limit: *stop_limit,
                    expiry: *expiry,
                });
                Ok(BrokerResult {
                    ok: true,
                    retcode: Some(RETCODE_DONE),
                    order: Some(ticket),
                    deal: None,
                    position: None,
                    price: Some(*price),
                    error: String::new(),
                })
            }
            BrokerCommand::ModifyPosition { ticket, sl, tp } => {
                let idx = s.positions.iter().position(|p| p.ticket == *ticket).ok_or(
                    TransportError::Rejected {
                        retcode: RETCODE_POSITION_CLOSED,
                        msg: "position not found".into(),
                    },
                )?;
                let p = s.positions[idx].clone();
                let spec = s.specs.get(&p.symbol).cloned().unwrap_or_default();
                let q = s
                    .quotes
                    .get(&p.symbol)
                    .cloned()
                    .ok_or(TransportError::Unavailable("no quote".into()))?;
                let ref_price = match p.side {
                    Side::Buy => q.bid,
                    Side::Sell => q.ask,
                };
                Self::check_stops(&spec, p.side, ref_price, *sl, *tp)?;
                s.positions[idx].sl = *sl;
                s.positions[idx].tp = *tp;
                Ok(BrokerResult {
                    ok: true,
                    retcode: Some(RETCODE_DONE),
                    position: Some(*ticket),
                    ..Default::default()
                })
            }
            BrokerCommand::ModifyOrder {
                ticket,
                price,
                sl,
                tp,
            } => {
                let idx = s.orders.iter().position(|o| o.ticket == *ticket).ok_or(
                    TransportError::Rejected {
                        retcode: RETCODE_POSITION_CLOSED,
                        msg: "order not found".into(),
                    },
                )?;
                let o = s.orders[idx].clone();
                let spec = s.specs.get(&o.symbol).cloned().unwrap_or_default();
                Self::check_stops(&spec, o.kind.side(), *price, *sl, *tp)?;
                s.orders[idx].price = *price;
                s.orders[idx].sl = *sl;
                s.orders[idx].tp = *tp;
                Ok(BrokerResult {
                    ok: true,
                    retcode: Some(RETCODE_DONE),
                    order: Some(*ticket),
                    ..Default::default()
                })
            }
            BrokerCommand::ClosePosition { ticket, volume } => {
                let r = Self::close_position(&mut s, *ticket, *volume, None, mutation_id)?;
                Self::mark_to_market(&mut s);
                Ok(r)
            }
            BrokerCommand::CancelOrder { ticket } => {
                let before = s.orders.len();
                s.orders.retain(|o| o.ticket != *ticket);
                if s.orders.len() == before {
                    return Err(TransportError::Rejected {
                        retcode: RETCODE_POSITION_CLOSED,
                        msg: "order not found".into(),
                    });
                }
                Ok(BrokerResult {
                    ok: true,
                    retcode: Some(RETCODE_DONE),
                    order: Some(*ticket),
                    ..Default::default()
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buy(volume: f64, sl: f64, tp: f64) -> BrokerCommand {
        BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume,
            sl,
            tp,
            comment: "t".into(),
        }
    }

    #[tokio::test]
    async fn market_buy_opens_position_and_sl_closes_it() {
        let sim = SimTransport::new(1000.0);
        sim.push_tick("XAUUSD", 2000.0, 2000.2, 1);
        let r = sim.send(&buy(0.1, 1990.0, 2020.0), "m1").await.unwrap();
        assert!(r.ok);
        assert_eq!(r.price, Some(2000.2));
        let snap = sim.snapshot().await.unwrap();
        assert_eq!(snap.positions.len(), 1);
        assert_eq!(snap.positions[0].comment, "t");
        // price moves against: -10.2 → profit = -10.2/0.01*1*0.1 = -102
        sim.push_tick("XAUUSD", 1990.0, 1990.2, 2);
        let snap = sim.snapshot().await.unwrap();
        assert!(snap.positions.is_empty(), "SL should have closed");
        assert!((snap.balance - (1000.0 - 102.0)).abs() < 1e-6);
        let deals = sim.deals(0, i64::MAX).await.unwrap();
        assert_eq!(deals.len(), 2);
        assert_eq!(deals[1].entry, DealEntry::Out);
        assert_eq!(deals[1].comment, "[sl]");
    }

    #[tokio::test]
    async fn limit_fills_when_crossed_and_modify_respects_stops_level() {
        let sim = SimTransport::new(1000.0);
        let mut spec = SymbolSpec::xauusd();
        spec.stops_level_points = 50; // 0.50
        sim.set_spec(spec);
        sim.push_tick("XAUUSD", 2000.0, 2000.2, 1);
        let pending = BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyLimit,
            volume: 0.2,
            price: 1995.0,
            sl: 0.0,
            tp: 0.0,
            stop_limit: 0.0,
            expiry: 0,
            comment: String::new(),
        };
        let r = sim.send(&pending, "p1").await.unwrap();
        assert!(r.ok);
        assert_eq!(sim.snapshot().await.unwrap().orders[0].comment, "p1");
        sim.push_tick("XAUUSD", 1994.8, 1995.0, 2);
        let snap = sim.snapshot().await.unwrap();
        assert!(snap.orders.is_empty());
        assert_eq!(snap.positions.len(), 1);
        assert_eq!(snap.positions[0].price_open, 1995.0);
        let ticket = snap.positions[0].ticket;
        // SL too close to bid (1994.8 - 0.3 > 1994.8 - 0.5)
        let bad = sim
            .send(
                &BrokerCommand::ModifyPosition {
                    ticket,
                    sl: 1994.5,
                    tp: 0.0,
                },
                "x",
            )
            .await;
        assert!(matches!(
            bad,
            Err(TransportError::Rejected {
                retcode: RETCODE_INVALID_STOPS,
                ..
            })
        ));
        let good = sim
            .send(
                &BrokerCommand::ModifyPosition {
                    ticket,
                    sl: 1994.0,
                    tp: 0.0,
                },
                "y",
            )
            .await
            .unwrap();
        assert!(good.ok);
        assert_eq!(sim.snapshot().await.unwrap().positions[0].sl, 1994.0);
        // partial close leaves half
        let part = sim
            .send(
                &BrokerCommand::ClosePosition {
                    ticket,
                    volume: Some(0.1),
                },
                "z",
            )
            .await
            .unwrap();
        assert!(part.ok);
        assert!((sim.snapshot().await.unwrap().positions[0].volume - 0.1).abs() < 1e-9);
    }

    #[tokio::test]
    async fn ticks_stream_and_history_are_available() {
        let sim = SimTransport::default();
        let mut stream = sim.ticks(&["XAUUSD".to_string()]).await.unwrap();
        sim.push_tick("BTCUSD", 1.0, 2.0, 1);
        sim.push_tick("XAUUSD", 3.0, 4.0, 2);
        let t = stream.next().await.unwrap();
        assert_eq!(t.symbol, "XAUUSD");
        let bars = sim
            .history_latest("XAUUSD", Timeframe::M5, 50, Some(1_700_000_100))
            .await
            .unwrap();
        assert_eq!(bars.len(), 50);
        assert!(bars.windows(2).all(|w| w[1].time - w[0].time == 300));
        assert!(
            bars.iter().all(|b| b.low <= b.open
                && b.open <= b.high
                && b.low <= b.close
                && b.close <= b.high)
        );
        assert_eq!(
            bars.last().unwrap().time,
            bucket(1_700_000_100, Timeframe::M5) - 300
        );
        let again = sim
            .history_latest("XAUUSD", Timeframe::M5, 50, Some(1_700_000_100))
            .await
            .unwrap();
        assert_eq!(bars, again, "history must be deterministic");
    }
}
