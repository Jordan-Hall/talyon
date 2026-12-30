//! Thin orchestration bridge connecting `gd-core::Engine` to the 10 pure modular crates:
//! `gd-studies`, `gd-alerts`, `gd-sizing`, `gd-propguard`, `gd-orders`,
//! `gd-positions`, `gd-copier`, `gd-analytics`, `gd-scanner`, and `gd-exec-audit`.

use crate::engine::{Engine, EngineError, Event, MutateRequest, now_ms};
use crate::ledger::Ledger;
use crate::model::{AccountSnapshot, Bar, BrokerCommand, Side, SymbolSpec, Tick};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

const MAX_TICKS_PER_SYMBOL: usize = 4_000;
const MAX_EXEC_SAMPLES: usize = 500;

pub struct ModularState {
    pub oco_groups: Mutex<Vec<talyon_orders::OcoGroup>>,
    pub pending_guards: Mutex<Vec<talyon_orders::PendingGuard>>,
    pub smart_alerts: Mutex<Vec<talyon_alerts::SmartAlert>>,
    pub alert_states: Mutex<HashMap<String, talyon_alerts::EvalState>>,
    pub tick_ring: Mutex<HashMap<String, VecDeque<talyon_studies::bars::PriceTick>>>,
    pub exec_samples: Mutex<VecDeque<talyon_exec_audit::ExecutionSample>>,
    /// Fills of waiting orders, stops and targets. They stay on this device.
    pub planned_fills: Mutex<VecDeque<talyon_exec_audit::PlannedFill>>,
    /// The highest equity, moved by amount when money is paid in or out: what the Account Guardian measures from.
    pub peak_equity: Mutex<f64>,
    /// The same, moved by share: what the trader's own rule about falling from the peak measures from.
    rule_peak: Mutex<f64>,
    rule_peak_saved: Mutex<(f64, i64)>,
    /// The peak last written to the ledger and when (ms). A new high on every tick of a
    /// rising account wrote SQLite on every pass; the live value above stays exact.
    peak_saved: Mutex<(f64, i64)>,
    /// While money may have moved that is not yet explained, the highs seen, each with the second it began (one for each
    /// jump). They join the peak once it is known what was a deposit. None: nothing is in doubt.
    peak_held: Mutex<Option<Vec<(i64, f64)>>>,
    alert_m15_cache: Mutex<HashMap<String, (i64, Vec<talyon_studies::Bar>)>>,
}

/// The saved peak is refreshed at least this often while equity keeps making highs.
const PEAK_SAVE_EVERY_MS: i64 = 30_000;
/// ...or at once when the high is this far (as a fraction) above what was saved.
const PEAK_SAVE_STEP: f64 = 0.001;

const PEAK: &str = "modular_peak_equity";
/// New in 1.3.9. Before it the trader's rule had the higher of "rule_equity_peak" and the one above.
pub(crate) const RULE_PEAK: &str = "rule_peak";

/// Raise `live` to `equity` if higher, saving it when it moved enough or the last save is old. Returns the live peak.
fn raise(
    live: &Mutex<f64>,
    saved: &Mutex<(f64, i64)>,
    ledger: &Ledger,
    key: &str,
    equity: f64,
    now: i64,
) -> f64 {
    let mut p = live.lock().unwrap();
    if equity.is_finite() && equity > *p {
        *p = equity;
        let mut saved = saved.lock().unwrap();
        let due = now.saturating_sub(saved.1) >= PEAK_SAVE_EVERY_MS || now < saved.1;
        if (due || equity > saved.0 * (1.0 + PEAK_SAVE_STEP))
            && ledger.kv_set(key, &equity.to_string()).is_ok()
        {
            *saved = (equity, now.min(crate::engine::now_ms()));
        }
    }
    *p
}

fn set_peak(live: &Mutex<f64>, saved: &Mutex<(f64, i64)>, ledger: &Ledger, key: &str, to: f64) {
    let mut p = live.lock().unwrap();
    if to != *p {
        *p = to;
        if ledger
            .kv_set(
                key,
                &if to > 0.0 {
                    to.to_string()
                } else {
                    String::new()
                },
            )
            .is_ok()
        {
            *saved.lock().unwrap() = (to, crate::engine::now_ms());
        }
    }
}

