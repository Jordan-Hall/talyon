//! Direct MT5 broker transport. No terminal process or web-terminal client is used.
use super::{Capabilities, TickStream, Transport, TransportError};
use crate::{
    candles::Timeframe,
    model::{AccountSnapshot, Bar, BrokerCommand, BrokerResult, Deal},
};
use async_trait::async_trait;

#[cfg(feature = "mt5-native-transport")]
mod dial;
#[cfg(feature = "mt5-native-transport")]
mod mapping;
#[cfg(feature = "mt5-native-transport")]
mod worker;

pub struct Mt5NativeTransport {
    #[cfg(feature = "mt5-native-transport")]
    worker: worker::Worker,
    /// Deal history on its own session: the broker answers a history request
    /// in 44-95 s and holds the session's next request until it has, so a
    /// trade sent behind one waited that long (29 Sep). It logs out when idle.
    #[cfg(feature = "mt5-native-transport")]
    history: worker::Worker,
    #[cfg(feature = "mt5-native-transport")]
    server: String,
    #[cfg(feature = "mt5-native-transport")]
    request: std::sync::atomic::AtomicU32,
    #[cfg(feature = "mt5-native-transport")]
    settled: std::sync::Mutex<std::collections::BTreeMap<String, BrokerResult>>,
    #[cfg(feature = "mt5-native-transport")]
    receipts:
        std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, (i32, BrokerCommand)>>>,
    /// Each order's stages, for Diagnostics (3.14).
    #[cfg(feature = "mt5-native-transport")]
    timings: std::sync::Arc<super::timing::OrderTimings>,
    /// Deposits, credits and charges seen in the history, by ticket.
    #[cfg(feature = "mt5-native-transport")]
    moves:
        std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<i64, crate::model::MoneyMove>>>,
    /// The broker's market depth, read on the history session (never the
    /// session orders go on): see `broker_depth`.
    #[cfg(feature = "mt5-native-transport")]
    depth: std::sync::Arc<std::sync::Mutex<NativeDepth>>,
}

/// Broker depth as the history session reads it.
#[cfg(feature = "mt5-native-transport")]
#[derive(Default)]
struct NativeDepth {
    symbol: String,
    running: bool,
    asked: Option<std::time::Instant>,
    latest: Option<serde_json::Value>,
    counts: crate::broker_depth::DepthCounts,
    stale: bool,
    error: Option<String>,
}

/// Depth stops this long after the last ask; the history session is then
/// renewed, which is the only way to end a depth subscription.
#[cfg(feature = "mt5-native-transport")]
const DEPTH_IDLE: std::time::Duration = std::time::Duration::from_secs(60);

/// What the client says about itself at login when no profile was made for the
/// broker: the client and its build, nothing about the machine or any terminal.
#[cfg(feature = "mt5-native-transport")]
pub fn builtin_environment() -> String {
    broker_wire_session::protocol::metadata::environment_metadata(
        broker_wire_session::protocol::challenge::CLIENT_BUILD.into(),
    )
}

pub(super) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

impl Mt5NativeTransport {
    pub fn new(
        address: String,
        login: u64,
        password: String,
        client_build: u16,
        login_profile_path: String,
        server: String,
    ) -> Self {
        #[cfg(feature = "mt5-native-transport")]
        {
            let worker = worker::Worker::new(
                address.clone(),
                login,
                password.clone(),
                client_build,
                login_profile_path.clone(),
                server.clone(),
                None,
                None,
            );
            // Prices first: chart and deal history log in once the account
            // and prices are up (see `Worker::new`).
            let first = (worker.connected.clone(), worker.refused.clone());
            Self {
                worker,
                history: worker::Worker::new(
                    address,
                    login,
                    password,
                    client_build,
                    login_profile_path,
                    server.clone(),
                    Some(std::time::Duration::from_secs(60)),
                    Some(first),
                ),
                server,
                request: std::sync::atomic::AtomicU32::new(rand::random::<u32>() & 0x3fff_ffff),
                receipts: Default::default(),
                settled: Default::default(),
                timings: Default::default(),
                moves: Default::default(),
                depth: Default::default(),
            }
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            let _ = (
                address,
                login,
                password,
                client_build,
                login_profile_path,
                server,
            );
            Self {}
        }
    }
    /// Authoritative late result for engine reconciliation. No result is
    /// synthesized from absence in the account book or elapsed time.
    pub async fn mutation_receipt(
        &self,
        mutation_id: &str,
    ) -> Result<Option<BrokerResult>, TransportError> {
        #[cfg(feature = "mt5-native-transport")]
        {
            if let Some(result) = self.settled.lock().unwrap().get(mutation_id).cloned() {
                return Ok(Some(result));
            }
            let known = self.receipts.lock().unwrap().get(mutation_id).cloned();
            let Some((id, command)) = known else {
                return Ok(None);
            };
            match self.worker.receipts.lock().unwrap().get(&id).cloned() {
                Some(broker_wire_session::client::TradeOutcome::Confirmed(result)) => {
                    match map_outcome(
                        &command,
                        broker_wire_session::client::TradeOutcome::Confirmed(result),
                    ) {
                        Ok(result) => Ok(Some(result)),
                        Err(TransportError::Rejected { retcode, msg }) => Ok(Some(BrokerResult {
                            ok: false,
                            retcode: Some(retcode),
                            error: msg,
                            ..Default::default()
                        })),
                        Err(_) => Ok(None),
                    }
                }
                _ => Ok(None),
            }
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            let _ = mutation_id;
            Ok(None)
        }
    }
}

