//! What would have happened if we had traded a channel.
//!
//! The point of this is not a number to be proud of. It is to choose, per
//! channel, the handful of settings that decide everything — where the stop
//! goes when they do not say, when the basket goes risk-free, how tightly it
//! trails — using what the channel actually did rather than what its owner
//! says it does.
//!
//! Three rules keep it honest:
//!
//!   * a basket is one trade, so its result is the basket's, not each leg's;
//!   * follow-up messages are replayed in order, because these channels manage
//!     trades all day and a backtest that ignores that is testing a different
//!     strategy from the one we would run;
//!   * within a bar, the stop is checked before the target. A minute bar that
//!     touches both tells us nothing about which came first, and assuming the
//!     good one is how a backtest lies.

use std::path::Path;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::model::{Side, SymbolSpec};

use super::parse::{Action, InContext, Intent, read};
use super::{ChannelConfig, basket, take_profit};

/// One minute of price.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
}

/// A message from an export, in the order it was posted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    /// Unix seconds.
    pub at: i64,
    #[serde(default)]
    pub reply_to: Option<i64>,
    pub text: String,
    /// The forum topic it was posted in, where the export gives one ("topic"):
    /// a post at the top of a topic replies to the topic, which is no reply,
    /// and it means that topic's trades. None outside a forum.
    #[serde(default)]
    pub topic: Option<i64>,
    /// When it was last edited, unix seconds, where the export says
    /// ("edit_date"): the text is the edited one, which nobody could have
    /// traded at the time it was posted.
    #[serde(default)]
    pub edited: Option<i64>,
}

/// What became of one basket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trade {
    /// The message that opened it.
    #[serde(default)]
    pub message_id: i64,
    pub opened_at: i64,
    pub closed_at: i64,
    pub side: Side,
    /// Weighted average entry of the legs that actually filled.
    pub entry: f64,
    pub exit: f64,
    pub legs: usize,
    /// Every filled leg's lots over the first leg's, so a basket of 0.01 and
    /// two 0.02 counts five units: results follow the money, not the leg count.
    #[serde(default)]
    pub units: f64,
    /// The basket's result in pips, weighted by leg size — the number that is
    /// comparable across channels and instruments.
    pub pips: f64,
    pub reason: Exit,
    /// The lowest the whole basket stood while open, banked shares included,
    /// in pips of the first leg's lots: what the account had to carry.
    #[serde(default)]
    pub worst: f64,
    /// Whose call it was (`Draft::source`), the call's own when it was taken
    /// again on the trader's word ("Re enter"). None for a channel with one
    /// trader.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The stop the call gave, before any rule capped it; the call's own for
    /// a trade taken again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Exit {
    Stop,
    Target,
    /// The stop that had been moved to breakeven or trailed behind price.
    Trail,
    /// The channel said to close it.
    Told,
    /// Still open when the history ran out; counted at the last price so a
    /// strategy cannot flatter itself by never closing a loser.
    Ran,
}

/// How a channel's settings performed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Result_ {
    pub trades: usize,
    pub wins: usize,
    pub pips: f64,
    pub won_pips: f64,
    pub lost_pips: f64,
    /// Worst peak-to-trough run in pips, in the order the trades happened.
    pub drawdown: f64,
    pub stopped: usize,
    pub targeted: usize,
    pub trailed: usize,
}

impl Result_ {
    pub fn win_rate(&self) -> f64 {
        if self.trades == 0 {
            0.0
        } else {
            self.wins as f64 * 100.0 / self.trades as f64
        }
    }

    /// Won over lost. Above 1 is a profitable channel; below 1 is not.
    pub fn profit_factor(&self) -> f64 {
        if self.lost_pips.abs() < f64::EPSILON {
            if self.won_pips > 0.0 {
                f64::INFINITY
            } else {
                0.0
            }
        } else {
            self.won_pips / self.lost_pips.abs()
        }
    }

    pub fn average(&self) -> f64 {
        if self.trades == 0 {
            0.0
        } else {
            self.pips / self.trades as f64
        }
    }
}

/// Bootstrap confidence interval (95% by default) over a sample of trade outcomes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfidenceInterval {
    pub low: f64,
    pub median: f64,
    pub high: f64,
    pub samples: usize,
}

/// Deterministic bootstrap 95% confidence interval for the sum of `values`.
pub fn bootstrap_sum_ci(values: &[f64], samples: usize, seed: u64) -> Option<ConfidenceInterval> {
    if values.len() < 2 || samples < 20 {
        return None;
    }
    let n = values.len();
    let mut state = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut totals = Vec::with_capacity(samples);
    for _ in 0..samples {
        let mut sum = 0.0;
        for _ in 0..n {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^= z >> 31;
            sum += values[(z as usize) % n];
        }
        totals.push(sum);
    }
    totals.sort_by(|a, b| a.total_cmp(b));
    let lo_idx = ((samples as f64) * 0.025).floor() as usize;
    let hi_idx = (((samples as f64) * 0.975).ceil() as usize).min(samples - 1);
    Some(ConfidenceInterval {
        low: totals[lo_idx],
        median: totals[samples / 2],
        high: totals[hi_idx],
        samples,
    })
}

/// 95% bootstrap confidence interval for total pips across a slice of replayed trades.
pub fn trades_pips_ci(trades: &[Trade]) -> Option<ConfidenceInterval> {
    let pips: Vec<f64> = trades.iter().map(|t| t.pips).collect();
    bootstrap_sum_ci(&pips, 1_000, 0x51a7_c0de)
}

pub fn summarise(trades: &[Trade]) -> Result_ {
    let mut r = Result_::default();
    let mut peak = 0.0;
    let mut running = 0.0;
    for t in trades {
        r.trades += 1;
        r.pips += t.pips;
        running += t.pips;
        peak = f64::max(peak, running);
        r.drawdown = f64::max(r.drawdown, peak - running);
        if t.pips > 0.0 {
            r.wins += 1;
            r.won_pips += t.pips;
        } else {
            r.lost_pips += t.pips;
        }
        match t.reason {
            Exit::Stop => r.stopped += 1,
            Exit::Target => r.targeted += 1,
            Exit::Trail => r.trailed += 1,
            _ => {}
        }
    }
    r
}

/// A basket being carried through the replay.
/// Kept in step with the live engine's buffer, so a backtest is not measuring
/// a stop the desk would never have placed.
const CLOSURE_BUFFER_PIPS: f64 = 50.0;

/// The account every plan is sized on. Nominal: results are in pips, in units
/// of a basket's first leg, so only the ratios between legs matter, and live
/// sizes a relayer from what is left of the same budget.
const EQUITY: f64 = 100_000.0;

struct Live {
    opened_at: i64,
    /// The price when it was posted.
    posted_at: f64,
    message_id: i64,
    side: Side,
    /// Entries not yet filled, with the volume each would take.
    resting: Vec<(f64, f64)>,
    /// The first leg's lots, the unit every other leg is measured in.
    unit: f64,
    legs: Vec<basket::Leg>,
    stop: f64,
    /// A stop the channel stated as a candle closure. The bar has to close
    /// through it; trading through it and coming back is not a stop.
    closure: Option<f64>,
    targets: Vec<f64>,
    risk_free: bool,
    /// The call's lowest and highest price, and when breakeven last went to
    /// its limit (unix seconds), as live keeps them.
    zone: Option<[f64; 2]>,
    limit_at: Option<i64>,
    /// Layers already closed at their own targets: pips in units of the
    /// first leg's lots, the units, and how many.
    banked: (f64, f64, usize),
    /// The lowest `open_result` seen, as `Trade::worst`.
    worst: f64,
    /// The quick target (`replay_quick_target_pips`), once the first leg
    /// has filled and there is an entry to measure it from.
    quick: Option<f64>,
    /// The trail the channel asked for on this trade, as live keeps it.
    trail: Option<f64>,
    /// When the channel said to close it, unix seconds.
    close_at: Option<i64>,
    /// Placed from a bare call on the default stop, as live marks it.
    bare: bool,
    /// When the unfilled entries are pulled, unix seconds.
    pending_until: Option<i64>,
    /// How far it has got through the channel's take-profit plan, as live
    /// keeps it.
    plan: take_profit::Progress,
    /// The take-profit the broker holds on every leg. Set from the targets
    /// as live places it, set again whenever the targets change, and pushed
    /// a step further out as the trail moves the stop, as live pushes it.
    tp: f64,
    /// The next leg's ticket. Tickets are only labels here, but they are
    /// never reused, so the take-profit plan can tell a leg that filled later
    /// from one it has already counted, as live tells them by broker ticket.
    next_ticket: i64,
    /// Every order placed for it, filled, resting or pulled: live counts its
    /// tickets against the channel's layer limit the same way.
    placed: usize,
    /// Which basket this is: the two sides of one post share a message.
    key: usize,
    /// The other side of a post that offered both, by key.
    pair: Option<usize>,
    /// The forum topic its call was posted in, as live keeps it.
    topic: Option<i64>,
    /// The channel's settings with its trader's `source_rules` laid over
    /// them, as live manages the basket by them.
    cfg: Rc<ChannelConfig>,
    /// Whose call it was and the stop the call gave (see `Trade`).
    source: Option<String>,
    call_stop: Option<f64>,
    /// Every fill so far, price times volume and volume, so a basket whose
    /// legs were all banked at their targets still reports where it got in.
    fills: (f64, f64),
}