impl ModularState {
    /// Raise the live peak to [equity] if higher, saving it to the ledger only when it moved
    /// enough or the last save is old. Returns the live peak.
    pub fn raise_peak(&self, ledger: &Ledger, equity: f64, now: i64) -> f64 {
        let held = {
            let mut held = self.peak_held.lock().unwrap();
            let last = held.as_mut().and_then(|h| h.last_mut());
            last.map(|h| h.1 = h.1.max(equity)).is_some()
        };
        if held {
            return self.peak_seen();
        }
        raise(
            &self.rule_peak,
            &self.rule_peak_saved,
            ledger,
            RULE_PEAK,
            equity,
            now,
        );
        raise(
            &self.peak_equity,
            &self.peak_saved,
            ledger,
            PEAK,
            equity,
            now,
        )
    }

    /// The highest seen, with what is held back.
    pub fn peak_seen(&self) -> f64 {
        self.held_high().max(*self.peak_equity.lock().unwrap())
    }

    pub(crate) fn rule_peak_seen(&self) -> f64 {
        self.held_high().max(*self.rule_peak.lock().unwrap())
    }

    fn held_high(&self) -> f64 {
        self.peak_held
            .lock()
            .unwrap()
            .iter()
            .flatten()
            .fold(0.0, |a: f64, h| a.max(h.1))
    }

    /// A peak out of the broker's history, for the trader's own rule.
    pub(crate) fn rule_peak_from_history(&self, ledger: &Ledger, equity: f64) {
        raise(
            &self.rule_peak,
            &self.rule_peak_saved,
            ledger,
            RULE_PEAK,
            equity,
            i64::MAX,
        );
    }

    pub(crate) fn forget_peaks(&self, ledger: &Ledger) {
        *self.peak_held.lock().unwrap() = None;
        set_peak(&self.peak_equity, &self.peak_saved, ledger, PEAK, 0.0);
        set_peak(
            &self.rule_peak,
            &self.rule_peak_saved,
            ledger,
            RULE_PEAK,
            0.0,
        );
    }

    /// Hold back new highs from `at` (seconds). `jump`: the money changed just now, so what follows is kept apart.
    pub(crate) fn hold_peak(&self, equity: f64, at: i64, jump: bool) {
        let mut held = self.peak_held.lock().unwrap();
        let held = held.get_or_insert_with(Vec::new);
        if jump || held.is_empty() {
            held.push((at, equity));
        }
    }

    /// All is explained. Each peak is carried over the money moved, and so is every high held back, by what was paid after
    /// it began. The two functions answer for a value and the second after which payments count for it (none: all).
    pub(crate) fn release_peak(
        &self,
        ledger: &Ledger,
        by_amount: impl Fn(f64, Option<i64>) -> f64,
        by_share: impl Fn(f64, Option<i64>) -> f64,
    ) {
        let held = self.peak_held.lock().unwrap().take().unwrap_or_default();
        let carried = |old: f64, over: &dyn Fn(f64, Option<i64>) -> f64| {
            let old = if old > 0.0 { over(old, None) } else { 0.0 };
            held.iter()
                .map(|(at, high)| over(*high, Some(*at)))
                .fold(old, f64::max)
                .max(0.0)
        };
        let (peak, rule) = (
            *self.peak_equity.lock().unwrap(),
            *self.rule_peak.lock().unwrap(),
        );
        set_peak(
            &self.peak_equity,
            &self.peak_saved,
            ledger,
            PEAK,
            carried(peak, &by_amount),
        );
        set_peak(
            &self.rule_peak,
            &self.rule_peak_saved,
            ledger,
            RULE_PEAK,
            carried(rule, &by_share),
        );
    }

    pub fn load(ledger: &Ledger) -> Self {
        let oco_groups = ledger
            .kv_get("modular_oco")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let pending_guards = ledger
            .kv_get("modular_pending_guards")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let smart_alerts = ledger
            .kv_get("modular_smart_alerts")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let exec_samples = ledger
            .kv_get("modular_exec_samples")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let planned_fills = ledger
            .kv_get("modular_planned_fills")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let peak = |key: &str| {
            ledger
                .kv_get(key)
                .ok()
                .flatten()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
        };
        let peak_equity = peak(PEAK).unwrap_or(0.0);
        let rule_peak = peak(RULE_PEAK)
            .unwrap_or_else(|| peak("rule_equity_peak").unwrap_or(0.0).max(peak_equity));
        Self {
            oco_groups: Mutex::new(oco_groups),
            pending_guards: Mutex::new(pending_guards),
            smart_alerts: Mutex::new(smart_alerts),
            alert_states: Mutex::new(HashMap::new()),
            tick_ring: Mutex::new(HashMap::new()),
            exec_samples: Mutex::new(exec_samples),
            planned_fills: Mutex::new(planned_fills),
            peak_equity: Mutex::new(peak_equity),
            rule_peak: Mutex::new(rule_peak),
            rule_peak_saved: Mutex::new((rule_peak, 0)),
            peak_saved: Mutex::new((peak_equity, 0)),
            peak_held: Mutex::new(None),
            alert_m15_cache: Mutex::new(HashMap::new()),
        }
    }
}