/// Money per tick per lot in the account currency. Forex and CFD modes work it
/// out from the contract; the others (futures: 1, 33, 34) carry it in the
/// symbol's profit currency, so both are converted at `rate` (profit currency
/// to account currency). No rate yet means no tick value, never an unconverted one.
#[cfg_attr(not(feature = "mt5-native-transport"), allow(dead_code))]
pub(crate) fn account_tick_value(
    calculation_mode: i32,
    tick_size: f64,
    contract_size: f64,
    broker_tick_value: f64,
    rate: Option<f64>,
) -> f64 {
    let Some(rate) = rate.filter(|r| r.is_finite() && *r > 0.0) else {
        return 0.0;
    };
    let v = match calculation_mode {
        0 | 2 | 3 | 4 | 5 | 32 => tick_size * contract_size * rate,
        _ => broker_tick_value * rate,
    };
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[cfg(not(feature = "mt5-native-transport"))]
fn disabled() -> TransportError {
    TransportError::Unavailable("build with mt5-native-transport to use native MT5".into())
}

#[async_trait]
impl Transport for Mt5NativeTransport {
    fn name(&self) -> &'static str {
        "mt5-native"
    }
    fn capabilities(&self) -> Capabilities {
        let enabled = cfg!(feature = "mt5-native-transport");
        Capabilities {
            ticks: enabled,
            history: enabled,
            deals: enabled,
            orders: enabled,
        }
    }

    async fn receipt(
        &self,
        id: &str,
        _command: &BrokerCommand,
    ) -> Result<Option<BrokerResult>, TransportError> {
        self.mutation_receipt(id).await
    }

    async fn broker_depth(&self, symbol: &str) -> Result<serde_json::Value, TransportError> {
        #[cfg(feature = "mt5-native-transport")]
        {
            let start = {
                let mut d = self.depth.lock().unwrap();
                d.asked = Some(std::time::Instant::now());
                if d.symbol != symbol {
                    d.symbol = symbol.to_string();
                    d.latest = None;
                    d.stale = false;
                    d.counts = Default::default();
                }
                let start = !d.running;
                d.running = true;
                d.error = None;
                start
            };
            if start {
                let shared = self.depth.clone();
                let renew = self.history.renew.clone();
                let mut subscribed = std::collections::BTreeSet::<String>::new();
                let mut book: Option<(String, i32, crate::broker_depth::BrokerDepthBook)> = None;
                let started = self.history.run_background(move |client| {
                    let c = match client {
                        Ok(c) => c,
                        Err(e) => {
                            // The session went: so did its subscription. The next ask starts again.
                            let mut d = shared.lock().unwrap();
                            d.running = false;
                            d.error = Some(e.to_string());
                            return true;
                        }
                    };
                    let (symbol, idle) = {
                        let d = shared.lock().unwrap();
                        (
                            d.symbol.clone(),
                            d.asked.is_none_or(|at| at.elapsed() > DEPTH_IDLE),
                        )
                    };
                    if idle {
                        // Nobody is looking: end the subscription by renewing the session.
                        shared.lock().unwrap().running = false;
                        renew.store(true, std::sync::atomic::Ordering::SeqCst);
                        return true;
                    }
                    if !subscribed.contains(&symbol) {
                        let id = match c.symbol(&symbol) {
                            Ok(s) => s.id,
                            Err(e) => {
                                let mut d = shared.lock().unwrap();
                                d.running = false;
                                d.error = Some(format!("{symbol}: {}", worker::error(e)));
                                return true;
                            }
                        };
                        if let Err(e) = c.subscribe_depth(std::slice::from_ref(&symbol)) {
                            let mut d = shared.lock().unwrap();
                            d.running = false;
                            d.error = Some(worker::error(e).to_string());
                            return true;
                        }
                        subscribed.insert(symbol.clone());
                        book = Some((
                            symbol.clone(),
                            id,
                            crate::broker_depth::BrokerDepthBook::new(1),
                        ));
                    } else if book.as_ref().is_none_or(|(s, _, _)| *s != symbol) {
                        if let Ok(s) = c.symbol(&symbol) {
                            book = Some((
                                symbol.clone(),
                                s.id,
                                crate::broker_depth::BrokerDepthBook::new(1),
                            ));
                        }
                    }
                    // Drained on every pass: the session gives up past 10,000 waiting records.
                    let records = c.take_depth_updates();
                    if let Some((_, id, b)) = book.as_mut() {
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as i64)
                            .unwrap_or(0);
                        let mut last = None;
                        for r in records.iter().filter(|r| r.symbol_id == *id) {
                            let entries: Vec<crate::broker_depth::DepthEntryIn> = r
                                .entries
                                .iter()
                                .map(|e| crate::broker_depth::DepthEntryIn {
                                    entry_type: e.entry_type,
                                    price_integer: e.price_integer,
                                    volume_delta: e.volume_delta,
                                })
                                .collect();
                            if let Some(m) = b.apply(&entries).last() {
                                last = crate::broker_depth::session_json(m, now_ms);
                            }
                        }
                        let mut d = shared.lock().unwrap();
                        if d.symbol == symbol {
                            if last.is_some() {
                                d.latest = last;
                            }
                            d.counts = b.counts;
                            d.stale = b.stale();
                        }
                    }
                    false
                });
                if let Err(e) = started {
                    let mut d = self.depth.lock().unwrap();
                    d.running = false;
                    d.error = Some(e.to_string());
                }
            }
            let d = self.depth.lock().unwrap();
            Ok(
                serde_json::json!({"symbol": d.symbol, "message": d.latest, "counts": d.counts, "stale": d.stale, "error": d.error}),
            )
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            let _ = symbol;
            Err(disabled())
        }
    }

    fn order_timings(&self) -> Vec<super::timing::OrderTiming> {
        #[cfg(feature = "mt5-native-transport")]
        {
            self.timings.recent()
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            Vec::new()
        }
    }

    async fn settled(&self, id: &str, receipt: &BrokerResult) {
        #[cfg(feature = "mt5-native-transport")]
        if let Some((request, _)) = self.receipts.lock().unwrap().get(id) {
            let mut settled = self.settled.lock().unwrap();
            if settled.len() >= 1024 {
                settled.pop_first();
            }
            settled.insert(id.to_string(), receipt.clone());
            self.worker.settled_trades.lock().unwrap().insert(*request);
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            let _ = (id, receipt);
        }
    }

    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
        #[cfg(feature = "mt5-native-transport")]
        {
            let server = self.server.clone();
            self.worker
                .call(move |c| mapping::snapshot(c, server))
                .await
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            Err(disabled())
        }
    }

    async fn history(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        #[cfg(feature = "mt5-native-transport")]
        {
            let symbol = symbol.to_string();
            let mut query = None;
            self.history
                .call_pending(true, move |c| {
                    let offset = mapping::offset(c)?;
                    let query = query.get_or_insert_with(|| {
                        broker_wire_session::client::BarRequest::new(
                            symbol.clone(),
                            (from + offset).div_euclid(tf.seconds()) * tf.seconds(),
                            to + offset,
                        )
                    });
                    query
                        .advance(c)
                        .map_err(worker::error)?
                        .map(|rows| mapping::history(rows, offset, tf, from, to))
                        .transpose()
                })
                .await
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            let _ = (symbol, tf, from, to);
            Err(disabled())
        }
    }

    async fn history_latest(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        if count == 0 {
            return Ok(Vec::new());
        }
        if count > 100_000 {
            return Err(TransportError::Other(
                "native history count exceeds 100000".into(),
            ));
        }
        let to = before.unwrap_or_else(now);
        let mut span = (count as i64 * tf.seconds() * 2).max(7 * 86400);
        // Older bars are asked for on their own and put in front: what has
        // already arrived is never downloaded again.
        let mut bars: Vec<Bar> = Vec::new();
        let mut end = to;
        for _ in 0..8 {
            let start = (to - span).max(0);
            let mut older = self.history(symbol, tf, start, end).await?;
            older.retain(|b| bars.first().is_none_or(|first| b.time < first.time));
            older.append(&mut bars);
            bars = older;
            if bars.len() >= count || start == 0 {
                break;
            }
            end = bars.first().map_or(start, |b| b.time);
            span = span.saturating_mul(2);
        }
        if bars.is_empty() && to - span > 0 {
            return Err(TransportError::Unavailable(
                "insufficient native history within requested lookback".into(),
            ));
        }
        // A market the broker only lately listed has fewer bars than asked
        // for: those are its history.
        let keep = bars.len().saturating_sub(count);
        bars.drain(..keep);
        Ok(bars)
    }

    async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError> {
        #[cfg(feature = "mt5-native-transport")]
        {
            let mut query = None;
            let moves = self.moves.clone();
            self.history
                .call_pending(true, move |c| {
                    let offset = mapping::offset(c)?;
                    let query = query.get_or_insert_with(|| {
                        broker_wire_session::client::DealRequest::new(from + offset, to + offset)
                    });
                    query
                        .advance(c)
                        .map_err(worker::error)?
                        .map(|rows| {
                            moves.lock().unwrap().extend(
                                mapping::money(&rows, offset)
                                    .into_iter()
                                    .map(|m| (m.ticket, m)),
                            );
                            mapping::deals(rows, offset)
                        })
                        .transpose()
                })
                .await
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            let _ = (from, to);
            Err(disabled())
        }
    }

    fn money_moves(&self, from: i64) -> Option<Vec<crate::model::MoneyMove>> {
        #[cfg(feature = "mt5-native-transport")]
        {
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
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            let _ = from;
            None
        }
    }

    async fn ticks(&self, symbols: &[String]) -> Result<TickStream, TransportError> {
        #[cfg(feature = "mt5-native-transport")]
        {
            use futures::StreamExt;
            let receiver = self.worker.quotes.subscribe();
            self.resubscribe(symbols).await?;
            let wanted: std::collections::BTreeSet<_> = symbols.iter().cloned().collect();
            Ok(tokio_stream::wrappers::BroadcastStream::new(receiver)
                .filter_map(move |q| {
                    let q = q.ok().filter(|q| wanted.contains(&q.symbol));
                    async move { q }
                })
                .boxed())
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            let _ = symbols;
            Err(disabled())
        }
    }

    async fn resubscribe(&self, symbols: &[String]) -> Result<(), TransportError> {
        #[cfg(feature = "mt5-native-transport")]
        {
            // The worker subscribes everything wanted whenever it (re)connects,
            // so asking again on a live session only matters for new names.
            // The engine re-asks every second for a symbol whose market is
            // closed; each request also postponed the session keepalive, and
            // the broker dropped the session every minute (26 Sep, weekend).
            // Also skip symbols already confirmed unsupported on this broker
            // session so a single missing market (e.g. USOIL) never breaks the
            // tick stream for valid symbols.
            let names = {
                let desired = self.worker.subscriptions.lock().unwrap();
                let unsupported = self.worker.unsupported.lock().unwrap();
                not_yet_subscribed(&desired, symbols)
                    .into_iter()
                    .filter(|s| !unsupported.contains(s))
                    .collect::<Vec<_>>()
            };
            if names.is_empty() {
                return Ok(());
            }
            let desired = self.worker.subscriptions.clone();
            let unsupported = self.worker.unsupported.clone();
            self.worker
                .call(move |c| {
                    let (known, unknown) = filter_known_symbols(
                        &names,
                        c.state.symbols.iter().map(|s| s.name.as_str()),
                    );
                    if !unknown.is_empty() {
                        tracing::info!(
                            target: "talyon_core::native",
                            "skipping symbols not listed by broker: {unknown:?}"
                        );
                        unsupported.lock().unwrap().extend(unknown);
                    }
                    subscribe_resilient(c, &known, &desired, &unsupported)?;
                    Ok(())
                })
                .await
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            let _ = symbols;
            Err(disabled())
        }
    }

    async fn reconnect(&self) {
        #[cfg(feature = "mt5-native-transport")]
        self.worker
            .renew
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    async fn send(
        &self,
        cmd: &BrokerCommand,
        mutation_id: &str,
    ) -> Result<BrokerResult, TransportError> {
        #[cfg(feature = "mt5-native-transport")]
        {
            let id = (self
                .request
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                & 0x7fff_ffff)
                .max(1) as i32;
            let command = cmd.clone();
            let mutation_id = mutation_id.to_string();
            let queued = std::time::Instant::now();
            let wall_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let timing = std::sync::Arc::new(std::sync::Mutex::new(
                super::timing::OrderTiming::new(&mutation_id, &command, wall_ms),
            ));
            let stage = timing.clone();
            let since = move || Some(queued.elapsed().as_millis() as u64);
            let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let ran_seen = ran.clone();
            let receipts = self.receipts.clone();
            let in_flight = self.worker.in_flight.clone();
            let mut started = false;
            let mut placed_market: Option<(u64, std::time::Instant)> = None;
            let mut probe_started = None;
            let result = self
                .worker
                .call_pending(false, move |c| {
                    {
                        let mut t = stage.lock().unwrap();
                        if t.start_ms.is_none() {
                            t.start_ms = since();
                        }
                    }
                    if !started {
                        if receipts.lock().unwrap().contains_key(&mutation_id) {
                            // An existing mutation is reconciled by receipt; it
                            // is never transmitted a second time on this worker.
                            ran_seen.store(true, std::sync::atomic::Ordering::SeqCst);
                            return Err(TransportError::Other(
                                "native mutation already submitted; reconcile its existing receipt"
                                    .into(),
                            ));
                        }
                        if queued.elapsed() > ORDER_START_WITHIN {
                            return Err(TransportError::Rejected {
                                retcode: -1,
                                msg: "not sent: the broker link was busy; try again".into(),
                            });
                        }
                        if c.quiet_for() > LINK_QUIET {
                            if let Some(at) = probe_started {
                                if std::time::Instant::now().duration_since(at) >= PROBE_WAIT {
                                    return Err(TransportError::Rejected {
                                        retcode: -1,
                                        msg: "not sent: no answer from the broker; try again"
                                            .into(),
                                    });
                                }
                            } else {
                                c.begin_request(10, &[]).map_err(not_sent)?;
                                probe_started = Some(std::time::Instant::now());
                            }
                            return Ok(None);
                        }
                        if let Some(at) = probe_started {
                            let mut t = stage.lock().unwrap();
                            if t.probe_ms.is_none() {
                                t.probe_ms = Some(at.elapsed().as_millis() as u64);
                            }
                        }
                        let record =
                            mapping::trade_record(c, &command, id, &mutation_id).map_err(|e| {
                                TransportError::Rejected {
                                    retcode: -1,
                                    msg: format!("not sent: {e}"),
                                }
                            })?;
                        // Admission and registration under one lock: nothing
                        // can slip in between the check and the send.
                        let mut flying = in_flight.lock().unwrap();
                        if let Some(earlier) = held_back_by(&flying, &mutation_id, &command) {
                            return Err(TransportError::Rejected {
                                retcode: -1,
                                msg: format!(
                                    "not sent: {earlier} is still awaiting its broker result and this could conflict with it"
                                ),
                            });
                        }
                        c.begin_trade(&record).map_err(|error| {
                            if error.to_string().contains("too many native trades") {
                                // The session is fine; eight results are outstanding.
                                TransportError::Rejected { retcode: -1, msg: format!("not sent: {error}; try again shortly") }
                            } else {
                                not_sent(error)
                            }
                        })?;
                        flying.insert(id, (mutation_id.clone(), command.clone()));
                        drop(flying);
                        stage.lock().unwrap().sent_ms = since();
                        ran_seen.store(true, std::sync::atomic::Ordering::SeqCst);
                        let mut known = receipts.lock().unwrap();
                        if known.len() >= 1024 {
                            known.pop_first();
                        }
                        known.insert(mutation_id.clone(), (id, command.clone()));
                        started = true;
                    }
                    if let Some((ticket, at)) = placed_market {
                        if let Some((pos_ticket, open_price)) = find_filled_position(&c.state.positions, ticket, &command) {
                            let mut t = stage.lock().unwrap();
                            t.result_ms = since();
                            drop(t);
                            return Ok(Some(BrokerResult {
                                ok: true,
                                retcode: Some(10009),
                                order: (ticket != 0).then_some(ticket as i64),
                                deal: None,
                                position: Some(pos_ticket as i64),
                                price: (open_price > 0.0).then_some(open_price),
                                error: String::new(),
                            }));
                        }
                        if at.elapsed() >= MARKET_FILL_GRACE {
                            return Err(TransportError::Other(format!(
                                "native trade outcome uncertain: market order {ticket} accepted (10008) but not filled yet"
                            )));
                        }
                        return Ok(None);
                    }
                    if let Some(outcome) = c.finish_trade(id) {
                        // Brokers like Vantage frequently acknowledge a market order with 10008
                        // ("placed", deal=0) a few hundred milliseconds before the fill position
                        // arrives on the book. Wait briefly for the position before declaring it
                        // uncertain so live entries don't log false refusals or trip uncertainty locks.
                        if let broker_wire_session::client::TradeOutcome::Confirmed(ref r) = outcome {
                            if market_without_fill(&command, r.status, r.deal) {
                                let mut t = stage.lock().unwrap();
                                if t.first_ack_ms.is_none() {
                                    t.first_ack_ms = since();
                                }
                                drop(t);
                                if let Some((pos_ticket, open_price)) = find_filled_position(&c.state.positions, r.ticket, &command) {
                                    let mut t = stage.lock().unwrap();
                                    t.result_ms = since();
                                    drop(t);
                                    return Ok(Some(BrokerResult {
                                        ok: true,
                                        retcode: Some(10009),
                                        order: (r.ticket != 0).then_some(r.ticket as i64),
                                        deal: None,
                                        position: Some(pos_ticket as i64),
                                        price: (open_price > 0.0).then_some(open_price),
                                        error: String::new(),
                                    }));
                                }
                                placed_market = Some((r.ticket, std::time::Instant::now()));
                                return Ok(None);
                            }
                        }
                        let mut t = stage.lock().unwrap();
                        t.result_ms = since();
                        if t.first_ack_ms.is_none() {
                            t.first_ack_ms = t.result_ms;
                        }
                        drop(t);
                        return map_outcome(&command, outcome).map(Some);
                    }
                    // The broker's provisional receipt (it carries the order
                    // ticket) is its first answer; the final result follows.
                    {
                        let mut t = stage.lock().unwrap();
                        if t.first_ack_ms.is_none()
                            && c.unresolved_trades().iter().any(|p| p.request_id() == id && p.ticket() != 0)
                        {
                            t.first_ack_ms = since();
                        }
                    }
                    // The session keeps waiting for the result (up to its own
                    // 90 s deadline and beyond); the engine should not, as it
                    // holds every other command back while it waits. Handed
                    // back as uncertain, the engine reconciles this one at once
                    // and then every 2 s until the broker's answer settles it.
                    if queued.elapsed() >= CALLER_WAIT {
                        return Err(TransportError::Other(format!(
                            "native trade outcome uncertain: no final broker result after {} s; still awaiting it",
                            CALLER_WAIT.as_secs()
                        )));
                    }
                    Ok(None)
                })
                .await;
            let mut t = timing.lock().unwrap().clone();
            if t.result_ms.is_none() {
                t.result_ms = Some(queued.elapsed().as_millis() as u64);
            }
            (t.outcome, t.retcode) = match &result {
                Ok(r) => ("confirmed".into(), r.retcode),
                Err(TransportError::Rejected { retcode, msg }) if msg.starts_with("not sent") => {
                    ("not_sent".into(), Some(*retcode))
                }
                Err(TransportError::Rejected { retcode, .. }) => {
                    ("rejected".into(), Some(*retcode))
                }
                Err(_) if !ran.load(std::sync::atomic::Ordering::SeqCst) => {
                    ("not_sent".into(), None)
                }
                Err(e) if e.to_string().contains("uncertain") => ("uncertain".into(), None),
                Err(_) => ("failed".into(), None),
            };
            tracing::info!(target: "talyon_core::transport", "native order timing {}: {}", t.mutation_id, t.line());
            self.timings.push(t);
            // The job never ran: no session to send it on, so nothing went out.
            match result {
                Err(e) if !ran.load(std::sync::atomic::Ordering::SeqCst) => {
                    Err(TransportError::Rejected {
                        retcode: -1,
                        msg: format!("not sent: {e}; reconnecting, try again"),
                    })
                }
                other => other,
            }
        }
        #[cfg(not(feature = "mt5-native-transport"))]
        {
            let _ = (cmd, mutation_id);
            Err(disabled())
        }
    }
}