impl Live {
    fn filled(&self) -> bool {
        !self.legs.is_empty()
    }
    fn entry(&self) -> f64 {
        basket::breakeven(&self.legs)
    }
    /// A leg fills: at `entry`, on the basket's stop. The first fill sets
    /// the quick target, if the replay asks for one.
    fn fill(&mut self, entry: f64, volume: f64, cfg: &ChannelConfig, pip: f64) {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        let stop = self.stop;
        self.legs.push(basket::Leg {
            ticket,
            entry,
            volume,
            stop,
        });
        self.fills.0 += entry * volume;
        self.fills.1 += volume;
        if self.quick.is_none() && cfg.replay_quick_target_pips > 0.0 {
            self.quick = Some(entry + self.side.sign() * cfg.replay_quick_target_pips * pip);
            let targets = self.targets.clone();
            self.set_targets(targets, cfg);
        }
    }
    /// The stop moves, on every filled leg with it, as live modifies each
    /// position. Resting layers take it when they fill.
    fn set_stop(&mut self, price: f64) {
        self.stop = price;
        for leg in self.legs.iter_mut() {
            leg.stop = price;
        }
    }
    /// A stop moved while the trade is on: the broker takes none nearer the
    /// market than its minimum distance, so it goes as near as allowed, and
    /// not at all if that would loosen the stop it has.
    fn move_stop(&mut self, price: f64, market: f64, spec: &SymbolSpec) {
        let (sign, min) = (self.side.sign(), spec.min_stop_distance());
        if min <= 0.0 || !self.filled() || (market - price) * sign >= min {
            return self.set_stop(price);
        }
        let nearest = spec.round_price(market - sign * min);
        if self.stop <= 0.0 || (nearest - self.stop) * sign > 0.0 {
            self.set_stop(nearest);
        }
    }
    /// New targets, and the broker's take-profit chosen from them again, as
    /// live's `set_basket_targets` puts it on every leg.
    fn set_targets(&mut self, mut targets: Vec<f64>, cfg: &ChannelConfig) {
        if let Some(quick) = self.quick {
            let sign = self.side.sign();
            targets.retain(|t| (t - quick) * sign > 0.0);
            targets.insert(0, quick);
        }
        self.tp = take_profit::broker_target(&targets, cfg);
        self.targets = targets;
    }
    /// Close `amount` lots of leg `i` at `at` and bank them. A leg closed to
    /// nothing leaves the basket.
    fn bank(&mut self, i: usize, amount: f64, at: f64, pip: f64) {
        let unit = self.unit.max(1e-9);
        let leg = &mut self.legs[i];
        self.banked.0 += (at - leg.entry) * self.side.sign() / pip * amount / unit;
        self.banked.1 += amount / unit;
        leg.volume -= amount;
    }
    /// Banked and open together at `price`, in pips of the first leg's lots.
    fn open_result(&self, price: f64, pip: f64) -> f64 {
        let unit = self.unit.max(1e-9);
        self.banked.0
            + self
                .legs
                .iter()
                .map(|l| (price - l.entry) * self.side.sign() / pip * l.volume / unit)
                .sum::<f64>()
    }
    fn drop_closed_legs(&mut self) {
        let before = self.legs.len();
        self.legs.retain(|l| l.volume > 1e-9);
        self.banked.2 += before - self.legs.len();
    }
}

/// A plan at `replay_first_lot`: legs from `offset` on take the channel's
/// layer weights, rounded to the broker's step as live rounds them.
fn at_lot(
    mut plan: super::Plan,
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
    offset: usize,
) -> super::Plan {
    let lot = cfg.replay_first_lot;
    if !(lot > 0.0) {
        return plan;
    }
    for (i, leg) in plan.legs.iter_mut().enumerate() {
        let weight = cfg
            .layer_weights
            .get(i + offset)
            .copied()
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(1.0);
        leg.volume = crate::execution::floor_volume(lot * weight, spec).max(spec.volume_min);
    }
    plan
}

/// The open basket a message is about, as live finds it: a reply names its
/// trade, through whatever replies it replies to; otherwise the channel's
/// only open trade, and none when it has several. `refs` is every message
/// that opened or added to a basket, by the basket's opening message.
fn target(
    live: &[Live],
    m: &Message,
    parents: &std::collections::HashMap<i64, Option<i64>>,
    refs: &std::collections::HashMap<i64, usize>,
) -> Option<usize> {
    if let Some(reply) = m.reply_to {
        let mut cursor = reply;
        for _ in 0..16 {
            if let Some(opened) = refs.get(&cursor) {
                // A trade already over is still the one it names.
                return live.iter().position(|b| b.key == *opened);
            }
            cursor = parents.get(&cursor).copied().flatten()?;
        }
        return None;
    }
    // A post at the top of a forum topic means that topic's one trade.
    if let Some(topic) = m.topic {
        let here: Vec<usize> = (0..live.len())
            .filter(|i| live[*i].topic == Some(topic))
            .collect();
        let ideas = here
            .iter()
            .enumerate()
            .filter(|(n, i)| {
                !live[**i]
                    .pair
                    .is_some_and(|p| here[..*n].iter().any(|j| live[*j].key == p))
            })
            .count();
        return (ideas == 1).then(|| *here.last().unwrap());
    }
    (ideas(live) == 1).then(|| live.len() - 1)
}

/// How many trades the channel has on, as live counts them: the two sides of
/// a post that offered both are one, until one fills and the other goes.
fn ideas(live: &[Live]) -> usize {
    live.iter()
        .enumerate()
        .filter(|(i, b)| {
            !b.pair
                .is_some_and(|p| live[..*i].iter().any(|x| x.key == p))
        })
        .count()
}

/// Whether `plan` is the full block of an open bare call on its side, placed
/// in the last 15 minutes: that call completed, not a new trade.
fn completes_a_bare_call(
    live: &[Live],
    plan: &super::Plan,
    now: i64,
    pip: f64,
    market: f64,
) -> bool {
    live.iter().any(|b| {
        b.bare
            && b.side == plan.side
            && now - b.opened_at <= 15 * 60
            && b.legs
                .iter()
                .map(|l| l.entry)
                .chain(b.resting.iter().map(|r| r.0))
                .any(|e| plan.completes_bare(e, pip, market))
    })
}

/// Open one side of a call as live does: the full block of the channel's
/// bare call on that side completes it; anything else is a new basket.
/// Returns its key.
#[allow(clippy::too_many_arguments)]
fn open_side<Q: Quote>(
    live: &mut Vec<Live>,
    plan: &super::Plan,
    m: &Message,
    reference: f64,
    q: &Q,
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
    replacement: bool,
    next_key: &mut usize,
) -> usize {
    let (now, pip) = (q.time(), spec.pip_size());
    let bare = live
        .iter()
        .rposition(|b| completes_a_bare_call(std::slice::from_ref(b), plan, now, pip, q.mid()));
    if let Some(idx) = bare.filter(|_| !replacement) {
        let b = &mut live[idx];
        if !plan.stop_assumed {
            b.set_stop(plan.stop);
        }
        if !plan.targets.is_empty() {
            b.set_targets(plan.targets.clone(), cfg);
        }
        let held: Vec<f64> = b
            .legs
            .iter()
            .map(|l| l.entry)
            .chain(b.resting.iter().map(|r| r.0))
            .collect();
        // As live: the block's other entries at the block's own sizes.
        for leg in plan
            .legs
            .iter()
            .filter(|l| l.entry > 0.0 && !held.iter().any(|h| (h - l.entry).abs() <= 2.0 * pip))
        {
            b.resting.push((leg.entry, leg.volume));
            b.placed += 1;
        }
        b.bare = false;
        b.zone = plan.zone.or(b.zone);
        return b.key;
    }
    // Equity is nominal here: every basket is measured in pips, so sizing
    // cannot flatter one channel over another.
    let unit = plan
        .legs
        .first()
        .map(|l| l.volume)
        .filter(|v| *v > 0.0)
        .unwrap_or(0.01);
    let key = *next_key;
    *next_key += 1;
    let mut b = Live {
        opened_at: now,
        posted_at: reference,
        message_id: m.id,
        side: plan.side,
        unit,
        resting: Vec::new(),
        legs: Vec::new(),
        stop: plan.stop,
        closure: None,
        targets: plan.targets.clone(),
        risk_free: false,
        zone: plan.zone,
        limit_at: None,
        banked: (0.0, 0.0, 0),
        worst: 0.0,
        quick: None,
        trail: None,
        close_at: None,
        bare: plan.stop_assumed,
        pending_until: None,
        plan: take_profit::Progress::default(),
        tp: take_profit::broker_target(&plan.targets, cfg),
        next_ticket: 0,
        placed: plan.legs.len(),
        key,
        pair: None,
        topic: m.topic,
        cfg: Rc::new(cfg.clone()),
        source: plan.source.clone(),
        call_stop: None,
        fills: (0.0, 0.0),
    };
    for leg in &plan.legs {
        if leg.entry <= 0.0 {
            b.fill(q.entry_last(plan.side), leg.volume, cfg, pip);
        } else {
            b.resting.push((leg.entry, leg.volume));
        }
    }
    live.push(b);
    key
}

/// A moment of price the replay steps through: a minute bar, or one tick.
///
/// A position leaves on the far side of the spread and a pending order fills
/// on the near side: a buy exits on the bid and fills on the ask, a sell the
/// other way round. A bar has no spread and no order inside it, so it can only
/// say how far price went; a tick says exactly where it was.
pub trait Quote {
    /// Unix seconds.
    fn time(&self) -> i64;
    /// The price the market was at, for reading a message's shorthand.
    fn mid(&self) -> f64;
    /// The worst price a position on this side could have been closed at.
    fn exit_worst(&self, side: Side) -> f64;
    /// The best price a position on this side could have been closed at.
    fn exit_best(&self, side: Side) -> f64;
    /// Where a position on this side could be closed at the end of the step.
    fn exit_last(&self, side: Side) -> f64;
    /// The best price an order on this side could have filled at.
    fn entry_best(&self, side: Side) -> f64;
    /// Where a market order on this side fills at the end of the step.
    fn entry_last(&self, side: Side) -> f64;
    /// What a stop at `level` actually fills at once triggered. A bar cannot
    /// say how far past it price gapped, so it fills at the level; a tick
    /// fills where the market is.
    fn stop_fill(&self, side: Side, level: f64) -> f64;
    /// What a close the desk sends once price reaches `level` fills at. A bar
    /// passed through the level; a tick is where the market is.
    fn desk_fill(&self, _side: Side, level: f64) -> f64 {
        level
    }
}

impl Quote for Bar {
    fn time(&self) -> i64 {
        self.time
    }
    fn mid(&self) -> f64 {
        self.close
    }
    fn exit_worst(&self, side: Side) -> f64 {
        if side == Side::Buy {
            self.low
        } else {
            self.high
        }
    }
    fn exit_best(&self, side: Side) -> f64 {
        if side == Side::Buy {
            self.high
        } else {
            self.low
        }
    }
    fn exit_last(&self, _: Side) -> f64 {
        self.close
    }
    fn entry_best(&self, side: Side) -> f64 {
        if side == Side::Buy {
            self.low
        } else {
            self.high
        }
    }
    fn entry_last(&self, _: Side) -> f64 {
        self.close
    }
    fn stop_fill(&self, _: Side, level: f64) -> f64 {
        level
    }
}

/// One broker tick, prices in points so months of gold fit in memory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    pub ms: i64,
    pub bid: u32,
    pub ask: u32,
}

/// Ticks with the point size needed to read them back as prices.
pub struct Ticks<'a> {
    pub ticks: &'a [Tick],
    pub point: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct PricedTick {
    time: i64,
    bid: f64,
    ask: f64,
}

impl Quote for PricedTick {
    fn time(&self) -> i64 {
        self.time
    }
    fn mid(&self) -> f64 {
        (self.bid + self.ask) / 2.0
    }
    fn exit_worst(&self, side: Side) -> f64 {
        self.exit_last(side)
    }
    fn exit_best(&self, side: Side) -> f64 {
        self.exit_last(side)
    }
    fn exit_last(&self, side: Side) -> f64 {
        if side == Side::Buy {
            self.bid
        } else {
            self.ask
        }
    }
    fn entry_best(&self, side: Side) -> f64 {
        self.entry_last(side)
    }
    fn entry_last(&self, side: Side) -> f64 {
        if side == Side::Buy {
            self.ask
        } else {
            self.bid
        }
    }
    fn stop_fill(&self, side: Side, _: f64) -> f64 {
        self.exit_last(side)
    }
    fn desk_fill(&self, side: Side, _: f64) -> f64 {
        self.exit_last(side)
    }
}

