//! Layering, two ways:
//! - "Add on pullbacks (against the move)" (`Pips`, `Levels`): for each new
//!   root position, place `count` pending orders that add to it on a pullback,
//!   a limit every `spacing_pips`, or one at each detected support/resistance
//!   level at least `min_gap_pips` from price and from each other.
//! - "Add with the trade" (`WithTrade`): add only while the trade is working,
//!   a market order each time price is `step_r` R beyond the previous fill.
//!   Every add is profit-locked (owner, 22 Nov: "we can add layers into
//!   winners as long as we can't then lose overall profit"): it is placed
//!   only when every leg's stop can go where the whole basket still closes
//!   at break-even or better (`lock_r`, 0 when unset), even at 0.01 lot.
//!   With `at: Zone` a strategy's add waits instead for price to pull back
//!   into the next order block on the trade's side, beyond the previous
//!   fill, and react from it on a closed candle.
//!
//! Layers are tagged `layer:<root ticket>:<n>` so they are never themselves
//! treated as roots.

use super::RuleContext;
use crate::model::{Bar, BrokerCommand, OrderKind, Side, SymbolSpec};
use crate::settings::{LayerMode, LotRule, SlMode};
use serde::{Deserialize, Serialize};

/// Where "add with the trade" adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddAt {
    /// Every `step_r` R beyond the previous fill (the rule as it always was).
    #[default]
    Step,
    /// At the next order block on the trade's side beyond the previous fill,
    /// once a closed candle has come back into it and reacted
    /// (`flow::block_reaction`). Always profit-locked.
    Zone,
}
impl AddAt {
    pub fn is_step(&self) -> bool {
        *self == AddAt::Step
    }
}

/// The order blocks a zone add reads: the order-block entry's defaults.
pub fn zone_pivot() -> usize {
    super::flow::d_pivot()
}
pub fn zone_max_age() -> u32 {
    super::flow::d_max_age()
}
/// Closed candles of the strategy's timeframe a zone add needs.
pub fn zone_bars_needed() -> usize {
    super::flow::block_bars_needed(zone_pivot(), zone_max_age())
}

/// "Add with the trade" for a strategy (`StrategyExits::pyramid`): the same
/// rule as the house `LayerMode::WithTrade`, with its own lot rule.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WithTrade {
    /// Add each time price is this many R beyond the previous fill. With
    /// `at: Zone` it is only the lock's ratchet step (`hold_lock`).
    pub step_r: f64,
    pub max_adds: u32,
    /// Only once the root's stop is at its entry or better.
    pub require_protected: bool,
    pub lot_rule: LotRule,
    /// Profit-locked adds, always: None reads as 0 (`lock`). An add is
    /// placed only when every leg's stop, the add's included,
    /// can go to one common level at which the whole basket still makes at
    /// least this many R (0 = never below breakeven overall), counted a
    /// spread worse than the stop; the stop then ratchets a step for every
    /// step price travels (`hold_lock`). It replaces `require_protected`:
    /// the add itself puts the basket in profit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_r: Option<f64>,
    /// Where to add: every `step_r` R (the default, and every older
    /// setting) or at the next zone after a reaction.
    #[serde(default, skip_serializing_if = "AddAt::is_step")]
    pub at: AddAt,
}
impl Default for WithTrade {
    fn default() -> Self {
        Self {
            step_r: 1.0,
            max_adds: 2,
            require_protected: true,
            lot_rule: LotRule::Same,
            lock_r: None,
            at: AddAt::Step,
        }
    }
}
impl WithTrade {
    /// "Add at the next zone", always profit-locked: `lock_r` 0 (break-even
    /// overall) unless it says more.
    pub fn zone() -> Self {
        Self {
            at: AddAt::Zone,
            lock_r: Some(0.0),
            ..Self::default()
        }
    }
    /// The lock the adds keep: `lock_r`, and never none (break-even overall
    /// at the least). An add that could turn a winner into a loss is never
    /// placed (owner, 22 Nov). Always `Some`; an Option for its callers.
    pub fn lock(&self) -> Option<f64> {
        Some(self.lock_r.unwrap_or(0.0))
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.step_r.is_finite()
            || self.step_r <= 0.0
            || self.step_r > 20.0
            || self.max_adds == 0
            || self.max_adds > 10
        {
            return Err("pyramid: step_r more than 0 and at most 20, max_adds 1 to 10".into());
        }
        if let LotRule::Scale(f) = self.lot_rule {
            if !f.is_finite() || f <= 0.0 || f > 10.0 {
                return Err("pyramid: lot_rule factor more than 0 and at most 10".into());
            }
        }
        if let Some(l) = self.lock_r {
            if !l.is_finite() || !(0.0..=10.0).contains(&l) {
                return Err("pyramid: lock_r 0 to 10".into());
            }
        }
        if self.at == AddAt::Zone && self.lock_r.is_none() {
            return Err("pyramid: adds at the next zone always move every stop to break-even or better (lock_r 0 to 10)".into());
        }
        Ok(())
    }

    /// The add to place now for `b`, or why not. Without `lock_r` it is
    /// exactly `add_with_trade`. With it: the step and `max_adds` as always,
    /// then the common stop where the basket, the add included, makes at
    /// least `lock_r` R (and no less than it has locked already) closed a
    /// spread worse than that stop. Refused when that stop is at or through
    /// the price or inside the broker's stops or freeze level. `current_stop`
    /// is the basket's common stop now (its loosest leg; 0 = none): the add
    /// never loosens it.
    pub fn plan_add(
        &self,
        spec: &SymbolSpec,
        b: &Basket,
        current_stop: f64,
        bid: f64,
        ask: f64,
    ) -> Result<Add, String> {
        self.plan_add_on(spec, b, current_stop, bid, ask, None)
    }

    /// `plan_add` with the strategy's closed candles, which an add at the
    /// next zone needs (`bars` None or empty: no zone add). For a zone add
    /// the step is replaced by: the basket in profit, and the last closed
    /// candle reacting from an order block on the trade's side beyond the
    /// previous fill (`flow::block_reaction`); the lock and every refusal
    /// are the same.
    pub fn plan_add_on(
        &self,
        spec: &SymbolSpec,
        b: &Basket,
        current_stop: f64,
        bid: f64,
        ask: f64,
        bars: Option<&[Bar]>,
    ) -> Result<Add, String> {
        let Some(lock_r) = self.lock() else {
            return add_with_trade(
                self.step_r,
                self.max_adds,
                self.require_protected,
                self.lot_rule,
                spec,
                b.side,
                b.risk,
                b.legs,
                current_stop,
                bid,
                ask,
            )
            .ok_or_else(|| "not due".to_string());
        };
        let first = b.legs.first().ok_or("no fill yet")?;
        if !(b.risk > 0.0) || !(b.risk_cash > 0.0) {
            return Err("no initial risk to measure R by".into());
        }
        if !(bid > 0.0 && ask >= bid) {
            return Err("no price".into());
        }
        if b.adds() >= self.max_adds as usize {
            return Err("max adds reached".into());
        }
        let sign = b.side.sign();
        let (exit, fill) = if b.side == Side::Buy {
            (bid, ask)
        } else {
            (ask, bid)
        };
        if self.at == AddAt::Zone {
            let v: f64 = b.legs.iter().map(|l| l.volume).sum();
            let average = if v > 0.0 {
                b.legs.iter().map(|l| l.entry * l.volume).sum::<f64>() / v
            } else {
                0.0
            };
            if (exit - average) * sign <= 0.0 {
                return Err("not in profit".into());
            }
            let bars = bars.filter(|b| !b.is_empty()).ok_or("no closed candles")?;
            if super::flow::block_reaction(
                bars,
                b.side,
                b.last_fill(),
                zone_pivot(),
                zone_max_age(),
            )
            .is_none()
            {
                return Err("not due".into());
            }
        } else if (exit - b.last_fill()) * sign < self.step_r * b.risk {
            return Err("not due".into());
        }
        let n = b.adds() as i32 + 1;
        let raw = match self.lot_rule {
            LotRule::Same => first.volume,
            LotRule::Scale(f) => first.volume * f.powi(n),
        };
        // A scaled-down add below the broker's minimum (half of 0.01) is
        // the minimum instead: the stop below is worked out for the volume
        // really added, so the basket still keeps its lock.
        let volume = spec.round_volume(raw.max(spec.volume_min));
        if !(volume > 0.0) || volume + 1e-9 < spec.volume_min {
            return Err("add smaller than the broker's minimum".into());
        }
        let mut legs = b.legs.to_vec();
        // What the basket has locked already: an add never lowers it.
        let held = if current_stop > 0.0 {
            basket_net(b.side, &legs, current_stop)
        } else {
            f64::NEG_INFINITY
        };
        legs.push(Leg {
            entry: fill,
            volume,
        });
        let stop = lock_stop(
            spec,
            b.side,
            &legs,
            (lock_r * b.risk_cash).max(held),
            ask - bid,
        );
        let stop = if current_stop > 0.0 && (current_stop - stop) * sign > 0.0 {
            current_stop
        } else {
            stop
        };
        if (exit - stop) * sign <= 0.0 {
            return Err(format!(
                "the stop that locks {lock_r}R ({stop:.2}) is at or through the price ({exit:.2})"
            ));
        }
        if (exit - stop) * sign < stop_room(spec) - 1e-9 {
            return Err(format!(
                "the stop that locks {lock_r}R ({stop:.2}) is inside the broker's stop distance from {exit:.2}"
            ));
        }
        // Closer than the spread, the add would be stopped by the next tick.
        if (exit - stop) * sign < ask - bid - 1e-9 {
            return Err(format!(
                "the stop that locks {lock_r}R ({stop:.2}) is within the spread of the price ({exit:.2})"
            ));
        }
        Ok(Add { volume, stop, fill })
    }
    pub fn add(
        &self,
        spec: &SymbolSpec,
        side: Side,
        root_risk: f64,
        legs: &[Leg],
        current_stop: f64,
        bid: f64,
        ask: f64,
    ) -> Option<Add> {
        add_with_trade(
            self.step_r,
            self.max_adds,
            self.require_protected,
            self.lot_rule,
            spec,
            side,
            root_risk,
            legs,
            current_stop,
            bid,
            ask,
        )
    }
}