/// How long an order may wait for the broker session before it is refused
/// rather than sent: well inside the engine's send timeout.
/// Prices stream several times a second on an open market: this long without
/// a word and the link is checked before an order goes out.
#[cfg(feature = "mt5-native-transport")]
const LINK_QUIET: std::time::Duration = std::time::Duration::from_secs(3);
#[cfg(feature = "mt5-native-transport")]
const PROBE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// `probe` and `trade` fail with an error only before the order is written;
/// once it is on the wire every failure comes back as `TradeOutcome::Uncertain`.
#[cfg(feature = "mt5-native-transport")]
fn not_sent(error: broker_wire_session::protocol::ProtocolError) -> TransportError {
    TransportError::Rejected {
        retcode: -1,
        msg: format!(
            "not sent: {}; reconnecting, try again",
            worker::error(error)
        ),
    }
}

#[cfg(feature = "mt5-native-transport")]
const ORDER_START_WITHIN: std::time::Duration = std::time::Duration::from_secs(2);

/// How long `send` waits for the broker's final result before handing the
/// trade back as uncertain: inside the engine's 35 s send timeout, so the
/// engine hears why rather than a bare timeout. The session itself tracks the
/// result for longer (`broker_wire_session::client::TRADE_RESULT_DEADLINE`, 90 s) and
/// records one that arrives later still.
#[cfg(feature = "mt5-native-transport")]
const CALLER_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// How long to watch the live position book after a broker acknowledges a market
/// order with `10008` ("placed", `deal == 0`) before reporting it as uncertain.
#[cfg(feature = "mt5-native-transport")]
const MARKET_FILL_GRACE: std::time::Duration = std::time::Duration::from_secs(4);

