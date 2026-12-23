//! Provider messages share the engine's broker writer, never a second transport.
use super::inbox::{Inbound, Outcome, Pending, decide};
use super::parse::{Action, Intent};
use super::store::{Basket, ClosureStop, Unsent, UnsentLeg};
use super::words::{self, Resting, Rung, Why, Words};
use super::{Plan, basket};
use crate::candles::Timeframe;
use crate::engine::{Engine, EngineError, MutateRequest};
use crate::model::{BrokerCommand, BrokerResult, OrderKind, Side, SymbolSpec};

const CLOSURE_BUFFER_PIPS: f64 = 50.0;
/// How far past the first entry the stops go once the first target prints.
/// Small and positive: the point is that the trade can no longer lose, not
/// that it banks a particular amount.
/// How long a basket may exist with no ticket recorded before it counts as
/// having placed nothing. Placement records tickets within seconds.
const EMPTY_BASKET_GRACE_MS: i64 = 120_000;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Handled {
    Ignored {
        reason: String,
    },
    Queued {
        id: String,
        channel: String,
        summary: String,
    },
    /// `awaiting`: sent, and the broker's answer on a leg is still awaited;
    /// the rest of the signal follows once it comes. Not a failure. Absent
    /// (false) from engines older than 30 Sep.
    Placed {
        id: String,
        channel: String,
        summary: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        awaiting: bool,
    },
    Managed {
        id: String,
        what: String,
    },
    Failed {
        reason: String,
    },
}

/// What placing a signal came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub basket: String,
    /// Sent, and a leg's broker result is still awaited: the rest of the
    /// signal goes once it settles (see `signals::resume`).
    pub awaiting: bool,
    /// Why each leg the broker, or a check before it, refused did not go.
    pub refused: Vec<String>,
    /// How many legs the signal asked for.
    pub legs: usize,
}

impl Placement {
    /// A placed signal's summary, with what the broker refused of it.
    pub fn summary(&self, summary: &str) -> String {
        format!("{summary}{}", words::some_refused(&self.refused, self.legs))
    }
}

/// What sending a basket's legs in order came to.
pub(crate) struct Sent {
    pub refused: Vec<String>,
    /// Stopped on this leg, whose broker result is not yet known, with what
    /// was still to go after it.
    pub stopped: Option<(String, Vec<UnsentLeg>)>,
    /// Legs not sent because the account's risk cap refused one of them.
    pub capped: usize,
}

/// A signal in a sentence: "Buy gold at 2898.00, 0.02 lots. Stop 2888.00, target 2908.00."
pub fn summarise(plan: &Plan) -> String {
    words::plan_summary(plan)
}

#[derive(Debug, Clone, Default, serde::Deserialize, serde::Serialize)]
pub struct Edit {
    pub entries: Option<Vec<f64>>,
    pub stop: Option<f64>,
    pub targets: Option<Vec<f64>>,
    pub size_multiple: Option<f64>,
}

const IN_FLIGHT: &str = "an earlier change to this ticket is still with the broker";

impl Engine {
    /// The highest number of `b`'s current targets reached so far, noting
    /// `now` if it is higher. Forgotten when the targets change.
    fn targets_hit(&self, b: &Basket, now: usize) -> usize {
        let key = format!("tp_hit:{}", b.id);
        let stamp = b
            .targets
            .iter()
            .map(|t| format!("{t:.5}"))
            .collect::<Vec<_>>()
            .join(",");
        let kept = self
            .ledger
            .kv_get(&key)
            .ok()
            .flatten()
            .and_then(|raw| {
                raw.split_once('|')
                    .filter(|(s, _)| *s == stamp)
                    .and_then(|(_, n)| n.parse::<usize>().ok())
            })
            .unwrap_or(0)
            .min(b.targets.len());
        if now > kept {
            let _ = self.ledger.kv_set(&key, &format!("{stamp}|{now}"));
        }
        now.max(kept)
    }

    /// A channel's mode after its auto-cull standing is applied. When the
    /// policy is off, or the channel has earned its place, this is just its
    /// configured mode; a held channel's `Auto` becomes `Notify`.
    pub(crate) fn effective_channel_mode(&self, cfg: &super::ChannelConfig) -> super::Mode {
        let standing = self.channel_standings.read().unwrap();
        let verdict = standing
            .get(&cfg.id)
            .cloned()
            .unwrap_or(super::standing::Standing::Admitted);
        let policy = self.settings().auto_cull;
        let approved = !policy.ask_first || policy.approved_holds.contains(&cfg.id);
        super::standing::effective_mode(cfg.mode, &verdict, approved)
    }

    pub fn signal_account(&self) -> String {
        self.snapshot()
            .map(|s| format!("{}:{}", s.server, s.login))
            .unwrap_or_else(|| "disconnected".into())
    }
    pub async fn on_signal(&self, msg: Inbound) -> Handled {
        let _guard = self.signal_dispatch.lock().await;
        let msg = self.route_topic(msg);
        let account = self.signal_account();
        let receipt = match self
            .ledger
            .receive_signal(&account, &msg, crate::engine::now_ms())
        {
            Ok(r) => r,
            Err(e) => {
                return Handled::Failed {
                    reason: format!("cannot persist signal: {e}"),
                };
            }
        };
        let super::journal::Receipt::Fresh(id) = receipt else {
            let super::journal::Receipt::Previous(previous) = receipt else {
                unreachable!()
            };
            return previous;
        };
        let result = self.handle_signal(msg).await;
        if let Err(e) = self.ledger.finish_signal(id, &result) {
            return Handled::Failed {
                reason: format!(
                    "outcome uncertain: receipt persistence failed: {e}; do not resend"
                ),
            };
        }
        result
    }

    /// A post in a forum topic, moved onto the topic's own channel (see
    /// `topics`): each trader's topic is a channel with its own mode. A topic
    /// seen for the first time is added beside its group, set up as the group
    /// is but off, so nothing new trades until the owner turns it on. A post
    /// that edits or answers something kept under the group's own id, or in a
    /// topic whose trade is still open under the group, stays there: trades
    /// taken before topics were channels are managed to the end as before.
    pub(crate) fn route_topic(&self, mut msg: Inbound) -> Inbound {
        let key = super::topics::channel_key(msg.channel_id, msg.topic_id);
        if key == msg.channel_id {
            return msg;
        }
        let (parent, t) = (msg.channel_id, msg.topic_id);
        {
            let store = self.signals.lock().unwrap();
            let answers = msg.answers();
            let under_parent = |id: i64| {
                store.baskets.iter().any(|b| {
                    b.channel_id == parent && (b.message_id == id || b.answers == Some(id))
                }) || store
                    .pending
                    .iter()
                    .any(|p| p.channel_id == parent && p.message_id == id)
            };
            let open_in_topic = store
                .baskets
                .iter()
                .any(|b| b.channel_id == parent && b.closed_ms == 0 && b.topic_id == t);
            if open_in_topic
                || answers.is_some_and(under_parent)
                || (msg.edited && under_parent(msg.message_id))
            {
                return msg;
            }
        }
        let settings = self.settings();
        let parent_cfg = settings
            .signal_channels
            .iter()
            .find(|c| c.id == parent)
            .cloned();
        let name = match settings.signal_channels.iter().find(|c| c.id == key) {
            Some(c) => {
                let titled = msg
                    .topic
                    .as_deref()
                    .map(str::trim)
                    .filter(|x| !x.is_empty());
                match (titled, &parent_cfg) {
                    // The title arrived after the topic was added as "Topic N".
                    (Some(title), Some(p))
                        if super::topics::is_placeholder_name(&c.name, t.unwrap_or(0)) =>
                    {
                        let name = super::topics::topic_name(Some(title), t.unwrap_or(0), &p.name);
                        let mut next = settings.clone();
                        if let Some(c) = next.signal_channels.iter_mut().find(|c| c.id == key) {
                            c.name = name.clone();
                        }
                        if let Err(e) = self.update_settings(next) {
                            tracing::warn!(target: "talyon_core::signals", "topic {key} not renamed: {e}");
                        }
                        name
                    }
                    _ => c.name.clone(),
                }
            }
            None => match parent_cfg {
                Some(p) => {
                    // A trader we have read gets his own markets and rules
                    // (`profiles`), on the group's sizing; any other is the
                    // group's row as it is.
                    let profile = super::profiles::topic_profile(&p, key);
                    let titled = msg.topic.as_deref().is_some_and(|x| !x.trim().is_empty());
                    let mut c = profile.clone().unwrap_or_else(|| p.clone());
                    c.id = key;
                    if titled || profile.is_none() {
                        c.name = super::topics::topic_name(
                            msg.topic.as_deref(),
                            t.unwrap_or(0),
                            &p.name,
                        );
                    }
                    c.mode = super::Mode::Off;
                    c.copy_stop = super::copy_stop::CopyStop::default();
                    let name = c.name.clone();
                    let mut next = settings.clone();
                    next.signal_channels.push(c);
                    match self.update_settings(next) {
                        Ok(()) => {
                            tracing::info!(target: "talyon_core::signals", "new forum topic {name}: added, off")
                        }
                        Err(e) => {
                            tracing::warn!(target: "talyon_core::signals", "forum topic {name} not added: {e}")
                        }
                    }
                    name
                }
                None => msg.channel.clone(),
            },
        };
        msg.channel_id = key;
        msg.channel = name;
        msg
    }

    async fn handle_signal(&self, msg: Inbound) -> Handled {
        let handled = self.handle_message(msg.clone()).await;
        // A post that offers both sides and says so ("whichever hits"): the
        // side just handled rests with the other, and
        // whichever fills first cancels the other (see manage_signal_baskets).
        let first = match &handled {
            Handled::Placed { id, .. }
            | Handled::Managed { id, .. }
            | Handled::Queued { id, .. } => id.clone(),
            _ => return handled,
        };
        if msg.edited {
            return handled;
        }
        let Some(cfg) = self
            .settings()
            .signal_channels
            .iter()
            .find(|c| c.id == msg.channel_id)
            .cloned()
        else {
            return handled;
        };
        let reference = self
            .snapshot()
            .and_then(|s| s.quotes.get(&cfg.default_symbol).map(|q| q.mid()))
            .unwrap_or(0.0);
        let Intent::Open(draft) = super::parse::read(
            super::topics::channel_key(msg.channel_id, msg.topic_id),
            &msg.text,
            &cfg.dialect,
            &cfg.default_symbol,
            reference,
        ) else {
            return handled;
        };
        let Some(other) = draft.either else {
            return handled;
        };
        match self
            .other_side(
                &cfg,
                &msg,
                &first,
                *other,
                matches!(handled, Handled::Queued { .. }),
            )
            .await
        {
            Ok(what) => {
                tracing::info!(target: "talyon_core::signals", "{} #{}: the other side: {what}", msg.channel, msg.message_id)
            }
            Err(e) => {
                tracing::warn!(target: "talyon_core::signals", "{} #{}: the other side was not placed: {e}", msg.channel, msg.message_id)
            }
        }
        handled
    }

    /// The other side of a two-sided post, after the first was handled as
    /// `first` (a basket, or a queued signal): queued beside it when the
    /// first waits for the owner, otherwise placed -- or, when a bare call
    /// on that side is on, that call completed -- and linked to the first.
    /// It does not count against the channel's basket limit: the two sides
    /// are one idea, and only one of them can fill.
    async fn other_side(
        &self,
        cfg: &super::ChannelConfig,
        msg: &Inbound,
        first: &str,
        draft: super::parse::Draft,
        queued: bool,
    ) -> Result<String, EngineError> {
        let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
        let symbol = self.broker_symbol(if draft.symbol.is_empty() {
            &cfg.default_symbol
        } else {
            &draft.symbol
        });
        let spec = snap
            .specs
            .get(&symbol)
            .cloned()
            .ok_or_else(|| EngineError::Invalid("missing_broker_symbol_spec".into()))?;
        let market = snap.quotes.get(&symbol).map(|q| q.mid()).unwrap_or(0.0);
        let plan = super::plan(
            &draft,
            cfg,
            &spec,
            snap.equity,
            market,
            self.settings().signals_keep_all_layers,
        )
        .map_err(|why| EngineError::Invalid(super::inbox::describe(&why)))?;
        let at_ms = if msg.at_ms > 0 {
            msg.at_ms
        } else {
            crate::engine::now_ms()
        };
        if self.plan_move_already_happened(&plan, at_ms, None, true, true) {
            return Ok("skipped: TP1 or stop already hit before entry".into());
        }
        let (chan, id) = (msg.channel_id.unsigned_abs(), msg.message_id);
        let opposite = self.opposite_positions(&plan.symbol, plan.side);
        if queued
            || !opposite.is_empty()
            || self.effective_channel_mode(cfg) != super::Mode::Auto
            || msg.voice
        {
            // Approved, it becomes "bkt-..-b", linked to the first side's
            // basket (see approve_signal).
            let pending = format!("sig-{chan}-{id}-b");
            let summary = with_opposite(summarise(&plan), &opposite, plan.side);
            let plan_words = plan.clone();
            let risk = plan.risk_cash;
            let posted = self.fresh_posted_price(&plan.symbol);
            {
                let mut store = self.signals.lock().unwrap();
                store.pending.retain(|p| p.id != pending);
                store.pending.push(Pending {
                    parent_basket: None,
                    id: pending.clone(),
                    channel_id: msg.channel_id,
                    channel: msg.channel.clone(),
                    message_id: msg.message_id,
                    at_ms: if msg.at_ms > 0 {
                        msg.at_ms
                    } else {
                        crate::engine::now_ms()
                    },
                    text: msg.text.clone(),
                    plan,
                    draft,
                    decided: None,
                    opposite: opposite.clone(),
                    reply_to: msg.reply_to,
                    topic_id: msg.topic_id,
                });
                if let Some(p) = posted {
                    store.posted_prices.insert(pending.clone(), p);
                }
            }
            self.save_signals();
            self.emit(crate::engine::Event::SignalQueued {
                id: pending.clone(),
                channel: msg.channel.clone(),
                summary,
                risk_cash: risk,
                title: words::queued_title(&plan_words),
                symbol: plan_words.symbol.clone(),
                opposite,
            });
            return Ok(format!("queued as {pending}, with {first}"));
        }
        if let Some(b) = self.bare_call_for(msg.channel_id, &plan) {
            let done = self.complete_bare_call(&b, &plan, msg).await;
            self.link_pair(first, &b.id);
            return Ok(format!(
                "completed {} and linked it to {first}: {done:?}",
                b.id
            ));
        }
        let placed = self
            .place_basket_as(
                &plan,
                msg,
                &format!("bkt-{chan}-{id}-b"),
                Some(first.to_string()),
            )
            .await?;
        self.announce(&placed, &plan, &msg.channel);
        Ok(format!(
            "{} {}, linked to {first}",
            if placed.awaiting { "sent" } else { "placed" },
            placed.basket
        ))
    }

    /// Tell the phone a signal went on ("Gold buy placed"), or went and
    /// waits for the broker to confirm it ("Gold buy sent, awaiting broker").
    fn announce(&self, placed: &Placement, plan: &Plan, channel: &str) {
        let summary = summarise(plan);
        let (id, channel, symbol) = (
            placed.basket.clone(),
            channel.to_string(),
            plan.symbol.clone(),
        );
        self.emit(if placed.awaiting {
            crate::engine::Event::SignalSent {
                id,
                channel,
                summary: words::sent_body(&summary),
                title: words::sent_title(&plan.symbol, plan.side),
                symbol,
            }
        } else {
            crate::engine::Event::SignalPlaced {
                id,
                channel,
                summary: placed.summary(&summary),
                title: words::placed_title(plan),
                symbol,
            }
        });
    }

    /// Link two baskets as the sides of one post, where both are known.
    fn link_pair(&self, a: &str, b: &str) {
        {
            let mut store = self.signals.lock().unwrap();
            if !store.baskets.iter().any(|x| x.id == a) || !store.baskets.iter().any(|x| x.id == b)
            {
                return;
            }
            if let Some(x) = store.basket_mut(a) {
                x.pair = Some(b.to_string());
            }
            if let Some(x) = store.basket_mut(b) {
                x.pair = Some(a.to_string());
            }
        }
        self.save_signals();
    }

    /// The other side of a two-sided post, while it is still open.
    fn open_partner(&self, b: &Basket) -> Option<Basket> {
        let store = self.signals.lock().unwrap();
        store
            .baskets
            .iter()
            .find(|x| {
                x.closed_ms == 0
                    && x.id != b.id
                    && (b.pair.as_deref() == Some(x.id.as_str())
                        || x.pair.as_deref() == Some(b.id.as_str()))
            })
            .cloned()
    }