/// Anything the replay can step through in time order.
pub trait Series {
    type Q: Quote;
    fn count(&self) -> usize;
    fn at(&self, i: usize) -> Self::Q;
    /// The first index at or after `time`, so idle stretches are skipped.
    fn seek(&self, time: i64) -> usize;
}

impl Series for [Bar] {
    type Q = Bar;
    fn count(&self) -> usize {
        self.len()
    }
    fn at(&self, i: usize) -> Bar {
        self[i]
    }
    fn seek(&self, time: i64) -> usize {
        self.partition_point(|b| b.time < time)
    }
}

impl Series for Ticks<'_> {
    type Q = PricedTick;
    fn count(&self) -> usize {
        self.ticks.len()
    }
    fn at(&self, i: usize) -> PricedTick {
        let t = self.ticks[i];
        PricedTick {
            time: t.ms / 1000,
            bid: t.bid as f64 * self.point,
            ask: t.ask as f64 * self.point,
        }
    }
    fn seek(&self, time: i64) -> usize {
        self.ticks.partition_point(|t| t.ms / 1000 < time)
    }
}

/// Broker ticks from a `time_msc_utc,bid,ask,...` export, from `from_ms` on.
///
/// The CSV is gigabytes, so the first read writes a 16-byte-per-tick binary
/// copy beside it and every later read uses that.
pub fn read_ticks(path: &Path, point: f64, from_ms: i64) -> std::io::Result<Vec<Tick>> {
    use std::io::{BufRead, BufReader, BufWriter, Read, Write};
    let cache = path.with_extension("ticks.bin");
    if !cache.exists() {
        let mut out = BufWriter::new(std::fs::File::create(&cache)?);
        for line in BufReader::new(std::fs::File::open(path)?).lines().skip(1) {
            let line = line?;
            let mut f = line.split(',');
            let (Some(ms), Some(bid), Some(ask)) = (f.next(), f.next(), f.next()) else {
                continue;
            };
            let (Ok(ms), Ok(bid), Ok(ask)) =
                (ms.parse::<i64>(), bid.parse::<f64>(), ask.parse::<f64>())
            else {
                continue;
            };
            if bid <= 0.0 || ask <= 0.0 {
                continue;
            }
            out.write_all(&ms.to_le_bytes())?;
            out.write_all(&((bid / point).round() as u32).to_le_bytes())?;
            out.write_all(&((ask / point).round() as u32).to_le_bytes())?;
        }
        out.flush()?;
    }
    let mut ticks = Vec::new();
    let mut r = BufReader::with_capacity(1 << 20, std::fs::File::open(&cache)?);
    let mut rec = [0u8; 16];
    while r.read_exact(&mut rec).is_ok() {
        let ms = i64::from_le_bytes(rec[0..8].try_into().unwrap());
        if ms < from_ms {
            continue;
        }
        let bid = u32::from_le_bytes(rec[8..12].try_into().unwrap());
        let ask = u32::from_le_bytes(rec[12..16].try_into().unwrap());
        ticks.push(Tick { ms, bid, ask });
    }
    Ok(ticks)
}

/// Ticks from several exports ("old.csv,new.csv"), in time order, with the
/// overlap where one export ends and the next begins read once.
pub fn read_tick_files(paths: &str, point: f64, from_ms: i64) -> std::io::Result<Vec<Tick>> {
    let mut all = Vec::new();
    for p in paths.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        all.extend(read_ticks(Path::new(p), point, from_ms)?);
    }
    all.sort_by_key(|t| t.ms);
    all.dedup();
    Ok(all)
}

/// What a real account pays that an ideal replay does not. The default is
/// the ideal one: nothing charged, every post acted on the instant it lands.
/// The broker's minimum stop distance is not here: it is the symbol's
/// (`SymbolSpec::stops_level_points`), and a stop moved nearer the market
/// than that goes as near as the broker allows.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Costs {
    /// Seconds between a post and the desk acting on it (live: 0.2 to 30).
    pub delay_secs: i64,
    /// Account currency per lot, each side.
    pub commission_per_lot_per_side: f64,
    /// A call edited later than this many seconds after it was posted is not
    /// taken: its text is not what was on the screen at the time.
    pub drop_edited_after_secs: Option<i64>,
}

impl Costs {
    /// The defaults for a replay that is to be believed: two seconds to act,
    /// 3.50 a lot each side, calls edited more than an hour later left out.
    pub fn realistic() -> Self {
        Self {
            delay_secs: 2,
            commission_per_lot_per_side: 3.5,
            drop_edited_after_secs: Some(3600),
        }
    }

    /// The round-trip commission in pips of one unit of lots.
    fn commission_pips(&self, spec: &SymbolSpec) -> f64 {
        let per_pip = spec.contract_size * spec.pip_size();
        if per_pip > 0.0 {
            2.0 * self.commission_per_lot_per_side / per_pip
        } else {
            0.0
        }
    }

    fn edited_late(&self, m: &Message) -> bool {
        self.drop_edited_after_secs
            .is_some_and(|s| m.edited.is_some_and(|e| e - m.at > s))
    }
}

/// Replay one channel against minute bars.
pub fn replay(
    messages: &[Message],
    bars: &[Bar],
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
) -> Vec<Trade> {
    replay_on(messages, bars, cfg, spec)
}

/// Replay one channel against any price series.
///
/// The series must be ascending and cover the messages; anything posted
/// outside it is skipped rather than guessed at.
///
/// As live (`Engine::route_topic`), each forum topic is a channel of its
/// own: its own cap of baskets, its own trades to manage, its own context.
/// A topic's channel is `cfg` under the topic's key, so the caller's rules
/// still apply; a group's posts outside any topic stay on the group.
pub fn replay_on<S: Series + ?Sized>(
    messages: &[Message],
    prices: &S,
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
) -> Vec<Trade> {
    replay_with(messages, prices, cfg, spec, &Costs::default())
}

/// `replay_on`, with what a real account pays (`Costs`).
pub fn replay_with<S: Series + ?Sized>(
    messages: &[Message],
    prices: &S,
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
    costs: &Costs,
) -> Vec<Trade> {
    let fee = costs.commission_pips(spec);
    let mut trades = replay_topics(messages, prices, cfg, spec, costs);
    for t in trades.iter_mut() {
        t.pips -= fee;
    }
    trades
}

fn replay_topics<S: Series + ?Sized>(
    messages: &[Message],
    prices: &S,
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
    costs: &Costs,
) -> Vec<Trade> {
    let key = |m: &Message| super::topics::channel_key(cfg.id, m.topic);
    let mut keys: Vec<i64> = Vec::new();
    for m in messages {
        if !keys.contains(&key(m)) {
            keys.push(key(m));
        }
    }
    if keys.iter().all(|k| *k == cfg.id) {
        return replay_channel(messages, prices, cfg, spec, costs);
    }
    let mut trades: Vec<Trade> = keys
        .into_iter()
        .flat_map(|k| {
            let mine: Vec<Message> = messages.iter().filter(|m| key(m) == k).cloned().collect();
            let topic = ChannelConfig {
                id: k,
                ..cfg.clone()
            };
            replay_channel(&mine, prices, &topic, spec, costs)
        })
        .collect();
    trades.sort_by_key(|t| (t.opened_at, t.message_id));
    trades
}