/// Locate the filled live position corresponding to an accepted (`10008`) market
/// order by matching either the order ticket or the unique `#tag` comment on the
/// same symbol.
#[cfg(feature = "mt5-native-transport")]
fn find_filled_position(
    positions: &[broker_wire_session::protocol::records::Deal],
    order_ticket: u64,
    command: &BrokerCommand,
) -> Option<(u64, f64)> {
    let BrokerCommand::Market {
        symbol, comment, ..
    } = command
    else {
        return None;
    };
    if order_ticket != 0 {
        if let Some(p) = positions
            .iter()
            .find(|p| p.ticket == order_ticket || p.order == order_ticket)
        {
            return Some((p.ticket, p.price_open));
        }
    }
    let tag = comment
        .rsplit_once('#')
        .map(|(_, h)| h)
        .filter(|h| h.len() >= 6);
    if let Some(tag) = tag {
        let needle = format!("#{tag}");
        if let Some(p) = positions
            .iter()
            .find(|p| p.symbol.eq_ignore_ascii_case(symbol) && p.comment.contains(&needle))
        {
            return Some((p.ticket, p.price_open));
        }
    }
    None
}

/// The mutation still awaiting its broker result that a new command must wait
/// for, if any. Several trades may be in flight on one session; only one that
/// acts on the same ticket, or an entry that could duplicate an entry in
/// doubt, is held back. The worker thread writes one request at a time, so
/// sends never interleave on the socket whatever this admits.
#[cfg(feature = "mt5-native-transport")]
fn held_back_by<'a>(
    in_flight: &'a std::collections::BTreeMap<i32, (String, BrokerCommand)>,
    mutation_id: &str,
    command: &BrokerCommand,
) -> Option<&'a str> {
    in_flight
        .values()
        .find(|(other, doubtful)| {
            other != mutation_id && command.waits_for(mutation_id, doubtful, other)
        })
        .map(|(other, _)| other.as_str())
}