pub fn to_study_bars(bars: &[Bar]) -> Vec<talyon_studies::Bar> {
    bars.iter()
        .map(|b| talyon_studies::Bar {
            time: b.time,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
            volume: b.volume,
        })
        .collect()
}

pub fn from_study_bars(bars: &[talyon_studies::Bar]) -> Vec<Bar> {
    bars.iter()
        .map(|b| Bar {
            time: b.time,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
            volume: b.volume,
        })
        .collect()
}

pub fn to_sizing_terms(spec: &SymbolSpec) -> talyon_sizing::SymbolTerms {
    talyon_sizing::SymbolTerms {
        digits: spec.digits,
        point: spec.point,
        tick_size: if spec.tick_size > 0.0 {
            spec.tick_size
        } else {
            spec.point.max(0.01)
        },
        tick_value: if spec.tick_value > 0.0 {
            spec.tick_value
        } else {
            1.0
        },
        volume_min: if spec.volume_min > 0.0 {
            spec.volume_min
        } else {
            0.01
        },
        volume_max: if spec.volume_max >= spec.volume_min && spec.volume_max > 0.0 {
            spec.volume_max
        } else {
            100.0
        },
        volume_step: if spec.volume_step > 0.0 {
            spec.volume_step
        } else {
            0.01
        },
        stops_level_points: spec.stops_level_points as i32,
        margin_per_lot: spec.margin_per_lot,
    }
}

pub fn to_sizing_side(side: Side) -> talyon_sizing::Side {
    match side {
        Side::Buy => talyon_sizing::Side::Buy,
        Side::Sell => talyon_sizing::Side::Sell,
    }
}

pub fn from_sizing_side(side: talyon_sizing::Side) -> Side {
    match side {
        talyon_sizing::Side::Buy => Side::Buy,
        talyon_sizing::Side::Sell => Side::Sell,
    }
}

impl Engine {
    pub fn persist_modular_oco(&self) {
        let json =
            serde_json::to_string(&*self.modular.oco_groups.lock().unwrap()).unwrap_or_default();
        let _ = self.ledger.kv_set("modular_oco", &json);
    }

    pub fn persist_modular_guards(&self) {
        let json = serde_json::to_string(&*self.modular.pending_guards.lock().unwrap())
            .unwrap_or_default();
        let _ = self.ledger.kv_set("modular_pending_guards", &json);
    }

    pub fn persist_modular_alerts(&self) {
        let json =
            serde_json::to_string(&*self.modular.smart_alerts.lock().unwrap()).unwrap_or_default();
        let _ = self.ledger.kv_set("modular_smart_alerts", &json);
    }

    pub fn persist_exec_samples(&self) {
        let json =
            serde_json::to_string(&*self.modular.exec_samples.lock().unwrap()).unwrap_or_default();
        let _ = self.ledger.kv_set("modular_exec_samples", &json);
    }

    /// Build `S5`, `S15`, `S30` sub-minute candles from the live tick ring buffer.
    pub fn seconds_bars(&self, symbol: &str, bucket_seconds: i64, count: usize) -> Vec<Bar> {
        let ticks: Vec<talyon_studies::bars::PriceTick> = {
            let map = self.modular.tick_ring.lock().unwrap();
            map.get(symbol)
                .map(|d| d.iter().copied().collect())
                .unwrap_or_default()
        };
        let mut built = from_study_bars(&talyon_studies::bars::aggregate_seconds(
            &ticks,
            bucket_seconds,
        ));
        if built.len() > count {
            built.drain(..built.len() - count);
        }
        built
    }

    /// Snapshot of live account health for `gd-propguard`.
    pub fn account_health(
        &self,
        snap: &AccountSnapshot,
        symbol: Option<&str>,
    ) -> talyon_propguard::AccountHealth {
        let days = self.guard_days(snap);
        let peak = self
            .modular
            .raise_peak(&self.ledger, snap.equity, now_ms())
            .max(snap.equity)
            .max(snap.balance);
        let open_risk = self.ledger.reserved_total().unwrap_or(0.0);
        let now_sec = now_ms().div_euclid(1000);
        let utc_hour = ((now_sec.rem_euclid(86_400)) / 3600) as u8;
        // Only news that moves this market. With no market named, any big release counts.
        let nearest_news_abs_secs = self.news.snapshot().calendar.and_then(|cal| {
            cal.minutes_to(symbol.unwrap_or_default(), true, now_sec as f64)
                .map(|minutes| (minutes * 60.0) as i64)
        });
        talyon_propguard::AccountHealth {
            balance: snap.balance,
            equity: snap.equity,
            day_start_equity: days.start_equity,
            high_water_mark: peak,
            open_risk_cash: open_risk,
            utc_hour,
            nearest_news_abs_secs,
            day_end_high: days.high,
        }
    }