/// Replay one channel, or one forum topic as its own channel.
fn replay_channel<S: Series + ?Sized>(
    messages: &[Message],
    prices: &S,
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
    costs: &Costs,
) -> Vec<Trade> {
    use std::collections::HashMap;
    let pip = spec.pip_size();
    let mut trades: Vec<Trade> = Vec::new();
    let mut live: Vec<Live> = Vec::new();
    // The channel's latest call, for "same level": in a forum, each topic's.
    let mut last_call: HashMap<Option<i64>, super::parse::Draft> = HashMap::new();
    // Every call read, by its message, for "Re enter" under one.
    let mut calls: HashMap<i64, super::parse::Draft> = HashMap::new();
    // Who made the call each basket's trades came from, by message, for the
    // traders' cool-off after losses.
    let mut source_of: HashMap<i64, Option<String>> = HashMap::new();
    // The channel's settings for each trader, his rules laid over them.
    let mut for_source: HashMap<Option<String>, ChannelConfig> = HashMap::new();
    let mut rules = |source: &Option<String>| -> ChannelConfig {
        for_source
            .entry(source.clone())
            .or_insert_with(|| cfg.for_source(source.as_deref()))
            .clone()
    };
    // Who replies to whom, and which messages opened or added to a basket, so
    // a reply finds its trade the way live finds it.
    let parents: HashMap<i64, Option<i64>> = messages.iter().map(|m| (m.id, m.reply_to)).collect();
    let mut refs: HashMap<i64, usize> = HashMap::new();
    let mut next_key = 0usize;
    // What the channel has said that carries over, as live keeps it.
    let mut context = super::parse::Context::default();
    let mut msg = 0usize;
    let mut i = 0usize;

    while i < prices.count() {
        // Nothing open and nothing new to read: jump to the next message.
        if live.is_empty() {
            let Some(next) = messages.get(msg) else { break };
            let j = prices.seek(next.at);
            if j > i {
                i = j;
                continue;
            }
        }
        let q = prices.at(i);
        let now = q.time();
        // Everything posted since the previous step, in order.
        // (after the time the desk takes to act on one).
        while msg < messages.len() && messages[msg].at + costs.delay_secs <= now {
            // As live: a post at the top of a forum topic answers no post.
            let forum_top;
            let m =
                if messages[msg].topic.is_some() && messages[msg].reply_to == messages[msg].topic {
                    forum_top = Message {
                        reply_to: None,
                        ..messages[msg].clone()
                    };
                    &forum_top
                } else {
                    &messages[msg]
                };
            msg += 1;
            // The reference is the price on the screen when it was posted,
            // which is how the shorthand these channels use gets read.
            let reference = if i > 0 {
                prices.at(i - 1).mid()
            } else {
                q.mid()
            };
            // As live: what the channel said before this message decides how
            // it reads -- a call it said not to take, or the block after
            // "change sell" as the new call.
            // In a forum each post is read by its topic's reader, as live.
            let reader_id = super::topics::channel_key(cfg.id, m.topic);
            let (text, replacement) = match super::parse::in_context(
                reader_id,
                &m.text,
                &cfg.dialect,
                &cfg.default_symbol,
                reference,
                m.at,
                &mut context,
            ) {
                InContext::Skip => continue,
                InContext::ReadAs { text, replaces } => (text, replaces),
                InContext::AsWritten => (m.text.clone(), super::parse::is_replacement(&m.text)),
            };
            // As live: a layer for the open trade is read before anything
            // else. "42 re" rests at 42; a bare "Relayer" fills now. One with
            // no trade it can name is refused, and read as nothing else.
            if let Some((entries, entry_is_range)) =
                super::parse::read_layer(reader_id, &text, &cfg.dialect, reference)
            {
                let idx = target(&live, m, &parents, &refs);
                // As live: the trader's own rules for the trade it adds to.
                let bcfg = idx.map(|i| live[i].cfg.clone());
                if let (Some(idx), Some(cfg)) = (
                    idx.filter(|_| bcfg.as_ref().is_some_and(|c| c.follow_management)),
                    bcfg.as_deref(),
                ) {
                    refs.insert(m.id, live[idx].key);
                    // As live: a relayer post with a stop and targets also sets the
                    // stop and targets, first.
                    if let Intent::Manage(actions) = read(
                        reader_id,
                        &text,
                        &cfg.dialect,
                        &cfg.default_symbol,
                        reference,
                    ) {
                        for a in actions {
                            match a {
                                Action::SetStop(p) => live[idx].set_stop(p),
                                Action::SetTargets(t) => live[idx].set_targets(t, cfg),
                                Action::StopPips(p)
                                    if live[idx].filled() && p.is_finite() && p > 0.0 =>
                                {
                                    let at = spec.round_price(
                                        live[idx].entry() - live[idx].side.sign() * p * pip,
                                    );
                                    live[idx].set_stop(at);
                                }
                                _ => {}
                            }
                        }
                    }
                    // As live: a channel set not to add relayer layers takes
                    // the message's stop and targets and nothing else.
                    let b = &mut live[idx];
                    if !cfg.accept_relayers || b.placed >= cfg.max_layers {
                        continue;
                    }
                    // As live: a layer already resting or filled is not added
                    // again, and one whose every layer is on adds nothing.
                    let held: Vec<f64> = b
                        .legs
                        .iter()
                        .map(|l| l.entry)
                        .chain(b.resting.iter().map(|r| r.0))
                        .collect();
                    let named = entries.len();
                    let entries: Vec<f64> = if entry_is_range {
                        entries
                    } else {
                        entries
                            .into_iter()
                            .filter(|e| !held.iter().any(|h| (h - e).abs() <= 2.0 * pip))
                            .collect()
                    };
                    if !entry_is_range && named > 0 && entries.is_empty() {
                        continue;
                    }
                    // As live: the new layers carry what is left of the
                    // basket's risk budget, on its stop and targets, sized by
                    // the same planner.
                    let used: f64 = b
                        .legs
                        .iter()
                        .map(|l| (l.entry, l.volume))
                        .chain(b.resting.iter().copied())
                        .filter_map(|(e, v)| {
                            crate::execution::loss_to_stop(spec, e, b.stop, v).ok()
                        })
                        .sum();
                    let budget = EQUITY * cfg.risk_pct / 100.0;
                    let mut layer_cfg = cfg.clone();
                    layer_cfg.max_layers = cfg.max_layers.saturating_sub(b.placed).max(1);
                    if budget > 0.0 {
                        layer_cfg.risk_pct = cfg.risk_pct * (1.0 - used / budget).max(0.0);
                    }
                    let draft = super::parse::Draft {
                        symbol: String::new(),
                        side: Some(b.side),
                        entries,
                        entry_is_range,
                        stop: Some(b.stop),
                        targets: b.targets.clone(),
                        size_multiple: 1.0,
                        ..Default::default()
                    };
                    let Ok(layers) =
                        super::plan(&draft, &layer_cfg, spec, EQUITY, reference, false)
                            .map(|p| at_lot(p, cfg, spec, b.placed))
                    else {
                        continue;
                    };
                    for leg in layers.legs {
                        b.placed += 1;
                        if leg.entry <= 0.0 {
                            let entry = q.entry_last(b.side);
                            b.fill(entry, leg.volume, cfg, pip);
                        } else {
                            b.resting.push((leg.entry, leg.volume));
                        }
                    }
                }
                continue;
            }
            let mut reentered: Option<i64> = None;
            let intent = match read(
                reader_id,
                &text,
                &cfg.dialect,
                &cfg.default_symbol,
                reference,
            ) {
                // As live: in a forum, "Re enter" under a call is that call
                // again, once its trade is over and while price has not gone
                // through its stop.
                Intent::Again if m.topic.is_some() && m.reply_to.is_some() => {
                    let mut cursor = m.reply_to;
                    let mut found = None;
                    for _ in 0..16 {
                        let Some(c) = cursor else { break };
                        if calls.contains_key(&c) {
                            found = Some(c);
                            break;
                        }
                        cursor = parents
                            .get(&c)
                            .copied()
                            .flatten()
                            .filter(|p| Some(*p) != m.topic);
                    }
                    let on = |id: i64| {
                        refs.get(&id)
                            .is_some_and(|k| live.iter().any(|b| b.key == *k))
                    };
                    match found
                        .filter(|id| !on(*id))
                        .map(|id| (id, calls[&id].clone()))
                    {
                        Some((id, d)) if super::reentry_valid(&d, q.mid()) => {
                            reentered = Some(id);
                            Intent::Open(d)
                        }
                        _ => Intent::None,
                    }
                }
                // While the last call's trade is still on, "still active" is a
                // reminder, not a second trade. In a forum, the topic's own.
                Intent::Again | Intent::AgainAt(_)
                    if !live.iter().all(|b| m.topic.is_some() && b.topic != m.topic) =>
                {
                    Intent::None
                }
                Intent::Again => last_call
                    .get(&m.topic)
                    .cloned()
                    .map_or(Intent::None, Intent::Open),
                Intent::AgainAt(p) => last_call
                    .get(&m.topic)
                    .map_or(Intent::None, |c| Intent::Open(super::parse::at_price(c, p))),
                other => other,
            };
            // A call rewritten long after it was posted was not this call then.
            let intent = if matches!(intent, Intent::Open(_)) && costs.edited_late(m) {
                Intent::None
            } else {
                intent
            };
            if let (Intent::Open(d), None) = (&intent, reentered) {
                last_call.insert(m.topic, d.clone());
                calls.insert(m.id, d.clone());
            }
            match intent {
                // As live: a call from a trader this channel does not follow.
                Intent::Open(draft) if !cfg.follows(&draft) => {}
                Intent::Open(draft) => {
                    // As live: a "move to" order replaces the channel's
                    // latest order if none of it has filled.
                    if replacement {
                        if let Some(last) = live.iter().rposition(|b| !b.filled()) {
                            if last + 1 == live.len() {
                                live.remove(last);
                            }
                        }
                    }
                    // As live: a channel that re-prices by posting again
                    // replaces its unfilled call on the same side.
                    if m.reply_to.is_none() && super::parse::reprices_dialect(&cfg.dialect) {
                        live.retain(|b| {
                            b.filled()
                                || Some(b.side) != draft.side
                                || (b.bare && now - b.opened_at <= 15 * 60)
                        });
                    }
                    // As live: a new post offering both sides replaces the
                    // channel's earlier one whose sides have not filled.
                    if draft.either.is_some() && m.reply_to.is_none() {
                        let filled: Vec<usize> =
                            live.iter().filter(|b| b.filled()).map(|b| b.key).collect();
                        live.retain(|b| {
                            b.pair.is_none()
                                || b.filled()
                                || b.pair.is_some_and(|p| filled.contains(&p))
                        });
                    }
                    // As live: a trader stepping away after losses, outside his
                    // active session, or past his daily trade limit.
                    if !cfg.hours_allow(now) {
                        continue;
                    }
                    if let Some(sr) = cfg.rules_for(draft.source.as_deref()) {
                        if let Some(rule) = sr.cool_off {
                            let mut results: Vec<(i64, bool)> = trades
                                .iter()
                                .filter(|t| {
                                    t.closed_at <= now
                                        && t.reason != Exit::Ran
                                        && source_of.get(&t.message_id).is_some_and(|s| {
                                            s.as_deref()
                                                .zip(draft.source.as_deref())
                                                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                                        })
                                })
                                .map(|t| (t.closed_at, t.pips < 0.0 && t.reason != Exit::Trail))
                                .collect();
                            results.sort_by_key(|r| r.0);
                            if super::source_rules::cooling_off(&results, &rule, now).is_some() {
                                continue;
                            }
                        }
                        if let Some(win) = sr.session {
                            if !super::source_rules::in_session(&win, now) {
                                continue;
                            }
                        }
                        if let Some(cap) = sr.max_trades_per_day {
                            let day_start = now.div_euclid(86_400) * 86_400;
                            let closed_today = trades
                                .iter()
                                .filter(|t| {
                                    t.opened_at >= day_start
                                        && source_of.get(&t.message_id).is_some_and(|s| {
                                            s.as_deref()
                                                .zip(draft.source.as_deref())
                                                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                                        })
                                })
                                .count();
                            let open_today = live
                                .iter()
                                .filter(|b| {
                                    b.opened_at >= day_start
                                        && b.source
                                            .as_deref()
                                            .zip(draft.source.as_deref())
                                            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                                })
                                .count();
                            if (closed_today + open_today) as u32 >= cap {
                                continue;
                            }
                        }
                    }
                    // As live: a block that completes a bare call on that side
                    // needs no slot of its own: otherwise the one-line call takes
                    // the last slot and the block is refused, leaving the trade
                    // on the default stop with no targets.
                    let full = ideas(&live) >= cfg.max_baskets;
                    if full
                        && !live.iter().any(|b| {
                            b.bare && Some(b.side) == draft.side && now - b.opened_at <= 15 * 60
                        })
                    {
                        continue;
                    }
                    // As live: the trader's own rules, laid over the channel's.
                    let cfg = &rules(&draft.source);
                    let Ok(plan) = super::plan(&draft, cfg, spec, EQUITY, reference, false)
                        .map(|p| at_lot(p, cfg, spec, 0))
                    else {
                        continue;
                    };
                    if full && !completes_a_bare_call(&live, &plan, now, spec.pip_size(), q.mid()) {
                        continue;
                    }
                    // As live: the same trade posted again -- same side, same
                    // stop, same first target as one still on -- is not a
                    // second trade. In a forum a reply can be that too: the
                    // call posted again under the trader's own "Reenter".
                    if (m.reply_to.is_none() || m.topic.is_some()) && !replacement {
                        let tol = (pip * 5.0).max(0.01);
                        let again = live.iter().any(|b| {
                            b.side == plan.side && (b.stop - plan.stop).abs() <= tol
                                && matches!((b.targets.first(), plan.targets.first()), (Some(a), Some(c)) if (a - c).abs() <= tol * 4.0)
                        });
                        if again {
                            continue;
                        }
                    }
                    let first = open_side(
                        &mut live,
                        &plan,
                        m,
                        reference,
                        &q,
                        cfg,
                        spec,
                        replacement,
                        &mut next_key,
                    );
                    // Whose call and its own stop, the call's for a trade taken
                    // again. A block that completed a bare call ("GOLD BUY NOW
                    // 2905", then the block) gives that trade its stop.
                    for b in live
                        .iter_mut()
                        .filter(|b| b.message_id == m.id || b.key == first)
                    {
                        b.source = draft.source.clone().or(b.source.take());
                        b.call_stop = draft.stop.or(b.call_stop);
                    }
                    refs.insert(m.id, first);
                    source_of.insert(m.id, draft.source.clone());
                    // As live: the call's replies now manage the trade taken
                    // again on its word.
                    if let Some(call) = reentered {
                        refs.insert(call, first);
                    }
                    // As live: in a forum, the post the call answered finds it
                    // too, unless that post opened a trade of its own.
                    if let (Some(_), Some(a)) = (m.topic, m.reply_to) {
                        refs.entry(a).or_insert(first);
                    }
                    // As live: the other side of a post that offered both,
                    // outside the basket limit, linked to the first.
                    let other = draft
                        .either
                        .as_deref()
                        .and_then(|d| super::plan(d, cfg, spec, EQUITY, reference, false).ok())
                        .map(|p| at_lot(p, cfg, spec, 0));
                    if let Some(other) = other {
                        let second = open_side(
                            &mut live,
                            &other,
                            m,
                            reference,
                            &q,
                            cfg,
                            spec,
                            false,
                            &mut next_key,
                        );
                        if second != first {
                            for b in live.iter_mut() {
                                if b.key == first {
                                    b.pair = Some(second);
                                } else if b.key == second {
                                    b.pair = Some(first);
                                }
                            }
                            refs.insert(m.id, second);
                        }
                    }
                }
                Intent::Manage(actions) => {
                    // A reply names its basket; otherwise the channel means its
                    // one open trade. With several open and no reply, only
                    // "close everything" is clear enough to act on, and it
                    // closes them all.
                    let whole_book = actions.iter().any(|a| matches!(a, Action::CloseAll))
                        && actions
                            .iter()
                            .all(|a| matches!(a, Action::CloseAll | Action::CancelPending));
                    let named = target(&live, m, &parents, &refs);
                    // As live: a forum trader's loose post with several of his
                    // calls on ("GO RISK FREE NOW") is said of all of them from
                    // the last day, each followed by its own trader's rules.
                    let recent: Vec<usize> = live
                        .iter()
                        .filter(|b| {
                            m.topic.is_some()
                                && b.topic == m.topic
                                && m.at - b.opened_at <= super::inbox::LOOSE_POST_SECS
                        })
                        .map(|b| b.key)
                        .collect();
                    if named.is_none()
                        && m.reply_to.is_none()
                        && recent.len() > 1
                        && super::inbox::said_of_every_call(&actions)
                    {
                        for key in recent {
                            let Some(idx) = live.iter().position(|b| b.key == key) else {
                                continue;
                            };
                            let bcfg = live[idx].cfg.clone();
                            if !bcfg.follow_management {
                                continue;
                            }
                            if let Some(t) = manage(&mut live, idx, &actions, m.at, &q, &bcfg, spec)
                            {
                                trades.push(t);
                            }
                        }
                        continue;
                    }
                    // As live: whether replies are followed is the rule of the
                    // trader whose trade it names, else the channel's.
                    let follow = match named {
                        Some(idx) => live[idx].cfg.follow_management,
                        None => cfg.follow_management,
                    };
                    if !follow {
                        continue;
                    }
                    let baskets: Vec<usize> = match named {
                        Some(idx) => vec![live[idx].key],
                        None if m.reply_to.is_none() && whole_book => live
                            .iter()
                            .filter(|b| m.topic.is_none() || b.topic == m.topic)
                            .map(|b| b.key)
                            .collect(),
                        None => Vec::new(),
                    };
                    // As live: "cancel" before either side of a two-sided post
                    // filled is said of both sides.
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
                    for key in baskets {
                        let Some(idx) = live.iter().position(|b| b.key == key) else {
                            continue;
                        };
                        let bcfg = live[idx].cfg.clone();
                        let partner = live[idx]
                            .pair
                            .and_then(|p| live.iter().position(|b| b.key == p))
                            .filter(|i| !live[*i].filled());
                        if let (Some(p), false) = (partner, cancels.is_empty()) {
                            let pcfg = live[p].cfg.clone();
                            if let Some(t) = manage(&mut live, p, &cancels, m.at, &q, &pcfg, spec) {
                                trades.push(t);
                            }
                        }
                        let Some(idx) = live.iter().position(|b| b.key == key) else {
                            continue;
                        };
                        if let Some(t) = manage(&mut live, idx, &actions, m.at, &q, &bcfg, spec) {
                            trades.push(t);
                        }
                    }
                }
                Intent::Again | Intent::AgainAt(_) | Intent::None => {}
            }
        }

        // Then price, for every basket still on, each by its trader's rules.
        let mut n = 0;
        while n < live.len() {
            let bcfg = live[n].cfg.clone();
            let cfg: &ChannelConfig = &bcfg;
            let side = live[n].side;
            let sign = side.sign();
            // Resting layers fill when price trades through them.
            let mut still: Vec<(f64, f64)> = Vec::new();
            for (entry, volume) in std::mem::take(&mut live[n].resting) {
                if (entry - q.entry_best(side)) * sign >= 0.0 {
                    live[n].fill(entry, volume, cfg, pip);
                } else {
                    still.push((entry, volume));
                }
            }
            live[n].resting = still;

            if !live[n].filled() {
                // Nothing filled yet: an unfilled basket cannot win or lose,
                // but it should not rest forever either.
                if now - live[n].opened_at > cfg.pending_ttl_minutes as i64 * 60 {
                    live.remove(n);
                    continue;
                }
                // As live: once price has reached its first target or its stop
                // without it, the move happened and its orders are pulled.
                // Left resting, missed calls hold the channel's slots and the
                // replay drops one the desk would take.
                // As live, not when it was posted nearer its target than its
                // entry: it waits for a pull-back into its zone.
                let mid = q.mid();
                let first = live[n]
                    .resting
                    .iter()
                    .map(|r| r.0)
                    .reduce(|a, x| if (x - a) * sign > 0.0 { x } else { a });
                let target_hit = live[n].targets.first().is_some_and(|t| {
                    let halfway = first.map_or(*t, |e| (e + t) / 2.0);
                    (mid - t) * sign >= 0.0 && (live[n].posted_at - halfway) * sign < 0.0
                });
                let stop_hit = live[n].stop > 0.0 && (mid - live[n].stop) * sign <= 0.0;
                if target_hit || stop_hit || live[n].resting.is_empty() {
                    live.remove(n);
                    continue;
                }
                n += 1;
                continue;
            }

            // The stop first, always. A bar that touches both tells us nothing
            // about the order, and taking the target would be inventing a win.
            let stop = live[n].stop;
            let stopped = stop > 0.0 && (q.exit_worst(side) - stop) * sign <= 0.0;
            let low = live[n].open_result(
                if stopped {
                    q.stop_fill(side, stop)
                } else {
                    q.exit_worst(side)
                },
                pip,
            );
            live[n].worst = live[n].worst.min(low);
            if stopped {
                let b = live.remove(n);
                let reason = if b.risk_free { Exit::Trail } else { Exit::Stop };
                trades.push(finish(&b, q.stop_fill(side, stop), now, reason, pip));
                continue;
            }
            // A closure stop is judged on this step's close, after the broker
            // stop and before any target: a close through the level has ended
            // the idea, whatever it touched on the way.
            if let Some(level) = live[n].closure {
                if (q.exit_last(side) - level) * sign < 0.0 {
                    let b = live.remove(n);
                    trades.push(finish(&b, q.exit_last(side), now, Exit::Stop, pip));
                    continue;
                }
            }
            // One target per layer, deepest first, each layer banked alone.
            if cfg.exit.stagger_targets && !live[n].targets.is_empty() {
                let best = q.exit_best(side);
                let entries: Vec<f64> = live[n].legs.iter().map(|l| l.entry).collect();
                let ranks = basket::depth_ranks(&entries, side);
                let offset = live[n].banked.2;
                let unit = live[n].unit.max(1e-9);
                let mut keep = Vec::new();
                for (leg, rank) in std::mem::take(&mut live[n].legs).into_iter().zip(ranks) {
                    let tp = basket::staggered_target(&live[n].targets, offset + rank);
                    if (best - tp) * sign >= 0.0 {
                        live[n].banked.0 += (tp - leg.entry) * sign / pip * leg.volume / unit;
                        live[n].banked.1 += leg.volume / unit;
                        live[n].banked.2 += 1;
                    } else {
                        keep.push(leg);
                    }
                }
                live[n].legs = keep;
                if live[n].legs.is_empty() {
                    let b = live.remove(n);
                    trades.push(finish(&b, best, now, Exit::Target, pip));
                    continue;
                }
            }
            // The broker's take-profit, where live put it and pushed it.
            let target = if cfg.exit.stagger_targets {
                0.0
            } else {
                live[n].tp
            };
            if target > 0.0 && (q.exit_best(side) - target) * sign >= 0.0 {
                let b = live.remove(n);
                trades.push(finish(&b, target, now, Exit::Target, pip));
                continue;
            }
            // Pulled at the candle close the channel gave.
            if live[n].pending_until.is_some_and(|t| now >= t) {
                live[n].resting.clear();
                live[n].pending_until = None;
                if !live[n].filled() {
                    live.remove(n);
                    continue;
                }
            }
            // Out at the time the channel gave.
            if live[n].close_at.is_some_and(|t| now >= t) {
                let b = live.remove(n);
                trades.push(finish(&b, q.exit_last(side), now, Exit::Told, pip));
                continue;
            }
            // Bank the whole basket once its total is far enough up.
            if let Some(bank) = cfg.exit.bank_total_pips {
                let at = q.exit_best(side);
                if basket::total_units_pips(&live[n].legs, at, side, pip) >= bank {
                    let b = live.remove(n);
                    trades.push(finish(&b, at, now, Exit::Target, pip));
                    continue;
                }
            }
            // The target ladder, as live runs it. The best price came before the
            // close; a close back through the new stop means live would have
            // locked, then been taken out on the way back, inside this step.
            let best = q.exit_best(side);
            let reached = basket::targets_reached(&live[n].targets, best, side);
            // As live: once TP1 prints, the unfilled layers are cancelled.
            if reached > 0 {
                live[n].resting.clear();
            }
            let first_entry = live[n].legs[0].entry;
            // As live: the take-profit plan's shares come off, then its stop
            // and the ladder's, whichever is better.
            let (planned, closed_at) = if reached > 0 && take_profit::active(cfg) {
                take_profit_steps(&mut live[n], cfg, reached, &q, spec)
            } else {
                (None, None)
            };
            if !live[n].filled() {
                let b = live.remove(n);
                trades.push(finish(
                    &b,
                    closed_at.unwrap_or_else(|| q.exit_last(side)),
                    now,
                    Exit::Target,
                    pip,
                ));
                continue;
            }
            let ladder =
                basket::ladder_stop(&live[n].targets, reached, first_entry, side, pip, &cfg.exit);
            let wanted = match (ladder, planned) {
                (Some(l), Some(p)) => Some(if (p - l) * sign > 0.0 { p } else { l }),
                (l, p) => l.or(p),
            };
            if let Some(want) = wanted {
                let improves = live[n].stop <= 0.0 || (want - live[n].stop) * sign > 0.0;
                if improves && (best - want) * sign > 0.0 {
                    live[n].move_stop(want, q.exit_last(side), spec);
                    live[n].risk_free = true;
                    if (q.exit_last(side) - want) * sign <= 0.0 {
                        let b = live.remove(n);
                        trades.push(finish(&b, want, now, Exit::Trail, pip));
                        continue;
                    }
                }
            }

            // Then breakeven and the trail, from the basket's own position.
            let asked;
            let cfg = match live[n].trail {
                Some(pips) => {
                    asked = ChannelConfig {
                        trail_pips: pips,
                        trail_r: 0.0,
                        after_breakeven: super::AfterBreakeven::Trail,
                        ..cfg.clone()
                    };
                    &asked
                }
                None => cfg,
            };
            let price = q.exit_last(side);
            let intent = basket::manage(&live[n].legs, price, side, spec, cfg);
            if let Some((_, want)) = intent.stops.first().copied() {
                let better = live[n].stop <= 0.0 || (want - live[n].stop) * sign > 0.0;
                if better {
                    live[n].move_stop(want, price, spec);
                    live[n].risk_free = true;
                }
                // As live: every stop the trail sends carries the broker's
                // take-profit, pushed a step further out when price is within a
                // step of it, so a runner is never capped while it trails.
                // (With a target per layer each leg has its own, which live
                // pushes leg by leg and this does not model.)
                // Only once price is past the call's last target, as live
                // (owner, 22 Nov): before that the channel's targets stand.
                let step = cfg.trail_pips.max(cfg.trail_step_pips).max(1.0) * pip;
                let tp = live[n].tp;
                let past_last = live[n]
                    .targets
                    .last()
                    .is_none_or(|last| (price - last) * sign >= 0.0);
                if past_last && tp > 0.0 && (tp - price) * sign <= step {
                    live[n].tp = spec.round_price(tp + sign * step);
                }
            }
            n += 1;
        }
        // As live: one side of a two-sided post has filled, so the other's
        // orders go. Both filled in the same step: both stay.
        let filled: Vec<usize> = live
            .iter()
            .filter(|b| b.filled())
            .filter_map(|b| b.pair)
            .collect();
        live.retain(|b| b.filled() || !filled.contains(&b.key));
        i += 1;
    }

    // Anything still open at the end is closed at the last price: a strategy
    // that never closes a loser is not a strategy.
    if prices.count() > 0 {
        let last = prices.at(prices.count() - 1);
        for b in live.iter().filter(|b| b.filled()) {
            trades.push(finish(
                b,
                last.exit_last(b.side),
                last.time(),
                Exit::Ran,
                pip,
            ));
        }
    }
    trades
}

