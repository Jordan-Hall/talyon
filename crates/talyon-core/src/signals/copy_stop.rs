//! "Stop copying at a loss": a per-channel copy stop, as eToro and cTrader
//! Copy have.
//!
//! When the money a channel's trades have made and lost since the member set
//! the stop (closed and still open together) reaches minus the limit, the
//! channel is paused: its new signals are refused with the reason, its resting
//! entries are cancelled, and, if the member chose to, its open trades are
//! closed through the same close the other automatic closes use. Off for
//! every channel until the member turns it on. Only the member starts it again
//! ("Copy again"), which starts a fresh count.
//!
//! The setting lives on the channel (`ChannelConfig::copy_stop`); the count
//! lives in the ledger (`copy_stop:<channel id>`), so a restart keeps it and a
//! settings save from any screen cannot reset it.
//!
//! The count is kept from what the desk sees, not from the broker's history,
//! which takes 12-30 s a request: each of the channel's positions is followed
//! by its ticket, and when one closes (or part of it does) what it last stood
//! at is counted as closed.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::ChannelConfig;
use crate::engine::{Engine, EngineError};

/// Whether the limit is money or a share of the balance when it was set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LossUnit {
    /// In the account's currency.
    #[default]
    Money,
    /// Per cent of the account balance at the moment the stop was set.
    PctBalance,
}

/// One channel's copy stop, as the member set it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CopyStop {
    pub enabled: bool,
    /// The loss that stops copying, as a positive number.
    pub amount: f64,
    pub unit: LossUnit,
    /// Close the channel's open trades when it trips. Off leaves them with
    /// their stops at the broker.
    pub close_trades: bool,
}

impl CopyStop {
    /// Never set: left out of the settings JSON, so an older app sees the
    /// channel exactly as before.
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if !self.amount.is_finite() || self.amount <= 0.0 {
            return Err("copy stop: the loss must be more than 0".into());
        }
        if self.unit == LossUnit::PctBalance && self.amount > 100.0 {
            return Err("copy stop: at most 100% of the balance".into());
        }
        Ok(())
    }

    /// The limit in money, for an account holding `balance` when it was set.
    pub fn limit(&self, balance: f64) -> f64 {
        match self.unit {
            LossUnit::Money => self.amount,
            LossUnit::PctBalance => balance * self.amount / 100.0,
        }
    }
}

/// One of the channel's positions as the count last saw it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Tracked {
    /// What it stood at when the count started (0 for one opened since).
    pub base: f64,
    /// What it stood at last time, profit plus swap plus commission.
    pub last: f64,
    pub volume: f64,
}

/// When the channel was paused and what it had lost then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Paused {
    pub at_ms: i64,
    pub loss: f64,
}

/// One position as the desk sees it now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    pub ticket: i64,
    pub pnl: f64,
    pub volume: f64,
}

/// The running count of one channel since its stop was set or last reset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct State {
    /// The setting this count was started under; a different one starts a
    /// new count.
    pub armed_with: CopyStop,
    pub since_ms: i64,
    /// The balance when it was set, for a limit in per cent.
    pub balance: f64,
    /// The limit in money.
    pub limit: f64,
    /// Made or lost on what has closed since.
    pub realised: f64,
    /// Closed plus open, as of the last look.
    pub total: f64,
    pub open: BTreeMap<i64, Tracked>,
    /// Positions just counted as closed, with what they last stood at. One
    /// that shows again (a snapshot that briefly left it out) carries on from
    /// there instead of being counted twice.
    pub gone: Vec<(i64, f64)>,
    pub paused: Option<Paused>,
    /// When it was last written to the ledger.
    pub saved_ms: i64,
}

impl State {
    /// Whether anything but the open positions' running figures changed:
    /// such a change is written at once, the rest at most every few seconds.
    fn moved(&self, before: &State) -> bool {
        self.armed_with != before.armed_with
            || self.since_ms != before.since_ms
            || self.realised != before.realised
            || self.paused != before.paused
            || self.gone != before.gone
            || self.open.len() != before.open.len()
            || self
                .open
                .iter()
                .zip(before.open.iter())
                .any(|((a, x), (b, y))| a != b || x.base != y.base || x.volume != y.volume)
    }
}

/// How often the open positions' running figures are written.
const SAVE_EVERY_MS: i64 = 5_000;