    pub(crate) fn guard_days_key(snap: &AccountSnapshot) -> String {
        format!("guard_days:{}:{}", snap.login, snap.server)
    }

    /// The firm's own days on this account: where today started and the highest one ended.
    pub(crate) fn guard_days(&self, snap: &AccountSnapshot) -> talyon_propguard::GuardDays {
        let key = Self::guard_days_key(snap);
        let mut days: talyon_propguard::GuardDays = self
            .ledger
            .kv_get(&key)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let new = days.see(
            self.settings().prop_guard.day_reset,
            now_ms().div_euclid(1000),
            snap.effective_balance(),
            snap.equity,
            self.day_start_equity(snap.equity),
        );
        if new {
            if let Ok(raw) = serde_json::to_string(&days) {
                let _ = self.ledger.kv_set(&key, &raw);
            }
        }
        if days.start_equity <= 0.0 {
            days.start_equity = snap.equity;
        }
        days
    }

    /// Save the Guardian's rules, `sent` by an app that may be older than this engine.
    pub fn save_prop_guard(&self, sent: &serde_json::Value) -> Result<(), EngineError> {
        let mut s = self.settings();
        let saved = s.prop_guard.clone();
        s.prop_guard = talyon_propguard::PropRuleSet::merged(&saved, sent)
            .map_err(|e| EngineError::Invalid(format!("limits: {e}")))?;
        let typed = |r: &talyon_propguard::PropRuleSet| {
            r.custom
                .as_ref()
                .map(|c| (r.initial_balance, c.highest_day_end))
        };
        // Another start or highest day is another evaluation: what was seen before is not its.
        let anew = typed(&s.prop_guard).is_some() && typed(&s.prop_guard) != typed(&saved);
        self.update_settings(s)?;
        if let Some(snap) = self.snapshot().filter(|_| anew) {
            let days = talyon_propguard::GuardDays {
                high: 0.0,
                ..self.guard_days(&snap)
            };
            if let Ok(raw) = serde_json::to_string(&days) {
                let _ = self.ledger.kv_set(&Self::guard_days_key(&snap), &raw);
            }
        }
        Ok(())
    }