/// Carry out a channel's instruction on basket `idx`, as live's
/// `manage_basket` does. Returns the trade when it ends it.
fn manage<Q: Quote>(
    live: &mut Vec<Live>,
    idx: usize,
    actions: &[Action],
    at: i64,
    q: &Q,
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
) -> Option<Trade> {
    let pip = spec.pip_size();
    let now = q.time();
    let b = &mut live[idx];
    let side = b.side;
    let market = q.exit_last(side);
    let mut close = false;
    for a in actions {
        match a {
            Action::SetStop(p) => b.move_stop(*p, market, spec),
            Action::Trail { pips } => b.trail = Some(*pips),
            Action::CancelAtCandleClose { minutes } => {
                let span = ((*minutes).max(1) * 60) as i64;
                b.pending_until = Some((at / span + 1) * span);
            }
            Action::CloseAt { hour, minute } => {
                b.close_at = Some(super::next_uk_time(at, *hour, *minute))
            }
            Action::StopPips(p) => {
                if b.filled() && p.is_finite() && *p > 0.0 {
                    let to = spec.round_price(b.entry() - side.sign() * p * pip);
                    b.move_stop(to, market, spec);
                }
            }
            Action::StopToTarget(n) => {
                if let Some(p) = n.checked_sub(1).and_then(|i| b.targets.get(i)).copied() {
                    b.move_stop(p, market, spec);
                }
            }
            Action::Breakeven
                if b.limit_at
                    .is_some_and(|t| (now - t) * 1000 < super::store::LIMIT_BREAKEVEN_SAID_MS) => {}
            Action::Breakeven | Action::BreakevenAtLimit => {
                // As live: de-risk, so what has not filled goes first.
                b.resting.clear();
                let limit = super::store::far_limit(side, b.zone)
                    .map(|l| spec.round_price(l))
                    .filter(|l| {
                        matches!(a, Action::BreakevenAtLimit)
                            && (market - l) * side.sign() > spec.min_stop_distance()
                    });
                if let (Some(limit), true) = (limit, b.filled()) {
                    if (limit - b.stop) * side.sign() > 0.0 {
                        b.move_stop(limit, market, spec);
                    }
                    b.limit_at = Some(now);
                } else if b.filled() {
                    // Two pips into profit, so costs do not turn
                    // "breakeven" into a small loss.
                    let e = spec.round_price(b.entry() + side.sign() * 2.0 * pip);
                    // As live: behind its entry the way out at breakeven is
                    // the target, and the stop stays.
                    if market > 0.0 && (market - e) * side.sign() <= 0.0 {
                        b.set_targets(vec![e], cfg);
                    } else {
                        b.move_stop(e, market, spec);
                        b.risk_free = true;
                    }
                }
            }
            Action::StopOnClose { level, .. } => {
                // Same shape as live: the broker stop moves clear of the
                // level, and the close is what ends it.
                b.closure = Some(*level);
                b.move_stop(
                    spec.round_price(*level - side.sign() * CLOSURE_BUFFER_PIPS * pip),
                    market,
                    spec,
                );
            }
            Action::SetTargets(t) => b.set_targets(t.clone(), cfg),
            Action::CloseAll => close = true,
            // "Close half": as live, that share of what is open, on the
            // broker's volume step, from the legs in the order they were
            // placed; a basket too small to split tightens its stop to bank
            // the same instead.
            Action::PartialClose { fraction } => {
                if !b.filled() {
                    continue;
                }
                let mut indexed: Vec<(usize, f64, f64)> = b
                    .legs
                    .iter()
                    .enumerate()
                    .map(|(i, l)| (i, l.entry, l.volume))
                    .collect();
                if cfg.close_worst_first {
                    indexed.sort_by(|a, c| (c.1 * side.sign()).total_cmp(&(a.1 * side.sign())));
                }
                let held: Vec<(i64, f64)> =
                    indexed.into_iter().map(|(i, _, v)| (i as i64, v)).collect();
                let Ok(allocation) = super::engine_ops::partial_allocations(&held, *fraction, spec)
                else {
                    continue;
                };
                let price = q.exit_last(side);
                if allocation.is_empty() {
                    if actions.contains(&Action::BreakevenAtLimit)
                        && super::store::far_limit(side, b.zone).is_some()
                    {
                        continue;
                    }
                    if let Some(tighter) = super::partial_trail::partial_as_stop(
                        side,
                        b.entry(),
                        b.stop,
                        price,
                        *fraction,
                        spec,
                    ) {
                        b.move_stop(tighter, market, spec);
                    }
                    continue;
                }
                let at = q.desk_fill(side, price);
                for (i, amount) in allocation {
                    b.bank(i as usize, amount, at, pip);
                }
                b.drop_closed_legs();
                if !b.filled() {
                    let b = live.remove(idx);
                    return Some(finish(&b, at, now, Exit::Told, pip));
                }
            }
            // After a reported target or stop: what never filled goes once
            // price confirms the move happened, which the step does for a
            // basket with nothing filled; a filled one loses its resting
            // layers now.
            Action::CancelPending => {
                if b.filled() {
                    b.resting.clear();
                }
            }
            // As live: a target is in, so the layers not yet filled go.
            Action::TargetHit(_) | Action::Cancel | Action::EntryMissed => b.resting.clear(),
        }
    }
    let b = &live[idx];
    if close && b.filled() {
        let b = live.remove(idx);
        let exit = q.exit_last(b.side);
        return Some(finish(&b, exit, now, Exit::Told, pip));
    }
    if close || (!b.filled() && b.resting.is_empty()) {
        live.remove(idx);
    }
    None
}

