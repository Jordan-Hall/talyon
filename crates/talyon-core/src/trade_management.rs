//! Management of open positions that belongs to one position: its own
//! trailing stop (set from its manage panel), the brand's "no trailing" on a
//! channel, and the built-in strategies' own exit (`rules::h1_against`).
//! Every stop change and close goes to the broker as an ordinary command.
use super::*;
use crate::rules::h1_against;
use crate::rules::reversal_guard::{
    self, ReversalAction, ReversalGuardRule, ReversalRecord, TradeReversalGuardStatus,
};
use crate::rules::trailing::{TradeTrailing, TrailStart, TrailingRecord};

fn account(snap: &AccountSnapshot) -> String {
    format!("{}@{}", snap.login, snap.server)
}
fn trailing_key(snap: &AccountSnapshot) -> String {
    format!("trade-trailing:{}", account(snap))
}
fn reversal_key(snap: &AccountSnapshot) -> String {
    format!("reversal-guard:{}", account(snap))
}
fn watch_key(snap: &AccountSnapshot) -> String {
    format!("h1-against:{}", account(snap))
}
fn exits_key(snap: &AccountSnapshot) -> String {
    format!("strategy-exits:{}", account(snap))
}
fn invalid(reason: impl Into<String>) -> EngineError {
    EngineError::Invalid(reason.into())
}
fn partials_key(snap: &AccountSnapshot) -> String {
    format!("trade-partials:{}", account(snap))
}
fn waiting_partials_key(snap: &AccountSnapshot) -> String {
    format!("order-partials:{}", account(snap))
}

/// What the phone reads for one position's trailing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeTrailingStatus {
    pub ticket: i64,
    /// This position's own trailing, when it has one; `None` follows the
    /// general or channel trailing.
    #[serde(rename = "override")]
    pub rule: Option<TradeTrailing>,
    /// The channel whose brand turned trailing off, when that applies.
    pub locked_channel: Option<String>,
}

/// Whether the AI may manage a real trade: the model has shown that it earns, and this is the
/// candle length it was tested on.
pub(super) fn ai_exit_allowed(m: &crate::market_models::PerMarketModel, tf: Timeframe) -> bool {
    m.gate().pass && tf.seconds() == i64::from(m.decision_tf_min) * 60
}

/// The name a partial close is sent under: the same each time, so it is made once.
fn partial_name(snap: &AccountSnapshot, ticket: i64, point: usize) -> String {
    format!("partial:{}:{ticket}:{point}", short_hash(&account(snap)))
}

impl Engine {
    /// The channel name when this position came from a channel whose brand
    /// does not allow trailing.
    pub fn trailing_lock(&self, ticket: i64) -> Option<String> {
        let settings = self.settings();
        let signals = self.signals.lock().unwrap();
        let basket = signals
            .baskets
            .iter()
            .rev()
            .find(|b| b.tickets.contains(&ticket))?;
        let cfg = settings
            .signal_channels
            .iter()
            .find(|c| c.id == basket.channel_id)?;
        (!cfg.trailing_allowed).then(|| {
            if cfg.name.is_empty() {
                basket.channel.clone()
            } else {
                cfg.name.clone()
            }
        })
    }

    /// Positions that have their own trailing setting.
    pub(crate) fn has_own_trailing(&self, ticket: i64) -> bool {
        self.rule_state
            .lock()
            .unwrap()
            .trailing_overrides
            .contains_key(&ticket)
    }

    /// Recompute which open positions no trailing may touch.
    pub(super) fn refresh_trailing_locks(&self) {
        let settings = self.settings();
        let locked_channels: Vec<i64> = settings
            .signal_channels
            .iter()
            .filter(|c| !c.trailing_allowed)
            .map(|c| c.id)
            .collect();
        let locked: std::collections::HashSet<i64> = if locked_channels.is_empty() {
            Default::default()
        } else {
            self.signals
                .lock()
                .unwrap()
                .baskets
                .iter()
                .filter(|b| locked_channels.contains(&b.channel_id))
                .flat_map(|b| b.tickets.iter().copied())
                .collect()
        };
        self.rule_state.lock().unwrap().trailing_locked = locked;
    }

    fn load_trailing_records(
        &self,
        snap: &AccountSnapshot,
    ) -> Result<Vec<TrailingRecord>, EngineError> {
        match self.ledger.kv_get(&trailing_key(snap))? {
            Some(raw) => serde_json::from_str(&raw).map_err(|_| invalid("trailing_record_corrupt")),
            None => Ok(Vec::new()),
        }
    }

    fn save_trailing_records(
        &self,
        snap: &AccountSnapshot,
        records: &[TrailingRecord],
    ) -> Result<(), EngineError> {
        let raw = serde_json::to_string(records).map_err(|e| invalid(e.to_string()))?;
        self.ledger.kv_set(&trailing_key(snap), &raw)?;
        self.rule_state.lock().unwrap().trailing_overrides =
            records.iter().map(|r| (r.ticket, r.clone())).collect();
        Ok(())
    }

