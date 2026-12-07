//! A signal's legs held back behind one the broker had not yet confirmed.
//!
//! Placement sends a basket's legs one at a time. When one leg's broker
//! result does not come back in time (a slow dealer, a phone on mobile data:
//! "trade result deadline exceeded; still awaiting final broker result"),
//! nothing after it is sent, because a second order could double the first.
//! The rest are kept on the basket (`Basket::unsent`, saved with the signal
//! store, so a restart keeps them). The reconcile finds the leg at the broker
//! and adopts it, or learns the broker refused it; either way the channel
//! still wanted its layers, so the rest go then, through the same code, in
//! order, stopping again if another leg is in doubt.
//!
//! Before anything goes, the signal must still be worth placing, by the rules
//! the engine applies to a basket's pending orders: its entry window, the
//! candle or time the channel gave, price reaching the target or stop, the
//! trade closed or cancelled, the channel off, the account disarmed, an
//! opposite trade open with hedging off, the risk cap. When it is not, the
//! legs are dropped and a note says why.
//!
//! Every leg keeps its mutation id, so a pass repeated after a crash replays
//! the ledger's answer and never places a leg twice.
use super::store::{Basket, Unsent};
use super::words::{self, Unsendable};
use crate::engine::{Engine, EngineError};

/// How long legs wait for the broker's answer on an earlier leg before they
/// are let go. The chase looks for five minutes, the reconcile every ten
/// seconds after that; an answer this late belongs to a signal long gone.
pub(crate) const UNSENT_WAIT_MAX_MS: i64 = 15 * 60_000;

impl Engine {
    /// Send, or drop, what each basket is holding back. Cheap when nothing
    /// is; never waits behind a signal being handled (the next pass comes
    /// within a tick or ten seconds).
    pub async fn resume_unsent(&self) {
        if !self
            .signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .any(|b| b.unsent.is_some())
        {
            return;
        }
        let Ok(_guard) = self.signal_dispatch.try_lock() else {
            return;
        };
        let waiting: Vec<String> = self
            .signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .filter(|b| b.unsent.is_some())
            .map(|b| b.id.clone())
            .collect();
        for id in waiting {
            if let Err(e) = self.resume_basket(&id).await {
                tracing::warn!(target: "talyon_core::signals", "{id}: resuming its held-back legs: {e}");
            }
        }
    }