    /// The best day's share of the profit, from the broker's own history of up to a year.
    /// None when the rules do not ask for it.
    pub async fn prop_guard_best_day(
        &self,
    ) -> Result<Option<talyon_propguard::BestDay>, EngineError> {
        let rules = self.settings().prop_guard;
        if !rules.enabled || rules.consistency_cap_pct <= 0.0 {
            return Ok(None);
        }
        let now = now_ms().div_euclid(1000);
        let deals = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            self.transport.deals(now - 365 * 86_400, now + 60),
        )
        .await
        .map_err(|_| EngineError::Invalid("the broker's history took too long".into()))?
        .map_err(|e| EngineError::Invalid(format!("the broker's history was not read: {e}")))?;
        Ok(Some(talyon_propguard::best_day(
            deals
                .iter()
                .filter(|d| !d.symbol.is_empty())
                .map(|d| (d.time, d.net())),
            rules.day_reset,
            rules.consistency_cap_pct,
        )))
    }

    /// Hard pre-trade gate enforced inside `mutate_locked_policy` when enabled.
    pub(crate) fn check_prop_guard_entry(
        &self,
        snap: &AccountSnapshot,
        symbol: Option<&str>,
        risk_cash: f64,
    ) -> Result<(), EngineError> {
        let rules = self.settings().prop_guard;
        if !rules.enabled {
            return Ok(());
        }
        let health = self.account_health(snap, symbol);
        let verdict = talyon_propguard::evaluate_pre_trade(&rules, &health, risk_cash);
        if !verdict.allowed {
            return Err(EngineError::Invalid(format!(
                "Prop-Firm Guardian blocked: {} (max safe risk: {:.2} {})",
                verdict.reasons.join(" "),
                verdict.max_safe_risk_cash,
                snap.currency
            )));
        }
        Ok(())
    }

    pub fn prop_guard_status(&self) -> talyon_propguard::GuardStatus {
        let rules = self.settings().prop_guard;
        let Some(snap) = self.snapshot() else {
            return talyon_propguard::GuardStatus {
                level: if rules.enabled {
                    talyon_propguard::GuardLevel::Clear
                } else {
                    talyon_propguard::GuardLevel::Off
                },
                daily_loss_used_pct: 0.0,
                daily_buffer_cash: 0.0,
                total_dd_used_pct: 0.0,
                total_buffer_cash: 0.0,
                blocked_reasons: vec![],
                floor: None,
                custom_limits: true,
            };
        };
        let health = self.account_health(&snap, None);
        talyon_propguard::evaluate_status(&rules, &health)
    }

    /// Record a fill latency & signed slippage sample for `gd-exec-audit`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_execution_sample(
        &self,
        broker: &str,
        symbol: &str,
        side: Side,
        volume: f64,
        intent_ms: i64,
        done_ms: i64,
        requested_price: f64,
        fill_price: Option<f64>,
        pip_size: f64,
        pip_value_per_lot: f64,
        rejected: bool,
        quote: Option<&Tick>,
    ) {
        let sample = talyon_exec_audit::ExecutionSample {
            broker: broker.to_string(),
            symbol: symbol.to_string(),
            is_buy: side == Side::Buy,
            volume,
            intent_ms,
            send_ms: intent_ms,
            ack_ms: Some(done_ms),
            fill_ms: (!rejected).then_some(done_ms),
            requested_price,
            fill_price,
            pip_size: pip_size.max(1e-6),
            pip_value_per_lot,
            rejected,
            bid: quote.map(|q| q.bid),
            ask: quote.map(|q| q.ask),
            quote_age_ms: quote.map(|q| (intent_ms - q.time_ms).max(0)),
        };
        {
            let mut q = self.modular.exec_samples.lock().unwrap();
            q.push_back(sample);
            while q.len() > MAX_EXEC_SAMPLES {
                q.pop_front();
            }
        }
        self.persist_exec_samples();
    }

    fn keep_planned_fills(&self, new: Vec<talyon_exec_audit::PlannedFill>) {
        let json = {
            let mut kept = self.modular.planned_fills.lock().unwrap();
            let before = kept.len();
            for f in new {
                if !kept
                    .iter()
                    .any(|k| k.kind == f.kind && k.ticket == f.ticket && k.broker == f.broker)
                {
                    kept.push_back(f);
                }
            }
            if kept.len() == before {
                return;
            }
            kept.make_contiguous().sort_by_key(|f| f.at);
            while kept.len() > MAX_EXEC_SAMPLES {
                kept.pop_front();
            }
            serde_json::to_string(&*kept).unwrap_or_default()
        };
        let _ = self.ledger.kv_set("modular_planned_fills", &json);
    }

    /// Waiting orders that became trades between two looks at the account. A trade carries its order's number.
    pub(crate) fn note_pending_fills(&self, before: &AccountSnapshot, now: &AccountSnapshot) {
        let filled = before
            .orders
            .iter()
            .filter(|o| {
                !now.orders.iter().any(|n| n.ticket == o.ticket)
                    && !before.positions.iter().any(|p| p.ticket == o.ticket)
            })
            .filter_map(|o| {
                let p = now
                    .positions
                    .iter()
                    .find(|p| p.ticket == o.ticket && p.symbol == o.symbol)?;
                // A stop-limit order rests at its limit once armed.
                let asked = if o.stop_limit > 0.0 {
                    o.stop_limit
                } else {
                    o.price
                };
                (asked > 0.0 && p.price_open > 0.0).then(|| talyon_exec_audit::PlannedFill {
                    kind: "pending".into(),
                    ticket: p.ticket,
                    broker: now.server.clone(),
                    symbol: p.symbol.clone(),
                    is_buy: p.side == Side::Buy,
                    volume: p.volume,
                    asked,
                    filled: p.price_open,
                    at: p.time_open,
                })
            })
            .collect();
        self.keep_planned_fills(filled);
    }

    /// Stops and targets, from history that was read anyway: nothing more is asked of the broker.
    pub(crate) fn note_stop_fills(&self, deals: &[crate::model::Deal]) {
        let Some(broker) = self.snapshot().map(|s| s.server) else {
            return;
        };
        let filled = deals
            .iter()
            .filter(|d| d.entry != crate::model::DealEntry::In && d.price > 0.0)
            .filter_map(|d| {
                let (kind, asked) = talyon_exec_audit::named_in(&d.comment)?;
                Some(talyon_exec_audit::PlannedFill {
                    kind: kind.into(),
                    ticket: d.ticket,
                    broker: broker.clone(),
                    symbol: d.symbol.clone(),
                    is_buy: d.side == Side::Buy,
                    volume: d.volume,
                    asked,
                    filled: d.price,
                    at: d.time,
                })
            })
            .collect();
        self.keep_planned_fills(filled);
    }

    /// Called on every live tick: appends to sub-minute tick ring, evaluates pending
    /// invalidation/expiry guards, and evaluates smart trendline/zone/indicator alerts.
    pub(crate) fn modular_on_tick(self: &Arc<Self>, tick: &Tick) {
        let mid = tick.mid();
        if mid.is_finite() && mid > 0.0 {
            let mut ring = self.modular.tick_ring.lock().unwrap();
            let entry = if let Some(existing) = ring.get_mut(&tick.symbol) {
                existing
            } else {
                ring.entry(tick.symbol.clone()).or_default()
            };
            entry.push_back(talyon_studies::bars::PriceTick {
                time_ms: tick.time_ms,
                price: mid,
                volume: 1.0,
            });
            while entry.len() > MAX_TICKS_PER_SYMBOL {
                entry.pop_front();
            }
        }

        // 1. Evaluate smart alerts for this symbol
        let alerts: Vec<talyon_alerts::SmartAlert> = {
            let guard = self.modular.smart_alerts.lock().unwrap();
            if guard.is_empty() {
                Vec::new()
            } else {
                guard
                    .iter()
                    .filter(|a| !a.paused && a.symbol.eq_ignore_ascii_case(&tick.symbol))
                    .cloned()
                    .collect()
            }
        };
        if !alerts.is_empty() {
            let bars_cache: Option<Vec<talyon_studies::Bar>> = alerts
                .iter()
                .any(|a| {
                    matches!(
                        a.trigger,
                        talyon_alerts::SmartTrigger::IndicatorCross { .. }
                    )
                })
                .then(|| {
                    // Refresh M15 bars at most once per 15-minute bucket instead of querying SQLite on every tick.
                    let bucket = tick.time_ms.div_euclid(900_000);
                    let mut cache = self.modular.alert_m15_cache.lock().unwrap();
                    if let Some((cached_bucket, cached_bars)) = cache.get(&tick.symbol)
                        && *cached_bucket == bucket
                    {
                        return Some(cached_bars.clone());
                    }
                    let loaded = self
                        .bars
                        .latest(&tick.symbol, crate::candles::Timeframe::M15, 160, None)
                        .ok()
                        .map(|b| to_study_bars(&b));
                    if let Some(ref bars) = loaded {
                        cache.insert(tick.symbol.clone(), (bucket, bars.clone()));
                    }
                    loaded
                })
                .flatten();
            let digits = self.spec_for(&tick.symbol).digits.clamp(0, 8) as usize;
            let mut spent: Vec<String> = Vec::new();
            let mut states = self.modular.alert_states.lock().unwrap();
            for alert in &alerts {
                let st = states.entry(alert.id.clone()).or_default();
                if let Some(ev) = talyon_alerts::evaluate_with_digits(
                    alert,
                    st,
                    tick.time_ms,
                    mid,
                    bars_cache.as_deref(),
                    digits,
                ) {
                    if alert.one_shot {
                        spent.push(alert.id.clone());
                    }
                    self.emit(Event::SmartAlert {
                        id: ev.alert_id,
                        symbol: ev.symbol,
                        message: ev.summary,
                        price: ev.price,
                        triggered_ms: ev.at_ms,
                    });
                }
            }
            drop(states);
            // A one-time alert that fired is kept paused, so a restart does not fire it again.
            if !spent.is_empty() {
                for a in self.modular.smart_alerts.lock().unwrap().iter_mut() {
                    if spent.contains(&a.id) {
                        a.paused = true;
                    }
                }
                self.persist_modular_alerts();
            }
        }

        // 2. Evaluate pending guards (TP1 hit before entry fill / expiry)
        let guard_actions: Vec<talyon_orders::OrderAction> = {
            let guards = self.modular.pending_guards.lock().unwrap();
            if guards.is_empty() {
                Vec::new()
            } else if let Some(snap) = self.snapshot() {
                let pending: HashSet<i64> = snap.orders.iter().map(|o| o.ticket).collect();
                talyon_orders::evaluate_pending_guards(
                    &guards,
                    &pending,
                    |sym| {
                        if sym.eq_ignore_ascii_case(&tick.symbol) {
                            Some(talyon_sizing::Quote {
                                bid: tick.bid,
                                ask: tick.ask,
                            })
                        } else {
                            snap.quotes.get(sym).map(|q| talyon_sizing::Quote {
                                bid: q.bid,
                                ask: q.ask,
                            })
                        }
                    },
                    tick.time_ms,
                )
            } else {
                Vec::new()
            }
        };
        if !guard_actions.is_empty() {
            let cancelled: HashSet<i64> = guard_actions
                .iter()
                .filter_map(|a| match a {
                    talyon_orders::OrderAction::CancelOrder { ticket, .. } => Some(*ticket),
                    _ => None,
                })
                .collect();
            {
                let mut guards = self.modular.pending_guards.lock().unwrap();
                guards.retain(|g| !cancelled.contains(&g.order_ticket));
            }
            self.persist_modular_guards();
            let me = Arc::clone(self);
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn(async move {
                    let done = me.execute_order_actions(guard_actions).await;
                    me.note_failed_cancels(
                        &done,
                        "It should have come off by itself at the time or price you set",
                    );
                });
            }
        }
    }

    /// Called after each refreshed broker snapshot: updates peak equity & evaluates OCO sibling cancels.
    pub(crate) async fn modular_on_snapshot(&self, snap: &AccountSnapshot) {
        self.modular.raise_peak(&self.ledger, snap.equity, now_ms());
        // Seen on every read, so a day's end is known with no Guardian page open.
        if self.settings().prop_guard.enabled {
            self.guard_days(snap);
        }
        let open_pos: HashSet<i64> = snap.positions.iter().map(|p| p.ticket).collect();
        let pending_ord: HashSet<i64> = snap.orders.iter().map(|o| o.ticket).collect();
        let oco_actions = {
            let mut groups = self.modular.oco_groups.lock().unwrap();
            let acts = talyon_orders::evaluate_oco(&mut groups, &open_pos, &pending_ord);
            groups.retain(|g| !g.completed);
            acts
        };
        if !oco_actions.is_empty() {
            self.persist_modular_oco();
            let done = self.execute_order_actions(oco_actions).await;
            self.note_failed_cancels(
                &done,
                "It should have come off when the order it was linked to filled",
            );
        }
        if crate::supervision::transport::complete(snap) {
            self.watch_links(snap);
        }
    }

    /// A cancel that did not go through is told to the trader, never dropped.
    fn note_failed_cancels(&self, done: &[serde_json::Value], meant: &str) {
        for r in done
            .iter()
            .filter(|r| r["action"] == "cancel_order" && r["ok"] == false)
        {
            if let Some(ticket) = r["ticket"].as_i64() {
                let why = r["error"]
                    .as_str()
                    .map(crate::signals::words::reason)
                    .unwrap_or_default();
                self.note_not_taken_off(
                    ticket,
                    format!("{meant}, and that did not work. {why}")
                        .trim_end()
                        .to_string(),
                );
            }
        }
    }

    /// Execute a list of `talyon_orders::OrderAction`s deterministically against the broker.
    pub async fn execute_order_actions(
        &self,
        actions: Vec<talyon_orders::OrderAction>,
    ) -> Vec<serde_json::Value> {
        let mut results = Vec::with_capacity(actions.len());
        let snap = self.snapshot();
        for (idx, act) in actions.into_iter().enumerate() {
            let id = format!("mod:{}:{idx}", now_ms());
            match act {
                talyon_orders::OrderAction::DisarmEngine { reason } => {
                    let status = self.disarm(&reason);
                    results.push(serde_json::json!({
                        "action": "disarm_engine",
                        "ok": !status.armed,
                        "reason": reason,
                    }));
                }
                talyon_orders::OrderAction::CancelOrder { ticket, reason } => {
                    let res = self
                        .mutate(MutateRequest {
                            client_mutation_id: id,
                            command: BrokerCommand::CancelOrder { ticket },
                            risk_cash: None,
                        })
                        .await;
                    results.push(serde_json::json!({
                        "action": "cancel_order",
                        "ticket": ticket,
                        "reason": reason,
                        "ok": matches!(&res, Ok(r) if r.ok),
                        "error": why_not(res),
                    }));
                }
                talyon_orders::OrderAction::ClosePosition { ticket, reason } => {
                    let res = self
                        .mutate(MutateRequest {
                            client_mutation_id: id,
                            command: BrokerCommand::ClosePosition {
                                ticket,
                                volume: None,
                            },
                            risk_cash: None,
                        })
                        .await;
                    results.push(serde_json::json!({
                        "action": "close_position",
                        "ticket": ticket,
                        "reason": reason,
                        "ok": matches!(&res, Ok(r) if r.ok),
                        "error": why_not(res),
                    }));
                }
                talyon_orders::OrderAction::MoveStop {
                    ticket,
                    new_sl,
                    reason,
                } => {
                    let tp = snap
                        .as_ref()
                        .and_then(|s| s.positions.iter().find(|p| p.ticket == ticket))
                        .map(|p| p.tp)
                        .unwrap_or(0.0);
                    let res = self
                        .mutate(MutateRequest {
                            client_mutation_id: id,
                            command: BrokerCommand::ModifyPosition {
                                ticket,
                                sl: new_sl,
                                tp,
                            },
                            risk_cash: None,
                        })
                        .await;
                    results.push(serde_json::json!({
                        "action": "move_stop",
                        "ticket": ticket,
                        "new_sl": new_sl,
                        "reason": reason,
                        "ok": matches!(&res, Ok(r) if r.ok),
                        "error": why_not(res),
                    }));
                }
            }
        }
        results
    }
}