    async fn handle_message(&self, msg: Inbound) -> Handled {
        let cfg = self
            .settings()
            .signal_channels
            .iter()
            .find(|c| c.id == msg.channel_id)
            .cloned();
        // Read by where it was written: a topic's post kept under its group
        // (a trade taken before topics were channels) still speaks its topic's words.
        let reader_id = super::topics::channel_key(msg.channel_id, msg.topic_id);
        let snap = self.snapshot();
        let default_symbol = cfg
            .as_ref()
            .map(|c| c.default_symbol.as_str())
            .unwrap_or("");
        let default_reference = snap
            .as_ref()
            .and_then(|s| s.quotes.get(default_symbol).map(|q| q.mid()))
            .unwrap_or(0.0);
        // What the channel said before this message decides how it reads: a
        // call it said not to take ("skip the next signals"), or
        // the block after "change sell" as the new call. Fresh messages
        // only; an edit is the same message read again.
        let mut msg = msg;
        // In a forum a post at the top of a topic names the topic as its
        // reply. It answers no post: read it as standalone, as a post in any
        // other channel is, and keep the topic for whose trade it means.
        if msg.topic_id.is_some() && msg.answers().is_none() {
            msg.reply_to = None;
        }
        let mut replaces = false;
        if let (Some(c), false) = (&cfg, msg.edited) {
            let fresh = !self
                .signals
                .lock()
                .unwrap()
                .seen_for(msg.channel_id)
                .contains(&msg.message_id);
            if fresh {
                let at = if msg.at_ms > 0 {
                    msg.at_ms
                } else {
                    crate::engine::now_ms()
                } / 1000;
                let read = {
                    let mut store = self.signals.lock().unwrap();
                    let context = store.contexts.entry(c.id).or_default();
                    super::parse::in_context(
                        reader_id,
                        &msg.text,
                        &c.dialect,
                        &c.default_symbol,
                        default_reference,
                        at,
                        context,
                    )
                };
                match read {
                    super::parse::InContext::Skip => {
                        self.signals
                            .lock()
                            .unwrap()
                            .mark_seen(msg.channel_id, msg.message_id);
                        self.save_signals();
                        tracing::info!(target: "talyon_core::signals", "{} #{}: the channel said not to take this call", msg.channel, msg.message_id);
                        return Handled::Ignored {
                            reason: "the channel said not to take this call".into(),
                        };
                    }
                    super::parse::InContext::ReadAs { text, replaces: r } => {
                        tracing::info!(target: "talyon_core::signals", "{} #{}: read with what came before as {:?}", msg.channel, msg.message_id, text);
                        msg.text = text;
                        replaces = r;
                    }
                    super::parse::InContext::AsWritten => {}
                }
                self.save_signals();
            }
        }
        let replacement = replaces || super::parse::is_replacement(&msg.text);
        let parsed = cfg.as_ref().map(|c| {
            super::parse::read(
                reader_id,
                &msg.text,
                &c.dialect,
                &c.default_symbol,
                default_reference,
            )
        });
        // Posted while this engine was off: it opens nothing and adds nothing.
        if msg.late
            && (!matches!(parsed, Some(Intent::Manage(_)))
                || cfg.as_ref().is_some_and(|c| {
                    super::parse::read_layer(reader_id, &msg.text, &c.dialect, default_reference)
                        .is_some()
                }))
        {
            return Handled::Ignored {
                reason: "posted while the engine was off: too late to trade".into(),
            };
        }
        let mut symbol = match &parsed {
            Some(Intent::Open(draft)) if !draft.symbol.is_empty() => draft.symbol.clone(),
            _ => default_symbol.to_string(),
        };
        // A channel that re-prices by posting again: its new call replaces
        // its unfilled call on the same side, before the basket limit is
        // counted. A bare call's own full block completes it instead.
        if let (Some(Intent::Open(d)), Some(c)) = (&parsed, &cfg) {
            if msg.reply_to.is_none() && !msg.edited && super::parse::reprices_dialect(&c.dialect) {
                let now = crate::engine::now_ms();
                let stale: Vec<Basket> = self
                    .signals
                    .lock()
                    .unwrap()
                    .baskets
                    .iter()
                    .filter(|b| {
                        b.channel_id == msg.channel_id
                            && b.closed_ms == 0
                            && Some(b.side) == d.side
                            && b.message_id != msg.message_id
                    })
                    .filter(|b| !(b.bare && now - b.opened_ms <= 15 * 60_000))
                    .cloned()
                    .collect();
                for b in stale.into_iter().filter(|b| self.basket_legs(b).is_empty()) {
                    match self.cancel_basket_pending(&b).await {
                        Ok(n) => {
                            if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
                                rec.closed_ms = now;
                            }
                            self.save_signals();
                            tracing::info!(target: "talyon_core::signals", "{}: re-priced by #{}, cancelled {n} resting leg(s)", b.id, msg.message_id);
                        }
                        Err(e) => self.cancel_failed(&b, "re-priced by a new call", &e),
                    }
                }
            }
        }
        // A new post offering both sides replaces the channel's earlier one
        // whose sides have not filled: a channel may re-price a two-sided post a
        // minute later.
        if let (Some(Intent::Open(d)), false) = (&parsed, msg.edited) {
            if d.either.is_some() && msg.reply_to.is_none() {
                let offers: Vec<Basket> = self
                    .signals
                    .lock()
                    .unwrap()
                    .baskets
                    .iter()
                    .filter(|b| {
                        b.channel_id == msg.channel_id
                            && b.closed_ms == 0
                            && b.pair.is_some()
                            && b.message_id != msg.message_id
                    })
                    .cloned()
                    .collect();
                for b in offers
                    .into_iter()
                    .filter(|b| self.basket_legs(b).is_empty())
                {
                    if self
                        .open_partner(&b)
                        .is_some_and(|p| !self.basket_legs(&p).is_empty())
                    {
                        continue;
                    }
                    match self.cancel_basket_pending(&b).await {
                        Ok(n) => {
                            if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
                                rec.closed_ms = crate::engine::now_ms();
                            }
                            self.save_signals();
                            tracing::info!(target: "talyon_core::signals", "{}: two-sided post replaced by #{}, cancelled {n}", b.id, msg.message_id);
                        }
                        Err(e) => self.cancel_failed(&b, "replaced by a new two-sided post", &e),
                    }
                }
            }
        }
        let (seen, open) = {
            let store = self.signals.lock().unwrap();
            // A later edit cannot undo the owner's rejection/approval or a
            // withdrawal. Edits to a placed basket still reach its management.
            let has_basket = store
                .baskets
                .iter()
                .any(|b| b.channel_id == msg.channel_id && b.message_id == msg.message_id);
            if !has_basket
                && store.pending.iter().any(|p| {
                    p.channel_id == msg.channel_id
                        && p.message_id == msg.message_id
                        && p.decided.is_some()
                })
            {
                return Handled::Ignored {
                    reason: "signal_already_decided".into(),
                };
            }
            let mut open = super::inbox::Open::default();
            let open_ids: Vec<&str> = store
                .baskets
                .iter()
                .filter(|b| b.channel_id == msg.channel_id && b.closed_ms == 0)
                .map(|b| b.id.as_str())
                .collect();
            // In a forum, the post a call answered finds its trade too (a short
            // split call for the trade idea posted under it), unless that
            // post is itself a call.
            for b in store
                .baskets
                .iter()
                .filter(|b| b.channel_id == msg.channel_id && b.topic_id.is_some())
            {
                if let Some(a) = b.answers {
                    open.by_message.insert((b.channel_id, a), b.id.clone());
                }
            }
            for b in store
                .baskets
                .iter()
                .filter(|b| b.channel_id == msg.channel_id)
            {
                open.by_message
                    .insert((b.channel_id, b.message_id), b.id.clone());
                if let (0, Some(source)) = (b.closed_ms, &b.source) {
                    open.sources.insert(b.id.clone(), source.clone());
                }
                if b.closed_ms == 0 {
                    open.latest.insert(b.channel_id, b.id.clone());
                    // The two sides of a post that offered both are one idea:
                    // counted once, at the first side.
                    let second = b
                        .pair
                        .as_deref()
                        .and_then(|p| open_ids.iter().position(|x| *x == p))
                        .is_some_and(|i| {
                            open_ids
                                .iter()
                                .position(|x| *x == b.id)
                                .is_some_and(|me| i < me)
                        });
                    if !second {
                        *open.counts.entry(b.channel_id).or_default() += 1;
                    }
                    open.by_channel
                        .entry(b.channel_id)
                        .or_default()
                        .push(b.id.clone());
                    if b.bare && crate::engine::now_ms() - b.opened_ms <= Self::BARE_CALL_WINDOW_MS
                    {
                        open.bare_sides
                            .entry(b.channel_id)
                            .or_default()
                            .push(b.side);
                    }
                }
            }
            // A trade taken again on its trader's word ("Re enter" under the
            // call) answers that call: while it is open, the call's replies
            // manage it, not the trade the call opened first and that is over.
            for b in store.baskets.iter().filter(|b| {
                b.channel_id == msg.channel_id && b.closed_ms == 0 && b.topic_id.is_some()
            }) {
                if let Some(a) = b.answers {
                    let first_closed = open
                        .by_message
                        .get(&(b.channel_id, a))
                        .and_then(|id| store.baskets.iter().find(|x| &x.id == id))
                        .is_some_and(|x| x.closed_ms != 0);
                    if first_closed {
                        open.by_message.insert((b.channel_id, a), b.id.clone());
                    }
                }
            }
            // Traders stepping away after losses, and per-day trade counts, as their rules say.
            if let Some(c) = cfg.as_ref() {
                let now = crate::engine::now_ms() / 1000;
                let today_start_ms = now.div_euclid(86_400) * 86_400 * 1000;
                for (source, rules) in &c.source_rules {
                    if let Some(until) = rules.cool_off.and_then(|r| {
                        super::source_rules::cooling_off(&store.results_for(c.id, source), &r, now)
                    }) {
                        open.cooling.insert(source.clone(), until);
                    }
                    if rules.max_trades_per_day.is_some() {
                        let count = store
                            .baskets
                            .iter()
                            .filter(|b| {
                                b.channel_id == c.id
                                    && b.opened_ms >= today_start_ms
                                    && b.source
                                        .as_deref()
                                        .is_some_and(|s| s.eq_ignore_ascii_case(source))
                            })
                            .count() as u32;
                        open.trades_today.insert(source.clone(), count);
                    }
                }
            }
            // A post at the top of a forum topic means that topic's trades.
            if let (Some(topic), None) = (msg.topic_id, msg.reply_to) {
                let here: Vec<&super::store::Basket> = store
                    .baskets
                    .iter()
                    .filter(|b| {
                        b.channel_id == msg.channel_id
                            && b.closed_ms == 0
                            && b.topic_id == Some(topic)
                    })
                    .collect();
                match here.last() {
                    Some(b) => {
                        open.latest.insert(msg.channel_id, b.id.clone());
                    }
                    None => {
                        open.latest.remove(&msg.channel_id);
                    }
                }
                open.by_channel
                    .insert(msg.channel_id, here.iter().map(|b| b.id.clone()).collect());
                let since = crate::engine::now_ms() - super::inbox::LOOSE_POST_SECS * 1000;
                open.topic_recent = here
                    .iter()
                    .filter(|b| b.opened_ms >= since)
                    .map(|b| b.id.clone())
                    .collect();
                open.topic_ideas = Some(
                    here.iter()
                        .filter(|b| {
                            !b.pair.as_deref().is_some_and(|p| {
                                here.iter().position(|x| x.id == p).is_some_and(|i| {
                                    here.iter()
                                        .position(|x| x.id == b.id)
                                        .is_some_and(|me| i < me)
                                })
                            })
                        })
                        .count(),
                );
            }
            // "Same level": the channel's most recent call, read again from its
            // own message, is the order.
            if let (Some(Intent::Again | Intent::AgainAt(_)), Some(c)) = (&parsed, cfg.as_ref()) {
                let account = self.signal_account();
                let read_call = |text: &str| match super::parse::read(
                    reader_id,
                    text,
                    &c.dialect,
                    &c.default_symbol,
                    default_reference,
                ) {
                    Intent::Open(d) => Some(d),
                    _ => None,
                };
                let call = if let (Some(_), Some(reply)) = (msg.topic_id, msg.answers()) {
                    // In a forum, "Re enter" under a call means that call:
                    // up the replies to the post that made it. Only once its
                    // trade is over (while it runs, it is a reminder), and only
                    // while price has not gone through its stop.
                    let mut cursor = reply;
                    let mut found = None;
                    for _ in 0..16 {
                        let Ok(Some(m)) =
                            self.ledger.signal_message(&account, msg.channel_id, cursor)
                        else {
                            break;
                        };
                        if let Some(d) = read_call(&m.text) {
                            found = Some((cursor, d));
                            break;
                        }
                        match m.answers() {
                            Some(up) => cursor = up,
                            None => break,
                        }
                    }
                    found
                        .filter(|(id, _)| {
                            !store.baskets.iter().any(|b| {
                                b.channel_id == msg.channel_id
                                    && b.closed_ms == 0
                                    && (b.message_id == *id || b.answers == Some(*id))
                            })
                        })
                        .map(|(_, d)| d)
                        .filter(|d| {
                            super::reentry_valid(
                                d,
                                snap.as_ref()
                                    .and_then(|s| {
                                        s.quotes.get(if d.symbol.is_empty() {
                                            &c.default_symbol
                                        } else {
                                            &d.symbol
                                        })
                                    })
                                    .map(|q| q.mid())
                                    .unwrap_or(0.0),
                            )
                        })
                } else {
                    // Only once that call's trade is over: while it runs, "still
                    // active" is a reminder, not a second trade. In a forum,
                    // the last call in this trader's topic, never another's.
                    let last = store
                        .baskets
                        .iter()
                        .filter(|b| {
                            b.channel_id == msg.channel_id
                                && (msg.topic_id.is_none() || b.topic_id == msg.topic_id)
                        })
                        .max_by_key(|b| b.opened_ms)
                        .filter(|b| b.closed_ms != 0);
                    // A trade taken again ("Re enter") was opened by a post
                    // that reads as no call: the call it answered is the one.
                    let call_of = |id: i64| {
                        self.ledger
                            .signal_message(&account, msg.channel_id, id)
                            .ok()
                            .flatten()
                            .and_then(|m| read_call(&m.text))
                    };
                    last.and_then(|b| call_of(b.message_id).or_else(|| b.answers.and_then(call_of)))
                };
                if let Some(d) = call {
                    if !d.symbol.is_empty() {
                        symbol = d.symbol.clone();
                    }
                    open.last_call.insert(msg.channel_id, d);
                }
            }
            // Resolve reply chains only within this channel and recorded history.
            if let Some(reply) = msg.reply_to {
                let mut cursor = reply;
                let mut visited = std::collections::HashSet::new();
                for _ in 0..16 {
                    if !visited.insert(cursor) {
                        break;
                    }
                    if let Some(id) = open.by_message.get(&(msg.channel_id, cursor)).cloned() {
                        open.by_message.insert((msg.channel_id, reply), id);
                        break;
                    }
                    if let Ok(Some(id)) = self.ledger.signal_basket_reference(
                        &self.signal_account(),
                        msg.channel_id,
                        cursor,
                    ) {
                        if store
                            .baskets
                            .iter()
                            .any(|b| b.id == id && b.channel_id == msg.channel_id)
                        {
                            open.by_message.insert((msg.channel_id, reply), id);
                            break;
                        }
                    }
                    cursor = match self.ledger.signal_message(
                        &self.signal_account(),
                        msg.channel_id,
                        cursor,
                    ) {
                        Ok(Some(parent)) => match parent.reply_to {
                            Some(id) => id,
                            None => break,
                        },
                        _ => break,
                    };
                }
            }
            if matches!(parsed, Some(Intent::Manage(_))) || msg.edited {
                let basket_id = open.target(&msg);
                if let Some(b) = basket_id.and_then(|id| store.baskets.iter().find(|b| &b.id == id))
                {
                    symbol = b.symbol.clone();
                }
            }
            (store.seen_for(msg.channel_id).to_vec(), open)
        };
        // The call names the market its own way ("NASDAQ" reads as NAS100);
        // the broker may list it under another name (NAS100.r, USTEC).
        let symbol = self.broker_symbol(&symbol);
        let spec = snap
            .as_ref()
            .and_then(|s| s.specs.get(&symbol))
            .cloned()
            .unwrap_or_default();
        let equity = snap.as_ref().map(|s| s.equity).unwrap_or(0.0);
        let reference = snap
            .as_ref()
            .and_then(|s| s.quotes.get(&symbol).map(|q| q.mid()))
            .unwrap_or(0.0);
        let keep_all_layers = self.settings().signals_keep_all_layers;
        let layer_basket = cfg
            .as_ref()
            .and_then(|c| super::parse::read_layer(reader_id, &msg.text, &c.dialect, reference))
            .and_then(|_| open.target(&msg))
            .and_then(|id| {
                self.signals
                    .lock()
                    .unwrap()
                    .baskets
                    .iter()
                    .find(|b| &b.id == id && b.closed_ms == 0)
                    .cloned()
            });
        let outcome = if let (Some(b), Some(c)) = (&layer_basket, &cfg) {
            // The trader's own rules: a layer is taken when it is called.
            let c = &c.for_source(b.source.as_deref());
            if c.mode == super::Mode::Off {
                Outcome::Ignore(super::inbox::Ignored::ChannelOff)
            } else if !c.follow_management {
                Outcome::Ignore(super::inbox::Ignored::NotFollowingManagement)
            } else if seen.contains(&msg.message_id) {
                Outcome::Ignore(super::inbox::Ignored::AlreadySeen)
            } else if b.tickets.len() >= c.max_layers || !c.accept_relayers {
                // A relayer post re-posted to correct a call
                // whose layers are all on: no room for layers, but its stop and
                // targets still reach the trade. The same for a channel set
                // not to add relayer layers at all.
                let amend: Vec<Action> = match &parsed {
                    Some(Intent::Manage(a)) => a
                        .iter()
                        .filter(|x| {
                            matches!(
                                x,
                                Action::SetStop(_) | Action::SetTargets(_) | Action::StopPips(_)
                            )
                        })
                        .cloned()
                        .collect(),
                    _ => Vec::new(),
                };
                let why = if c.accept_relayers {
                    "basket layer limit reached"
                } else {
                    "this channel is set not to add relayer layers"
                };
                if amend.is_empty() {
                    Outcome::Ignore(super::inbox::Ignored::Refused(why.into()))
                } else {
                    Outcome::Manage {
                        basket: b.id.clone(),
                        actions: amend,
                    }
                }
            } else {
                // A relayer post with a stop and targets: the same message sets the
                // trade's stop and targets. Those go first, so the layers carry them.
                let amend: Vec<Action> = match &parsed {
                    Some(Intent::Manage(a)) => a
                        .iter()
                        .filter(|x| {
                            matches!(
                                x,
                                Action::SetStop(_) | Action::SetTargets(_) | Action::StopPips(_)
                            )
                        })
                        .cloned()
                        .collect(),
                    _ => Vec::new(),
                };
                let b = &if amend.is_empty() {
                    b.clone()
                } else {
                    if let Err(e) = self.manage_basket(&b.id, &amend).await {
                        tracing::warn!(target: "talyon_core::signals", "{}: stop/targets with the layer: {e}", b.id);
                    }
                    self.signals
                        .lock()
                        .unwrap()
                        .baskets
                        .iter()
                        .find(|x| x.id == b.id)
                        .cloned()
                        .unwrap_or_else(|| b.clone())
                };
                let layer_spec = snap
                    .as_ref()
                    .and_then(|s| s.specs.get(&b.symbol))
                    .cloned()
                    .unwrap_or_default();
                let price = snap
                    .as_ref()
                    .and_then(|s| s.quotes.get(&b.symbol))
                    .map(|q| q.mid())
                    .unwrap_or(0.0);
                let (entries, entry_is_range) =
                    super::parse::read_layer(reader_id, &msg.text, &c.dialect, price).unwrap();
                // A layer already resting or filled is not added again: a call
                // re-posted to correct it names the layers it already has.
                let pip = layer_spec.pip_size();
                let held: Vec<f64> = snap
                    .as_ref()
                    .map(|s| {
                        s.positions
                            .iter()
                            .filter(|p| b.tickets.contains(&p.ticket))
                            .map(|p| p.price_open)
                            .chain(
                                s.orders
                                    .iter()
                                    .filter(|o| b.tickets.contains(&o.ticket))
                                    .map(|o| o.price),
                            )
                            .collect()
                    })
                    .unwrap_or_default();
                let named = entries.len();
                let entries: Vec<f64> = if entry_is_range {
                    entries
                } else {
                    entries
                        .into_iter()
                        .filter(|e| !held.iter().any(|h| (h - e).abs() <= 2.0 * pip))
                        .collect()
                };
                // Every layer it names is already on: its stop and targets were
                // applied above, and there is nothing to place.
                if !entry_is_range && named > 0 && entries.is_empty() {
                    Outcome::Ignore(super::inbox::Ignored::Refused(
                        "its layers are already on".into(),
                    ))
                } else {
                    let draft = super::parse::Draft {
                        symbol: b.symbol.clone(),
                        side: Some(b.side),
                        entries,
                        entry_is_range,
                        stop: Some(b.stop),
                        targets: b.targets.clone(),
                        size_multiple: 1.0,
                        ..Default::default()
                    };
                    // The new layers carry what is left of the basket's risk, not a
                    // whole trade's: what is already on counts against the budget.
                    let room = c.max_layers.saturating_sub(b.tickets.len()).max(1);
                    let mut layer_cfg = c.clone();
                    layer_cfg.max_layers = room;
                    let used: f64 = snap
                        .as_ref()
                        .map(|s| {
                            s.positions
                                .iter()
                                .filter(|p| b.tickets.contains(&p.ticket))
                                .map(|p| (p.price_open, p.volume))
                                .chain(
                                    s.orders
                                        .iter()
                                        .filter(|o| b.tickets.contains(&o.ticket))
                                        .map(|o| (o.price, o.volume)),
                                )
                                .filter_map(|(e, v)| {
                                    crate::execution::loss_to_stop(&layer_spec, e, b.stop, v).ok()
                                })
                                .sum()
                        })
                        .unwrap_or(0.0);
                    let budget = equity * c.risk_pct / 100.0;
                    if budget > 0.0 {
                        layer_cfg.risk_pct = c.risk_pct * (1.0 - used / budget).max(0.0);
                    }
                    match super::plan(
                        &draft,
                        &layer_cfg,
                        &layer_spec,
                        equity,
                        price,
                        keep_all_layers,
                    ) {
                        Ok(p)
                            if self.effective_channel_mode(c) == super::Mode::Auto
                                && !msg.voice =>
                        {
                            Outcome::Place(Box::new(p))
                        }
                        Ok(p) => Outcome::Ask(Box::new(p), Box::new(draft)),
                        Err(e) => Outcome::Ignore(super::inbox::Ignored::Refused(
                            super::inbox::describe(&e),
                        )),
                    }
                }
            }
        } else if cfg.as_ref().is_some_and(|c| {
            c.mode != super::Mode::Off
                && super::parse::read_layer(reader_id, &msg.text, &c.dialect, reference).is_some()
        }) {
            Outcome::Ignore(super::inbox::Ignored::Refused(
                "layer has no unambiguous open parent; reply to its original signal".into(),
            ))
        } else {
            // Apply the channel's auto-cull standing before deciding: a held
            // channel is handed to `decide` as Notify, so it still surfaces and
            // notifies but does not place on its own.
            let effective = cfg.as_ref().map(|orig| {
                let mut c = orig.clone();
                c.mode = self.effective_channel_mode(orig);
                c
            });
            decide(
                &msg,
                effective.as_ref(),
                &spec,
                equity,
                &seen,
                &open,
                reference,
                keep_all_layers,
            )
        };
        // An edit of "close 50% now" that already closed half fixes its words:
        // it does not close half of what is left.
        let taken = |a: &Action| matches!(a, Action::PartialClose { .. });
        let outcome = match (outcome, &cfg) {
            (Outcome::Manage { basket, actions }, Some(c))
                if msg.edited
                    && actions.iter().any(taken)
                    && self
                        .ledger
                        .signal_texts_managed(
                            &self.signal_account(),
                            msg.channel_id,
                            msg.message_id,
                        )
                        .unwrap_or_default()
                        .iter()
                        .any(|text| {
                            matches!(
                                super::parse::read(
                                    reader_id,
                                    text,
                                    &c.dialect,
                                    &c.default_symbol,
                                    reference,
                                ),
                                Intent::Manage(before) if before.iter().any(taken)
                            )
                        }) =>
            {
                let actions: Vec<Action> = actions.into_iter().filter(|a| !taken(a)).collect();
                if actions.is_empty() {
                    Outcome::Ignore(super::inbox::Ignored::AlreadySeen)
                } else {
                    Outcome::Manage { basket, actions }
                }
            }
            (other, _) => other,
        };
        // A late message is about a trade that was on when it was posted, never
        // about one opened since.
        let outcome = if msg.late {
            let was_on = |id: &String| {
                self.signals
                    .lock()
                    .unwrap()
                    .baskets
                    .iter()
                    .any(|b| &b.id == id && b.opened_ms <= msg.at_ms)
            };
            // Levels a newer message has set since stand.
            let outdated = |id: &String| {
                self.signals
                    .lock()
                    .unwrap()
                    .levels_said
                    .get(id)
                    .is_some_and(|said| *said > msg.at_ms)
            };
            match outcome {
                Outcome::Manage { basket, .. } if !was_on(&basket) => {
                    Outcome::Ignore(super::inbox::Ignored::NothingToManage)
                }
                Outcome::Manage {
                    basket,
                    mut actions,
                } if outdated(&basket) => {
                    actions.retain(|a| !a.sets_levels());
                    if actions.is_empty() {
                        Outcome::Ignore(super::inbox::Ignored::NothingToManage)
                    } else {
                        Outcome::Manage { basket, actions }
                    }
                }
                Outcome::ManageAll {
                    mut baskets,
                    actions,
                } => {
                    baskets.retain(was_on);
                    if actions.iter().any(Action::sets_levels) {
                        baskets.retain(|id| !outdated(id));
                    }
                    if baskets.is_empty() {
                        Outcome::Ignore(super::inbox::Ignored::NothingToManage)
                    } else {
                        Outcome::ManageAll { baskets, actions }
                    }
                }
                other => other,
            }
        } else {
            outcome
        };
        // "Stop copying at a loss": a channel whose copy stop has tripped takes
        // no new trade (a layer included) until the member taps Copy again.
        // Its management of trades already on still goes through.
        let outcome = match (&outcome, cfg.as_ref().filter(|c| c.copy_stop.enabled)) {
            (Outcome::Place(_) | Outcome::Ask(..), Some(c)) => {
                self.copy_stop_pass(Some(c.id)).await;
                match self.copy_stop_reason(c) {
                    Some(why) => Outcome::Ignore(super::inbox::Ignored::Refused(why)),
                    None => outcome,
                }
            }
            _ => outcome,
        };
        tracing::info!(target: "talyon_core::signals", "{} #{}: {:?}", msg.channel, msg.message_id, outcome);
        // A channel that re-posts the same trade under a new message id — a
        // "TP1 ✅" confirmation, a nudge, a tidied repost — must not open a
        // second basket on top of the first. If this channel already has an
        // OPEN basket with the same side and effectively the same stop, this is
        // that trade again, so it is ignored. A genuine "move to …" changes the
        // level and is handled as a replacement below, so it is excluded here.
        if let Outcome::Place(plan) | Outcome::Ask(plan, _) = &outcome {
            // Only a genuinely new standalone post can be a duplicate re-post.
            // A layer, a reply, or an edit is a deliberate addition to a known
            // basket and shares its stop by design — never a duplicate.
            // In a forum a bot may post the call again under a "Reenter"
            // reply: there a reply that repeats a
            // trade already on is that trade again too.
            let standalone = layer_basket.is_none()
                && (msg.reply_to.is_none() || msg.topic_id.is_some())
                && !msg.edited;
            if standalone && !replacement {
                let tol = (spec.pip_size() * 5.0).max(0.01);
                // Same side, same stop AND the same first target: two genuinely
                // different trades will not share all three, so this catches a
                // re-post of one trade without swallowing a second real one.
                let duplicate = self.signals.lock().unwrap().baskets.iter().any(|b| {
                    b.closed_ms == 0
                        && b.channel_id == msg.channel_id
                        && b.side == plan.side
                        && (b.stop - plan.stop).abs() <= tol
                        && match (b.targets.first(), plan.targets.first()) {
                            (Some(a), Some(c)) => (a - c).abs() <= tol * 4.0,
                            _ => false,
                        }
                });
                if duplicate {
                    tracing::info!(target: "talyon_core::signals", "{} #{}: same-side open basket at this stop already exists — duplicate re-post, ignored", msg.channel, msg.message_id);
                    return Handled::Ignored {
                        reason: "duplicate_of_open_basket".into(),
                    };
                }
            }
        }
        // A "move to" post replaces the order before it, it does not add a
        // second one. Channels re-issue an entry when the first was not
        // touched; taken as a fresh order on top of the old resting legs,
        // one post became two baskets and twice the exposure. A replacement
        // withdraws the channel's undecided plans and cancels the resting legs
        // of its latest basket that has not filled anything.
        if matches!(outcome, Outcome::Place(_) | Outcome::Ask(_, _)) && replacement {
            let (withdrawn, resting) = {
                let mut store = self.signals.lock().unwrap();
                let mut out = Vec::new();
                for p in store
                    .pending
                    .iter_mut()
                    .filter(|p| p.channel_id == msg.channel_id && p.decided.is_none())
                {
                    p.decided = Some("replaced".into());
                    out.push((p.id.clone(), p.channel.clone()));
                }
                let latest = store
                    .baskets
                    .iter()
                    .rev()
                    .find(|b| b.channel_id == msg.channel_id && b.closed_ms == 0)
                    .cloned();
                (out, latest)
            };
            self.save_signals();
            for (id, channel) in withdrawn {
                self.emit(crate::engine::Event::SignalWithdrawn { id, channel });
            }
            if let Some(b) = resting {
                if self.basket_legs(&b).is_empty() {
                    match self.cancel_basket_pending(&b).await {
                        Ok(n) => {
                            tracing::info!(target: "talyon_core::signals", "{}: replaced by #{}, cancelled {n} resting leg(s)", b.id, msg.message_id)
                        }
                        Err(e) => self.cancel_failed(&b, "replaced by a new call", &e),
                    }
                }
            }
        }
        {
            let mut store = self.signals.lock().unwrap();
            store.mark_seen(msg.channel_id, msg.message_id);
        }
        self.save_signals();
        let resolves = cfg.as_ref().is_some_and(|c| matches!(
            super::parse::read(reader_id, &msg.text, &c.dialect, &c.default_symbol, reference),
            Intent::Manage(ref a) if a.iter().any(|x| matches!(x, Action::CancelPending | Action::Cancel | Action::EntryMissed))
        ));
        if resolves
            && !matches!(
                &outcome,
                Outcome::Ignore(super::inbox::Ignored::AlreadySeen)
            )
        {
            let withdrawn = {
                let mut store = self.signals.lock().unwrap();
                let mut out = Vec::new();
                for p in store
                    .pending
                    .iter_mut()
                    .filter(|p| p.channel_id == msg.channel_id && p.decided.is_none())
                {
                    if msg.reply_to.is_some_and(|id| id != p.message_id) {
                        continue;
                    }
                    let sign = p.plan.side.sign();
                    let reached = reference > 0.0
                        && (p
                            .plan
                            .targets
                            .first()
                            .is_some_and(|t| (reference - t) * sign >= 0.0)
                            || (p.plan.stop > 0.0 && (reference - p.plan.stop) * sign <= 0.0));
                    if msg.reply_to == Some(p.message_id) || reached {
                        p.decided = Some("withdrawn".into());
                        out.push((p.id.clone(), p.channel.clone()));
                    }
                }
                out
            };
            self.save_signals();
            for (id, channel) in withdrawn {
                self.emit(crate::engine::Event::SignalWithdrawn { id, channel });
            }
        }
        // A bare call ("🔴90 buy") followed within minutes by the full block at
        // nearly the same entry is that call completed, not a second trade.
        if let (Outcome::Place(plan), None) = (&outcome, &layer_basket) {
            if !replacement {
                if let Some(b) = self.bare_call_for(msg.channel_id, plan) {
                    return self.complete_bare_call(&b, plan, &msg).await;
                }
            }
        }
        // The basket cap let this call through only because a bare call on its
        // side is open (`Open::bare_sides`); it did not complete that call, so
        // it is a new trade and the cap refuses it.
        let full = layer_basket.is_none()
            && cfg.as_ref().is_some_and(|c| {
                open.counts.get(&msg.channel_id).copied().unwrap_or(0) >= c.max_baskets
            });
        let outcome = match outcome {
            Outcome::Place(_) | Outcome::Ask(..) if full => {
                Outcome::Ignore(super::inbox::Ignored::TooManyOpen)
            }
            other => other,
        };
        // With hedging off, a new trade against an open one never places on
        // its own, even on Auto: the owner closes the open side or skips it.
        let opposite = if layer_basket.is_none() {
            match &outcome {
                Outcome::Place(p) | Outcome::Ask(p, _) => {
                    self.opposite_positions(&p.symbol, p.side)
                }
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let outcome = match outcome {
            Outcome::Place(plan) if !opposite.is_empty() => {
                let draft = draft_of(&plan);
                Outcome::Ask(plan, Box::new(draft))
            }
            other => other,
        };
        // A call whose TP1 or stop already printed before entry is over: close
        // it automatically instead of placing it or asking for approval.
        let at_ms = if msg.at_ms > 0 {
            msg.at_ms
        } else {
            crate::engine::now_ms()
        };
        let outcome = match outcome {
            Outcome::Ask(plan, _) | Outcome::Place(plan)
                if self.plan_move_already_happened(&plan, at_ms, None, true, true) =>
            {
                Outcome::Ignore(super::inbox::Ignored::Refused(
                    "TP1 or stop already hit before entry".into(),
                ))
            }
            other => other,
        };
        match outcome {
            Outcome::Ignore(reason) => Handled::Ignored {
                reason: format!("{reason:?}"),
            },
            Outcome::Ask(plan, draft) => {
                let summary = with_opposite(summarise(&plan), &opposite, plan.side);
                let (title, symbol) = (words::queued_title(&plan), plan.symbol.clone());
                let risk = plan.risk_cash;
                let id = format!("sig-{}-{}", msg.channel_id.unsigned_abs(), msg.message_id);
                let posted = self.fresh_posted_price(&plan.symbol);
                let pending = Pending {
                    parent_basket: layer_basket.as_ref().map(|b| b.id.clone()),
                    id: id.clone(),
                    channel_id: msg.channel_id,
                    channel: msg.channel.clone(),
                    message_id: msg.message_id,
                    at_ms: if msg.at_ms > 0 {
                        msg.at_ms
                    } else {
                        crate::engine::now_ms()
                    },
                    text: msg.text.clone(),
                    plan: *plan,
                    draft: *draft,
                    decided: None,
                    opposite: opposite.clone(),
                    reply_to: msg.reply_to,
                    topic_id: msg.topic_id,
                };
                {
                    let mut store = self.signals.lock().unwrap();
                    store.pending.retain(|p| p.id != id);
                    store.pending.push(pending);
                    if let Some(p) = posted {
                        store.posted_prices.insert(id.clone(), p);
                    }
                }
                self.save_signals();
                self.emit(crate::engine::Event::SignalQueued {
                    id: id.clone(),
                    channel: msg.channel.clone(),
                    summary: summary.clone(),
                    risk_cash: risk,
                    title,
                    symbol,
                    opposite,
                });
                Handled::Queued {
                    id,
                    channel: msg.channel,
                    summary,
                }
            }
            Outcome::Place(plan) => {
                let summary = summarise(&plan);
                match if let Some(parent) = &layer_basket {
                    self.place_layers(&plan, &msg, parent).await
                } else {
                    self.place_basket(&plan, &msg).await
                } {
                    Ok(placed) => {
                        self.announce(&placed, &plan, &msg.channel);
                        Handled::Placed {
                            id: placed.basket.clone(),
                            channel: msg.channel,
                            summary: placed.summary(&summary),
                            awaiting: placed.awaiting,
                        }
                    }
                    Err(e) => Handled::Failed {
                        reason: e.to_string(),
                    },
                }
            }
            Outcome::Manage {
                basket,
                mut actions,
            } => {
                // An edit re-reads the whole order, stop included. Ticking a
                // target off ("TP1 ✅") must not put a stop the desk has since
                // tightened back where the order first had it: VIP #3382 on 24
                // Sep went 2973 -> 2960 that way. An edit can tighten, not loosen.
                if msg.edited {
                    let current = self
                        .signals
                        .lock()
                        .unwrap()
                        .baskets
                        .iter()
                        .find(|b| b.id == basket)
                        .map(|b| (b.stop, b.side.sign()));
                    if let Some((stop, sign)) = current {
                        actions.retain(|a| !matches!(a, Action::SetStop(p) if stop > 0.0 && (p - stop) * sign < 0.0));
                    }
                }
                let operation = format!(
                    "msg:{}:{}:{}",
                    msg.channel_id,
                    msg.message_id,
                    crate::engine::short_hash(&msg.text)
                );
                // "Cancel" before either side of a two-sided post filled is
                // said of both sides.
                let cancels: Vec<Action> = actions
                    .iter()
                    .filter(|a| {
                        matches!(
                            a,
                            Action::Cancel
                                | Action::EntryMissed
                                | Action::CancelPending
                                | Action::CancelAtCandleClose { .. }
                                | Action::CloseAll
                        )
                    })
                    .cloned()
                    .collect();
                let managed = self
                    .signals
                    .lock()
                    .unwrap()
                    .baskets
                    .iter()
                    .find(|b| b.id == basket)
                    .cloned();
                let partner = managed
                    .and_then(|b| self.open_partner(&b))
                    .filter(|p| self.basket_legs(p).is_empty());
                if let (Some(p), false) = (&partner, cancels.is_empty()) {
                    if let Err(e) = self
                        .manage_basket_with_key(&p.id, &cancels, &format!("{operation}:pair"))
                        .await
                    {
                        tracing::warn!(target: "talyon_core::signals", "{}: the other side: {e}", p.id);
                    }
                }
                match self
                    .manage_basket_words(&basket, &actions, &operation)
                    .await
                {
                    Ok(said) => {
                        self.note_levels(&basket, &actions, &msg);
                        // Every applied action wrote a sentence; an empty body
                        // means nothing actually changed (a no-op re-send, or a
                        // zone that never triggered), so raise no alert.
                        if !said.body.is_empty() {
                            self.tell(&basket, &msg.channel, said.clone());
                        }
                        Handled::Managed {
                            id: basket,
                            what: said.body,
                        }
                    }
                    Err(e) => Handled::Failed {
                        reason: e.to_string(),
                    },
                }
            }
            // "Close now" with several of this channel's trades on. Each is
            // closed on its own key so one failure cannot swallow the rest,
            // and the result says plainly how many went.
            Outcome::ManageAll { baskets, actions } => {
                let mut done = Vec::new();
                let mut failed = Vec::new();
                for basket in &baskets {
                    let operation = format!(
                        "msg:{}:{}:{}:{basket}",
                        msg.channel_id,
                        msg.message_id,
                        crate::engine::short_hash(&msg.text)
                    );
                    match self.manage_basket_words(basket, &actions, &operation).await {
                        Ok(said) => {
                            self.note_levels(basket, &actions, &msg);
                            if !said.body.is_empty() {
                                self.tell(basket, &msg.channel, said);
                                done.push(basket.clone());
                            }
                        }
                        Err(e) => failed.push(format!("{basket}: {e}")),
                    }
                }
                if !failed.is_empty() {
                    return Handled::Failed {
                        reason: format!(
                            "closed {} of {}; {}",
                            done.len(),
                            baskets.len(),
                            failed.join("; ")
                        ),
                    };
                }
                let what = format!(
                    "Closed {} on the channel's instruction.",
                    words::count(done.len(), "trade", "trades")
                );
                Handled::Managed {
                    id: done.first().cloned().unwrap_or_default(),
                    what,
                }
            }
        }
    }

    fn replan(&self, p: &Pending, edit: &Edit) -> Result<Plan, EngineError> {
        let mut draft = p.draft.clone();
        if let Some(parent) = &p.parent_basket {
            let store = self.signals.lock().unwrap();
            let b = store
                .baskets
                .iter()
                .find(|b| &b.id == parent && b.closed_ms == 0)
                .ok_or_else(|| EngineError::Invalid("parent basket is no longer open".into()))?;
            draft.side = Some(b.side);
            draft.symbol = b.symbol.clone();
            draft.stop = Some(b.stop);
            draft.hard_stop = None;
            draft.targets = b.targets.clone();
            draft.source = b.source.clone();
        }
        if let Some(entries) = &edit.entries {
            draft.entries = entries.clone();
            draft.entry_is_range = false;
            draft.market = entries.is_empty();
        }
        if let Some(stop) = edit.stop {
            draft.stop = Some(stop);
            draft.hard_stop = None;
            draft.stop_distance_pips = None;
        }
        if let Some(targets) = &edit.targets {
            draft.targets = targets.clone();
        }
        if let Some(multiple) = edit.size_multiple {
            if !multiple.is_finite() || multiple <= 0.0 {
                return Err(EngineError::Invalid("invalid_size_multiple".into()));
            }
            draft.size_multiple = multiple.clamp(0.1, 5.0);
        }
        let cfg = self
            .settings()
            .signal_channels
            .iter()
            .find(|c| c.id == p.channel_id)
            .cloned()
            .ok_or_else(|| EngineError::Invalid("that channel is no longer configured".into()))?
            .for_source(draft.source.as_deref());
        if cfg.mode == super::Mode::Off {
            return Err(EngineError::Invalid("channel_off".into()));
        }
        // A relayer queued before the channel was set not to add them.
        if p.parent_basket.is_some() && !cfg.accept_relayers {
            return Err(EngineError::Invalid(
                "this channel is set not to add relayer layers".into(),
            ));
        }
        let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
        let symbol = &self.broker_symbol(if draft.symbol.is_empty() {
            &cfg.default_symbol
        } else {
            &draft.symbol
        });
        let spec = snap
            .specs
            .get(symbol)
            .ok_or_else(|| EngineError::Invalid("missing_broker_symbol_spec".into()))?;
        let market = snap.quotes.get(symbol).map(|q| q.mid()).unwrap_or(0.0);
        super::plan(
            &draft,
            &cfg,
            spec,
            snap.equity,
            market,
            self.settings().signals_keep_all_layers,
        )
        .map_err(|why| EngineError::Invalid(super::inbox::describe(&why)))
    }

    /// Place a waiting signal the owner said yes to. A leg whose broker
    /// result is still awaited is not a failure: the answer says it was
    /// sent (`awaiting`), and the rest follows once the broker confirms.
    pub async fn approve_signal(
        &self,
        id: &str,
        edit: Option<Edit>,
    ) -> Result<Placement, EngineError> {
        let _guard = self.signal_dispatch.lock().await;
        let (p, posted_price) = {
            let store = self.signals.lock().unwrap();
            let p = store
                .pending
                .iter()
                .find(|p| p.id == id && p.decided.is_none())
                .cloned()
                .ok_or_else(|| EngineError::Invalid("no such signal waiting".into()))?;
            let posted = store.posted_prices.get(&p.id).copied();
            (p, posted)
        };
        if self.plan_move_already_happened(&p.plan, p.at_ms, posted_price, true, false) {
            if let Some(rec) = self
                .signals
                .lock()
                .unwrap()
                .pending
                .iter_mut()
                .find(|q| q.id == id && q.decided.is_none())
            {
                rec.decided = Some("withdrawn".into());
            }
            self.save_signals();
            let _ = self.ledger.signal_decision(
                &self.signal_account(),
                p.channel_id,
                p.message_id,
                &Handled::Ignored {
                    reason: "TP1 or stop hit before entry".into(),
                },
            );
            self.emit(crate::engine::Event::SignalWithdrawn {
                id: p.id.clone(),
                channel: p.channel.clone(),
            });
            return Err(EngineError::Invalid(
                "TP1 or stop already hit before entry".into(),
            ));
        }
        // A channel whose copy stop has tripped takes no new trade, a yes
        // included, until the member taps Copy again.
        if let Some(c) = self
            .settings()
            .signal_channels
            .iter()
            .find(|c| c.id == p.channel_id && c.copy_stop.enabled)
            .cloned()
        {
            self.copy_stop_pass(Some(c.id)).await;
            if let Some(why) = self.copy_stop_reason(&c) {
                return Err(EngineError::Invalid(why));
            }
        }
        let plan = self.replan(&p, &edit.clone().unwrap_or_default())?;
        let summary = summarise(&plan);
        // Approving a signal against an open trade, with hedging off, closes
        // what is open on the other side first: that is what the owner chose.
        if p.parent_basket.is_none() {
            let opposite = self.opposite_positions(&plan.symbol, plan.side);
            for ticket in &opposite {
                let r = self
                    .mutate(crate::engine::MutateRequest {
                        client_mutation_id: format!("{}-close-{ticket}", p.id),
                        risk_cash: None,
                        command: crate::model::BrokerCommand::ClosePosition {
                            ticket: *ticket,
                            volume: None,
                        },
                    })
                    .await?;
                if !r.ok {
                    return Err(EngineError::Invalid(format!(
                        "could not close the opposite trade #{ticket}: {}",
                        r.error
                    )));
                }
            }
            if !opposite.is_empty() {
                let _ = self.refresh_snapshot().await;
            }
        }
        let msg = Inbound {
            source: None,
            channel_id: p.channel_id,
            channel: p.channel.clone(),
            message_id: p.message_id,
            reply_to: p.reply_to,
            edited: false,
            at_ms: p.at_ms,
            text: p.text.clone(),
            voice: false,
            topic_id: p.topic_id,
            topic: None,
            late: false,
        };
        let first = format!("bkt-{}-{}", p.channel_id.unsigned_abs(), p.message_id);
        let basket_id = if p.id.ends_with("-b") {
            format!("{first}-b")
        } else {
            first.clone()
        };
        let attempt = if let Some(parent) = &p.parent_basket {
            let b = self
                .signals
                .lock()
                .unwrap()
                .baskets
                .iter()
                .find(|b| &b.id == parent && b.closed_ms == 0)
                .cloned()
                .ok_or_else(|| EngineError::Invalid("parent basket is no longer open".into()))?;
            self.place_layers(&plan, &msg, &b).await
        } else if p.id.ends_with("-b") {
            // The other side of a two-sided post, linked to the first.
            self.place_basket_as(&plan, &msg, &basket_id, Some(first))
                .await
        } else {
            self.place_basket(&plan, &msg).await
        };
        let placed = match attempt {
            Ok(placed) => placed,
            Err(e) => {
                // Once its orders went to the broker's door, the answer is
                // given: the offer is closed with what happened, so the
                // "Place trade" card and popup do not come back asking again
                // for a trade that was refused or is still settling. Only a
                // refusal before any order was tried (not armed, stale
                // prices) leaves it waiting, to place once that is fixed.
                if self
                    .ledger
                    .mutation_status(&format!("{basket_id}-leg0"))?
                    .is_some()
                {
                    let why = words::reason(&e.to_string());
                    if let Some(rec) = self
                        .signals
                        .lock()
                        .unwrap()
                        .pending
                        .iter_mut()
                        .find(|q| q.id == id)
                    {
                        rec.decided = Some(format!("not placed: {why}"));
                    }
                    self.save_signals();
                    let _ = self.ledger.signal_decision(
                        &self.signal_account(),
                        p.channel_id,
                        p.message_id,
                        &Handled::Failed { reason: why },
                    );
                }
                return Err(e);
            }
        };
        if let Some(rec) = self
            .signals
            .lock()
            .unwrap()
            .pending
            .iter_mut()
            .find(|q| q.id == id)
        {
            rec.decided = Some(if edit.is_some() {
                "approved (edited)".into()
            } else {
                "approved".into()
            });
            rec.plan = plan;
        }
        self.save_signals();
        self.ledger.signal_decision(
            &self.signal_account(),
            p.channel_id,
            p.message_id,
            &Handled::Placed {
                id: placed.basket.clone(),
                channel: p.channel.clone(),
                summary: placed.summary(&summary),
                awaiting: placed.awaiting,
            },
        )?;
        Ok(placed)
    }

    /// Open positions on `symbol` on the other side from `side`, when hedging
    /// is off; none when it is on.
    pub(crate) fn opposite_positions(&self, symbol: &str, side: crate::model::Side) -> Vec<i64> {
        let settings = self.settings();
        if settings.allow_hedging && !settings.forbid_hedging {
            return Vec::new();
        }
        self.snapshot()
            .map(|s| {
                s.positions
                    .iter()
                    .filter(|p| p.symbol == symbol && p.side != side)
                    .map(|p| p.ticket)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A waiting signal's plan in words, as a phone shows it once approved:
    /// the title ("Gold buy placed", or "Gold buy sent, awaiting broker"
    /// while the broker's answer is still to come), the summary sentence,
    /// and the symbol.
    pub fn signal_words(&self, id: &str, placed: &Placement) -> Option<(String, String, String)> {
        let store = self.signals.lock().unwrap();
        let p = store.pending.iter().find(|p| p.id == id)?;
        let summary = summarise(&p.plan);
        Some(if placed.awaiting {
            (
                words::sent_title(&p.plan.symbol, p.plan.side),
                words::sent_body(&summary),
                p.plan.symbol.clone(),
            )
        } else {
            (
                words::placed_title(&p.plan),
                placed.summary(&summary),
                p.plan.symbol.clone(),
            )
        })
    }

    pub async fn reject_signal(&self, id: &str) {
        let _guard = self.signal_dispatch.lock().await;
        if let Some(rec) = self
            .signals
            .lock()
            .unwrap()
            .pending
            .iter_mut()
            .find(|p| p.id == id && p.decided.is_none())
        {
            rec.decided = Some("rejected".into());
            let _ = self.ledger.signal_decision(
                &self.signal_account(),
                rec.channel_id,
                rec.message_id,
                &Handled::Ignored {
                    reason: "owner rejected".into(),
                },
            );
        }
        self.save_signals();
    }

    pub async fn place_basket(&self, plan: &Plan, msg: &Inbound) -> Result<Placement, EngineError> {
        let id = format!("bkt-{}-{}", msg.channel_id.unsigned_abs(), msg.message_id);
        self.place_basket_as(plan, msg, &id, None).await
    }

    /// Place `plan` as basket `id`, linked to `pair` when it is one side of a
    /// two-sided post.
    ///
    /// The legs go one at a time. When one's broker result is not known in
    /// time -- a slow dealer, a phone on mobile data -- nothing after it is
    /// sent: a second order could double the first. The rest are kept on
    /// the basket and go once that leg settles (see `signals::resume`), so
    /// that is `awaiting`, not a failure. Only when the broker refused every
    /// leg is it an error.
    async fn place_basket_as(
        &self,
        plan: &Plan,
        msg: &Inbound,
        id: &str,
        pair: Option<String>,
    ) -> Result<Placement, EngineError> {
        if plan.legs.is_empty() {
            return Err(EngineError::Invalid("signal_has_no_legs".into()));
        }
        let id = id.to_string();
        // Refused before anything is recorded, so the same signal places
        // normally once the account is armed.
        if !self.armed() {
            return Err(EngineError::NotArmed);
        }
        let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
        let spec = snap
            .specs
            .get(&plan.symbol)
            .ok_or_else(|| EngineError::Invalid("missing_broker_symbol_spec".into()))?;
        crate::execution::validate_spec(spec).map_err(EngineError::Invalid)?;
        let market = snap
            .quotes
            .get(&plan.symbol)
            .map(|q| q.mid())
            .unwrap_or(0.0);
        let comment = order_comment(&msg.channel, msg.message_id);
        let channel = self
            .channel_config(msg.channel_id, &msg.channel)
            .for_source(plan.source.as_deref());
        let entries: Vec<f64> = plan
            .legs
            .iter()
            .map(|l| if l.entry > 0.0 { l.entry } else { market })
            .collect();
        let ranks = basket::depth_ranks(&entries, plan.side);
        let commands: Vec<BrokerCommand> = plan
            .legs
            .iter()
            .zip(ranks)
            .map(|(leg, rank)| {
                // A target the trade can actually reach. Setting the FURTHEST target
                // was measured over 11 live trades and produced zero take-profit
                // closes and a net loss: an unreachable ceiling means every trade
                // leaves through the stop. TP1 alone banked too little, so the
                // second target is used where a channel gives one — reachable, but
                // more than the first scalp. The trailing stop still runs beneath.
                let target = if channel.exit.stagger_targets {
                    basket::staggered_target(&plan.targets, rank)
                } else {
                    super::take_profit::broker_target(&plan.targets, &channel)
                };
                if leg.entry <= 0.0 {
                    BrokerCommand::Market {
                        symbol: plan.symbol.clone(),
                        side: plan.side,
                        volume: leg.volume,
                        sl: plan.stop,
                        tp: target,
                        comment: comment.clone(),
                    }
                } else {
                    BrokerCommand::Pending {
                        symbol: plan.symbol.clone(),
                        kind: pending_kind(plan, leg.entry, market),
                        volume: leg.volume,
                        price: leg.entry,
                        sl: plan.stop,
                        tp: target,
                        stop_limit: 0.0,
                        expiry: 0,
                        comment: comment.clone(),
                    }
                }
            })
            .collect();
        for cmd in &commands {
            crate::execution::entry_risk(cmd, &snap).map_err(EngineError::Invalid)?;
        }
        let posted = self.fresh_posted_price(&plan.symbol);
        {
            let mut store = self.signals.lock().unwrap();
            if !store.baskets.iter().any(|b| b.id == id) {
                store.baskets.push(Basket {
                    id: id.clone(),
                    channel_id: msg.channel_id,
                    channel: msg.channel.clone(),
                    message_id: msg.message_id,
                    symbol: plan.symbol.clone(),
                    side: plan.side,
                    opened_ms: crate::engine::now_ms(),
                    tickets: Vec::new(),
                    stop: plan.stop,
                    targets: plan.targets.clone(),
                    risk_free: false,
                    closed_ms: 0,
                    closure_stop: None,
                    trail_pips: None,
                    bare: plan.stop_assumed,
                    close_at_ms: 0,
                    pending_until_ms: 0,
                    pair: None,
                    unsent: None,
                    topic_id: msg.topic_id,
                    answers: msg.topic_id.and(msg.answers()),
                    source: plan.source.clone(),
                    last_pnl: None,
                    first_entry: None,
                    zone: plan.zone,
                    limit_breakeven_ms: 0,
                });
                if let Some(p) = posted {
                    store.posted_prices.insert(id.clone(), p);
                }
            }
        }
        self.save_signals();
        // The other side, placed before this one was approved, names it.
        let partner = pair.or_else(|| {
            self.signals
                .lock()
                .unwrap()
                .baskets
                .iter()
                .find(|x| x.pair.as_deref() == Some(id.as_str()))
                .map(|x| x.id.clone())
        });
        if let Some(partner) = partner {
            if let Some(b) = self.signals.lock().unwrap().basket_mut(&id) {
                b.pair = Some(partner.clone());
            }
            self.link_pair(&id, &partner);
            self.save_signals();
        }
        let legs: Vec<UnsentLeg> = commands
            .into_iter()
            .enumerate()
            .map(|(n, command)| UnsentLeg {
                id: format!("{id}-leg{n}"),
                command,
            })
            .collect();
        let basket = self
            .signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .find(|b| b.id == id)
            .cloned()
            .ok_or_else(|| EngineError::Invalid("basket was not recorded".into()))?;
        let sent = self.send_legs(&basket, legs).await?;
        let placed = self.after_sending(
            &id,
            sent,
            Vec::new(),
            words::placed_title(plan),
            summarise(plan),
            plan.legs.len(),
        );
        if !placed.awaiting && self.basket_tickets(&id) == 0 {
            if let Some(b) = self.signals.lock().unwrap().basket_mut(&id) {
                b.closed_ms = crate::engine::now_ms();
            }
            self.save_signals();
            return Err(EngineError::Invalid(
                words::not_placed(&plan.symbol, plan.side, &placed.refused).body,
            ));
        }
        Ok(placed)
    }

    /// Send legs of basket `b` in order. A refused leg does not stop the
    /// rest; one whose broker result is not known does, and so does the
    /// account's risk cap. Every leg is sent under its own stable mutation
    /// id, so sending the same legs again replays rather than re-places.
    pub(crate) async fn send_legs(
        &self,
        b: &Basket,
        legs: Vec<UnsentLeg>,
    ) -> Result<Sent, EngineError> {
        let mut sent = Sent {
            refused: Vec::new(),
            stopped: None,
            capped: 0,
        };
        let mut rest = legs.into_iter();
        while let Some(leg) = rest.next() {
            let req = MutateRequest {
                client_mutation_id: leg.id.clone(),
                command: leg.command.clone(),
                risk_cash: None,
            };
            match self.mutate_signal(req).await {
                Ok(r) if r.ok => match r.position.or(r.order) {
                    Some(ticket) => self.own_leg(b, ticket)?,
                    // Taken with no ticket to show for it: the sweep finds
                    // it by its comment tag before anything else goes.
                    None => {
                        sent.stopped = Some((leg.id, rest.collect()));
                        break;
                    }
                },
                Ok(r) if r.retcode == Some(10015) => {
                    // MT5 rejects a pending order with 10015 (invalid price) when price already
                    // crossed the entry or sits inside the broker's stops distance. When market is
                    // still safely inside the setup's risk envelope (not past SL or TP, and within
                    // 60% of the stop distance from the planned entry), retry once at market.
                    let fallback = match &leg.command {
                        BrokerCommand::Pending {
                            symbol,
                            kind,
                            volume,
                            price,
                            sl,
                            tp,
                            comment,
                            ..
                        } => {
                            let side = match kind {
                                OrderKind::BuyLimit
                                | OrderKind::BuyStop
                                | OrderKind::BuyStopLimit => Side::Buy,
                                OrderKind::SellLimit
                                | OrderKind::SellStop
                                | OrderKind::SellStopLimit => Side::Sell,
                            };
                            let live = self
                                .snapshot()
                                .and_then(|s| s.quotes.get(symbol).cloned())
                                .map(|q| if side == Side::Buy { q.ask } else { q.bid })
                                .unwrap_or(0.0);
                            let sl_ok = *sl <= 0.0
                                || if side == Side::Buy {
                                    live > *sl
                                } else {
                                    live < *sl
                                };
                            let tp_ok = *tp <= 0.0
                                || if side == Side::Buy {
                                    live < *tp
                                } else {
                                    live > *tp
                                };
                            let near_ok =
                                *sl <= 0.0 || (live - *price).abs() <= (*price - *sl).abs() * 0.6;
                            if live > 0.0 && sl_ok && tp_ok && near_ok {
                                Some(BrokerCommand::Market {
                                    symbol: symbol.clone(),
                                    side,
                                    volume: *volume,
                                    sl: *sl,
                                    tp: *tp,
                                    comment: comment.clone(),
                                })
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let Some(mkt_cmd) = fallback {
                        let mkt_id = format!("{}-mkt", leg.id);
                        let mkt_req = MutateRequest {
                            client_mutation_id: mkt_id.clone(),
                            command: mkt_cmd,
                            risk_cash: None,
                        };
                        match self.mutate_signal(mkt_req).await {
                            Ok(m) if m.ok => match m.position.or(m.order) {
                                Some(ticket) => self.own_leg(b, ticket)?,
                                None => {
                                    sent.stopped = Some((mkt_id, rest.collect()));
                                    break;
                                }
                            },
                            Ok(m) => {
                                sent.refused
                                    .push(match (m.error.trim().is_empty(), m.retcode) {
                                        (true, Some(code)) => format!("broker code {code}"),
                                        _ => m.error,
                                    })
                            }
                            Err(e) => sent.refused.push(e.to_string()),
                        }
                    } else {
                        sent.refused
                            .push(match (r.error.trim().is_empty(), r.retcode) {
                                (true, Some(code)) => format!("broker code {code}"),
                                _ => r.error,
                            });
                    }
                }
                Ok(r) => sent
                    .refused
                    .push(match (r.error.trim().is_empty(), r.retcode) {
                        (true, Some(code)) => format!("broker code {code}"),
                        _ => r.error,
                    }),
                Err(e) => {
                    // In doubt only when this leg itself went towards the
                    // broker. A preflight "uncertain" (an earlier order of
                    // the same trade is unsettled) refused it before sending:
                    // nothing of it is at the broker, so it is not "sent".
                    let status = self.ledger.mutation_status(&leg.id)?;
                    if matches!(status.as_deref(), Some("uncertain" | "dispatching")) {
                        sent.stopped = Some((leg.id, rest.collect()));
                        break;
                    }
                    if matches!(e, EngineError::RiskCap) {
                        sent.capped = 1 + rest.len();
                        break;
                    }
                    sent.refused.push(e.to_string());
                }
            }
        }
        Ok(sent)
    }

    /// A leg the broker took belongs to its basket and its channel.
    pub(crate) fn own_leg(&self, b: &Basket, ticket: i64) -> Result<(), EngineError> {
        self.ledger.record_ownership(
            &self.signal_account(),
            &crate::research::scorecard::Attribution {
                source: format!("channel:{}", b.channel_id),
                label: b.channel.clone(),
                basket: b.id.clone(),
                symbol: b.symbol.clone(),
                ticket,
            },
        )?;
        if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
            if !rec.tickets.contains(&ticket) {
                rec.tickets.push(ticket);
            }
            rec.closed_ms = 0;
        }
        self.save_signals();
        Ok(())
    }

    pub(crate) fn basket_tickets(&self, id: &str) -> usize {
        self.signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.tickets.len())
            .unwrap_or(0)
    }

    /// Record what sending came to on the basket: when it stopped on a leg
    /// in doubt, what is left to go after it, kept with the signal store so
    /// a restart keeps it. Legs already waiting there (an earlier leg of the
    /// same basket) stay, ahead of these.
    pub(crate) fn after_sending(
        &self,
        id: &str,
        sent: Sent,
        mut refused: Vec<String>,
        title: String,
        summary: String,
        total: usize,
    ) -> Placement {
        refused.extend(sent.refused);
        if sent.capped > 0 {
            refused.extend(std::iter::repeat_n(
                EngineError::RiskCap.to_string(),
                sent.capped,
            ));
        }
        let awaiting = sent.stopped.is_some();
        if let Some((after, rest)) = sent.stopped {
            {
                let mut store = self.signals.lock().unwrap();
                if let Some(b) = store.basket_mut(id) {
                    let next = match b.unsent.take() {
                        Some(mut u) => {
                            let fresh: Vec<UnsentLeg> = rest
                                .into_iter()
                                .filter(|l| !u.legs.iter().any(|x| x.id == l.id))
                                .collect();
                            u.legs.extend(fresh);
                            u.refused.extend(refused.iter().cloned());
                            Unsent {
                                after,
                                since_ms: crate::engine::now_ms(),
                                ..u
                            }
                        }
                        None => Unsent {
                            after,
                            legs: rest,
                            title,
                            summary,
                            since_ms: crate::engine::now_ms(),
                            total,
                            refused: refused.clone(),
                        },
                    };
                    b.unsent = Some(next);
                }
            }
            self.save_signals();
        }
        Placement {
            basket: id.to_string(),
            awaiting,
            refused,
            legs: total,
        }
    }

    /// How long after a bare call its full block may follow, to be one trade.
    const BARE_CALL_WINDOW_MS: i64 = 15 * 60 * 1000;

    /// The channel's open bare call this plan completes: same side, placed in
    /// the last few minutes, at a price this plan counts as its own (`Plan::completes_bare`).
    fn bare_call_for(&self, channel_id: i64, plan: &Plan) -> Option<Basket> {
        let snap = self.snapshot()?;
        let pip = snap
            .specs
            .get(&plan.symbol)
            .map(|s| s.pip_size())
            .unwrap_or(0.1);
        let market = snap
            .quotes
            .get(&plan.symbol)
            .map(|q| q.mid())
            .unwrap_or(0.0);
        plan.legs.first()?;
        let now = crate::engine::now_ms();
        let store = self.signals.lock().unwrap();
        store
            .baskets
            .iter()
            .rev()
            .find(|b| {
                let prices: Vec<f64> = snap
                    .positions
                    .iter()
                    .filter(|p| b.tickets.contains(&p.ticket))
                    .map(|p| p.price_open)
                    .chain(
                        snap.orders
                            .iter()
                            .filter(|o| b.tickets.contains(&o.ticket))
                            .map(|o| o.price),
                    )
                    .collect();
                b.bare
                    && b.closed_ms == 0
                    && b.channel_id == channel_id
                    && b.side == plan.side
                    && b.symbol == plan.symbol
                    && now - b.opened_ms <= Self::BARE_CALL_WINDOW_MS
                    && prices.iter().any(|p| plan.completes_bare(*p, pip, market))
            })
            .cloned()
    }

    /// Give a bare call the stop, targets and layers its full block states.
    async fn complete_bare_call(&self, b: &Basket, plan: &Plan, msg: &Inbound) -> Handled {
        let mut amend = Vec::new();
        if !plan.stop_assumed {
            amend.push(Action::SetStop(plan.stop));
        }
        if !plan.targets.is_empty() {
            amend.push(Action::SetTargets(plan.targets.clone()));
        }
        let operation =
            crate::engine::short_hash(&serde_json::to_string(&amend).unwrap_or_default());
        let changes = match self.manage_basket_words(&b.id, &amend, &operation).await {
            Ok(did) => did,
            Err(e) => {
                return Handled::Failed {
                    reason: format!("completing {}: {e}", b.id),
                };
            }
        };
        let mut layers_added = 0;
        if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
            rec.bare = false;
            rec.zone = plan.zone.or(rec.zone);
        }
        self.save_signals();
        // The block's other entries are the call's layers.
        let snap = self.snapshot();
        let pip = snap
            .as_ref()
            .and_then(|s| s.specs.get(&plan.symbol))
            .map(|s| s.pip_size())
            .unwrap_or(0.1);
        let held: Vec<f64> = snap
            .as_ref()
            .map(|s| {
                s.positions
                    .iter()
                    .filter(|p| b.tickets.contains(&p.ticket))
                    .map(|p| p.price_open)
                    .chain(
                        s.orders
                            .iter()
                            .filter(|o| b.tickets.contains(&o.ticket))
                            .map(|o| o.price),
                    )
                    .collect()
            })
            .unwrap_or_default();
        let current = self
            .signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .find(|x| x.id == b.id)
            .cloned()
            .unwrap_or_else(|| b.clone());
        let legs: Vec<_> = plan
            .legs
            .iter()
            .filter(|l| l.entry > 0.0 && !held.iter().any(|h| (h - l.entry).abs() <= 2.0 * pip))
            .cloned()
            .collect();
        if !legs.is_empty() {
            let layers = Plan {
                legs,
                stop: current.stop,
                targets: current.targets.clone(),
                ..plan.clone()
            };
            match self.place_layers(&layers, msg, &current).await {
                Ok(_) => layers_added = layers.legs.len(),
                Err(e) => {
                    tracing::warn!(target: "talyon_core::signals", "{}: layers from the full block: {e}", b.id)
                }
            }
        }
        {
            let mut store = self.signals.lock().unwrap();
            store.mark_seen(msg.channel_id, msg.message_id);
        }
        self.save_signals();
        let said = words::call_completed(&b.symbol, &changes, layers_added);
        tracing::info!(target: "talyon_core::signals", "{} #{}: completes bare call {}: {}", msg.channel, msg.message_id, b.id, said.body);
        self.tell(&b.id, &b.channel, said.clone());
        Handled::Managed {
            id: b.id.clone(),
            what: said.body,
        }
    }

    /// Add a channel's new layers to open basket `b`. A refusal stops the
    /// rest; a layer whose broker result is not known in time stops them
    /// too, and they are kept on the basket to go once it settles, as the
    /// basket's own legs are.
    async fn place_layers(
        &self,
        plan: &Plan,
        msg: &Inbound,
        b: &Basket,
    ) -> Result<Placement, EngineError> {
        // The basket as stored now: the same message may just have moved its
        // stop and targets (a relayer post that also gives a stop and a target).
        let current = self
            .signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .find(|x| x.id == b.id)
            .cloned();
        let b = current.as_ref().unwrap_or(b);
        let cfg = self
            .settings()
            .signal_channels
            .into_iter()
            .find(|c| c.id == b.channel_id)
            .ok_or_else(|| EngineError::Invalid("channel no longer configured".into()))?
            .for_source(b.source.as_deref());
        if cfg.mode == super::Mode::Off
            || !cfg.follow_management
            || b.closed_ms != 0
            || plan.symbol != b.symbol
            || plan.side != b.side
            || plan.legs.is_empty()
            || b.tickets.len() + b.unsent.as_ref().map_or(0, |u| u.legs.len()) + plan.legs.len()
                > cfg.max_layers
            || plan.stop != b.stop
            || plan.targets != b.targets
        {
            return Err(EngineError::Invalid(
                "layer no longer matches the open basket or its limit".into(),
            ));
        }
        let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
        let market = snap.quotes.get(&b.symbol).map(|q| q.mid()).unwrap_or(0.0);
        let mut layers = Vec::new();
        for (n, leg) in plan.legs.iter().enumerate() {
            let tp = super::take_profit::broker_target(&plan.targets, &cfg);
            let comment = order_comment(&b.channel, msg.message_id);
            // A bare "Relayer" means add one now: it has no price to rest at.
            let command = if leg.entry <= 0.0 {
                BrokerCommand::Market {
                    symbol: b.symbol.clone(),
                    side: b.side,
                    volume: leg.volume,
                    sl: plan.stop,
                    tp,
                    comment,
                }
            } else {
                BrokerCommand::Pending {
                    symbol: b.symbol.clone(),
                    kind: pending_kind(plan, leg.entry, market),
                    volume: leg.volume,
                    price: leg.entry,
                    sl: plan.stop,
                    tp,
                    stop_limit: 0.0,
                    expiry: 0,
                    comment,
                }
            };
            crate::execution::entry_risk(&command, &snap).map_err(EngineError::Invalid)?;
            layers.push(UnsentLeg {
                id: format!("{}-add-{}-{n}", b.id, msg.message_id),
                command,
            });
        }
        let (title, summary, total) = (words::placed_title(plan), summarise(plan), plan.legs.len());
        let mut rest = layers.into_iter();
        while let Some(layer) = rest.next() {
            let result = match self
                .mutate_signal(MutateRequest {
                    client_mutation_id: layer.id.clone(),
                    command: layer.command.clone(),
                    risk_cash: None,
                })
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    let status = self.ledger.mutation_status(&layer.id)?;
                    if matches!(e, EngineError::Uncertain(_))
                        || matches!(status.as_deref(), Some("uncertain" | "dispatching"))
                    {
                        let sent = Sent {
                            refused: Vec::new(),
                            stopped: Some((layer.id, rest.collect())),
                            capped: 0,
                        };
                        return Ok(self.after_sending(
                            &b.id,
                            sent,
                            Vec::new(),
                            title,
                            summary,
                            total,
                        ));
                    }
                    return Err(e);
                }
            };
            if !result.ok {
                return Err(EngineError::Invalid(format!(
                    "layer rejected: {}",
                    result.error
                )));
            }
            match result.position.or(result.order) {
                Some(ticket) => self.own_leg(b, ticket)?,
                None => {
                    let sent = Sent {
                        refused: Vec::new(),
                        stopped: Some((layer.id, rest.collect())),
                        capped: 0,
                    };
                    return Ok(self.after_sending(&b.id, sent, Vec::new(), title, summary, total));
                }
            }
        }
        Ok(Placement {
            basket: b.id.clone(),
            awaiting: false,
            refused: Vec::new(),
            legs: total,
        })
    }

    /// Remember when this basket's levels were last said, for messages heard
    /// late. An edit keeps its post's time, but it was said just now.
    fn note_levels(&self, basket: &str, actions: &[Action], msg: &Inbound) {
        if !actions.iter().any(Action::sets_levels) {
            return;
        }
        let said = if msg.edited {
            crate::engine::now_ms()
        } else {
            msg.at_ms
        };
        self.signals.lock().unwrap().levels_set(basket, said);
        self.save_signals();
    }

    pub async fn manage_basket(&self, id: &str, actions: &[Action]) -> Result<String, EngineError> {
        let operation = crate::engine::short_hash(
            &serde_json::to_string(actions).map_err(|e| EngineError::Invalid(e.to_string()))?,
        );
        self.manage_basket_with_key(id, actions, &operation).await
    }

    async fn manage_basket_with_key(
        &self,
        id: &str,
        actions: &[Action],
        operation: &str,
    ) -> Result<String, EngineError> {
        self.manage_basket_words(id, actions, operation)
            .await
            .map(|w| w.body)
    }

    /// Carry out a channel's instructions on one basket, and say what was done
    /// as a notification's title and body. An empty body means nothing changed.
    async fn manage_basket_words(
        &self,
        id: &str,
        actions: &[Action],
        operation: &str,
    ) -> Result<Words, EngineError> {
        // A just-acknowledged layer may not be in the periodic cached snapshot.
        // Resolve ownership after refresh so an account switch cannot reuse it.
        self.refresh_snapshot().await?;
        let b = self
            .signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .find(|b| b.id == id)
            .cloned()
            .ok_or_else(|| EngineError::Invalid("no such basket".into()))?;
        let spec = self
            .snapshot()
            .and_then(|s| s.specs.get(&b.symbol).cloned())
            .unwrap_or_default();
        let mut did = Vec::new();
        for (action_index, action) in actions.iter().enumerate() {
            match action {
                Action::SetStop(price) => {
                    // Only announce a stop move that actually happened: the
                    // basket has live exposure and the level really changed.
                    if self.set_basket_stop(&b, *price, true).await? {
                        did.push(words::stop_moved(&b.symbol, *price));
                    }
                }
                Action::CloseAt { hour, minute } => {
                    let at =
                        super::next_uk_time(crate::engine::now_ms() / 1000, *hour, *minute) * 1000;
                    if let Some(rec) = self.signals.lock().unwrap().basket_mut(id) {
                        rec.close_at_ms = at;
                    }
                    self.save_signals();
                    did.push(words::close_at(&b.symbol, *hour, *minute));
                }
                Action::Trail { pips } => {
                    if !pips.is_finite() || *pips <= 0.0 {
                        return Err(EngineError::Invalid("invalid_trail".into()));
                    }
                    if let Some(rec) = self.signals.lock().unwrap().basket_mut(id) {
                        rec.trail_pips = Some(*pips);
                    }
                    self.save_signals();
                    did.push(words::trailing(&b.symbol, *pips));
                }
                Action::StopPips(pips) => {
                    let legs = self.basket_legs(&b);
                    if legs.is_empty() || !pips.is_finite() || *pips <= 0.0 {
                        // Nothing changed: no notification for it.
                        continue;
                    }
                    let price = spec.round_price(
                        basket::breakeven(&legs) - b.side.sign() * pips * spec.pip_size(),
                    );
                    if self.set_basket_stop(&b, price, true).await? {
                        did.push(words::stop_pips(&b.symbol, *pips, price));
                    }
                }
                Action::StopToTarget(n) => {
                    let Some(price) = n.checked_sub(1).and_then(|i| b.targets.get(i)).copied()
                    else {
                        continue;
                    };
                    if self.set_basket_stop(&b, price, true).await? {
                        did.push(words::stop_to_target(&b.symbol, *n, price));
                    }
                }
                Action::StopOnClose { level, minutes } => {
                    if !level.is_finite() || *level <= 0.0 || *minutes == 0 {
                        return Err(EngineError::Invalid("invalid_closure_stop".into()));
                    }
                    crate::execution::validate_spec(&spec).map_err(EngineError::Invalid)?;
                    let clear = spec.round_price(
                        *level - b.side.sign() * CLOSURE_BUFFER_PIPS * spec.pip_size(),
                    );
                    self.set_basket_stop(&b, clear, true).await?;
                    if let Some(rec) = self.signals.lock().unwrap().basket_mut(id) {
                        rec.closure_stop = Some(ClosureStop {
                            level: *level,
                            minutes: *minutes,
                        });
                        rec.stop = clear;
                    }
                    self.save_signals();
                    did.push(words::stop_on_close(&b.symbol, *minutes, *level, clear));
                }
                Action::Breakeven
                    if crate::engine::now_ms() - b.limit_breakeven_ms
                        < super::store::LIMIT_BREAKEVEN_SAID_MS => {}
                Action::Breakeven | Action::BreakevenAtLimit => {
                    // Breakeven means de-risk: pull any layer that has not
                    // filled so a later entry cannot put fresh risk on after the
                    // channel has told us the trade is safe.
                    let resting = self.resting(&b);
                    let cancelled = self.cancel_basket_pending(&b).await.unwrap_or_else(|e| {
                        self.cancel_failed(&b, "channel said breakeven", &e);
                        0
                    });
                    let legs = self.basket_legs(&b);
                    if legs.is_empty() {
                        if cancelled > 0 {
                            did.push(words::cancelled(
                                &b.symbol,
                                b.side,
                                cancelled,
                                &resting,
                                Why::Breakeven,
                                false,
                            ));
                        }
                        continue;
                    }
                    let be = spec.round_price(
                        basket::breakeven(&legs) + b.side.sign() * 2.0 * spec.pip_size(),
                    );
                    // Behind its entry, a stop at breakeven would sit on the
                    // wrong side of the price and the broker refuses it. The
                    // channel wants out at breakeven, so the target goes there
                    // and the stop stays (owner, 30 Nov).
                    let market = self
                        .snapshot()
                        .and_then(|s| s.quotes.get(&b.symbol).map(|q| q.mid()))
                        .unwrap_or(0.0);
                    // At the limit, the stop goes to the far price of the
                    // trader's range: it can still lose that much, so it is
                    // not risk free, and it never loosens a stop.
                    let limit = super::store::far_limit(b.side, b.zone)
                        .map(|l| spec.round_price(l))
                        .filter(|l| {
                            matches!(action, Action::BreakevenAtLimit)
                                && (market <= 0.0
                                    || (market - l) * b.side.sign() > spec.min_stop_distance())
                        });
                    if let Some(limit) = limit {
                        let by = |l: &basket::Leg| {
                            if l.stop > 0.0 {
                                (limit - l.stop) * b.side.sign()
                            } else {
                                f64::MAX
                            }
                        };
                        if legs.iter().all(|l| by(l) >= 0.0) && legs.iter().any(|l| by(l) > 0.0) {
                            self.set_basket_stop(&b, limit, false).await?;
                            did.push(words::breakeven_at_limit(
                                &b.symbol, b.side, limit, cancelled, &resting,
                            ));
                        } else if cancelled > 0 {
                            did.push(words::cancelled(
                                &b.symbol,
                                b.side,
                                cancelled,
                                &resting,
                                Why::Breakeven,
                                true,
                            ));
                        }
                        if let Some(rec) = self.signals.lock().unwrap().basket_mut(id) {
                            rec.limit_breakeven_ms = crate::engine::now_ms();
                        }
                        self.save_signals();
                        continue;
                    }
                    if market > 0.0 && (market - be) * b.side.sign() <= 0.0 {
                        // The layers just cancelled must be gone from the
                        // account's picture before the targets are set, or the
                        // broker is asked to change an order that no longer exists.
                        if cancelled > 0 {
                            let _ = self.refresh_snapshot().await;
                        }
                        self.set_basket_targets(&b, &[be]).await?;
                        if let Some(rec) = self.signals.lock().unwrap().basket_mut(id) {
                            rec.targets = vec![be];
                        }
                        self.save_signals();
                        did.push(words::out_at_breakeven(
                            &b.symbol, b.side, be, cancelled, &resting,
                        ));
                        continue;
                    }
                    // Breakeven protects filled exposure. It must not move a
                    // deeper unfilled buy's SL above its future entry.
                    self.set_basket_stop(&b, be, false).await?;
                    if let Some(rec) = self.signals.lock().unwrap().basket_mut(id) {
                        rec.risk_free = true;
                    }
                    did.push(words::breakeven(&b.symbol, b.side, be, cancelled, &resting));
                }
                Action::SetTargets(targets) => {
                    // Same rule: no alert unless a target actually moved on a
                    // basket that has something at the broker.
                    if self.set_basket_targets(&b, targets).await? {
                        did.push(words::targets_changed(&b.symbol, targets));
                    }
                }
                Action::CloseAll => {
                    let resting = self.resting(&b);
                    let cancelled = self
                        .cancel_basket_pending(&b)
                        .await
                        .inspect_err(|e| self.cancel_failed(&b, "channel closed the trade", e))?;
                    let closed = self.close_basket(&b).await?;
                    did.push(words::closed_by_channel(
                        &b.symbol, b.side, closed, cancelled, &resting,
                    ));
                }
                Action::PartialClose { fraction } => {
                    // Banking part is de-risking, like breakeven: unfilled
                    // layers go, or a later fill puts fresh risk back on what
                    // the channel just took profit from (22 Nov review).
                    let resting = self.resting(&b);
                    let cancelled = self.cancel_basket_pending(&b).await.unwrap_or_else(|e| {
                        self.cancel_failed(&b, "channel took part profit", &e);
                        0
                    });
                    if cancelled > 0 {
                        did.push(words::cancelled(
                            &b.symbol,
                            b.side,
                            cancelled,
                            &resting,
                            Why::PartialClosed,
                            true,
                        ));
                    }
                    let mut held = self.basket_legs(&b);
                    let close_worst = self
                        .settings()
                        .signal_channels
                        .iter()
                        .find(|c| c.id == b.channel_id)
                        .map(|c| c.for_source(b.source.as_deref()).close_worst_first)
                        .unwrap_or(false);
                    if close_worst {
                        // Worst entry first: highest entry for Buy, lowest entry for Sell.
                        held.sort_by(|a, b_leg| {
                            let pa = a.entry * b.side.sign();
                            let pb = b_leg.entry * b.side.sign();
                            pb.total_cmp(&pa)
                        });
                    }
                    let legs: Vec<(i64, f64)> = held.iter().map(|l| (l.ticket, l.volume)).collect();
                    let allocation = partial_allocations(&legs, *fraction, &spec)
                        .map_err(EngineError::Invalid)?;
                    if allocation.is_empty() {
                        // There is no half of a 0.01 lot to sell. Dropping the
                        // instruction leaves the full original risk on a trade
                        // the channel has just said to de-risk, so bank the
                        // same amount with the stop instead. See
                        // signals::partial_trail for the arithmetic.
                        //
                        // Unless the same post says where the stop goes.
                        if actions.contains(&Action::BreakevenAtLimit)
                            && super::store::far_limit(b.side, b.zone).is_some()
                        {
                            did.push(words::partial_skipped(&b.symbol));
                            continue;
                        }
                        let entry = super::basket::breakeven(&held);
                        let market = self
                            .snapshot()
                            .and_then(|s| {
                                s.quotes
                                    .get(&b.symbol)
                                    .map(|q| if b.side == Side::Buy { q.bid } else { q.ask })
                            })
                            .unwrap_or(0.0);
                        match super::partial_trail::partial_as_stop(
                            b.side, entry, b.stop, market, *fraction, &spec,
                        ) {
                            Some(tighter) => {
                                self.set_basket_stop(&b, tighter, false).await?;
                                if let Some(rec) = self.signals.lock().unwrap().basket_mut(id) {
                                    rec.stop = tighter;
                                }
                                self.save_signals();
                                did.push(words::partial_as_stop(&b.symbol, tighter));
                            }
                            None => did.push(words::partial_skipped(&b.symbol)),
                        }
                        continue;
                    }
                    let mut volume = 0.0;
                    for (ticket, amount) in allocation {
                        self.checked_signal_command(
                            format!("{}-partial-{}-{}-{}", b.id, operation, action_index, ticket),
                            BrokerCommand::ClosePosition {
                                ticket,
                                volume: Some(amount),
                            },
                        )
                        .await?;
                        volume += amount;
                    }
                    did.push(words::partial_closed(&b.symbol, volume));
                }
                Action::CancelPending => {
                    if !self.basket_legs(&b).is_empty() || self.move_already_happened(&b) {
                        let resting = self.resting(&b);
                        let cancelled = self.cancel_basket_pending(&b).await.inspect_err(|e| {
                            self.cancel_failed(&b, "channel cancelled the pending orders", e)
                        })?;
                        let open = !self.basket_legs(&b).is_empty();
                        if cancelled > 0 {
                            did.push(words::cancelled(
                                &b.symbol,
                                b.side,
                                cancelled,
                                &resting,
                                Why::ChannelPulledPending,
                                open,
                            ));
                        }
                    }
                }
                Action::CancelAtCandleClose { minutes } => {
                    let span = (*minutes).max(1) as i64 * 60_000;
                    let at = (crate::engine::now_ms() / span + 1) * span;
                    if let Some(rec) = self.signals.lock().unwrap().basket_mut(id) {
                        rec.pending_until_ms = at;
                    }
                    self.save_signals();
                    did.push(words::expires_at_candle_close(&b.symbol, *minutes));
                }
                Action::Cancel => {
                    let resting = self.resting(&b);
                    let cancelled = self
                        .cancel_basket_pending(&b)
                        .await
                        .inspect_err(|e| self.cancel_failed(&b, "channel cancelled the call", e))?;
                    let open = !self.basket_legs(&b).is_empty();
                    if cancelled > 0 {
                        did.push(words::cancelled(
                            &b.symbol,
                            b.side,
                            cancelled,
                            &resting,
                            Why::ChannelCancelled,
                            open,
                        ));
                    }
                }
                Action::EntryMissed => {
                    let resting = self.resting(&b);
                    let cancelled = self
                        .cancel_basket_pending(&b)
                        .await
                        .inspect_err(|e| self.cancel_failed(&b, "entry missed", e))?;
                    if cancelled > 0 {
                        let open = !self.basket_legs(&b).is_empty();
                        did.push(words::cancelled(
                            &b.symbol,
                            b.side,
                            cancelled,
                            &resting,
                            Why::EntryMissed,
                            open,
                        ));
                    }
                }
                Action::TargetHit(n) => {
                    // A target is in — the move has started. Pull the layers
                    // that have not filled: chasing a deeper entry now just adds
                    // risk against a trade already in profit. (What has filled
                    // keeps running under the trailing stop.)
                    let resting = self.resting(&b);
                    let cancelled = self.cancel_basket_pending(&b).await.unwrap_or_else(|e| {
                        self.cancel_failed(&b, "a target was hit", &e);
                        0
                    });
                    let open = !self.basket_legs(&b).is_empty();
                    if cancelled > 0 {
                        did.push(words::cancelled(
                            &b.symbol,
                            b.side,
                            cancelled,
                            &resting,
                            Why::TargetHit(*n),
                            open,
                        ));
                    }
                }
            }
            self.save_signals();
        }
        Ok(Words::join(&did))
    }

    async fn checked_signal_command(
        &self,
        id: String,
        command: BrokerCommand,
    ) -> Result<BrokerResult, EngineError> {
        // One automatic change per ticket and kind at a time: sent again while
        // the broker had not yet answered the last, changes queued behind
        // themselves at a slow dealer (29 Sep).
        if let Some(target) = command.target() {
            let waiting = self.ledger.uncertain()?.into_iter().any(|(other, raw)| {
                other != id
                    && serde_json::from_str::<BrokerCommand>(&raw)
                        .ok()
                        .and_then(|c| c.target())
                        == Some(target)
            });
            if waiting {
                return Err(EngineError::Uncertain(IN_FLIGHT.into()));
            }
        }
        let r = self
            .mutate(MutateRequest {
                client_mutation_id: id,
                command: command.clone(),
                risk_cash: None,
            })
            .await?;
        if !r.ok {
            return Err(EngineError::Invalid(format!(
                "broker_rejected: {}",
                r.error
            )));
        }
        // Preserve the acknowledged complementary field for the next action in
        // this message. This is not an atomic multi-action broker transaction.
        if let Some(snap) = self.snapshot.write().unwrap().as_mut() {
            match command {
                BrokerCommand::ModifyPosition { ticket, sl, tp } => {
                    if let Some(p) = snap.positions.iter_mut().find(|p| p.ticket == ticket) {
                        p.sl = sl;
                        p.tp = tp;
                    }
                }
                BrokerCommand::ModifyOrder {
                    ticket,
                    price,
                    sl,
                    tp,
                } => {
                    if let Some(o) = snap.orders.iter_mut().find(|o| o.ticket == ticket) {
                        o.price = price;
                        o.sl = sl;
                        o.tp = tp;
                    }
                }
                _ => {}
            }
        }
        Ok(r)
    }

    pub fn basket_legs(&self, b: &Basket) -> Vec<basket::Leg> {
        let snap = self.snapshot.read().unwrap();
        let Some(snap) = snap.as_ref() else {
            return Vec::new();
        };
        snap.positions
            .iter()
            .filter(|p| b.tickets.contains(&p.ticket))
            .map(|p| basket::Leg {
                ticket: p.ticket,
                entry: p.price_open,
                volume: p.volume,
                stop: p.sl,
            })
            .collect()
    }

    /// Fresh live mid-price for `symbol` right now (within `max_quote_age_ms`
    /// and at most 10 s old), so `been_there` knows whether a limit order was
    /// posted near entry or already beyond TP1 (waiting for a pullback).
    /// Stale pre-sleep quotes (e.g. 20 s old) return `None`.
    fn fresh_posted_price(&self, symbol: &str) -> Option<f64> {
        let now = crate::engine::now_ms();
        let max_age = (self.settings().max_quote_age_ms as i64)
            .min(10_000)
            .max(1_000);
        let snap = self.snapshot()?;
        let q = snap.quotes.get(symbol)?;
        let mid = q.mid();
        (mid.is_finite() && mid > 0.0 && now.saturating_sub(q.time_ms) <= max_age).then_some(mid)
    }

    pub(crate) fn move_already_happened(&self, b: &Basket) -> bool {
        let bars = self
            .bars
            .range(
                &b.symbol,
                Timeframe::M1,
                b.opened_ms / 1000,
                crate::engine::now_ms() / 1000,
                5_000,
            )
            .unwrap_or_default();
        // A quote seen before the basket was placed says nothing about what
        // price did since. A phone woken by the "Place it" button still holds
        // the last tick from before it slept, minutes old and often below the
        // target the call was posted under.
        let live = self.snapshot().and_then(|s| {
            s.quotes
                .get(&b.symbol)
                .filter(|q| q.time_ms >= b.opened_ms)
                .map(|q| q.mid())
        });
        // The entry that would fill first: the nearest resting order.
        let sign = b.side.sign();
        let entry = self.snapshot().and_then(|s| {
            s.orders
                .iter()
                .filter(|o| b.tickets.contains(&o.ticket))
                .map(|o| o.price)
                .reduce(|a, x| if (x - a) * sign > 0.0 { x } else { a })
        });
        let posted_price = self
            .signals
            .lock()
            .unwrap()
            .posted_prices
            .get(&b.id)
            .copied();
        let happened = been_there_from(
            sign,
            b.targets.first().copied(),
            b.stop,
            &bars,
            live,
            entry,
            posted_price,
        );
        if happened {
            tracing::info!(target: "talyon_core::signals", "{}: move already happened: target {:?}, stop {}, entry {:?}, posted {:?}, live {:?}, {} bar(s) since {}", b.id, b.targets.first(), b.stop, entry, posted_price, live, bars.len(), b.opened_ms);
        }
        happened
    }

    /// Whether price has already reached TP1 or SL for an unentered [Plan]
    /// since [since_ms]. On arrival ([check_fresh_stop] = true), a non-stale
    /// quote already at/past the stop also disqualifies the call immediately,
    /// while TP1 respects quote freshness (`q.time_ms >= since_ms`) so stale
    /// pre-signal ticks do not reject a fresh call.
    ///
    /// [on_arrival] with no bar since the post: only the stop can say it is
    /// over. A limit posted with price already beyond TP1 waits for the
    /// pull-back ("BUY LIMITS 2323 - 09, TP1 2327" with gold at 2328; see
    /// [been_there]), and the live price alone cannot tell that apart.
    pub(crate) fn plan_move_already_happened(
        &self,
        plan: &Plan,
        since_ms: i64,
        posted_price: Option<f64>,
        check_fresh_stop: bool,
        on_arrival: bool,
    ) -> bool {
        let now = crate::engine::now_ms();
        let bars = self
            .bars
            .range(
                &plan.symbol,
                Timeframe::M1,
                since_ms / 1000,
                now / 1000,
                5_000,
            )
            .unwrap_or_default();
        let max_quote_age_ms = self.settings().max_quote_age_ms as i64;
        let snap = self.snapshot();
        let quote = snap.as_ref().and_then(|s| s.quotes.get(&plan.symbol));
        let live = quote.filter(|q| q.time_ms >= since_ms).map(|q| q.mid());
        let sign = plan.side.sign();
        let entry = plan
            .legs
            .iter()
            .filter(|l| l.entry > 0.0)
            .map(|l| l.entry)
            .reduce(|a, x| if (x - a) * sign > 0.0 { x } else { a });
        let stop_broken = check_fresh_stop
            && plan.stop > 0.0
            && quote
                .filter(|q| now - q.time_ms <= max_quote_age_ms)
                .is_some_and(|q| (q.mid() - plan.stop) * sign <= 0.0);
        let target = plan
            .targets
            .first()
            .copied()
            .filter(|_| !(on_arrival && bars.is_empty()));
        let happened = stop_broken
            || been_there_from(sign, target, plan.stop, &bars, live, entry, posted_price);
        if happened {
            tracing::info!(
                target: "talyon_core::signals",
                "{} {:?}: TP1 or stop hit before entry (target {:?}, stop {}, entry {:?}, posted {:?}, live {:?}, stop_broken {}, {} bar(s) since {})",
                plan.symbol, plan.side, plan.targets.first(), plan.stop, entry, posted_price, live, stop_broken, bars.len(), since_ms
            );
        }
        happened
    }

    pub fn closure_stops_hit(&self, symbol: &str, minutes: u32, close: f64) -> Vec<String> {
        self.signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .filter(|b| b.closed_ms == 0 && b.symbol == symbol)
            .filter_map(|b| {
                let c = b.closure_stop?;
                (c.minutes == minutes && (close - c.level) * b.side.sign() < 0.0)
                    .then(|| b.id.clone())
            })
            .collect()
    }

    /// Move the basket's stop. Returns `true` only when something genuinely
    /// changed — a live position or resting order had its stop moved. Returns
    /// `false` when the basket has no exposure at all (a zone that never
    /// triggered) or every order already sits at this level, so the caller can
    /// stay silent instead of announcing a move that did not happen.
    async fn set_basket_stop(
        &self,
        b: &Basket,
        price: f64,
        include_pending: bool,
    ) -> Result<bool, EngineError> {
        if !price.is_finite() || price <= 0.0 {
            return Err(EngineError::Invalid("invalid_protective_stop".into()));
        }
        let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
        let spec = snap.specs.get(&b.symbol).cloned().unwrap_or_default();
        let price = spec.round_price(price);
        let has_position = snap.positions.iter().any(|p| b.tickets.contains(&p.ticket));
        let has_order = snap
            .orders
            .iter()
            .any(|o| b.tickets.contains(&o.ticket) && !self.cancel_done(b, o.ticket));
        // Nothing at the broker: a signal whose entry zone was never reached
        // owns no position and no resting order. There is nothing to move and
        // nothing worth telling the owner about.
        if !has_position && !has_order {
            return Ok(false);
        }
        let mut changed = false;
        for p in snap
            .positions
            .iter()
            .filter(|p| b.tickets.contains(&p.ticket))
        {
            if spec.round_price(p.sl) == price {
                continue;
            } // already there
            // Each move is its own command. Keyed on the price alone, moving
            // back to a level used before (2973 -> 2960 -> 2973) returned the
            // old receipt and sent nothing, and the same level with a new
            // target was refused as a conflict. A modify sent twice is harmless.
            self.checked_signal_command(
                format!(
                    "{}-sl-{}-{:x}-{}",
                    b.id,
                    p.ticket,
                    price.to_bits(),
                    crate::engine::now_ms()
                ),
                BrokerCommand::ModifyPosition {
                    ticket: p.ticket,
                    sl: price,
                    tp: p.tp,
                },
            )
            .await?;
            changed = true;
        }
        if include_pending {
            for o in snap
                .orders
                .iter()
                .filter(|o| b.tickets.contains(&o.ticket) && !self.cancel_done(b, o.ticket))
            {
                if spec.round_price(o.sl) == price {
                    continue;
                }
                self.checked_signal_command(
                    format!(
                        "{}-osl-{}-{:x}-{}",
                        b.id,
                        o.ticket,
                        price.to_bits(),
                        crate::engine::now_ms()
                    ),
                    BrokerCommand::ModifyOrder {
                        ticket: o.ticket,
                        price: o.price,
                        sl: price,
                        tp: o.tp,
                    },
                )
                .await?;
                changed = true;
            }
        }
        if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
            rec.stop = price;
        }
        self.save_signals();
        Ok(changed)
    }

    /// Change the basket's targets. Same contract as `set_basket_stop`: `true`
    /// only when a live position or resting order actually had its target
    /// moved, so a no-op re-send or a never-triggered zone stays silent.
    /// The channel's settings, or a new channel's defaults once it has gone
    /// from the settings, so a basket it left behind keeps its default exit.
    fn channel_config(&self, channel_id: i64, name: &str) -> super::ChannelConfig {
        self.settings()
            .signal_channels
            .iter()
            .find(|c| c.id == channel_id)
            .cloned()
            .unwrap_or_else(|| super::ChannelConfig::new(channel_id, name))
    }

    async fn set_basket_targets(&self, b: &Basket, targets: &[f64]) -> Result<bool, EngineError> {
        if targets.iter().any(|t| !t.is_finite() || *t <= 0.0) {
            return Err(EngineError::Invalid("invalid_provider_targets".into()));
        }
        let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
        let spec = snap.specs.get(&b.symbol).cloned().unwrap_or_default();
        // The same reachable target the entry used, so management does not
        // quietly push the ceiling out of reach again.
        let channel = self
            .channel_config(b.channel_id, &b.channel)
            .for_source(b.source.as_deref());
        let exit = channel.exit;
        let target = spec.round_price(super::take_profit::broker_target(targets, &channel));
        // With one target per layer, the open layers are re-ranked deepest
        // first and each gets its own.
        let own: std::collections::HashMap<i64, f64> = if exit.stagger_targets {
            let held: Vec<(i64, f64)> = snap
                .positions
                .iter()
                .filter(|p| b.tickets.contains(&p.ticket))
                .map(|p| (p.ticket, p.price_open))
                .chain(
                    snap.orders
                        .iter()
                        .filter(|o| b.tickets.contains(&o.ticket))
                        .map(|o| (o.ticket, o.price)),
                )
                .collect();
            let entries: Vec<f64> = held.iter().map(|(_, e)| *e).collect();
            held.iter()
                .zip(basket::depth_ranks(&entries, b.side))
                .map(|((t, _), r)| (*t, spec.round_price(basket::staggered_target(targets, r))))
                .collect()
        } else {
            std::collections::HashMap::new()
        };
        let has_position = snap.positions.iter().any(|p| b.tickets.contains(&p.ticket));
        let has_order = snap
            .orders
            .iter()
            .any(|o| b.tickets.contains(&o.ticket) && !self.cancel_done(b, o.ticket));
        if !has_position && !has_order {
            return Ok(false);
        }
        let mut changed = false;
        for p in snap
            .positions
            .iter()
            .filter(|p| b.tickets.contains(&p.ticket))
        {
            let target = own.get(&p.ticket).copied().unwrap_or(target);
            if spec.round_price(p.tp) == target {
                continue;
            }
            self.checked_signal_command(
                format!(
                    "{}-tp-{}-{:x}-{}",
                    b.id,
                    p.ticket,
                    target.to_bits(),
                    crate::engine::now_ms()
                ),
                BrokerCommand::ModifyPosition {
                    ticket: p.ticket,
                    sl: p.sl,
                    tp: target,
                },
            )
            .await?;
            changed = true;
        }
        for o in snap
            .orders
            .iter()
            .filter(|o| b.tickets.contains(&o.ticket) && !self.cancel_done(b, o.ticket))
        {
            let target = own.get(&o.ticket).copied().unwrap_or(target);
            if spec.round_price(o.tp) == target {
                continue;
            }
            self.checked_signal_command(
                format!(
                    "{}-otp-{}-{:x}-{}",
                    b.id,
                    o.ticket,
                    target.to_bits(),
                    crate::engine::now_ms()
                ),
                BrokerCommand::ModifyOrder {
                    ticket: o.ticket,
                    price: o.price,
                    sl: o.sl,
                    tp: target,
                },
            )
            .await?;
            changed = true;
        }
        if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
            rec.targets = targets.to_vec();
        }
        self.save_signals();
        Ok(changed)
    }

    pub(crate) async fn close_basket(&self, b: &Basket) -> Result<usize, EngineError> {
        let legs = self.basket_legs(b);
        for leg in &legs {
            self.checked_signal_command(
                format!("{}-close-{}", b.id, leg.ticket),
                BrokerCommand::ClosePosition {
                    ticket: leg.ticket,
                    volume: None,
                },
            )
            .await?;
        }
        {
            let now = crate::engine::now_ms();
            let mut store = self.signals.lock().unwrap();
            let closed = store.basket_mut(&b.id).map(|rec| {
                rec.closed_ms = now;
                let c = rec.clone();
                rec.last_pnl = None;
                c
            });
            if let Some(c) = closed {
                store.record_result(&c, now);
            }
        }
        self.save_signals();
        Ok(legs.len())
    }

    /// Tell the phone what happened to a signal's trade, in words a person
    /// reads on a lock screen (signals::words).
    pub(crate) fn tell(&self, basket: &str, channel: &str, said: Words) {
        let symbol = self
            .signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .find(|b| b.id == basket)
            .map(|b| b.symbol.clone())
            .unwrap_or_default();
        self.emit(crate::engine::Event::SignalManaged {
            id: basket.to_string(),
            channel: channel.to_string(),
            what: said.body,
            title: said.title,
            symbol,
        });
    }

    /// The basket's orders still resting at the broker, read just before
    /// they are cancelled, so the notice can give their prices and size.
    fn resting(&self, b: &Basket) -> Resting {
        let Some(snap) = self.snapshot() else {
            return Resting::default();
        };
        let orders: Vec<_> = snap
            .orders
            .iter()
            .filter(|o| b.tickets.contains(&o.ticket))
            .collect();
        Resting {
            prices: orders.iter().map(|o| o.price).collect(),
            lots: orders.iter().map(|o| o.volume).sum(),
        }
    }

    pub(crate) fn cancel_failed(&self, b: &Basket, why: &str, e: &EngineError) {
        tracing::warn!(target: "talyon_core::signals", "{}: cancel ({why}) failed: {e}", b.id);
        if matches!(e, EngineError::Uncertain(m) if m == IN_FLIGHT) {
            return;
        }
        // Once per basket and reason: a cancel retried every pass pushed the
        // same warning to the phone every few seconds.
        let key = format!("{}-cancel-warned-{why}", b.id);
        if self.ledger.kv_get(&key).ok().flatten().is_some() {
            return;
        }
        let _ = self.ledger.kv_set(&key, "1");
        self.emit(crate::engine::Event::Warning { message: format!(
            "Could not cancel the unfilled {} order from {} ({why}). It may still fill. The broker said: {e}",
            words::market(&b.symbol), channel_tag(&b.channel)) });
    }

    /// Whether the broker has accepted this order's cancel, even while a
    /// snapshot taken before its answer still shows the order resting. A stop
    /// or target sent to it then came back "order not found" and failed the
    /// rest of the trader's instruction (30 Nov).
    fn cancel_done(&self, b: &Basket, ticket: i64) -> bool {
        let base = format!("{}-cancel-{}", b.id, ticket);
        self.ledger.mutation_status(&base).ok().flatten().as_deref() == Some("succeeded")
            || self
                .ledger
                .kv_get(&format!("{base}-done"))
                .ok()
                .flatten()
                .is_some()
    }

    pub(crate) async fn cancel_basket_pending(&self, b: &Basket) -> Result<usize, EngineError> {
        let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
        // Legs still waiting to be sent behind one the broker has not yet
        // confirmed go with the resting orders: whatever ended the signal's
        // entries ends them too, and they are counted as cancelled.
        let unsent = self
            .signals
            .lock()
            .unwrap()
            .basket_mut(&b.id)
            .and_then(|x| x.unsent.take())
            .map_or(0, |u| u.legs.len());
        if unsent > 0 {
            self.save_signals();
            tracing::info!(target: "talyon_core::signals", "{}: {unsent} leg(s) waiting to be sent are dropped with its pending orders", b.id);
        }
        // An order already cancelled can still be in a snapshot taken before the
        // broker answered; counting it again announced the same cancel four
        // times on 24 Sep.
        let pending: Vec<i64> = snap
            .orders
            .iter()
            .filter(|o| b.tickets.contains(&o.ticket))
            .map(|o| o.ticket)
            .filter(|t| !self.cancel_done(b, *t))
            .collect();
        let mut sent = 0;
        for ticket in &pending {
            // The ledger answers a repeated id with its first outcome, so a
            // cancel that failed would fail the same way for good and leave
            // the order resting: a retry goes out under a new id. Only once
            // the last attempt has a definite answer, though: resent while it
            // was still in doubt, one cancel went to a slow dealer on every
            // pass and queued behind itself (29 Sep).
            let base = format!("{}-cancel-{}", b.id, ticket);
            let last = self
                .ledger
                .kv_get(&format!("{base}-last"))
                .ok()
                .flatten()
                .unwrap_or_else(|| base.clone());
            let id = match self.ledger.mutation_status(&last).ok().flatten().as_deref() {
                None => base.clone(),
                Some("rejected") => format!("{base}-{}", crate::engine::now_ms()),
                Some(_) => continue,
            };
            let _ = self.ledger.kv_set(&format!("{base}-last"), &id);
            sent += 1;
            self.checked_signal_command(id.clone(), BrokerCommand::CancelOrder { ticket: *ticket })
                .await?;
            if id != base {
                let _ = self.ledger.kv_set(&format!("{base}-done"), "1");
            }
        }
        Ok(sent + unsent)
    }

    /// Carry out the steps of the channel's take-profit plan that `reached`
    /// targets have made due: close their share of the position at the
    /// market, then say where they want the stop. `legs` is brought up to
    /// date with what is left open.
    ///
    /// A step is marked done only once every close for it has been accepted.
    /// A close that fails is tried again on the next pass, and asks only for
    /// what is still owed, because what has closed is read from the position.
    async fn take_profit_due(
        &self,
        b: &Basket,
        cfg: &super::ChannelConfig,
        reached: usize,
        legs: &mut Vec<basket::Leg>,
        spec: &SymbolSpec,
    ) -> Option<f64> {
        let open: f64 = legs.iter().map(|l| l.volume).sum();
        let progress = {
            let mut store = self.signals.lock().unwrap();
            let p = store.take_profit.entry(b.id.clone()).or_default();
            // A relayer filled after TP1 joins what the shares are of.
            p.count(legs);
            p.clone()
        };
        self.save_signals();
        let due = super::take_profit::due(
            &cfg.take_profit_plan,
            reached,
            &progress,
            open,
            spec,
            cfg.close_all_when_too_small,
        )?;
        let mut closed = 0.0;
        for (ticket, amount) in super::take_profit::allocate(legs, b.side, due.close, spec) {
            let id = format!("{}-tp{}-{}-{:x}", b.id, due.done, ticket, amount.to_bits());
            if let Err(e) = self
                .checked_signal_command(
                    id,
                    BrokerCommand::ClosePosition {
                        ticket,
                        volume: Some(amount),
                    },
                )
                .await
            {
                tracing::warn!(target: "talyon_core::signals", "{}: take-profit step {}: closing {amount} of {ticket}: {e}", b.id, due.done);
                return None;
            }
            closed += amount;
        }
        if let Some(p) = self.signals.lock().unwrap().take_profit.get_mut(&b.id) {
            p.done = due.done;
        }
        self.save_signals();
        if closed > 0.0 {
            if let Err(e) = self.refresh_snapshot().await {
                tracing::warn!(target: "talyon_core::signals", "{}: reading the position after the take-profit: {e}", b.id);
            }
            *legs = self.basket_legs(b);
        }
        let step = &cfg.take_profit_plan[due.done - 1];
        let carried =
            (due.carried > 1e-9).then_some((due.carried, due.done < cfg.take_profit_plan.len()));
        let said = words::take_profit_step(&b.symbol, step.target, closed, carried);
        tracing::info!(target: "talyon_core::signals", "{}: {}", b.id, said.body);
        self.tell(&b.id, &b.channel, said);
        super::take_profit::stop_after(
            &cfg.take_profit_plan,
            progress.done,
            due.done,
            &b.targets,
            legs,
            b.side,
            spec.pip_size(),
        )
    }

    pub async fn manage_signal_baskets(&self) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        if self
            .stale_ms()
            .is_none_or(|age| age < 0 || age > self.settings().max_stale_ms as i64)
        {
            return;
        }
        let mut adopted: Vec<(Basket, i64)> = Vec::new();
        {
            let mut store = self.signals.lock().unwrap();
            for b in &mut store.baskets {
                // An entry whose reply never came back is at the broker with
                // no ticket on its basket, so nothing manages it: 23 Sep, a DS
                // Zone sell ran to +250 pips on the stop it was placed with.
                // Every leg carries "#<hash of its mutation id>" in its
                // comment, which leads back here.
                if b.tickets.is_empty()
                    && snapshot.timestamp_ms.saturating_sub(b.opened_ms) < 86_400_000
                {
                    let tags: Vec<String> = (0..10)
                        .map(|n| {
                            format!("#{}", crate::engine::short_id(&format!("{}-leg{n}", b.id)))
                        })
                        .collect();
                    let found: Vec<i64> = snapshot
                        .positions
                        .iter()
                        .map(|p| (p.ticket, &p.comment))
                        .chain(snapshot.orders.iter().map(|o| (o.ticket, &o.comment)))
                        .filter(|(_, c)| tags.iter().any(|t| c.ends_with(t.as_str())))
                        .map(|(t, _)| t)
                        .collect();
                    for t in found {
                        if !b.tickets.contains(&t) {
                            b.tickets.push(t);
                            adopted.push((b.clone(), t));
                        }
                    }
                }
                let has_live_ticket = b
                    .tickets
                    .iter()
                    .any(|t| snapshot.position(*t).is_some() || snapshot.order(*t).is_some());
                if has_live_ticket {
                    b.closed_ms = 0;
                }
            }
        }
        if !adopted.is_empty() {
            self.save_signals();
            for (b, ticket) in adopted {
                tracing::warn!(target: "talyon_core::signals", "{}: adopted ticket {ticket} found at the broker by its comment tag", b.id);
                let _ = self.ledger.record_ownership(
                    &self.signal_account(),
                    &crate::research::scorecard::Attribution {
                        source: format!("channel:{}", b.channel_id),
                        label: b.channel.clone(),
                        basket: b.id.clone(),
                        symbol: b.symbol.clone(),
                        ticket,
                    },
                );
                // A basket that said "sent, awaiting broker" says "placed"
                // once it has settled; "found at the broker" too is one
                // notification more than happened.
                if b.unsent.is_none() {
                    self.tell(&b.id, &b.channel, words::adopted(&b.symbol, ticket));
                }
            }
        }
        // "Stop copying at a loss": bring each channel's count up to date and
        // act for one that has reached its limit (signals::copy_stop).
        self.copy_stop_pass(None).await;
        // Any signal waiting for approval whose TP1 or stop printed before
        // entry is over: close the offer automatically and dismiss its alert.
        let waiting: Vec<(Pending, Option<f64>)> = {
            let store = self.signals.lock().unwrap();
            store
                .pending
                .iter()
                .filter(|p| p.decided.is_none())
                .map(|p| (p.clone(), store.posted_prices.get(&p.id).copied()))
                .collect()
        };
        let mut withdrawn_pending: Vec<(String, String, i64, i64)> = Vec::new();
        for (p, posted_price) in waiting {
            if self.plan_move_already_happened(&p.plan, p.at_ms, posted_price, false, false) {
                withdrawn_pending.push((p.id, p.channel, p.channel_id, p.message_id));
            }
        }
        if !withdrawn_pending.is_empty() {
            {
                let mut store = self.signals.lock().unwrap();
                for (id, _, _, _) in &withdrawn_pending {
                    if let Some(rec) = store
                        .pending
                        .iter_mut()
                        .find(|q| &q.id == id && q.decided.is_none())
                    {
                        rec.decided = Some("withdrawn".into());
                    }
                }
            }
            self.save_signals();
            let account = self.signal_account();
            for (id, channel, channel_id, message_id) in withdrawn_pending {
                tracing::info!(target: "talyon_core::signals", "{id}: TP1 or stop hit before approval, withdrawn automatically");
                let _ = self.ledger.signal_decision(
                    &account,
                    channel_id,
                    message_id,
                    &Handled::Ignored {
                        reason: "TP1 or stop hit before entry".into(),
                    },
                );
                self.emit(crate::engine::Event::SignalWithdrawn { id, channel });
            }
        }
        let baskets: Vec<Basket> = self
            .signals
            .lock()
            .unwrap()
            .open_baskets()
            .cloned()
            .collect();
        for b in baskets {
            let settings = self.settings();
            let Some(mut cfg) = settings
                .signal_channels
                .iter()
                .find(|c| c.id == b.channel_id)
                .map(|c| c.for_source(b.source.as_deref()))
            else {
                continue;
            };
            // Read before a trade's own trail turns "hold" into a trail: the
            // channel's own way at TP1 stands.
            let at_first = basket::at_first_target(&cfg);
            if let Some(pips) = b.trail_pips {
                cfg.trail_pips = pips;
                cfg.trail_r = 0.0;
                cfg.after_breakeven = super::AfterBreakeven::Trail;
            }
            let Some(spec) = snapshot.specs.get(&b.symbol) else {
                continue;
            };
            let mut legs = self.basket_legs(&b);
            // A trader with a cool-off rule: what his trade stands at, so its
            // result is known the moment it closes.
            if b.source.is_some() && !legs.is_empty() {
                let pnl: f64 = snapshot
                    .positions
                    .iter()
                    .filter(|p| b.tickets.contains(&p.ticket))
                    .map(|p| p.profit + p.swap + p.commission)
                    .sum();
                if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
                    rec.last_pnl = Some(pnl);
                }
            }
            // The first entry, noted while its leg is open: the TP1 lock is
            // measured from it after that leg has closed.
            let mut b = b;
            if b.first_entry.is_none() {
                if let Some(first) = legs.iter().min_by_key(|l| l.ticket).map(|l| l.entry) {
                    if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
                        rec.first_entry = Some(first);
                    }
                    self.save_signals();
                    b.first_entry = Some(first);
                }
            }
            // One side of a two-sided post has filled: the other side's
            // orders go. If both filled before this pass saw either, both
            // stay, each on its own stop.
            if !legs.is_empty() {
                if let Some(p) = self
                    .open_partner(&b)
                    .filter(|p| self.basket_legs(p).is_empty())
                {
                    let resting = self.resting(&p);
                    match self.cancel_basket_pending(&p).await {
                        Ok(n) => {
                            if let Some(rec) = self.signals.lock().unwrap().basket_mut(&p.id) {
                                rec.closed_ms = crate::engine::now_ms();
                            }
                            self.save_signals();
                            tracing::info!(target: "talyon_core::signals", "{}: filled, so its other side {} is cancelled ({n})", b.id, p.id);
                            if n > 0 {
                                self.tell(
                                    &p.id,
                                    &p.channel,
                                    words::cancelled(
                                        &p.symbol,
                                        p.side,
                                        n,
                                        &resting,
                                        Why::OtherSideFilled(b.side),
                                        false,
                                    ),
                                );
                            }
                        }
                        Err(e) => {
                            tracing::warn!(target: "talyon_core::signals", "{}: cancelling the other side {}: {e}", b.id, p.id)
                        }
                    }
                }
            }
            let has_pending = b.tickets.iter().any(|t| snapshot.order(*t).is_some());
            // Pull a resting order once its entry window has passed. Orders are
            // placed good-till-cancelled (broker expiry 0), so without this a
            // limit from hours ago fills on a signal the channel has long left
            // behind. The window is the channel's own pending_ttl_minutes.
            if has_pending && cfg.pending_ttl_minutes > 0 {
                let age_ms = snapshot.timestamp_ms.saturating_sub(b.opened_ms);
                if age_ms > cfg.pending_ttl_minutes as i64 * 60_000 {
                    let resting = self.resting(&b);
                    match self.cancel_basket_pending(&b).await {
                        Ok(n) if n > 0 => {
                            tracing::info!(target: "talyon_core::signals", "{}: cancelled {n} pending leg(s) past {}min TTL", b.id, cfg.pending_ttl_minutes);
                            let why = Why::Expired {
                                minutes: cfg.pending_ttl_minutes as u32,
                            };
                            self.tell(
                                &b.id,
                                &b.channel,
                                words::cancelled(
                                    &b.symbol,
                                    b.side,
                                    n,
                                    &resting,
                                    why,
                                    !legs.is_empty(),
                                ),
                            );
                        }
                        Ok(_) => {}
                        Err(e) => self.cancel_failed(&b, "entry window passed", &e),
                    }
                }
            }
            // "Valid to the end of the candle": what never filled goes then.
            if has_pending
                && b.pending_until_ms > 0
                && crate::engine::now_ms() >= b.pending_until_ms
            {
                let resting = self.resting(&b);
                match self.cancel_basket_pending(&b).await {
                    Ok(n) if n > 0 => {
                        tracing::info!(target: "talyon_core::signals", "{}: candle closed unfilled, cancelled {n}", b.id);
                        self.tell(
                            &b.id,
                            &b.channel,
                            words::cancelled(
                                &b.symbol,
                                b.side,
                                n,
                                &resting,
                                Why::CandleClosed,
                                !legs.is_empty(),
                            ),
                        );
                    }
                    Ok(_) => {}
                    Err(e) => self.cancel_failed(&b, "candle closed unfilled", &e),
                }
            }
            // "cut it at <time>": out at the time the channel gave.
            if b.close_at_ms > 0 && crate::engine::now_ms() >= b.close_at_ms {
                let cancelled = self.cancel_basket_pending(&b).await.unwrap_or_else(|e| {
                    self.cancel_failed(&b, "closing at the time the channel gave", &e);
                    0
                });
                match self.close_basket(&b).await {
                    Ok(n) => {
                        tracing::info!(target: "talyon_core::signals", "{}: closed at the channel's time, {n} leg(s), {cancelled} pending", b.id);
                        self.tell(
                            &b.id,
                            &b.channel,
                            words::closed_on_time(&b.symbol, n, cancelled),
                        );
                    }
                    Err(e) => {
                        tracing::warn!(target: "talyon_core::signals", "{}: timed close: {e}", b.id)
                    }
                }
                continue;
            }
            // A call whose TP1 (or stop) printed while none of it filled: the
            // move happened without us. Left resting, the limit opens a trade on
            // a call the channel has finished with, even after it has reported
            // its targets and called the other side.
            if has_pending && legs.is_empty() && self.move_already_happened(&b) {
                let resting = self.resting(&b);
                match self.cancel_basket_pending(&b).await {
                    Ok(n) if n > 0 => {
                        tracing::info!(target: "talyon_core::signals", "{}: TP1 or stop printed before any entry filled, cancelled {n}", b.id);
                        self.tell(
                            &b.id,
                            &b.channel,
                            words::cancelled(
                                &b.symbol,
                                b.side,
                                n,
                                &resting,
                                Why::MoveHappened,
                                false,
                            ),
                        );
                    }
                    Ok(_) => {}
                    Err(e) => {
                        self.cancel_failed(&b, "the move happened before the entry filled", &e)
                    }
                }
                continue;
            }
            if legs.is_empty() {
                // Everything it placed has gone -- or it placed nothing at all,
                // and is old enough that its tickets are not still on the way.
                // A basket that placed nothing used to stay open for good,
                // holding one of the channel's slots, so every later signal on
                // that channel was refused as TooManyOpen.
                // One whose legs wait on a broker answer is still on its
                // way, however long that takes (see signals::resume).
                let waiting = self
                    .signals
                    .lock()
                    .unwrap()
                    .baskets
                    .iter()
                    .any(|x| x.id == b.id && x.unsent.is_some());
                let placed_nothing = b.tickets.is_empty()
                    && !waiting
                    && snapshot.timestamp_ms.saturating_sub(b.opened_ms) > EMPTY_BASKET_GRACE_MS;
                let all_gone = !b.tickets.is_empty() && snapshot.timestamp_ms > b.opened_ms;
                if !has_pending && (all_gone || placed_nothing) {
                    let now = crate::engine::now_ms();
                    let mut store = self.signals.lock().unwrap();
                    let closed = store.basket_mut(&b.id).map(|rec| {
                        rec.closed_ms = now;
                        let c = rec.clone();
                        rec.last_pnl = None;
                        c
                    });
                    if let Some(c) = closed {
                        store.record_result(&c, now);
                    }
                }
                continue;
            }
            let Some(quote) = snapshot.quotes.get(&b.symbol) else {
                continue;
            };
            if crate::engine::now_ms() - quote.time_ms > settings.max_quote_age_ms as i64 {
                continue;
            }
            let price = if b.side == Side::Buy {
                quote.bid
            } else {
                quote.ask
            };
            if !price.is_finite() || price <= 0.0 {
                continue;
            }
            // Ratchet the stop up through the channel's OWN targets. Once TP1
            // prints the stop goes just past the first entry; once TP2 prints it
            // goes to TP1, TP3 to TP2, and so on. The channel's levels are the
            // ladder, so what the trade has already proved is locked in, and a
            // runner that reverses gives back one rung instead of everything.
            // A pip trail was measured giving the whole move back; this does not.
            // "Collect all entries" once the basket's total is up enough.
            if let Some(bank) = cfg.exit.bank_total_pips {
                if !legs.is_empty()
                    && basket::total_units_pips(&legs, price, b.side, spec.pip_size()) >= bank
                {
                    let cancelled = self.cancel_basket_pending(&b).await.unwrap_or_else(|e| {
                        self.cancel_failed(&b, "banking the whole basket", &e);
                        0
                    });
                    match self.close_basket(&b).await {
                        Ok(n) => {
                            tracing::info!(target: "talyon_core::signals", "{}: basket +{bank} overall, collected {n} leg(s), cancelled {cancelled}", b.id);
                            self.tell(&b.id, &b.channel, words::banked(&b.symbol, bank, n));
                        }
                        Err(e) => {
                            tracing::warn!(target: "talyon_core::signals", "{}: collecting the basket: {e}", b.id)
                        }
                    }
                    continue;
                }
            }
            if !b.targets.is_empty() && !legs.is_empty() {
                let sign = b.side.sign();
                // The most targets this trade has reached, not only where
                // price is now: a pull back under TP1 before the lock went in
                // left the trade unlocked (22 Nov review). Kept per basket in
                // the ledger, for these targets, so a restart remembers too.
                let reached =
                    self.targets_hit(&b, basket::targets_reached(&b.targets, price, b.side));
                if reached > 0 && has_pending {
                    // TP1 has printed: the idea has paid. A deeper layer filling
                    // now would be adding on the pullback with the stop already
                    // locked above it, so the unfilled layers go.
                    let resting = self.resting(&b);
                    match self.cancel_basket_pending(&b).await {
                        Ok(n) if n > 0 => {
                            tracing::info!(target: "talyon_core::signals", "{}: TP{reached} reached, cancelled {n} unfilled layer(s)", b.id);
                            self.tell(
                                &b.id,
                                &b.channel,
                                words::cancelled(
                                    &b.symbol,
                                    b.side,
                                    n,
                                    &resting,
                                    Why::TargetReached(reached),
                                    true,
                                ),
                            );
                        }
                        Ok(_) => {}
                        Err(e) => {
                            tracing::warn!(target: "talyon_core::signals", "{}: cancelling layers at TP{reached}: {e}", b.id)
                        }
                    }
                }
                if reached > 0 {
                    // The ladder's first rung is the first entry, whether or not
                    // it is still open: kept on the basket, as the open legs
                    // lose it once that leg closes (22 Nov review, cause 9).
                    let first_entry = b
                        .first_entry
                        .or_else(|| legs.iter().min_by_key(|l| l.ticket).map(|l| l.entry))
                        .unwrap_or(0.0);
                    // What the entries do at TP1 (ExitPolicy::at_first_target),
                    // once per basket: by default the ones added after the
                    // first close and the first runs on the lock below.
                    let done_key = format!("tp1_closed:{}", b.id);
                    if at_first != super::AtFirstTarget::LockOnly
                        && self.ledger.kv_get(&done_key).ok().flatten().is_none()
                    {
                        let close = basket::first_target_closes(&legs, at_first);
                        let mut closed = 0;
                        let mut failed = false;
                        for t in &close {
                            match self
                                .checked_signal_command(
                                    format!("{}-tp1close-{t}", b.id),
                                    BrokerCommand::ClosePosition {
                                        ticket: *t,
                                        volume: None,
                                    },
                                )
                                .await
                            {
                                Ok(_) => closed += 1,
                                Err(e) => {
                                    tracing::warn!(target: "talyon_core::signals", "{}: closing {t} at TP1: {e}", b.id);
                                    failed = true;
                                    break;
                                }
                            }
                        }
                        if !failed {
                            let _ = self.ledger.kv_set(&done_key, "1");
                        }
                        if closed > 0 {
                            tracing::info!(target: "talyon_core::signals", "{}: TP1 reached, closed {closed} of {} leg(s) ({at_first:?})", b.id, legs.len());
                            self.tell(
                                &b.id,
                                &b.channel,
                                words::first_target_closed(&b.symbol, closed, closed < legs.len()),
                            );
                            if let Err(e) = self.refresh_snapshot().await {
                                tracing::warn!(target: "talyon_core::signals", "{}: reading the positions after the TP1 close: {e}", b.id);
                            }
                            legs = self.basket_legs(&b);
                        }
                    }
                    let planned = if super::take_profit::active(&cfg) {
                        self.take_profit_due(&b, &cfg, reached, &mut legs, spec)
                            .await
                    } else {
                        None
                    };
                    let ladder = basket::ladder_stop(
                        &b.targets,
                        reached,
                        first_entry,
                        b.side,
                        spec.pip_size(),
                        &cfg.exit,
                    );
                    // The plan's stop and the ladder's, whichever is further
                    // in the trade's favour.
                    let want = match (ladder, planned) {
                        (Some(l), Some(p)) => Some(if (p - l) * sign > 0.0 { p } else { l }),
                        (l, p) => l.or(p),
                    };
                    let rung = |want: f64| {
                        if planned.map(|p| spec.round_price(p)) == Some(want) {
                            Rung::Plan
                        } else if reached <= cfg.exit.ladder_behind.max(1) || !cfg.exit.ladder {
                            Rung::FirstEntry
                        } else {
                            Rung::Target(reached - cfg.exit.ladder_behind.max(1))
                        }
                    };
                    if legs.is_empty() {
                        continue;
                    }
                    if let Some(want) = want.map(|w| spec.round_price(w)) {
                        // Only ever improve, and never put the stop the wrong
                        // side of the market — the broker refuses that outright.
                        let improves = (want - b.stop) * sign > 0.0;
                        let valid = (price - want) * sign > 0.0;
                        if improves && valid {
                            match self.set_basket_stop(&b, want, false).await {
                                Ok(true) => {
                                    let rung = rung(want);
                                    // The trail below reads these legs: with
                                    // their old stops it would send its own
                                    // level even when it is behind this one.
                                    for leg in legs.iter_mut() {
                                        leg.stop = want;
                                    }
                                    tracing::info!(target: "talyon_core::signals",
                                        "{}: TP{reached} reached, stops locked to {want:.2} ({rung:?})", b.id);
                                    self.tell(
                                        &b.id,
                                        &b.channel,
                                        words::stops_locked(&b.symbol, reached, want, rung),
                                    );
                                }
                                Ok(false) => {}
                                Err(e) => {
                                    tracing::warn!(target: "talyon_core::signals", "{}: locking at TP{reached}: {e}", b.id)
                                }
                            }
                        }
                    }
                }
            }
            let mut intent = basket::manage(&legs, price, b.side, spec, &cfg);
            // A leg with its own trailing setting is trailed by that alone
            // (Engine::run_trade_trailing); the channel keeps its breakeven.
            let own: std::collections::HashSet<i64> = legs
                .iter()
                .map(|l| l.ticket)
                .filter(|t| self.has_own_trailing(*t))
                .collect();
            if !own.is_empty() {
                let held = basket::manage(
                    &legs,
                    price,
                    b.side,
                    spec,
                    &super::ChannelConfig {
                        trailing_allowed: false,
                        ..cfg.clone()
                    },
                );
                intent.stops.retain(|(t, _)| !own.contains(t));
                intent
                    .stops
                    .extend(held.stops.into_iter().filter(|(t, _)| own.contains(t)));
            }
            if intent.stops.is_empty() {
                continue;
            }
            let mut all_accepted = true;
            for (ticket, stop) in &intent.stops {
                // A modify carries the target as well as the stop, so it must
                // be the target the broker is holding. A leg that filled since
                // the last snapshot is not in it yet; sending tp 0.0 for it
                // would delete the take-profit, so leave its stop until it appears.
                let Some(tp) = snapshot.position(*ticket).map(|p| p.tp) else {
                    tracing::debug!(target: "talyon_core::signals", "{}: {ticket} not in the snapshot yet, leaving its stop until it is", b.id);
                    continue;
                };
                // Ratchet the take-profit ahead of price. As a winner runs up to
                // its ceiling, push the ceiling further out by one trail step so
                // a strong move is never capped; the trailing stop (already
                // moving below) banks it if price turns. The TP only ever moves
                // further away, never back toward price.
                let sign = b.side.sign();
                let step = cfg.trail_pips.max(cfg.trail_step_pips).max(1.0) * spec.pip_size();
                // Part of the trail: not where trailing is not allowed or the
                // leg has its own trailing setting.
                // And only once price is past the channel's last target: before
                // that the channel's own targets stand. Pushed out on every
                // approach, they were why targets "seemed way too high"
                // (owner, 22 Nov review).
                let past_last = b
                    .targets
                    .last()
                    .is_none_or(|last| (price - last) * sign >= 0.0);
                let ratchet = cfg.trailing_allowed && !own.contains(ticket) && past_last;
                let tp = if ratchet && tp > 0.0 && (tp - price) * sign <= step {
                    spec.round_price(tp + sign * step)
                } else {
                    tp
                };
                match self
                    .checked_signal_command(
                        format!(
                            "{}-trail-{}-{:x}-{:x}",
                            b.id,
                            ticket,
                            stop.to_bits(),
                            tp.to_bits()
                        ),
                        BrokerCommand::ModifyPosition {
                            ticket: *ticket,
                            sl: *stop,
                            tp,
                        },
                    )
                    .await
                {
                    Ok(_) => {}
                    Err(e) => {
                        all_accepted = false;
                        tracing::warn!(target: "talyon_core::signals", "{}: stop on {ticket} to {stop}: {e}", b.id);
                    }
                }
            }
            if all_accepted {
                if let Some(rec) = self.signals.lock().unwrap().basket_mut(&b.id) {
                    rec.risk_free = intent.risk_free;
                    if let Some((_, stop)) = intent.stops.first() {
                        rec.stop = *stop;
                    }
                }
            }
        }
        self.save_signals();
    }
}

