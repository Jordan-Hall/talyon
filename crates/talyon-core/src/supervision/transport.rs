//! A single supervised transport boundary shared by phone and daemon hosts.
use super::{Error, Estimate, Journal, Policy, Prepared};
use crate::candles::Timeframe;
use crate::engine::{Engine, now_ms};
use crate::ledger::Ledger;
use crate::model::{AccountSnapshot, Bar, BrokerCommand, BrokerResult, Deal, Side};
use crate::settings::Settings;
use crate::signals::store::Store;
use crate::transport::{Capabilities, TickStream, Transport, TransportError};
use async_trait::async_trait;
use std::sync::{Arc, OnceLock, Weak};

pub struct SupervisedTransport {
    inner: Arc<dyn Transport>,
    pub journal: Arc<Journal>,
    ledger: Arc<Ledger>,
    initial_settings: Settings,
    engine: OnceLock<Weak<Engine>>,
    pub control: tokio::sync::Mutex<()>,
}

pub(crate) fn complete(snapshot: &AccountSnapshot) -> bool {
    !snapshot.server.trim().is_empty() && !snapshot.currency.trim().is_empty() && snapshot.login > 0
}
pub fn account_key(snapshot: &AccountSnapshot) -> String {
    serde_json::json!([snapshot.server, snapshot.login, snapshot.currency]).to_string()
}
fn refusal(message: impl ToString) -> TransportError {
    TransportError::Rejected {
        retcode: -1,
        msg: format!("supervision:{}", message.to_string()),
    }
}
fn after_send_error(error: Error) -> TransportError {
    TransportError::Unavailable(format!(
        "supervision receipt persistence failed after dispatch: {error}"
    ))
}

pub fn estimate(
    command: &BrokerCommand,
    snapshot: &AccountSnapshot,
    policy: &Policy,
) -> super::Result<Estimate> {
    estimate_entry(command, snapshot, policy, false)
}

/// `allow_unprotected` only for an entry the engine cleared to go without a stop.
fn estimate_entry(
    command: &BrokerCommand,
    snapshot: &AccountSnapshot,
    policy: &Policy,
    allow_unprotected: bool,
) -> super::Result<Estimate> {
    policy.validate()?;
    let risk_cash = crate::execution::entry_risk_policy(command, snapshot, allow_unprotected)
        .map_err(Error::Invalid)?
        .ok_or_else(|| Error::Invalid("entry command required".into()))?;
    let symbol = command
        .symbol()
        .ok_or_else(|| Error::Invalid("symbol missing".into()))?;
    let spec = snapshot
        .specs
        .get(symbol)
        .ok_or_else(|| Error::Invalid("broker spec missing".into()))?;
    let quote = snapshot
        .quotes
        .get(symbol)
        .ok_or_else(|| Error::Invalid("quote missing".into()))?;
    if !quote.bid.is_finite() || !quote.ask.is_finite() || quote.bid <= 0.0 || quote.ask < quote.bid
    {
        return Err(Error::Invalid("invalid bid/ask".into()));
    }
    let (volume, entry, target) = match command {
        BrokerCommand::Market {
            side, volume, tp, ..
        } => (
            *volume,
            if *side == Side::Buy {
                quote.ask
            } else {
                quote.bid
            },
            *tp,
        ),
        BrokerCommand::Pending {
            kind,
            volume,
            price,
            stop_limit,
            tp,
            ..
        } => {
            let entry = if kind.needs_stop_limit() {
                if kind.side() == Side::Buy {
                    price.max(*stop_limit)
                } else {
                    price.min(*stop_limit)
                }
            } else {
                *price
            };
            (*volume, entry, *tp)
        }
        _ => return Err(Error::Invalid("entry command required".into())),
    };
    let spread_ticks = (quote.ask - quote.bid) / spec.tick_size;
    let model = policy.cost_model(symbol);
    let extra = volume
        * (model.commission_round_trip_per_lot
            + 2.0 * model.slippage_ticks_per_side * spec.tick_value);
    let estimated_cost_cash = volume * spread_ticks * spec.tick_value + extra;
    // Entry is already executable bid/ask, so do not subtract spread twice.
    let net_target_cash = (target > 0.0)
        .then(|| (target - entry).abs() / spec.tick_size * spec.tick_value * volume - extra);
    if !estimated_cost_cash.is_finite()
        || !spread_ticks.is_finite()
        || net_target_cash.is_some_and(|v| !v.is_finite())
    {
        return Err(Error::Invalid("nonfinite execution cost".into()));
    }
    Ok(Estimate {
        estimated_cost_cash,
        risk_cash,
        spread_ticks,
        net_target_cash,
        costs_calibrated: model.calibrated,
    })
}