#[cfg(feature = "mt5-native-transport")]
fn not_yet_subscribed(
    desired: &std::collections::BTreeSet<String>,
    symbols: &[String],
) -> Vec<String> {
    let mut out: Vec<String> = symbols
        .iter()
        .filter(|s| !desired.contains(*s))
        .cloned()
        .collect();
    out.dedup();
    out
}

/// Partition `requested` symbols into `(known, unknown)` against the broker's
/// live symbol catalog, preserving order and deduplicating. Ensures one
/// unsupported market (e.g. `USOIL` on a broker that does not list it) never
/// breaks tick streaming or reconnect for valid symbols.
#[cfg(feature = "mt5-native-transport")]
pub(crate) fn filter_known_symbols<'a>(
    requested: &[String],
    broker_symbols: impl IntoIterator<Item = &'a str>,
) -> (Vec<String>, Vec<String>) {
    let available: std::collections::HashSet<&'a str> = broker_symbols.into_iter().collect();
    // No catalogue (not sent yet, or sent as "unchanged") is not "the broker
    // lists nothing": subscribe as before, so XAUUSD never goes quiet for a
    // whole session on an empty list.
    if available.is_empty() {
        let mut seen = std::collections::HashSet::new();
        return (
            requested
                .iter()
                .filter(|s| seen.insert(s.as_str()))
                .cloned()
                .collect(),
            Vec::new(),
        );
    }
    let mut known = Vec::new();
    let mut unknown = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for s in requested {
        if !seen.insert(s.as_str()) {
            continue;
        }
        if available.contains(s.as_str()) {
            known.push(s.clone());
        } else {
            unknown.push(s.clone());
        }
    }
    (known, unknown)
}