pub(crate) fn partial_allocations(
    legs: &[(i64, f64)],
    fraction: f64,
    spec: &SymbolSpec,
) -> Result<Vec<(i64, f64)>, String> {
    crate::execution::validate_spec(spec)?;
    if !fraction.is_finite()
        || fraction <= 0.0
        || fraction > 1.0
        || legs.iter().any(|(_, v)| !v.is_finite() || *v <= 0.0)
    {
        return Err("invalid_partial_close".into());
    }
    let total: f64 = legs.iter().map(|(_, v)| v).sum();
    if !total.is_finite() {
        return Err("invalid_basket_volume".into());
    }
    let left = ((total * fraction / spec.volume_step) + 1e-9).floor() * spec.volume_step;
    Ok(super::take_profit::split(legs, left, spec))
}

fn pending_kind(plan: &Plan, entry: f64, market: f64) -> OrderKind {
    let market = if market > 0.0 {
        market
    } else {
        plan.legs.first().map(|l| l.entry).unwrap_or(entry)
    };
    match (plan.side, entry <= market) {
        (Side::Buy, true) => OrderKind::BuyLimit,
        (Side::Buy, false) => OrderKind::BuyStop,
        (Side::Sell, true) => OrderKind::SellStop,
        (Side::Sell, false) => OrderKind::SellLimit,
    }
}