/// How many closed tickets to remember for the case above.
const KEEP_GONE: usize = 100;

impl State {
    /// Start counting now. What is already open counts from where it stands.
    pub fn arm(cfg: &CopyStop, balance: f64, now_ms: i64, held: &[Held]) -> Self {
        let open = held
            .iter()
            .map(|h| {
                (
                    h.ticket,
                    Tracked {
                        base: h.pnl,
                        last: h.pnl,
                        volume: h.volume,
                    },
                )
            })
            .collect();
        State {
            armed_with: cfg.clone(),
            since_ms: now_ms,
            balance,
            limit: cfg.limit(balance),
            open,
            ..Default::default()
        }
    }

    /// Bring the count up to date with the channel's positions now, and give
    /// the total: closed plus open since the count started.
    pub fn observe(&mut self, held: &[Held]) -> f64 {
        let gone: Vec<i64> = self
            .open
            .keys()
            .copied()
            .filter(|t| !held.iter().any(|h| h.ticket == *t))
            .collect();
        for t in gone {
            if let Some(tr) = self.open.remove(&t) {
                self.realised += tr.last - tr.base;
                self.gone.push((t, tr.last));
            }
        }
        if self.gone.len() > KEEP_GONE {
            self.gone.drain(..self.gone.len() - KEEP_GONE);
        }
        for h in held {
            if !h.pnl.is_finite() {
                continue;
            }
            match self.open.get_mut(&h.ticket) {
                Some(tr) => {
                    // Part of it closed (a take-profit step): that share of
                    // what it stood at is now closed money.
                    if tr.volume > 0.0 && h.volume < tr.volume - 1e-9 {
                        let share = ((tr.volume - h.volume) / tr.volume).clamp(0.0, 1.0);
                        self.realised += (tr.last - tr.base) * share;
                        tr.base *= 1.0 - share;
                    }
                    tr.last = h.pnl;
                    tr.volume = h.volume;
                }
                None => {
                    let base = match self.gone.iter().position(|(t, _)| *t == h.ticket) {
                        Some(i) => self.gone.remove(i).1,
                        None => 0.0,
                    };
                    self.open.insert(
                        h.ticket,
                        Tracked {
                            base,
                            last: h.pnl,
                            volume: h.volume,
                        },
                    );
                }
            }
        }
        self.total = self.realised + self.open.values().map(|t| t.last - t.base).sum::<f64>();
        self.total
    }

    /// Whether `total` has reached the limit.
    pub fn reached(&self, total: f64) -> bool {
        self.limit > 0.0 && total <= -self.limit + 1e-9
    }
}

/// "120.00 GBP": a loss said in a sentence, so without its sign.
pub fn money(v: f64, currency: &str) -> String {
    let c = currency.trim();
    if c.is_empty() {
        format!("{:.2}", v.abs())
    } else {
        format!("{:.2} {c}", v.abs())
    }
}

/// "14 Nov" for a unix-ms time (UTC date).
pub fn day_month(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!("{d} {}", MONTHS[(m - 1) as usize])
}

/// Why a paused channel's signal is not taken.
pub fn reason(state: &State, currency: &str) -> Option<String> {
    let p = state.paused.as_ref()?;
    Some(format!(
        "Copying stopped: this channel lost {} since {}",
        money(p.loss, currency),
        day_month(state.since_ms)
    ))
}

/// The notification when a channel trips.
pub fn tripped_words(
    channel: &str,
    state: &State,
    currency: &str,
    close_trades: bool,
    closed: usize,
    cancelled: usize,
) -> super::words::Words {
    let loss = state.paused.as_ref().map_or(state.total, |p| p.loss);
    let mut body = format!(
        "{channel} lost {} since {}, past your {} limit. New signals from it are not taken.",
        money(loss, currency),
        day_month(state.since_ms),
        money(state.limit, currency)
    );
    if cancelled > 0 {
        body.push_str(&format!(
            " {} cancelled.",
            super::words::count(cancelled, "waiting order", "waiting orders")
        ));
    }
    if close_trades {
        if closed > 0 {
            body.push_str(&format!(
                " {} closed.",
                super::words::count(closed, "open position", "open positions")
            ));
        } else {
            body.push_str(" Its open trades are being closed.");
        }
    } else {
        body.push_str(" Its open trades keep their stops.");
    }
    body.push_str(" Tap Copy again in its Trading rules to start a fresh count.");
    super::words::Words::new("Copying stopped", body)
}