/// One filled leg of a basket: the root first, then its adds in order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leg {
    pub entry: f64,
    pub volume: f64,
}

/// The add to place now, where it fills, and the stop every leg (the add
/// included) must carry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Add {
    pub volume: f64,
    pub stop: f64,
    pub fill: f64,
}

/// What the basket loses, in price x lots, if every leg is stopped at `stop`.
pub fn basket_loss(side: Side, legs: &[Leg], stop: f64) -> f64 {
    legs.iter()
        .map(|l| (l.entry - stop) * side.sign() * l.volume)
        .sum()
}

/// "Add with the trade": the add the rule allows now, or `None`.
///
/// `legs` are the root and its adds so far; `root_risk` is the root's
/// initial risk in price (entry to its original stop); `current_stop` is the
/// root's stop now (0 = none). An add needs: fewer than `max_adds` so far;
/// price (bid for a long, ask for a short) at least `step_r` R beyond the
/// last fill; with `require_protected`, the root's stop at its entry or
/// better. The add fills at the ask (long) / bid (short) and is sized by
/// `lot_rule`. Every leg's stop is the tighter of the current stop and the
/// level at which the whole basket loses exactly the root's original risk,
/// so the worst case never exceeds it; when the broker's stop distance will
/// not allow that stop, there is no add.
#[allow(clippy::too_many_arguments)]
pub fn add_with_trade(
    step_r: f64,
    max_adds: u32,
    require_protected: bool,
    lot_rule: LotRule,
    spec: &SymbolSpec,
    side: Side,
    root_risk: f64,
    legs: &[Leg],
    current_stop: f64,
    bid: f64,
    ask: f64,
) -> Option<Add> {
    let root = legs.first()?;
    if !(root_risk > 0.0)
        || !(step_r > 0.0)
        || legs.len() > max_adds as usize
        || !(bid > 0.0 && ask >= bid)
    {
        return None;
    }
    let sign = side.sign();
    let (exit, fill) = if side == Side::Buy {
        (bid, ask)
    } else {
        (ask, bid)
    };
    let last = legs.last()?.entry;
    if (exit - last) * sign < step_r * root_risk || (exit - root.entry) * sign <= 0.0 {
        return None;
    }
    if require_protected && !(current_stop > 0.0 && (current_stop - root.entry) * sign >= 0.0) {
        return None;
    }
    let n = legs.len() as i32; // this add's number, 1-based
    let raw = match lot_rule {
        LotRule::Same => root.volume,
        LotRule::Scale(f) => root.volume * f.powi(n),
    };
    let volume = spec.round_volume(raw);
    if !(volume > 0.0) || volume + 1e-9 < spec.volume_min {
        return None;
    }
    let total: f64 = legs.iter().map(|l| l.volume).sum::<f64>() + volume;
    let weighted: f64 = legs.iter().map(|l| l.entry * l.volume).sum::<f64>() + fill * volume;
    // Where the basket, the add included, loses exactly the root's original risk.
    let limit = (weighted - sign * root.volume * root_risk) / total;
    let tick = if spec.tick_size > 0.0 {
        spec.tick_size
    } else {
        spec.point.max(1e-9)
    };
    // Round towards the trade, so rounding never adds risk.
    let limit = if side == Side::Buy {
        (limit / tick - 1e-9).ceil() * tick
    } else {
        (limit / tick + 1e-9).floor() * tick
    };
    let limit = spec.round_price(limit);
    let stop = if current_stop > 0.0 && (current_stop - limit) * sign > 0.0 {
        current_stop
    } else {
        limit
    };
    if (exit - stop) * sign < spec.min_stop_distance().max(tick) {
        return None;
    }
    Some(Add { volume, stop, fill })
}

/// A basket as the profit-locked add sees it: its filled legs in the order
/// they filled, the first `roots` of them the trade itself (one for a
/// position, every filled layer for a signal) and the rest its adds.
#[derive(Debug, Clone, Copy)]
pub struct Basket<'a> {
    pub side: Side,
    pub legs: &'a [Leg],
    pub roots: usize,
    /// One R in price: the trade's entry to the stop it was placed with.
    pub risk: f64,
    /// One R in price x lots: what the trade stood to lose at that stop.
    pub risk_cash: f64,
}

impl Basket<'_> {
    fn adds(&self) -> usize {
        self.legs.len().saturating_sub(self.roots)
    }
    /// Where the next step is measured from: the last add, or the trade's
    /// own average entry before the first.
    fn last_fill(&self) -> f64 {
        if self.adds() > 0 {
            return self.legs.last().map_or(0.0, |l| l.entry);
        }
        let roots = &self.legs[..self.roots.min(self.legs.len())];
        let v: f64 = roots.iter().map(|l| l.volume).sum();
        if v > 0.0 {
            roots.iter().map(|l| l.entry * l.volume).sum::<f64>() / v
        } else {
            0.0
        }
    }
}

/// What the basket makes, in price x lots, if every leg closes at `exit`.
pub fn basket_net(side: Side, legs: &[Leg], exit: f64) -> f64 {
    -basket_loss(side, legs, exit)
}

/// The closest a stop may sit to the price: the broker's stops level or its
/// freeze level, whichever is wider, and never less than a tick.
pub fn stop_room(spec: &SymbolSpec) -> f64 {
    let tick = if spec.tick_size > 0.0 {
        spec.tick_size
    } else {
        spec.point.max(1e-9)
    };
    (spec.stops_level_points.max(spec.freeze_level_points).max(0) as f64 * spec.point).max(tick)
}

/// The common stop at which `legs`, all closed `cushion` worse than it, still
/// make `floor` (price x lots), rounded towards the trade so rounding only
/// ever locks more.
pub fn lock_stop(spec: &SymbolSpec, side: Side, legs: &[Leg], floor: f64, cushion: f64) -> f64 {
    let sign = side.sign();
    let v: f64 = legs.iter().map(|l| l.volume).sum();
    if !(v > 0.0) {
        return 0.0;
    }
    let raw = (legs.iter().map(|l| l.entry * l.volume).sum::<f64>() + sign * floor) / v
        + sign * cushion.max(0.0);
    let tick = if spec.tick_size > 0.0 {
        spec.tick_size
    } else {
        spec.point.max(1e-9)
    };
    let stepped = if side == Side::Buy {
        (raw / tick - 1e-9).ceil() * tick
    } else {
        (raw / tick + 1e-9).floor() * tick
    };
    let rounded = spec.round_price(stepped);
    // round_price can undo the step by a hair: never let it cost the lock.
    if (rounded - raw) * sign < -1e-9 {
        spec.round_price(rounded + sign * tick)
    } else {
        rounded
    }
}

/// What a profit-locked basket wants this tick when no add is due.
#[derive(Debug, Clone, PartialEq)]
pub enum LockAction {
    Hold,
    /// Move every leg whose stop is looser than this to it.
    Stop(f64),
    /// A leg stands below the lock and its stop can no longer be put where
    /// the lock needs it: close the newest add rather than leave it so.
    CloseNewestAdd(String),
}

/// After an add, keep the lock: every leg at a common stop where the basket
/// makes at least `lock_r` R (repairing a leg that is not, such as one that
/// filled worse than planned or whose stop move failed), and ratchet it:
/// for every `step_r` R price has gone past the last fill, the stop moves
/// `step_r` R further. Only ever tightens. `stops` are each leg's stop now,
/// in the order of `b.legs` (0 = none).
pub fn hold_lock(
    rule: &WithTrade,
    spec: &SymbolSpec,
    b: &Basket,
    stops: &[f64],
    bid: f64,
    ask: f64,
) -> LockAction {
    let Some(lock_r) = rule.lock() else {
        return LockAction::Hold;
    };
    if b.adds() == 0
        || !(b.risk > 0.0)
        || !(b.risk_cash > 0.0)
        || !(bid > 0.0 && ask >= bid)
        || stops.len() != b.legs.len()
    {
        return LockAction::Hold;
    }
    let sign = b.side.sign();
    let exit = if b.side == Side::Buy { bid } else { ask };
    let looser = |stop: f64, than: f64| stop <= 0.0 || (than - stop) * sign > 1e-9;
    let valid = |s: f64| (exit - s) * sign >= stop_room(spec) - 1e-9;
    let required = lock_stop(spec, b.side, b.legs, lock_r * b.risk_cash, 0.0);
    let steps = ((exit - b.last_fill()) * sign / (rule.step_r * b.risk) + 1e-9)
        .floor()
        .max(0.0);
    let want = spec.round_price(required + sign * steps * rule.step_r * b.risk);
    let tightest = stops
        .iter()
        .copied()
        .filter(|s| *s > 0.0)
        .reduce(|a, s| if (s - a) * sign > 0.0 { s } else { a });
    let target = match tightest {
        Some(t) if (t - want) * sign > 0.0 => t,
        _ => want,
    };
    if stops.iter().any(|s| looser(*s, target)) && valid(target) {
        return LockAction::Stop(target);
    }
    if stops.iter().any(|s| looser(*s, required)) {
        if valid(required) {
            return LockAction::Stop(required);
        }
        return LockAction::CloseNewestAdd(format!(
            "the basket's stop cannot be put at {required:.2}, where it still makes {lock_r}R: price is {exit:.2}"
        ));
    }
    LockAction::Hold
}