#[cfg(test)]
pub(crate) fn been_there(
    sign: f64,
    target: Option<f64>,
    stop: f64,
    bars: &[crate::model::Bar],
    live: Option<f64>,
    entry: Option<f64>,
) -> bool {
    been_there_from(sign, target, stop, bars, live, entry, None)
}

pub(crate) fn been_there_from(
    sign: f64,
    target: Option<f64>,
    stop: f64,
    bars: &[crate::model::Bar],
    live: Option<f64>,
    entry: Option<f64>,
    posted_price: Option<f64>,
) -> bool {
    if bars.is_empty() && live.is_none() {
        return false;
    }
    // The target only says the move went without us when price was posted
    // nearer the entry than the target. A buy zone with TP1 just above it and
    // gold already past TP1 waits for a pull-back; a sell posted just under
    // its entry can dip and then fill and win. Then only the stop says it is
    // over.
    // If the fresh quote captured at placement (`posted_price`) was already at
    // or beyond TP1 (a sell limit posted with gold already below its TP1),
    // the limit is explicitly waiting for a pullback and must not be cancelled
    // on the very next pass before the first M1 bar closes (or after).
    let already_past_tp1_at_post =
        posted_price.is_some_and(|p| target.is_some_and(|t| (p - t) * sign >= 0.0));
    // Before the first minute bar, the price it was placed at (otherwise a
    // limit posted near its target is cancelled seconds after placing).
    let posted_bar = bars.first().map(|b| b.open).or(posted_price);
    let target = target.filter(|t| {
        !already_past_tp1_at_post
            && posted_bar.is_none_or(|p| {
                let halfway = entry.map_or(*t, |e| (e + t) / 2.0);
                (p - halfway) * sign < 0.0
            })
    });
    let mut best = f64::MIN;
    let mut worst = f64::MAX;
    for bar in bars {
        let (fore, against) = if sign > 0.0 {
            (bar.high, bar.low)
        } else {
            (-bar.low, -bar.high)
        };
        best = best.max(fore);
        worst = worst.min(against);
    }
    if let Some(p) = live {
        best = best.max(p * sign);
        worst = worst.min(p * sign);
    }
    target.is_some_and(|t| best >= t * sign) || (stop > 0.0 && worst <= stop * sign)
}