/// As live: close the shares of the take-profit plan that `reached` targets
/// have made due, each at its own target as the desk would have seen it, and
/// bank them. Returns the stop the steps ask for, and where the last share
/// closed.
fn take_profit_steps<Q: Quote>(
    b: &mut Live,
    cfg: &ChannelConfig,
    reached: usize,
    q: &Q,
    spec: &SymbolSpec,
) -> (Option<f64>, Option<f64>) {
    let plan = &cfg.take_profit_plan;
    let (side, pip) = (b.side, spec.pip_size());
    let open = |b: &Live| b.legs.iter().map(|l| l.volume).sum::<f64>();
    // A layer that filled after TP1 joins what the shares are of, as live.
    b.plan.count(&b.legs);
    let from = b.plan.done;
    let Some(all) = take_profit::due(
        plan,
        reached,
        &b.plan,
        open(b),
        spec,
        cfg.close_all_when_too_small,
    ) else {
        return (None, None);
    };
    let mut closed_at = None;
    // One step at a time, so a bar that ran through two targets banks each
    // share at its own. The lots are the same as live's one close for both:
    // every share is a share of the whole.
    for k in from + 1..=all.done {
        let step = plan[k - 1];
        let Some(d) = take_profit::due(
            plan,
            step.target,
            &b.plan,
            open(b),
            spec,
            cfg.close_all_when_too_small,
        ) else {
            continue;
        };
        let at = q.desk_fill(side, b.targets[step.target - 1]);
        // Legs by position, not ticket: the allocation is by depth.
        let indexed: Vec<basket::Leg> = b
            .legs
            .iter()
            .enumerate()
            .map(|(i, l)| basket::Leg {
                ticket: i as i64,
                ..*l
            })
            .collect();
        for (i, amount) in take_profit::allocate(&indexed, side, d.close, spec) {
            b.bank(i as usize, amount, at, pip);
            closed_at = Some(at);
        }
        b.drop_closed_legs();
        b.plan.done = d.done;
    }
    let stop = take_profit::stop_after(plan, from, all.done, &b.targets, &b.legs, side, pip)
        .map(|s| spec.round_price(s));
    (stop, closed_at)
}