impl SupervisedTransport {
    pub fn new(
        inner: Arc<dyn Transport>,
        ledger: Arc<Ledger>,
        journal: Arc<Journal>,
        settings: Settings,
    ) -> Self {
        Self {
            inner,
            ledger,
            journal,
            initial_settings: settings,
            engine: OnceLock::new(),
            control: tokio::sync::Mutex::new(()),
        }
    }
    pub fn attach_engine(&self, engine: &Arc<Engine>) -> super::Result<()> {
        self.engine
            .set(Arc::downgrade(engine))
            .map_err(|_| Error::Invalid("engine already attached".into()))
    }
    fn check_engine_account(
        &self,
        current: &AccountSnapshot,
    ) -> std::result::Result<(), TransportError> {
        if !complete(current) {
            return Err(refusal("account_not_fully_observed"));
        }
        if let Some(reference) = self.engine.get() {
            let engine = reference
                .upgrade()
                .ok_or_else(|| refusal("engine_stopped"))?;
            if !engine.armed() {
                return Err(refusal("not_armed"));
            }
            let expected = engine
                .snapshot()
                .ok_or_else(|| refusal("account_not_observed"))?;
            // A half-observed account (blank server or currency, login 0) is a
            // bridge reconnect, not an account change: refuse the send, but do
            // not disarm on it. A genuine change disarms with a reason that
            // keeps the stored arm intent, so the owner's "armed" survives a
            // restart while the account check still gates re-arming.
            if !complete(&expected) {
                return Err(refusal("account_not_fully_observed"));
            }
            if account_key(&expected) != account_key(current) {
                engine.disarm("account_changed");
                return Err(refusal("broker_account_changed_explicit_rearm_required"));
            }
        }
        Ok(())
    }
    fn settings(&self) -> std::result::Result<Settings, TransportError> {
        match self.ledger.kv_get("settings").map_err(refusal)? {
            Some(raw) => serde_json::from_str(&raw).map_err(refusal),
            None => Ok(self.initial_settings.clone()),
        }
    }
    fn signal_store(&self) -> std::result::Result<Store, TransportError> {
        match self.ledger.kv_get("signals").map_err(refusal)? {
            Some(raw) if !raw.is_empty() => serde_json::from_str(&raw).map_err(refusal),
            _ => Ok(Store::default()),
        }
    }
    fn origin(&self, command: &BrokerCommand, id: &str, store: &Store) -> &'static str {
        let provider = store.baskets.iter().any(|b| {
            let prefix = format!("{}-leg", b.id);
            let Some(index) = id.strip_prefix(&prefix) else {
                return false;
            };
            !index.is_empty()
                && index.bytes().all(|c| c.is_ascii_digit())
                && command.symbol() == Some(b.symbol.as_str())
                && match command {
                    BrokerCommand::Market { side, .. } => *side == b.side,
                    BrokerCommand::Pending { kind, .. } => kind.side() == b.side,
                    _ => false,
                }
        });
        if provider {
            "provider"
        } else if id.starts_with("auto:") || id.starts_with("st:") {
            "house"
        } else {
            "manual"
        }
    }
    fn house_touches_provider(command: &BrokerCommand, id: &str, store: &Store) -> bool {
        if !id.starts_with("auto:") && !id.starts_with("st:") {
            return false;
        }
        let ticket = match command {
            BrokerCommand::ModifyPosition { ticket, .. }
            | BrokerCommand::ModifyOrder { ticket, .. }
            | BrokerCommand::ClosePosition { ticket, .. }
            | BrokerCommand::CancelOrder { ticket } => Some(*ticket),
            BrokerCommand::Pending { comment, .. } => crate::rules::layering::layer_root(comment),
            _ => None,
        };
        ticket.is_some_and(|t| store.baskets.iter().any(|b| b.tickets.contains(&t)))
    }
    /// Copy terminal receipts, or recover a tagged order from this account.
    /// An absent order can still be waiting at the dealer or already closed.
    pub fn reconcile_journal(
        &self,
        account: &str,
        snapshot: Option<&AccountSnapshot>,
    ) -> super::Result<usize> {
        let snapshot = snapshot.filter(|snap| complete(snap) && account_key(snap) == account);
        let Ok((server, login, currency)) = serde_json::from_str::<(String, i64, String)>(account)
        else {
            return Ok(0);
        };
        if login <= 0 || server.trim().is_empty() || currency.trim().is_empty() {
            return Ok(0);
        }
        let mut count = 0;
        for (id, payload, _created_ms) in self.journal.unresolved_aged(account)? {
            if let Some(receipt) = self
                .ledger
                .mutation_receipt_for_account(login, &server, &id, &payload)
                .map_err(Error::Sql)?
            {
                if receipt.error == "account_switched" {
                    continue;
                }
                self.journal.finish(
                    account,
                    &id,
                    if receipt.ok { "accepted" } else { "rejected" },
                    Some(&receipt),
                    &receipt.error,
                    now_ms(),
                )?;
                count += 1;
                continue;
            }
            let Some(snap) = snapshot else { continue };
            let Some(tag) = comment_tag(&payload) else {
                continue;
            };
            let found = snap
                .orders
                .iter()
                .find(|o| o.comment.contains(&tag))
                .map(|o| (o.ticket, true))
                .or_else(|| {
                    snap.positions
                        .iter()
                        .find(|p| p.comment.contains(&tag))
                        .map(|p| (p.ticket, true))
                });
            let receipt = match found {
                Some((ticket, _)) => BrokerResult {
                    ok: true,
                    order: Some(ticket),
                    position: Some(ticket),
                    error: "reconciled from the broker: the order is there, the reply was lost"
                        .into(),
                    ..Default::default()
                },
                None => continue,
            };
            self.journal.finish(
                account,
                &id,
                if receipt.ok { "accepted" } else { "rejected" },
                Some(&receipt),
                &receipt.error,
                now_ms(),
            )?;
            count += 1;
        }
        Ok(count)
    }
}