/// What the app shows for one channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub channel_id: i64,
    pub name: String,
    pub copy_stop: CopyStop,
    pub currency: String,
    /// When the count started; None while it is off or not yet started.
    pub since_ms: Option<i64>,
    /// The limit in money.
    pub limit: f64,
    /// Closed plus open since `since_ms`.
    pub total: f64,
    pub paused_at_ms: Option<i64>,
    pub paused_loss: Option<f64>,
    pub reason: Option<String>,
}

/// One read-modify-write of the counts at a time: the upkeep pass and a
/// signal arriving can both bring a count up to date.
static COUNTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn key(channel_id: i64) -> String {
    format!("copy_stop:{channel_id}")
}

impl Engine {
    pub(crate) fn copy_stop_state(&self, channel_id: i64) -> Option<State> {
        self.ledger
            .kv_get(&key(channel_id))
            .ok()
            .flatten()
            .filter(|raw| !raw.is_empty())
            .and_then(|raw| serde_json::from_str(&raw).ok())
    }

    fn save_copy_stop(&self, channel_id: i64, state: Option<&State>) {
        let raw = state
            .map(|s| serde_json::to_string(s).unwrap_or_default())
            .unwrap_or_default();
        if let Err(e) = self.ledger.kv_set(&key(channel_id), &raw) {
            tracing::warn!(target: "talyon_core::signals", "copy stop for channel {channel_id} not saved: {e}");
        }
    }

    /// The channel's positions now, by the tickets on its baskets.
    fn channel_held(&self, snap: &crate::model::AccountSnapshot, channel_id: i64) -> Vec<Held> {
        let store = self.signals.lock().unwrap();
        let tickets: std::collections::HashSet<i64> = store
            .baskets
            .iter()
            .filter(|b| b.channel_id == channel_id)
            .flat_map(|b| b.tickets.iter().copied())
            .collect();
        snap.positions
            .iter()
            .filter(|p| tickets.contains(&p.ticket))
            .map(|p| Held {
                ticket: p.ticket,
                pnl: p.profit + p.swap + p.commission,
                volume: p.volume,
            })
            .collect()
    }

    /// Why this channel's new signals are not taken, when its copy stop has
    /// tripped and the member has not started it again.
    pub(crate) fn copy_stop_reason(&self, cfg: &ChannelConfig) -> Option<String> {
        if !cfg.copy_stop.enabled {
            return None;
        }
        let state = self.copy_stop_state(cfg.id)?;
        let currency = self.snapshot().map(|s| s.currency).unwrap_or_default();
        reason(&state, &currency)
    }