fn finish(b: &Live, exit: f64, at: i64, reason: Exit, pip: f64) -> Trade {
    let unit = b.unit.max(1e-9);
    let open_units = b.legs.iter().map(|l| l.volume).sum::<f64>() / unit;
    let open_pips = b
        .legs
        .iter()
        .map(|l| (exit - l.entry) * b.side.sign() / pip * l.volume / unit)
        .sum::<f64>();
    let units = open_units + b.banked.1;
    Trade {
        message_id: b.message_id,
        opened_at: b.opened_at,
        closed_at: at,
        side: b.side,
        // Every leg banked at its target leaves none open: the entry is then
        // the average of the fills, not zero (zero made gd-config-fit score
        // a basket closed in full at TP1 as nothing risked).
        entry: if !b.legs.is_empty() {
            b.entry()
        } else if b.fills.1 > 0.0 {
            b.fills.0 / b.fills.1
        } else {
            0.0
        },
        exit,
        legs: b.legs.len() + b.banked.2,
        units,
        pips: if units > 0.0 {
            (open_pips + b.banked.0) / units
        } else {
            0.0
        },
        reason,
        worst: b.worst.min(open_pips + b.banked.0),
        source: b.source.clone(),
        stop: b.call_stop,
    }
}

/// Minute bars from a `time,open,high,low,close` CSV, oldest first.
pub fn read_bars(path: &Path) -> std::io::Result<Vec<Bar>> {
    let raw = std::fs::read_to_string(path)?;
    let mut out = Vec::new();
    for line in raw.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() < 5 {
            continue;
        }
        let num = |i: usize| f[i].parse::<f64>().unwrap_or(0.0);
        out.push(Bar {
            time: f[0].parse().unwrap_or(0),
            open: num(1),
            high: num(2),
            low: num(3),
            close: num(4),
        });
    }
    out.sort_by_key(|b| b.time);
    Ok(out)
}

/// One channel's export, one JSON message per line, in posting order.
pub fn read_messages(path: &Path) -> std::io::Result<(String, Vec<Message>)> {
    let raw = std::fs::read_to_string(path)?;
    let mut name = String::new();
    let mut out = Vec::new();
    for line in raw.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if name.is_empty() {
            name = v
                .get("channel")
                .and_then(|s| s.as_str())
                .unwrap_or("?")
                .to_string();
        }
        let at = v
            .get("date")
            .and_then(|s| s.as_str())
            .and_then(parse_iso)
            .unwrap_or(0);
        out.push(Message {
            id: v.get("id").and_then(|n| n.as_i64()).unwrap_or(0),
            at,
            reply_to: v.get("reply_to").and_then(|n| n.as_i64()),
            text: v
                .get("text")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string(),
            topic: v.get("topic").and_then(|n| n.as_i64()),
            edited: v
                .get("edit_date")
                .and_then(|s| s.as_str())
                .and_then(parse_iso),
        });
    }
    out.sort_by_key(|m| m.at);
    Ok((name, out))
}

/// "2026-09-15T18:48:03+00:00" to unix seconds, without pulling in a date
/// library for one field.
fn parse_iso(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let n = |a: usize, z: usize| s[a..z].parse::<i64>().ok();
    let (y, mo, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (h, mi, sec) = (n(11, 13)?, n(14, 16)?, n(17, 19)?);
    // Days since the epoch, by Howard Hinnant's civil-calendar algorithm, which is
    // exact across leap years and needs no table.
    let y2 = y - i64::from(mo <= 2);
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + sec)
}

#[cfg(test)]
mod exit_policy_tests {
    use super::*;
    use crate::signals::ExitPolicy;

    fn bar(time: i64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            time,
            open: close,
            high,
            low,
            close,
        }
    }

    fn run(exit: ExitPolicy) -> Vec<Trade> {
        let mut cfg = ChannelConfig::risk_sized(1, "test");
        cfg.default_symbol = "XAUUSD".into();
        cfg.exit = exit;
        let messages = [Message {
            edited: None,
            id: 1,
            at: 30,
            reply_to: None,
            topic: None,
            text: "XAUUSD BUY NOW\nSL 3048\nTP 3063\nTP 3073".into(),
        }];
        let bars = [
            bar(0, 3058.0, 3058.0, 3058.0),
            bar(60, 3058.0, 3058.0, 3058.0),
            bar(120, 3064.0, 3056.0, 3057.0),
            bar(180, 3057.0, 3053.0, 3054.0),
        ];
        replay(&messages, &bars, &cfg, &SymbolSpec::xauusd())
    }

    #[test]
    fn a_first_target_then_a_reversal_in_one_bar_exits_at_the_lock() {
        let trades = run(ExitPolicy {
            lock_at_first_pips: Some(5.0),
            ..Default::default()
        });
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].reason, Exit::Trail);
        assert!((trades[0].exit - 3058.5).abs() < 1e-9);
        assert!((trades[0].pips - 5.0).abs() < 1e-6);
    }

    #[test]
    fn without_the_lock_the_same_trade_rides_the_reversal() {
        let trades = run(ExitPolicy {
            lock_at_first_pips: None,
            ladder: false,
            broker_target: 2,
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: crate::signals::AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        });
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].reason, Exit::Ran);
        assert!(trades[0].pips < 0.0);
    }

    #[test]
    fn a_broker_target_of_one_banks_the_first_target() {
        let trades = run(ExitPolicy {
            broker_target: 1,
            ..Default::default()
        });
        assert_eq!(trades[0].reason, Exit::Target);
        assert!((trades[0].exit - 3063.0).abs() < 1e-9);
    }
}

#[cfg(test)]
mod layer_tests {
    use super::*;

    #[test]
    fn once_tp1_prints_the_unfilled_layers_are_cancelled() {
        let mut cfg = ChannelConfig::risk_sized(1, "test");
        cfg.default_symbol = "XAUUSD".into();
        cfg.range_layers = 3;
        cfg.max_layers = 3;
        let messages = [Message {
            edited: None,
            id: 1,
            at: 30,
            reply_to: None,
            topic: None,
            text: "BUY GOLD 3058-3048\nSL 3043\nTP1 3063\nTP2 3073".into(),
        }];
        let bar = |time, high, low, close| Bar {
            time,
            open: close,
            high,
            low,
            close,
        };
        let bars = [
            bar(0, 3059.0, 3059.0, 3059.0),
            bar(60, 3059.0, 3057.0, 3058.0),
            bar(120, 3064.0, 3058.0, 3062.0),
            // Back down through every deeper layer: none may fill now.
            bar(180, 3062.0, 3047.0, 3049.0),
        ];
        let trades = replay(&messages, &bars, &cfg, &SymbolSpec::xauusd());
        assert_eq!(trades.len(), 1);
        assert_eq!(
            trades[0].legs, 1,
            "only the layer filled before TP1 is traded"
        );
    }
}

#[cfg(test)]
mod replacement_tests {
    use super::*;

    #[test]
    fn move_to_replaces_an_unfilled_order_instead_of_adding_one() {
        let mut cfg = ChannelConfig::risk_sized(1, "test");
        cfg.default_symbol = "XAUUSD".into();
        cfg.pending_ttl_minutes = 600;
        let messages = [
            Message {
                edited: None,
                id: 1,
                at: 30,
                reply_to: None,
                topic: None,
                text: "38 sell
SL 3048
TP1 3028"
                    .into(),
            },
            Message {
                edited: None,
                id: 2,
                at: 90,
                reply_to: None,
                topic: None,
                text: "Move to 37 sell
SL 3048
TP1 3028"
                    .into(),
            },
        ];
        let bar = |time, high, low, close| Bar {
            time,
            open: close,
            high,
            low,
            close,
        };
        let bars = [
            bar(0, 3033.0, 3033.0, 3033.0),
            bar(60, 3034.0, 3032.0, 3033.0),
            bar(120, 3034.0, 3032.0, 3033.0),
            // Up through both prices, then down to the target.
            bar(180, 3038.5, 3033.0, 3036.0),
            bar(240, 3036.0, 3027.0, 3027.5),
        ];
        let trades = replay(&messages, &bars, &cfg, &SymbolSpec::xauusd());
        assert_eq!(
            trades.len(),
            1,
            "one order, re-priced, is one trade: {trades:?}"
        );
        assert!((trades[0].entry - 3037.0).abs() < 1e-9);
    }
}

#[cfg(test)]
mod stagger_tests {
    use super::*;
    use crate::signals::ExitPolicy;

    #[test]
    fn the_deepest_layer_closes_at_tp1_and_the_next_at_tp2() {
        let mut cfg = ChannelConfig::risk_sized(1, "test");
        cfg.default_symbol = "XAUUSD".into();
        cfg.range_layers = 3;
        cfg.max_layers = 3;
        cfg.breakeven_at_pips = 1e9;
        cfg.exit = ExitPolicy {
            broker_target: 0,
            lock_at_first_pips: Some(0.0),
            ladder: true,
            bank_total_pips: None,
            stagger_targets: true,
            to_last_target: false,
            at_first_target: crate::signals::AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        };
        let messages = [Message {
            edited: None,
            id: 1,
            at: 30,
            reply_to: None,
            topic: None,
            text: "BUY GOLD 3058-3048\nSL 3043\nTP1 3060\nTP2 3062\nTP3 3068".into(),
        }];
        let bar = |time, high, low, close| Bar {
            time,
            open: close,
            high,
            low,
            close,
        };
        let bars = [
            bar(0, 3059.0, 3059.0, 3059.0),
            bar(60, 3059.0, 3047.0, 3049.0), // all three layers fill: 3058, 3053, 3048
            bar(120, 3060.5, 3049.0, 3060.0), // TP1: the 3048 layer banks +120
            bar(180, 3062.5, 3060.0, 3062.0), // TP2: the 3053 layer banks +90
            bar(240, 3062.0, 3057.0, 3057.5), // the ladder locked the last layer at TP1 once TP2 printed: out at 3060
        ];
        let trades = replay(&messages, &bars, &cfg, &SymbolSpec::xauusd());
        assert_eq!(trades.len(), 1);
        let t = &trades[0];
        assert_eq!(t.legs, 3);
        assert!(
            (t.pips * t.units - (120.0 + 90.0 + 20.0)).abs() < 1e-6,
            "banked {}",
            t.pips * t.units
        );
    }
}

#[cfg(test)]
mod relayer_tests {
    use super::*;

    /// As live: a channel set not to add relayer layers trades its call alone,
    /// and one that does sizes the layer from what is left of the budget --
    /// here the few dollars the first leg's rounding left, one minimum lot.
    #[test]
    fn a_relayer_adds_a_layer_only_where_the_channel_takes_them() {
        let messages = [
            Message {
                edited: None,
                id: 1,
                at: 30,
                reply_to: None,
                topic: None,
                text: "XAUUSD BUY NOW\nSL 3049.5\nTP 3063".into(),
            },
            Message {
                edited: None,
                id: 2,
                at: 90,
                reply_to: Some(1),
                topic: None,
                text: "Relayer 3055".into(),
            },
        ];
        let bar = |time, high, low, close| Bar {
            time,
            open: close,
            high,
            low,
            close,
        };
        let bars = [
            bar(0, 3058.0, 3058.0, 3058.0),
            bar(60, 3058.0, 3058.0, 3058.0),
            bar(120, 3058.0, 3054.0, 3056.0),
            bar(180, 3064.0, 3056.0, 3063.0),
        ];
        let legs = |accept: bool| {
            let mut cfg = ChannelConfig::risk_sized(1, "test");
            cfg.default_symbol = "XAUUSD".into();
            cfg.accept_relayers = accept;
            let t = replay(&messages, &bars, &cfg, &SymbolSpec::xauusd())[0].clone();
            (t.legs, t.units)
        };
        let ((with, units), (without, _)) = (legs(true), legs(false));
        assert_eq!((with, without), (2, 1));
        assert!((units - (1.0 + 0.01 / 0.58)).abs() < 1e-9, "{units}");
    }
}