/// The short name a channel's orders are tagged with: the words that name
/// the channel, minus "2:0", "signals" decoration. It must stay at
/// least four alphanumerics so the tag can be read back off a deal's
/// comment without matching half the account ("TT signals" keeps its
/// "signals" rather than shrinking to "TT").
pub fn channel_tag(channel: &str) -> String {
    let name = channel.trim();
    let clean = |text: &str| -> String {
        let mut t: String = text
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-')
            .collect();
        t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        t
    };
    let alnum = |t: &str| t.chars().filter(|c| c.is_ascii_alphanumeric()).count();
    let words: Vec<&str> = name
        .split_whitespace()
        .filter(|w| {
            !matches!(
                w.to_lowercase().trim_end_matches(':'),
                "2:0" | "signals" | "signal" | "&"
            )
        })
        .collect();
    let stripped = clean(&words.join(" "));
    if alnum(&stripped) >= 4 {
        stripped
    } else {
        clean(name)
    }
}

fn order_comment(channel: &str, message_id: i64) -> String {
    const MAX: usize = 24;
    let tail = format!(" {message_id}");
    let tag: String = channel_tag(channel)
        .chars()
        .take(MAX.saturating_sub(tail.len()))
        .collect();
    format!("{}{}", tag.trim_end(), tail)
}

