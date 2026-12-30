//! An order in more than one part: a second half, a link between two orders, a guard, partial closes, a reverse.
//!
//! The parts are written down before the first is sent. When the app stops half-way, or a part is refused, what is in
//! place and what is not is said in words, and nothing more is sent until the trader presses. A part is sent again only
//! under the name it had, or after the broker is known to have refused it, so nothing can go in twice.

use crate::{
    engine::{Engine, EngineError, Event, MutateRequest, now_ms},
    model::{AccountSnapshot, BrokerCommand, BrokerResult, OrderKind, Side},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, time::Duration};

const MOST_LEGS: usize = 6;
/// A linked order whose other half has gone is looked at twice, this far apart, before anything is said.
const GONE_MS: i64 = 3_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Order,
    /// Close one trade, then open the other way.
    Reverse,
    /// An order that should have been taken off when its other half filled, or by its guard.
    TakeOff,
    /// A partial close the price reached and that was not made.
    Partial,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Waiting,
    /// On its way, with no answer noted yet.
    Sent,
    In,
    /// Refused, and why.
    Out(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Leg {
    pub id: String,
    pub command: BrokerCommand,
    #[serde(default)]
    pub risk_cash: Option<f64>,
    #[serde(default)]
    state: State,
    /// The order or trade it became.
    #[serde(default)]
    ticket: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Guard {
    #[serde(default)]
    pub invalidate_at: Option<f64>,
    #[serde(default)]
    pub expire_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    #[serde(default)]
    pub kind: Kind,
    pub legs: Vec<Leg>,
    /// Filling one of the two takes the other off.
    #[serde(default)]
    pub link: bool,
    #[serde(default)]
    pub guard: Option<Guard>,
    #[serde(default)]
    pub partials: Option<crate::partials::Request>,
    /// What of these is done.
    #[serde(default)]
    linked: bool,
    #[serde(default)]
    guarded: Vec<i64>,
    #[serde(default)]
    split: Vec<i64>,
    /// For a partial close: the trade, which of its points, and its price.
    #[serde(default)]
    point: Option<(i64, usize, f64)>,
    /// Why this came about, when that is not plain from the parts.
    #[serde(default)]
    why: String,
    #[serde(default)]
    told: bool,
}

/// What the trader is shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unfinished {
    pub id: String,
    pub title: String,
    pub in_place: Vec<String>,
    pub missing: Vec<String>,
    /// The two buttons, and what each does. No `finish` while the broker's answer is still out, or nothing can be done.
    pub finish: Option<String>,
    pub finish_note: String,
    pub cancel: Option<String>,
    pub cancel_note: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Answer {
    /// Every part is in place.
    pub ok: bool,
    pub placed: usize,
    pub results: Vec<BrokerResult>,
    /// Why it stopped, in the engine's or broker's words.
    pub stopped: Option<String>,
    /// The broker has not answered for the part it stopped at.
    pub unknown: bool,
    /// What was asked for with the orders and is not in place.
    pub missing: Vec<String>,
}

fn side(s: Side) -> &'static str {
    if s == Side::Buy { "Buy" } else { "Sell" }
}
/// Why a part was refused, for a trader to read: never one of the engine's own codes.
fn plain(error: &str) -> String {
    let why = crate::signals::words::reason(error);
    match why.as_str() {
        "protective_stop_required_on_correct_side" => {
            "The price has passed its stop, or its stop is on the wrong side".into()
        }
        "target_on_wrong_side" => {
            "The price has passed its target, or its target is on the wrong side".into()
        }
        "stop_inside_broker_minimum" => {
            "Its stop is closer to the price than your broker allows".into()
        }
        "invalid_pending_price" | "invalid_stop_limit_price" => {
            "Its price is on the wrong side of the market now".into()
        }
        "invalid_quote" => "There is no live price for it".into(),
        code if code.contains('_') && !code.contains(' ') => {
            "It did not pass the checks made before an order is sent".into()
        }
        _ => {
            let mut c = why.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }
    }
}
fn number(v: f64) -> String {
    let s = format!("{v:.5}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn words(c: &BrokerCommand) -> String {
    let with = |sl: f64, tp: f64| {
        format!(
            "{}{}",
            if sl > 0.0 {
                format!(", stop {}", number(sl))
            } else {
                ", no stop".into()
            },
            if tp > 0.0 {
                format!(", target {}", number(tp))
            } else {
                String::new()
            }
        )
    };
    match c {
        BrokerCommand::Market {
            symbol,
            side: s,
            volume,
            sl,
            tp,
            ..
        } => format!(
            "{} {} lots of {symbol} at the market{}",
            side(*s),
            number(*volume),
            with(*sl, *tp)
        ),
        BrokerCommand::Pending {
            symbol,
            kind,
            volume,
            price,
            sl,
            tp,
            ..
        } => {
            let what = match kind {
                OrderKind::BuyLimit | OrderKind::SellLimit => "limit",
                OrderKind::BuyStop | OrderKind::SellStop => "stop",
                OrderKind::BuyStopLimit | OrderKind::SellStopLimit => "stop limit",
            };
            format!(
                "{} {what} order, {} lots of {symbol} at {}{}",
                side(kind.side()),
                number(*volume),
                number(*price),
                with(*sl, *tp)
            )
        }
        BrokerCommand::ClosePosition {
            ticket,
            volume: Some(v),
        } => format!("Closing {} lots of #{ticket}", number(*v)),
        BrokerCommand::ClosePosition { ticket, .. } => format!("Closing #{ticket}"),
        BrokerCommand::CancelOrder { ticket } => format!("Taking off order #{ticket}"),
        BrokerCommand::ModifyPosition { ticket, .. }
        | BrokerCommand::ModifyOrder { ticket, .. } => format!("Changing #{ticket}"),
    }
}

impl Leg {
    fn waits(&self) -> bool {
        matches!(self.command, BrokerCommand::Pending { .. })
    }
    /// Closing or taking off something that is no longer there is done.
    fn settled_by(&self, snap: &AccountSnapshot) -> bool {
        match &self.command {
            BrokerCommand::ClosePosition { ticket, .. } => snap.position(*ticket).is_none(),
            // One that filled instead is a trade nobody wanted: that is said, not passed over.
            BrokerCommand::CancelOrder { ticket } => {
                snap.order(*ticket).is_none() && snap.position(*ticket).is_none()
            }
            _ => false,
        }
    }
}

impl Plan {
    pub fn check(&self) -> Result<(), &'static str> {
        let plain = |id: &str| {
            !id.is_empty()
                && id.len() <= 80
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        };
        let ids: HashSet<&str> = self.legs.iter().map(|l| l.id.as_str()).collect();
        if !plain(&self.id)
            || self.legs.is_empty()
            || self.legs.len() > MOST_LEGS
            || ids.len() != self.legs.len()
            || !ids.iter().all(|id| plain(id))
        {
            return Err("order_plan_invalid");
        }
        if !self.legs.iter().all(|l| l.command.is_entry()) {
            return Err("order_plan_needs_new_orders");
        }
        if self.link && !(self.legs.len() == 2 && self.legs.iter().all(Leg::waits))
            || self.guard.is_some() && !self.legs.iter().all(Leg::waits)
        {
            return Err("order_plan_links_waiting_orders_only");
        }
        Ok(())
    }

    fn tickets(&self) -> impl Iterator<Item = i64> + '_ {
        self.legs
            .iter()
            .filter(|l| l.state == State::In && l.command.is_entry())
            .filter_map(|l| l.ticket)
    }

    /// The parts besides the orders themselves that are not in place.
    fn loose(&self) -> Vec<String> {
        let mut out = vec![];
        if self.link && !self.linked {
            out.push("Filling one does not take the other off".to_string());
        }
        if self.guard.is_some() && self.tickets().any(|t| !self.guarded.contains(&t)) {
            out.push("It will not be taken off by itself at the time or price you set".into());
        }
        if self.partials.is_some() && self.tickets().any(|t| !self.split.contains(&t)) {
            out.push("Its partial closes are not set".into());
        }
        out
    }

    fn done(&self) -> bool {
        self.legs.iter().all(|l| l.state == State::In) && self.loose().is_empty()
    }

    /// Nothing went in and nothing may have: the refusal has been said, and there is nothing to finish.
    fn nothing_in(&self) -> bool {
        self.kind == Kind::Order
            && !self
                .legs
                .iter()
                .any(|l| matches!(l.state, State::In | State::Sent))
    }

    pub fn shown(&self, snap: &AccountSnapshot) -> Unfinished {
        let (mut in_place, mut missing) = (vec![], vec![]);
        for l in &self.legs {
            let what = words(&l.command);
            match (&l.state, l.ticket) {
                (State::In, Some(t)) if l.command.is_entry() => {
                    in_place.push(match (snap.position(t), snap.order(t)) {
                        (Some(p), _) => format!(
                            "{} {} lots of {} is open (#{t}), {}",
                            side(p.side),
                            number(p.volume),
                            p.symbol,
                            if p.sl > 0.0 {
                                format!("stop {}", number(p.sl))
                            } else {
                                "with no stop".into()
                            }
                        ),
                        (_, Some(_)) => format!("{what}, is waiting (#{t})"),
                        _ => format!("{what}, went in as #{t} and is no longer open"),
                    })
                }
                (State::In, _) => in_place.push(format!("{what}: done")),
                (State::Waiting, _) => missing.push(format!("{what}: not sent")),
                (State::Sent, _) => missing.push(format!(
                    "{what}: your broker has not said yet whether it went in"
                )),
                (State::Out(why), _) => missing.push(format!("{what}: not done. {why}")),
            }
        }
        missing.extend(self.loose());
        if !self.why.is_empty() {
            missing.insert(0, self.why.clone());
        }
        if let (Kind::TakeOff, BrokerCommand::CancelOrder { ticket }) =
            (self.kind, &self.legs[0].command)
            && let Some(p) = snap.position(*ticket)
        {
            return Unfinished {
                id: self.id.clone(),
                title: "A waiting order filled before it was taken off".into(),
                in_place: vec![format!("{} {} lots of {} is open (#{ticket}), {}", side(p.side), number(p.volume), p.symbol, if p.sl > 0.0 { format!("stop {}", number(p.sl)) } else { "with no stop".into() })],
                missing: vec!["It was meant to come off when its other half filled, or at the time or price you set. Close it yourself if you do not want it.".into()],
                finish: None,
                finish_note: String::new(),
                cancel: Some("OK".into()),
                cancel_note: "Nothing is closed.".into(),
            };
        }
        let out = self.legs.iter().any(|l| l.state == State::Sent);
        let symbol = self
            .legs
            .iter()
            .find_map(|l| l.command.symbol())
            .unwrap_or_default();
        let waiting: Vec<String> = self
            .tickets()
            .filter(|t| snap.order(*t).is_some())
            .map(|t| format!("#{t}"))
            .collect();
        let unsent = self
            .legs
            .iter()
            .any(|l| l.state != State::In && l.command.is_entry());
        let (title, finish, finish_note, cancel, cancel_note) = match self.kind {
            Kind::Order => (
                format!("Your order on {symbol} is only partly in place"),
                if unsent { "Send the rest" } else { "Finish it" },
                if unsent { "The rest goes at today's price and is checked against your limits again." } else { "No new order is sent." },
                if waiting.is_empty() { "Leave it as it is" } else { "Cancel what is waiting" },
                if waiting.is_empty() { "Nothing more is sent. Open trades stay as they are.".into() } else { format!("Takes off {}. Open trades stay as they are.", waiting.join(" and ")) },
            ),
            Kind::Reverse => (
                format!("Your reverse on {symbol} stopped half-way"),
                "Finish the reverse",
                "It goes at today's price, with the stop and target shown, and is checked against your limits again.",
                "Leave it",
                "Nothing more is sent.".into(),
            ),
            Kind::TakeOff => ("A waiting order was not taken off".into(), "Take it off", "Only that order is cancelled.", "Keep it", "It stays waiting with your broker, linked to nothing.".into()),
            Kind::Partial => (
                "A partial close was not made".into(),
                "Close that part now",
                "It closes at the price now, not at the price you set.",
                "Leave it open",
                if matches!(self.legs[0].state, State::Out(_)) { "That part is left out, and any later parts still close at their own prices." } else { "The whole trade stays open. If the price comes back to your level, that part closes then." }.into(),
            ),
        };
        Unfinished {
            id: self.id.clone(),
            title,
            in_place,
            missing,
            finish: (!out).then(|| finish.to_string()),
            finish_note: if out {
                "This is checked with your broker by itself, within about 10 minutes.".into()
            } else {
                finish_note.to_string()
            },
            cancel: (!out).then(|| cancel.to_string()),
            cancel_note: if out { String::new() } else { cancel_note },
        }
    }
}