/// The `#abcd1234` this desk stamps into every order comment, which is how a
/// live order can be matched back to the mutation that placed it.
fn comment_tag(payload: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    let comment = value.get("comment")?.as_str()?;
    let (_, tag) = comment.rsplit_once('#')?;
    // A strategy's name may follow the hash; the hash alone is the match.
    let tag = tag.split_whitespace().next().unwrap_or_default();
    (!tag.is_empty()).then(|| format!("#{tag}"))
}

#[async_trait]
impl Transport for SupervisedTransport {
    fn name(&self) -> &'static str {
        self.inner.name()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }
    async fn snapshot(&self) -> std::result::Result<AccountSnapshot, TransportError> {
        let mut snapshot = self.inner.snapshot().await?;
        if snapshot.timestamp_ms == 0 {
            snapshot.timestamp_ms = now_ms();
        }
        let key = account_key(&snapshot);
        self.journal
            .observe(&key, snapshot.equity, snapshot.timestamp_ms, now_ms())
            .map_err(|e| TransportError::Unavailable(e.to_string()))?;
        self.reconcile_journal(&key, Some(&snapshot))
            .map_err(|e| TransportError::Unavailable(e.to_string()))?;
        Ok(snapshot)
    }
    async fn history(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> std::result::Result<Vec<Bar>, TransportError> {
        self.inner.history(symbol, tf, from, to).await
    }
    async fn history_latest(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> std::result::Result<Vec<Bar>, TransportError> {
        self.inner.history_latest(symbol, tf, count, before).await
    }
    async fn deals(&self, from: i64, to: i64) -> std::result::Result<Vec<Deal>, TransportError> {
        self.inner.deals(from, to).await
    }
    async fn deals_checked(
        &self,
        from: i64,
        to: i64,
    ) -> std::result::Result<(Vec<Deal>, Option<i64>), TransportError> {
        self.inner.deals_checked(from, to).await
    }
    fn money_moves(&self, from: i64) -> Option<Vec<crate::model::MoneyMove>> {
        self.inner.money_moves(from)
    }
    async fn ticks(&self, symbols: &[String]) -> std::result::Result<TickStream, TransportError> {
        self.inner.ticks(symbols).await
    }
    async fn resubscribe(&self, symbols: &[String]) -> std::result::Result<(), TransportError> {
        self.inner.resubscribe(symbols).await
    }
    async fn reconnect(&self) {
        self.inner.reconnect().await
    }

    async fn settled(&self, id: &str, receipt: &BrokerResult) {
        self.inner.settled(id, receipt).await;
    }
    async fn receipt(
        &self,
        id: &str,
        command: &BrokerCommand,
    ) -> Result<Option<BrokerResult>, TransportError> {
        self.inner.receipt(id, command).await
    }
    async fn send(
        &self,
        command: &BrokerCommand,
        id: &str,
    ) -> std::result::Result<BrokerResult, TransportError> {
        let _serial = self.control.lock().await;
        // House breakeven/trailing/layering must not rewrite a provider's plan.
        // An explicit manual action and provider management remain available.
        if id.starts_with("auto:") || id.starts_with("st:") {
            let store = self.signal_store()?;
            if Self::house_touches_provider(command, id, &store) {
                return Err(refusal("provider_owned_position"));
            }
        }
        let snapshot = self.snapshot().await.map_err(refusal)?;
        self.check_engine_account(&snapshot)?;
        let settings = self.settings()?;
        let snapshot_age = now_ms().saturating_sub(snapshot.timestamp_ms);
        if snapshot_age < -5_000 || snapshot_age > settings.max_stale_ms as i64 {
            return Err(refusal("stale_account_snapshot"));
        }
        // Ticket numbers are only meaningful inside their authenticated account.
        // Management bypasses entry admission, never the fresh identity check.
        if !command.is_entry() {
            return self.inner.send(command, id).await;
        }
        let key = account_key(&snapshot);
        let quote = command
            .symbol()
            .and_then(|symbol| snapshot.quotes.get(symbol))
            .ok_or_else(|| refusal("quote_missing"))?;
        let age = now_ms().saturating_sub(quote.time_ms);
        if age < -5_000 || age > settings.max_quote_age_ms as i64 {
            return Err(refusal("stale_quote"));
        }
        let row = self.journal.account(&key).map_err(refusal)?;
        let cleared = self
            .engine
            .get()
            .and_then(Weak::upgrade)
            .is_some_and(|engine| engine.cleared_without_stop(id));
        let cost = estimate_entry(command, &snapshot, &row.policy, cleared).map_err(refusal)?;
        let store = self.signal_store()?;
        let origin = self.origin(command, id, &store);
        let payload = serde_json::to_string(command).map_err(refusal)?;
        match self
            .journal
            .prepare(&key, id, &payload, origin, &cost, now_ms())
            .map_err(refusal)?
        {
            Prepared::Blocked(reason) => return Err(refusal(reason)),
            Prepared::Replay(receipt) => return Ok(receipt),
            Prepared::Fresh => {}
        }
        // FULL-synchronous SQLite prepare is committed BEFORE the send. If an
        // outer timeout cancels this future, 'prepared' remains unresolved.
        let result = self.inner.send(command, id).await;
        match &result {
            Ok(receipt) => self
                .journal
                .finish(
                    &key,
                    id,
                    if receipt.ok { "accepted" } else { "rejected" },
                    Some(receipt),
                    &receipt.error,
                    now_ms(),
                )
                .map_err(after_send_error)?,
            Err(TransportError::Rejected { retcode, msg }) => {
                let receipt = BrokerResult {
                    ok: false,
                    retcode: Some(*retcode),
                    error: msg.clone(),
                    ..Default::default()
                };
                self.journal
                    .finish(&key, id, "rejected", Some(&receipt), msg, now_ms())
                    .map_err(after_send_error)?;
            }
            Err(error) => self
                .journal
                .finish(&key, id, "unknown", None, &error.to_string(), now_ms())
                .map_err(after_send_error)?,
        }
        result
    }
}