#[cfg(test)]
mod channel_tag_tests {
    use super::channel_tag;
    #[test]
    fn freshly_placed_limit_beyond_tp1_with_no_m1_bar_yet_is_not_cancelled_by_live_tick() {
        // SELL LIMIT 2221, SL 2227, TP1 2217 placed with gold at 2213.
        // 280 ms later no M1 bar has closed yet (`bars = []`), live is still 2213 (beyond TP1):
        // must NOT cancel!
        assert!(!super::been_there_from(
            -1.0,
            Some(2217.0),
            2227.0,
            &[],
            Some(2213.0),
            Some(2221.0),
            Some(2213.0)
        ));
        // BUY LIMIT 2199, SL 2193, TP1 2202 placed with gold at 2208:
        // must NOT cancel!
        assert!(!super::been_there_from(
            1.0,
            Some(2202.0),
            2193.0,
            &[],
            Some(2208.0),
            Some(2199.0),
            Some(2208.0)
        ));
        // Posted near entry (2220.5) then live drops through TP1 (2216.5): MUST cancel!
        assert!(super::been_there_from(
            -1.0,
            Some(2217.0),
            2227.0,
            &[],
            Some(2216.5),
            Some(2221.0),
            Some(2220.5)
        ));
        // Posted past halfway, then live dips through TP1 with no bar yet: it waits.
        assert!(!super::been_there_from(
            -1.0,
            Some(2348.0),
            2361.0,
            &[],
            Some(2347.7),
            Some(2353.0),
            Some(2349.0)
        ));
        // If live price actually breaches the STOP before any bar closes, still cancel!
        assert!(super::been_there_from(
            -1.0,
            Some(2217.0),
            2227.0,
            &[],
            Some(2228.0),
            Some(2221.0),
            Some(2213.0)
        ));
        assert!(super::been_there_from(
            1.0,
            Some(2202.0),
            2193.0,
            &[],
            Some(2192.0),
            Some(2199.0),
            Some(2208.0)
        ));
    }