/// Takes a plan's name off the list of those being worked on, however the work ends.
struct Working<'a>(&'a Engine, String);
impl Drop for Working<'_> {
    fn drop(&mut self) {
        self.0.plans_working.lock().unwrap().remove(&self.1);
    }
}

impl Engine {
    fn plans_key(&self) -> Option<String> {
        self.snapshot()
            .filter(|s| s.login != 0)
            .map(|s| format!("order_plans:{}:{}", s.login, s.server))
    }
    fn plans(&self) -> Vec<Plan> {
        self.plans_key()
            .and_then(|k| self.ledger.kv_get(&k).ok().flatten())
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }
    fn save_plans(&self, change: impl FnOnce(&mut Vec<Plan>)) -> Result<(), EngineError> {
        let _one = self.plans_lock.lock().unwrap();
        let key = self
            .plans_key()
            .ok_or_else(|| EngineError::Invalid("no_account_snapshot".into()))?;
        let mut plans = self.plans();
        change(&mut plans);
        let raw = serde_json::to_string(&plans).map_err(|e| EngineError::Invalid(e.to_string()))?;
        self.ledger.kv_set(&key, &raw)?;
        Ok(())
    }
    fn put_plan(&self, plan: &Plan) -> Result<(), EngineError> {
        self.save_plans(|all| match all.iter_mut().find(|p| p.id == plan.id) {
            Some(p) => *p = plan.clone(),
            None => all.push(plan.clone()),
        })
    }
    fn drop_plan(&self, id: &str) -> Result<(), EngineError> {
        self.save_plans(|all| all.retain(|p| p.id != id))
    }
    fn work_on(&self, id: &str) -> Result<Working<'_>, EngineError> {
        if !self.plans_working.lock().unwrap().insert(id.to_string()) {
            return Err(EngineError::Invalid(
                "This is already being sent. Wait for it to finish.".into(),
            ));
        }
        Ok(Working(self, id.to_string()))
    }

    /// What became of the parts that had no answer, from this device's own records. Sends nothing.
    fn look_up(&self, plan: &mut Plan, snap: &AccountSnapshot) {
        for l in plan.legs.iter_mut().filter(|l| l.state != State::In) {
            if l.settled_by(snap) {
                l.state = State::In;
                continue;
            }
            if l.state != State::Sent {
                continue;
            }
            match self.ledger.mutation_outcome(&l.id).ok().flatten() {
                // Written down here and never handed on.
                None => l.state = State::Waiting,
                Some((status, Some(r), _)) if status == "succeeded" => l.take(&r),
                Some((status, r, error)) if status == "rejected" => {
                    l.state = State::Out(plain(
                        &r.map(|r| r.error)
                            .filter(|e| !e.is_empty())
                            .or(error)
                            .unwrap_or_default(),
                    ))
                }
                _ => {}
            }
        }
    }

    /// The orders that stopped half-way, for the trader to finish or cancel. Empty while they are being worked on.
    pub fn unfinished_plans(&self) -> Vec<Unfinished> {
        let Some(snap) = self.snapshot() else {
            return vec![];
        };
        let working = self.plans_working.lock().unwrap().clone();
        self.plans()
            .into_iter()
            .filter(|p| !working.contains(&p.id))
            .filter_map(|mut p| {
                self.look_up(&mut p, &snap);
                (!p.done() && !p.nothing_in()).then(|| p.shown(&snap))
            })
            .collect()
    }

    /// Clears away what has turned out whole, and says once that something is not.
    pub(crate) fn tell_plans(&self) {
        let plans = self.plans();
        let Some(snap) = self.snapshot().filter(|_| !plans.is_empty()) else {
            return;
        };
        let working = self.plans_working.lock().unwrap().clone();
        for mut p in plans.into_iter().filter(|p| !working.contains(&p.id)) {
            let before = p.clone();
            self.look_up(&mut p, &snap);
            if p.done() || p.nothing_in() {
                let _ = self.drop_plan(&p.id);
                continue;
            }
            if !p.told {
                p.told = true;
                self.emit(Event::Warning {
                    message: format!(
                        "{}. Open the app to see what is in place, and finish or cancel it.",
                        p.shown(&snap).title
                    ),
                });
            }
            if p != before {
                let _ = self.put_plan(&p);
            }
        }
    }

    /// Sends an order in several parts. Asked again with the same name, it answers for the parts already in.
    pub async fn place_plan(&self, plan: Plan) -> Result<Answer, EngineError> {
        plan.check()
            .map_err(|why| EngineError::Invalid(why.into()))?;
        let _working = self.work_on(&plan.id)?;
        let mut plan = match self.plans().into_iter().find(|p| p.id == plan.id) {
            Some(kept) => kept,
            None => {
                // What is done is this engine's to say.
                let mut fresh = Plan {
                    kind: Kind::Order,
                    linked: false,
                    guarded: vec![],
                    split: vec![],
                    point: None,
                    why: String::new(),
                    told: false,
                    ..plan
                };
                for l in &mut fresh.legs {
                    (l.state, l.ticket) = (State::Waiting, None);
                }
                self.put_plan(&fresh)?;
                fresh
            }
        };
        self.run_plan(&mut plan, false).await
    }

    /// The trader pressed "finish".
    pub async fn finish_plan(&self, id: &str) -> Result<Answer, EngineError> {
        let _working = self.work_on(id)?;
        let mut plan = self
            .plans()
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| EngineError::Invalid("This order is already settled.".into()))?;
        self.refresh_snapshot().await?;
        if let Some(snap) = self.snapshot() {
            self.look_up(&mut plan, &snap);
        }
        if plan.legs.iter().any(|l| l.state == State::Sent) {
            return Err(EngineError::Invalid(
                "Your broker has not answered for part of this yet. Nothing was sent.".into(),
            ));
        }
        if let Some((ticket, point, _)) = plan.point
            && self
                .trade_partials(ticket)
                .is_none_or(|p| p.points.get(point).is_none_or(|p| p.done))
        {
            self.drop_plan(id)?;
            return Err(EngineError::Invalid(
                "That part is already closed, or is no longer set. Nothing was sent.".into(),
            ));
        }
        self.run_plan(&mut plan, true).await
    }

    /// The trader pressed "cancel": waiting orders of this plan come off, and nothing more is sent. Open trades stay.
    pub async fn cancel_plan(&self, id: &str) -> Result<(), EngineError> {
        let _working = self.work_on(id)?;
        let mut plan = self
            .plans()
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| EngineError::Invalid("This order is already settled.".into()))?;
        self.refresh_snapshot().await?;
        let snap = self
            .snapshot()
            .ok_or_else(|| EngineError::Invalid("no_account_snapshot".into()))?;
        self.look_up(&mut plan, &snap);
        if plan.legs.iter().any(|l| l.state == State::Sent) {
            return Err(EngineError::Invalid(
                "Your broker has not answered for part of this yet, so it cannot be cancelled yet."
                    .into(),
            ));
        }
        if plan.kind == Kind::Order {
            let waiting: Vec<i64> = plan
                .tickets()
                .filter(|t| snap.order(*t).is_some())
                .collect();
            for ticket in waiting {
                let r = self
                    .mutate(MutateRequest {
                        client_mutation_id: format!("plan-off:{}:{ticket}:{}", plan.id, now_ms()),
                        command: BrokerCommand::CancelOrder { ticket },
                        risk_cash: None,
                    })
                    .await?;
                if !r.ok {
                    return Err(EngineError::Invalid(format!(
                        "#{ticket} could not be taken off: {}",
                        plain(&r.error)
                    )));
                }
            }
        }
        if let (Some((ticket, point, _)), State::Out(_)) = (plan.point, &plan.legs[0].state) {
            // One the broker refused would hold up the parts after it.
            self.mark_partial(ticket, point, false).await;
        }
        self.drop_plan(id)
    }

    async fn run_plan(&self, plan: &mut Plan, again: bool) -> Result<Answer, EngineError> {
        let mut answer = Answer::default();
        for i in 0..plan.legs.len() {
            if plan.legs[i].state == State::In {
                answer.placed += 1;
                continue;
            }
            if again && matches!(plan.legs[i].state, State::Out(_)) {
                // The refusal is what its old name answers with from now on.
                plan.legs[i].id = format!(
                    "{}.{}",
                    plan.legs[i].id.split('.').next().unwrap_or_default(),
                    now_ms()
                );
            }
            plan.legs[i].state = State::Sent;
            // If this cannot be written down it is not sent.
            self.put_plan(plan)?;
            let leg = plan.legs[i].clone();
            let request = MutateRequest {
                client_mutation_id: leg.id.clone(),
                command: leg.command.clone(),
                risk_cash: leg.risk_cash,
            };
            let by_hand = matches!(leg.command, BrokerCommand::Market { sl, .. } | BrokerCommand::Pending { sl, .. } if sl <= 0.0)
                || plan.kind == Kind::Reverse && leg.command.is_entry();
            let sent = if by_hand {
                self.one_click(request).await
            } else {
                self.mutate(request).await
            };
            match sent {
                Ok(r) if r.ok => {
                    plan.legs[i].take(&r);
                    answer.placed += 1;
                    answer.results.push(r);
                }
                Ok(r) => {
                    answer.stopped = Some(r.error.clone());
                    plan.legs[i].state = State::Out(plain(&r.error));
                    answer.results.push(r);
                }
                Err(EngineError::Transport(crate::transport::TransportError::Rejected {
                    retcode,
                    msg,
                })) => {
                    let why = plain(&format!("rejected {retcode}: {msg}"));
                    plan.legs[i].state = State::Out(why.clone());
                    answer.stopped = Some(why);
                }
                // It may have reached the broker.
                Err(
                    e @ (EngineError::Uncertain(_)
                    | EngineError::Transport(_)
                    | EngineError::Ledger(_)),
                ) => {
                    (answer.stopped, answer.unknown) = (Some(e.to_string()), true);
                }
                Err(e) => {
                    let why = if matches!(e, EngineError::RiskCap) {
                        self.risk_cap_detail()
                    } else {
                        plain(e.to_string().trim_start_matches("invalid:"))
                    };
                    plan.legs[i].state = State::Out(why.clone());
                    answer.stopped = Some(why);
                }
            }
            self.put_plan(plan)?;
            if answer.stopped.is_some() {
                break;
            }
            if plan.kind == Kind::Reverse && i == 0 {
                self.wait_until_closed(&leg.command).await;
            }
        }
        if let (Some((ticket, point, _)), State::In) = (plan.point, &plan.legs[0].state) {
            self.mark_partial(ticket, point, true).await;
        }
        self.tie_up(plan).await;
        answer.missing = plan.loose();
        answer.ok = plan.done();
        // The app is open and is answered here, so no message is sent as well.
        plan.told = true;
        if plan.done() || plan.nothing_in() {
            self.drop_plan(&plan.id)?
        } else {
            self.put_plan(plan)?
        }
        let _ = self.refresh_snapshot().await;
        Ok(answer)
    }

    /// The other way is refused as a hedge while the account still shows the trade just closed.
    async fn wait_until_closed(&self, c: &BrokerCommand) {
        let BrokerCommand::ClosePosition { ticket, .. } = c else {
            return;
        };
        for _ in 0..20 {
            let _ = self.refresh_snapshot().await;
            if self
                .snapshot()
                .is_some_and(|s| s.position(*ticket).is_none())
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    /// The link, the guards and the partial closes, which are this engine's own and send nothing.
    async fn tie_up(&self, plan: &mut Plan) {
        let tickets: Vec<i64> = plan.tickets().collect();
        if plan.link && !plan.linked && tickets.len() == 2 {
            let symbol = plan.legs[0]
                .command
                .symbol()
                .unwrap_or_default()
                .to_string();
            self.modular
                .oco_groups
                .lock()
                .unwrap()
                .push(talyon_orders::OcoGroup {
                    id: format!("oco-{}", plan.id),
                    symbol,
                    leg_a_ticket: tickets[0],
                    leg_b_ticket: tickets[1],
                    completed: false,
                });
            self.persist_modular_oco();
            plan.linked = true;
        }
        if let Some(g) = &plan.guard {
            for l in plan.legs.iter().filter(|l| l.state == State::In) {
                let (
                    Some(ticket),
                    BrokerCommand::Pending {
                        symbol,
                        kind,
                        price,
                        ..
                    },
                ) = (l.ticket, &l.command)
                else {
                    continue;
                };
                if plan.guarded.contains(&ticket) {
                    continue;
                }
                let buy = kind.side() == Side::Buy;
                // A price on the losing side of this one is the other order's target: it would take this one off at once.
                let invalidate_at = g.invalidate_at.filter(|v| *v > 0.0 && (*v > *price) == buy);
                let expire_at_ms = g.expire_at_ms.filter(|v| *v > 0);
                if invalidate_at.is_some() || expire_at_ms.is_some() {
                    let mut guards = self.modular.pending_guards.lock().unwrap();
                    guards.retain(|x| x.order_ticket != ticket);
                    guards.push(talyon_orders::PendingGuard {
                        order_ticket: ticket,
                        symbol: symbol.clone(),
                        side: if buy {
                            talyon_sizing::Side::Buy
                        } else {
                            talyon_sizing::Side::Sell
                        },
                        entry_price: *price,
                        invalidate_at,
                        expire_at_ms,
                        reason_label: String::new(),
                    });
                }
                self.persist_modular_guards();
                plan.guarded.push(ticket);
            }
        }
        if let Some(points) = plan.partials.clone() {
            for l in plan.legs.iter().filter(|l| l.state == State::In) {
                let Some(ticket) = l.ticket.filter(|t| !plan.split.contains(t)) else {
                    continue;
                };
                // A trade can take a moment to show after it fills.
                for _ in 0..8 {
                    let set = match l.waits()
                        && self.snapshot().is_none_or(|s| s.position(ticket).is_none())
                    {
                        true => self.set_order_partials(ticket, points.clone()).await,
                        false => self.set_trade_partials(ticket, points.clone()).await,
                    };
                    match set {
                        Ok(_) => {
                            plan.split.push(ticket);
                            break;
                        }
                        Err(EngineError::Invalid(why)) if why.starts_with("no_such") => {
                            tokio::time::sleep(Duration::from_millis(250)).await;
                            let _ = self.refresh_snapshot().await;
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    }

    // The parts of other work that did not come about ------------------------------

    /// A reverse, written down before its first half goes.
    pub(crate) fn note_reverse(
        &self,
        id: &str,
        close: MutateRequest,
        open: MutateRequest,
    ) -> Result<(), EngineError> {
        let leg = |r: MutateRequest, state: State| Leg {
            id: r.client_mutation_id,
            command: r.command,
            risk_cash: r.risk_cash,
            state,
            ticket: None,
        };
        self.plans_working.lock().unwrap().insert(id.to_string());
        let kept = self.put_plan(&Plan {
            id: id.into(),
            kind: Kind::Reverse,
            legs: vec![leg(close, State::Sent), leg(open, State::Waiting)],
            link: false,
            guard: None,
            partials: None,
            linked: false,
            guarded: vec![],
            split: vec![],
            point: None,
            why: String::new(),
            told: true,
        });
        if kept.is_err() {
            self.plans_working.lock().unwrap().remove(id);
        }
        kept
    }

    /// The close had no answer: it stays as it was written down, and what became of it is looked up.
    pub(crate) fn reverse_in_doubt(&self, id: &str) {
        self.plans_working.lock().unwrap().remove(id);
    }

    /// How far it came. `refused`: why the second half was not opened. The trader has just been told, so it is only kept.
    pub(crate) fn reverse_came_to(
        &self,
        id: &str,
        closed: bool,
        opened: bool,
        refused: Option<String>,
    ) {
        if !closed || opened {
            let _ = self.drop_plan(id);
        } else if let Some(mut p) = self.plans().into_iter().find(|p| p.id == id) {
            p.legs[0].state = State::In;
            p.legs[1].state = refused.map_or(State::Sent, State::Out);
            let _ = self.put_plan(&p);
        }
        self.plans_working.lock().unwrap().remove(id);
    }

    /// A waiting order that should have come off and did not.
    pub(crate) fn note_not_taken_off(&self, ticket: i64, why: String) {
        let id = format!("off-{ticket}");
        if self.plans().iter().any(|p| p.id == id) {
            return;
        }
        let leg = Leg {
            id: format!("{id}-{}", now_ms()),
            command: BrokerCommand::CancelOrder { ticket },
            risk_cash: None,
            state: State::Waiting,
            ticket: None,
        };
        let _ = self.put_plan(&Plan {
            id,
            kind: Kind::TakeOff,
            legs: vec![leg],
            link: false,
            guard: None,
            partials: None,
            linked: false,
            guarded: vec![],
            split: vec![],
            point: None,
            why,
            told: false,
        });
    }

    /// A partial close the price reached and that was not made. `name` is the one it is sent under when the price is
    /// there, so the two can never both close it. `refused`: what the broker said to it.
    pub(crate) fn note_partial_missed(
        &self,
        name: String,
        ticket: i64,
        point: usize,
        price: f64,
        lots: f64,
        refused: Option<String>,
    ) {
        let id = format!("partial-{ticket}-{point}");
        let why = if refused.is_some() {
            String::new()
        } else {
            format!(
                "The price reached {} while the app was not connected, so {} lots of #{ticket} were not closed there",
                number(price),
                number(lots)
            )
        };
        if self.plans().iter().any(|p| p.id == id) {
            return;
        }
        let leg = Leg {
            id: name,
            command: BrokerCommand::ClosePosition {
                ticket,
                volume: Some(lots),
            },
            risk_cash: None,
            state: refused.map_or(State::Waiting, State::Out),
            ticket: None,
        };
        let _ = self.put_plan(&Plan {
            id,
            kind: Kind::Partial,
            legs: vec![leg],
            link: false,
            guard: None,
            partials: None,
            linked: false,
            guarded: vec![],
            split: vec![],
            point: Some((ticket, point, price)),
            why,
            told: false,
        });
    }

    /// Nothing is left to do about a partial that was taken after all, or whose trade has closed.
    pub(crate) fn partial_settled(&self, ticket: i64, point: Option<usize>) {
        let gone = |p: &Plan| {
            p.point
                .is_some_and(|(t, i, _)| t == ticket && point.is_none_or(|x| x == i))
        };
        if self.plans().iter().any(gone) {
            let _ = self.save_plans(|all| all.retain(|p| !gone(p)));
        }
    }

    /// Two linked orders of which one is gone and one still waits: the link has nothing left to act on.
    pub(crate) fn watch_links(&self, snap: &AccountSnapshot) {
        let now = now_ms();
        let mut broken = vec![];
        {
            let mut groups = self.modular.oco_groups.lock().unwrap();
            let mut gone = self.links_gone.lock().unwrap();
            gone.retain(|id, _| groups.iter().any(|g| g.id == *id));
            groups.retain(|g| {
                let there = |t: i64| snap.order(t).is_some() || snap.position(t).is_some();
                let (a, b) = (g.leg_a_ticket, g.leg_b_ticket);
                let left = match (
                    snap.order(a).is_some() && !there(b),
                    snap.order(b).is_some() && !there(a),
                ) {
                    (true, _) => (a, b),
                    (_, true) => (b, a),
                    _ => {
                        gone.remove(&g.id);
                        return true;
                    }
                };
                if now - *gone.entry(g.id.clone()).or_insert(now) < GONE_MS {
                    return true;
                }
                broken.push(left);
                false
            });
        }
        if broken.is_empty() {
            return;
        }
        self.persist_modular_oco();
        for (left, other) in broken {
            self.note_not_taken_off(left, format!("#{other}, which it was linked to, is no longer there: it filled and closed, or was taken off. #{left} is still waiting and can still fill"));
        }
    }
}

impl Leg {
    fn take(&mut self, r: &BrokerResult) {
        self.state = State::In;
        self.ticket = if self.waits() {
            r.order
        } else {
            r.position.or(r.order)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        candles::BarStore,
        engine::ArmAck,
        ledger::Ledger,
        model::Bar,
        partials::{Point, Request},
        settings::Settings,
        transport::sim::SimTransport,
    };
    use std::sync::Arc;

    async fn engine(sim: &SimTransport, ledger: &Arc<Ledger>) -> Arc<Engine> {
        let mut s = Settings::default();
        s.transport = crate::settings::TransportConfig::Sim;
        ledger.activate_account(1, "Sim").unwrap();
        let e = Engine::new(
            "test",
            s,
            ledger.clone(),
            Arc::new(BarStore::open_memory().unwrap()),
            Arc::new(sim.clone()),
        );
        e.refresh_snapshot().await.unwrap();
        e.arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
        e
    }
    async fn start() -> (SimTransport, Arc<Ledger>, Arc<Engine>) {
        let sim = SimTransport::new(10_000.0);
        sim.push_tick("XAUUSD", 2_000.0, 2_000.2, now_ms());
        let ledger = Arc::new(Ledger::open_memory().unwrap());
        let e = engine(&sim, &ledger).await;
        (sim, ledger, e)
    }
    fn market(volume: f64, sl: f64) -> BrokerCommand {
        BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume,
            sl,
            tp: 2_050.0,
            comment: String::new(),
        }
    }
    fn waiting(kind: OrderKind, price: f64, sl: f64) -> BrokerCommand {
        BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind,
            volume: 0.1,
            price,
            sl,
            tp: 0.0,
            stop_limit: 0.0,
            expiry: 0,
            comment: String::new(),
        }
    }
    fn plan(commands: Vec<BrokerCommand>, more: serde_json::Value) -> Plan {
        let legs: Vec<_> = commands
            .into_iter()
            .enumerate()
            .map(|(i, c)| serde_json::json!({ "id": format!("leg-{i}"), "command": c }))
            .collect();
        let mut v = serde_json::json!({ "id": "plan-1", "legs": legs });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }
    fn none() -> serde_json::Value {
        serde_json::json!({})
    }
    fn book(sim: &SimTransport) -> (usize, usize) {
        let s = sim.snapshot_sync();
        (s.positions.len(), s.orders.len())
    }

    #[tokio::test]
    async fn an_order_in_two_parts_goes_whole_and_never_twice() {
        let (sim, _, e) = start().await;
        let p = plan(vec![market(0.05, 1_990.0), market(0.05, 1_990.0)], none());
        let a = e.place_plan(p.clone()).await.unwrap();
        assert!(a.ok && a.placed == 2 && a.missing.is_empty(), "{a:?}");
        assert_eq!(book(&sim), (2, 0));
        assert!(e.unfinished_plans().is_empty() && e.plans().is_empty());
        // The same orders asked for again are the ones already in.
        assert!(e.place_plan(p).await.unwrap().ok);
        assert_eq!(book(&sim), (2, 0));
    }

    #[tokio::test]
    async fn a_refusal_at_the_start_leaves_nothing_behind() {
        let (sim, _, e) = start().await;
        // A stop on the wrong side.
        let a = e
            .place_plan(plan(
                vec![market(0.05, 2_010.0), market(0.05, 1_990.0)],
                none(),
            ))
            .await
            .unwrap();
        assert!(!a.ok && a.placed == 0 && a.stopped.is_some());
        assert_eq!(book(&sim), (0, 0));
        assert!(e.unfinished_plans().is_empty() && e.plans().is_empty());
    }

    #[tokio::test]
    async fn a_missing_second_half_is_said_after_a_restart_and_waits_for_the_trader() {
        for finish in [true, false] {
            let (sim, ledger, e) = start().await;
            let a = e
                .place_plan(plan(
                    vec![market(0.05, 1_990.0), market(0.05, 2_010.0)],
                    none(),
                ))
                .await
                .unwrap();
            assert!(!a.ok && a.placed == 1);
            drop(e);
            let e = engine(&sim, &ledger).await;
            let u = e.unfinished_plans().remove(0);
            assert_eq!(u.title, "Your order on XAUUSD is only partly in place");
            assert!(
                u.in_place[0].starts_with("Buy 0.05 lots of XAUUSD is open")
                    && u.in_place[0].contains("stop 1990"),
                "{u:?}"
            );
            assert!(
                u.missing[0].starts_with(
                    "Buy 0.05 lots of XAUUSD at the market, stop 2010, target 2050: not done."
                ),
                "{u:?}"
            );
            // Time and new prices send nothing.
            for _ in 0..3 {
                e.tell_plans();
                e.refresh_snapshot().await.unwrap();
            }
            assert_eq!(book(&sim), (1, 0));
            if finish {
                // It would still be refused, and is still kept.
                assert!(!e.finish_plan("plan-1").await.unwrap().ok);
                // The price has moved, and its stop is on the right side now.
                sim.push_tick("XAUUSD", 2_020.0, 2_020.2, now_ms());
                e.refresh_snapshot().await.unwrap();
                assert!(e.finish_plan("plan-1").await.unwrap().ok);
                assert_eq!(book(&sim), (2, 0));
            } else {
                assert_eq!(u.cancel.as_deref(), Some("Leave it as it is"));
                e.cancel_plan("plan-1").await.unwrap();
                assert_eq!(book(&sim), (1, 0), "an open trade stays");
            }
            assert!(e.unfinished_plans().is_empty());
            assert!(e.finish_plan("plan-1").await.is_err(), "it is settled");
        }
    }

    #[tokio::test]
    async fn stopped_between_the_halves_it_knows_what_went_in() {
        let (sim, ledger, e) = start().await;
        // The first went in and the app died before noting it; the second was never begun.
        let r = e
            .mutate(MutateRequest {
                client_mutation_id: "leg-0".into(),
                command: market(0.05, 1_990.0),
                risk_cash: None,
            })
            .await
            .unwrap();
        assert!(r.ok);
        let mut p = plan(vec![market(0.05, 1_990.0), market(0.05, 1_990.0)], none());
        p.legs[0].state = State::Sent;
        e.put_plan(&p).unwrap();
        drop(e);
        let e = engine(&sim, &ledger).await;
        let u = e.unfinished_plans().remove(0);
        assert_eq!((u.in_place.len(), u.missing.len()), (1, 1));
        assert!(
            u.missing[0].ends_with(": not sent") && u.finish.as_deref() == Some("Send the rest")
        );
        assert!(e.finish_plan("plan-1").await.unwrap().ok);
        assert_eq!(book(&sim), (2, 0));
    }

    #[tokio::test]
    async fn a_missing_link_or_guard_is_put_right_without_a_new_order() {
        let (sim, ledger, e) = start().await;
        let pair = || {
            vec![
                waiting(OrderKind::BuyStop, 2_020.0, 2_010.0),
                waiting(OrderKind::SellStop, 1_980.0, 1_990.0),
            ]
        };
        let a = e.place_plan(plan(pair(), serde_json::json!({ "link": true, "guard": { "expire_at_ms": now_ms() + 3_600_000 } }))).await.unwrap();
        assert!(a.ok, "{a:?}");
        assert_eq!(
            (
                e.modular.oco_groups.lock().unwrap().len(),
                e.modular.pending_guards.lock().unwrap().len()
            ),
            (1, 2)
        );
        // The same with the app stopped before the link was made.
        let mut p = plan(pair(), serde_json::json!({ "link": true }));
        let tickets: Vec<i64> = sim
            .snapshot_sync()
            .orders
            .iter()
            .map(|o| o.ticket)
            .collect();
        for (l, t) in p.legs.iter_mut().zip(&tickets) {
            (l.state, l.ticket) = (State::In, Some(*t));
        }
        e.modular.oco_groups.lock().unwrap().clear();
        e.persist_modular_oco();
        e.put_plan(&p).unwrap();
        drop(e);
        let e = engine(&sim, &ledger).await;
        let u = e.unfinished_plans().remove(0);
        assert_eq!(
            (u.missing.as_slice(), u.finish.as_deref()),
            (
                ["Filling one does not take the other off".to_string()].as_slice(),
                Some("Finish it")
            )
        );
        assert!(e.finish_plan("plan-1").await.unwrap().ok);
        assert_eq!(
            (book(&sim), e.modular.oco_groups.lock().unwrap().len()),
            ((0, 2), 1)
        );
        // Cancelling instead takes the waiting orders off.
        e.modular.oco_groups.lock().unwrap().clear();
        e.put_plan(&p).unwrap();
        assert_eq!(
            e.unfinished_plans()[0].cancel.as_deref(),
            Some("Cancel what is waiting")
        );
        e.cancel_plan("plan-1").await.unwrap();
        assert_eq!(book(&sim), (0, 0));
    }

    #[tokio::test]
    async fn a_linked_order_left_alone_is_said_and_not_taken_off_by_itself() {
        let (sim, ledger, e) = start().await;
        assert!(
            e.place_plan(plan(
                vec![
                    waiting(OrderKind::BuyStop, 2_020.0, 2_010.0),
                    waiting(OrderKind::SellStop, 1_980.0, 1_990.0)
                ],
                serde_json::json!({ "link": true })
            ))
            .await
            .unwrap()
            .ok
        );
        drop(e);
        // While the app was off the buy filled and its stop was hit.
        sim.push_tick("XAUUSD", 2_020.0, 2_020.2, now_ms());
        sim.push_tick("XAUUSD", 2_009.0, 2_009.2, now_ms());
        assert_eq!(book(&sim), (0, 1));
        let e = engine(&sim, &ledger).await;
        assert!(e.unfinished_plans().is_empty(), "looked at twice first");
        for since in e.links_gone.lock().unwrap().values_mut() {
            *since -= GONE_MS;
        }
        e.refresh_snapshot().await.unwrap();
        let u = e.unfinished_plans().remove(0);
        assert!(
            u.missing[0].contains("is still waiting and can still fill")
                && u.finish.as_deref() == Some("Take it off"),
            "{u:?}"
        );
        assert_eq!(book(&sim), (0, 1));
        assert!(e.finish_plan(&u.id).await.unwrap().ok);
        assert_eq!(book(&sim), (0, 0));
    }

    #[tokio::test]
    async fn partial_closes_are_set_with_the_order_and_one_missed_while_away_is_asked_about() {
        for finish in [true, false] {
            let (sim, _, e) = start().await;
            let points = Request {
                points: vec![Point {
                    price: 2_010.0,
                    close_pct: 50.0,
                    done: false,
                }],
                breakeven_after_first: true,
            };
            let a = e
                .place_plan(plan(
                    vec![market(0.1, 1_990.0)],
                    serde_json::json!({ "partials": points }),
                ))
                .await
                .unwrap();
            assert!(a.ok, "{a:?}");
            let ticket = sim.snapshot_sync().positions[0].ticket;
            assert_eq!(e.trade_partials(ticket).unwrap().points.len(), 1);
            // The price went through it and came back while nothing was connected.
            let now = now_ms() / 1000;
            sim.set_history(
                "XAUUSD",
                vec![Bar {
                    time: now,
                    open: 2_005.0,
                    high: 2_012.0,
                    low: 2_000.0,
                    close: 2_001.0,
                    volume: 1.0,
                }],
            );
            assert!(e.missed_partials(now_ms() - 600_000).await);
            let u = e.unfinished_plans().remove(0);
            assert!(
                u.missing[0].starts_with(
                    "The price reached 2010 while the app was not connected, so 0.05 lots"
                ),
                "{u:?}"
            );
            assert_eq!(sim.snapshot_sync().positions[0].volume, 0.1);
            if finish {
                sim.push_tick("XAUUSD", 2_004.0, 2_004.2, now_ms());
                e.refresh_snapshot().await.unwrap();
                assert!(e.finish_plan(&u.id).await.unwrap().ok);
                let p = sim.snapshot_sync().positions.remove(0);
                assert!(
                    (p.volume - 0.05).abs() < 1e-9 && (p.sl - p.price_open).abs() < 0.02,
                    "{p:?}"
                );
                assert!(e.trade_partials(ticket).unwrap().points[0].done);
            } else {
                e.cancel_plan(&u.id).await.unwrap();
                assert!(
                    !e.trade_partials(ticket).unwrap().points[0].done,
                    "it still stands for when the price comes back"
                );
            }
            assert!(e.unfinished_plans().is_empty());
        }
    }

    #[test]
    fn a_refusal_is_never_a_code() {
        for code in [
            "invalid:protective_stop_required_on_correct_side",
            "target_on_wrong_side",
            "some_new_code",
            "risk_cap_exceeded",
            "rejected 10019: No money",
            "timeout",
            "",
        ] {
            let why = plain(code);
            assert!(
                !why.contains('_') && why.starts_with(char::is_uppercase),
                "{code}: {why}"
            );
        }
    }

    #[test]
    fn only_new_orders_with_plain_names_go_in_a_plan() {
        assert!(plan(vec![market(0.1, 0.0)], none()).check().is_ok());
        assert!(plan(vec![], none()).check().is_err());
        assert!(
            plan(vec![BrokerCommand::CancelOrder { ticket: 1 }], none())
                .check()
                .is_err()
        );
        assert!(
            plan(
                vec![market(0.1, 0.0), market(0.1, 0.0)],
                serde_json::json!({ "link": true })
            )
            .check()
            .is_err()
        );
        for bad in ["", "a/b", "st:x", "a.b"] {
            let mut p = plan(vec![market(0.1, 0.0)], none());
            p.legs[0].id = bad.into();
            assert!(p.check().is_err(), "{bad}");
        }
    }
}