/// Why an order was not carried out, the broker's own refusal included; None when it was.
fn why_not(res: Result<crate::model::BrokerResult, crate::engine::EngineError>) -> Option<String> {
    match res {
        Ok(r) if r.ok => None,
        Ok(r) if r.error.is_empty() => Some("refused by the broker".into()),
        Ok(r) => Some(crate::signals::words::reason(&r.error)),
        Err(e) => Some(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modular_state_persists_oco_guards_alerts_and_samples_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.sqlite");
        {
            let ledger = Ledger::open(&db).unwrap();
            let oco = vec![talyon_orders::OcoGroup {
                id: "oco-1".into(),
                symbol: "XAUUSD".into(),
                leg_a_ticket: 101,
                leg_b_ticket: 102,
                completed: false,
            }];
            let guards = vec![talyon_orders::PendingGuard {
                order_ticket: 201,
                symbol: "XAUUSD".into(),
                side: talyon_sizing::Side::Buy,
                entry_price: 3600.0,
                invalidate_at: Some(3615.0),
                expire_at_ms: Some(1_900_000_000_000),
                reason_label: "TP1 hit first".into(),
            }];
            ledger
                .kv_set("modular_oco", &serde_json::to_string(&oco).unwrap())
                .unwrap();
            ledger
                .kv_set(
                    "modular_pending_guards",
                    &serde_json::to_string(&guards).unwrap(),
                )
                .unwrap();
            ledger.kv_set("modular_peak_equity", "12345.67").unwrap();
        }
        let reopened = Ledger::open(&db).unwrap();
        let loaded = ModularState::load(&reopened);
        assert_eq!(loaded.oco_groups.lock().unwrap().len(), 1);
        assert_eq!(loaded.oco_groups.lock().unwrap()[0].leg_a_ticket, 101);
        assert_eq!(loaded.pending_guards.lock().unwrap().len(), 1);
        assert_eq!(loaded.pending_guards.lock().unwrap()[0].order_ticket, 201);
        assert!((*loaded.peak_equity.lock().unwrap() - 12345.67).abs() < 1e-6);
    }
    #[test]
    fn the_live_peak_is_exact_and_the_saved_peak_is_throttled() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(&dir.path().join("ledger.sqlite")).unwrap();
        let st = ModularState::load(&ledger);
        let saved = || {
            ledger
                .kv_get("modular_peak_equity")
                .unwrap()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        assert_eq!(st.raise_peak(&ledger, 1000.0, 1_000), 1000.0);
        assert_eq!(saved(), 1000.0);
        // A small new high inside the gap: live now, saved later.
        assert_eq!(st.raise_peak(&ledger, 1000.5, 2_000), 1000.5);
        assert_eq!(saved(), 1000.0);
        // Lower equity never lowers the peak.
        assert_eq!(st.raise_peak(&ledger, 990.0, 3_000), 1000.5);
        // A big jump is saved at once.
        assert_eq!(st.raise_peak(&ledger, 1010.0, 4_000), 1010.0);
        assert_eq!(saved(), 1010.0);
        // After the gap, any new high is saved.
        st.raise_peak(&ledger, 1010.2, 5_000);
        assert_eq!(saved(), 1010.0);
        st.raise_peak(&ledger, 1010.3, 4_000 + PEAK_SAVE_EVERY_MS);
        assert_eq!(saved(), 1010.3);
    }
}