#[cfg(feature = "mt5-native-transport")]
pub(crate) fn is_unknown_symbol_error(detail: &str) -> bool {
    detail.to_ascii_lowercase().contains("unknown symbol")
}

/// Subscribe to `known` symbols on the broker session. If a batch subscribe
/// still hits `unknown symbol` (e.g. when `c.state.symbols` was empty on an
/// incremental sync), fall back to subscribing one symbol at a time so valid
/// symbols always stream and unsupported ones are recorded in `unsupported`.
#[cfg(feature = "mt5-native-transport")]
pub(crate) fn subscribe_resilient(
    c: &mut broker_wire_session::client::Client,
    known: &[String],
    desired: &std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    unsupported: &std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
) -> Result<(), TransportError> {
    if known.is_empty() {
        return Ok(());
    }
    match c.subscribe(known) {
        Ok(()) => {
            desired.lock().unwrap().extend(known.iter().cloned());
            Ok(())
        }
        Err(e) if is_unknown_symbol_error(&e.to_string()) => {
            for sym in known {
                match c.subscribe(std::slice::from_ref(sym)) {
                    Ok(()) => {
                        desired.lock().unwrap().insert(sym.clone());
                    }
                    Err(single) if is_unknown_symbol_error(&single.to_string()) => {
                        tracing::info!(
                            target: "talyon_core::native",
                            "skipping unsupported broker symbol on subscribe: {sym}"
                        );
                        unsupported.lock().unwrap().insert(sym.clone());
                    }
                    Err(other) => return Err(worker::error(other)),
                }
            }
            Ok(())
        }
        Err(other) => Err(worker::error(other)),
    }
}

