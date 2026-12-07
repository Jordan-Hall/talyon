//! Mobile management of EXISTING trades. Never creates an entry or arms an account.
use super::*;
use crate::rules::strategy::Entry;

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
    fn position(p: &Position) -> Self {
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
    fn order(o: &Order) -> Self {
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
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum MobileAction {
    Edit {
        sl: f64,
        tp: f64,
        #[serde(default)]
        entry: Option<f64>,
    },
    Breakeven {
        price: f64,
    },
    BreakevenDefault {
        trigger: crate::settings::Trigger,
        lock_pips: f64,
    },
    Partial {
        volume: f64,
    },
    Close,
    Cancel,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MobileTradeRequest {
    pub mutation_id: String,
    pub account: MobileAccount,
    pub ticket: i64,
    pub expected: TradeVersion,
    pub operation: MobileAction,
}
fn invalid(reason: &str) -> EngineError {
    EngineError::Invalid(reason.into())
}
fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0
}
fn on_grid(value: f64, step: f64) -> bool {
    positive(step) && value.is_finite() && ((value / step) - (value / step).round()).abs() < 1e-7
}
fn breakeven_price(entry: f64, tick: f64, side: Side) -> f64 {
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
fn command(r: &MobileTradeRequest) -> Result<BrokerCommand, EngineError> {
    if r.ticket <= 0
        || r.mutation_id.len() > 128
        || !r.mutation_id.starts_with("mobile:")
        || uuid::Uuid::parse_str(&r.mutation_id[7..]).is_err()
    {
        return Err(invalid("invalid_mobile_mutation_identity"));
    }
    let pending = pending_kind(&r.expected.direction).is_some();
    if !pending && !matches!(r.expected.direction.as_str(), "buy" | "sell") {
        return Err(invalid("unknown_trade_direction"));
    }
    Ok(match r.operation {
        MobileAction::Edit { sl, tp, entry } => {
            if !sl.is_finite() || sl < 0.0 || !tp.is_finite() || tp < 0.0 {
                return Err(invalid("invalid_stop_or_target"));
            }
            if pending {
                let price = entry.unwrap_or(r.expected.entry);
                if !positive(price) {
                    return Err(invalid("invalid_entry_price"));
                }
                BrokerCommand::ModifyOrder {
                    ticket: r.ticket,
                    price,
                    sl,
                    tp,
                }
            } else {
                if entry.is_some() {
                    return Err(invalid("filled_entry_price_is_immutable"));
                }
                // MT5 reads 0 as "remove". A filled position never loses its
                // stop or target from the phone: a stale screen or a fat
                // finger must not leave a live trade unprotected at the
                // broker (the desk's standing rule is SL/TP always at the
                // broker). Use close instead.
                if sl == 0.0 || tp == 0.0 {
                    return Err(invalid("filled_position_keeps_stop_and_target"));
                }
                BrokerCommand::ModifyPosition {
                    ticket: r.ticket,
                    sl,
                    tp,
                }
            }
        }
        MobileAction::Breakeven { price } => {
            if pending || !positive(price) {
                return Err(invalid("breakeven_requires_an_open_position"));
            }
            BrokerCommand::ModifyPosition {
                ticket: r.ticket,
                sl: price,
                tp: r.expected.tp,
            }
        }
        MobileAction::BreakevenDefault { .. } => {
            return Err(invalid("scheduled_breakeven_is_not_a_broker_command"));
        }
        MobileAction::Partial { volume } => {
            if pending || !positive(volume) {
                return Err(invalid("partial_requires_positive_position_volume"));
            }
            BrokerCommand::ClosePosition {
                ticket: r.ticket,
                volume: Some(volume),
            }
        }
        MobileAction::Close => {
            if pending {
                return Err(invalid("use_cancel_for_pending_orders"));
            }
            BrokerCommand::ClosePosition {
                ticket: r.ticket,
                volume: None,
            }
        }
        MobileAction::Cancel => {
            if !pending {
                return Err(invalid("use_close_for_open_positions"));
            }
            BrokerCommand::CancelOrder { ticket: r.ticket }
        }
    })
}

fn validate_change(
    r: &MobileTradeRequest,
    snap: &AccountSnapshot,
    settings: &Settings,
    now: i64,
) -> Result<(), EngineError> {
    if MobileAccount::from(snap) != r.account {
        return Err(invalid("account_changed_refresh_required"));
    }
    let age = now.saturating_sub(snap.timestamp_ms);
    if snap.timestamp_ms <= 0 || age < -5000 || age > settings.max_stale_ms as i64 {
        return Err(EngineError::Stale(age));
    }
    let kind = pending_kind(&r.expected.direction);
    let actual = if kind.is_some() {
        TradeVersion::order(
            snap.order(r.ticket)
                .ok_or_else(|| invalid("pending_order_missing_or_already_filled"))?,
        )
    } else {
        TradeVersion::position(
            snap.position(r.ticket)
                .ok_or_else(|| invalid("position_already_closed"))?,
        )
    };
    // Quote/P&L changes are fine. Changed entry/size/protection requires a new review.
    if !actual.same(&r.expected) {
        return Err(invalid("trade_changed_refresh_and_review"));
    }
    if let MobileAction::BreakevenDefault { trigger, lock_pips } = r.operation {
        if kind.is_some() {
            return Err(invalid("breakeven_requires_an_open_position"));
        }
        let position = snap
            .position(r.ticket)
            .ok_or_else(|| invalid("position_already_closed"))?;
        if settings
            .strategies
            .iter()
            .filter(|s| s.owns_management_under(settings.strategies_use_account_management))
            .any(|s| position.comment.split('#').next() == Some(s.tag().as_str()))
        {
            return Err(invalid("strategy_owns_position_management"));
        }
        let rule = &settings.rules_for(&actual.symbol).breakeven;
        if !trigger.value().is_finite()
            || trigger.value() < 0.0
            || !lock_pips.is_finite()
            || lock_pips < 0.0
            || trigger != rule.trigger
            || lock_pips != rule.lock_pips
        {
            return Err(invalid("breakeven_default_changed_refresh_and_review"));
        }
        return Ok(());
    }
    if matches!(r.operation, MobileAction::Close | MobileAction::Cancel) {
        return Ok(());
    }
    let spec = snap
        .specs
        .get(&actual.symbol)
        .ok_or_else(|| invalid("missing_broker_symbol_spec"))?;
    crate::execution::validate_spec(spec).map_err(EngineError::Invalid)?;
    if let MobileAction::Partial { volume } = r.operation {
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
    if quote.time_ms <= 0 || quote_age < -5000 || quote_age > settings.max_quote_age_ms as i64 {
        return Err(EngineError::StaleQuote(quote_age));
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
    let (sl, tp, entry) = match r.operation {
        MobileAction::Edit { sl, tp, entry } => (sl, tp, entry.unwrap_or(actual.entry)),
        MobileAction::Breakeven { price } => {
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

#[derive(Debug, Clone, Serialize)]
pub struct OverrideStrategy {
    pub id: String,
    pub name: String,
    pub strategy_enabled: bool,
    pub enabled: bool,
    pub eligible: bool,
    pub threshold_cash: f64,
    pub currency: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct OverrideStatus {
    pub account: MobileAccount,
    pub equity: f64,
    pub strategies: Vec<OverrideStrategy>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverrideRequest {
    pub account: MobileAccount,
    pub strategy_id: String,
    pub enabled: bool,
    pub expected_enabled: bool,
    pub acknowledge: bool,
}
impl Engine {
    /// The snapshot's positions with their strategy owner restored by ticket
    /// (3.11): a partial close blanks the broker comment, and a strategy that
    /// manages its own exits must still be recognised.
    fn owned_by_ticket(&self, snap: &mut AccountSnapshot) -> Result<(), EngineError> {
        snap.positions =
            self.ledger
                .strategy_positions(snap.login, &snap.server, &snap.positions)?;
        Ok(())
    }

    pub fn low_account_override_status(&self) -> Result<OverrideStatus, EngineError> {
        let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
        let strategies = self
            .settings()
            .strategies
            .into_iter()
            .filter_map(|st| {
                let Entry::Deterministic { small_account, .. } = st.entry else {
                    return None;
                };
                Some(OverrideStrategy {
                    id: st.id,
                    name: st.name,
                    strategy_enabled: st.enabled,
                    enabled: small_account.enabled,
                    eligible: small_account.active(&snap),
                    threshold_cash: small_account.threshold_cash,
                    currency: small_account.currency,
                })
            })
            .collect();
        Ok(OverrideStatus {
            account: MobileAccount::from(&snap),
            equity: snap.equity,
            strategies,
        })
    }
    pub async fn set_low_account_override(
        &self,
        request: OverrideRequest,
    ) -> Result<OverrideStatus, EngineError> {
        let _serial = self.dispatch_lock.lock().await;
        if request.enabled && !request.acknowledge {
            return Err(invalid("acknowledge_low_account_risk"));
        }
        let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
        if MobileAccount::from(&snap) != request.account {
            return Err(invalid("account_changed_refresh_required"));
        }
        // Patch the live settings under one lock. A typed mobile round trip of
        // all settings would otherwise drop unknown provider-channel fields.
        {
            let mut settings = self.settings.write().unwrap();
            let mut next = settings.clone();
            let st = next
                .strategies
                .iter_mut()
                .find(|s| s.id == request.strategy_id)
                .ok_or_else(|| invalid("strategy_not_found"))?;
            let Entry::Deterministic { small_account, .. } = &mut st.entry else {
                return Err(invalid("override_requires_deterministic_strategy"));
            };
            if small_account.enabled != request.expected_enabled
                && small_account.enabled != request.enabled
            {
                return Err(invalid("override_changed_refresh_required"));
            }
            small_account.enabled = request.enabled;
            small_account.validate().map_err(EngineError::Invalid)?;
            // st.enabled, threshold/currency, daily target, channels and arm state
            // are deliberately untouched. Equity changes never write this switch.
            let serialized =
                serde_json::to_string(&next).map_err(|e| EngineError::Invalid(e.to_string()))?;
            self.ledger.kv_set("settings", &serialized)?;
            *settings = next;
        }
        self.low_account_override_status()
    }
    pub async fn mobile_trade_action(
        &self,
        request: MobileTradeRequest,
    ) -> Result<BrokerResult, EngineError> {
        if matches!(request.operation, MobileAction::BreakevenDefault { .. }) {
            return self.schedule_mobile_breakeven(request).await;
        }
        let cmd = command(&request)?;
        let _serial = self.dispatch_lock.lock().await;
        self.require_writable()?;
        let cached = self.snapshot().ok_or(EngineError::Stale(-1))?;
        if MobileAccount::from(&cached) != request.account {
            return Err(invalid("account_changed_refresh_required"));
        }
        let payload =
            serde_json::to_string(&cmd).map_err(|e| EngineError::Invalid(e.to_string()))?;
        // Bind ID to the whole reviewed intent, not just a broker command. An
        // identical ticket on another account must never replay this operation.
        let key = format!("mobile-intent:{}", request.mutation_id);
        let intent =
            serde_json::to_value(&request).map_err(|e| EngineError::Invalid(e.to_string()))?;
        if let Some(old) = self.ledger.kv_get(&key)? {
            let previous: serde_json::Value = serde_json::from_str(&old)
                .map_err(|_| invalid("mobile_intent_corrupt_do_not_resend"))?;
            if previous != intent {
                return Err(invalid("mobile_mutation_payload_conflict"));
            }
        }
        if let Some(receipt) = self
            .ledger
            .mutation_receipt(&request.mutation_id, &payload)?
        {
            return Ok(receipt);
        }
        if self.ledger.mutation_status(&request.mutation_id)?.is_some() {
            return Err(EngineError::Uncertain(request.mutation_id));
        }
        for (id, raw) in self.ledger.uncertain()? {
            if let Ok(previous) = serde_json::from_str::<BrokerCommand>(&raw) {
                let ticket = match previous {
                    BrokerCommand::ModifyPosition { ticket, .. }
                    | BrokerCommand::ModifyOrder { ticket, .. }
                    | BrokerCommand::ClosePosition { ticket, .. }
                    | BrokerCommand::CancelOrder { ticket } => Some(ticket),
                    _ => None,
                };
                if ticket == Some(request.ticket) {
                    return Err(EngineError::Uncertain(id));
                }
            }
        }
        let mut fresh = self.transport.snapshot().await?;
        if fresh.timestamp_ms == 0 {
            fresh.timestamp_ms = now_ms();
        }
        self.owned_by_ticket(&mut fresh)?;
        validate_change(&request, &fresh, &self.settings(), now_ms())?;
        self.ledger.kv_set(&key, &intent.to_string())?;
        self.mutate_locked(
            MutateRequest {
                client_mutation_id: request.mutation_id,
                command: cmd,
                risk_cash: None,
            },
            false,
            false,
        )
        .await
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ScheduledBreakeven {
    ticket: i64,
    symbol: String,
    direction: String,
    entry: f64,
    rule: crate::settings::BreakevenRule,
}
impl ScheduledBreakeven {
    fn matches(&self, p: &Position) -> bool {
        self.ticket == p.ticket
            && self.symbol == p.symbol
            && self.entry == p.price_open
            && self.direction == if p.side == Side::Buy { "buy" } else { "sell" }
    }
}
fn schedule_key(snap: &AccountSnapshot) -> String {
    format!(
        "mobile-breakeven:{}",
        serde_json::to_string(&MobileAccount::from(snap)).expect("account serializes")
    )
}
impl Engine {
    /// Called after an authoritative book refresh, including the first after restart.
    pub(super) fn restore_mobile_breakeven(&self, snap: &AccountSnapshot) {
        // Only refresh_snapshot's validated, complete book may prune schedules.
        if !crate::supervision::transport::complete(snap) || snap.timestamp_ms <= 0 {
            return;
        }
        let key = schedule_key(snap);
        let loaded = match self.ledger.kv_get(&key) {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!(%error, "cannot restore scheduled breakeven");
                return;
            }
        };
        let mut schedules: Vec<ScheduledBreakeven> = match loaded.as_deref() {
            Some(raw) => match serde_json::from_str(raw) {
                Ok(value) => value,
                Err(error) => {
                    tracing::warn!(%error, "invalid scheduled breakeven record; keeping current state");
                    return;
                }
            },
            None => vec![],
        };
        let before = schedules.len();
        schedules.retain(|s| snap.positions.iter().any(|p| s.matches(p)));
        let mut state = self.rule_state.lock().unwrap();
        state.breakeven_overrides = schedules
            .iter()
            .map(|s| (s.ticket, s.rule.clone()))
            .collect();
        drop(state);
        if before != schedules.len() {
            if let Ok(raw) = serde_json::to_string(&schedules) {
                let _ = self.ledger.kv_set(&key, &raw);
            }
        }
    }
    /// Run only the owner's per-ticket schedule. Its command identity is not a
    /// generic house rule, so provider ownership cannot silently discard it.
    pub(super) async fn run_mobile_breakeven(&self, tick: &Tick) {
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
        let rules = crate::settings::SymbolRules::default();
        let commands = {
            let state = self.rule_state.lock().unwrap();
            crate::rules::breakeven::scheduled_breakeven(&RuleContext {
                spec,
                rules: &rules,
                tick,
                positions: &snap.positions,
                orders: &snap.orders,
                levels: &[],
                state: &state,
                daily: None,
                daily_rule: Default::default(),
            })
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
                "mobile-be:{}:{}",
                short_hash(&schedule_key(&snap)),
                short_hash(&key)
            );
            let id = match self.ledger.mutation_attempt(&base) {
                Ok(id) => id,
                Err(error) => {
                    tracing::warn!(%error, "cannot record scheduled breakeven attempt");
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
                        command,
                        risk_cash: None,
                    },
                    true,
                    false,
                )
                .await;
            let mut state = self.rule_state.lock().unwrap();
            if matches!(result, Ok(ref receipt) if receipt.ok) {
                state.note_success(&key);
            } else {
                state.note_rejection(&key, now_ms());
            }
        }
    }
    pub fn mobile_breakeven_status(&self, ticket: i64) -> Option<crate::settings::BreakevenRule> {
        self.rule_state
            .lock()
            .unwrap()
            .breakeven_overrides
            .get(&ticket)
            .cloned()
    }
    async fn schedule_mobile_breakeven(
        &self,
        request: MobileTradeRequest,
    ) -> Result<BrokerResult, EngineError> {
        if request.ticket <= 0
            || request.mutation_id.len() > 128
            || !request.mutation_id.starts_with("mobile:")
            || uuid::Uuid::parse_str(&request.mutation_id[7..]).is_err()
        {
            return Err(invalid("invalid_mobile_mutation_identity"));
        }
        let MobileAction::BreakevenDefault { trigger, lock_pips } = request.operation else {
            unreachable!()
        };
        let _serial = self.dispatch_lock.lock().await;
        self.require_writable()?;
        let cached = self.snapshot().ok_or(EngineError::Stale(-1))?;
        if MobileAccount::from(&cached) != request.account {
            return Err(invalid("account_changed_refresh_required"));
        }
        let intent_key = format!("mobile-intent:{}", request.mutation_id);
        let intent = serde_json::to_value(&request).map_err(|e| invalid(&e.to_string()))?;
        if let Some(raw) = self.ledger.kv_get(&intent_key)? {
            let old: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|_| invalid("mobile_intent_corrupt_do_not_resend"))?;
            if old != intent {
                return Err(invalid("mobile_mutation_payload_conflict"));
            }
        }
        let receipt_key = format!("mobile-scheduled:{}", request.mutation_id);
        if self.ledger.kv_get(&receipt_key)?.is_some() {
            return Ok(BrokerResult {
                ok: true,
                position: Some(request.ticket),
                ..Default::default()
            });
        }
        let mut snap = self.transport.snapshot().await?;
        if snap.timestamp_ms == 0 {
            snap.timestamp_ms = now_ms();
        }
        self.owned_by_ticket(&mut snap)?;
        validate_change(&request, &snap, &self.settings(), now_ms())?;
        let key = schedule_key(&snap);
        let mut schedules: Vec<ScheduledBreakeven> = match self.ledger.kv_get(&key)? {
            Some(raw) => {
                serde_json::from_str(&raw).map_err(|_| invalid("breakeven_schedule_corrupt"))?
            }
            None => vec![],
        };
        schedules
            .retain(|s| s.ticket != request.ticket && snap.positions.iter().any(|p| s.matches(p)));
        schedules.push(ScheduledBreakeven {
            ticket: request.ticket,
            symbol: request.expected.symbol.clone(),
            direction: request.expected.direction.clone(),
            entry: request.expected.entry,
            rule: crate::settings::BreakevenRule {
                enabled: true,
                trigger,
                lock_pips,
            },
        });
        self.ledger.kv_set(&intent_key, &intent.to_string())?;
        self.ledger.kv_set(
            &key,
            &serde_json::to_string(&schedules).map_err(|e| invalid(&e.to_string()))?,
        )?;
        self.ledger.kv_set(&receipt_key, "accepted")?;
        self.restore_mobile_breakeven(&snap);
        self.rule_state
            .lock()
            .unwrap()
            .be_done
            .remove(&request.ticket);
        Ok(BrokerResult {
            ok: true,
            position: Some(request.ticket),
            ..Default::default()
        })
    }
}

#[cfg(test)]
#[path = "mobile_trades_tests.rs"]
mod tests;