pub const LAYER_PREFIX: &str = "layer:";

pub fn is_layer(comment: &str) -> bool {
    comment.starts_with(LAYER_PREFIX)
}

pub fn layer_root(comment: &str) -> Option<i64> {
    comment
        .strip_prefix(LAYER_PREFIX)?
        .split(':')
        .next()?
        .parse()
        .ok()
}

/// The layer's number from `layer:<root>:<n>` (a suffix after `#` ignored).
pub fn layer_number(comment: &str) -> u32 {
    comment
        .split('#')
        .next()
        .and_then(|c| c.strip_prefix(LAYER_PREFIX))
        .and_then(|c| c.split(':').nth(1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(u32::MAX)
}

/// Pending layer orders whose root position is no longer open, as
/// (order ticket, root ticket). `open` is every open position's ticket on the
/// account, before any filtering: a root a strategy manages is still a root.
pub fn orphaned_layer_orders(
    orders: &[crate::model::Order],
    open: &std::collections::HashSet<i64>,
) -> Vec<(i64, i64)> {
    orders
        .iter()
        .filter_map(|o| {
            layer_root(&o.comment)
                .filter(|root| !open.contains(root))
                .map(|root| (o.ticket, root))
        })
        .collect()
}

/// A layer order is cancelled only after its root has been missing for this
/// long, so a snapshot taken mid-update or just after a restart, before the
/// positions are in, never cancels the layers of a trade that is still on.
pub const ORPHAN_LAYER_GRACE_MS: i64 = 60_000;

fn position_source_kind(
    pos: &crate::model::Position,
    ctx: &RuleContext,
) -> talyon_positions::TradeSourceKind {
    if ctx.state.signal_tickets.contains(&pos.ticket) || pos.comment.starts_with("bkt-") {
        talyon_positions::TradeSourceKind::Signal
    } else if pos.comment.starts_with("AUTO ") || pos.comment.starts_with("st:") {
        talyon_positions::TradeSourceKind::Strategy
    } else {
        talyon_positions::TradeSourceKind::Manual
    }
}

pub fn layering(ctx: &RuleContext) -> Vec<BrokerCommand> {
    let rule = &ctx.rules.layering;
    if !rule.enabled || rule.count == 0 {
        return vec![];
    }
    let spec = ctx.spec;
    let pip = spec.pip_size();
    let mut out = Vec::new();
    if let LayerMode::WithTrade {
        step_r,
        max_adds,
        require_protected,
        lock_r,
    } = rule.mode
    {
        for root in ctx.positions.iter().filter(|p| {
            p.symbol == ctx.tick.symbol
                && !is_layer(&p.comment)
                && !ctx.state.signal_tickets.contains(&p.ticket)
                && talyon_positions::may_auto_layer(rule.scope, position_source_kind(p, ctx))
        }) {
            // The root's original risk, recorded when it was first seen with
            // its placed stop; none (a restart after the stop moved) adds nothing.
            let Some(risk) = ctx.state.layer_risk.get(&root.ticket).copied() else {
                continue;
            };
            if ctx
                .orders
                .iter()
                .any(|o| layer_root(&o.comment) == Some(root.ticket))
            {
                continue;
            }
            let mut adds: Vec<&crate::model::Position> = ctx
                .positions
                .iter()
                .filter(|p| layer_root(&p.comment) == Some(root.ticket))
                .collect();
            adds.sort_by_key(|p| (layer_number(&p.comment), p.ticket));
            let legs: Vec<Leg> = std::iter::once(root)
                .chain(adds.iter().copied())
                .map(|p| Leg {
                    entry: p.price_open,
                    volume: p.volume,
                })
                .collect();
            {
                // Profit-locked, always (None reads as 0): every leg to the common stop first, then the
                // add carrying that stop itself (the engine sends the add only
                // once every move went through). With no add due, the lock is
                // kept and ratcheted, or the newest add closed if it cannot be.
                let rule = WithTrade {
                    step_r,
                    max_adds,
                    require_protected,
                    lot_rule: rule.lot_rule,
                    lock_r,
                    at: AddAt::Step,
                };
                let all: Vec<&crate::model::Position> =
                    std::iter::once(root).chain(adds.iter().copied()).collect();
                let b = Basket {
                    side: root.side,
                    legs: &legs,
                    roots: 1,
                    risk,
                    risk_cash: risk * root.volume,
                };
                let sign = root.side.sign();
                let loosest = all
                    .iter()
                    .map(|p| p.sl)
                    .reduce(|a, s| {
                        if s <= 0.0 || a <= 0.0 {
                            0.0
                        } else if (a - s) * sign > 0.0 {
                            s
                        } else {
                            a
                        }
                    })
                    .unwrap_or(0.0);
                let tighten = |stop: f64, out: &mut Vec<BrokerCommand>| {
                    for leg in &all {
                        if leg.sl <= 0.0 || (stop - leg.sl) * sign > 1e-9 {
                            out.push(BrokerCommand::ModifyPosition {
                                ticket: leg.ticket,
                                sl: stop,
                                tp: leg.tp,
                            });
                        }
                    }
                };
                match rule.plan_add(spec, &b, loosest, ctx.tick.bid, ctx.tick.ask) {
                    Ok(add) => {
                        tighten(add.stop, &mut out);
                        out.push(BrokerCommand::Market {
                            symbol: root.symbol.clone(),
                            side: root.side,
                            volume: add.volume,
                            sl: add.stop,
                            tp: root.tp,
                            comment: format!("{LAYER_PREFIX}{}:{}", root.ticket, legs.len()),
                        });
                        continue;
                    }
                    Err(why) if why != "not due" && why != "max adds reached" => {
                        tracing::debug!(target: "talyon_core::rules", "{}: profit-locked add skipped: {why}", root.ticket);
                    }
                    Err(_) => {}
                }
                let stops: Vec<f64> = all.iter().map(|p| p.sl).collect();
                match hold_lock(&rule, spec, &b, &stops, ctx.tick.bid, ctx.tick.ask) {
                    LockAction::Stop(s) => tighten(s, &mut out),
                    LockAction::CloseNewestAdd(why) => {
                        if let Some(newest) = adds.last() {
                            tracing::warn!(target: "talyon_core::rules", "{}: closing add {}: {why}", root.ticket, newest.ticket);
                            out.push(BrokerCommand::ClosePosition {
                                ticket: newest.ticket,
                                volume: None,
                            });
                        }
                    }
                    LockAction::Hold => {}
                }
            }
        }
        return out;
    }
    for root in ctx.positions.iter().filter(|p| {
        p.symbol == ctx.tick.symbol
            && !is_layer(&p.comment)
            && !ctx.state.signal_tickets.contains(&p.ticket)
            && talyon_positions::may_auto_layer(rule.scope, position_source_kind(p, ctx))
    }) {
        if ctx.state.layered.contains(&root.ticket) {
            continue;
        }
        // Already has layers working or filled (e.g. placed before a restart).
        if ctx
            .orders
            .iter()
            .any(|o| layer_root(&o.comment) == Some(root.ticket))
            || ctx
                .positions
                .iter()
                .any(|p| layer_root(&p.comment) == Some(root.ticket))
        {
            continue;
        }
        let side = root.side;
        let sign = side.sign();
        // Pullback entries go against the position's direction from the touch price.
        let touch = match side {
            Side::Buy => ctx.tick.ask,
            Side::Sell => ctx.tick.bid,
        };
        let entries: Vec<f64> = match rule.mode {
            LayerMode::Pips { spacing_pips } => (1..=rule.count as i64)
                .map(|n| spec.round_price(touch - sign * spacing_pips * pip * n as f64))
                .collect(),
            LayerMode::WithTrade { .. } => unreachable!("handled above"),
            LayerMode::Levels { min_gap_pips } => {
                let gap = min_gap_pips * pip;
                let mut candidates: Vec<f64> = ctx
                    .levels
                    .iter()
                    .copied()
                    .filter(|l| (touch - l) * sign >= gap.max(spec.min_stop_distance()))
                    .collect();
                // nearest first
                candidates.sort_by(|a, b| {
                    ((touch - a) * sign)
                        .partial_cmp(&((touch - b) * sign))
                        .unwrap()
                });
                let mut chosen: Vec<f64> = Vec::new();
                for c in candidates {
                    if chosen.iter().all(|k| (k - c).abs() >= gap) {
                        chosen.push(spec.round_price(c));
                        if chosen.len() == rule.count as usize {
                            break;
                        }
                    }
                }
                chosen
            }
        };
        let kind = match side {
            Side::Buy => OrderKind::BuyLimit,
            Side::Sell => OrderKind::SellLimit,
        };
        for (i, entry) in entries.iter().enumerate() {
            let n = i as u32 + 1;
            let volume = match rule.lot_rule {
                LotRule::Same => root.volume,
                LotRule::Scale(f) => root.volume * f.powi(n as i32),
            };
            let volume = spec.round_volume(volume);
            let sl = match rule.sl_mode {
                SlMode::Shared => root.sl,
                SlMode::PerLayer(p) => spec.round_price(entry - sign * p * pip),
            };
            // A layer at or beyond its stop would be stopped the moment it
            // filled, and the broker refuses it anyway (it refused one 8 times
            // on 24 Nov): a pullback deeper than the shared stop is no layer.
            if sl <= 0.0 || (entry - sl) * sign < spec.min_stop_distance().max(pip) {
                continue;
            }
            let tp = match rule.tp_pips {
                Some(p) => spec.round_price(entry + sign * p * pip),
                None => root.tp,
            };
            out.push(BrokerCommand::Pending {
                symbol: root.symbol.clone(),
                kind,
                volume,
                price: *entry,
                sl,
                tp,
                stop_limit: 0.0,
                expiry: 0,
                comment: format!("{LAYER_PREFIX}{}:{n}", root.ticket),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use crate::rules::RuleState;
    use crate::rules::testutil::*;
    use crate::settings::{LayeringRule, SymbolRules};

    fn rules(l: LayeringRule) -> SymbolRules {
        SymbolRules {
            layering: LayeringRule {
                enabled: true,
                scope: talyon_positions::LayerScope::ManualAndAuto,
                ..l
            },
            ..Default::default()
        }
    }

    #[test]
    fn default_layer_scope_protects_manual_trades_from_auto_layering() {
        let r = SymbolRules {
            layering: LayeringRule {
                enabled: true,
                count: 2,
                mode: LayerMode::Pips { spacing_pips: 20.0 },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut manual = pos(10, Side::Buy, 2000.0, 1990.0, 2020.0, 0.1);
        manual.comment = "mobile".into();
        assert!(
            run(
                &r,
                &[manual],
                &[],
                &[],
                &tick(2000.0),
                &RuleState::default()
            )
            .is_empty()
        );
        let mut strat = pos(11, Side::Buy, 2000.0, 1990.0, 2020.0, 0.1);
        strat.comment = "AUTO GoldBreak".into();
        assert_eq!(
            run(&r, &[strat], &[], &[], &tick(2000.0), &RuleState::default()).len(),
            2
        );
    }

    fn run(
        rules: &SymbolRules,
        positions: &[Position],
        orders: &[Order],
        levels: &[f64],
        tick: &Tick,
        state: &RuleState,
    ) -> Vec<BrokerCommand> {
        let spec = SymbolSpec::xauusd();
        layering(&RuleContext {
            spec: &spec,
            rules,
            tick,
            positions,
            orders,
            levels,
            state,
            daily: None,
            daily_rule: Default::default(),
        })
    }

    #[test]
    fn no_layer_is_built_beyond_the_shared_stop() {
        let r = rules(LayeringRule {
            count: 3,
            mode: LayerMode::Pips { spacing_pips: 20.0 },
            sl_mode: SlMode::Shared,
            tp_pips: None,
            ..Default::default()
        });
        // A 5.00 stop: the 2.00 and 4.00 pullbacks fit inside it, the 6.00 one is past it.
        let p = [pos(10, Side::Buy, 2000.0, 1995.0, 2020.0, 0.1)];
        let cmds = run(&r, &p, &[], &[], &tick(2000.0), &RuleState::default());
        assert_eq!(cmds.len(), 2, "{cmds:?}");
        assert!(
            cmds.iter()
                .all(|c| matches!(c, BrokerCommand::Pending { price, sl, .. } if price > sl))
        );
        // No stop on the root: nothing to share, so no layers.
        let bare = [pos(11, Side::Buy, 2000.0, 0.0, 2020.0, 0.1)];
        assert!(run(&r, &bare, &[], &[], &tick(2000.0), &RuleState::default()).is_empty());
    }

    #[test]
    fn pips_mode_places_limits_below_long() {
        let r = rules(LayeringRule {
            count: 2,
            mode: LayerMode::Pips { spacing_pips: 20.0 },
            sl_mode: SlMode::Shared,
            tp_pips: None,
            ..Default::default()
        });
        let p = [pos(10, Side::Buy, 2000.0, 1990.0, 2020.0, 0.1)];
        let cmds = run(&r, &p, &[], &[], &tick(2000.0), &RuleState::default());
        // ask 2000.2 → 1998.2, 1996.2
        assert_eq!(
            cmds,
            vec![
                BrokerCommand::Pending {
                    symbol: "XAUUSD".into(),
                    kind: OrderKind::BuyLimit,
                    volume: 0.1,
                    price: 1998.2,
                    sl: 1990.0,
                    tp: 2020.0,
                    stop_limit: 0.0,
                    expiry: 0,
                    comment: "layer:10:1".into()
                },
                BrokerCommand::Pending {
                    symbol: "XAUUSD".into(),
                    kind: OrderKind::BuyLimit,
                    volume: 0.1,
                    price: 1996.2,
                    sl: 1990.0,
                    tp: 2020.0,
                    stop_limit: 0.0,
                    expiry: 0,
                    comment: "layer:10:2".into()
                },
            ]
        );
    }

    #[test]
    fn short_with_scaled_lots_and_per_layer_stops() {
        let r = rules(LayeringRule {
            count: 2,
            mode: LayerMode::Pips { spacing_pips: 10.0 },
            lot_rule: LotRule::Scale(2.0),
            sl_mode: SlMode::PerLayer(15.0),
            tp_pips: Some(30.0),
            ..Default::default()
        });
        let p = [pos(7, Side::Sell, 2000.0, 0.0, 0.0, 0.05)];
        let cmds = run(&r, &p, &[], &[], &tick(2000.0), &RuleState::default());
        // bid 2000 → sell limits at 2001.0, 2002.0
        match &cmds[0] {
            BrokerCommand::Pending {
                kind,
                volume,
                price,
                sl,
                tp,
                comment,
                ..
            } => {
                assert_eq!(*kind, OrderKind::SellLimit);
                assert!((volume - 0.1).abs() < 1e-9);
                assert_eq!(*price, 2001.0);
                assert_eq!(*sl, 2002.5);
                assert_eq!(*tp, 1998.0);
                assert_eq!(comment, "layer:7:1");
            }
            other => panic!("{other:?}"),
        }
        match &cmds[1] {
            BrokerCommand::Pending { volume, price, .. } => {
                assert!((volume - 0.2).abs() < 1e-9);
                assert_eq!(*price, 2002.0);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn levels_mode_skips_close_levels_and_wrong_side() {
        let r = rules(LayeringRule {
            count: 3,
            mode: LayerMode::Levels { min_gap_pips: 10.0 },
            ..Default::default()
        });
        let p = [pos(1, Side::Buy, 2000.0, 1980.0, 0.0, 0.1)];
        // ask 2000.2: 2000.0 too close (<1.0), 2005 wrong side, 1998.5 ok, 1998.0 within gap of 1998.5, 1990 ok
        let levels = [2005.0, 2000.0, 1998.5, 1998.0, 1990.0];
        let cmds = run(&r, &p, &[], &levels, &tick(2000.0), &RuleState::default());
        let prices: Vec<f64> = cmds
            .iter()
            .map(|c| match c {
                BrokerCommand::Pending { price, .. } => *price,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(prices, vec![1998.5, 1990.0]);
    }

    fn legs(v: &[(f64, f64)]) -> Vec<Leg> {
        v.iter()
            .map(|(e, l)| Leg {
                entry: *e,
                volume: *l,
            })
            .collect()
    }

    #[test]
    fn with_trade_never_adds_while_losing_or_before_its_step() {
        let spec = SymbolSpec::xauusd();
        let root = legs(&[(2000.0, 0.1)]);
        // risk 10: one R beyond 2000 is a bid of 2010
        for bid in [1995.0, 2000.0, 2009.9] {
            assert_eq!(
                add_with_trade(
                    1.0,
                    2,
                    false,
                    LotRule::Same,
                    &spec,
                    Side::Buy,
                    10.0,
                    &root,
                    1990.0,
                    bid,
                    bid + 0.2
                ),
                None,
                "bid {bid}"
            );
        }
        assert!(
            add_with_trade(
                1.0,
                2,
                false,
                LotRule::Same,
                &spec,
                Side::Buy,
                10.0,
                &root,
                1990.0,
                2010.0,
                2010.2
            )
            .is_some()
        );
        // a short mirrors it
        assert_eq!(
            add_with_trade(
                1.0,
                2,
                false,
                LotRule::Same,
                &spec,
                Side::Sell,
                10.0,
                &root,
                2010.0,
                1990.0,
                2005.0
            ),
            None
        );
        assert!(
            add_with_trade(
                1.0,
                2,
                false,
                LotRule::Same,
                &spec,
                Side::Sell,
                10.0,
                &root,
                2010.0,
                1989.8,
                1990.0
            )
            .is_some()
        );
    }

    #[test]
    fn with_trade_waits_for_breakeven_when_protection_is_required() {
        let spec = SymbolSpec::xauusd();
        let root = legs(&[(2000.0, 0.1)]);
        assert_eq!(
            add_with_trade(
                1.0,
                2,
                true,
                LotRule::Same,
                &spec,
                Side::Buy,
                10.0,
                &root,
                1990.0,
                2012.0,
                2012.2
            ),
            None
        );
        assert_eq!(
            add_with_trade(
                1.0,
                2,
                true,
                LotRule::Same,
                &spec,
                Side::Buy,
                10.0,
                &root,
                0.0,
                2012.0,
                2012.2
            ),
            None,
            "no stop at all"
        );
        assert!(
            add_with_trade(
                1.0,
                2,
                true,
                LotRule::Same,
                &spec,
                Side::Buy,
                10.0,
                &root,
                2000.0,
                2012.0,
                2012.2
            )
            .is_some()
        );
    }

    #[test]
    fn with_trade_basket_never_risks_more_than_the_root_did() {
        let spec = SymbolSpec::xauusd();
        for lot_rule in [LotRule::Same, LotRule::Scale(2.0)] {
            let mut basket = legs(&[(2000.0, 0.1)]);
            let original = 10.0 * 0.1;
            let mut stop = 1990.0;
            let mut bid = 2000.0;
            let mut added = 0;
            while bid < 2100.0 {
                bid += 0.5;
                if let Some(add) = add_with_trade(
                    1.0,
                    2,
                    false,
                    lot_rule,
                    &spec,
                    Side::Buy,
                    10.0,
                    &basket,
                    stop,
                    bid,
                    bid + 0.3,
                ) {
                    basket.push(Leg {
                        entry: add.fill,
                        volume: add.volume,
                    });
                    assert!(add.stop >= stop, "stops only tighten");
                    stop = add.stop;
                    assert!(
                        basket_loss(Side::Buy, &basket, stop) <= original + 1e-9,
                        "{lot_rule:?} {basket:?} stop {stop}"
                    );
                    added += 1;
                }
            }
            assert_eq!(added, 2, "stops at max_adds");
        }
    }

    #[test]
    fn with_trade_refuses_an_add_the_broker_stop_distance_forbids() {
        let mut spec = SymbolSpec::xauusd();
        let root = legs(&[(2000.0, 0.1)]);
        // basket stop for an add at 2010.2: (2000*0.1 + 2010.2*0.1 - 1.0)/0.2 = 2000.1, 9.9 under the bid
        assert!(
            add_with_trade(
                1.0,
                2,
                false,
                LotRule::Same,
                &spec,
                Side::Buy,
                10.0,
                &root,
                1990.0,
                2010.0,
                2010.2
            )
            .is_some()
        );
        spec.stops_level_points = 1_000; // 10.00
        assert_eq!(
            add_with_trade(
                1.0,
                2,
                false,
                LotRule::Same,
                &spec,
                Side::Buy,
                10.0,
                &root,
                1990.0,
                2010.0,
                2010.2
            ),
            None
        );
    }

    #[test]
    fn with_trade_rule_adds_a_market_order_and_moves_every_stop() {
        let r = rules(LayeringRule {
            mode: LayerMode::WithTrade {
                step_r: 1.0,
                max_adds: 2,
                require_protected: true,
                lock_r: None,
            },
            ..Default::default()
        });
        let p = [pos(10, Side::Buy, 2000.0, 2000.0, 2050.0, 0.1)];
        let mut st = RuleState::default();
        // without the root's recorded risk nothing is added
        assert!(run(&r, &p, &[], &[], &tick(2012.0), &st).is_empty());
        st.layer_risk.insert(10, 10.0);
        let cmds = run(&r, &p, &[], &[], &tick(2012.0), &st);
        // no lock set still locks break-even (owner, 22 Nov): the add fills at
        // 2012.2 and every leg goes to (2000*0.1 + 2012.2*0.1)/0.2 + the 0.2
        // spread = 2006.3, where the whole basket still closes at no loss
        assert_eq!(
            cmds,
            vec![
                BrokerCommand::ModifyPosition {
                    ticket: 10,
                    sl: 2006.3,
                    tp: 2050.0
                },
                BrokerCommand::Market {
                    symbol: "XAUUSD".into(),
                    side: Side::Buy,
                    volume: 0.1,
                    sl: 2006.3,
                    tp: 2050.0,
                    comment: "layer:10:1".into()
                },
            ]
        );
        // the old pullback modes are still there and unchanged
        let old: LayeringRule = serde_json::from_str(r#"{"enabled":true,"mode":{"mode":"pips","spacing_pips":20.0},"count":2,"lot_rule":{"rule":"same"},"sl_mode":{"mode":"shared"},"tp_pips":null}"#).unwrap();
        assert_eq!(old.mode, LayerMode::Pips { spacing_pips: 20.0 });
        assert_eq!(
            serde_json::to_string(&LayeringRule::default()).unwrap(),
            r#"{"enabled":false,"mode":{"mode":"pips","spacing_pips":20.0},"count":2,"lot_rule":{"rule":"same"},"sl_mode":{"mode":"shared"},"tp_pips":null}"#
        );
        let with: LayerMode = serde_json::from_str(r#"{"mode":"with_trade"}"#).unwrap();
        assert_eq!(
            with,
            LayerMode::WithTrade {
                step_r: 1.0,
                max_adds: 2,
                require_protected: true,
                lock_r: None
            }
        );
    }

    fn locked(step_r: f64, max_adds: u32, lock_r: f64) -> WithTrade {
        WithTrade {
            step_r,
            max_adds,
            require_protected: false,
            lot_rule: LotRule::Same,
            lock_r: Some(lock_r),
            at: AddAt::Step,
        }
    }

    /// What the basket makes, all legs closed at `exit`, in price x lots.
    fn net_at(side: Side, legs: &[Leg], exit: f64) -> f64 {
        legs.iter()
            .map(|l| (exit - l.entry) * side.sign() * l.volume)
            .sum()
    }

    #[test]
    fn locked_add_puts_every_leg_where_the_basket_still_makes_the_lock() {
        let spec = SymbolSpec::xauusd();
        for (side, bid, ask) in [(Side::Buy, 2012.0, 2012.3), (Side::Sell, 1987.7, 1988.0)] {
            let root = [Leg {
                entry: 2000.0,
                volume: 0.1,
            }];
            let b = Basket {
                side,
                legs: &root,
                roots: 1,
                risk: 10.0,
                risk_cash: 1.0,
            };
            for lock in [0.0, 0.5] {
                let add = locked(1.0, 2, lock)
                    .plan_add(
                        &spec,
                        &b,
                        if side == Side::Buy { 1990.0 } else { 2010.0 },
                        bid,
                        ask,
                    )
                    .unwrap();
                let all = [
                    root[0],
                    Leg {
                        entry: add.fill,
                        volume: add.volume,
                    },
                ];
                // the stop fills a spread worse and the basket still makes the lock
                let worse = add.stop - side.sign() * (ask - bid);
                assert!(
                    net_at(side, &all, worse) >= lock * 1.0 - 1e-9,
                    "{side:?} lock {lock}: {add:?}"
                );
                // and it is no tighter than it has to be by more than a tick
                assert!(
                    net_at(side, &all, worse - side.sign() * 0.011) < lock * 1.0 + 1e-9,
                    "{side:?} lock {lock}: {add:?}"
                );
            }
        }
    }

    #[test]
    fn locked_add_is_skipped_when_its_stop_would_be_at_the_price_or_inside_the_brokers_distance() {
        let mut spec = SymbolSpec::xauusd();
        let root = [Leg {
            entry: 2000.0,
            volume: 0.1,
        }];
        let b = Basket {
            side: Side::Buy,
            legs: &root,
            roots: 1,
            risk: 10.0,
            risk_cash: 1.0,
        };
        // a lock of 1.5R needs the stop near 2013.95: above the bid
        let why = locked(1.0, 2, 1.5)
            .plan_add(&spec, &b, 1990.0, 2012.0, 2012.3)
            .unwrap_err();
        assert!(why.contains("price"), "{why}");
        // lock 0: stop about 2006.45, 5.55 under the bid; a 6.00 stops level forbids it
        assert!(
            locked(1.0, 2, 0.0)
                .plan_add(&spec, &b, 1990.0, 2012.0, 2012.3)
                .is_ok()
        );
        spec.stops_level_points = 600;
        assert!(
            locked(1.0, 2, 0.0)
                .plan_add(&spec, &b, 1990.0, 2012.0, 2012.3)
                .unwrap_err()
                .contains("broker")
        );
        // the freeze level counts the same
        spec.stops_level_points = 0;
        spec.freeze_level_points = 600;
        assert!(
            locked(1.0, 2, 0.0)
                .plan_add(&spec, &b, 1990.0, 2012.0, 2012.3)
                .unwrap_err()
                .contains("broker")
        );
    }

    #[test]
    fn locked_add_never_lowers_what_the_basket_has_locked_already() {
        let spec = SymbolSpec::xauusd();
        let root = [Leg {
            entry: 2000.0,
            volume: 0.1,
        }];
        let b = Basket {
            side: Side::Buy,
            legs: &root,
            roots: 1,
            risk: 10.0,
            risk_cash: 1.0,
        };
        // the root's stop at 2008 locks 0.8; with the add at 2012.3 that needs
        // 2006.15 + 4.0, a spread worse: 2010.45
        let add = locked(1.0, 2, 0.0)
            .plan_add(&spec, &b, 2008.0, 2012.0, 2012.3)
            .unwrap();
        assert_eq!(add.stop, 2010.45);
        // one that close to the price is refused
        assert!(
            locked(1.0, 2, 0.0)
                .plan_add(&spec, &b, 2011.0, 2012.0, 2012.3)
                .is_err()
        );
    }

    #[test]
    fn without_lock_r_the_add_still_locks_break_even() {
        let spec = SymbolSpec::xauusd();
        let root = [Leg {
            entry: 2000.0,
            volume: 0.1,
        }];
        let b = Basket {
            side: Side::Buy,
            legs: &root,
            roots: 1,
            risk: 10.0,
            risk_cash: 1.0,
        };
        let rule = WithTrade {
            lock_r: None,
            ..WithTrade::default()
        };
        assert_eq!(rule.lock(), Some(0.0));
        assert_eq!(
            rule.plan_add(&spec, &b, 2000.0, 2012.0, 2012.2),
            locked(1.0, 2, 0.0).plan_add(&spec, &b, 2000.0, 2012.0, 2012.2)
        );
        assert_eq!(
            serde_json::to_string(&WithTrade::default()).unwrap(),
            r#"{"step_r":1.0,"max_adds":2,"require_protected":true,"lot_rule":{"rule":"same"}}"#
        );
        let w: WithTrade =
            serde_json::from_str(r#"{"step_r":1.0,"max_adds":2,"lock_r":0.5}"#).unwrap();
        assert_eq!(w.lock_r, Some(0.5));
        assert!(
            WithTrade {
                lock_r: Some(-0.1),
                ..WithTrade::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            WithTrade {
                lock_r: Some(f64::NAN),
                ..WithTrade::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn a_locked_basket_walked_up_and_back_never_closes_below_its_lock() {
        let spec = SymbolSpec::xauusd();
        for lock in [0.0, 0.5] {
            let rule = locked(1.0, 2, lock);
            let mut legs = vec![Leg {
                entry: 2000.0,
                volume: 0.1,
            }];
            let mut stops = vec![1990.0];
            let mut best_lock = f64::NEG_INFINITY;
            // up to 2060 then straight back down
            let path: Vec<f64> = (0..120)
                .map(|i| 2000.0 + i as f64 * 0.5)
                .chain((0..240).map(|i| 2060.0 - i as f64 * 0.5))
                .collect();
            let mut closed = None;
            for bid in path {
                let ask = bid + 0.3;
                if stops.iter().any(|s| bid <= *s) {
                    closed = Some(stops.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                    break;
                }
                let b = Basket {
                    side: Side::Buy,
                    legs: &legs,
                    roots: 1,
                    risk: 10.0,
                    risk_cash: 1.0,
                };
                let common = stops.iter().cloned().fold(f64::INFINITY, f64::min);
                if let Ok(add) = rule.plan_add(&spec, &b, common, bid, ask) {
                    legs.push(Leg {
                        entry: add.fill,
                        volume: add.volume,
                    });
                    stops = vec![add.stop; legs.len()];
                    continue;
                }
                let b = Basket {
                    side: Side::Buy,
                    legs: &legs,
                    roots: 1,
                    risk: 10.0,
                    risk_cash: 1.0,
                };
                match hold_lock(&rule, &spec, &b, &stops, bid, ask) {
                    LockAction::Stop(s) => {
                        assert!(s >= common, "never loosens");
                        stops = vec![s; legs.len()];
                    }
                    LockAction::CloseNewestAdd(why) => panic!("{why}"),
                    LockAction::Hold => {}
                }
                if legs.len() > 1 {
                    let locked_now = net_at(Side::Buy, &legs, stops[0]);
                    assert!(
                        locked_now >= best_lock - 1e-9,
                        "the locked profit only rises"
                    );
                    best_lock = locked_now;
                }
            }
            assert_eq!(legs.len(), 3, "two adds");
            let exit = closed.expect("stopped on the way down");
            assert!(
                net_at(Side::Buy, &legs, exit) >= lock * 1.0 - 1e-9,
                "lock {lock}: closed at {exit}, legs {legs:?}"
            );
        }
    }

    /// Owner, 22 Nov: "Even on 0.01 we can add layers into winners as long
    /// as we can't then lose overall profit." Gold at 0.01 lot with a real
    /// spread, no lock set, adds the same or half size (half of 0.01 is the
    /// broker's 0.01): up and straight back, the basket never closes at a loss.
    #[test]
    fn at_a_hundredth_of_a_lot_adds_into_a_winner_never_lose_overall() {
        let spec = SymbolSpec::xauusd();
        for lot_rule in [LotRule::Same, LotRule::Scale(0.5)] {
            let rule = WithTrade {
                step_r: 1.0,
                max_adds: 2,
                require_protected: true,
                lot_rule,
                lock_r: None,
                at: AddAt::Step,
            };
            let mut legs = vec![Leg {
                entry: 2000.0,
                volume: 0.01,
            }];
            let mut stops = vec![1990.0];
            let path: Vec<f64> = (0..120)
                .map(|i| 2000.0 + i as f64 * 0.5)
                .chain((0..240).map(|i| 2060.0 - i as f64 * 0.5))
                .collect();
            let mut closed = None;
            for bid in path {
                let ask = bid + 0.35;
                if stops.iter().any(|s| bid <= *s) {
                    closed = Some(stops.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                    break;
                }
                let b = Basket {
                    side: Side::Buy,
                    legs: &legs,
                    roots: 1,
                    risk: 10.0,
                    risk_cash: 0.1,
                };
                let common = stops.iter().cloned().fold(f64::INFINITY, f64::min);
                if let Ok(add) = rule.plan_add(&spec, &b, common, bid, ask) {
                    assert_eq!(add.volume, 0.01, "{lot_rule:?}");
                    legs.push(Leg {
                        entry: add.fill,
                        volume: add.volume,
                    });
                    stops = vec![add.stop; legs.len()];
                    // were it stopped now, a spread worse, it still makes no loss
                    assert!(
                        net_at(Side::Buy, &legs, add.stop - (ask - bid)) >= -1e-9,
                        "{lot_rule:?} {legs:?} {add:?}"
                    );
                    continue;
                }
                if let LockAction::Stop(s) = hold_lock(&rule, &spec, &b, &stops, bid, ask) {
                    stops = vec![s; legs.len()];
                }
            }
            assert_eq!(legs.len(), 3, "{lot_rule:?}: two adds");
            let exit = closed.expect("stopped on the way down");
            assert!(
                net_at(Side::Buy, &legs, exit) >= -1e-9,
                "{lot_rule:?}: closed at {exit}, legs {legs:?}"
            );
        }
    }

    #[test]
    fn a_leg_below_the_lock_is_fixed_or_its_add_closed() {
        let spec = SymbolSpec::xauusd();
        let rule = locked(1.0, 2, 0.0);
        // the add filled worse than planned: 2013.0 instead of 2012.3, stops at 2006.45
        let legs = [
            Leg {
                entry: 2000.0,
                volume: 0.1,
            },
            Leg {
                entry: 2013.0,
                volume: 0.1,
            },
        ];
        let b = Basket {
            side: Side::Buy,
            legs: &legs,
            roots: 1,
            risk: 10.0,
            risk_cash: 1.0,
        };
        assert_eq!(
            hold_lock(&rule, &spec, &b, &[2006.45, 2006.45], 2012.0, 2012.3),
            LockAction::Stop(2006.5)
        );
        // a leg whose stop never moved
        assert_eq!(
            hold_lock(&rule, &spec, &b, &[1990.0, 2006.5], 2012.0, 2012.3),
            LockAction::Stop(2006.5)
        );
        // price already back at the lock: the add goes rather than leave the basket below it
        assert!(matches!(
            hold_lock(&rule, &spec, &b, &[1990.0, 2006.5], 2006.5, 2006.8),
            LockAction::CloseNewestAdd(_)
        ));
        // no adds: nothing
        let root = &legs[..1];
        assert_eq!(
            hold_lock(
                &rule,
                &spec,
                &Basket { legs: root, ..b },
                &[1990.0],
                2012.0,
                2012.3
            ),
            LockAction::Hold
        );
        // no lock set still keeps break-even (owner, 22 Nov)
        assert_eq!(
            hold_lock(
                &WithTrade::default(),
                &spec,
                &b,
                &[1990.0, 1990.0],
                2012.0,
                2012.3
            ),
            LockAction::Stop(2006.5)
        );
    }

    #[test]
    fn the_ratchet_moves_the_lock_a_step_for_every_step_price_travels() {
        let spec = SymbolSpec::xauusd();
        let rule = locked(1.0, 1, 0.0);
        let legs = [
            Leg {
                entry: 2000.0,
                volume: 0.1,
            },
            Leg {
                entry: 2010.0,
                volume: 0.1,
            },
        ];
        let b = Basket {
            side: Side::Buy,
            legs: &legs,
            roots: 1,
            risk: 10.0,
            risk_cash: 1.0,
        };
        // lock 0: 2005.0. Under one step past the last fill: hold.
        assert_eq!(
            hold_lock(&rule, &spec, &b, &[2005.0, 2005.0], 2019.9, 2020.2),
            LockAction::Hold
        );
        assert_eq!(
            hold_lock(&rule, &spec, &b, &[2005.0, 2005.0], 2020.0, 2020.3),
            LockAction::Stop(2015.0)
        );
        assert_eq!(
            hold_lock(&rule, &spec, &b, &[2015.0, 2015.0], 2031.0, 2031.3),
            LockAction::Stop(2025.0)
        );
        // back down: never loosens
        assert_eq!(
            hold_lock(&rule, &spec, &b, &[2025.0, 2025.0], 2026.0, 2026.3),
            LockAction::Hold
        );
        // a short mirrors it
        let short = [
            Leg {
                entry: 2000.0,
                volume: 0.1,
            },
            Leg {
                entry: 1990.0,
                volume: 0.1,
            },
        ];
        let s = Basket {
            side: Side::Sell,
            legs: &short,
            roots: 1,
            risk: 10.0,
            risk_cash: 1.0,
        };
        assert_eq!(
            hold_lock(&rule, &spec, &s, &[1995.0, 1995.0], 1979.7, 1980.0),
            LockAction::Stop(1985.0)
        );
    }

    #[test]
    fn locked_house_rule_moves_stops_then_adds_with_the_stop_on_the_order() {
        let r = rules(LayeringRule {
            mode: LayerMode::WithTrade {
                step_r: 1.0,
                max_adds: 2,
                require_protected: true,
                lock_r: Some(0.0),
            },
            ..Default::default()
        });
        // stop still at the original 1990: the lock does not wait for breakeven
        let p = [pos(10, Side::Buy, 2000.0, 1990.0, 2050.0, 0.1)];
        let mut st = RuleState::default();
        st.layer_risk.insert(10, 10.0);
        let cmds = run(&r, &p, &[], &[], &tick(2012.0), &st);
        // add at 2012.2: (2000 + 2012.2)/2 + spread 0.2 = 2006.3
        assert_eq!(
            cmds,
            vec![
                BrokerCommand::ModifyPosition {
                    ticket: 10,
                    sl: 2006.3,
                    tp: 2050.0
                },
                BrokerCommand::Market {
                    symbol: "XAUUSD".into(),
                    side: Side::Buy,
                    volume: 0.1,
                    sl: 2006.3,
                    tp: 2050.0,
                    comment: "layer:10:1".into()
                },
            ]
        );
        let json = serde_json::to_string(&r.layering.mode).unwrap();
        assert_eq!(
            json,
            r#"{"mode":"with_trade","step_r":1.0,"max_adds":2,"require_protected":true,"lock_r":0.0}"#
        );
        let old: LayerMode = serde_json::from_str(
            r#"{"mode":"with_trade","step_r":1.0,"max_adds":2,"require_protected":true}"#,
        )
        .unwrap();
        assert_eq!(
            old,
            LayerMode::WithTrade {
                step_r: 1.0,
                max_adds: 2,
                require_protected: true,
                lock_r: None
            }
        );
        assert_eq!(
            serde_json::to_string(&old).unwrap(),
            r#"{"mode":"with_trade","step_r":1.0,"max_adds":2,"require_protected":true}"#
        );
    }

    #[test]
    fn locked_house_rule_ratchets_and_repairs_a_basket_with_adds() {
        let r = rules(LayeringRule {
            mode: LayerMode::WithTrade {
                step_r: 1.0,
                max_adds: 1,
                require_protected: true,
                lock_r: Some(0.0),
            },
            ..Default::default()
        });
        let mut add = pos(11, Side::Buy, 2010.0, 2005.0, 2050.0, 0.1);
        add.comment = "layer:10:1".into();
        let p = [pos(10, Side::Buy, 2000.0, 2005.0, 2050.0, 0.1), add];
        let mut st = RuleState::default();
        st.layer_risk.insert(10, 10.0);
        let cmds = run(&r, &p, &[], &[], &tick(2020.0), &st);
        assert_eq!(
            cmds,
            vec![
                BrokerCommand::ModifyPosition {
                    ticket: 10,
                    sl: 2015.0,
                    tp: 2050.0
                },
                BrokerCommand::ModifyPosition {
                    ticket: 11,
                    sl: 2015.0,
                    tp: 2050.0
                },
            ]
        );
        // price back through the lock with a leg's stop unmoved: the add closes
        let mut stale = p.clone();
        stale[0].sl = 1990.0;
        let cmds = run(&r, &stale, &[], &[], &tick(2005.0), &st);
        assert_eq!(
            cmds,
            vec![BrokerCommand::ClosePosition {
                ticket: 11,
                volume: None
            }]
        );
    }

    /// A signal leg is layered by its channel's plan, never by the account's
    /// layering, in either mode (22 Nov review).
    #[test]
    fn a_signal_leg_is_never_a_root_for_the_accounts_layering() {
        let p = [pos(10, Side::Buy, 2000.0, 2000.0, 2050.0, 0.1)];
        let mut st = RuleState::default();
        st.layer_risk.insert(10, 10.0);
        let with = rules(LayeringRule {
            mode: LayerMode::WithTrade {
                step_r: 1.0,
                max_adds: 2,
                require_protected: true,
                lock_r: None,
            },
            ..Default::default()
        });
        let pips = rules(LayeringRule {
            count: 2,
            mode: LayerMode::Pips { spacing_pips: 20.0 },
            ..Default::default()
        });
        assert!(!run(&with, &p, &[], &[], &tick(2012.0), &st).is_empty());
        // Pullback layers need room above the shared stop.
        let roomy = [pos(10, Side::Buy, 2000.0, 1990.0, 2050.0, 0.1)];
        assert!(!run(&pips, &roomy, &[], &[], &tick(2000.0), &st).is_empty());
        st.signal_tickets.insert(10);
        assert!(run(&with, &p, &[], &[], &tick(2012.0), &st).is_empty());
        assert!(run(&pips, &roomy, &[], &[], &tick(2000.0), &st).is_empty());
    }

    #[test]
    fn does_not_layer_layers_or_twice() {
        let r = rules(LayeringRule {
            count: 1,
            ..Default::default()
        });
        let mut layer = pos(11, Side::Buy, 1998.0, 0.0, 0.0, 0.1);
        layer.comment = "layer:10:1".into();
        let p = [pos(10, Side::Buy, 2000.0, 0.0, 0.0, 0.1), layer];
        let mut st = RuleState::default();
        st.layered.insert(10);
        assert!(run(&r, &p, &[], &[], &tick(2000.0), &st).is_empty());
        let working = Order {
            ticket: 99,
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyLimit,
            volume: 0.1,
            price: 1998.0,
            sl: 0.0,
            tp: 0.0,
            time_setup: 0,
            comment: "layer:10:1".into(),
            stop_limit: 0.0,
            expiry: 0,
        };
        assert!(
            run(
                &r,
                &p,
                &[working],
                &[],
                &tick(2000.0),
                &RuleState::default()
            )
            .is_empty()
        );
        // A filled layer open at the broker counts too: after a restart the
        // record is empty, and the root got a second set (22 Nov review).
        assert!(run(&r, &p, &[], &[], &tick(2000.0), &RuleState::default()).is_empty());
        assert!(
            run(&r, &p[..1], &[], &[], &tick(2000.0), &RuleState::default()).is_empty(),
            "no stop to share, no layer"
        );
        let stopped = [pos(10, Side::Buy, 2000.0, 1990.0, 0.0, 0.1)];
        assert_eq!(
            run(&r, &stopped, &[], &[], &tick(2000.0), &RuleState::default()).len(),
            1
        );
        assert_eq!(layer_root("layer:10:1"), Some(10));
        assert_eq!(layer_root("manual"), None);
    }

    fn pending(ticket: i64, comment: &str) -> Order {
        Order {
            ticket,
            symbol: "XAUUSD".into(),
            kind: OrderKind::SellLimit,
            volume: 0.01,
            price: 3988.71,
            sl: 3995.54,
            tp: 3965.48,
            time_setup: 0,
            comment: comment.into(),
            stop_limit: 0.0,
            expiry: 0,
        }
    }

    #[test]
    fn a_layer_whose_root_has_closed_is_an_orphan_and_one_whose_root_is_open_is_not() {
        // 12 Nov on the demo: the root 2343287802 closed at its stop; its two
        // layers stayed pending. A layer of an open root, and a plain order, stay.
        let orders = [
            pending(2343287840, "layer:2343287802:1#ee30ff2b"),
            pending(2343287875, "layer:2343287802:2#f933ca5b"),
            pending(500, "layer:77:1"),
            pending(600, "manual buy limit"),
        ];
        let open: std::collections::HashSet<i64> = [77].into_iter().collect();
        assert_eq!(
            orphaned_layer_orders(&orders, &open),
            vec![(2343287840, 2343287802), (2343287875, 2343287802)]
        );
    }

    #[test]
    fn orphaned_layers_are_cancelled_only_after_the_root_has_been_gone_for_the_grace_period() {
        let mut st = crate::rules::RuleState::default();
        let orphans = [(2343287840, 2343287802), (2343287875, 2343287802)];
        assert!(
            st.due_orphan_layers(&orphans, 1_000).is_empty(),
            "first sight: wait"
        );
        assert!(
            st.due_orphan_layers(&orphans, 1_000 + ORPHAN_LAYER_GRACE_MS - 1)
                .is_empty(),
            "inside the grace period"
        );
        assert_eq!(
            st.due_orphan_layers(&orphans, 1_000 + ORPHAN_LAYER_GRACE_MS),
            vec![2343287840, 2343287875]
        );
    }

    #[test]
    fn a_root_that_reappears_resets_the_wait() {
        // A snapshot taken mid-update briefly misses the root: its layers must
        // not be cancelled when the root comes back.
        let mut st = crate::rules::RuleState::default();
        st.due_orphan_layers(&[(9, 8)], 0);
        assert!(
            st.due_orphan_layers(&[], 30_000).is_empty(),
            "the root is back: forgotten"
        );
        assert!(
            st.due_orphan_layers(&[(9, 8)], 70_000).is_empty(),
            "missing again: the wait starts over"
        );
        assert_eq!(
            st.due_orphan_layers(&[(9, 8)], 70_000 + ORPHAN_LAYER_GRACE_MS),
            vec![9]
        );
    }

    /// Down, a bullish break of structure, then a pullback towards (not into)
    /// the block it left; the block is returned with the bars.
    fn zone_story() -> (Vec<Bar>, crate::rules::flow::Block) {
        let p = [
            (105.0, 106.0, 104.0, 104.5),
            (104.5, 105.0, 102.0, 102.5),
            (102.5, 103.0, 100.0, 101.0),
            (101.0, 103.5, 100.5, 103.0),
            (103.0, 104.0, 102.5, 103.8),
            (103.8, 104.2, 101.5, 102.0),
            (102.0, 102.5, 100.8, 101.0),
            (101.0, 102.0, 100.6, 101.5),
            (101.5, 104.0, 101.4, 103.9),
            (103.9, 106.0, 103.8, 105.8),
            (105.8, 106.5, 105.0, 106.2),
            (106.2, 106.4, 104.8, 105.0),
        ];
        let mut bars: Vec<Bar> = p
            .iter()
            .enumerate()
            .map(|(i, &(open, high, low, close))| Bar {
                time: i as i64 * 3600,
                open,
                high,
                low,
                close,
                volume: 100.0,
            })
            .collect();
        let b = crate::rules::flow::blocks(&bars, 2, true, 120)
            .into_iter()
            .find(|b| b.bullish)
            .expect("a bullish block");
        bars.push(Bar {
            time: 12 * 3600,
            open: 105.0,
            high: 105.1,
            low: b.top + 0.3,
            close: b.top + 0.4,
            volume: 100.0,
        });
        (bars, b)
    }
    /// The story with a last candle that dips into the block and closes at `close`.
    fn into_block(close: f64) -> (Vec<Bar>, crate::rules::flow::Block) {
        let (mut bars, b) = zone_story();
        let open = b.top + 0.4;
        bars.push(Bar {
            time: 13 * 3600,
            open,
            high: open.max(close) + 0.1,
            low: b.top - 0.2,
            close,
            volume: 100.0,
        });
        (bars, b)
    }
    fn plan(
        rule: &WithTrade,
        side: Side,
        legs: &[Leg],
        bid: f64,
        bars: Option<&[Bar]>,
    ) -> Result<Add, String> {
        let b = Basket {
            side,
            legs,
            roots: 1,
            risk: 5.0,
            risk_cash: 5.0 * legs[0].volume,
        };
        rule.plan_add_on(&SymbolSpec::xauusd(), &b, 0.0, bid, bid + 0.2, bars)
    }

    #[test]
    fn a_zone_add_fires_only_after_a_reaction_and_keeps_the_basket_at_breakeven() {
        let rule = WithTrade::zone();
        let (_, b) = zone_story();
        let root = legs(&[(95.0, 0.1)]);
        let bid = b.top + 0.9;
        // Back out of the block the trade's way: an add, every stop where the basket can't lose.
        let (reacted, _) = into_block(b.top + 0.8);
        let add = plan(&rule, Side::Buy, &root, bid, Some(&reacted)).expect("reacted at the zone");
        let mut all = root.clone();
        all.push(Leg {
            entry: add.fill,
            volume: add.volume,
        });
        assert!(basket_net(Side::Buy, &all, add.stop) >= -1e-9, "{add:?}");
        assert!(add.stop < bid);
        // Into the block and closing inside it, down: no reaction yet.
        let (inside, _) = into_block((b.top + b.bottom) / 2.0);
        assert_eq!(
            plan(&rule, Side::Buy, &root, bid, Some(&inside)).unwrap_err(),
            "not due"
        );
        // Only the pullback, not into the block: nothing.
        let (story, _) = zone_story();
        assert_eq!(
            plan(&rule, Side::Buy, &root, bid, Some(&story)).unwrap_err(),
            "not due"
        );
        // No candles: no zone add (never a step add instead).
        assert_eq!(
            plan(&rule, Side::Buy, &root, bid + 50.0, None).unwrap_err(),
            "no closed candles"
        );
        // The same zone never fires twice: after the add its fill is the last, beyond the block.
        assert_eq!(
            plan(&rule, Side::Buy, &all, bid, Some(&reacted)).unwrap_err(),
            "not due"
        );
    }

    #[test]
    fn a_zone_add_is_never_against_the_trade_or_before_profit_and_respects_max_adds() {
        let rule = WithTrade::zone();
        let (_, b) = zone_story();
        let (reacted, _) = into_block(b.top + 0.8);
        let bid = b.top + 0.9;
        // A short in profit sees a demand block: not its side.
        assert_eq!(
            plan(
                &rule,
                Side::Sell,
                &legs(&[(115.0, 0.1)]),
                bid,
                Some(&reacted)
            )
            .unwrap_err(),
            "not due"
        );
        // A buy still under water: nothing.
        assert_eq!(
            plan(
                &rule,
                Side::Buy,
                &legs(&[(bid + 1.0, 0.1)]),
                bid,
                Some(&reacted)
            )
            .unwrap_err(),
            "not in profit"
        );
        // A block below the last fill is behind the trade, not the next zone.
        assert_eq!(
            plan(
                &rule,
                Side::Buy,
                &legs(&[(95.0, 0.1), (b.top + 0.5, 0.1)]),
                bid,
                Some(&reacted)
            )
            .unwrap_err(),
            "not due"
        );
        // max_adds is the cap.
        let one = WithTrade {
            max_adds: 1,
            ..WithTrade::zone()
        };
        assert_eq!(
            plan(
                &one,
                Side::Buy,
                &legs(&[(90.0, 0.1), (94.0, 0.1)]),
                bid,
                Some(&reacted)
            )
            .unwrap_err(),
            "max adds reached"
        );
        // A lock that cannot be held where price is: refused.
        let greedy = WithTrade {
            lock_r: Some(3.0),
            ..WithTrade::zone()
        };
        let why = plan(
            &greedy,
            Side::Buy,
            &legs(&[(95.0, 0.1)]),
            bid,
            Some(&reacted),
        )
        .unwrap_err();
        assert!(why.contains("at or through the price"), "{why}");
    }

    #[test]
    fn zone_adds_are_always_locked_and_old_settings_still_read_as_steps() {
        assert_eq!(WithTrade::zone().lock(), Some(0.0));
        assert!(WithTrade::zone().validate().is_ok());
        let unlocked = WithTrade {
            at: AddAt::Zone,
            lock_r: None,
            ..WithTrade::default()
        };
        assert!(
            unlocked.validate().is_err(),
            "a zone add without a lock is refused"
        );
        assert_eq!(unlocked.lock(), Some(0.0), "and never runs unlocked");
        assert_eq!(
            WithTrade::default().lock(),
            Some(0.0),
            "step adds are locked at break-even too (owner, 22 Nov)"
        );
        // Older settings, with no `at`: steps, as always, and written back the same.
        let old: WithTrade = serde_json::from_str(
            r#"{"step_r":1.5,"max_adds":3,"require_protected":true,"lock_r":0.5}"#,
        )
        .unwrap();
        assert_eq!(old.at, AddAt::Step);
        assert_eq!((old.step_r, old.max_adds, old.lock_r), (1.5, 3, Some(0.5)));
        assert!(
            !serde_json::to_string(&WithTrade::default())
                .unwrap()
                .contains("\"at\"")
        );
        let zone = serde_json::to_string(&WithTrade::zone()).unwrap();
        assert!(zone.contains("\"at\":\"zone\""), "{zone}");
        assert_eq!(
            serde_json::from_str::<WithTrade>(&zone).unwrap(),
            WithTrade::zone()
        );
        let exits: crate::rules::exits::StrategyExits =
            serde_json::from_str(r#"{"pyramid":{"step_r":1.0,"max_adds":2}}"#).unwrap();
        assert_eq!(exits.pyramid.unwrap().at, AddAt::Step);
    }
}