    async fn resume_basket(&self, id: &str) -> Result<(), EngineError> {
        let Some(b) = self
            .signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .find(|b| b.id == id)
            .cloned()
        else {
            return Ok(());
        };
        let Some(u) = b.unsent.clone() else {
            return Ok(());
        };
        let status = self.ledger.mutation_status(&u.after)?;
        let settled = match status.as_deref() {
            Some("succeeded" | "rejected") => true,
            // Sent under another account than the one now connected: wait
            // for it to come back rather than guess.
            Some("suspended") => return Ok(()),
            // Never recorded: nothing of it reached the broker.
            None => true,
            Some(_) => false,
        };
        if !u.legs.is_empty() {
            if let Some(why) = self.unsendable(&b, &u, settled) {
                self.drop_unsent(&b, &u, why);
                return Ok(());
            }
        }
        if !settled {
            return Ok(());
        }
        let mut refused = u.refused.clone();
        if status.as_deref() == Some("rejected") {
            refused.push(self.ledger.mutation_error(&u.after)?.unwrap_or_default());
        }
        if !u.legs.is_empty() {
            if !self.armed() {
                // The owner turned it off: the rest go no further. Any other
                // disarm (a lost lease, a restart still logging in) re-arms
                // on its own, and the legs wait for it; the entry window and
                // the channel's times still bound that wait.
                if self.owner_disarmed() {
                    self.drop_unsent(&b, &u, Unsendable::Disarmed);
                }
                return Ok(());
            }
            // A refusal from a check before the broker is final for that
            // leg's id: never send while one would come back only because
            // something is momentarily off. Wait for the next pass instead.
            if self.basket_in_doubt(&b.id)? || !self.fresh_for(&b.symbol) {
                return Ok(());
            }
        }
        // Everything this basket now has at the broker belongs to it.
        for ticket in &b.tickets {
            self.ledger.record_ownership(
                &self.signal_account(),
                &crate::research::scorecard::Attribution {
                    source: format!("channel:{}", b.channel_id),
                    label: b.channel.clone(),
                    basket: b.id.clone(),
                    symbol: b.symbol.clone(),
                    ticket: *ticket,
                },
            )?;
        }
        tracing::info!(target: "talyon_core::signals", "{}: {} settled ({}), sending the {} leg(s) held back behind it",
            b.id, u.after, status.as_deref().unwrap_or("never sent"), u.legs.len());
        // The record stays until the send is over: were the engine to stop
        // part way, the next pass replays what went (same ids, the ledger's
        // answer) and sends what did not.
        let sent = self.send_legs(&b, u.legs.clone()).await?;
        refused.extend(sent.refused);
        let next = sent.stopped.map(|(after, legs)| Unsent {
            after,
            legs,
            since_ms: crate::engine::now_ms(),
            refused: refused.clone(),
            ..u.clone()
        });
        let awaiting = next.is_some();
        self.set_unsent(&b.id, next);
        if awaiting {
            return Ok(());
        }
        let placed = super::engine_ops::Placement {
            basket: b.id.clone(),
            awaiting: false,
            refused,
            legs: u.total,
        };
        let on = self.basket_tickets(&b.id) > 0;
        if sent.capped > 0 {
            self.tell(
                &b.id,
                &b.channel,
                words::unsent_dropped(&b.symbol, b.side, sent.capped, Unsendable::RiskCap, on),
            );
        }
        let capped = sent.capped;
        if on {
            self.emit(crate::engine::Event::SignalPlaced {
                id: b.id.clone(),
                channel: b.channel.clone(),
                summary: placed.summary(&u.summary),
                title: u.title.clone(),
                symbol: b.symbol.clone(),
            });
        } else {
            if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
                rec.closed_ms = crate::engine::now_ms();
            }
            self.save_signals();
            if capped == 0 || !placed.refused.is_empty() {
                self.tell(
                    &b.id,
                    &b.channel,
                    words::not_placed(&b.symbol, b.side, &placed.refused),
                );
            }
        }
        Ok(())
    }

    /// Why the legs basket `b` holds back are no longer worth sending, if
    /// they are not. The disarmed account is judged only when they would go.
    fn unsendable(&self, b: &Basket, u: &Unsent, settled: bool) -> Option<Unsendable> {
        let now = crate::engine::now_ms();
        if b.closed_ms != 0 {
            return Some(Unsendable::BasketClosed);
        }
        let settings = self.settings();
        let Some(cfg) = settings
            .signal_channels
            .iter()
            .find(|c| c.id == b.channel_id)
        else {
            return Some(Unsendable::ChannelOff);
        };
        if cfg.mode == super::Mode::Off {
            return Some(Unsendable::ChannelOff);
        }
        if cfg.pending_ttl_minutes > 0
            && now - b.opened_ms > cfg.pending_ttl_minutes as i64 * 60_000
        {
            return Some(Unsendable::Expired {
                minutes: cfg.pending_ttl_minutes,
            });
        }
        if b.pending_until_ms > 0 && now >= b.pending_until_ms {
            return Some(Unsendable::CandleClosed);
        }
        if b.close_at_ms > 0 && now >= b.close_at_ms {
            return Some(Unsendable::ClosingTime);
        }
        if !settled && now - u.since_ms > UNSENT_WAIT_MAX_MS {
            return Some(Unsendable::NoAnswer {
                minutes: (UNSENT_WAIT_MAX_MS / 60_000) as u32,
            });
        }
        if !self.opposite_positions(&b.symbol, b.side).is_empty() {
            return Some(Unsendable::Hedging(b.side.opposite()));
        }
        let snap = self.snapshot();
        let quote = snap
            .as_ref()
            .and_then(|s| s.quotes.get(&b.symbol))
            .filter(|q| q.time_ms >= b.opened_ms);
        if let Some(q) = quote {
            let price = if b.side == crate::model::Side::Buy {
                q.bid
            } else {
                q.ask
            };
            let reached = super::basket::targets_reached(&b.targets, price, b.side);
            if reached > 0 {
                return Some(Unsendable::TargetReached(reached));
            }
        }
        if self.move_already_happened(b) {
            return Some(Unsendable::MoveHappened);
        }
        None
    }

    /// Let the held-back legs go, and say why.
    fn drop_unsent(&self, b: &Basket, u: &Unsent, why: Unsendable) {
        self.set_unsent(&b.id, None);
        let on = self.snapshot().is_some_and(|s| {
            b.tickets
                .iter()
                .any(|t| s.position(*t).is_some() || s.order(*t).is_some())
        });
        tracing::info!(target: "talyon_core::signals", "{}: {} held-back leg(s) not sent: {why:?}", b.id, u.legs.len());
        self.tell(
            &b.id,
            &b.channel,
            words::unsent_dropped(&b.symbol, b.side, u.legs.len(), why, on),
        );
    }

    /// Whether the owner disarmed the account, rather than a lost lease or
    /// a restart that has not re-armed yet: only the owner's clears the
    /// intent to be armed.
    pub(crate) fn owner_disarmed(&self) -> bool {
        self.ledger
            .kv_get("arm_intent")
            .ok()
            .flatten()
            .unwrap_or_default()
            .is_empty()
    }

    fn set_unsent(&self, id: &str, unsent: Option<Unsent>) {
        if let Some(rec) = self.signals.lock().unwrap().basket_mut(id) {
            rec.unsent = unsent;
        }
        self.save_signals();
    }

    /// Whether another send of this basket (a leg or an added layer) still
    /// has no broker result.
    fn basket_in_doubt(&self, id: &str) -> Result<bool, EngineError> {
        Ok(self.ledger.uncertain()?.iter().any(|(m, _)| {
            m.strip_prefix(id)
                .is_some_and(|r| r.starts_with("-leg") || r.starts_with("-add-"))
        }))
    }

    /// Whether the account state and this symbol's price are fresh enough
    /// for an entry to pass the engine's own checks.
    fn fresh_for(&self, symbol: &str) -> bool {
        let settings = self.settings();
        let state = self
            .stale_ms()
            .is_some_and(|age| age >= 0 && age <= settings.max_stale_ms as i64);
        let quote = self
            .snapshot()
            .and_then(|s| {
                s.quotes
                    .get(symbol)
                    .map(|q| crate::engine::now_ms() - q.time_ms)
            })
            .is_some_and(|age| age >= -5_000 && age <= settings.max_quote_age_ms as i64);
        state && quote
    }
}