#[cfg(test)]
mod take_profit_tests {
    use super::*;
    use crate::signals::take_profit::{Step, StopAfter};

    /// A minute bar that runs through TP1 and TP2 banks each share at its own
    /// target, as the desk watching the ticks inside it would have.
    #[test]
    fn a_bar_through_two_targets_banks_each_share_at_its_own() {
        let mut cfg = ChannelConfig::risk_sized(1, "test");
        cfg.default_symbol = "XAUUSD".into();
        cfg.breakeven_at_pips = 1e9;
        cfg.exit.broker_target = 0;
        cfg.take_profit_plan = vec![
            Step {
                target: 1,
                close_pct: 50.0,
                stop_after: StopAfter::Keep,
            },
            Step {
                target: 2,
                close_pct: 20.0,
                stop_after: StopAfter::Keep,
            },
        ];
        let messages = [Message {
            edited: None,
            id: 1,
            at: 30,
            reply_to: None,
            topic: None,
            text: "XAUUSD BUY NOW\nSL 3048\nTP 3063\nTP 3073\nTP 3083".into(),
        }];
        let bar = |time, high, low, close| Bar {
            time,
            open: close,
            high,
            low,
            close,
        };
        let bars = [
            bar(0, 3058.0, 3058.0, 3058.0),
            bar(60, 3058.0, 3058.0, 3058.0),  // in at 3058, 0.5 lots
            bar(120, 3074.0, 3057.0, 3073.0), // 0.25 at 3063, 0.1 at 3073; the ladder locks TP1
            bar(180, 3073.0, 3053.0, 3054.0), // the last 0.15 out at 3063
        ];
        let trades = replay(&messages, &bars, &cfg, &SymbolSpec::xauusd());
        assert_eq!(trades.len(), 1);
        let t = &trades[0];
        assert_eq!(t.reason, Exit::Trail);
        assert!((t.units - 1.0).abs() < 1e-9);
        assert!(
            (t.pips - (50.0 * 0.5 + 150.0 * 0.2 + 50.0 * 0.3)).abs() < 1e-6,
            "{t:?}"
        );
    }

    /// An empty plan is the replay as it was: the broker's TP2 takes it all.
    #[test]
    fn without_a_plan_nothing_changes() {
        let mut cfg = ChannelConfig::risk_sized(1, "test");
        cfg.default_symbol = "XAUUSD".into();
        let messages = [Message {
            edited: None,
            id: 1,
            at: 30,
            reply_to: None,
            topic: None,
            text: "XAUUSD BUY NOW\nSL 3048\nTP 3063\nTP 3073\nTP 3083".into(),
        }];
        let bar = |time, high, low, close| Bar {
            time,
            open: close,
            high,
            low,
            close,
        };
        let bars = [
            bar(0, 3058.0, 3058.0, 3058.0),
            bar(60, 3058.0, 3058.0, 3058.0),
            bar(120, 3074.0, 3057.0, 3073.0),
        ];
        let t = &replay(&messages, &bars, &cfg, &SymbolSpec::xauusd())[0];
        assert_eq!((t.reason, t.exit), (Exit::Target, 3073.0));
    }
}

#[cfg(test)]
mod source_rules_tests {
    use super::*;
    use crate::signals::source_rules::SourceRules;

    const FORUM: i64 = -1001000000001;

    fn bar(time: i64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            time,
            open: close,
            high,
            low,
            close,
        }
    }

    fn deskalpha() -> ChannelConfig {
        let mut c = ChannelConfig::risk_sized(FORUM, "SIGNAL FORUM");
        c.mode = crate::signals::Mode::Auto;
        c.range_layers = 1;
        c.max_layers = 1;
        c.symbols = vec!["XAUUSD".into()];
        c
    }

    fn msg(id: i64, at: i64, reply_to: i64, topic: i64, text: &str) -> Message {
        Message {
            edited: None,
            id,
            at,
            reply_to: Some(reply_to),
            topic: Some(topic),
            text: text.into(),
        }
    }

    const BLOCK: &str = "DIRECTION BUY XAU/USD\nEntry: 2903_2898\nSL: 2893\nTP1: 2906\nTP2: 2910";

    /// A plan that closes everything at TP1 leaves no leg open when the trade
    /// ends. The trade must still say where it got in: an entry of zero made
    /// talyon-config-fit score every such winner as nothing risked.
    #[test]
    fn a_basket_banked_in_full_at_its_first_target_keeps_its_entry() {
        let mut c = deskalpha();
        let rules: SourceRules =
            serde_json::from_str(r#"{"exit":{"partials":[{"target":1,"close_pct":100.0}]}}"#)
                .unwrap();
        c.source_rules.insert("premium".into(), rules);
        let messages = [msg(10, 30, 5, 5, BLOCK)];
        let bars = [
            bar(0, 2908.0, 2907.0, 2908.0),
            bar(60, 2908.0, 2900.0, 2901.0),
            bar(120, 2911.0, 2903.0, 2909.0),
        ];
        let trades = replay(&messages, &bars, &c, &SymbolSpec::xauusd());
        assert_eq!(trades.len(), 1, "{trades:?}");
        let t = &trades[0];
        assert!(t.pips > 0.0, "closed at TP1 for a profit: {t:?}");
        assert!(
            (2898.0..=2903.0).contains(&t.entry),
            "the zone it filled in, not zero: {t:?}"
        );
    }
}

#[cfg(test)]
mod costs_tests {
    use super::*;

    fn bar(time: i64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            time,
            open: close,
            high,
            low,
            close,
        }
    }

    fn cfg() -> ChannelConfig {
        let mut c = ChannelConfig::risk_sized(1, "test");
        c.default_symbol = "XAUUSD".into();
        c.follow_management = true;
        c.breakeven_at_pips = 1e9;
        c.breakeven_at_r = 0.0;
        c
    }

    fn call(edited: Option<i64>) -> Message {
        Message {
            edited,
            id: 1,
            at: 30,
            reply_to: None,
            topic: None,
            text: "XAUUSD BUY NOW\nSL 3048\nTP 3063".into(),
        }
    }

    const BARS: [(i64, f64, f64, f64); 5] = [
        (0, 3058.0, 3058.0, 3058.0),
        (60, 3058.0, 3058.0, 3058.0),
        (120, 3060.0, 3060.0, 3060.0),
        (180, 3064.0, 3060.0, 3063.5),
        (240, 3064.0, 3063.0, 3063.5),
    ];

    fn bars() -> Vec<Bar> {
        BARS.iter().map(|b| bar(b.0, b.1, b.2, b.3)).collect()
    }

    #[test]
    fn a_call_is_acted_on_after_the_delay_at_the_price_then() {
        let spec = SymbolSpec::xauusd();
        let ideal = replay_with(&[call(None)], &bars()[..], &cfg(), &spec, &Costs::default());
        let late = replay_with(
            &[call(None)],
            &bars()[..],
            &cfg(),
            &spec,
            &Costs {
                delay_secs: 60,
                ..Costs::default()
            },
        );
        assert_eq!((ideal.len(), late.len()), (1, 1), "{ideal:?} {late:?}");
        assert!(
            late[0].entry > ideal[0].entry + 1.5,
            "price had moved 2.00 by the time it was placed: {ideal:?} {late:?}"
        );
        assert!(late[0].pips < ideal[0].pips - 15.0);
    }

    #[test]
    fn commission_comes_off_every_trade() {
        let spec = SymbolSpec::xauusd();
        let free = replay_with(&[call(None)], &bars()[..], &cfg(), &spec, &Costs::default());
        let paid = replay_with(
            &[call(None)],
            &bars()[..],
            &cfg(),
            &spec,
            &Costs {
                commission_per_lot_per_side: 3.5,
                ..Costs::default()
            },
        );
        // 7.00 a round lot of 100 oz is 0.07 a unit: 0.7 pips.
        assert!(
            (free[0].pips - paid[0].pips - 0.7).abs() < 1e-9,
            "{free:?} {paid:?}"
        );
    }

    #[test]
    fn a_call_edited_long_after_it_was_posted_is_not_taken() {
        let spec = SymbolSpec::xauusd();
        let costs = Costs {
            drop_edited_after_secs: Some(3600),
            ..Costs::default()
        };
        assert!(
            replay_with(&[call(Some(30 + 7200))], &bars()[..], &cfg(), &spec, &costs).is_empty()
        );
        assert_eq!(
            replay_with(&[call(Some(30 + 60))], &bars()[..], &cfg(), &spec, &costs).len(),
            1,
            "a quick fix of a typo is still the call"
        );
        assert_eq!(
            replay_with(
                &[call(Some(30 + 7200))],
                &bars()[..],
                &cfg(),
                &spec,
                &Costs::default()
            )
            .len(),
            1
        );
        assert_eq!(
            Costs::realistic(),
            Costs {
                delay_secs: 2,
                commission_per_lot_per_side: 3.5,
                drop_edited_after_secs: Some(3600)
            }
        );
    }

    #[test]
    fn a_stop_moved_nearer_than_the_broker_allows_goes_as_near_as_it_can() {
        // "Breakeven" with price 0.50 above the entry: the stop 0.20 above the
        // entry is 0.30 from the market. A dip of 1.50 then takes it out,
        // unless the broker's 2.00 minimum kept it 2.00 away.
        let messages = [
            call(None),
            Message {
                edited: None,
                id: 2,
                at: 130,
                reply_to: Some(1),
                topic: None,
                text: "Breakeven".into(),
            },
        ];
        let bars = [
            bar(0, 3058.0, 3058.0, 3058.0),
            bar(60, 3058.0, 3058.0, 3058.0),
            bar(120, 3058.6, 3058.4, 3058.5),
            bar(180, 3058.5, 3058.5, 3058.5),
            bar(240, 3058.5, 3057.0, 3057.5),
            bar(300, 3064.0, 3057.5, 3063.5),
            bar(360, 3064.0, 3063.0, 3063.5),
        ];
        let free = replay(&messages, &bars, &cfg(), &SymbolSpec::xauusd());
        assert_eq!(free[0].reason, Exit::Trail, "{free:?}");
        let spec = SymbolSpec {
            stops_level_points: 200,
            ..SymbolSpec::xauusd()
        };
        let held = replay(&messages, &bars, &cfg(), &spec);
        assert_eq!(held[0].reason, Exit::Target, "{held:?}");
    }
}