    /// After an authoritative book refresh, including the first after a
    /// restart: bring back each open position's own trailing, and forget
    /// those of positions that have closed.
    pub(super) fn restore_trade_trailing(&self, snap: &AccountSnapshot) {
        if !crate::supervision::transport::complete(snap) || snap.timestamp_ms <= 0 {
            return;
        }
        // Take-partial points of positions that have closed are forgotten here, on an authoritative book;
        // so are those of orders that were cancelled (gone from the book without becoming a position).
        self.adopt_waiting_partials(snap);
        let waiting = self.load_waiting_partials(snap);
        if waiting
            .iter()
            .any(|w| !snap.orders.iter().any(|o| o.ticket == w.ticket))
        {
            let kept: Vec<_> = waiting
                .into_iter()
                .filter(|w| snap.orders.iter().any(|o| o.ticket == w.ticket))
                .collect();
            let _ = self.save_waiting_partials(snap, &kept);
        }
        let plans = self.load_partials(snap);
        if plans
            .iter()
            .any(|pl| !snap.positions.iter().any(|p| pl.matches(p)))
        {
            let kept: Vec<_> = plans
                .into_iter()
                .filter(|pl| snap.positions.iter().any(|p| pl.matches(p)))
                .collect();
            let _ = self.save_partials(snap, &kept);
        }
        let records = match self.load_trailing_records(snap) {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(%error, "cannot restore per-trade trailing; keeping current state");
                return;
            }
        };
        let before = records.len();
        let kept: Vec<TrailingRecord> = records
            .into_iter()
            .filter(|r| snap.positions.iter().any(|p| r.matches(p)))
            .collect();
        if kept.len() != before {
            if let Err(error) = self.save_trailing_records(snap, &kept) {
                tracing::warn!(%error, "cannot prune per-trade trailing");
            }
        } else {
            self.rule_state.lock().unwrap().trailing_overrides =
                kept.iter().map(|r| (r.ticket, r.clone())).collect();
        }
        // Restore & prune per-trade Smart Reversal Protection overrides.
        if let Ok(rev_records) = self.load_reversal_records(snap) {
            let rev_before = rev_records.len();
            let rev_kept: Vec<ReversalRecord> = rev_records
                .into_iter()
                .filter(|r| snap.positions.iter().any(|p| r.matches(p)))
                .collect();
            if rev_kept.len() != rev_before {
                if let Err(error) = self.save_reversal_records(snap, &rev_kept) {
                    tracing::warn!(%error, "cannot prune reversal guard overrides");
                }
            } else {
                let mut st = self.rule_state.lock().unwrap();
                st.reversal_overrides = rev_kept.iter().map(|r| (r.ticket, r.clone())).collect();
                st.reversal_overrides_loaded = true;
            }
        }
    }

    pub fn trade_trailing_status(&self, ticket: i64) -> TradeTrailingStatus {
        let rule = self
            .rule_state
            .lock()
            .unwrap()
            .trailing_overrides
            .get(&ticket)
            .map(|r| r.rule.clone());
        TradeTrailingStatus {
            ticket,
            rule,
            locked_channel: self.trailing_lock(ticket),
        }
    }

    /// Give one open position its own trailing, replacing the general and
    /// channel trailing for it alone. Refused when its channel's brand does
    /// not allow trailing.
    pub async fn set_trade_trailing(
        &self,
        ticket: i64,
        rule: TradeTrailing,
    ) -> Result<TradeTrailingStatus, EngineError> {
        rule.validate().map_err(invalid)?;
        if let Some(channel) = self.trailing_lock(ticket) {
            return Err(invalid(format!(
                "trailing_not_allowed: the brand has turned trailing off for {channel}"
            )));
        }
        let mut snap = self.transport.snapshot().await?;
        if snap.timestamp_ms == 0 {
            snap.timestamp_ms = now_ms();
        }
        let p = snap
            .positions
            .iter()
            .find(|p| p.ticket == ticket)
            .cloned()
            .ok_or_else(|| invalid("no_such_position"))?;
        let mut records = self.load_trailing_records(&snap)?;
        // The initial risk: what this position was first stored with, else
        // what the strategy exit measured at the fill, else today's stop.
        let risk = records
            .iter()
            .find(|r| r.matches(&p))
            .map(|r| r.risk)
            .or_else(|| {
                self.rule_state
                    .lock()
                    .unwrap()
                    .h1_watch
                    .get(&ticket)
                    .filter(|w| w.entry == p.price_open)
                    .map(|w| w.risk)
            })
            .unwrap_or_else(|| h1_against::watch(&p).map(|w| w.risk).unwrap_or(0.0));
        if matches!(rule.start, TrailStart::R(_)) && rule.enabled && risk <= 0.0 {
            return Err(invalid("trailing_r_needs_stop"));
        }
        records.retain(|r| r.ticket != ticket && snap.positions.iter().any(|q| r.matches(q)));
        records.push(TrailingRecord {
            ticket,
            symbol: p.symbol.clone(),
            side: p.side,
            entry: p.price_open,
            risk,
            rule,
        });
        self.save_trailing_records(&snap, &records)?;
        Ok(self.trade_trailing_status(ticket))
    }

    /// Back to the general or channel trailing for this position.
    pub async fn clear_trade_trailing(
        &self,
        ticket: i64,
    ) -> Result<TradeTrailingStatus, EngineError> {
        let mut snap = self.transport.snapshot().await?;
        if snap.timestamp_ms == 0 {
            snap.timestamp_ms = now_ms();
        }
        let mut records = self.load_trailing_records(&snap)?;
        records.retain(|r| r.ticket != ticket && snap.positions.iter().any(|q| r.matches(q)));
        self.save_trailing_records(&snap, &records)?;
        self.rule_state.lock().unwrap().trailing_off.remove(&ticket);
        Ok(self.trade_trailing_status(ticket))
    }

    fn load_partials(&self, snap: &AccountSnapshot) -> Vec<crate::partials::Plan> {
        self.ledger
            .kv_get(&partials_key(snap))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }
    fn save_partials(
        &self,
        snap: &AccountSnapshot,
        plans: &[crate::partials::Plan],
    ) -> Result<(), EngineError> {
        self.ledger.kv_set(
            &partials_key(snap),
            &serde_json::to_string(plans).map_err(|e| invalid(e.to_string()))?,
        )?;
        Ok(())
    }

    fn load_waiting_partials(&self, snap: &AccountSnapshot) -> Vec<crate::partials::Waiting> {
        self.ledger
            .kv_get(&waiting_partials_key(snap))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }
    fn save_waiting_partials(
        &self,
        snap: &AccountSnapshot,
        waiting: &[crate::partials::Waiting],
    ) -> Result<(), EngineError> {
        self.ledger.kv_set(
            &waiting_partials_key(snap),
            &serde_json::to_string(waiting).map_err(|e| invalid(e.to_string()))?,
        )?;
        Ok(())
    }

    /// A pending order's take-partial points, as they will apply at its own price, if it has any.
    pub fn order_partials(&self, ticket: i64) -> Option<crate::partials::Plan> {
        let snap = self.snapshot()?;
        let o = snap.orders.iter().find(|o| o.ticket == ticket)?;
        let w = self
            .load_waiting_partials(&snap)
            .into_iter()
            .find(|w| w.ticket == ticket)?;
        let spec = snap
            .specs
            .get(&o.symbol)
            .cloned()
            .unwrap_or_else(|| self.spec_for(&o.symbol));
        crate::partials::plan(&crate::partials::as_position(o), &spec, &w.request).ok()
    }

    /// Set (or replace) a pending order's take-partial points; they apply once it fills.
    pub async fn set_order_partials(
        &self,
        ticket: i64,
        req: crate::partials::Request,
    ) -> Result<crate::partials::Plan, EngineError> {
        let mut snap = self.transport.snapshot().await?;
        if snap.timestamp_ms == 0 {
            snap.timestamp_ms = now_ms();
        }
        let o = snap
            .orders
            .iter()
            .find(|o| o.ticket == ticket)
            .cloned()
            .ok_or_else(|| invalid("no_such_order"))?;
        let spec = snap
            .specs
            .get(&o.symbol)
            .cloned()
            .unwrap_or_else(|| self.spec_for(&o.symbol));
        let plan = crate::partials::plan(&crate::partials::as_position(&o), &spec, &req)
            .map_err(invalid)?;
        let mut waiting = self.load_waiting_partials(&snap);
        waiting.retain(|w| w.ticket != ticket);
        waiting.push(crate::partials::Waiting {
            ticket,
            symbol: o.symbol.clone(),
            side: o.kind.side(),
            request: req,
        });
        self.save_waiting_partials(&snap, &waiting)?;
        Ok(plan)
    }

    /// Remove a pending order's take-partial points.
    pub async fn clear_order_partials(&self, ticket: i64) -> Result<(), EngineError> {
        let Some(snap) = self.snapshot() else {
            return Ok(());
        };
        let mut waiting = self.load_waiting_partials(&snap);
        waiting.retain(|w| w.ticket != ticket);
        self.save_waiting_partials(&snap, &waiting)
    }

    /// Orders that have filled hand their points to the position they became,
    /// worked out again at the price it filled at. Points that no longer sit
    /// on the profit side after slippage are dropped with a warning.
    fn adopt_waiting_partials(&self, snap: &AccountSnapshot) {
        let waiting = self.load_waiting_partials(snap);
        if waiting.is_empty() {
            return;
        }
        let mut plans = self.load_partials(snap);
        let mut left = Vec::new();
        let mut changed = false;
        for w in waiting {
            match snap
                .positions
                .iter()
                .find(|p| p.ticket == w.ticket && p.symbol == w.symbol && p.side == w.side)
            {
                Some(p) => {
                    changed = true;
                    let spec = snap
                        .specs
                        .get(&p.symbol)
                        .cloned()
                        .unwrap_or_else(|| self.spec_for(&p.symbol));
                    match crate::partials::plan(p, &spec, &w.request) {
                        Ok(plan) => {
                            plans.retain(|pl| pl.ticket != plan.ticket);
                            plans.push(plan);
                        }
                        Err(why) => self.emit(Event::Warning {
                            message: format!(
                                "take-partial points of #{} dropped when it filled: {why}",
                                w.ticket
                            ),
                        }),
                    }
                }
                None => left.push(w),
            }
        }
        if changed {
            let _ = self.save_partials(snap, &plans);
            let _ = self.save_waiting_partials(snap, &left);
        }
    }

    /// One position's take-partial points, if it has any.
    pub fn trade_partials(&self, ticket: i64) -> Option<crate::partials::Plan> {
        let snap = self.snapshot()?;
        self.load_partials(&snap)
            .into_iter()
            .find(|pl| pl.ticket == ticket && snap.positions.iter().any(|p| pl.matches(p)))
    }

    /// Set (or replace) one open position's take-partial points.
    pub async fn set_trade_partials(
        &self,
        ticket: i64,
        req: crate::partials::Request,
    ) -> Result<crate::partials::Plan, EngineError> {
        let mut snap = self.transport.snapshot().await?;
        if snap.timestamp_ms == 0 {
            snap.timestamp_ms = now_ms();
        }
        let p = snap
            .positions
            .iter()
            .find(|p| p.ticket == ticket)
            .cloned()
            .ok_or_else(|| invalid("no_such_position"))?;
        let spec = snap
            .specs
            .get(&p.symbol)
            .cloned()
            .unwrap_or_else(|| self.spec_for(&p.symbol));
        let mut plans = self.load_partials(&snap);
        // A replacement keeps the trade's first size and the points already taken.
        let prev = plans
            .iter()
            .find(|pl| pl.ticket == ticket && pl.matches(&p))
            .cloned();
        let plan = crate::partials::replan(&p, &spec, &req, prev.as_ref()).map_err(invalid)?;
        plans.retain(|pl| pl.ticket != ticket && snap.positions.iter().any(|q| pl.matches(q)));
        plans.push(plan.clone());
        self.save_partials(&snap, &plans)?;
        Ok(plan)
    }

    /// Remove one position's take-partial points.
    pub async fn clear_trade_partials(&self, ticket: i64) -> Result<(), EngineError> {
        let Some(snap) = self.snapshot() else {
            return Ok(());
        };
        let mut plans = self.load_partials(&snap);
        plans.retain(|pl| pl.ticket != ticket);
        self.save_partials(&snap, &plans)
    }

    /// Take each position's next partial once the price reaches it; then,
    /// when asked, move the stop to the entry. One point a tick, each under
    /// its own command id, so a retry never closes twice.
    pub(super) async fn run_trade_partials(&self, tick: &Tick) {
        if !self.armed() {
            return;
        }
        let Some(snap) = self
            .snapshot()
            .filter(crate::supervision::transport::complete)
        else {
            return;
        };
        let Some(spec) = snap.specs.get(&tick.symbol) else {
            return;
        };
        self.adopt_waiting_partials(&snap);
        let mut plans = self.load_partials(&snap);
        if plans.is_empty() {
            return;
        }
        // A plan whose position is not in this snapshot is left alone: the snapshot may simply
        // not have caught up. Closed positions are forgotten after a full refresh (restore_trade_trailing).
        let mut changed = false;
        for pl in plans.iter_mut().filter(|pl| pl.symbol == tick.symbol) {
            let Some(p) = snap.positions.iter().find(|p| pl.matches(p)) else {
                continue;
            };
            let Some((i, lots)) = crate::partials::due(pl, p, spec, tick) else {
                continue;
            };
            let name = partial_name(&snap, pl.ticket, i);
            let id = name.clone();
            let result = self
                .mutate_inner(
                    MutateRequest {
                        client_mutation_id: id,
                        command: BrokerCommand::ClosePosition {
                            ticket: pl.ticket,
                            volume: Some(lots),
                        },
                        risk_cash: None,
                    },
                    true,
                    false,
                )
                .await;
            match result {
                Ok(r) if r.ok => {
                    pl.points[i].done = true;
                    changed = true;
                    self.emit(Event::Warning {
                        message: format!(
                            "partial taken: {lots} lots of #{} at {:.2}",
                            pl.ticket, pl.points[i].price
                        ),
                    });
                    self.partial_settled(pl.ticket, Some(i));
                    if i == 0 {
                        self.breakeven_after_partial(&snap, pl, p, spec).await;
                    }
                }
                Ok(r) => {
                    tracing::warn!(target: "talyon_core::engine", "partial of #{} refused: {}", pl.ticket, r.error);
                    self.note_partial_missed(
                        name,
                        pl.ticket,
                        i,
                        pl.points[i].price,
                        lots,
                        Some(crate::signals::words::reason(&r.error)),
                    );
                }
                Err(e) => {
                    tracing::warn!(target: "talyon_core::engine", "partial of #{} failed: {e}", pl.ticket)
                }
            }
        }
        if changed {
            let _ = self.save_partials(&snap, &plans);
        }
    }

    /// "Move the stop to the entry after the first partial", unless it is there or better already.
    async fn breakeven_after_partial(
        &self,
        snap: &AccountSnapshot,
        pl: &crate::partials::Plan,
        p: &Position,
        spec: &SymbolSpec,
    ) {
        let short_of_entry = p.sl <= 0.0 || (pl.entry - p.sl) * pl.side.sign() > 0.0;
        if !pl.breakeven_after_first || !short_of_entry {
            return;
        }
        let command = BrokerCommand::ModifyPosition {
            ticket: pl.ticket,
            sl: spec.round_price(pl.entry),
            tp: p.tp,
        };
        let id = format!("partial-be:{}:{}", short_hash(&account(snap)), pl.ticket);
        let why = match self
            .mutate_inner(
                MutateRequest {
                    client_mutation_id: id,
                    command,
                    risk_cash: None,
                },
                true,
                false,
            )
            .await
        {
            Ok(r) if r.ok => return,
            Ok(r) => r.error,
            Err(e) => e.to_string(),
        };
        let stop = if p.sl > 0.0 {
            format!("Its stop is still at {}", p.sl)
        } else {
            "It still has no stop".into()
        };
        self.emit(Event::Warning { message: format!("Part of #{} was closed, but its stop could not be moved to your entry: {}. {stop}.", pl.ticket, crate::signals::words::reason(&why)) });
    }

    /// A partial the trader settled: closed by them (`taken`), or left out.
    pub(crate) async fn mark_partial(&self, ticket: i64, point: usize, taken: bool) {
        let Some(snap) = self.snapshot() else { return };
        let mut plans = self.load_partials(&snap);
        let Some(pl) = plans
            .iter_mut()
            .find(|pl| pl.ticket == ticket && point < pl.points.len())
        else {
            return;
        };
        pl.points[point].done = true;
        let pl = pl.clone();
        let _ = self.save_partials(&snap, &plans);
        if taken
            && point == 0
            && let (Some(p), Some(spec)) = (snap.position(ticket), snap.specs.get(&pl.symbol))
        {
            self.breakeven_after_partial(&snap, &pl, p, spec).await;
        }
    }

    /// Partial closes whose price came and went after `since` (ms), while nothing was connected to make them. Each is
    /// put to the trader. One whose price is still there is made as usual. False: the candles did not come.
    pub(crate) async fn missed_partials(&self, since: i64) -> bool {
        let Some(snap) = self
            .snapshot()
            .filter(crate::supervision::transport::complete)
        else {
            return false;
        };
        self.adopt_waiting_partials(&snap);
        let now = now_ms();
        for pl in self.load_partials(&snap) {
            let (Some(p), Some(spec)) = (
                snap.positions.iter().find(|p| pl.matches(p)),
                snap.specs.get(&pl.symbol),
            ) else {
                continue;
            };
            let Some(first) = pl.points.iter().position(|pt| !pt.done) else {
                continue;
            };
            let tf = if now - since <= 12 * 3_600_000 {
                crate::candles::Timeframe::M1
            } else {
                crate::candles::Timeframe::M15
            };
            // From the first whole candle after: an earlier touch would have been seen.
            let from = since.max(p.time_open * 1000).div_euclid(1000);
            let Ok(Ok(bars)) = tokio::time::timeout(
                std::time::Duration::from_secs(20),
                self.transport.history(&pl.symbol, tf, from, now / 1000),
            )
            .await
            else {
                return false;
            };
            let bars: Vec<_> = bars.into_iter().filter(|b| b.time >= from).collect();
            let quote = snap.quotes.get(&pl.symbol);
            // Candles are of the selling price; a sell is closed at the buying price.
            let spread = quote.map_or(0.0, |q| (q.ask - q.bid).max(0.0));
            let there = self.armed()
                && quote.is_some_and(|q| crate::partials::due(&pl, p, spec, q).is_some());
            for (i, pt) in pl
                .points
                .iter()
                .enumerate()
                .skip(if there { first + 1 } else { first })
                .filter(|(_, pt)| !pt.done)
            {
                let hit = bars.iter().any(|b| {
                    if pl.side == Side::Buy {
                        b.high >= pt.price
                    } else {
                        b.low + spread <= pt.price
                    }
                });
                let lots = spec.round_volume(
                    spec.round_volume(pl.base_volume * pt.close_pct / 100.0)
                        .min(p.volume - spec.volume_min),
                );
                if hit && lots >= spec.volume_min - 1e-12 {
                    self.note_partial_missed(
                        partial_name(&snap, pl.ticket, i),
                        pl.ticket,
                        i,
                        pt.price,
                        lots,
                        None,
                    );
                }
            }
        }
        true
    }

    /// Run every position's own trailing. Covers signal and strategy trades
    /// too: the owner set it on that trade by hand.
    pub(super) async fn run_trade_trailing(&self, tick: &Tick) {
        if !self.armed() {
            return;
        }
        let Some(snap) = self
            .snapshot()
            .filter(crate::supervision::transport::complete)
        else {
            return;
        };
        let Some(spec) = snap.specs.get(&tick.symbol) else {
            return;
        };
        let needs_bars = {
            let st = self.rule_state.lock().unwrap();
            if st.trailing_overrides.is_empty() {
                return;
            }
            snap.positions.iter().any(|p| {
                p.symbol == tick.symbol
                    && !st.trailing_locked.contains(&p.ticket)
                    && st.trailing_overrides.get(&p.ticket).is_some_and(|r| {
                        r.matches(p)
                            && !matches!(
                                r.rule.mode,
                                crate::rules::trailing::TradeTrailMode::FixedPips
                            )
                    })
            })
        };
        let bars = if needs_bars {
            self.bars
                .latest(&tick.symbol, Timeframe::M15, 100, None)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let commands: Vec<BrokerCommand> = {
            let st = self.rule_state.lock().unwrap();
            if st.trailing_overrides.is_empty() {
                return;
            }
            snap.positions
                .iter()
                .filter(|p| p.symbol == tick.symbol && !st.trailing_locked.contains(&p.ticket))
                .filter_map(|p| {
                    let r = st
                        .trailing_overrides
                        .get(&p.ticket)
                        .filter(|r| r.matches(p))?;
                    crate::rules::trailing::trade_trailing_stop_with_bars(
                        spec, p, tick, &r.rule, r.risk, &bars,
                    )
                    .map(|sl| BrokerCommand::ModifyPosition {
                        ticket: p.ticket,
                        sl,
                        tp: p.tp,
                    })
                })
                .collect()
        };
        for command in commands {
            let key = command.key();
            if !self.rule_state.lock().unwrap().allowed(&key, now_ms()) {
                continue;
            }
            if self
                .ledger
                .uncertain()
                .unwrap_or_default()
                .iter()
                .any(|(_, raw)| {
                    serde_json::from_str::<BrokerCommand>(raw)
                        .ok()
                        .and_then(|c| c.target())
                        == command.target()
                })
            {
                continue;
            }
            let base = format!(
                "trade-trail:{}:{}",
                short_hash(&account(&snap)),
                short_hash(&key)
            );
            let id = match self.ledger.mutation_attempt(&base) {
                Ok(id) => id,
                Err(error) => {
                    tracing::warn!(%error, "cannot record per-trade trailing attempt");
                    continue;
                }
            };
            if self.ledger.mutation_status(&id).ok().flatten().as_deref() == Some("succeeded") {
                continue;
            }
            let result = self
                .mutate_inner(
                    MutateRequest {
                        client_mutation_id: id,
                        command: command.clone(),
                        risk_cash: None,
                    },
                    true,
                    false,
                )
                .await;
            let ok = matches!(result, Ok(ref receipt) if receipt.ok);
            {
                let mut state = self.rule_state.lock().unwrap();
                if ok {
                    state.note_success(&key);
                } else {
                    state.note_rejection(&key, now_ms());
                }
            }
            if let (true, BrokerCommand::ModifyPosition { ticket, sl, tp }) = (ok, &command) {
                if let Some(s) = self.snapshot.write().unwrap().as_mut() {
                    if let Some(p) = s.positions.iter_mut().find(|p| p.ticket == *ticket) {
                        p.sl = *sl;
                        p.tp = *tp;
                    }
                }
            }
        }
    }

    /// The built-in strategies' "close when the hourly trend turns against
    /// the trade", for each strategy that has it on.
    pub(super) async fn run_strategy_exits(&self, tick: &Tick) {
        if !self.armed() {
            return;
        }
        let Some(snap) = self
            .snapshot()
            .filter(crate::supervision::transport::complete)
        else {
            return;
        };
        let tags: Vec<String> = self
            .settings()
            .strategies
            .iter()
            .filter(|s| s.h1_against_exit())
            .map(|s| s.tag())
            .collect();
        if tags.is_empty() {
            return;
        }
        let positions =
            match self
                .ledger
                .strategy_positions(snap.login, &snap.server, &snap.positions)
            {
                Ok(positions) => positions,
                Err(error) => {
                    tracing::warn!(%error, "strategy ownership unavailable for the hourly exit");
                    return;
                }
            };
        let owned: Vec<Position> = positions
            .into_iter()
            .filter(|p| {
                p.symbol == tick.symbol
                    && tags
                        .iter()
                        .any(|t| p.comment.split('#').next() == Some(t.as_str()))
            })
            .collect();
        let key = watch_key(&snap);
        let now = tick.time_ms / 1000;
        let last = if owned.is_empty() {
            None
        } else {
            self.bars
                .latest(&tick.symbol, Timeframe::H1, 2, Some(now - 3_600 + 1))
                .ok()
                .and_then(|bars| h1_against::last_closed_h1(&bars, now))
        };
        let mut closes = Vec::new();
        let saved = {
            let mut st = self.rule_state.lock().unwrap();
            if !st.h1_watch_loaded {
                if let Ok(Some(raw)) = self.ledger.kv_get(&key) {
                    if let Ok(list) = serde_json::from_str::<Vec<h1_against::Watch>>(&raw) {
                        st.h1_watch = list.into_iter().map(|w| (w.ticket, w)).collect();
                    }
                }
                st.h1_watch_loaded = true;
            }
            let before = st.h1_watch.len();
            st.h1_watch
                .retain(|t, _| snap.positions.iter().any(|p| p.ticket == *t));
            let mut dirty = before != st.h1_watch.len();
            for p in &owned {
                let fresh = st
                    .h1_watch
                    .get(&p.ticket)
                    .is_none_or(|w| w.entry != p.price_open || w.side != p.side);
                if fresh {
                    match h1_against::watch(p) {
                        Some(w) => {
                            st.h1_watch.insert(p.ticket, w);
                            dirty = true;
                        }
                        None => continue,
                    }
                }
                let w = st.h1_watch.get_mut(&p.ticket).expect("just inserted");
                let peak = w.peak_r;
                if h1_against::step(w, tick.bid, tick.ask, last) {
                    closes.push(p.ticket);
                }
                dirty |= w.peak_r != peak;
            }
            dirty.then(|| st.h1_watch.values().cloned().collect::<Vec<_>>())
        };
        if let Some(list) = saved {
            if let Ok(raw) = serde_json::to_string(&list) {
                let _ = self.ledger.kv_set(&key, &raw);
            }
        }
        for ticket in closes {
            let rule_key = format!("h1x:{ticket}");
            if !self.rule_state.lock().unwrap().allowed(&rule_key, now_ms()) {
                continue;
            }
            let id = match self
                .ledger
                .mutation_attempt(&format!("h1x:{}:{ticket}", short_hash(&account(&snap))))
            {
                Ok(id) => id,
                Err(error) => {
                    tracing::warn!(%error, "cannot record the hourly exit attempt");
                    continue;
                }
            };
            if self.ledger.mutation_status(&id).ok().flatten().as_deref() == Some("succeeded") {
                continue;
            }
            let result = self
                .mutate_inner(
                    MutateRequest {
                        client_mutation_id: id,
                        command: BrokerCommand::ClosePosition {
                            ticket,
                            volume: None,
                        },
                        risk_cash: None,
                    },
                    true,
                    false,
                )
                .await;
            let mut state = self.rule_state.lock().unwrap();
            match result {
                Ok(r) if r.ok => {
                    state.note_success(&rule_key);
                    tracing::info!(target: "talyon_core::engine", "{ticket}: H1 closed back through the entry after profit; closed");
                }
                other => {
                    state.note_rejection(&rule_key, now_ms());
                    tracing::warn!(target: "talyon_core::engine", "{ticket}: hourly exit not done: {other:?}");
                }
            }
        }
    }

    /// Strategies' own exit plans in R (`Strategy::exits`): breakeven and
    /// trail by the trade's initial risk and the ATR it was planned with.
    /// The plan is registered the first time the strategy's position is seen
    /// (from the ledger's ownership, so a fill placed from an alert or found
    /// by reconciliation is covered) and kept per ticket across restarts.
    pub(super) async fn run_strategy_exit_plans(&self, tick: &Tick) {
        if !self.armed() {
            return;
        }
        let Some(snap) = self
            .snapshot()
            .filter(crate::supervision::transport::complete)
        else {
            return;
        };
        let settings = self.settings();
        // A strategy set to the account's Trade management keeps its plan
        // but does not use it: the house rules run its trades instead.
        let account_for_all = settings.strategies_use_account_management;
        let plans: Vec<(String, crate::rules::strategy::Strategy)> = settings
            .strategies
            .iter()
            .filter(|s| {
                s.own_exits(account_for_all)
                    .is_some_and(|e| e.manages_after_fill())
            })
            .map(|s| (s.tag(), s.clone()))
            .collect();
        if plans.is_empty() {
            return;
        }
        let Some(spec) = snap.specs.get(&tick.symbol).cloned() else {
            return;
        };
        let positions =
            match self
                .ledger
                .strategy_positions(snap.login, &snap.server, &snap.positions)
            {
                Ok(positions) => positions,
                Err(error) => {
                    tracing::warn!(%error, "strategy ownership unavailable for exit plans");
                    return;
                }
            };
        let owned: Vec<(Position, crate::rules::strategy::Strategy)> = positions
            .into_iter()
            .filter(|p| p.symbol == tick.symbol)
            .filter_map(|p| {
                plans
                    .iter()
                    .find(|(t, _)| p.comment.split('#').next() == Some(t.as_str()))
                    .map(|(_, s)| (p, s.clone()))
            })
            .collect();
        let key = exits_key(&snap);
        // A fallback ATR for a position whose plan was made before a restart:
        // the strategy's timeframe, from the stored bars before the fill.
        let mut fallback_atr: std::collections::HashMap<i64, f64> = Default::default();
        {
            let st = self.rule_state.lock().unwrap();
            for (p, strategy) in &owned {
                if st.exit_records.contains_key(&p.ticket)
                    || st
                        .strategy_plan_atr
                        .contains_key(&(strategy.tag(), p.symbol.clone()))
                {
                    continue;
                }
                if let Some(tf) = Timeframe::parse(&strategy.timeframe) {
                    let bars = self
                        .bars
                        .latest(&p.symbol, tf, 60, Some(p.time_open.max(1)))
                        .unwrap_or_default();
                    if let Some(a) =
                        crate::research::setups::atr(&bars, settings.markup.atr_period.max(1))
                    {
                        fallback_atr.insert(p.ticket, a);
                    }
                }
            }
        }
        // "Add at the next zone" reads the strategy's closed candles from the
        // stored history (never the network): every stored bar before the
        // one forming now, and only when the last of them is the candle just
        // before it, so a gap or a restart never acts on an old reaction.
        let mut zone_bars: std::collections::HashMap<String, Vec<Bar>> = Default::default();
        for (_, strategy) in &owned {
            let zone = strategy
                .exits
                .as_ref()
                .and_then(|e| e.pyramid)
                .is_some_and(|w| w.at == crate::rules::layering::AddAt::Zone);
            if !zone || zone_bars.contains_key(&strategy.id) {
                continue;
            }
            let Some(tf) = Timeframe::parse(&strategy.timeframe) else {
                continue;
            };
            let forming = self
                .builders
                .lock()
                .unwrap()
                .get(&tick.symbol)
                .and_then(|b| b.current(tf))
                .map(|b| b.time);
            let Some(forming) = forming else { continue };
            let bars = self
                .bars
                .latest(
                    &tick.symbol,
                    tf,
                    crate::rules::layering::zone_bars_needed(),
                    Some(forming),
                )
                .unwrap_or_default();
            if bars
                .last()
                .is_some_and(|b| b.time + tf.seconds() == forming)
            {
                zone_bars.insert(strategy.id.clone(), bars);
            }
        }
        // "Trail behind the candles" and "close past the average" read the
        // strategy's closed candles the same way, from the stored history.
        let mut candle_bars: std::collections::HashMap<String, (Timeframe, Vec<Bar>)> =
            Default::default();
        for (_, strategy) in &owned {
            let Some(plan) = strategy.exits.as_ref().filter(|e| e.reads_candles()) else {
                continue;
            };
            if candle_bars.contains_key(&strategy.id) {
                continue;
            }
            let Some(tf) = Timeframe::parse(&strategy.timeframe) else {
                continue;
            };
            let forming = self
                .builders
                .lock()
                .unwrap()
                .get(&tick.symbol)
                .and_then(|b| b.current(tf))
                .map(|b| b.time);
            let Some(forming) = forming else { continue };
            let bars = self
                .bars
                .latest(&tick.symbol, tf, plan.candles_needed(), Some(forming))
                .unwrap_or_default();
            if bars
                .last()
                .is_some_and(|b| b.time + tf.seconds() == forming)
            {
                candle_bars.insert(strategy.id.clone(), (tf, bars));
            }
        }
        let (commands, partials, adds, saved) = {
            let mut st = self.rule_state.lock().unwrap();
            if !st.exit_records_loaded {
                if let Ok(Some(raw)) = self.ledger.kv_get(&key) {
                    if let Ok(list) =
                        serde_json::from_str::<Vec<crate::rules::exits::ExitRecord>>(&raw)
                    {
                        st.exit_records = list.into_iter().map(|r| (r.ticket, r)).collect();
                    }
                }
                st.exit_records_loaded = true;
            }
            let before = st.exit_records.len();
            st.exit_records
                .retain(|_, r| snap.positions.iter().any(|p| r.matches(p)));
            let mut dirty = before != st.exit_records.len();
            let mut commands = Vec::new();
            let mut adds: Vec<(i64, usize, BrokerCommand)> = Vec::new();
            let mut partials: Vec<(i64, usize, BrokerCommand)> = Vec::new();
            for (p, strategy) in &owned {
                let Some(plan) = strategy.exits.clone() else {
                    continue;
                };
                // A strategy's later positions on the same symbol and side are
                // its adds ("add with the trade"): the oldest is the root.
                let basket: Vec<&Position> = {
                    let mut b: Vec<&Position> = owned
                        .iter()
                        .filter(|(q, s)| s.id == strategy.id && q.side == p.side)
                        .map(|(q, _)| q)
                        .collect();
                    b.sort_by_key(|q| (q.time_open, q.ticket));
                    b
                };
                if plan.pyramid.is_some()
                    && basket.first().is_some_and(|root| root.ticket != p.ticket)
                {
                    continue;
                }
                if !st.exit_records.get(&p.ticket).is_some_and(|r| r.matches(p)) {
                    // The initial risk is the stop it was placed with; a stop
                    // already at or past the entry gives no risk to measure.
                    let protective = match p.side {
                        Side::Buy => p.sl > 0.0 && p.sl < p.price_open,
                        Side::Sell => p.sl > p.price_open,
                    };
                    if !protective {
                        continue;
                    }
                    let atr = st
                        .strategy_plan_atr
                        .get(&(strategy.tag(), p.symbol.clone()))
                        .copied()
                        .or_else(|| fallback_atr.get(&p.ticket).copied())
                        .unwrap_or(0.0);
                    st.exit_records.insert(
                        p.ticket,
                        crate::rules::exits::ExitRecord {
                            ticket: p.ticket,
                            symbol: p.symbol.clone(),
                            side: p.side,
                            entry: p.price_open,
                            risk: (p.price_open - p.sl).abs(),
                            atr,
                            strategy_id: strategy.id.clone(),
                            plan: plan.clone(),
                            base_volume: p.volume,
                            partials_taken: 0,
                        },
                    );
                    dirty = true;
                }
                // "Take partials": each step once per ticket, shares of the
                // lots it opened with; a share under the broker's smallest lot
                // is passed over quietly. Done steps are kept with the record.
                if !plan.partials.is_empty() {
                    let price = crate::rules::exit_price(p, tick);
                    let rec = st
                        .exit_records
                        .get_mut(&p.ticket)
                        .expect("registered above");
                    if !(rec.base_volume > 0.0) {
                        rec.base_volume = p.volume;
                        dirty = true;
                    }
                    use crate::rules::exits::{PartialStep, partial_due};
                    match partial_due(
                        &plan,
                        rec.partials_taken,
                        &spec,
                        p.side,
                        rec.entry,
                        rec.risk,
                        rec.base_volume,
                        p.volume,
                        price,
                    ) {
                        Some(PartialStep::Skip(step)) => {
                            rec.partials_taken = step + 1;
                            dirty = true;
                        }
                        Some(PartialStep::Close { step, lots, all }) => partials.push((
                            p.ticket,
                            step,
                            BrokerCommand::ClosePosition {
                                ticket: p.ticket,
                                volume: (!all).then_some(lots),
                            },
                        )),
                        None => {}
                    }
                }
                let r = &st.exit_records[&p.ticket];
                // Today's plan (the owner may have changed it), the trade's own risk and ATR.
                let price = crate::rules::exit_price(p, tick);
                let mut stop = p.sl;
                if let Some(sl) = crate::rules::exits::managed_stop(
                    &plan, &spec, p.side, r.entry, r.risk, r.atr, p.sl, price,
                ) {
                    if crate::rules::stop_allowed(&spec, p, tick, sl) {
                        stop = sl;
                    }
                }
                if let Some((tf, bars)) = candle_bars.get(&strategy.id) {
                    if let Some(sl) =
                        crate::rules::exits::channel_stop(&plan, &spec, p.side, bars, stop, price)
                    {
                        if crate::rules::stop_allowed(&spec, p, tick, sl) {
                            stop = sl;
                        }
                    }
                    // Only on a candle that closed after the fill, as the replay does.
                    let after_fill = bars
                        .last()
                        .is_some_and(|b| b.time + tf.seconds() > p.time_open);
                    if after_fill && crate::rules::exits::close_due(&plan, p.side, bars) {
                        tracing::info!(target: "talyon_core::rules", "{}: closed past the {}-candle average", p.ticket, plan.close_past_average);
                        if plan.pyramid.is_some() {
                            for q in &basket {
                                commands.push(BrokerCommand::ClosePosition {
                                    ticket: q.ticket,
                                    volume: None,
                                });
                            }
                        } else {
                            commands.push(BrokerCommand::ClosePosition {
                                ticket: p.ticket,
                                volume: None,
                            });
                        }
                        continue;
                    }
                    if crate::rules::exits::time_exit_due(&plan, p.time_open, tf.seconds(), bars) {
                        tracing::info!(target: "talyon_core::rules", "{}: closed after {} candles", p.ticket, plan.exit_after_bars);
                        // With "add with the trade" the adds go with the root.
                        if plan.pyramid.is_some() {
                            for q in &basket {
                                commands.push(BrokerCommand::ClosePosition {
                                    ticket: q.ticket,
                                    volume: None,
                                });
                            }
                        } else {
                            commands.push(BrokerCommand::ClosePosition {
                                ticket: p.ticket,
                                volume: None,
                            });
                        }
                        continue;
                    }
                }
                if let Some(pyramid) = plan.pyramid.filter(|w| w.lock().is_some()) {
                    // Profit-locked adds: the add carries the stop at which the
                    // whole basket still makes the lock; with no add due the
                    // lock is kept and ratcheted, or the newest add closed when
                    // the lock can no longer be held.
                    use crate::rules::layering::{Basket, Leg, LockAction, hold_lock};
                    let legs: Vec<Leg> = basket
                        .iter()
                        .map(|q| Leg {
                            entry: q.price_open,
                            volume: q.volume,
                        })
                        .collect();
                    let b = Basket {
                        side: p.side,
                        legs: &legs,
                        roots: 1,
                        risk: r.risk,
                        risk_cash: r.risk * p.volume,
                    };
                    match pyramid.plan_add_on(
                        &spec,
                        &b,
                        stop,
                        tick.bid,
                        tick.ask,
                        zone_bars.get(&strategy.id).map(|v| v.as_slice()),
                    ) {
                        Ok(add) => {
                            stop = add.stop;
                            adds.push((
                                p.ticket,
                                legs.len(),
                                BrokerCommand::Market {
                                    symbol: p.symbol.clone(),
                                    side: p.side,
                                    volume: add.volume,
                                    sl: add.stop,
                                    tp: p.tp,
                                    comment: strategy.tag(),
                                },
                            ));
                        }
                        Err(_) => {
                            let stops: Vec<f64> = basket.iter().map(|q| q.sl).collect();
                            match hold_lock(&pyramid, &spec, &b, &stops, tick.bid, tick.ask) {
                                LockAction::Stop(s) => {
                                    if stop <= 0.0 || (s - stop) * p.side.sign() > 0.0 {
                                        stop = s;
                                    }
                                }
                                LockAction::CloseNewestAdd(why) => {
                                    if let Some(newest) =
                                        basket.last().filter(|q| q.ticket != p.ticket)
                                    {
                                        tracing::warn!(target: "talyon_core::rules", "{}: closing add {}: {why}", p.ticket, newest.ticket);
                                        commands.push(BrokerCommand::ClosePosition {
                                            ticket: newest.ticket,
                                            volume: None,
                                        });
                                    }
                                }
                                LockAction::Hold => {}
                            }
                        }
                    }
                } else if let Some(pyramid) = plan.pyramid {
                    let legs: Vec<crate::rules::layering::Leg> = basket
                        .iter()
                        .map(|q| crate::rules::layering::Leg {
                            entry: q.price_open,
                            volume: q.volume,
                        })
                        .collect();
                    if let Some(add) =
                        pyramid.add(&spec, p.side, r.risk, &legs, stop, tick.bid, tick.ask)
                    {
                        stop = add.stop;
                        adds.push((
                            p.ticket,
                            legs.len(),
                            BrokerCommand::Market {
                                symbol: p.symbol.clone(),
                                side: p.side,
                                volume: add.volume,
                                sl: add.stop,
                                tp: p.tp,
                                comment: strategy.tag(),
                            },
                        ));
                    }
                }
                // Every leg of the basket carries the root's stop (never loosened).
                for q in &basket {
                    let tighter =
                        stop > 0.0 && (q.sl <= 0.0 || (stop - q.sl) * q.side.sign() > 0.0);
                    if tighter && crate::rules::stop_allowed(&spec, q, tick, stop) {
                        commands.push(BrokerCommand::ModifyPosition {
                            ticket: q.ticket,
                            sl: stop,
                            tp: q.tp,
                        });
                    }
                }
            }
            (
                commands,
                partials,
                adds,
                dirty.then(|| st.exit_records.values().cloned().collect::<Vec<_>>()),
            )
        };
        if let Some(list) = saved {
            if let Ok(raw) = serde_json::to_string(&list) {
                let _ = self.ledger.kv_set(&key, &raw);
            }
        }
        // Stops first, then adds: one mutation per root and add number, so a
        // retry never places the same add twice.
        let adds: Vec<(String, BrokerCommand)> = adds
            .into_iter()
            .map(|(root, n, c)| {
                (
                    format!("st-add:{}:{root}:{n}", short_hash(&account(&snap))),
                    c,
                )
            })
            .collect();
        // One mutation per ticket and step, so a step is never taken twice.
        let step_id =
            |t: i64, i: usize| format!("st-partial:{}:{t}:{i}", short_hash(&account(&snap)));
        let steps: std::collections::HashMap<String, (i64, usize)> = partials
            .iter()
            .map(|(t, i, _)| (step_id(*t, *i), (*t, *i)))
            .collect();
        let partials: Vec<(String, BrokerCommand)> = partials
            .into_iter()
            .map(|(t, i, c)| (step_id(t, i), c))
            .collect();
        let stops: Vec<(String, BrokerCommand)> = commands
            .into_iter()
            .map(|c| {
                (
                    format!(
                        "st-exit:{}:{}",
                        short_hash(&account(&snap)),
                        short_hash(&c.key())
                    ),
                    c,
                )
            })
            .collect();
        for (base, command) in stops.into_iter().chain(partials).chain(adds) {
            let rule_key = base.clone();
            if !self.rule_state.lock().unwrap().allowed(&rule_key, now_ms()) {
                continue;
            }
            if command.target().is_some()
                && self
                    .ledger
                    .uncertain()
                    .unwrap_or_default()
                    .iter()
                    .any(|(_, raw)| {
                        serde_json::from_str::<BrokerCommand>(raw)
                            .ok()
                            .and_then(|c| c.target())
                            == command.target()
                    })
            {
                continue;
            }
            let id = match self.ledger.mutation_attempt(&base) {
                Ok(id) => id,
                Err(error) => {
                    tracing::warn!(%error, "cannot record strategy exit attempt");
                    continue;
                }
            };
            let done_before =
                self.ledger.mutation_status(&id).ok().flatten().as_deref() == Some("succeeded");
            let ok = done_before || {
                let result = self
                    .mutate_inner(
                        MutateRequest {
                            client_mutation_id: id,
                            command: command.clone(),
                            risk_cash: None,
                        },
                        true,
                        false,
                    )
                    .await;
                let ok = matches!(result, Ok(ref receipt) if receipt.ok);
                let mut state = self.rule_state.lock().unwrap();
                if ok {
                    state.note_success(&rule_key);
                } else {
                    state.note_rejection(&rule_key, now_ms());
                }
                ok
            };
            if let (true, Some(&(ticket, step))) = (ok, steps.get(&base)) {
                // The step is done: kept with the ticket's record, so a restart never takes it again.
                let list = {
                    let mut state = self.rule_state.lock().unwrap();
                    let moved = state
                        .exit_records
                        .get_mut(&ticket)
                        .filter(|r| r.partials_taken <= step)
                        .map(|r| r.partials_taken = step + 1)
                        .is_some();
                    moved.then(|| state.exit_records.values().cloned().collect::<Vec<_>>())
                };
                if let Some(list) = list {
                    if let Ok(raw) = serde_json::to_string(&list) {
                        let _ = self.ledger.kv_set(&key, &raw);
                    }
                }
                if !done_before {
                    self.emit(Event::Warning {
                        message: format!("strategy partial taken on #{ticket} (step {})", step + 1),
                    });
                }
            }
            if done_before {
                continue;
            }
            if let (true, BrokerCommand::ModifyPosition { ticket, sl, tp }) = (ok, &command) {
                if let Some(s) = self.snapshot.write().unwrap().as_mut() {
                    if let Some(p) = s.positions.iter_mut().find(|p| p.ticket == *ticket) {
                        p.sl = *sl;
                        p.tp = *tp;
                    }
                }
            }
        }
    }

    // ---- Smart Reversal Protection (Strategies, Signals, Manual, & Per-Trade) ----

    fn load_reversal_records(
        &self,
        snap: &AccountSnapshot,
    ) -> Result<Vec<ReversalRecord>, EngineError> {
        match self.ledger.kv_get(&reversal_key(snap))? {
            Some(raw) => {
                serde_json::from_str(&raw).map_err(|_| invalid("reversal_guard_record_corrupt"))
            }
            None => Ok(Vec::new()),
        }
    }

    fn save_reversal_records(
        &self,
        snap: &AccountSnapshot,
        records: &[ReversalRecord],
    ) -> Result<(), EngineError> {
        let raw = serde_json::to_string(records).map_err(|e| invalid(e.to_string()))?;
        self.ledger.kv_set(&reversal_key(snap), &raw)?;
        let mut st = self.rule_state.lock().unwrap();
        st.reversal_overrides = records.iter().map(|r| (r.ticket, r.clone())).collect();
        st.reversal_overrides_loaded = true;
        Ok(())
    }

    fn resolve_reversal_guard(
        &self,
        p: &Position,
        settings: &Settings,
        overrides: &std::collections::HashMap<i64, ReversalRecord>,
    ) -> (ReversalGuardRule, String) {
        // 1. Explicit per-trade override wins over everything.
        if let Some(rec) = overrides.get(&p.ticket).filter(|r| r.matches(p)) {
            return (rec.rule.clone(), "trade".into());
        }
        // 2. Strategy-level rule (matches `st:<id>` comment tag).
        if let Some(tag) = p.comment.split('#').next() {
            if let Some(st) = settings.strategies.iter().find(|s| s.tag() == tag) {
                if let Some(rg) = &st.reversal_guard {
                    return (rg.clone(), "strategy".into());
                }
            }
        }
        // 3. Signal channel-level rule (matches basket containing this ticket).
        let channel_id = {
            let sig = self.signals.lock().unwrap();
            sig.baskets
                .iter()
                .rev()
                .find(|b| b.tickets.contains(&p.ticket))
                .map(|b| b.channel_id)
        };
        if let Some(cid) = channel_id {
            if let Some(cfg) = settings.signal_channels.iter().find(|c| c.id == cid) {
                if let Some(rg) = &cfg.reversal_guard {
                    return (rg.clone(), "channel".into());
                }
            }
        }
        // 4. Account-wide default (applies automatically to manual trades and any
        //    strategy/channel without its own override).
        (settings.reversal_guard.clone(), "account".into())
    }

    pub fn trade_reversal_guard_status(&self, ticket: i64) -> TradeReversalGuardStatus {
        let settings = self.settings();
        let snap = self.snapshot();
        let st = self.rule_state.lock().unwrap();
        let rule_override = st.reversal_overrides.get(&ticket).map(|r| r.rule.clone());
        let last_fired_bar_time = st.reversal_fired.get(&ticket).copied().unwrap_or(0);
        let pos = snap.as_ref().and_then(|s| {
            self.ledger
                .strategy_positions(s.login, &s.server, &s.positions)
                .ok()
                .and_then(|ps| ps.into_iter().find(|p| p.ticket == ticket))
                .or_else(|| s.positions.iter().find(|p| p.ticket == ticket).cloned())
        });
        let (effective, source) = match pos {
            Some(ref p) => self.resolve_reversal_guard(p, &settings, &st.reversal_overrides),
            None => match &rule_override {
                Some(r) => (r.clone(), "trade".into()),
                None => (settings.reversal_guard.clone(), "account".into()),
            },
        };
        TradeReversalGuardStatus {
            ticket,
            rule_override,
            effective,
            source,
            last_fired_bar_time,
        }
    }

    /// Turn Smart Reversal Protection ON/OFF or customize it for one open trade at any time.
    pub async fn set_trade_reversal_guard(
        &self,
        ticket: i64,
        rule: ReversalGuardRule,
    ) -> Result<TradeReversalGuardStatus, EngineError> {
        rule.validate().map_err(invalid)?;
        let mut snap = self.transport.snapshot().await?;
        if snap.timestamp_ms == 0 {
            snap.timestamp_ms = now_ms();
        }
        let p = snap
            .positions
            .iter()
            .find(|p| p.ticket == ticket)
            .cloned()
            .ok_or_else(|| invalid("no_such_position"))?;
        let mut records = self.load_reversal_records(&snap)?;
        let risk = records
            .iter()
            .find(|r| r.matches(&p))
            .map(|r| r.risk)
            .filter(|r| *r > 0.0)
            .or_else(|| {
                let st = self.rule_state.lock().unwrap();
                st.exit_records
                    .get(&ticket)
                    .filter(|r| r.matches(&p))
                    .map(|r| r.risk)
                    .or_else(|| {
                        st.trailing_overrides
                            .get(&ticket)
                            .filter(|r| r.matches(&p))
                            .map(|r| r.risk)
                    })
                    .or_else(|| {
                        st.h1_watch
                            .get(&ticket)
                            .filter(|w| w.entry == p.price_open)
                            .map(|w| w.risk)
                    })
                    .or_else(|| st.layer_risk.get(&ticket).copied())
            })
            .filter(|r| *r > 0.0)
            .unwrap_or_else(|| h1_against::watch(&p).map(|w| w.risk).unwrap_or(0.0));
        records.retain(|r| r.ticket != ticket && snap.positions.iter().any(|q| r.matches(q)));
        records.push(ReversalRecord {
            ticket,
            symbol: p.symbol.clone(),
            side: p.side,
            entry: p.price_open,
            risk,
            rule,
        });
        self.save_reversal_records(&snap, &records)?;
        // Allow re-evaluation cleanly after user updates or re-enables the guard on this trade.
        self.rule_state
            .lock()
            .unwrap()
            .reversal_fired
            .remove(&ticket);
        Ok(self.trade_reversal_guard_status(ticket))
    }

    /// Remove a single trade's override so it inherits its strategy, signal channel, or account default.
    pub async fn clear_trade_reversal_guard(
        &self,
        ticket: i64,
    ) -> Result<TradeReversalGuardStatus, EngineError> {
        let mut snap = self.transport.snapshot().await?;
        if snap.timestamp_ms == 0 {
            snap.timestamp_ms = now_ms();
        }
        let mut records = self.load_reversal_records(&snap)?;
        records.retain(|r| r.ticket != ticket && snap.positions.iter().any(|q| r.matches(q)));
        self.save_reversal_records(&snap, &records)?;
        self.rule_state
            .lock()
            .unwrap()
            .reversal_fired
            .remove(&ticket);
        Ok(self.trade_reversal_guard_status(ticket))
    }

    /// Evaluate Smart Reversal Protection on all open positions for `tick.symbol`.
    /// Alert mode fires even when auto-execution is disarmed; broker mutations
    /// (`TightenSl`, `TakePartial`, `AutoClose`) only run while `self.armed()`.
    pub(super) async fn run_reversal_guard(&self, tick: &Tick) {
        let Some(snap) = self
            .snapshot()
            .filter(crate::supervision::transport::complete)
        else {
            return;
        };
        if !snap.positions.iter().any(|p| p.symbol == tick.symbol) {
            return;
        }
        let Some(spec) = snap.specs.get(&tick.symbol).cloned() else {
            return;
        };
        let settings = self.settings();

        // Lazy-load persisted per-trade overrides once per startup.
        {
            let loaded = self.rule_state.lock().unwrap().reversal_overrides_loaded;
            if !loaded {
                if let Ok(list) = self.load_reversal_records(&snap) {
                    let mut st = self.rule_state.lock().unwrap();
                    st.reversal_overrides = list.into_iter().map(|r| (r.ticket, r)).collect();
                    st.reversal_overrides_loaded = true;
                }
            }
        }

        // Fast-path exit when no reversal guard is enabled anywhere.
        let any_enabled = settings.reversal_guard.enabled
            || settings
                .strategies
                .iter()
                .any(|s| s.reversal_guard.as_ref().is_some_and(|r| r.enabled))
            || settings
                .signal_channels
                .iter()
                .any(|c| c.reversal_guard.as_ref().is_some_and(|r| r.enabled))
            || self
                .rule_state
                .lock()
                .unwrap()
                .reversal_overrides
                .values()
                .any(|r| r.rule.enabled);
        if !any_enabled {
            return;
        }

        let positions = self
            .ledger
            .strategy_positions(snap.login, &snap.server, &snap.positions)
            .unwrap_or_else(|_| snap.positions.clone());
        let sym_positions: Vec<Position> = positions
            .into_iter()
            .filter(|p| p.symbol == tick.symbol)
            .collect();
        if sym_positions.is_empty() {
            return;
        }

        let now_s = if tick.time_ms > 0 {
            tick.time_ms / 1000
        } else {
            now_ms() / 1000
        };
        let mut bar_cache: std::collections::HashMap<Timeframe, Vec<Bar>> = Default::default();
        let mut fired_actions: Vec<(Position, ReversalGuardRule, reversal_guard::ReversalTrigger)> =
            Vec::new();

        {
            let mut st = self.rule_state.lock().unwrap();
            for p in &sym_positions {
                let (rule, _src) =
                    self.resolve_reversal_guard(p, &settings, &st.reversal_overrides);
                if !rule.enabled {
                    continue;
                }
                let tf = rule.parsed_tf();
                let bars = bar_cache.entry(tf).or_insert_with(|| {
                    self.bars
                        .latest(&tick.symbol, tf, 20, None)
                        .unwrap_or_default()
                });
                if bars.len() < 2 {
                    continue;
                }
                let risk = st
                    .reversal_overrides
                    .get(&p.ticket)
                    .filter(|r| r.matches(p))
                    .map(|r| r.risk)
                    .filter(|r| *r > 0.0)
                    .or_else(|| {
                        st.exit_records
                            .get(&p.ticket)
                            .filter(|r| r.matches(p))
                            .map(|r| r.risk)
                    })
                    .or_else(|| {
                        st.trailing_overrides
                            .get(&p.ticket)
                            .filter(|r| r.matches(p))
                            .map(|r| r.risk)
                    })
                    .or_else(|| {
                        st.h1_watch
                            .get(&p.ticket)
                            .filter(|w| w.entry == p.price_open)
                            .map(|w| w.risk)
                    })
                    .or_else(|| st.layer_risk.get(&p.ticket).copied())
                    .filter(|r| *r > 0.0)
                    .or_else(|| h1_against::watch(p).map(|w| w.risk))
                    .or_else(|| crate::research::setups::atr(bars, 14).filter(|a| *a > 0.0))
                    .unwrap_or(0.0);
                if !(risk > 0.0) {
                    continue;
                }
                let last_fired = st.reversal_fired.get(&p.ticket).copied().unwrap_or(0);
                if let Some(trig) = reversal_guard::evaluate(
                    &rule,
                    &p.symbol,
                    p.side,
                    p.price_open,
                    risk,
                    p.time_open,
                    last_fired,
                    tick.bid,
                    tick.ask,
                    spec.digits,
                    bars,
                    now_s,
                ) {
                    st.reversal_fired.insert(p.ticket, trig.bar_time);
                    fired_actions.push((p.clone(), rule, trig));
                }
            }
        }

        let armed = self.armed();
        let acct_hash = short_hash(&account(&snap));
        for (p, rule, trig) in fired_actions {
            let action_str = match rule.action {
                ReversalAction::Alert => "alert",
                ReversalAction::TightenSl => "tighten_sl",
                ReversalAction::TakePartial => "take_partial",
                ReversalAction::AutoClose => "auto_close",
            };
            let body = match (rule.action, armed) {
                (ReversalAction::TightenSl, true) => format!(
                    "The trade is +{:.2}R in profit and a {} {} candle just closed. Tightening stop loss to {:.*} to lock in profit.",
                    trig.current_r,
                    trig.pattern,
                    trig.timeframe,
                    spec.digits.min(6) as usize,
                    spec.round_price(trig.tighten_sl)
                ),
                (ReversalAction::TakePartial, true) => format!(
                    "The trade is +{:.2}R in profit and a {} {} candle just closed. Taking {:.0}% partial profit around {:.*} and protecting the rest.",
                    trig.current_r,
                    trig.pattern,
                    trig.timeframe,
                    rule.partial_fraction * 100.0,
                    spec.digits.min(6) as usize,
                    trig.market_price
                ),
                (ReversalAction::AutoClose, true) => format!(
                    "The trade is +{:.2}R in profit and a {} {} candle just closed. Auto-closing at market (~{:.*}) to lock in +{:.2}R.",
                    trig.current_r,
                    trig.pattern,
                    trig.timeframe,
                    spec.digits.min(6) as usize,
                    trig.market_price,
                    trig.current_r
                ),
                _ => trig.body.clone(),
            };
            self.emit(Event::ReversalGuard {
                ticket: p.ticket,
                symbol: p.symbol.clone(),
                side: p.side,
                pattern: trig.pattern.into(),
                timeframe: trig.timeframe.into(),
                current_r: trig.current_r,
                price: trig.market_price,
                action: action_str.into(),
                title: trig.title.clone(),
                body,
            });

            if !armed {
                continue;
            }
            match rule.action {
                ReversalAction::Alert => {}
                ReversalAction::TightenSl => {
                    let sl = spec.round_price(trig.tighten_sl);
                    let tighter = p.sl <= 0.0 || (sl - p.sl) * p.side.sign() > 0.0;
                    if tighter && crate::rules::stop_allowed(&spec, &p, tick, sl) {
                        let id = format!("rev-sl:{acct_hash}:{}:{}", p.ticket, trig.bar_time);
                        let _ = self
                            .mutate_inner(
                                MutateRequest {
                                    client_mutation_id: id,
                                    command: BrokerCommand::ModifyPosition {
                                        ticket: p.ticket,
                                        sl,
                                        tp: p.tp,
                                    },
                                    risk_cash: None,
                                },
                                true,
                                false,
                            )
                            .await;
                    }
                }
                ReversalAction::TakePartial => {
                    let want =
                        crate::execution::floor_volume(p.volume * rule.partial_fraction, &spec);
                    let rem = p.volume - want;
                    let vol = if want >= spec.volume_min && rem + 1e-9 >= spec.volume_min {
                        Some(want)
                    } else {
                        None
                    };
                    let id = format!("rev-part:{acct_hash}:{}:{}", p.ticket, trig.bar_time);
                    let res = self
                        .mutate_inner(
                            MutateRequest {
                                client_mutation_id: id,
                                command: BrokerCommand::ClosePosition {
                                    ticket: p.ticket,
                                    volume: vol,
                                },
                                risk_cash: None,
                            },
                            true,
                            false,
                        )
                        .await;
                    if matches!(res, Ok(ref r) if r.ok) && vol.is_some() {
                        let be = spec.round_price(p.price_open);
                        let needs_be = p.sl <= 0.0 || (be - p.sl) * p.side.sign() > 0.0;
                        if needs_be && crate::rules::stop_allowed(&spec, &p, tick, be) {
                            let be_id =
                                format!("rev-be:{acct_hash}:{}:{}", p.ticket, trig.bar_time);
                            let _ = self
                                .mutate_inner(
                                    MutateRequest {
                                        client_mutation_id: be_id,
                                        command: BrokerCommand::ModifyPosition {
                                            ticket: p.ticket,
                                            sl: be,
                                            tp: p.tp,
                                        },
                                        risk_cash: None,
                                    },
                                    true,
                                    false,
                                )
                                .await;
                        }
                    }
                }
                ReversalAction::AutoClose => {
                    let id = format!("rev-close:{acct_hash}:{}:{}", p.ticket, trig.bar_time);
                    let _ = self
                        .mutate_inner(
                            MutateRequest {
                                client_mutation_id: id,
                                command: BrokerCommand::ClosePosition {
                                    ticket: p.ticket,
                                    volume: None,
                                },
                                risk_cash: None,
                            },
                            true,
                            false,
                        )
                        .await;
                }
            }
        }
    }

    /// Opt-in bar-close AI Dynamic Exit supervision (`NexusExitPolicy` + `select_hybrid_exit_mode`).
    ///
    /// Off by default (`settings.ai_management.enabled == false`). Strictly gated by:
    /// 1. The market's own model has evidence (`crate::evidence`) and this is its own candle
    /// 2. Per-symbol post-settlement `LiveDriftGuard` (`status != DemotedWait`)
    /// 3. Monotonic broker SL safety (never widens or removes a protective stop)
    /// 4. Advisory-only by default unless `allow_broker_mutations && self.armed()`.
    pub(super) async fn run_ai_dynamic_exit(&self, symbol: &str, tf: Timeframe, bar: &Bar) {
        let settings = self.settings();
        let cfg = &settings.ai_management;
        if !cfg.enabled || tf.seconds() < cfg.parsed_min_tf().seconds() {
            return;
        }
        let Some(snap) = self
            .snapshot()
            .filter(crate::supervision::transport::complete)
        else {
            return;
        };
        let sym_positions: Vec<Position> = snap
            .positions
            .iter()
            .filter(|p| p.symbol == symbol)
            .cloned()
            .collect();
        if sym_positions.is_empty() {
            return;
        }
        let Some(spec) = snap.specs.get(symbol).cloned() else {
            return;
        };

        let norm_sym = crate::market_models::normalize_symbol(symbol);
        // Gate 1: Live post-settlement drift breaker.
        let drift = self.drift_report_for(&norm_sym);
        if drift.status == crate::portfolio_risk::DriftStatus::DemotedWait {
            return;
        }
        // Gate 2: the market's own model must have evidence, on candles of this length.
        let models_dir = crate::market_models::resolve_models_dir();
        let Some(mm) = crate::market_models::load_per_market_model(&models_dir, &norm_sym) else {
            return;
        };
        if !ai_exit_allowed(&mm, tf) {
            return;
        }

        let tick_opt = snap.quotes.get(symbol).cloned();
        let spread = tick_opt
            .as_ref()
            .filter(|q| q.ask >= q.bid && q.bid > 0.0)
            .map(|q| q.ask - q.bid)
            .unwrap_or(0.0);
        let acct_hash = short_hash(&account(&snap));
        let armed = self.armed();

        for p in sym_positions {
            let (already_fired, partial_taken, recorded_risk) = {
                let st = self.rule_state.lock().unwrap();
                let fired = st.ai_exit_fired.get(&p.ticket).copied().unwrap_or(0) >= bar.time;
                let partial = st.ai_exit_partial_done.contains(&p.ticket);
                let risk = st.layer_risk.get(&p.ticket).copied().unwrap_or(0.0);
                (fired, partial, risk)
            };
            if already_fired {
                continue;
            }
            let initial_risk = if recorded_risk > 0.0 {
                recorded_risk
            } else if p.sl > 0.0 && (p.price_open - p.sl) * p.side.sign() > 0.0 {
                (p.price_open - p.sl).abs()
            } else {
                (bar.high - bar.low).max(spec.point * 10.0)
            };
            if !(initial_risk > 0.0) {
                continue;
            }
            let current_price = tick_opt
                .as_ref()
                .map(|q| if p.side == Side::Buy { q.bid } else { q.ask })
                .filter(|v| *v > 0.0)
                .unwrap_or(bar.close);
            let elapsed_s = (bar.time - p.time_open).max(0);
            let bars_held = ((elapsed_s / tf.seconds().max(60)) as usize).max(1);
            let raw_r = ((current_price - p.price_open) * p.side.sign()) / initial_risk;

            let pos_state = crate::nexus_exit::OpenPositionState {
                is_long: p.side == Side::Buy,
                entry_price: p.price_open,
                current_price,
                stop_loss: p.sl,
                take_profit: p.tp,
                initial_risk,
                bar_scale: (bar.high - bar.low).max(initial_risk * 0.5),
                bars_held,
                max_horizon_bars: 24,
                max_favorable_r: raw_r.max(0.0),
                max_adverse_r: raw_r.min(0.0),
                entry_prob: mm.gate_prob.clamp(0.45, 0.70),
                current_spread: spread,
                l2_toxicity: 0.0,
                l2_lean: 0.0,
                lots: p.volume,
                lot_step: spec.volume_step.max(0.01),
                partial_taken,
            };

            let exit_mode = crate::portfolio_risk::select_hybrid_exit_mode(
                snap.equity,
                p.volume,
                spec.volume_step.max(0.01),
                &p.symbol,
            );
            let Ok(dec) = self.evaluate_open_trade_ai(symbol, tf, &pos_state).await else {
                continue;
            };
            {
                let mut st = self.rule_state.lock().unwrap();
                st.ai_exit_fired.insert(p.ticket, bar.time);
            }

            if matches!(dec.action, crate::nexus_exit::ExitAction::Hold) {
                continue;
            }
            // Respect the selected hybrid exit mode (e.g. CryptoCleanTpAndRegimeFlip avoids tight BE
            // stop-hunting, keeping only regime-flip exits & runner extensions).
            if exit_mode == crate::portfolio_risk::HybridExitMode::CryptoCleanTpAndRegimeFlip
                && matches!(
                    dec.action,
                    crate::nexus_exit::ExitAction::TightenStop { .. }
                        | crate::nexus_exit::ExitAction::PartialTakeProfit { .. }
                )
            {
                continue;
            }

            self.emit(Event::Warning {
                message: format!(
                    "AI exit ({exit_mode:?}) #{} {}: {:?} — {}",
                    p.ticket, p.symbol, dec.action, dec.reason
                ),
            });

            if !cfg.allow_broker_mutations || !armed {
                continue;
            }

            let is_tighter_sl = |new_sl: f64| -> bool {
                new_sl > 0.0
                    && (p.sl <= 0.0 || (new_sl - p.sl) * p.side.sign() > 0.0)
                    && tick_opt
                        .as_ref()
                        .is_none_or(|t| crate::rules::stop_allowed(&spec, &p, t, new_sl))
            };

            match dec.action {
                crate::nexus_exit::ExitAction::Hold => {}
                crate::nexus_exit::ExitAction::ExitNow
                | crate::nexus_exit::ExitAction::TakeProfitNow => {
                    let id = format!("ai-close:{acct_hash}:{}:{}", p.ticket, bar.time);
                    let _ = self
                        .mutate_inner(
                            MutateRequest {
                                client_mutation_id: id,
                                command: BrokerCommand::ClosePosition {
                                    ticket: p.ticket,
                                    volume: None,
                                },
                                risk_cash: None,
                            },
                            true,
                            false,
                        )
                        .await;
                }
                crate::nexus_exit::ExitAction::TightenStop { new_sl } => {
                    let sl = spec.round_price(new_sl);
                    if is_tighter_sl(sl) {
                        let id = format!("ai-sl:{acct_hash}:{}:{}", p.ticket, bar.time);
                        let _ = self
                            .mutate_inner(
                                MutateRequest {
                                    client_mutation_id: id,
                                    command: BrokerCommand::ModifyPosition {
                                        ticket: p.ticket,
                                        sl,
                                        tp: p.tp,
                                    },
                                    risk_cash: None,
                                },
                                true,
                                false,
                            )
                            .await;
                    }
                }
                crate::nexus_exit::ExitAction::PartialTakeProfit { close_frac, new_sl } => {
                    let want = crate::execution::floor_volume(p.volume * close_frac, &spec);
                    let rem = p.volume - want;
                    if want >= spec.volume_min && rem + 1e-9 >= spec.volume_min {
                        let id = format!("ai-part:{acct_hash}:{}:{}", p.ticket, bar.time);
                        let res = self
                            .mutate_inner(
                                MutateRequest {
                                    client_mutation_id: id,
                                    command: BrokerCommand::ClosePosition {
                                        ticket: p.ticket,
                                        volume: Some(want),
                                    },
                                    risk_cash: None,
                                },
                                true,
                                false,
                            )
                            .await;
                        if matches!(res, Ok(ref r) if r.ok) {
                            self.rule_state
                                .lock()
                                .unwrap()
                                .ai_exit_partial_done
                                .insert(p.ticket);
                            let sl = spec.round_price(new_sl);
                            if is_tighter_sl(sl) {
                                let be_id = format!("ai-be:{acct_hash}:{}:{}", p.ticket, bar.time);
                                let _ = self
                                    .mutate_inner(
                                        MutateRequest {
                                            client_mutation_id: be_id,
                                            command: BrokerCommand::ModifyPosition {
                                                ticket: p.ticket,
                                                sl,
                                                tp: p.tp,
                                            },
                                            risk_cash: None,
                                        },
                                        true,
                                        false,
                                    )
                                    .await;
                            }
                        }
                    }
                }
                crate::nexus_exit::ExitAction::ExtendRunner { new_sl, new_tp } => {
                    let sl = {
                        let cand = spec.round_price(new_sl);
                        if is_tighter_sl(cand) { cand } else { p.sl }
                    };
                    let tp = {
                        let cand = spec.round_price(new_tp);
                        let extends = p.tp <= 0.0 || (cand - p.tp) * p.side.sign() > 0.0;
                        if cand > 0.0 && extends { cand } else { p.tp }
                    };
                    if (sl - p.sl).abs() > 1e-9 || (tp - p.tp).abs() > 1e-9 {
                        let id = format!("ai-run:{acct_hash}:{}:{}", p.ticket, bar.time);
                        let _ = self
                            .mutate_inner(
                                MutateRequest {
                                    client_mutation_id: id,
                                    command: BrokerCommand::ModifyPosition {
                                        ticket: p.ticket,
                                        sl,
                                        tp,
                                    },
                                    risk_cash: None,
                                },
                                true,
                                false,
                            )
                            .await;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "trade_management_tests.rs"]
mod tests;