    /// Bring every channel's count up to date (or just `only`), pause a
    /// channel that has reached its limit, and act for every paused one:
    /// cancel its resting entries and, if the member chose, close its trades.
    /// Never awaits the broker's history.
    pub async fn copy_stop_pass(&self, only: Option<i64>) {
        let Some(snap) = self.snapshot() else { return };
        let settings = self.settings();
        let now = crate::engine::now_ms();
        let mut tripped: Vec<(ChannelConfig, State)> = Vec::new();
        let mut paused: Vec<ChannelConfig> = Vec::new();
        {
            let _one = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
            for c in settings
                .signal_channels
                .iter()
                .filter(|c| only.is_none_or(|id| id == c.id))
            {
                let stored = self.copy_stop_state(c.id);
                if !c.copy_stop.enabled {
                    if stored.is_some() {
                        self.save_copy_stop(c.id, None);
                    }
                    continue;
                }
                let held = self.channel_held(&snap, c.id);
                let (mut state, before) = match stored {
                    Some(s) if s.armed_with == c.copy_stop => (s.clone(), Some(s)),
                    // Changed while paused: still paused, only Copy again
                    // starts copying. The new limit applies to the next count.
                    Some(s) if s.paused.is_some() => {
                        let mut kept = s.clone();
                        kept.limit = c.copy_stop.limit(if s.balance > 0.0 {
                            s.balance
                        } else {
                            snap.effective_balance()
                        });
                        kept.armed_with = c.copy_stop.clone();
                        (kept, Some(s))
                    }
                    _ => {
                        let effective = snap.effective_balance();
                        if !(effective > 0.0) {
                            continue;
                        }
                        (State::arm(&c.copy_stop, effective, now, &held), None)
                    }
                };
                let total = state.observe(&held);
                if state.paused.is_none() && state.reached(total) {
                    state.paused = Some(Paused {
                        at_ms: now,
                        loss: total,
                    });
                    tripped.push((c.clone(), state.clone()));
                }
                if before
                    .as_ref()
                    .is_none_or(|b| state.moved(b) || now - b.saved_ms >= SAVE_EVERY_MS)
                {
                    state.saved_ms = now;
                    self.save_copy_stop(c.id, Some(&state));
                }
                if state.paused.is_some() {
                    paused.push(c.clone());
                }
            }
        }
        for (c, state) in &tripped {
            tracing::warn!(target: "talyon_core::signals", "{}: copy stop reached ({:.2} against a {:.2} limit); copying stopped", c.name, state.total, state.limit);
            // Signals waiting for the member go: the channel is not copied now.
            let withdrawn: Vec<(String, String)> = {
                let mut store = self.signals.lock().unwrap();
                store
                    .pending
                    .iter_mut()
                    .filter(|p| p.channel_id == c.id && p.decided.is_none())
                    .map(|p| {
                        p.decided = Some("copy stopped".into());
                        (p.id.clone(), p.channel.clone())
                    })
                    .collect()
            };
            if !withdrawn.is_empty() {
                self.save_signals();
            }
            for (id, channel) in withdrawn {
                self.emit(crate::engine::Event::SignalWithdrawn { id, channel });
            }
        }
        for c in &paused {
            let (closed, cancelled) = self.copy_stop_unwind(c, &snap).await;
            if let Some((_, state)) = tripped.iter().find(|(t, _)| t.id == c.id) {
                let said = tripped_words(
                    &c.name,
                    state,
                    &snap.currency,
                    c.copy_stop.close_trades,
                    closed,
                    cancelled,
                );
                self.emit(crate::engine::Event::SignalManaged {
                    id: format!("copy-stop-{}", c.id),
                    channel: c.name.clone(),
                    what: said.body,
                    title: said.title,
                    symbol: String::new(),
                });
            }
        }
    }