    #[test]
    fn no_two_channels_share_a_tag_and_short_names_keep_their_decoration() {
        let names = [
            "TT signals",
            "ALPHA FORUM",
            "Alpha Desks & Rooms 2:0",
            "Brisk Trades 2:0",
            "Pro Signals 2:0",
            "A&Z East Sessions 2:0",
            "Zone Trader",
        ];
        let tags: Vec<String> = names
            .iter()
            .map(|n| channel_tag(n).to_lowercase())
            .collect();
        for (i, a) in tags.iter().enumerate() {
            assert!(
                a.chars().filter(|c| c.is_ascii_alphanumeric()).count() >= 4,
                "{a}"
            );
            for (j, b) in tags.iter().enumerate() {
                if i != j {
                    assert!(
                        !a.starts_with(b.as_str()) && !b.starts_with(a.as_str()),
                        "{a} vs {b}"
                    );
                }
            }
        }
        assert_eq!(channel_tag("TT signals"), "TT signals");
        assert_eq!(channel_tag("Alpha Desks & Rooms 2:0"), "Alpha Desks Rooms");
        assert_eq!(channel_tag("Pro Signals 2:0"), "Pro Signals 20");
    }

    /// The performance report reads the channel back off the broker's deal
    /// comment, so the tag must be a prefix of the comments we actually placed.
    /// The comments are in the shape the broker keeps them, "#..." and all.
    #[test]
    fn a_comment_we_placed_still_names_its_channel() {
        for (channel, comment) in [
            ("Alpha Desks & Rooms 2:0", "Alpha Desks Rooms 2733#4"),
            ("Zone Trader", "Zone Trader 263#3263leg"),
            ("A&Z East Sessions 2:0", "AZ East Sessions 2410#3697"),
        ] {
            let tag = channel_tag(channel).to_lowercase();
            assert!(
                comment.to_lowercase().starts_with(&tag),
                "{comment:?} does not begin with {tag:?}"
            );
            // And the comment we build today still starts with it.
            assert!(
                super::order_comment(channel, 2733)
                    .to_lowercase()
                    .starts_with(&tag)
            );
        }
    }
}