#[cfg(all(test, feature = "mt5-native-transport"))]
mod tests {
    use crate::model::{BrokerCommand, OrderKind, Side};

    fn limit(symbol: &str) -> BrokerCommand {
        BrokerCommand::Pending {
            symbol: symbol.into(),
            kind: OrderKind::BuyLimit,
            volume: 0.01,
            price: 1.0,
            sl: 0.5,
            tp: 2.0,
            stop_limit: 0.0,
            expiry: 0,
            comment: String::new(),
        }
    }

    fn market(symbol: &str) -> BrokerCommand {
        BrokerCommand::Market {
            symbol: symbol.into(),
            side: Side::Buy,
            volume: 0.01,
            sl: 0.5,
            tp: 2.0,
            comment: String::new(),
        }
    }

    /// The 30 Sep incident: a signal's first leg (a limit order) awaited its
    /// result, and cancelling another pending order was refused with it.
    #[test]
    fn while_an_entry_is_in_doubt_only_what_could_conflict_with_it_waits() {
        let in_flight: std::collections::BTreeMap<i32, (String, BrokerCommand)> = [
            (7, ("bkt-1759200000000-3-leg0".to_string(), limit("XAUUSD"))),
            (
                8,
                (
                    "mobile-close-55".to_string(),
                    BrokerCommand::ClosePosition {
                        ticket: 55,
                        volume: None,
                    },
                ),
            ),
        ]
        .into();
        let held = |id: &str, command: BrokerCommand| {
            super::held_back_by(&in_flight, id, &command).map(str::to_string)
        };
        // Goes out: other tickets, other signals, hand-placed trades beside a signal.
        assert_eq!(
            held(
                "mobile-cancel-900",
                BrokerCommand::CancelOrder { ticket: 900 }
            ),
            None
        );
        assert_eq!(
            held(
                "auto:be:901",
                BrokerCommand::ModifyPosition {
                    ticket: 901,
                    sl: 1.0,
                    tp: 2.0
                }
            ),
            None
        );
        assert_eq!(held("bkt-1759200000999-4-leg0", limit("XAUUSD")), None);
        assert_eq!(held("mobile-buy-1", market("XAUUSD")), None);
        // Waits: the same signal's next leg, or anything else on ticket 55.
        assert_eq!(
            held("bkt-1759200000000-3-leg1", limit("XAUUSD")).as_deref(),
            Some("bkt-1759200000000-3-leg0")
        );
        assert_eq!(
            held(
                "auto:trail:55",
                BrokerCommand::ModifyPosition {
                    ticket: 55,
                    sl: 1.0,
                    tp: 2.0
                }
            )
            .as_deref(),
            Some("mobile-close-55")
        );
    }

    #[test]
    fn hand_placed_entries_wait_only_for_one_in_doubt_on_the_same_symbol() {
        let in_flight: std::collections::BTreeMap<i32, (String, BrokerCommand)> =
            [(7, ("mobile-buy-1".to_string(), market("BTCUSD")))].into();
        assert!(super::held_back_by(&in_flight, "mobile-buy-2", &market("BTCUSD")).is_some());
        assert!(super::held_back_by(&in_flight, "mobile-buy-3", &market("XAUUSD")).is_none());
        assert!(super::held_back_by(&in_flight, "bkt-1-leg0", &market("BTCUSD")).is_none());
    }

    #[test]
    fn a_quiet_symbol_already_subscribed_is_not_asked_for_again() {
        let desired: std::collections::BTreeSet<String> =
            ["XAUUSD".to_string(), "GBPUSD".to_string()].into();
        assert!(
            super::not_yet_subscribed(&desired, &["XAUUSD".into(), "GBPUSD".into()]).is_empty()
        );
        assert_eq!(
            super::not_yet_subscribed(&desired, &["XAUUSD".into(), "BTCUSD".into()]),
            vec!["BTCUSD".to_string()]
        );
    }

    #[test]
    fn unknown_symbols_are_filtered_out_without_breaking_valid_subscriptions() {
        let requested = vec![
            "XAUUSD".to_string(),
            "USOIL".to_string(),
            "BTCUSD".to_string(),
            "USOIL".to_string(),
        ];
        let broker = ["XAUUSD", "BTCUSD", "EURUSD"];
        let (known, unknown) = super::filter_known_symbols(&requested, broker);
        assert_eq!(known, vec!["XAUUSD".to_string(), "BTCUSD".to_string()]);
        assert_eq!(unknown, vec!["USOIL".to_string()]);
    }