    /// A paused channel's resting entries cancelled and, with "close its
    /// trades", its open positions closed, each through the baskets' own
    /// cancel and close. Run every pass while paused, so an entry that filled
    /// anyway is closed too, and a close still in doubt is looked at again.
    /// The close goes under the basket's usual id, so one the broker refused
    /// outright is not sent again: that trade keeps its stop at the broker.
    /// Returns (positions closed, orders cancelled).
    async fn copy_stop_unwind(
        &self,
        c: &ChannelConfig,
        snap: &crate::model::AccountSnapshot,
    ) -> (usize, usize) {
        let baskets: Vec<super::store::Basket> = self
            .signals
            .lock()
            .unwrap()
            .open_baskets()
            .filter(|b| b.channel_id == c.id)
            .cloned()
            .collect();
        let (mut closed, mut cancelled) = (0, 0);
        for b in baskets {
            let resting = b.unsent.is_some() || b.tickets.iter().any(|t| snap.order(*t).is_some());
            if resting {
                match self.cancel_basket_pending(&b).await {
                    Ok(n) => {
                        cancelled += n;
                        if self.basket_legs(&b).is_empty() {
                            if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
                                rec.closed_ms = crate::engine::now_ms();
                            }
                            self.save_signals();
                        }
                    }
                    Err(e) => self.cancel_failed(&b, "copying stopped", &e),
                }
            }
            if c.copy_stop.close_trades && !self.basket_legs(&b).is_empty() {
                match self.close_basket(&b).await {
                    Ok(n) => {
                        closed += n;
                        tracing::info!(target: "talyon_core::signals", "{}: copying stopped, closed {n} leg(s)", b.id);
                    }
                    Err(e) => {
                        tracing::warn!(target: "talyon_core::signals", "{}: copying stopped, close not done yet: {e}", b.id)
                    }
                }
            }
        }
        (closed, cancelled)
    }

    /// Every channel's copy stop and count, for the app.
    pub fn copy_stop_status(&self) -> Vec<Status> {
        let currency = self.snapshot().map(|s| s.currency).unwrap_or_default();
        self.settings()
            .signal_channels
            .iter()
            .map(|c| {
                let state = self.copy_stop_state(c.id).filter(|_| c.copy_stop.enabled);
                Status {
                    channel_id: c.id,
                    name: c.name.clone(),
                    copy_stop: c.copy_stop.clone(),
                    currency: currency.clone(),
                    since_ms: state.as_ref().map(|s| s.since_ms),
                    limit: state.as_ref().map_or(0.0, |s| s.limit),
                    total: state.as_ref().map_or(0.0, |s| s.total),
                    paused_at_ms: state
                        .as_ref()
                        .and_then(|s| s.paused.as_ref().map(|p| p.at_ms)),
                    paused_loss: state
                        .as_ref()
                        .and_then(|s| s.paused.as_ref().map(|p| p.loss)),
                    reason: state.as_ref().and_then(|s| reason(s, &currency)),
                }
            })
            .collect()
    }

    /// Set one channel's copy stop. A changed setting starts a fresh count,
    /// from the balance now for a limit in per cent, except on a paused
    /// channel: that stays paused until Copy again. Turning it off ends it.
    pub async fn set_copy_stop(
        &self,
        channel_id: i64,
        cfg: CopyStop,
    ) -> Result<Vec<Status>, EngineError> {
        cfg.validate().map_err(EngineError::Invalid)?;
        if cfg.enabled
            && self
                .snapshot()
                .is_none_or(|s| !(s.effective_balance() > 0.0))
        {
            return Err(EngineError::Invalid(
                "Your account has not been read yet. Try again once it is connected.".into(),
            ));
        }
        let mut s = self.settings();
        let c = s
            .signal_channels
            .iter_mut()
            .find(|c| c.id == channel_id)
            .ok_or_else(|| EngineError::Invalid("no such channel".into()))?;
        c.copy_stop = cfg;
        self.update_settings(s)?;
        self.copy_stop_pass(Some(channel_id)).await;
        Ok(self.copy_stop_status())
    }

    /// "Copy again": the channel is copied again, on a fresh count from now.
    pub async fn reset_copy_stop(&self, channel_id: i64) -> Result<Vec<Status>, EngineError> {
        if !self
            .settings()
            .signal_channels
            .iter()
            .any(|c| c.id == channel_id)
        {
            return Err(EngineError::Invalid("no such channel".into()));
        }
        {
            let _one = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
            self.save_copy_stop(channel_id, None);
        }
        self.copy_stop_pass(Some(channel_id)).await;
        Ok(self.copy_stop_status())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(amount: f64) -> CopyStop {
        CopyStop {
            enabled: true,
            amount,
            unit: LossUnit::Money,
            close_trades: false,
        }
    }
    fn h(ticket: i64, pnl: f64, volume: f64) -> Held {
        Held {
            ticket,
            pnl,
            volume,
        }
    }

    #[test]
    fn trips_at_the_limit_counting_open_loss_and_not_before() {
        let mut s = State::arm(&stop(100.0), 5_000.0, 0, &[]);
        let t = s.observe(&[h(1, -40.0, 0.02)]);
        assert!(!s.reached(t));
        // Closed at -40, a second one open at -59.99: not yet.
        let t = s.observe(&[h(2, -59.99, 0.02)]);
        assert!((t + 99.99).abs() < 1e-9 && !s.reached(t), "{t}");
        // The open one reaches -60: closed -40 plus open -60 is the limit.
        let t = s.observe(&[h(2, -60.0, 0.02)]);
        assert!(s.reached(t), "{t}");
    }

    #[test]
    fn a_limit_in_per_cent_is_of_the_balance_when_it_was_set() {
        let cfg = CopyStop {
            unit: LossUnit::PctBalance,
            ..stop(2.0)
        };
        let s = State::arm(&cfg, 6_000.0, 0, &[]);
        assert!((s.limit - 120.0).abs() < 1e-9);
    }

    #[test]
    fn what_was_open_when_it_was_set_counts_from_there() {
        let mut s = State::arm(&stop(50.0), 1_000.0, 0, &[h(7, -80.0, 0.05)]);
        let t = s.observe(&[h(7, -100.0, 0.05)]);
        assert!((t + 20.0).abs() < 1e-9 && !s.reached(t), "{t}");
    }

    #[test]
    fn a_partial_close_keeps_its_profit_in_the_count() {
        let mut s = State::arm(&stop(50.0), 1_000.0, 0, &[]);
        s.observe(&[h(1, 40.0, 0.04)]);
        // Half closed at +40 standing: +20 banked, the rest now stands at +18.
        let t = s.observe(&[h(1, 18.0, 0.02)]);
        assert!((s.realised - 20.0).abs() < 1e-9, "{}", s.realised);
        assert!((t - 38.0).abs() < 1e-9, "{t}");
    }

    #[test]
    fn a_position_briefly_missing_is_not_counted_twice() {
        let mut s = State::arm(&stop(50.0), 1_000.0, 0, &[]);
        s.observe(&[h(1, -30.0, 0.02)]);
        let t = s.observe(&[]);
        assert!((t + 30.0).abs() < 1e-9);
        let t = s.observe(&[h(1, -31.0, 0.02)]);
        assert!((t + 31.0).abs() < 1e-9, "{t}");
    }

    #[test]
    fn off_by_default_and_left_out_of_old_settings() {
        let c = ChannelConfig::new(-1, "old");
        assert!(!c.copy_stop.enabled && c.copy_stop.is_unset());
        let raw = serde_json::to_value(&c).unwrap();
        assert!(
            raw.get("copy_stop").is_none(),
            "an unset copy stop must not appear in the JSON"
        );
        let back: ChannelConfig = serde_json::from_value(raw).unwrap();
        assert_eq!(
            back, c,
            "a channel saved before the copy stop loads unchanged"
        );
        let mut set = c.clone();
        set.copy_stop = CopyStop {
            enabled: false,
            ..stop(80.0)
        };
        let raw = serde_json::to_value(&set).unwrap();
        assert!(
            raw.get("copy_stop").is_some(),
            "a limit typed then switched off is kept"
        );
        assert_eq!(serde_json::from_value::<ChannelConfig>(raw).unwrap(), set);
        assert!(stop(0.0).validate().is_err());
        assert!(
            CopyStop {
                unit: LossUnit::PctBalance,
                ..stop(150.0)
            }
            .validate()
            .is_err()
        );
        assert!(CopyStop::default().validate().is_ok());
    }

    #[test]
    fn says_what_was_lost_and_since_when() {
        let mut s = State::arm(&stop(100.0), 1_000.0, 1_794_614_400_000, &[]); // 14 Nov 2026
        s.paused = Some(Paused {
            at_ms: 1_794_614_400_000,
            loss: -120.0,
        });
        assert_eq!(
            reason(&s, "GBP").unwrap(),
            "Copying stopped: this channel lost 120.00 GBP since 14 Nov"
        );
        let w = tripped_words("Delts", &s, "GBP", true, 2, 0);
        assert!(
            w.body.contains("2 open positions closed") && w.body.contains("Copy again"),
            "{}",
            w.body
        );
        let w = tripped_words("Delts", &s, "GBP", false, 0, 1);
        assert!(
            w.body.contains("keep their stops") && w.body.contains("1 waiting order cancelled"),
            "{}",
            w.body
        );
    }

    // ---- through the engine ----

    use crate::engine::{ArmAck, MutateRequest, now_ms};
    use crate::model::{BrokerCommand, Side};
    use crate::signals::Mode;
    use crate::signals::engine_ops::Handled;
    use crate::signals::inbox::Inbound;
    use crate::signals::store::Basket;
    use crate::transport::{Transport, sim::SimTransport};
    use std::sync::Arc;

    fn basket(id: &str, channel_id: i64, ticket: i64) -> Basket {
        Basket {
            id: id.into(),
            channel_id,
            channel: format!("ch{channel_id}"),
            message_id: 1,
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            opened_ms: now_ms() - 1000,
            tickets: vec![ticket],
            stop: 1900.0,
            targets: vec![2100.0],
            risk_free: false,
            closed_ms: 0,
            closure_stop: None,
            trail_pips: None,
            bare: false,
            close_at_ms: 0,
            pending_until_ms: 0,
            pair: None,
            unsent: None,
            topic_id: None,
            answers: None,
            source: None,
            last_pnl: None,
            first_entry: None,
            zone: None,
            limit_breakeven_ms: 0,
        }
    }

    /// Two channels, each with one 0.02-lot gold buy open at 2000.20; the
    /// first has the copy stop `cfg`.
    async fn two_channels(
        cfg: CopyStop,
        ledger: Arc<crate::ledger::Ledger>,
    ) -> (SimTransport, Arc<Engine>, i64, i64) {
        let sim = SimTransport::new(10_000.0);
        sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
        let mut settings = crate::settings::Settings::default();
        settings.transport = crate::settings::TransportConfig::Sim;
        let mut a = ChannelConfig::new(-1, "Copied");
        a.mode = Mode::Auto;
        a.copy_stop = cfg;
        settings.signal_channels.push(a);
        settings
            .signal_channels
            .push(ChannelConfig::new(-2, "Other"));
        let e = Engine::new(
            "copy-stop-test",
            settings,
            ledger,
            Arc::new(crate::candles::BarStore::open_memory().unwrap()),
            Arc::new(sim.clone()),
        );
        e.refresh_snapshot().await.unwrap();
        e.arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
        let mut tickets = Vec::new();
        for (n, channel) in [(-1, "a"), (-2, "b")] {
            let r = e
                .mutate_signal(MutateRequest {
                    client_mutation_id: format!("setup-{channel}"),
                    risk_cash: None,
                    command: BrokerCommand::Market {
                        symbol: "XAUUSD".into(),
                        side: Side::Buy,
                        volume: 0.02,
                        sl: 1900.0,
                        tp: 2100.0,
                        comment: channel.into(),
                    },
                })
                .await
                .unwrap();
            assert!(r.ok);
            let t = r.position.unwrap();
            e.signals
                .lock()
                .unwrap()
                .baskets
                .push(basket(channel, n, t));
            tickets.push(t);
        }
        e.refresh_snapshot().await.unwrap();
        // The member set it now: the trade already open counts from here.
        e.copy_stop_pass(None).await;
        (sim, e, tickets[0], tickets[1])
    }

    async fn price(sim: &SimTransport, e: &Engine, bid: f64) {
        sim.push_tick("XAUUSD", bid, bid + 0.2, now_ms());
        e.refresh_snapshot().await.unwrap();
        e.manage_signal_baskets().await;
    }

    #[tokio::test]
    async fn the_upkeep_trips_it_on_open_loss_and_new_signals_are_refused() {
        let ledger = Arc::new(crate::ledger::Ledger::open_memory().unwrap());
        let (sim, e, _, _) = two_channels(stop(50.0), ledger).await;
        let cfg = e.settings().signal_channels[0].clone();
        price(&sim, &e, 1976.0).await; // -48.40 against -0.40 when set: -48.00
        assert!(
            e.copy_stop_reason(&cfg).is_none(),
            "tripped before the limit"
        );
        price(&sim, &e, 1974.9).await; // -50.60 + 0.40: -50.20
        let why = e
            .copy_stop_reason(&cfg)
            .expect("the limit was reached and nothing paused");
        assert!(
            why.starts_with("Copying stopped: this channel lost 50.20"),
            "{why}"
        );
        assert_eq!(
            sim.snapshot().await.unwrap().positions.len(),
            2,
            "without close trades, its trades stay open"
        );
        let msg = Inbound {
            source: None,
            channel_id: -1,
            channel: "Copied".into(),
            message_id: 50,
            reply_to: None,
            edited: false,
            at_ms: now_ms(),
            text: "BUY XAUUSD NOW SL 1960 TP 1990".into(),
            voice: false,
            topic_id: None,
            topic: None,
            late: false,
        };
        match e.on_signal(msg).await {
            Handled::Ignored { reason } => assert!(reason.contains("Copying stopped"), "{reason}"),
            other => panic!("a paused channel's signal was not refused: {other:?}"),
        }
        assert_eq!(
            sim.snapshot().await.unwrap().positions.len(),
            2,
            "nothing new opened"
        );
    }

    #[tokio::test]
    async fn close_its_trades_closes_only_that_channels_trades() {
        let ledger = Arc::new(crate::ledger::Ledger::open_memory().unwrap());
        let (sim, e, mine, other) = two_channels(
            CopyStop {
                close_trades: true,
                ..stop(50.0)
            },
            ledger,
        )
        .await;
        price(&sim, &e, 1974.9).await;
        let snap = sim.snapshot().await.unwrap();
        assert!(
            snap.position(mine).is_none(),
            "the copied channel's trade is still open"
        );
        assert!(
            snap.position(other).is_some(),
            "another channel's trade was closed"
        );
        let store = e.signals.lock().unwrap();
        assert_ne!(
            store
                .baskets
                .iter()
                .find(|b| b.id == "a")
                .unwrap()
                .closed_ms,
            0
        );
        assert_eq!(
            store
                .baskets
                .iter()
                .find(|b| b.id == "b")
                .unwrap()
                .closed_ms,
            0
        );
    }

    #[tokio::test]
    async fn copy_again_starts_a_fresh_count() {
        let ledger = Arc::new(crate::ledger::Ledger::open_memory().unwrap());
        let (sim, e, _, _) = two_channels(stop(50.0), ledger).await;
        let cfg = e.settings().signal_channels[0].clone();
        price(&sim, &e, 1974.9).await;
        assert!(e.copy_stop_reason(&cfg).is_some());
        let status = e.reset_copy_stop(-1).await.unwrap();
        assert!(
            e.copy_stop_reason(&cfg).is_none(),
            "Copy again left it paused"
        );
        let row = status.iter().find(|s| s.channel_id == -1).unwrap();
        assert!(
            row.total.abs() < 1e-9 && row.paused_at_ms.is_none(),
            "{row:?}"
        );
        // The open loss now counts from where it stood.
        price(&sim, &e, 1960.0).await; // a further -29.80
        assert!(e.copy_stop_reason(&cfg).is_none());
    }

    #[tokio::test]
    async fn changing_the_limit_while_paused_does_not_start_copying() {
        let ledger = Arc::new(crate::ledger::Ledger::open_memory().unwrap());
        let (sim, e, mine, _) = two_channels(stop(50.0), ledger).await;
        price(&sim, &e, 1974.9).await;
        let rows = e
            .set_copy_stop(
                -1,
                CopyStop {
                    close_trades: true,
                    ..stop(500.0)
                },
            )
            .await
            .unwrap();
        let row = rows.iter().find(|s| s.channel_id == -1).unwrap();
        assert!(
            row.paused_at_ms.is_some()
                && row.reason.as_deref().is_some_and(|r| r.contains("50.20")),
            "{row:?}"
        );
        let msg = Inbound {
            source: None,
            channel_id: -1,
            channel: "Copied".into(),
            message_id: 51,
            reply_to: None,
            edited: false,
            at_ms: now_ms(),
            text: "BUY XAUUSD NOW SL 1960 TP 1990".into(),
            voice: false,
            topic_id: None,
            topic: None,
            late: false,
        };
        assert!(
            matches!(e.on_signal(msg).await, Handled::Ignored { reason } if reason.contains("Copying stopped"))
        );
        // Its trades now close, as the changed setting says.
        assert!(sim.snapshot().await.unwrap().position(mine).is_none());
    }

    #[tokio::test]
    async fn a_paused_channel_stays_paused_after_a_restart() {
        let path = std::env::temp_dir().join(format!("gd-copy-stop-{}.db", uuid::Uuid::new_v4()));
        let (sim, e, _, _) = two_channels(
            stop(50.0),
            Arc::new(crate::ledger::Ledger::open(&path).unwrap()),
        )
        .await;
        price(&sim, &e, 1974.9).await;
        let cfg = e.settings().signal_channels[0].clone();
        assert!(e.copy_stop_reason(&cfg).is_some());
        let settings = e.settings();
        drop(e);
        let again = Engine::new(
            "copy-stop-test",
            settings,
            Arc::new(crate::ledger::Ledger::open(&path).unwrap()),
            Arc::new(crate::candles::BarStore::open_memory().unwrap()),
            Arc::new(sim.clone()),
        );
        again.refresh_snapshot().await.unwrap();
        assert!(
            again
                .copy_stop_reason(&cfg)
                .is_some_and(|r| r.contains("50.20")),
            "the pause did not survive a restart"
        );
    }

    #[tokio::test]
    async fn off_by_default_a_loss_stops_nothing() {
        let ledger = Arc::new(crate::ledger::Ledger::open_memory().unwrap());
        let (sim, e, _, _) = two_channels(CopyStop::default(), ledger).await;
        price(&sim, &e, 1950.0).await;
        let cfg = e.settings().signal_channels[0].clone();
        assert!(e.copy_stop_reason(&cfg).is_none());
        assert!(
            e.copy_stop_state(-1).is_none(),
            "an unset copy stop keeps no count"
        );
        assert_eq!(sim.snapshot().await.unwrap().positions.len(), 2);
    }
}