#[cfg(test)]
#[path = "engine_ops_spec_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "amendment_tests.rs"]
mod amendment_tests;

#[cfg(test)]
#[path = "take_profit_parity_tests.rs"]
mod take_profit_parity_tests;

/// A plan's own reading again, for a signal held back after it was planned:
/// approving re-plans from this, as for any waiting signal.
fn draft_of(plan: &Plan) -> super::parse::Draft {
    super::parse::Draft {
        symbol: plan.symbol.clone(),
        side: Some(plan.side),
        entries: plan
            .legs
            .iter()
            .filter(|l| l.entry > 0.0)
            .map(|l| l.entry)
            .collect(),
        market: plan.legs.iter().all(|l| l.entry <= 0.0),
        stop: Some(plan.stop),
        targets: plan.targets.clone(),
        size_multiple: 1.0,
        ..Default::default()
    }
}

/// The summary of a signal waiting because it would hedge, saying so.
fn with_opposite(summary: String, opposite: &[i64], side: crate::model::Side) -> String {
    if opposite.is_empty() {
        return summary;
    }
    let other = if side == crate::model::Side::Buy {
        "sell"
    } else {
        "buy"
    };
    let n = opposite.len();
    format!(
        "{}. Your open {other}{} on it will be closed first if you place it.",
        summary.trim_end().trim_end_matches('.'),
        if n == 1 {
            String::new()
        } else {
            format!("s ({n})")
        }
    )
}