    #[test]
    fn an_empty_broker_catalogue_marks_nothing_unsupported() {
        let requested = vec![
            "XAUUSD".to_string(),
            "XAUUSD".to_string(),
            "BTCUSD".to_string(),
        ];
        let (known, unknown) = super::filter_known_symbols(&requested, std::iter::empty::<&str>());
        assert_eq!(known, vec!["XAUUSD".to_string(), "BTCUSD".to_string()]);
        assert!(unknown.is_empty());
        assert!(super::is_unknown_symbol_error("unknown symbol USOIL"));
        assert!(super::is_unknown_symbol_error(
            "ProtocolError: Unknown Symbol XTIUSD"
        ));
        assert!(!super::is_unknown_symbol_error(
            "connection to the broker dropped"
        ));
    }
}

#[cfg(feature = "mt5-native-transport")]
fn map_outcome(
    command: &BrokerCommand,
    outcome: broker_wire_session::client::TradeOutcome,
) -> Result<BrokerResult, TransportError> {
    use broker_wire_session::client::TradeOutcome;
    match outcome {
        TradeOutcome::Uncertain(detail) => Err(TransportError::Other(format!(
            "native trade outcome uncertain: {detail}"
        ))),
        TradeOutcome::Confirmed(r) if r.status == 10010 => Err(TransportError::Other(format!(
            "partial execution; reconcile order {}, deal {}",
            r.ticket, r.deal
        ))),
        TradeOutcome::Confirmed(r) if matches!(r.status,10004 | 10006 | 10007 | 10013..=10022 | 10024 | 10026 | 10027 | 10029 | 10030 | 10032..=10036 | 10038..=10046) => {
            Err(TransportError::Rejected {
                retcode: r.status,
                msg: r.comment,
            })
        }
        TradeOutcome::Confirmed(r) if !r.is_success() => Err(TransportError::Other(format!(
            "unsettled native broker result {}: {}",
            r.status, r.comment
        ))),
        // 10008 "order placed" on a MARKET order is the order accepted, not
        // filled: no deal yet, so no position. Calling that done told the
        // owner a trade was on when it was not. It stays in doubt until the
        // account book shows the position (reconciliation by comment tag).
        // A pending order's 10008 is its success: it rests at the broker.
        TradeOutcome::Confirmed(r) if market_without_fill(command, r.status, r.deal) => {
            Err(TransportError::Other(format!(
                "native trade outcome uncertain: market order {} accepted (10008) but not filled yet",
                r.ticket
            )))
        }
        TradeOutcome::Confirmed(r) => {
            let prior_position = match command {
                BrokerCommand::ClosePosition { ticket, .. }
                | BrokerCommand::ModifyPosition { ticket, .. } => Some(*ticket),
                _ => None,
            };
            Ok(BrokerResult {
                ok: true,
                retcode: Some(r.status),
                order: (r.ticket != 0).then_some(r.ticket as i64),
                deal: (r.deal != 0).then_some(r.deal as i64),
                position: prior_position,
                price: (r.price > 0.0).then_some(r.price),
                error: String::new(),
            })
        }
    }
}

/// A market order the broker accepted (10008, "placed") with no deal: it is
/// not filled, so there is no position to report yet.
#[cfg_attr(not(feature = "mt5-native-transport"), allow(dead_code))]
fn market_without_fill(command: &BrokerCommand, status: i32, deal: u64) -> bool {
    matches!(command, BrokerCommand::Market { .. }) && status == 10008 && deal == 0
}

#[cfg(test)]
mod fill_tests {
    use super::market_without_fill;
    use crate::model::{BrokerCommand, OrderKind, Side};

    #[test]
    fn a_market_order_placed_but_not_filled_is_not_success() {
        let market = BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.01,
            sl: 1.0,
            tp: 3.0,
            comment: String::new(),
        };
        assert!(market_without_fill(&market, 10008, 0));
        assert!(
            !market_without_fill(&market, 10008, 55),
            "a deal means it filled"
        );
        assert!(!market_without_fill(&market, 10009, 0), "10009 is done");
        let limit = BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyLimit,
            volume: 0.01,
            price: 2.0,
            sl: 1.0,
            tp: 3.0,
            stop_limit: 0.0,
            expiry: 0,
            comment: String::new(),
        };
        assert!(
            !market_without_fill(&limit, 10008, 0),
            "a resting pending order is placed"
        );
    }
}

#[cfg(test)]
mod tick_value_tests {
    use super::account_tick_value;

    #[test]
    fn every_calculation_mode_converts_the_tick_value_to_the_account_currency() {
        // A GBP account: one USD is 0.8 GBP.
        // Forex/CFD modes work it out from the contract: gold, 0.01 x 100 oz = 1 USD = 0.8 GBP.
        assert!((account_tick_value(4, 0.01, 100.0, 0.0, Some(0.8)) - 0.8).abs() < 1e-12);
        // Futures modes (1, 33, 34) carry it in the profit currency: 12.5 USD = 10 GBP,
        // the same rate position_profit applies to these modes.
        for mode in [1, 33, 34] {
            assert!(
                (account_tick_value(mode, 0.25, 1.0, 12.5, Some(0.8)) - 10.0).abs() < 1e-12,
                "mode {mode}"
            );
        }
        // A USD account needs no conversion.
        assert_eq!(account_tick_value(1, 0.25, 1.0, 12.5, Some(1.0)), 12.5);
        // No rate yet (the conversion pair has not quoted): no tick value, never a USD one.
        assert_eq!(account_tick_value(1, 0.25, 1.0, 12.5, None), 0.0);
        assert_eq!(account_tick_value(4, 0.01, 100.0, 0.0, None), 0.0);
    }
}
